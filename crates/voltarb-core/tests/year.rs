//! A synthetic year of half-hourly prices solves, validates and finishes within a time bound.

use std::time::{Duration as WallTime, Instant};
use voltarb_core::lp::VALIDATE_TOL;
use voltarb_core::{
    Battery, BatteryParams, Constraints, Currency, Duration, Energy, LpOptions, Power, Price,
    PriceSeries, optimise_lp,
};

/// 365 days of 48 half-hours: daily morning and evening peaks, a winter premium,
/// seeded noise, and summer middays negative enough that the relaxed LP burns energy,
/// so the exclusive solve needs binaries.
fn synthetic_year() -> PriceSeries {
    let mut seed: u64 = 0x5eed;
    let mut noise = move || {
        // Knuth's MMIX LCG, top bits mapped to [-1, 1).
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    };
    let prices = (0..365 * 48)
        .map(|i| {
            let (day, hour) = ((i / 48) as f64, (i % 48) as f64 / 2.0);
            let season = (day / 365.0 * std::f64::consts::TAU).cos(); // 1 in January, -1 in July
            let peaks = 30.0 * (-((hour - 8.0) / 2.0).powi(2)).exp()
                + 45.0 * (-((hour - 18.5) / 2.0).powi(2)).exp();
            let solar = (1.0 - season) * 60.0 * (-((hour - 13.0) / 2.5).powi(2)).exp();
            Price::new(70.0 + 20.0 * season + peaks - solar + 15.0 * noise())
        })
        .collect::<Vec<_>>();
    let n = prices.len();
    PriceSeries::new(prices, vec![Duration::from_minutes(30.0); n], Currency::Gbp)
        .expect("valid prices")
}

#[test]
fn year_solves_validates_and_is_fast() {
    let battery = Battery::new(BatteryParams {
        capacity: Energy::new(100.0),
        power: Power::new(50.0),
        efficiency: 0.88,
        soc_min: 0.05,
        soc_max: 0.95,
        soc_initial: 0.5,
        degradation_cost: Price::new(5.0),
    })
    .expect("valid battery");
    let prices = synthetic_year();
    let mut margins = Vec::new();

    // Measured on an Apple M-series laptop (2026-11-21): about 0.3 s relaxed, 2.1 s exclusive
    // (four solves, ending with binaries in 138 of the 17,520 periods).
    // The budgets leave about 10x for slower CI runners and only catch pathological slowdowns.
    for (exclusive, budget) in [(false, 5), (true, 30)] {
        let options = LpOptions {
            constraints: Constraints {
                exclusive,
                ..Constraints::default()
            },
            ..LpOptions::default()
        };
        let start = Instant::now();
        let schedule = optimise_lp(&battery, &prices, &options).expect("solves");
        let elapsed = start.elapsed();
        eprintln!(
            "exclusive={exclusive}: {elapsed:?}, {:?}",
            schedule.metrics()
        );
        schedule
            .validate(&battery, &prices, &options.constraints, VALIDATE_TOL)
            .expect("valid schedule");
        assert!(schedule.metrics().net_margin().value() > 0.0);
        margins.push(schedule.metrics().net_margin().value());
        assert!(elapsed < WallTime::from_secs(budget), "took {elapsed:?}");
    }
    // Binaries were needed: forbidding simultaneous flows cost something.
    assert!(margins[1] < margins[0] - 1.0, "{margins:?}");
}
