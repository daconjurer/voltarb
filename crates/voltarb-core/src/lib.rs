//! Battery arbitrage optimiser core: units, battery model, schedules and solvers.

pub mod battery;
pub mod prices;
pub mod units;

pub use battery::{Battery, BatteryError, BatteryParams};
pub use prices::{Currency, PriceError, PriceSeries};
pub use units::{Duration, Energy, Money, Power, Price};
