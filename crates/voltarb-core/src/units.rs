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
}
