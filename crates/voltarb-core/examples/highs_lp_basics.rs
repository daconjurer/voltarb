//! A battery arbitrage LP built by hand with `good_lp` and solved by HiGHS.
//!
//! Run with `cargo run -p voltarb-core --example highs_lp_basics`.
//!
//! The steps are the same for any linear programme:
//!
//! 1. declare the decision variables, with their bounds;
//! 2. write the objective as a linear expression in those variables;
//! 3. add the constraints that tie the variables together;
//! 4. pick a solver, set its options and solve;
//! 5. read the optimal values back, and optionally the dual values (shadow prices).
//!
//! The battery is deliberately simple so every number can be checked by hand:
//! lossless, 1 MWh of capacity, 2 MW of power, starting empty, over four one-hour periods
//! priced 20, 80, 10 and 100 per MWh. The best plan is obvious: buy 1 MWh at 20, sell it at 80,
//! buy 1 MWh at 10, sell it at 100, earning 60 + 90 = 150.
//! The point is to see how that plan is expressed as an LP and what else the solver can tell us.

use good_lp::{
    Expression, ProblemVariables, Solution, SolutionWithDual, SolverModel, constraint, highs,
    variable,
};

const PRICES: [f64; 4] = [20.0, 80.0, 10.0, 100.0];
const POWER_MW: f64 = 2.0;
const HOURS: f64 = 1.0;

/// The optimal plan for a given capacity, with the dual value of each capacity constraint.
struct Plan {
    profit: f64,
    charge: Vec<f64>,
    discharge: Vec<f64>,
    energy: Vec<f64>,
    capacity_duals: Vec<f64>,
}

fn solve(capacity_mwh: f64) -> Plan {
    let n = PRICES.len();

    // Step 1: variables. `ProblemVariables` is the registry every variable belongs to.
    // Bounds given here (`min`, `max`) are handled by HiGHS directly, which is cheaper than
    // writing them as constraints. Charge and discharge are grid-side power in MW.
    let mut vars = ProblemVariables::new();
    let charge = vars.add_vector(variable().min(0.0).max(POWER_MW), n);
    let discharge = vars.add_vector(variable().min(0.0).max(POWER_MW), n);
    // Stored energy at the end of each period, in MWh. The lower bound is a plain bound, but the
    // upper bound (the capacity) is written as a constraint below, because HiGHS reports dual
    // values for constraints, and we want to know what the capacity is worth.
    let energy = vars.add_vector(variable().min(0.0), n);

    // Step 2: the objective. `good_lp` overloads arithmetic, so `f64 * Variable` is an
    // `Expression`, and expressions sum. Selling earns the price, buying costs it.
    let profit: Expression = (0..n)
        .map(|t| PRICES[t] * HOURS * discharge[t] - PRICES[t] * HOURS * charge[t])
        .sum();

    // `maximise` turns the variables plus an objective into a problem; `using` picks the solver.
    // Step 4 starts here, but constraints can still be added before `solve`.
    let mut problem = vars.maximise(profit).using(highs);

    // Step 3: constraints. `constraint!` reads like the maths: `==`, `<=` and `>=` are allowed,
    // with variables and constants on either side.
    for t in 0..n {
        // Energy balance: what is stored after period t is what was there before,
        // plus what was charged, minus what was discharged. The battery starts empty.
        let before: Expression = if t == 0 {
            0.0.into()
        } else {
            energy[t - 1].into()
        };
        problem = problem.with(constraint!(
            energy[t] == before + HOURS * charge[t] - HOURS * discharge[t]
        ));
    }
    // `add_constraint` returns a reference we can use later to look up the constraint's dual.
    let capacity_constraints: Vec<_> = energy
        .iter()
        .map(|&e| problem.add_constraint(constraint!(e <= capacity_mwh)))
        .collect();

    // HiGHS options are set by name; see https://ergo-code.github.io/HiGHS/dev/options/definitions/.
    // `good_lp` silences HiGHS by default; both options are needed to see its log on the console.
    let log = std::env::var("HIGHS_LOG").is_ok();
    let problem = problem
        .set_option("output_flag", log)
        .set_option("log_to_console", log);

    // Step 5: solve and read the solution. `value` works for any variable or expression.
    let mut solution = problem.solve().expect("this LP is feasible and bounded");
    let read =
        |vs: &[good_lp::Variable]| -> Vec<f64> { vs.iter().map(|&v| solution.value(v)).collect() };
    let (charge, discharge, energy) = (read(&charge), read(&discharge), read(&energy));
    let profit = (0..n)
        .map(|t| PRICES[t] * HOURS * (discharge[t] - charge[t]))
        .sum();

    // Dual values: how much the objective would rise per unit of extra right-hand side.
    // `compute_dual` asks HiGHS for them after the solve.
    let duals = solution.compute_dual();
    let capacity_duals = capacity_constraints
        .into_iter()
        .map(|c| good_lp::solvers::DualValues::dual(&duals, c))
        .collect();

    Plan {
        profit,
        charge,
        discharge,
        energy,
        capacity_duals,
    }
}

fn main() {
    let plan = solve(1.0);

    println!("Optimal plan for a 1 MWh, 2 MW lossless battery\n");
    println!("hour  price  charge  discharge  stored  capacity dual");
    for (t, price) in PRICES.iter().enumerate() {
        println!(
            "{t:>4}  {price:>5.0}  {:>6.2}  {:>9.2}  {:>6.2}  {:>13.2}",
            plan.charge[t], plan.discharge[t], plan.energy[t], plan.capacity_duals[t]
        );
    }
    println!("\nprofit: {:.2} (by hand: 60 + 90 = 150)", plan.profit);

    // What is one more MWh of capacity worth? Every capacity constraint has the same right-hand
    // side, so the marginal value of capacity is the sum of their duals. The solver's sign
    // convention for duals varies between solvers and problem senses, so check it numerically:
    // re-solve with a little more capacity and compare the gain with the prediction.
    let marginal: f64 = plan.capacity_duals.iter().sum();
    let step = 0.1;
    let gain = solve(1.0 + step).profit - plan.profit;
    println!("\nshadow price of capacity (sum of duals): {marginal:.2} per MWh");
    println!(
        "re-solved with {step} MWh more: profit rises by {gain:.2}, i.e. {:.2} per MWh",
        gain / step
    );
    println!(
        "\nThe per-hour duals say where capacity binds and what it is worth there: 60 after hour 0\n\
         (one more MWh bought at 20 sells at 80) and 90 after hour 2 (bought at 10, sold at 100).\n\
         Hours where the battery is empty have a zero dual: more capacity there is worth nothing.\n\
         Power is not binding (2 MW against 1 MWh per hour), so all the value sits in capacity."
    );
}
