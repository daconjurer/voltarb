//! Physical and monetary units as `f64` newtypes.
//!
//! Only physically meaningful operators exist, so cross-unit sums do not compile:
//!
//! ```compile_fail
//! use voltarb_core::{Energy, Power};
//! let _ = Power::new(1.0) + Energy::new(1.0);
//! ```
//!
//! ```compile_fail
//! use voltarb_core::{Energy, Money};
//! let _ = Money::new(1.0) - Energy::new(1.0);
//! ```
//!
//! Mixing in a raw `f64` sum also fails:
//!
//! ```compile_fail
//! use voltarb_core::Price;
//! let _ = Price::new(1.0) + 1.0;
//! ```

use std::iter::Sum;
use std::ops::{Add, Div, Mul, Neg, Sub};

macro_rules! unit {
    ($(#[$doc:meta])* $name:ident, $unit:literal) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd)]
        pub struct $name(#[doc = concat!("Value in ", $unit, ".")] f64);

        impl Add for $name {
            type Output = Self;
            fn add(self, rhs: Self) -> Self {
                Self(self.0 + rhs.0)
            }
        }

        impl Sub for $name {
            type Output = Self;
            fn sub(self, rhs: Self) -> Self {
                Self(self.0 - rhs.0)
            }
        }

        impl Neg for $name {
            type Output = Self;
            fn neg(self) -> Self {
                Self(-self.0)
            }
        }

        /// Scaling by a dimensionless factor, such as an efficiency or a SoC fraction.
        impl Mul<f64> for $name {
            type Output = Self;
            fn mul(self, rhs: f64) -> Self {
                Self(self.0 * rhs)
            }
        }

        /// Division by a dimensionless factor, such as an efficiency.
        impl Div<f64> for $name {
            type Output = Self;
            fn div(self, rhs: f64) -> Self {
                Self(self.0 / rhs)
            }
        }

        /// The dimensionless ratio of two values in the same unit.
        impl Div for $name {
            type Output = f64;
            fn div(self, rhs: Self) -> f64 {
                self.0 / rhs.0
            }
        }

        impl Sum for $name {
            fn sum<I: Iterator<Item = Self>>(iter: I) -> Self {
                Self(iter.map(|x| x.0).sum())
            }
        }
    };
}

/// Adds `new`, `value` and `From<f64>` for units with a single natural scale.
macro_rules! single_scale {
    ($($name:ident, $unit:literal);* $(;)?) => {$(
        impl $name {
            #[doc = concat!("Wraps a value in ", $unit, ".")]
            pub const fn new(value: f64) -> Self {
                Self(value)
            }

            #[doc = concat!("The raw value in ", $unit, ".")]
            pub const fn value(self) -> f64 {
                self.0
            }
        }

        impl From<f64> for $name {
            fn from(value: f64) -> Self {
                Self(value)
            }
        }
    )*};
}

unit!(
    /// Power in [MW](crate::glossary#mw).
    Power,
    "MW"
);
unit!(
    /// Energy in [MWh](crate::glossary#mwh).
    Energy,
    "MWh"
);
unit!(
    /// A time span, stored in hours so that `Power * Duration = Energy` needs no conversion factor.
    ///
    /// Construct and read it in an explicit unit, for example [`Duration::from_minutes`].
    Duration,
    "hours"
);
unit!(
    /// Price in currency per [MWh](crate::glossary#mwh).
    Price,
    "currency per MWh"
);
unit!(
    /// Money in the price series' currency.
    Money,
    "currency"
);

single_scale!(
    Power, "MW";
    Energy, "MWh";
    Price, "currency per MWh";
    Money, "currency";
);

impl Duration {
    /// A span of `hours` hours.
    pub const fn from_hours(hours: f64) -> Self {
        Self(hours)
    }

    /// A span of `minutes` minutes.
    pub const fn from_minutes(minutes: f64) -> Self {
        Self(minutes / 60.0)
    }

    /// The span in hours.
    pub const fn as_hours(self) -> f64 {
        self.0
    }

    /// The span in minutes.
    pub const fn as_minutes(self) -> f64 {
        self.0 * 60.0
    }
}

const MICROS_PER_HOUR: f64 = 3_600_000_000.0;
const MICROS_PER_SECOND: i64 = 1_000_000;
const SECONDS_PER_DAY: i64 = 86_400;

/// A point in time: whole microseconds since the Unix epoch, in UTC.
///
/// Time zones stay with the caller, so the core only ever sees UTC. Adding a [`Duration`]
/// rounds it to the nearest microsecond, so periods laid end to end join exactly:
///
/// ```
/// use voltarb_core::{Duration, Timestamp};
///
/// let nine = Timestamp::from_micros(1_780_304_400_000_000);
/// assert_eq!(nine.to_string(), "2026-06-01T09:00:00Z");
/// assert_eq!((nine + Duration::from_minutes(15.0)).to_string(), "2026-06-01T09:15:00Z");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(i64);

impl Timestamp {
    /// The timestamp `micros` microseconds after 1970-01-01T00:00:00Z.
    pub const fn from_micros(micros: i64) -> Self {
        Self(micros)
    }

    /// Microseconds since 1970-01-01T00:00:00Z.
    pub const fn as_micros(self) -> i64 {
        self.0
    }
}

impl Duration {
    /// The span in whole microseconds, rounded to the nearest; saturates far out of range.
    pub(crate) fn as_micros_rounded(self) -> i64 {
        // `as` saturates on overflow and maps NaN to 0; callers validate durations first.
        #[allow(clippy::cast_possible_truncation)]
        let micros = (self.0 * MICROS_PER_HOUR).round() as i64;
        micros
    }
}

impl Add<Duration> for Timestamp {
    type Output = Self;
    fn add(self, rhs: Duration) -> Self {
        Self(self.0.saturating_add(rhs.as_micros_rounded()))
    }
}

/// ISO 8601 in UTC, with fractional seconds only when they are not zero.
impl std::fmt::Display for Timestamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let seconds = self.0.div_euclid(MICROS_PER_SECOND);
        let micros = self.0.rem_euclid(MICROS_PER_SECOND);
        let (y, m, d) = civil_from_days(seconds.div_euclid(SECONDS_PER_DAY));
        let s = seconds.rem_euclid(SECONDS_PER_DAY);
        write!(
            f,
            "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}",
            s / 3600,
            s / 60 % 60,
            s % 60
        )?;
        if micros != 0 {
            write!(f, ".{micros:06}")?;
        }
        f.write_str("Z")
    }
}

/// Year, month and day of `days` since 1970-01-01, in the proleptic Gregorian calendar.
///
/// Howard Hinnant's `civil_from_days`: <https://howardhinnant.github.io/date_algorithms.html>.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

impl Mul<Duration> for Power {
    type Output = Energy;
    fn mul(self, rhs: Duration) -> Energy {
        Energy(self.0 * rhs.0)
    }
}

impl Div<Duration> for Energy {
    type Output = Power;
    fn div(self, rhs: Duration) -> Power {
        Power(self.0 / rhs.0)
    }
}

impl Mul<Price> for Energy {
    type Output = Money;
    fn mul(self, rhs: Price) -> Money {
        Money(self.0 * rhs.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cross_unit_operators() {
        assert_eq!(
            Power::new(2.0) * Duration::from_minutes(30.0),
            Energy::new(1.0)
        );
        assert_eq!(
            Energy::new(3.0) / Duration::from_minutes(15.0),
            Power::new(12.0)
        );
        assert_eq!(Energy::new(2.0) * Price::new(-10.0), Money::new(-20.0));
    }

    #[test]
    fn same_unit_operators() {
        assert_eq!(Energy::new(3.0) + Energy::new(1.5), Energy::new(4.5));
        assert_eq!(Energy::new(3.0) - Energy::new(1.5), Energy::new(1.5));
        assert_eq!(-Money::new(2.0), Money::new(-2.0));
        assert_eq!(Power::new(4.0) * 0.5, Power::new(2.0));
        assert!(Price::new(-1.0) < Price::new(0.0));
        assert_eq!(Energy::new(3.0) / 2.0, Energy::new(1.5));
        assert_eq!(
            (Energy::new(3.0) / Energy::new(2.0)).to_bits(),
            1.5_f64.to_bits()
        );
        let total: Money = [1.0, 2.5, -0.5].into_iter().map(Money::new).sum();
        assert_eq!(total, Money::new(3.0));
    }

    #[test]
    fn boundary_conversions() {
        assert_eq!(Energy::from(0.25), Energy::new(0.25));
        assert_eq!(Price::new(42.5).value().to_bits(), 42.5_f64.to_bits());
    }

    #[test]
    fn duration_units() {
        assert_eq!(Duration::from_minutes(30.0), Duration::from_hours(0.5));
        assert_eq!(
            Duration::from_minutes(15.0).as_hours().to_bits(),
            0.25_f64.to_bits()
        );
        assert_eq!(
            Duration::from_hours(1.5).as_minutes().to_bits(),
            90.0_f64.to_bits()
        );
        // One minute is not exact in binary, but round-trips well within solver tolerances.
        assert!((Duration::from_minutes(1.0).as_minutes() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn timestamp_formats_as_utc() {
        let ts = |us| Timestamp::from_micros(us).to_string();
        assert_eq!(ts(0), "1970-01-01T00:00:00Z");
        assert_eq!(ts(-1), "1969-12-31T23:59:59.999999Z");
        assert_eq!(ts(951_782_400_000_000), "2000-02-29T00:00:00Z");
        assert_eq!(ts(1_792_977_600_500_000), "2026-10-26T01:20:00.500000Z");
    }

    #[test]
    fn timestamp_plus_duration_rounds_to_the_microsecond() {
        let t0 = Timestamp::from_micros(0);
        // 1/60 h is 59_999_999.99... us in binary, so it must round, not truncate.
        assert_eq!((t0 + Duration::from_minutes(1.0)).as_micros(), 60_000_000);
        let quarters = (0..96).fold(t0, |t, _| t + Duration::from_minutes(15.0));
        assert_eq!(quarters.as_micros(), 86_400_000_000);
        assert!(Timestamp::from_micros(1) > t0);
    }
}
