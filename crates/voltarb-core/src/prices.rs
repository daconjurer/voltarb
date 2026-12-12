//! Price series of contiguous periods, each with a start, a price and a duration.

use crate::ensure;
use crate::units::{Duration, Price, Timestamp};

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
    /// Starts, prices and durations have different lengths.
    #[error("{starts} starts, {prices} prices and {durations} durations")]
    LengthMismatch {
        /// Number of starts given.
        starts: usize,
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
    /// A start is not after the one before it: the starts are unsorted or repeat.
    #[error("period {index} starts at {start}, not after the previous start {previous}")]
    Unsorted {
        /// Zero-based index of the first period that does not start after the one before it.
        index: usize,
        /// Its start.
        start: Timestamp,
        /// The previous period's start.
        previous: Timestamp,
    },
    /// A period does not end where the next one starts: a missing period, or an overlap.
    #[error("period {index} ends at {end} but the next starts at {next_start}")]
    Gap {
        /// Zero-based index of the period whose end does not meet the next start.
        index: usize,
        /// Its end: its start plus its duration.
        end: Timestamp,
        /// The next period's start.
        next_start: Timestamp,
    },
}

/// Prices with the start and duration of each [period](crate::glossary#period), so mixed
/// 60/30/15-minute resolution is supported. Periods are contiguous: each ends exactly where the
/// next starts, so a missing period is an error rather than a longer period. Negative prices are
/// valid.
#[derive(Debug, Clone, PartialEq)]
pub struct PriceSeries {
    /// Start of each period, in UTC.
    starts: Vec<Timestamp>,
    /// Price of each period.
    prices: Vec<Price>,
    /// Duration of each period, same length as `prices`.
    durations: Vec<Duration>,
    /// Currency of every price.
    currency: Currency,
}

impl PriceSeries {
    /// Validates and builds a series from each period's start, returning the first problem found.
    ///
    /// Each period must end, at its start plus its duration rounded to the microsecond, exactly
    /// where the next one starts. An hourly period followed by two quarter-hours, then the same
    /// periods with the first quarter-hour missing:
    ///
    /// ```
    /// use voltarb_core::{Currency, Duration, Price, PriceError, PriceSeries, Timestamp};
    ///
    /// let at = |minutes: i64| Timestamp::from_micros(minutes * 60_000_000);
    /// let (hour, quarter) = (Duration::from_minutes(60.0), Duration::from_minutes(15.0));
    /// let prices = vec![Price::new(55.0), Price::new(-3.5), Price::new(12.0)];
    /// let starts = vec![at(0), at(60), at(75)];
    /// let durations = vec![hour, quarter, quarter];
    /// assert!(PriceSeries::new(starts, prices, durations, Currency::Eur).is_ok());
    ///
    /// let gap = PriceSeries::new(
    ///     vec![at(0), at(75)],
    ///     vec![Price::new(55.0), Price::new(12.0)],
    ///     vec![hour, quarter],
    ///     Currency::Eur,
    /// );
    /// assert_eq!(
    ///     gap,
    ///     Err(PriceError::Gap { index: 0, end: at(60), next_start: at(75) })
    /// );
    /// ```
    pub fn new(
        starts: Vec<Timestamp>,
        prices: Vec<Price>,
        durations: Vec<Duration>,
        currency: Currency,
    ) -> Result<Self, PriceError> {
        is_not_empty(&prices)?;
        lengths_match(&starts, &prices, &durations)?;
        prices_are_finite(&prices)?;
        durations_are_finite_and_positive(&durations)?;
        starts_are_sorted(&starts)?;
        periods_are_contiguous(&starts, &durations)?;
        Ok(Self {
            starts,
            prices,
            durations,
            currency,
        })
    }

    /// Builds a series whose periods are laid end to end from `start`, so it has no gaps.
    ///
    /// ```
    /// use voltarb_core::{Currency, Duration, Price, PriceSeries, Timestamp};
    ///
    /// let start = Timestamp::from_micros(1_780_304_400_000_000); // 2026-06-01T09:00:00Z
    /// let series = PriceSeries::contiguous(
    ///     start,
    ///     vec![Price::new(55.0), Price::new(-3.5)],
    ///     vec![Duration::from_hours(1.0); 2],
    ///     Currency::Gbp,
    /// )?;
    /// assert_eq!(series.end().to_string(), "2026-06-01T11:00:00Z");
    /// # Ok::<(), voltarb_core::PriceError>(())
    /// ```
    pub fn contiguous(
        start: Timestamp,
        prices: Vec<Price>,
        durations: Vec<Duration>,
        currency: Currency,
    ) -> Result<Self, PriceError> {
        let starts = durations
            .iter()
            .scan(start, |next, &d| {
                let this = *next;
                *next = this + d;
                Some(this)
            })
            .collect();
        Self::new(starts, prices, durations, currency)
    }

    /// Start of each period, in UTC.
    pub fn starts(&self) -> &[Timestamp] {
        &self.starts
    }

    /// End of the last period: its start plus its duration.
    pub fn end(&self) -> Timestamp {
        // `new` rejects empty series, so both vectors have a last element.
        self.starts[self.starts.len() - 1] + self.durations[self.durations.len() - 1]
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

fn lengths_match(
    starts: &[Timestamp],
    prices: &[Price],
    durations: &[Duration],
) -> Result<(), PriceError> {
    ensure(
        starts.len() == prices.len() && prices.len() == durations.len(),
        || PriceError::LengthMismatch {
            starts: starts.len(),
            prices: prices.len(),
            durations: durations.len(),
        },
    )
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

fn starts_are_sorted(starts: &[Timestamp]) -> Result<(), PriceError> {
    starts
        .windows(2)
        .position(|w| w[1] <= w[0])
        .map_or(Ok(()), |i| {
            Err(PriceError::Unsorted {
                index: i + 1,
                start: starts[i + 1],
                previous: starts[i],
            })
        })
}

fn periods_are_contiguous(starts: &[Timestamp], durations: &[Duration]) -> Result<(), PriceError> {
    starts
        .windows(2)
        .zip(durations)
        .position(|(w, &d)| w[0] + d != w[1])
        .map_or(Ok(()), |index| {
            Err(PriceError::Gap {
                index,
                end: starts[index] + durations[index],
                next_start: starts[index + 1],
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const T0: Timestamp = Timestamp::from_micros(1_780_304_400_000_000); // 2026-06-01T09:00:00Z

    fn series(prices: &[f64], durations: &[f64]) -> Result<PriceSeries, PriceError> {
        PriceSeries::contiguous(
            T0,
            prices.iter().copied().map(Price::new).collect(),
            durations
                .iter()
                .copied()
                .map(Duration::from_hours)
                .collect(),
            Currency::Gbp,
        )
    }

    /// A series from explicit starts in minutes after `T0`, all at `price` 1.
    fn at_minutes(starts: &[i64], minutes: &[f64]) -> Result<PriceSeries, PriceError> {
        PriceSeries::new(
            starts.iter().map(|&m| minute(m)).collect(),
            vec![Price::new(1.0); minutes.len()],
            minutes
                .iter()
                .copied()
                .map(Duration::from_minutes)
                .collect(),
            Currency::Gbp,
        )
    }

    fn minute(m: i64) -> Timestamp {
        Timestamp::from_micros(T0.as_micros() + m * 60_000_000)
    }

    #[test]
    fn accepts_mixed_resolution_and_negative_prices() {
        let s = series(&[50.0, -10.0, 0.0], &[1.0, 0.5, 0.25]).expect("valid series");
        assert_eq!(s.prices()[1], Price::new(-10.0));
        assert_eq!(s.durations()[2], Duration::from_minutes(15.0));
        assert_eq!(s.starts(), [minute(0), minute(60), minute(90)]);
        assert_eq!(s.end(), minute(105));
        assert_eq!(s.currency(), Currency::Gbp);
    }

    #[test]
    fn accepts_contiguous_explicit_starts() {
        let hourly_then_quarters = at_minutes(&[0, 60, 120, 135], &[60.0, 60.0, 15.0, 15.0]);
        assert_eq!(hourly_then_quarters.map(|s| s.end()), Ok(minute(150)));
        let quarters: Vec<i64> = (0..96).map(|q| q * 15).collect();
        assert!(at_minutes(&quarters, &[15.0; 96]).is_ok());
    }

    #[test]
    fn rejects_gaps_and_overlaps() {
        // 10:00 is missing from an hourly series.
        assert_eq!(
            at_minutes(&[0, 60, 180], &[60.0; 3]),
            Err(PriceError::Gap {
                index: 1,
                end: minute(120),
                next_start: minute(180)
            })
        );
        // The first quarter-hour after the switch from hourly is missing.
        assert_eq!(
            at_minutes(&[0, 75], &[60.0, 15.0]),
            Err(PriceError::Gap {
                index: 0,
                end: minute(60),
                next_start: minute(75)
            })
        );
        // An hourly period overlapping the next start is the same error.
        assert_eq!(
            at_minutes(&[0, 30], &[60.0, 30.0]),
            Err(PriceError::Gap {
                index: 0,
                end: minute(60),
                next_start: minute(30)
            })
        );
    }

    #[test]
    fn rejects_unsorted_and_repeated_starts() {
        for starts in [[0, 60, 60], [0, 60, 30]] {
            assert_eq!(
                at_minutes(&starts, &[60.0; 3]),
                Err(PriceError::Unsorted {
                    index: 2,
                    start: minute(starts[2]),
                    previous: minute(60)
                })
            );
        }
    }

    #[test]
    fn errors_name_the_times_in_utc() {
        let gap = at_minutes(&[0, 120], &[60.0; 2]).expect_err("10:00 is missing");
        assert_eq!(
            gap.to_string(),
            "period 0 ends at 2026-06-01T10:00:00Z but the next starts at 2026-06-01T11:00:00Z"
        );
    }

    #[test]
    fn rejects_invalid_input() {
        assert_eq!(series(&[], &[]), Err(PriceError::Empty));
        assert_eq!(
            series(&[1.0, 2.0], &[1.0]),
            Err(PriceError::LengthMismatch {
                starts: 1,
                prices: 2,
                durations: 1
            })
        );
        assert_eq!(
            at_minutes(&[0], &[60.0, 60.0]),
            Err(PriceError::LengthMismatch {
                starts: 1,
                prices: 2,
                durations: 2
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

    proptest! {
        /// Periods laid end to end always pass, and dropping any interior period leaves a gap.
        #[test]
        fn removing_an_interior_period_is_a_gap(
            minutes in prop::collection::vec(prop_oneof![Just(15.0), Just(30.0), Just(60.0)], 3..48),
            pick in any::<prop::sample::Index>(),
        ) {
            let durations: Vec<Duration> = minutes.iter().copied().map(Duration::from_minutes).collect();
            let full = PriceSeries::contiguous(
                T0, vec![Price::new(1.0); durations.len()], durations.clone(), Currency::Eur,
            ).expect("contiguous by construction");
            let drop = 1 + pick.index(durations.len() - 2);
            let mut starts = full.starts().to_vec();
            let mut kept = durations;
            starts.remove(drop);
            kept.remove(drop);
            let gapped = PriceSeries::new(
                starts, vec![Price::new(1.0); kept.len()], kept, Currency::Eur,
            );
            prop_assert!(
                matches!(gapped, Err(PriceError::Gap { index, .. }) if index == drop - 1),
                "{gapped:?}",
            );
        }
    }
}
