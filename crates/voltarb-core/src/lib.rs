//! Battery arbitrage optimiser core: units, battery model, schedules and solvers.
//!
//! Domain terms are defined in the [`glossary`].

pub mod battery;
pub mod glossary;
pub mod prices;
pub mod schedule;
pub mod units;

pub use battery::{Battery, BatteryError, BatteryParams};
pub use prices::{Currency, PriceError, PriceSeries};
pub use schedule::{
    Constraints, CycleCap, Schedule, ScheduleError, ScheduleMetrics, Terminal, Violation,
};
pub use units::{Duration, Energy, Money, Power, Price};

/// Turns a rule into a `Result`: `Ok` when `holds`, otherwise the error from `violation`.
fn ensure<E>(holds: bool, violation: impl FnOnce() -> E) -> Result<(), E> {
    if holds { Ok(()) } else { Err(violation()) }
}
