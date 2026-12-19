//! One day of battery arbitrage on a realistic battery, with losses and wear.
//!
//! Run with `cargo run -p voltarb-core --example arbitrage_day`.
//!
//! A 100 MWh, 50 MW battery with 88% round-trip efficiency and a wear cost of £5 per MWh
//! discharged trades one synthetic GB day of half-hourly prices: cheap overnight, a morning peak,
//! a midday dip below zero while solar floods the grid, and an evening peak. The same day is then
//! solved twice more: capped at one equivalent full cycle, as many warranties require, and for a
//! lossless battery with no wear. Together they show what the cap and the losses and wear cost.
//!
//! Each battery's charge and discharge are printed separately, because net power alone would hide
//! a half-hour that does both. A real battery normally cannot, and by default neither can the
//! optimiser: the example checks that no half-hour does.
//!
//! Like every `optimise` call, this is perfect foresight: the whole day's prices are known when
//! the plan is made, which is the best any strategy could do. Planning each day on a forecast is
//! what the rolling backtest adds later. Only arbitrage is modelled: no balancing or frequency
//! response revenue, fees or site load.

use std::error::Error;

use voltarb_core::{
    Battery, BatteryParams, Constraints, Currency, CycleCap, Duration, Energy, LpOptions, Method,
    Power, Price, PriceSeries, Schedule, ScheduleMetrics, Timestamp, optimise,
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
    cycle_cap: Option<CycleCap>,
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
    let options = LpOptions {
        constraints: Constraints {
            cycle_cap,
            ..Constraints::default()
        },
        ..LpOptions::default()
    };
    Ok(optimise(
        &battery,
        prices,
        Energy::new(50.0),
        Method::Lp(options),
    )?)
}

/// One table line: time, price, then charge, discharge and stored energy for each battery. The
/// headers go through the same layout, so the columns line up.
fn line(time: &str, price: &str, cells: [&str; 9]) {
    let group = |c: &[&str]| format!("{:>6} {:>9} {:>6}", c[0], c[1], c[2]);
    println!(
        "{time:<5} {price:>5} | {} | {} | {}",
        group(&cells[0..3]),
        group(&cells[3..6]),
        group(&cells[6..9]),
    );
}

fn main() -> Result<(), Box<dyn Error>> {
    let prices = PriceSeries::contiguous(
        Timestamp::from_micros(1_780_272_000_000_000), // 2026-06-01T00:00:00Z
        PRICES.iter().copied().map(Price::new).collect(),
        vec![Duration::from_hours(PERIOD_HOURS); PRICES.len()],
        Currency::Gbp,
    )?;
    let lossy = solve(0.88, 5.0, None, &prices)?;
    let capped = solve(0.88, 5.0, Some(CycleCap::PerDay(1.0)), &prices)?;
    let lossless = solve(1.0, 0.0, None, &prices)?;
    let plans = [&lossy, &capped, &lossless];

    // No half-hour both charges and discharges: net power alone would hide one that did.
    for s in plans {
        let overlap = (0..PRICES.len())
            .find(|&t| s.charge()[t].value() > 1e-9 && s.discharge()[t].value() > 1e-9);
        assert!(
            overlap.is_none(),
            "half-hour {overlap:?} charges and discharges at once"
        );
    }

    println!("One GB day, 100 MWh / 50 MW battery starting with 50 MWh.");
    println!("Every plan sees every price below before the day starts (perfect foresight) and is");
    println!(
        "paid those same prices: the best any strategy could do. Planning on a forecast, as a"
    );
    println!("real trader must, comes with the backtest.\n");
    println!("With losses: 88% round trip and £5/MWh of wear, no cycle limit.");
    println!("1 cycle/day: the same battery, limited to one equivalent full cycle in the day.");
    println!("Lossless: no losses, no wear and no cycle limit.");
    println!("Times are the start of each half-hour and prices are in £/MWh. Charge and discharge");
    println!("are grid-side MW; stored energy is in MWh at the end of the half-hour.");
    println!("Every plan must end the day with at least 50 MWh stored.\n");
    println!(
        "{:12}| {:24}| {:24}| lossless",
        "", "with losses", "1 cycle/day"
    );
    line(
        "time",
        "price",
        [
            "charge",
            "discharge",
            "stored",
            "charge",
            "discharge",
            "stored",
            "charge",
            "discharge",
            "stored",
        ],
    );
    for (t, price) in PRICES.iter().enumerate() {
        let minutes = t * 30;
        let cells = plans
            .map(|s| {
                [
                    s.charge()[t].value(),
                    s.discharge()[t].value(),
                    s.energy()[t + 1].value(),
                ]
            })
            .concat()
            .iter()
            .map(|x| format!("{:.1}", x + 0.0)) // + 0.0 turns -0.0 into 0.0
            .collect::<Vec<_>>();
        line(
            &format!("{:02}:{:02}", minutes / 60, minutes % 60),
            &format!("{price:.0}"),
            std::array::from_fn(|i| cells[i].as_str()),
        );
    }

    let [r, c, i] = plans.map(Schedule::metrics);
    println!(
        "\n{:20} {:>11} {:>11} {:>10}",
        "", "with losses", "1 cycle/day", "lossless"
    );
    let row = |label: &str, [a, b, d]: [f64; 3], decimals: usize| {
        println!("{label:20} {a:>11.decimals$} {b:>11.decimals$} {d:>10.decimals$}");
    };
    let all = |f: fn(&ScheduleMetrics) -> f64| [f(r), f(c), f(i)];
    row("gross margin (£)", all(|m| m.gross_margin.value()), 0);
    row("degradation (£)", all(|m| m.degradation.value()), 0);
    row("net margin (£)", all(|m| m.net_margin().value()), 0);
    row("energy sold (MWh)", all(|m| m.energy_sold.value()), 1);
    row("cycles", all(|m| m.cycles), 2);
    assert!(c.cycles <= 1.0 + 1e-6);

    // The gross margin is just each period's price times net export times its length.
    let by_hand: f64 = (0..PRICES.len())
        .map(|t| {
            PRICES[t] * (lossy.discharge()[t].value() - lossy.charge()[t].value()) * PERIOD_HOURS
        })
        .sum();
    assert!((by_hand - r.gross_margin.value()).abs() < 1e-6);

    println!(
        "\nLosses and wear keep {:.0}% of the lossless net margin.\n\
         The lossless battery also trades a thin overnight spread: it sells in the 00:30-01:00\n\
         half-hour at £58 and buys back in the 02:00-02:30 half-hour at £50. With losses, that £8\n\
         would not cover the round-trip losses and £5 of wear per MWh, so that battery skips both.\n\
         Every trade it does make returns 12% less energy than it bought.\n\
         Limiting it to one cycle, as many warranties do, gives up {:.0}% of its net margin:\n\
         it keeps the widest spreads and drops the rest.",
        100.0 * r.net_margin().value() / i.net_margin().value(),
        100.0 * (1.0 - c.net_margin().value() / r.net_margin().value()),
    );
    Ok(())
}
