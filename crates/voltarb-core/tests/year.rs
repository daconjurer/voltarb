//! A synthetic year of half-hourly prices solves, validates and finishes within a time bound.

use std::time::{Duration as WallTime, Instant};
use voltarb_core::lp::VALIDATE_TOL;
use voltarb_core::{
    Battery, BatteryParams, Constraints, Currency, Duration, Energy, LpOptions, Power, Price,
    PriceSeries, Timestamp, optimise_lp,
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
    PriceSeries::contiguous(
        Timestamp::from_micros(0),
        prices,
        vec![Duration::from_minutes(30.0); n],
        Currency::Gbp,
    )
    .expect("valid prices")
}

#[test]
fn year_solves_validates_and_is_fast() {
    let battery = Battery::new(BatteryParams {
        capacity: Energy::new(100.0),
        power: Power::new(50.0),
        efficiency: 0.88,
        charge_efficiency: None,
        soc_min: 0.05,
        soc_max: 0.95,
        degradation_cost: Price::new(5.0),
    })
    .expect("valid battery");
    let prices = synthetic_year();
    let half = Energy::new(50.0);
    let solve = |exclusive| {
        let options = LpOptions {
            constraints: Constraints {
                exclusive,
                ..Constraints::default()
            },
            ..LpOptions::default()
        };
        let start = Instant::now();
        let schedule = optimise_lp(&battery, &prices, half, &options).expect("solves");
        let elapsed = start.elapsed();
        eprintln!(
            "exclusive={exclusive}: {elapsed:?}, {:?}",
            schedule.metrics()
        );
        schedule
            .validate(&battery, &prices, half, &options.constraints, VALIDATE_TOL)
            .expect("valid schedule");
        (schedule.metrics().net_margin().value(), elapsed)
    };
    let (relaxed, relaxed_time) = solve(false);
    let (exclusive, exclusive_time) = solve(true);
    // Before the asserts, so a failing run still reports its numbers.
    write_job_summary(relaxed, relaxed_time, exclusive, exclusive_time);
    assert!(exclusive > 0.0);
    // Binaries were needed: forbidding simultaneous flows cost something.
    assert!(exclusive < relaxed - 1.0, "{exclusive} vs {relaxed}");

    // Single-threaded on an Apple M-series laptop (2026-11-22): 0.2 s relaxed, 1.25 s exclusive.
    // A 1-core Windows CI runner does the same solver work about 10x slower, so the exclusive
    // solve is bounded relative to the relaxed one on the same machine, which catches a MILP
    // blow-up on any runner; the absolute bound only catches a pathological LP.
    assert!(
        relaxed_time < WallTime::from_secs(10),
        "relaxed took {relaxed_time:?}"
    );
    assert!(
        exclusive_time < relaxed_time * 25,
        "exclusive took {exclusive_time:?}, relaxed {relaxed_time:?}"
    );
}

/// Appends the timings to the GitHub Actions job summary; does nothing outside CI.
fn write_job_summary(
    relaxed: f64,
    relaxed_time: WallTime,
    exclusive: f64,
    exclusive_time: WallTime,
) {
    let Ok(path) = std::env::var("GITHUB_STEP_SUMMARY") else {
        return;
    };
    let ratio = exclusive_time.as_secs_f64() / relaxed_time.as_secs_f64();
    let summary = format!(
        "### Synthetic year solve ({os}, {cpus} logical CPUs)\n\n\
         | Mode | Time | Net margin |\n\
         |---|---:|---:|\n\
         | relaxed | {relaxed_time:.2?} | {relaxed:.0} |\n\
         | exclusive | {exclusive_time:.2?} ({ratio:.1}x relaxed) | {exclusive:.0} |\n\n",
        os = std::env::consts::OS,
        cpus = std::thread::available_parallelism().map_or(0, |n| n.get()),
    );
    use std::io::Write;
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .and_then(|mut f| f.write_all(summary.as_bytes()))
        .expect("job summary is writable");
}
