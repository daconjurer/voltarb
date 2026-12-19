//! The smallest complete use of the optimiser: a battery, four hourly prices and one solve.
//!
//! Run with `cargo run -p voltarb-core --example quickstart`.

use std::error::Error;

use voltarb_core::{
    Battery, BatteryParams, Currency, Duration, Energy, LpOptions, Method, Power, Price,
    PriceSeries, Timestamp, optimise,
};

fn main() -> Result<(), Box<dyn Error>> {
    // 100 MWh, 50 MW, 88% round trip, £5 of wear per MWh discharged from the cells.
    let battery = Battery::new(BatteryParams {
        capacity: Energy::new(100.0),
        power: Power::new(50.0),
        efficiency: 0.88,
        charge_efficiency: None,
        soc_min: 0.0,
        soc_max: 1.0,
        degradation_cost: Price::new(5.0),
    })?;
    // GBP/MWh for four hours from 2026-06-01T00:00:00Z, given in microseconds since the Unix
    // epoch. `contiguous` lays the periods end to end; `PriceSeries::new` takes each start instead
    // and rejects periods that do not join up.
    let prices = PriceSeries::contiguous(
        Timestamp::from_micros(1_780_272_000_000_000),
        [40.0, 25.0, 110.0, 90.0].map(Price::new).to_vec(),
        vec![Duration::from_hours(1.0); 4],
        Currency::Gbp,
    )?;

    // The run starts empty. The default options forbid charging and discharging at once and
    // require ending with at least the starting energy.
    let empty = Energy::new(0.0);
    let schedule = optimise(&battery, &prices, empty, Method::Lp(LpOptions::default()))?;

    for t in 0..4 {
        println!(
            "hour {t}: charge {:5.1} MW, discharge {:5.1} MW, stored {:5.1} MWh",
            schedule.charge()[t].value(),
            schedule.discharge()[t].value(),
            schedule.energy()[t + 1].value(),
        );
    }
    let m = schedule.metrics();
    println!(
        "net margin £{:.0} after £{:.0} of wear, {:.2} cycles",
        m.net_margin().value(),
        m.degradation.value(),
        m.cycles,
    );
    Ok(())
}
