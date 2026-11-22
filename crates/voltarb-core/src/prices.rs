//! Price series with per-period durations.

use crate::ensure;
use crate::units::{Duration, Price};

/// Currency of a [`PriceSeries`]; never mixed within one run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Currency {
    /// Euro, for continental bidding zones.
    Eur,
    /// Pound sterling, for GB.
    Gbp,
}

/// Why input was rejected by [`PriceSeries::new`].
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PriceError {
    /// No periods were given.
    #[error("price series is empty")]
    Empty,
    /// Prices and durations have different lengths.
    #[error("{prices} prices but {durations} durations")]
    LengthMismatch {
        /// Number of prices given.
        prices: usize,
        /// Number of durations given.
        durations: usize,
    },
    /// A price is NaN or infinite.
    #[error("price at period {index} is not finite: {value}")]
    NonFinitePrice {
        /// Zero-based period index of the first offending price.
        index: usize,
        /// The offending price.
        value: f64,
    },
    /// A duration is NaN, infinite, zero or negative.
    #[error("duration at period {index} must be finite and positive, got {value} h")]
    InvalidDuration {
        /// Zero-based period index of the first offending duration.
        index: usize,
        /// The offending duration in hours.
        value: f64,
    },
}

/// Prices with the duration of each [period](crate::glossary#period), so mixed 60/30/15-minute resolution is supported.
/// Negative prices are valid.
#[derive(Debug, Clone, PartialEq)]
pub struct PriceSeries {
    /// Price of each period.
    prices: Vec<Price>,
    /// Duration of each period, same length as `prices`.
    durations: Vec<Duration>,
    /// Currency of every price.
    currency: Currency,
}

impl PriceSeries {
    /// Validates and builds a series, returning the first problem found.
    ///
    /// An hourly period followed by two quarter-hours, then a rejected price:
    ///
    /// ```
    /// use voltarb_core::{Currency, Duration, Price, PriceError, PriceSeries};
    ///
    /// let prices = vec![Price::new(55.0), Price::new(-3.5), Price::new(12.0)];
    /// let durations = vec![
    ///     Duration::from_minutes(60.0),
    ///     Duration::from_minutes(15.0),
    ///     Duration::from_minutes(15.0),
    /// ];
    /// assert!(PriceSeries::new(prices, durations.clone(), Currency::Eur).is_ok());
    ///
    /// let bad = vec![Price::new(55.0), Price::new(f64::NAN), Price::new(12.0)];
    /// assert!(matches!(
    ///     PriceSeries::new(bad, durations, Currency::Eur),
    ///     Err(PriceError::NonFinitePrice { index: 1, .. })
    /// ));
    /// ```
    pub fn new(
        prices: Vec<Price>,
        durations: Vec<Duration>,
        currency: Currency,
    ) -> Result<Self, PriceError> {
        is_not_empty(&prices)?;
        lengths_match(&prices, &durations)?;
        prices_are_finite(&prices)?;
        durations_are_finite_and_positive(&durations)?;
        Ok(Self {
            prices,
            durations,
            currency,
        })
    }

    /// Price of each period.
    pub fn prices(&self) -> &[Price] {
        &self.prices
    }

    /// Duration of each period.
    pub fn durations(&self) -> &[Duration] {
        &self.durations
    }

    /// Currency of every price.
    pub fn currency(&self) -> Currency {
        self.currency
    }
}

fn is_not_empty(prices: &[Price]) -> Result<(), PriceError> {
    ensure(!prices.is_empty(), || PriceError::Empty)
}

fn lengths_match(prices: &[Price], durations: &[Duration]) -> Result<(), PriceError> {
    ensure(prices.len() == durations.len(), || {
        PriceError::LengthMismatch {
            prices: prices.len(),
            durations: durations.len(),
        }
    })
}

fn prices_are_finite(prices: &[Price]) -> Result<(), PriceError> {
    prices
        .iter()
        .enumerate()
        .find(|(_, p)| !p.value().is_finite())
        .map_or(Ok(()), |(index, p)| {
            Err(PriceError::NonFinitePrice {
                index,
                value: p.value(),
            })
        })
}

fn durations_are_finite_and_positive(durations: &[Duration]) -> Result<(), PriceError> {
    durations
        .iter()
        .enumerate()
        .find(|(_, d)| !(d.as_hours().is_finite() && d.as_hours() > 0.0))
        .map_or(Ok(()), |(index, d)| {
            Err(PriceError::InvalidDuration {
                index,
                value: d.as_hours(),
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(prices: &[f64], durations: &[f64]) -> Result<PriceSeries, PriceError> {
        PriceSeries::new(
            prices.iter().copied().map(Price::new).collect(),
            durations
                .iter()
                .copied()
                .map(Duration::from_hours)
                .collect(),
            Currency::Gbp,
        )
    }

    #[test]
    fn accepts_mixed_resolution_and_negative_prices() {
        let s = series(&[50.0, -10.0, 0.0], &[1.0, 0.5, 0.25]).expect("valid series");
        assert_eq!(s.prices()[1], Price::new(-10.0));
        assert_eq!(s.durations()[2], Duration::from_minutes(15.0));
        assert_eq!(s.currency(), Currency::Gbp);
    }

    #[test]
    fn rejects_invalid_input() {
        assert_eq!(series(&[], &[]), Err(PriceError::Empty));
        assert_eq!(
            series(&[1.0, 2.0], &[1.0]),
            Err(PriceError::LengthMismatch {
                prices: 2,
                durations: 1
            })
        );
        assert_eq!(
            series(&[1.0, f64::INFINITY], &[1.0, 1.0]),
            Err(PriceError::NonFinitePrice {
                index: 1,
                value: f64::INFINITY
            })
        );
        for bad in [0.0, -0.5, f64::INFINITY] {
            assert_eq!(
                series(&[1.0, 2.0], &[1.0, bad]),
                Err(PriceError::InvalidDuration {
                    index: 1,
                    value: bad
                })
            );
        }
        // NaN never compares equal, so match on the variant.
        assert!(matches!(
            series(&[f64::NAN], &[1.0]),
            Err(PriceError::NonFinitePrice { index: 0, .. })
        ));
        assert!(matches!(
            series(&[1.0], &[f64::NAN]),
            Err(PriceError::InvalidDuration { index: 0, .. })
        ));
    }
}
