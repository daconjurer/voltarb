//! Battery arbitrage optimiser core: units, battery model, schedules and solvers.
//!
//! Given a [`Battery`], a [`PriceSeries`] and the energy stored at the start, [`optimise`] returns
//! the [`Schedule`] of charge and discharge that earns the most, within the battery's physics and
//! the chosen [`Constraints`].
//! Domain terms are defined in the [`glossary`].
//!
//! # Example
//!
//! A 1 MWh, 1 MW battery with 81% round-trip efficiency, starting empty, over two hours priced 20
//! and 100. It buys 1 MWh, of which 0.9 MWh reaches the cells, and sells the 0.81 MWh that comes
//! back out.
//!
//! ```
//! use voltarb_core::{
//!     Battery, BatteryParams, Currency, Duration, Energy, LpOptions, Method, Power, Price,
//!     PriceSeries, optimise,
//! };
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let battery = Battery::new(BatteryParams {
//!     capacity: Energy::new(1.0),
//!     power: Power::new(1.0),
//!     efficiency: 0.81,
//!     charge_efficiency: None,
//!     soc_min: 0.0,
//!     soc_max: 1.0,
//!     degradation_cost: Price::new(5.0),
//! })?;
//! let prices = PriceSeries::new(
//!     vec![Price::new(20.0), Price::new(100.0)],
//!     vec![Duration::from_hours(1.0); 2],
//!     Currency::Gbp,
//! )?;
//!
//! let empty = Energy::new(0.0);
//! let schedule = optimise(&battery, &prices, empty, Method::Lp(LpOptions::default()))?;
//! let m = schedule.metrics();
//! let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
//!
//! assert!(close(m.gross_margin.value(), 0.81 * 100.0 - 20.0)); // 61: sales minus purchases
//! assert!(close(m.degradation.value(), 5.0 * 0.9)); // 4.5: k per MWh drawn from the cells
//! assert!(close(m.net_margin().value(), 56.5));
//! assert!(close(m.energy_sold.value(), 0.81)); // grid side
//! assert!(close(m.cycles, 0.9)); // cell side: 0.9 MWh out of 1 MWh usable
//! # Ok(())
//! # }
//! ```
//!
//! # Conventions
//!
//! - **Flows are non-negative and grid side.** `charge` is power bought from the grid and
//!   `discharge` is power sold to it, both in `[0, power rating]`. Stored energy is cell side;
//!   the [efficiencies](glossary#grid-side-and-cell-side) convert between the two.
//! - **Money is positive when earned.** [`ScheduleMetrics::gross_margin`] is
//!   `Σ p_t · (d_t - c_t) · Δ_t`, so charging at a negative price adds to it.
//!   [`ScheduleMetrics::degradation`] is a cost, non-negative, and
//!   [`ScheduleMetrics::net_margin`] subtracts it.
//! - **Wear is charged once per cycle, on the way out:** `k` per MWh discharged from the cells,
//!   see [degradation cost](glossary#degradation-cost).
//! - **Cycles are cell side, volume is grid side.** [`ScheduleMetrics::cycles`] is cell-side
//!   discharged energy over usable capacity; [`ScheduleMetrics::energy_sold`] is what reached
//!   the grid, `η_d` times less.
//! - **Periods carry their own duration,** so energy in a period is power times `Δ_t` in hours,
//!   and series may mix resolutions.
//!
//! The model the solver optimises is written out in [`lp`].

pub mod battery;
pub mod glossary;
pub mod lp;
pub mod prices;
pub mod schedule;
pub mod units;

pub use battery::{Battery, BatteryError, BatteryParams};
pub use lp::{LpOptions, optimise_lp};
pub use prices::{Currency, PriceError, PriceSeries};
pub use schedule::{
    Constraints, CycleCap, Schedule, ScheduleError, ScheduleMetrics, Terminal, Violation,
};
pub use units::{Duration, Energy, Money, Power, Price};

/// How [`optimise`] solves for a schedule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Method {
    /// LP / MILP through HiGHS, see [`lp`].
    Lp(LpOptions),
}

/// Why [`optimise`] returned no schedule.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum OptimiseError {
    /// The initial energy is not finite, or outside the battery's
    /// [SoC](glossary#soc) bounds by more than [`lp::VALIDATE_TOL`] of capacity.
    #[error(
        "initial energy must be finite and within the SoC bounds [{} MWh, {} MWh], got {} MWh",
        .min.value(), .max.value(), .initial.value()
    )]
    InvalidInitialEnergy {
        /// The rejected initial energy.
        initial: Energy,
        /// The battery's lowest allowed energy, `soc_min · capacity`.
        min: Energy,
        /// The battery's highest allowed energy, `soc_max · capacity`.
        max: Energy,
    },
    /// The MIP gap is not finite or not above zero.
    #[error("mip_rel_gap must be finite and positive, got {0}")]
    InvalidMipGap(f64),
    /// The terminal value or target is not finite.
    #[error("invalid terminal condition {0:?}")]
    InvalidTerminal(Terminal),
    /// The cycle cap is invalid: `PerDay` not above zero, `Total` below zero, or either not finite.
    #[error("invalid cycle cap {0:?}")]
    InvalidCycleCap(CycleCap),
    /// No schedule satisfies the constraints, for example an unreachable [`Terminal::Exact`] target.
    #[error("no schedule satisfies the constraints")]
    Infeasible,
    /// The solver failed.
    #[error("solver error: {0}")]
    Solver(String),
    /// The solver's schedule failed validation; a bug, never returned as a schedule.
    #[error("solver returned an invalid schedule: {0:?}")]
    Internal(Vec<Violation>),
}

/// Computes an optimal schedule for `battery` over `prices`, starting with `initial` stored.
///
/// The initial energy belongs to the run, not the battery: a rolling backtest passes each
/// window's final energy as the next window's `initial`. See the [crate example](crate#example).
///
/// # Errors
///
/// [`OptimiseError`] for invalid options, an infeasible problem or a solver failure.
pub fn optimise(
    battery: &Battery,
    prices: &PriceSeries,
    initial: Energy,
    method: Method,
) -> Result<Schedule, OptimiseError> {
    match method {
        Method::Lp(options) => optimise_lp(battery, prices, initial, &options),
    }
}

/// Turns a rule into a `Result`: `Ok` when `holds`, otherwise the error from `violation`.
fn ensure<E>(holds: bool, violation: impl FnOnce() -> E) -> Result<(), E> {
    if holds { Ok(()) } else { Err(violation()) }
}
