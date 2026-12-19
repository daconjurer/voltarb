#![doc = include_str!("../README.md")]
//!
//! [glossary]: glossary
//! [conventions]: #conventions
//! [model]: lp
//!
//! # Conventions
//!
#![doc = include_str!("../../../docs/domain/conventions.md")]
//!
//! [grid side and cell side]: glossary#grid-side-and-cell-side
//! [degradation cost]: glossary#degradation-cost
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
pub use units::{Duration, Energy, Money, Power, Price, Timestamp};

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
