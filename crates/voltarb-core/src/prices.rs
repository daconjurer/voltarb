//! Price series with per-period durations.

use crate::units::{Duration, Price};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Currency {
    Eur,
    Gbp,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PriceError {
    #[error("price series is empty")]
    Empty,
    #[error("{prices} prices but {durations} durations")]
    LengthMismatch { prices: usize, durations: usize },
    #[error("price at period {index} is not finite: {value}")]
    NonFinitePrice { index: usize, value: f64 },
    #[error("duration at period {index} must be finite and positive, got {value} h")]
    InvalidDuration { index: usize, value: f64 },
}

/// Prices with the duration of each period, so mixed 60/30/15-minute resolution is supported.
/// Negative prices are valid.
#[derive(Debug, Clone, PartialEq)]
pub struct PriceSeries {
    prices: Vec<Price>,
    durations: Vec<Duration>,
    currency: Currency,
}

impl PriceSeries {
    pub fn new(
        prices: Vec<Price>,
        durations: Vec<Duration>,
        currency: Currency,
    ) -> Result<Self, PriceError> {
        if prices.is_empty() {
            return Err(PriceError::Empty);
        }
        if prices.len() != durations.len() {
            return Err(PriceError::LengthMismatch {
                prices: prices.len(),
                durations: durations.len(),
            });
        }
        if let Some((index, p)) = prices
            .iter()
            .enumerate()
            .find(|(_, p)| !p.value().is_finite())
        {
            return Err(PriceError::NonFinitePrice {
                index,
                value: p.value(),
            });
        }
        if let Some((index, d)) = durations
            .iter()
            .enumerate()
            .find(|(_, d)| !d.value().is_finite() || d.value() <= 0.0)
        {
            return Err(PriceError::InvalidDuration {
                index,
                value: d.value(),
            });
        }
        Ok(Self {
            prices,
            durations,
            currency,
        })
    }

    pub fn prices(&self) -> &[Price] {
        &self.prices
    }

    pub fn durations(&self) -> &[Duration] {
        &self.durations
    }

    pub fn currency(&self) -> Currency {
        self.currency
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(prices: &[f64], durations: &[f64]) -> Result<PriceSeries, PriceError> {
        PriceSeries::new(
            prices.iter().copied().map(Price::new).collect(),
            durations.iter().copied().map(Duration::new).collect(),
            Currency::Gbp,
        )
    }

    #[test]
    fn accepts_mixed_resolution_and_negative_prices() {
        let s = series(&[50.0, -10.0, 0.0], &[1.0, 0.5, 0.25]).expect("valid series");
        assert_eq!(s.prices()[1], Price::new(-10.0));
        assert_eq!(s.durations()[2], Duration::new(0.25));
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
