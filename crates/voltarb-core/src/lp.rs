//! LP / MILP optimiser backed by HiGHS through `good_lp`.
//!
//! For period `t` of length `Δ_t`, with grid-side charge `c_t`, discharge `d_t` and cell-side energy `e_t`:
//!
//! - `0 ≤ c_t ≤ P`, `0 ≤ d_t ≤ P`
//! - `e_{t+1} = e_t + η_c · c_t · Δ_t - d_t · Δ_t / η_d`, with `e_0` the run's initial energy
//! - `soc_min · E ≤ e_t ≤ soc_max · E`
//! - the [terminal condition](crate::glossary#terminal-condition) on `e_T`
//! - with a [cycle cap](crate::glossary#cycle-cap): `Σ d_t · Δ_t / η_d ≤ budget · usable E`
//! - when [exclusive](crate::glossary#exclusive-operation): a binary `u_t` with `c_t ≤ P · u_t`, `d_t ≤ P · (1 - u_t)`
//!
//! and the objective is to maximise `Σ p_t · (d_t - c_t) · Δ_t - k · d_t · Δ_t / η_d`, plus `v · e_T` under [`Terminal::Value`].

use good_lp::{
    Expression, ProblemVariables, ResolutionError, Solution, SolverModel, Variable, constraint,
    highs, variable,
};

use crate::OptimiseError;
use crate::battery::Battery;
use crate::prices::PriceSeries;
use crate::schedule::{Constraints, Schedule, Terminal, Violation};
use crate::units::{Duration, Energy, Power};

/// Relative tolerance every returned schedule is validated with, see [`Schedule::validate`].
pub const VALIDATE_TOL: f64 = 1e-6;

/// Options for [`optimise_lp`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LpOptions {
    /// Terminal condition, exclusive operation and cycle cap.
    pub constraints: Constraints,
    /// HiGHS relative MIP gap, always set explicitly; must be finite and `> 0`.
    pub mip_rel_gap: f64,
}

impl Default for LpOptions {
    fn default() -> Self {
        Self {
            constraints: Constraints::default(),
            mip_rel_gap: 1e-6,
        }
    }
}

/// Solves the battery model for an optimal schedule, starting with `initial` stored.
///
/// `initial` must be finite and within the battery's energy bounds, allowing [`VALIDATE_TOL`] of
/// capacity either side; a start that far outside is moved onto the bound, so a previous solve's
/// final energy can always be passed back in.
/// With `exclusive`, the pure LP is solved first, and simultaneous flows at non-negative prices are netted
/// out at no loss. Only if a negative-price period still both charges and discharges is the MILP solved,
/// with a binary in each negative-price period: netting makes binaries elsewhere unnecessary.
/// Every returned schedule passes [`Schedule::validate`] against `initial` and `options.constraints`
/// with [`VALIDATE_TOL`].
pub fn optimise_lp(
    battery: &Battery,
    prices: &PriceSeries,
    initial: Energy,
    options: &LpOptions,
) -> Result<Schedule, OptimiseError> {
    relaxed_first(battery, prices, initial, options).map(|(schedule, _)| schedule)
}

/// [`optimise_lp`], also reporting how many binaries the solve needed.
fn relaxed_first(
    battery: &Battery,
    prices: &PriceSeries,
    initial: Energy,
    options: &LpOptions,
) -> Result<(Schedule, usize), OptimiseError> {
    let start = start_within_bounds(battery, initial)?;
    check_options(prices, options)?;
    let validate =
        |s: &Schedule| s.validate(battery, prices, initial, &options.constraints, VALIDATE_TOL);
    let relaxed = solve(
        battery,
        prices,
        start,
        options,
        &vec![false; prices.prices().len()],
    )?;
    match validate(&relaxed) {
        Ok(()) => Ok((relaxed, 0)),
        Err(v)
            if options.constraints.exclusive
                && v.iter()
                    .all(|v| matches!(v, Violation::SimultaneousFlows { .. })) =>
        {
            let binary: Vec<bool> = prices.prices().iter().map(|p| p.value() < 0.0).collect();
            let exclusive = solve(battery, prices, start, options, &binary)?;
            validate(&exclusive).map_err(OptimiseError::Internal)?;
            Ok((exclusive, binary.iter().filter(|&&b| b).count()))
        }
        Err(v) => Err(OptimiseError::Internal(v)),
    }
}

/// The energy the model starts from: `initial`, moved onto the nearest bound when it is outside
/// by no more than [`Schedule::validate`]'s tolerance. Outside that, no schedule could start.
///
/// Moving it matters at the top: with [`Terminal::AtLeastInitial`], a start above `energy_max`
/// would demand a final energy the bounds forbid.
fn start_within_bounds(battery: &Battery, initial: Energy) -> Result<Energy, OptimiseError> {
    let (low, high) = (battery.energy_min(), battery.energy_max());
    let tol = battery.params().capacity * VALIDATE_TOL;
    // False for NaN; infinities are outside the bounds.
    if low - tol <= initial && initial <= high + tol {
        Ok(Energy::new(
            initial.value().clamp(low.value(), high.value()),
        ))
    } else {
        Err(OptimiseError::InvalidInitialEnergy {
            initial,
            min: low,
            max: high,
        })
    }
}

fn check_options(prices: &PriceSeries, options: &LpOptions) -> Result<(), OptimiseError> {
    let gap = options.mip_rel_gap;
    if !(gap.is_finite() && gap > 0.0) {
        return Err(OptimiseError::InvalidMipGap(gap));
    }
    let terminal = options.constraints.terminal;
    let finite = match terminal {
        Terminal::AtLeastInitial => true,
        Terminal::Value(v) => v.value().is_finite(),
        Terminal::Exact(e) => e.value().is_finite(),
    };
    if !finite {
        return Err(OptimiseError::InvalidTerminal(terminal));
    }
    if let Some(cap) = options.constraints.cycle_cap
        && cap.budget(horizon(prices)).is_none()
    {
        return Err(OptimiseError::InvalidCycleCap(cap));
    }
    Ok(())
}

fn horizon(prices: &PriceSeries) -> Duration {
    prices.durations().iter().copied().sum()
}

/// Builds and solves the model, with a binary forbidding simultaneous flows in each period marked in `binary`.
fn solve(
    battery: &Battery,
    prices: &PriceSeries,
    initial: Energy,
    options: &LpOptions,
    binary: &[bool],
) -> Result<Schedule, OptimiseError> {
    let n = prices.prices().len();
    let p_max = battery.params().power.value();
    let (eta_c, eta_d) = (battery.eta_charge(), battery.eta_discharge());
    let k = battery.params().degradation_cost.value();
    let dts: Vec<f64> = prices.durations().iter().map(|d| d.as_hours()).collect();

    let mut vars = ProblemVariables::new();
    let charge = vars.add_vector(variable().min(0.0).max(p_max), n);
    let discharge = vars.add_vector(variable().min(0.0).max(p_max), n);
    let energy = vars.add_vector(
        variable()
            .min(battery.energy_min().value())
            .max(battery.energy_max().value()),
        n,
    );
    let modes: Vec<Option<Variable>> = binary
        .iter()
        .map(|&b| b.then(|| vars.add(variable().binary())))
        .collect();

    let mut objective: Expression = (0..n)
        .map(|t| {
            let p = prices.prices()[t].value();
            (p - k / eta_d) * dts[t] * discharge[t] - p * dts[t] * charge[t]
        })
        .sum();
    let last = energy[n - 1];
    if let Terminal::Value(v) = options.constraints.terminal {
        objective += v.value() * last;
    }

    let mut constraints = Vec::with_capacity(2 * n + 2);
    let e0 = initial.value();
    for t in 0..n {
        let before: Expression = if t == 0 {
            e0.into()
        } else {
            energy[t - 1].into()
        };
        constraints.push(constraint!(
            energy[t] == before + eta_c * dts[t] * charge[t] - dts[t] / eta_d * discharge[t]
        ));
    }
    match options.constraints.terminal {
        Terminal::AtLeastInitial => constraints.push(constraint!(last >= e0)),
        Terminal::Exact(target) => constraints.push(constraint!(last == target.value())),
        Terminal::Value(_) => {}
    }
    if let Some(cap) = options.constraints.cycle_cap {
        let budget = cap
            .budget(horizon(prices))
            .ok_or(OptimiseError::InvalidCycleCap(cap))?;
        let cell_discharged: Expression = (0..n).map(|t| dts[t] / eta_d * discharge[t]).sum();
        constraints.push(constraint!(
            cell_discharged <= budget * battery.usable_energy().value()
        ));
    }
    for (t, mode) in modes.iter().enumerate() {
        if let Some(u) = *mode {
            constraints.push(constraint!(charge[t] <= p_max * u));
            constraints.push(constraint!(discharge[t] <= p_max - p_max * u));
        }
    }

    let solution = vars
        .maximise(objective)
        .using(highs)
        .set_option("mip_rel_gap", options.mip_rel_gap)
        .with_all(constraints)
        .solve()
        .map_err(|e| match e {
            ResolutionError::Infeasible => OptimiseError::Infeasible,
            other => OptimiseError::Solver(other.to_string()),
        })?;

    let values = |vs: &[Variable]| -> Vec<f64> { vs.iter().map(|&v| solution.value(v)).collect() };
    let energy = std::iter::once(e0)
        .chain(values(&energy))
        .map(Energy::new)
        .collect();
    let (mut charge, mut discharge) = (values(&charge), values(&discharge));
    if options.constraints.exclusive {
        net_out(battery, prices, &mut charge, &mut discharge);
    }
    Schedule::new(
        battery,
        prices,
        charge.into_iter().map(Power::new).collect(),
        discharge.into_iter().map(Power::new).collect(),
        energy,
    )
    .map_err(|e| OptimiseError::Solver(e.to_string()))
}

/// Removes simultaneous charge and discharge in every period with a non-negative price.
///
/// Cutting charge by `δ` and discharge by `δ · η_c · η_d` leaves stored energy unchanged
/// and changes the objective by `p · δ · Δ · (1 - η_rt) + k · δ · η_c · Δ ≥ 0`, so it never loses money.
fn net_out(battery: &Battery, prices: &PriceSeries, charge: &mut [f64], discharge: &mut [f64]) {
    let round_trip = battery.eta_charge() * battery.eta_discharge();
    for ((c, d), p) in charge
        .iter_mut()
        .zip(discharge.iter_mut())
        .zip(prices.prices())
    {
        if p.value() >= 0.0 {
            let delta = c.min(*d / round_trip).max(0.0);
            *c -= delta;
            *d = (*d - delta * round_trip).max(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battery::BatteryParams;
    use crate::prices::Currency;
    use crate::schedule::CycleCap;
    use crate::units::Price;

    /// `capacity` MWh, `power` MW, SoC window `[soc_min, soc_max]`.
    fn battery(
        capacity: f64,
        power: f64,
        efficiency: f64,
        (soc_min, soc_max): (f64, f64),
        degradation_cost: f64,
    ) -> Battery {
        Battery::new(BatteryParams {
            capacity: Energy::new(capacity),
            power: Power::new(power),
            efficiency,
            charge_efficiency: None,
            soc_min,
            soc_max,
            degradation_cost: Price::new(degradation_cost),
        })
        .expect("valid battery")
    }

    fn series(prices: &[f64], hours: &[f64]) -> PriceSeries {
        PriceSeries::new(
            prices.iter().copied().map(Price::new).collect(),
            hours.iter().copied().map(Duration::from_hours).collect(),
            Currency::Gbp,
        )
        .expect("valid prices")
    }

    fn hourly(prices: &[f64]) -> PriceSeries {
        series(prices, &vec![1.0; prices.len()])
    }

    fn with(constraints: Constraints) -> LpOptions {
        LpOptions {
            constraints,
            ..LpOptions::default()
        }
    }

    /// Solves a run that starts with `initial` MWh stored.
    fn optimise(b: &Battery, p: &PriceSeries, initial: f64, o: &LpOptions) -> Schedule {
        optimise_lp(b, p, Energy::new(initial), o).expect("solves")
    }

    /// Objectives agree within the MIP gap, plus solver feasibility noise.
    fn assert_close(a: f64, b: f64) {
        let tol = LpOptions::default().mip_rel_gap * a.abs().max(b.abs()).max(1.0) + 1e-6;
        assert!((a - b).abs() <= tol, "{a} vs {b}");
    }

    fn net(s: &Schedule) -> f64 {
        s.metrics().net_margin().value()
    }

    #[test]
    fn flat_prices_stay_idle() {
        let b = battery(2.0, 1.0, 0.81, (0.1, 0.9), 0.0);
        let s = optimise(&b, &hourly(&[30.0; 4]), 1.0, &LpOptions::default());
        assert_close(s.metrics().gross_margin.value(), 0.0);
        assert_close(s.metrics().cycles, 0.0);
    }

    #[test]
    fn two_period_spread() {
        let p = hourly(&[10.0, 50.0]);
        // Lossless: buys min(P · Δ, usable E) = 1 MWh and sells it.
        let lossless = battery(2.0, 1.0, 1.0, (0.0, 1.0), 0.0);
        let s = optimise(&lossless, &p, 0.0, &LpOptions::default());
        assert_close(s.metrics().gross_margin.value(), 40.0);
        // 81% round trip: 1 MWh bought stores 0.9 and sells 0.81.
        let lossy = battery(2.0, 1.0, 0.81, (0.0, 1.0), 0.0);
        let s = optimise(&lossy, &p, 0.0, &LpOptions::default());
        assert_close(s.metrics().gross_margin.value(), 50.0 * 0.81 - 10.0);
        assert_close(s.metrics().energy_sold.value(), 0.81);
    }

    #[test]
    fn below_break_even_stays_idle() {
        // Break-even k is (50 · 0.81 - 10) / η_c = 30.5 / 0.9 ≈ 33.9.
        let p = hourly(&[10.0, 50.0]);
        let idle = optimise(
            &battery(2.0, 1.0, 0.81, (0.0, 1.0), 34.0),
            &p,
            0.0,
            &LpOptions::default(),
        );
        assert_close(idle.metrics().cycles, 0.0);
        let trades = optimise(
            &battery(2.0, 1.0, 0.81, (0.0, 1.0), 33.0),
            &p,
            0.0,
            &LpOptions::default(),
        );
        assert!(trades.metrics().cycles > 0.1);
    }

    #[test]
    fn one_full_swing_is_one_cycle() {
        // Usable 1.6 MWh, power high enough to swing it in one period.
        let b = battery(2.0, 10.0, 0.81, (0.1, 0.9), 2.0);
        let s = optimise(&b, &hourly(&[10.0, 50.0]), 0.2, &LpOptions::default());
        let m = s.metrics();
        assert_close(m.cycles, 1.0);
        assert_close(m.degradation.value(), 2.0 * 1.6);
        assert_close(m.energy_sold.value(), 1.6 * 0.9);
    }

    /// The split of losses decides how much one usable swing delivers to the grid, not the cycles.
    #[test]
    fn charge_efficiency_moves_losses_to_the_charge_leg() {
        // Reference battery: 100 MWh, 88% round trip, 5-95% SoC, so 90 MWh usable.
        let even = battery(100.0, 200.0, 0.88, (0.05, 0.95), 0.0);
        let all_on_charge = Battery::new(BatteryParams {
            charge_efficiency: Some(0.88),
            ..*even.params()
        })
        .expect("valid battery");
        for (b, sold) in [(even, 90.0 * 0.88_f64.sqrt()), (all_on_charge, 90.0)] {
            let m = *optimise(&b, &hourly(&[10.0, 50.0]), 5.0, &LpOptions::default()).metrics();
            assert_close(m.cycles, 1.0);
            assert_close(m.energy_sold.value(), sold);
        }
    }

    /// Full at a negative price: the only profit is burning energy through losses.
    fn burn_case() -> (Battery, PriceSeries, Energy) {
        (
            battery(2.0, 1.0, 0.81, (0.0, 1.0), 0.0),
            hourly(&[-100.0]),
            Energy::new(2.0),
        )
    }

    /// The full MILP, with a binary in every period.
    fn full_milp(b: &Battery, p: &PriceSeries, initial: Energy, o: &LpOptions) -> Schedule {
        solve(b, p, initial, o, &vec![true; p.prices().len()]).expect("solves")
    }

    #[test]
    fn negative_prices_run_the_milp_when_exclusive() {
        let (b, p, full) = burn_case();
        let (s, binaries) = relaxed_first(&b, &p, full, &LpOptions::default()).expect("solves");
        assert_eq!(binaries, 1);
        assert!(s.charge()[0].value() < 1e-6 || s.discharge()[0].value() < 1e-6);
        assert_close(net(&s), 0.0);
        assert_close(
            net(&s),
            net(&full_milp(&b, &p, full, &LpOptions::default())),
        );

        // Relaxed: charge 1 MW, discharge 0.81 MW, energy unchanged, earns 100 · 0.19.
        let relaxed = with(Constraints {
            exclusive: false,
            ..Constraints::default()
        });
        let (s, binaries) = relaxed_first(&b, &p, full, &relaxed).expect("solves");
        assert_eq!(binaries, 0);
        assert_close(net(&s), 19.0);
    }

    #[test]
    fn non_negative_prices_skip_the_milp() {
        let b = battery(2.0, 1.0, 0.81, (0.1, 0.9), 1.0);
        let p = hourly(&[10.0, 50.0, 20.0, 60.0, 5.0, 40.0]);
        let half = Energy::new(1.0);
        let (s, binaries) = relaxed_first(&b, &p, half, &LpOptions::default()).expect("solves");
        assert_eq!(binaries, 0);
        assert_close(
            net(&s),
            net(&full_milp(&b, &p, half, &LpOptions::default())),
        );
    }

    #[test]
    fn zero_price_ties_are_netted_out() {
        // Lossless and free to cycle: at a zero price, charging and discharging at once costs nothing,
        // so the LP may return it; netting makes it exclusive without a binary.
        let b = battery(2.0, 1.0, 1.0, (0.0, 1.0), 0.0);
        let p = hourly(&[0.0, 0.0, 10.0]);
        let half = Energy::new(1.0);
        let (s, binaries) = relaxed_first(&b, &p, half, &LpOptions::default()).expect("solves");
        assert_eq!(binaries, 0);
        assert_close(net(&s), 10.0);
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(64))]

        /// Binaries in negative-price periods only reach the full MILP's optimum.
        #[test]
        fn negative_price_binaries_match_the_full_milp(
            efficiency in 0.5..=1.0_f64,
            split in proptest::option::of(0.0..=1.0_f64),
            at in 0.0..=1.0_f64,
            k in 0.0..20.0_f64,
            prices in proptest::collection::vec(-200.0..100.0_f64, 1..16),
        ) {
            let b = battery(2.0, 1.0, efficiency, (0.1, 0.9), k);
            let b = Battery::new(BatteryParams {
                charge_efficiency: split.map(|s| efficiency + s * (1.0 - efficiency)),
                ..*b.params()
            })
            .expect("charge efficiency within [efficiency, 1]");
            let p = hourly(&prices);
            let o = LpOptions::default();
            let initial = 0.2 + 1.6 * at;
            let partial = net(&optimise(&b, &p, initial, &o));
            let full = net(&full_milp(&b, &p, Energy::new(initial), &o));
            let tol = o.mip_rel_gap * partial.abs().max(full.abs()).max(1.0) + 1e-6;
            proptest::prop_assert!((partial - full).abs() <= tol, "{partial} vs {full}");
        }
    }

    fn terminal(t: Terminal) -> LpOptions {
        with(Constraints {
            terminal: t,
            ..Constraints::default()
        })
    }

    fn last(s: &Schedule) -> f64 {
        s.energy()[s.energy().len() - 1].value()
    }

    #[test]
    fn terminal_conditions() {
        // Expensive first, so selling the initial energy is tempting.
        let b = battery(2.0, 1.0, 0.81, (0.1, 0.9), 0.0);
        let falling = hourly(&[50.0, 10.0]);
        let s = optimise(&b, &falling, 1.0, &LpOptions::default());
        assert!(last(&s) >= 1.0 - 1e-6);
        let s = optimise(
            &b,
            &falling,
            1.0,
            &terminal(Terminal::Exact(Energy::new(1.5))),
        );
        assert_close(last(&s), 1.5);
    }

    #[test]
    fn at_least_initial_follows_the_run() {
        // One battery, two runs: each must end with at least its own starting energy.
        let b = battery(2.0, 1.0, 0.81, (0.1, 0.9), 0.0);
        let falling = hourly(&[50.0, 10.0]);
        for initial in [0.2, 1.0, 1.8] {
            let s = optimise(&b, &falling, initial, &LpOptions::default());
            assert_close(s.energy()[0].value(), initial);
            assert!(
                last(&s) >= initial - 1e-6,
                "{initial}: ends at {}",
                last(&s)
            );
        }
        // Starting full, the only sale at 50 is energy it must buy back at 10.
        let full = optimise(&b, &falling, 1.8, &LpOptions::default());
        assert!(net(&full) > 0.0);
    }

    #[test]
    fn terminal_value() {
        let b = battery(2.0, 1.0, 0.81, (0.1, 0.9), 0.0);
        let p = hourly(&[10.0, 50.0]);
        // Worth less than any sale (10 · 0.9 at the cheapest): sells down to soc_min.
        for v in [0.0, 5.0] {
            let s = optimise(&b, &p, 1.0, &terminal(Terminal::Value(Price::new(v))));
            assert_close(last(&s), 0.2);
        }
        // Worth more than any sale (50 · 0.9): ends full.
        let s = optimise(&b, &p, 1.0, &terminal(Terminal::Value(Price::new(100.0))));
        assert_close(last(&s), 1.8);
    }

    #[test]
    fn mixed_resolution() {
        // An hour then 15 minutes: 1 MW sells only 0.25 MWh, so it buys only 0.25 MWh.
        let b = battery(10.0, 1.0, 1.0, (0.0, 1.0), 0.0);
        let s = optimise(
            &b,
            &series(&[10.0, 50.0], &[1.0, 0.25]),
            0.0,
            &LpOptions::default(),
        );
        assert_close(s.energy()[1].value(), 0.25);
        assert_close(s.metrics().gross_margin.value(), 10.0);
    }

    /// A day of four 6 h periods: a strong cycle (10 to 100) and a weak one (40 to 60).
    fn two_cycles() -> (Battery, Vec<f64>) {
        (
            battery(1.0, 10.0, 1.0, (0.0, 1.0), 0.0),
            vec![10.0, 100.0, 40.0, 60.0],
        )
    }

    fn capped(cap: CycleCap) -> LpOptions {
        with(Constraints {
            cycle_cap: Some(cap),
            ..Constraints::default()
        })
    }

    #[test]
    fn cycle_cap_takes_the_strong_cycle() {
        let (b, prices) = two_cycles();
        let p = series(&prices, &[6.0; 4]);
        assert_close(net(&optimise(&b, &p, 0.0, &LpOptions::default())), 110.0);
        let s = optimise(&b, &p, 0.0, &capped(CycleCap::PerDay(1.0)));
        assert_close(s.metrics().cycles, 1.0);
        assert_close(net(&s), 90.0);
        // A slack cap changes nothing.
        assert_close(
            net(&optimise(&b, &p, 0.0, &capped(CycleCap::PerDay(5.0)))),
            110.0,
        );
    }

    #[test]
    fn cycle_cap_is_pro_rata() {
        let (b, prices) = two_cycles();
        let p = series(&prices.repeat(2), &[6.0; 8]);
        let per_day = optimise(&b, &p, 0.0, &capped(CycleCap::PerDay(1.0)));
        let total = optimise(&b, &p, 0.0, &capped(CycleCap::Total(2.0)));
        assert_close(per_day.metrics().cycles, 2.0);
        assert_close(net(&per_day), 180.0);
        assert_close(net(&per_day), net(&total));
    }

    #[test]
    fn zero_cycle_cap_stays_idle() {
        let (b, prices) = two_cycles();
        let s = optimise(
            &b,
            &series(&prices, &[6.0; 4]),
            0.0,
            &capped(CycleCap::Total(0.0)),
        );
        assert_close(s.metrics().cycles, 0.0);
        assert_close(net(&s), 0.0);
    }

    #[test]
    fn rejects_invalid_options() {
        let b = battery(2.0, 1.0, 0.81, (0.1, 0.9), 0.0);
        let p = hourly(&[10.0, 50.0]);
        let half = Energy::new(1.0);
        let err = |o: LpOptions| optimise_lp(&b, &p, half, &o).expect_err("rejected");
        for gap in [0.0, -1e-6, f64::INFINITY] {
            let o = LpOptions {
                mip_rel_gap: gap,
                ..LpOptions::default()
            };
            assert_eq!(err(o), OptimiseError::InvalidMipGap(gap));
        }
        assert!(matches!(
            err(LpOptions {
                mip_rel_gap: f64::NAN,
                ..LpOptions::default()
            }),
            OptimiseError::InvalidMipGap(_)
        ));
        for t in [
            Terminal::Value(Price::new(f64::INFINITY)),
            Terminal::Exact(Energy::new(f64::NEG_INFINITY)),
        ] {
            assert_eq!(err(terminal(t)), OptimiseError::InvalidTerminal(t));
        }
        for cap in [CycleCap::PerDay(0.0), CycleCap::Total(-1.0)] {
            assert_eq!(err(capped(cap)), OptimiseError::InvalidCycleCap(cap));
        }
        // Unreachable in two hours at 1 MW, and outside the SoC window.
        for target in [0.0, 1.8 + 1.0] {
            assert_eq!(
                err(terminal(Terminal::Exact(Energy::new(target)))),
                OptimiseError::Infeasible
            );
        }
    }

    #[test]
    fn rejects_initial_energy_outside_the_soc_bounds() {
        // Bounds are 0.2 to 1.8 MWh.
        let b = battery(2.0, 1.0, 0.81, (0.1, 0.9), 0.0);
        let p = hourly(&[10.0, 50.0]);
        let run = |initial| optimise_lp(&b, &p, Energy::new(initial), &LpOptions::default());
        for initial in [0.1, 1.9, f64::INFINITY] {
            assert_eq!(
                run(initial),
                Err(OptimiseError::InvalidInitialEnergy {
                    initial: Energy::new(initial),
                    min: b.energy_min(),
                    max: b.energy_max(),
                })
            );
        }
        let nan = run(f64::NAN).expect_err("NaN is rejected");
        assert!(matches!(nan, OptimiseError::InvalidInitialEnergy { .. }));
        assert!(nan.to_string().ends_with("got NaN MWh"), "{nan}");
        // A previous solve's final energy may sit just outside a bound; it must still be accepted.
        let tol = 2.0 * VALIDATE_TOL;
        for initial in [0.2 - 0.5 * tol, 1.8 + 0.5 * tol] {
            run(initial).expect("within the validation tolerance");
        }
    }
}
