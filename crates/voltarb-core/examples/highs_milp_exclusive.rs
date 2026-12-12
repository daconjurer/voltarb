//! Why the battery model needs binary variables, and how HiGHS solves the resulting MILP.
//!
//! Run with `cargo run -p voltarb-core --example highs_milp_exclusive`
//! (set `HIGHS_LOG=1` to see the HiGHS log, including its branch-and-bound progress).
//!
//! A pure LP lets a battery charge and discharge in the same period. With losses, doing both at
//! once turns energy into heat: buy 1 MWh, store 0.9, deliver 0.81. That never pays at a positive
//! price, but at a negative price the market pays you to consume, so the LP happily "burns"
//! energy through the losses. Real batteries and market rules do not allow that, so the model
//! needs a yes/no decision per period: charging or discharging, not both. Yes/no decisions are
//! binary variables, and an LP with integer variables is a mixed-integer LP (MILP).
//!
//! Part 1 shows the burn on a single period. Part 2 solves a whole day with a binary in every
//! period, and compares it with `voltarb_core::optimise`, which only needs binaries where prices
//! are negative.

use std::time::Instant;

use good_lp::{Expression, ProblemVariables, Solution, SolverModel, constraint, highs, variable};
use voltarb_core::{
    Battery, BatteryParams, Currency, Duration, Energy, LpOptions, Method, Power, Price,
    PriceSeries, Timestamp, optimise,
};

const CAPACITY_MWH: f64 = 2.0;
const POWER_MW: f64 = 1.0;
/// Round-trip efficiency 0.81, split evenly: 0.9 on the way in, 0.9 on the way out.
const ETA: f64 = 0.9;

struct Outcome {
    profit: f64,
    charge: Vec<f64>,
    discharge: Vec<f64>,
}

/// Builds the hourly battery model and solves it, with a binary per period when `exclusive`.
fn solve_by_hand(prices: &[f64], initial_mwh: f64, exclusive: bool) -> Outcome {
    let n = prices.len();
    let mut vars = ProblemVariables::new();
    let charge = vars.add_vector(variable().min(0.0).max(POWER_MW), n);
    let discharge = vars.add_vector(variable().min(0.0).max(POWER_MW), n);
    let energy = vars.add_vector(variable().min(0.0).max(CAPACITY_MWH), n);
    // `binary()` makes a variable that can only be 0 or 1. Here `charging[t] = 1` means period t
    // may charge, and 0 means it may discharge.
    let charging = exclusive.then(|| vars.add_vector(variable().binary(), n));

    let profit: Expression = (0..n).map(|t| prices[t] * (discharge[t] - charge[t])).sum();
    let mut problem = vars.maximise(profit).using(highs);

    for t in 0..n {
        let before: Expression = if t == 0 {
            initial_mwh.into()
        } else {
            energy[t - 1].into()
        };
        // Losses on both legs: charging stores less than was bought, discharging draws more
        // from the cells than is sold.
        problem = problem.with(constraint!(
            energy[t] == before + ETA * charge[t] - (1.0 / ETA) * discharge[t]
        ));
    }
    // End with at least the initial energy, so the plan cannot just sell what it started with.
    problem = problem.with(constraint!(energy[n - 1] >= initial_mwh));

    if let Some(charging) = &charging {
        // The "big-M" trick links a binary to a continuous variable: `charge <= M * u` forces
        // charge to zero when u = 0. M must be a valid upper bound on charge; the smallest valid
        // one (the power rating) gives HiGHS the tightest relaxation and the fastest solve.
        for t in 0..n {
            problem = problem.with(constraint!(charge[t] <= POWER_MW * charging[t]));
            problem = problem.with(constraint!(
                discharge[t] <= POWER_MW - POWER_MW * charging[t]
            ));
        }
    }

    // MIP options. HiGHS stops branching once the relative gap between the best plan found and
    // the best bound still possible falls below `mip_rel_gap` (about 1e-4 by default). Setting it
    // explicitly makes results reproducible and lets tests derive their tolerance from it.
    // `time_limit` caps the solve in seconds; the plan returned is then the best found so far.
    let log = std::env::var("HIGHS_LOG").is_ok();
    let solution = problem
        .set_option("mip_rel_gap", 1e-6)
        .set_option("time_limit", 30.0)
        .set_option("output_flag", log)
        .set_option("log_to_console", log)
        .solve()
        .expect("idling is always feasible");

    let read =
        |vs: &[good_lp::Variable]| -> Vec<f64> { vs.iter().map(|&v| solution.value(v)).collect() };
    let (charge, discharge) = (read(&charge), read(&discharge));
    let profit = (0..n).map(|t| prices[t] * (discharge[t] - charge[t])).sum();
    Outcome {
        profit,
        charge,
        discharge,
    }
}

fn part_1_the_burn() {
    println!("Part 1: a full battery at -50 per MWh\n");
    // The battery is full, so it cannot absorb energy. The only way to profit from the negative
    // price is to buy and sell at once: buy 1 MW, which stores 0.9 MWh, and sell 0.81 MW, which
    // draws the same 0.9 MWh back out. Stored energy is unchanged and 0.19 MWh became heat.
    let prices = [-50.0];
    for exclusive in [false, true] {
        let o = solve_by_hand(&prices, CAPACITY_MWH, exclusive);
        let model = if exclusive {
            "MILP (binary)"
        } else {
            "LP (relaxed)"
        };
        println!(
            "{model:<14} charge {:.2} MW, discharge {:.2} MW, profit {:.2}",
            o.charge[0],
            o.discharge[0],
            o.profit + 0.0, // `+ 0.0` turns the solver's -0.0 into 0.0, so it prints as 0.00
        );
    }
    println!(
        "\nThe LP earns 50 · (1 - 0.81) = 9.5 by burning energy; the binary forbids it and the\n\
         battery idles. The LP is a relaxation of the MILP (it drops the 0-or-1 requirement),\n\
         so its profit is always an upper bound on the MILP's.\n"
    );
}

fn part_2_a_day() {
    println!("Part 2: a day with a negative-price midday, starting half full\n");
    let prices = [
        45.0, 40.0, 38.0, 36.0, 38.0, 45.0, 60.0, 75.0, 60.0, 30.0, 5.0, -10.0, -25.0, -40.0,
        -30.0, -10.0, 10.0, 40.0, 80.0, 110.0, 95.0, 70.0, 55.0, 50.0,
    ];
    let initial = CAPACITY_MWH / 2.0;

    let relaxed = solve_by_hand(&prices, initial, false);
    let start = Instant::now();
    let full_milp = solve_by_hand(&prices, initial, true);
    let full_time = start.elapsed();

    // The same battery through voltarb's public API.
    let battery = Battery::new(BatteryParams {
        capacity: Energy::new(CAPACITY_MWH),
        power: Power::new(POWER_MW),
        efficiency: ETA * ETA,
        charge_efficiency: None,
        soc_min: 0.0,
        soc_max: 1.0,
        degradation_cost: Price::new(0.0),
    })
    .expect("valid battery");
    let series = PriceSeries::contiguous(
        Timestamp::from_micros(0),
        prices.iter().copied().map(Price::new).collect(),
        vec![Duration::from_hours(1.0); prices.len()],
        Currency::Eur,
    )
    .expect("valid prices");
    let start = Instant::now();
    let schedule = optimise(
        &battery,
        &series,
        Energy::new(initial),
        Method::Lp(LpOptions::default()),
    )
    .expect("solves");
    let voltarb_time = start.elapsed();

    let simultaneous = relaxed
        .charge
        .iter()
        .zip(&relaxed.discharge)
        .filter(|&(&c, &d)| c > 1e-6 && d > 1e-6)
        .count();
    let rows = [
        (
            "LP (relaxed)",
            relaxed.profit,
            format!("burns energy in {simultaneous} hours"),
        ),
        (
            "MILP, 24 binaries",
            full_milp.profit,
            format!("{full_time:.1?}"),
        ),
        (
            "voltarb_core::optimise",
            schedule.metrics().gross_margin.value(),
            format!("{voltarb_time:.1?}"),
        ),
    ];
    for (model, profit, note) in rows {
        println!("{model:<24} profit {profit:>7.2}  {note}");
    }
    println!(
        "\nBoth exclusive solves agree. voltarb gets there with fewer binaries: at a price of zero\n\
         or above, charging and discharging at once never pays, so any such overlap can be removed\n\
         after the solve (cut charge by x and discharge by 0.81·x: stored energy is unchanged and\n\
         profit does not fall). Binaries are only needed in the negative-price hours, which keeps\n\
         a year-long solve fast. On a day the difference is small; on 17,520 half-hours it is not."
    );
}

fn main() {
    part_1_the_burn();
    part_2_a_day();
}
