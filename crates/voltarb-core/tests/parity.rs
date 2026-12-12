//! Rust side of the Python/Rust parity check: `tests/fixtures/parity.json` at the repository root
//! holds inputs and expected margins, and `tests/test_parity.py` checks the Python bindings
//! against the same file.

use serde_json::Value;
use voltarb_core::{
    Battery, BatteryParams, Constraints, Currency, CycleCap, Duration, Energy, LpOptions, Method,
    Power, Price, PriceSeries, Timestamp, optimise,
};

/// Tight enough to call the two results the same, loose enough for HiGHS differing in the last
/// bits between platforms.
const REL_TOL: f64 = 1e-9;

fn f64s(v: &Value) -> Vec<f64> {
    v.as_array()
        .expect("an array")
        .iter()
        .map(|x| x.as_f64().expect("a number"))
        .collect()
}

#[test]
fn margins_match_the_shared_fixture() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/parity.json"
    );
    let fixture: Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("fixture exists"))
            .expect("valid JSON");
    for case in fixture["cases"].as_array().expect("cases") {
        let b = &case["battery"];
        let num = |key: &str| b[key].as_f64().expect(key);
        let battery = Battery::new(BatteryParams {
            capacity: Energy::new(num("capacity_mwh")),
            power: Power::new(num("power_mw")),
            efficiency: num("efficiency"),
            charge_efficiency: b.get("charge_efficiency").and_then(Value::as_f64),
            soc_min: num("soc_min"),
            soc_max: num("soc_max"),
            degradation_cost: Price::new(num("degradation_cost")),
        })
        .expect("valid battery");
        let prices = PriceSeries::contiguous(
            Timestamp::from_micros(0),
            f64s(&case["prices"]).into_iter().map(Price::new).collect(),
            f64s(&case["durations_h"])
                .into_iter()
                .map(Duration::from_hours)
                .collect(),
            Currency::Gbp,
        )
        .expect("valid prices");
        let options = LpOptions {
            constraints: Constraints {
                cycle_cap: case["cycle_cap"].as_f64().map(CycleCap::PerDay),
                ..Constraints::default()
            },
            ..LpOptions::default()
        };
        let initial = Energy::new(
            case["initial_energy_mwh"]
                .as_f64()
                .expect("initial_energy_mwh"),
        );
        let m = *optimise(&battery, &prices, initial, Method::Lp(options))
            .expect("solves")
            .metrics();

        let name = case["name"].as_str().expect("name");
        let (gross, net) = (m.gross_margin.value(), m.net_margin().value());
        for (label, actual, expected) in [
            ("gross_margin", gross, &case["gross_margin"]),
            ("net_margin", net, &case["net_margin"]),
        ] {
            let expected = expected
                .as_f64()
                .unwrap_or_else(|| panic!("{name}: {label} missing, actual {actual:?}"));
            assert!(
                (actual - expected).abs() <= REL_TOL * expected.abs().max(1.0),
                "{name}: {label} is {actual:?}, fixture says {expected:?}"
            );
        }
    }
}
