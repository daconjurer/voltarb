//! Property tests: invariants of LP schedules on random batteries and price series.

use proptest::prelude::*;
use voltarb_core::lp::VALIDATE_TOL;
use voltarb_core::{
    Battery, BatteryParams, Constraints, Currency, CycleCap, Duration, Energy, LpOptions, Power,
    Price, PriceSeries, Schedule, Timestamp, optimise_lp,
};

/// Random battery parameters, and an initial energy anywhere within their SoC bounds.
fn battery_params() -> impl Strategy<Value = (BatteryParams, Energy)> {
    (
        0.5..10.0_f64,
        0.1..5.0_f64,
        0.5..=1.0_f64,
        prop::option::of(0.0..=1.0_f64),
        0.0..0.4_f64,
        0.6..=1.0_f64,
        0.0..=1.0_f64,
        0.0..20.0_f64,
    )
        .prop_map(
            |(capacity, power, efficiency, split, soc_min, soc_max, at, k)| {
                let params = BatteryParams {
                    capacity: Energy::new(capacity),
                    power: Power::new(power),
                    efficiency,
                    // `None` splits evenly; otherwise anywhere in `[efficiency, 1]`.
                    charge_efficiency: split.map(|s| efficiency + s * (1.0 - efficiency)),
                    soc_min,
                    soc_max,
                    degradation_cost: Price::new(k),
                };
                let initial = Energy::new(capacity * (soc_min + at * (soc_max - soc_min)));
                (params, initial)
            },
        )
}

/// Mostly ordinary prices, with negatives and spikes, at 15, 30 or 60 minutes per period.
fn price_series() -> impl Strategy<Value = PriceSeries> {
    let price = prop_oneof![8 => -20.0..150.0_f64, 1 => -500.0..-20.0_f64, 1 => 150.0..3000.0_f64];
    let minutes = prop_oneof![Just(15.0), Just(30.0), Just(60.0)];
    prop::collection::vec((price, minutes), 1..24).prop_map(|periods| {
        let (prices, durations) = periods
            .into_iter()
            .map(|(p, m)| (Price::new(p), Duration::from_minutes(m)))
            .unzip();
        PriceSeries::contiguous(Timestamp::from_micros(0), prices, durations, Currency::Eur)
            .expect("valid prices")
    })
}

fn options(exclusive: bool, cycle_cap: Option<CycleCap>) -> LpOptions {
    LpOptions {
        constraints: Constraints {
            exclusive,
            cycle_cap,
            ..Constraints::default()
        },
        ..LpOptions::default()
    }
}

fn solve(b: &Battery, p: &PriceSeries, initial: Energy, o: &LpOptions) -> Schedule {
    optimise_lp(b, p, initial, o).expect("always feasible: idling meets every default constraint")
}

fn net(s: &Schedule) -> f64 {
    s.metrics().net_margin().value()
}

/// Absolute objective tolerance: the MIP gap on the larger objective, plus solver feasibility noise.
fn tol(a: f64, b: f64) -> f64 {
    LpOptions::default().mip_rel_gap * a.abs().max(b.abs()).max(1.0) + 1e-6
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn valid_and_never_loses_money(
        (params, initial) in battery_params(),
        prices in price_series(),
        exclusive in any::<bool>(),
        cap in prop::option::of(0.0..3.0_f64),
    ) {
        let b = Battery::new(params).expect("valid battery");
        let o = options(exclusive, cap.map(CycleCap::Total));
        let s = solve(&b, &prices, initial, &o);
        prop_assert!(s.validate(&b, &prices, initial, &o.constraints, VALIDATE_TOL).is_ok());
        prop_assert!(net(&s) >= -tol(net(&s), 0.0));
    }

    #[test]
    fn tighter_cycle_cap_never_pays_more(
        (params, initial) in battery_params(),
        prices in price_series(),
        loose in 0.0..3.0_f64,
        tighten in 0.0..=1.0_f64,
    ) {
        let b = Battery::new(params).expect("valid battery");
        let tight = loose * tighten;
        let s_loose = solve(&b, &prices, initial, &options(true, Some(CycleCap::Total(loose))));
        let s_tight = solve(&b, &prices, initial, &options(true, Some(CycleCap::Total(tight))));
        prop_assert!(s_tight.metrics().cycles <= tight + VALIDATE_TOL * tight.max(1.0));
        prop_assert!(net(&s_tight) <= net(&s_loose) + tol(net(&s_tight), net(&s_loose)));
    }

    #[test]
    fn higher_degradation_cost_never_cycles_more(
        (params, initial) in battery_params(),
        prices in price_series(),
        extra in 1.0..50.0_f64,
    ) {
        let cheap = Battery::new(params).expect("valid battery");
        let dear = Battery::new(BatteryParams {
            degradation_cost: params.degradation_cost + Price::new(extra),
            ..params
        })
        .expect("valid battery");
        let o = LpOptions::default();
        let (s_cheap, s_dear) = (
            solve(&cheap, &prices, initial, &o),
            solve(&dear, &prices, initial, &o),
        );
        // Optimality of each gives (k_dear - k_cheap) · Δcycles · usable E ≤ the two objective gaps.
        let slack = (tol(net(&s_cheap), 0.0) + tol(net(&s_dear), 0.0))
            / (extra * cheap.usable_energy().value());
        prop_assert!(s_dear.metrics().cycles <= s_cheap.metrics().cycles + slack);
    }

    #[test]
    fn gross_margin_scales_with_prices(
        (params, initial) in battery_params(),
        prices in price_series(),
        scale in 0.1..10.0_f64,
    ) {
        let b = Battery::new(BatteryParams { degradation_cost: Price::new(0.0), ..params })
            .expect("valid battery");
        let scaled = PriceSeries::new(
            prices.starts().to_vec(),
            prices.prices().iter().map(|&p| p * scale).collect(),
            prices.durations().to_vec(),
            prices.currency(),
        )
        .expect("valid prices");
        let o = LpOptions::default();
        let base = solve(&b, &prices, initial, &o).metrics().gross_margin.value() * scale;
        let s = solve(&b, &scaled, initial, &o).metrics().gross_margin.value();
        prop_assert!((s - base).abs() <= tol(s, base) * scale.max(1.0), "{s} vs {base}");
    }
}
