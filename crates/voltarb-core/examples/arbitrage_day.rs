//! One day of battery arbitrage on a realistic battery, with losses and wear.
//!
//! Run with `cargo run -p voltarb-core --example arbitrage_day`.
//!
//! A 100 MWh, 50 MW battery with 88% round-trip efficiency and a wear cost of £5 per MWh
//! discharged trades one synthetic GB day of half-hourly prices: cheap overnight, a morning peak,
//! a midday dip below zero while solar floods the grid, and an evening peak. The same day is then
//! solved for a lossless battery with no wear, to show how much losses and wear change the plan.
//!
//! Like every `optimise` call, this is perfect foresight: the whole day's prices are known when
//! the plan is made, which is the best any strategy could do. Planning each day on a forecast is
//! what the rolling backtest adds later. Only arbitrage is modelled: no balancing or frequency
//! response revenue, fees or site load.

use std::error::Error;

use voltarb_core::{
    Battery, BatteryParams, Currency, Duration, Energy, LpOptions, Method, Power, Price,
    PriceSeries, Schedule, optimise,
};

/// GBP/MWh for each half-hour from 00:00.
const PRICES: [f64; 48] = [
    62.0, 58.0, 55.0, 52.0, 50.0, 48.0, 47.0, 48.0, // 00:00-03:30, overnight trough
    50.0, 55.0, 63.0, 75.0, 92.0, 108.0, 118.0, 112.0, // 04:00-07:30, morning peak
    98.0, 85.0, 70.0, 55.0, 38.0, 22.0, 10.0, 2.0, // 08:00-11:30, solar rising
    -8.0, -15.0, -12.0, -5.0, 8.0, 25.0, 48.0, 75.0, // 12:00-15:30, below zero at midday
    105.0, 135.0, 162.0, 178.0, 171.0, 150.0, 128.0, 110.0, // 16:00-19:30, evening peak
    98.0, 90.0, 84.0, 80.0, 76.0, 72.0, 68.0, 65.0, // 20:00-23:30
];
const PERIOD_HOURS: f64 = 0.5;

fn solve(
    efficiency: f64,
    degradation_cost: f64,
    prices: &PriceSeries,
) -> Result<Schedule, Box<dyn Error>> {
    let battery = Battery::new(BatteryParams {
        capacity: Energy::new(100.0),
        power: Power::new(50.0),
        efficiency,
        charge_efficiency: None,
        soc_min: 0.05,
        soc_max: 0.95,
        degradation_cost: Price::new(degradation_cost),
    })?;
    // The default constraints: no charging and discharging at once, and end the day holding at
    // least the 50 MWh it started with, so the plan cannot profit by selling off its start.
    Ok(optimise(
        &battery,
        prices,
        Energy::new(50.0),
        Method::Lp(LpOptions::default()),
    )?)
}

/// Net export in MW for period `t`: discharge minus charge, without a `-0.0`.
fn net_mw(s: &Schedule, t: usize) -> f64 {
    s.discharge()[t].value() - s.charge()[t].value() + 0.0
}

/// One table line: time, price, then net power and stored energy for each battery. The headers
/// go through the same layout, so the columns line up.
fn line(time: &str, price: &str, [a, b, c, d]: [&str; 4]) {
    println!("{time:<5}  {price:>13}  | {a:>14}  {b:>19}  | {c:>14}  {d:>19}");
}

fn main() -> Result<(), Box<dyn Error>> {
    let prices = PriceSeries::new(
        PRICES.iter().copied().map(Price::new).collect(),
        vec![Duration::from_hours(PERIOD_HOURS); PRICES.len()],
        Currency::Gbp,
    )?;
    let lossy = solve(0.88, 5.0, &prices)?;
    let lossless = solve(1.0, 0.0, &prices)?;

    println!("One GB day, 100 MWh / 50 MW battery starting with 50 MWh.");
    println!("Both plans see every price below before the day starts (perfect foresight) and are");
    println!(
        "paid those same prices: the best any strategy could do. Planning on a forecast, as a"
    );
    println!("real trader must, comes with the backtest.\n");
    println!("With losses: 88% round trip and £5/MWh of wear. Lossless: no losses and no wear.");
    println!("Times are the start of each half-hour. Net power is discharge minus charge:");
    println!("+ sells, - buys. Stored energy is at the end of the half-hour.");
    println!("Both must end the day with at least 50 MWh stored.\n");
    println!("{:22}| {:37}| lossless", "", "with losses");
    line(
        "time",
        "price (£/MWh)",
        [
            "net power (MW)",
            "stored energy (MWh)",
            "net power (MW)",
            "stored energy (MWh)",
        ],
    );
    for (t, price) in PRICES.iter().enumerate() {
        let minutes = t * 30;
        let cells = [
            net_mw(&lossy, t),
            lossy.energy()[t + 1].value(),
            net_mw(&lossless, t),
            lossless.energy()[t + 1].value(),
        ]
        .map(|x| format!("{x:.1}"));
        line(
            &format!("{:02}:{:02}", minutes / 60, minutes % 60),
            &format!("{price:.0}"),
            cells.each_ref().map(String::as_str),
        );
    }

    let (r, i) = (lossy.metrics(), lossless.metrics());
    println!("\n{:20} {:>11} {:>10}", "", "with losses", "lossless");
    let row = |label: &str, a: f64, b: f64, decimals: usize| {
        println!("{label:20} {a:>11.decimals$} {b:>10.decimals$}");
    };
    row(
        "gross margin (£)",
        r.gross_margin.value(),
        i.gross_margin.value(),
        0,
    );
    row(
        "degradation (£)",
        r.degradation.value(),
        i.degradation.value(),
        0,
    );
    row(
        "net margin (£)",
        r.net_margin().value(),
        i.net_margin().value(),
        0,
    );
    row(
        "energy sold (MWh)",
        r.energy_sold.value(),
        i.energy_sold.value(),
        1,
    );
    row("cycles", r.cycles, i.cycles, 2);

    // The gross margin is just each period's price times net export times its length.
    let by_hand: f64 = (0..PRICES.len())
        .map(|t| PRICES[t] * net_mw(&lossy, t) * PERIOD_HOURS)
        .sum();
    assert!((by_hand - r.gross_margin.value()).abs() < 1e-6);

    println!(
        "\nLosses and wear keep {:.0}% of the lossless net margin.\n\
         The lossless battery also trades a thin overnight spread: it sells in the 00:30-01:00\n\
         half-hour at £58 and buys back in the 02:00-02:30 half-hour at £50. With losses, that £8\n\
         would not cover the round-trip losses and £5 of wear per MWh, so that battery skips both.\n\
         Every trade it does make returns 12% less energy than it bought.",
        100.0 * r.net_margin().value() / i.net_margin().value(),
    );
    Ok(())
}
