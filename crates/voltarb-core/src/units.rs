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

use std::ops::{Add, Div, Mul, Neg, Sub};

macro_rules! unit {
    ($(#[$doc:meta])* $name:ident, $unit:literal) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd)]
        pub struct $name(#[doc = concat!("Value in ", $unit, ".")] f64);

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
    };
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
    /// Duration in hours.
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
        assert_eq!(Power::new(2.0) * Duration::new(0.5), Energy::new(1.0));
        assert_eq!(Energy::new(3.0) / Duration::new(0.25), Power::new(12.0));
        assert_eq!(Energy::new(2.0) * Price::new(-10.0), Money::new(-20.0));
    }

    #[test]
    fn same_unit_operators() {
        assert_eq!(Energy::new(3.0) + Energy::new(1.5), Energy::new(4.5));
        assert_eq!(Energy::new(3.0) - Energy::new(1.5), Energy::new(1.5));
        assert_eq!(-Money::new(2.0), Money::new(-2.0));
        assert_eq!(Power::new(4.0) * 0.5, Power::new(2.0));
        assert!(Price::new(-1.0) < Price::new(0.0));
    }

    #[test]
    fn boundary_conversions() {
        assert_eq!(Duration::from(0.25), Duration::new(0.25));
        assert_eq!(Price::new(42.5).value().to_bits(), 42.5_f64.to_bits());
    }
}
