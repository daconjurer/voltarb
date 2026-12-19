//! Battery schedules: a [trajectory](crate::glossary#trajectory), its metrics and its validation.

use crate::battery::Battery;
use crate::prices::PriceSeries;
use std::ops::{Add, Sub};

use crate::units::{Duration, Energy, Money, Power, Price};

/// What the stored energy at the end of the horizon must satisfy.
///
/// See [terminal condition](crate::glossary#terminal-condition).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Terminal {
    /// End with at least the initial energy.
    #[default]
    AtLeastInitial,
    /// No constraint; an optimiser values each MWh still stored at the end at this price.
    Value(Price),
    /// End with exactly this energy.
    Exact(Energy),
}

/// A warranty limit on [equivalent full cycles](crate::glossary#equivalent-full-cycle), see [cycle cap](crate::glossary#cycle-cap).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CycleCap {
    /// At most this many cycles per 24 h, averaged over the whole series; must be finite and above zero.
    PerDay(f64),
    /// At most this many cycles over the whole series; must be finite and at least zero.
    Total(f64),
}

impl CycleCap {
    /// The cycles allowed over a series lasting `horizon`, or `None` when the cap is invalid.
    ///
    /// `PerDay` is pro rata, so cycles may bunch on some days as long as the series total fits:
    ///
    /// ```
    /// use voltarb_core::{CycleCap, Duration};
    ///
    /// let two_days = Duration::from_hours(48.0);
    /// assert_eq!(CycleCap::PerDay(1.5).budget(two_days), Some(3.0));
    /// assert_eq!(CycleCap::PerDay(1.5).budget(Duration::from_hours(12.0)), Some(0.75));
    /// assert_eq!(CycleCap::Total(2.0).budget(two_days), Some(2.0));
    /// assert_eq!(CycleCap::PerDay(0.0).budget(two_days), None);
    /// ```
    pub fn budget(self, horizon: Duration) -> Option<f64> {
        match self {
            Self::PerDay(n) if n.is_finite() && n > 0.0 => {
                Some(n * (horizon / Duration::from_hours(24.0)))
            }
            Self::Total(n) if n.is_finite() && n >= 0.0 => Some(n),
            _ => None,
        }
    }
}

/// The operating rules a schedule must follow beyond the battery's physics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Constraints {
    /// Condition on the energy stored at the end of the horizon.
    pub terminal: Terminal,
    /// Forbid charge and discharge in the same period, see [exclusive operation](crate::glossary#exclusive-operation).
    /// A single battery cannot do both, so `false` is for bounding the constraint's cost or for multi-unit sites.
    pub exclusive: bool,
    /// Optional warranty limit on cycles; `None` means no limit.
    pub cycle_cap: Option<CycleCap>,
}

impl Default for Constraints {
    fn default() -> Self {
        Self {
            terminal: Terminal::AtLeastInitial,
            exclusive: true,
            cycle_cap: None,
        }
    }
}

/// Why a trajectory could not be turned into a [`Schedule`].
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ScheduleError {
    /// `charge` or `discharge` does not have one entry per period.
    #[error("expected {periods} charge and discharge entries, got {charge} and {discharge}")]
    FlowLength {
        /// Number of periods in the price series.
        periods: usize,
        /// Number of charge entries given.
        charge: usize,
        /// Number of discharge entries given.
        discharge: usize,
    },
    /// `energy` does not have one entry per period boundary (periods + 1).
    #[error("expected {expected} energy entries (periods + 1), got {actual}")]
    EnergyLength {
        /// Number of period boundaries.
        expected: usize,
        /// Number of energy entries given.
        actual: usize,
    },
}

/// One way a schedule breaks the battery's physics or its [`Constraints`].
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Violation {
    /// The schedule and the price series have different numbers of periods.
    #[error("schedule has {schedule} periods but the price series has {prices}")]
    PeriodCount {
        /// Periods in the schedule.
        schedule: usize,
        /// Periods in the price series.
        prices: usize,
    },
    /// Charge power is negative, above the power rating, or not a number.
    #[error("charge {value:?} in period {period} is outside [0, rating]")]
    ChargeOutOfBounds {
        /// Zero-based period index.
        period: usize,
        /// The offending charge power.
        value: Power,
    },
    /// Discharge power is negative, above the power rating, or not a number.
    #[error("discharge {value:?} in period {period} is outside [0, rating]")]
    DischargeOutOfBounds {
        /// Zero-based period index.
        period: usize,
        /// The offending discharge power.
        value: Power,
    },
    /// Stored energy is outside the SoC bounds, or not a number.
    #[error("energy {value:?} at boundary {boundary} is outside the SoC bounds")]
    EnergyOutOfBounds {
        /// Zero-based period boundary index.
        boundary: usize,
        /// The offending stored energy.
        value: Energy,
    },
    /// The first energy entry is not the run's initial energy.
    #[error("initial energy is {actual:?}, expected {expected:?}")]
    InitialEnergy {
        /// The run's initial energy.
        expected: Energy,
        /// The schedule's first energy entry.
        actual: Energy,
    },
    /// Stored energy at the end of a period does not follow from the flows in it.
    #[error("energy after period {period} is {actual:?}, the energy balance gives {expected:?}")]
    EnergyBalance {
        /// Zero-based period index.
        period: usize,
        /// Energy the [energy balance](crate::glossary#energy-balance) gives.
        expected: Energy,
        /// The schedule's energy at the end of the period.
        actual: Energy,
    },
    /// Final energy is below the initial energy under [`Terminal::AtLeastInitial`].
    #[error("final energy {actual:?} is below the initial energy {initial:?}")]
    TerminalBelowInitial {
        /// The run's initial energy.
        initial: Energy,
        /// The schedule's final energy.
        actual: Energy,
    },
    /// Final energy misses the target under [`Terminal::Exact`].
    #[error("final energy {actual:?} differs from the target {target:?}")]
    TerminalNotExact {
        /// The required final energy.
        target: Energy,
        /// The schedule's final energy.
        actual: Energy,
    },
    /// Charge and discharge are both non-zero in one period under exclusive operation.
    #[error("period {period} charges {charge:?} and discharges {discharge:?} at once")]
    SimultaneousFlows {
        /// Zero-based period index.
        period: usize,
        /// Charge power in the period.
        charge: Power,
        /// Discharge power in the period.
        discharge: Power,
    },
    /// The cycle cap is invalid: `PerDay` not above zero, `Total` below zero, or either not finite.
    #[error("invalid cycle cap {cap:?}")]
    InvalidCycleCap {
        /// The invalid cap.
        cap: CycleCap,
    },
    /// The schedule uses more equivalent full cycles than the cycle cap allows over the series.
    #[error("schedule uses {cycles} cycles, the cycle cap allows {budget}")]
    CycleCapExceeded {
        /// Equivalent full cycles the schedule uses.
        cycles: f64,
        /// Equivalent full cycles the cap allows over the series.
        budget: f64,
    },
}

/// Summary figures of a trajectory, computed once by [`Schedule::new`] so they always match it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScheduleMetrics {
    /// [Gross margin](crate::glossary#gross-margin), `Σ p_t · (d_t - c_t) · Δ_t`, already net of the cost of charging.
    pub gross_margin: Money,
    /// [Degradation cost](crate::glossary#degradation-cost), `k · Σ d_t · Δ_t / η_d`: charged per MWh
    /// discharged from the cells, and non-negative.
    pub degradation: Money,
    /// Grid-side discharged energy, `Σ d_t · Δ_t`: what was delivered, `η_d` times the cell-side energy.
    pub energy_sold: Energy,
    /// [Equivalent full cycles](crate::glossary#equivalent-full-cycle), `Σ d_t · Δ_t / η_d / usable E`:
    /// cell side, so losses do not make a full swing count as less than 1.0.
    pub cycles: f64,
}

impl ScheduleMetrics {
    /// Computes every metric from the flows; the single home of these formulas.
    fn compute(
        battery: &Battery,
        prices: &PriceSeries,
        charge: &[Power],
        discharge: &[Power],
    ) -> Self {
        let periods = || {
            prices
                .prices()
                .iter()
                .zip(prices.durations())
                .zip(charge.iter().zip(discharge))
        };
        let gross_margin = periods()
            .map(|((&p, &dt), (&c, &d))| (d - c) * dt * p)
            .sum();
        let energy_sold: Energy = periods().map(|((_, &dt), (_, &d))| d * dt).sum();
        let cell_discharged = energy_sold / battery.eta_discharge();
        Self {
            gross_margin,
            degradation: cell_discharged * battery.params().degradation_cost,
            energy_sold,
            cycles: cell_discharged / battery.usable_energy(),
        }
    }

    /// [Net margin](crate::glossary#net-margin): gross margin minus degradation cost.
    pub fn net_margin(&self) -> Money {
        self.gross_margin - self.degradation
    }
}

/// A [trajectory](crate::glossary#trajectory) with its metrics.
///
/// Building one checks only the vector lengths; [`Schedule::validate`] checks the physics.
#[derive(Debug, Clone, PartialEq)]
pub struct Schedule {
    /// Grid-side charge power per period.
    charge: Vec<Power>,
    /// Grid-side discharge power per period.
    discharge: Vec<Power>,
    /// Cell-side stored energy per period boundary, periods + 1 entries.
    energy: Vec<Energy>,
    /// Metrics computed from the flows above.
    metrics: ScheduleMetrics,
}

impl Schedule {
    /// Builds a schedule over `prices`, computing its metrics.
    pub fn new(
        battery: &Battery,
        prices: &PriceSeries,
        charge: Vec<Power>,
        discharge: Vec<Power>,
        energy: Vec<Energy>,
    ) -> Result<Self, ScheduleError> {
        let periods = prices.prices().len();
        if charge.len() != periods || discharge.len() != periods {
            return Err(ScheduleError::FlowLength {
                periods,
                charge: charge.len(),
                discharge: discharge.len(),
            });
        }
        if energy.len() != periods + 1 {
            return Err(ScheduleError::EnergyLength {
                expected: periods + 1,
                actual: energy.len(),
            });
        }
        let metrics = ScheduleMetrics::compute(battery, prices, &charge, &discharge);
        Ok(Self {
            charge,
            discharge,
            energy,
            metrics,
        })
    }

    /// Grid-side charge power per period.
    pub fn charge(&self) -> &[Power] {
        &self.charge
    }

    /// Grid-side discharge power per period.
    pub fn discharge(&self) -> &[Power] {
        &self.discharge
    }

    /// Cell-side stored energy per period boundary, one more entry than there are periods.
    pub fn energy(&self) -> &[Energy] {
        &self.energy
    }

    /// Gross margin, degradation, traded volume and cycles.
    pub fn metrics(&self) -> &ScheduleMetrics {
        &self.metrics
    }

    /// Checks every physical invariant and constraint for a run that starts with `initial`
    /// stored, returning all violations found.
    ///
    /// `tol` is relative: power checks allow `tol · power rating`, energy checks `tol · capacity`,
    /// and the cycle cap `tol · max(budget, 1)` cycles.
    /// Non-finite values always violate their bound.
    ///
    /// A hand-built schedule for a lossless battery, one hour at -10: charging earns money, and
    /// charging and discharging at once is only allowed when operation is not exclusive.
    ///
    /// ```
    /// use voltarb_core::{
    ///     Battery, BatteryParams, Constraints, Currency, Duration, Energy, Money, Power, Price,
    ///     PriceSeries, Schedule, Timestamp, Violation,
    /// };
    ///
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let battery = Battery::new(BatteryParams {
    ///     capacity: Energy::new(1.0),
    ///     power: Power::new(1.0),
    ///     efficiency: 1.0,
    ///     charge_efficiency: None,
    ///     soc_min: 0.0,
    ///     soc_max: 1.0,
    ///     degradation_cost: Price::new(0.0),
    /// })?;
    /// let prices = PriceSeries::contiguous(
    ///     Timestamp::from_micros(0),
    ///     vec![Price::new(-10.0)],
    ///     vec![Duration::from_hours(1.0)],
    ///     Currency::Eur,
    /// )?;
    /// let mw = Power::new;
    /// let mwh = Energy::new;
    /// let empty = mwh(0.0);
    ///
    /// let charge = Schedule::new(
    ///     &battery,
    ///     &prices,
    ///     vec![mw(1.0)],
    ///     vec![mw(0.0)],
    ///     vec![mwh(0.0), mwh(1.0)],
    /// )?;
    /// assert_eq!(charge.metrics().gross_margin, Money::new(10.0));
    /// assert!(charge.validate(&battery, &prices, empty, &Constraints::default(), 1e-6).is_ok());
    ///
    /// let both = Schedule::new(
    ///     &battery,
    ///     &prices,
    ///     vec![mw(1.0)],
    ///     vec![mw(1.0)],
    ///     vec![mwh(0.0), mwh(0.0)],
    /// )?;
    /// let violations = both
    ///     .validate(&battery, &prices, empty, &Constraints::default(), 1e-6)
    ///     .unwrap_err();
    /// assert!(matches!(violations[..], [Violation::SimultaneousFlows { period: 0, .. }]));
    ///
    /// let relaxed = Constraints { exclusive: false, ..Constraints::default() };
    /// assert!(both.validate(&battery, &prices, empty, &relaxed, 1e-6).is_ok());
    /// # Ok(())
    /// # }
    /// ```
    pub fn validate(
        &self,
        battery: &Battery,
        prices: &PriceSeries,
        initial: Energy,
        constraints: &Constraints,
        tol: f64,
    ) -> Result<(), Vec<Violation>> {
        let periods = prices.prices().len();
        if self.charge.len() != periods {
            return Err(vec![Violation::PeriodCount {
                schedule: self.charge.len(),
                prices: periods,
            }]);
        }
        let rating = battery.params().power;
        let tol_power = rating * tol;
        let tol_energy = battery.params().capacity * tol;
        let violations: Vec<Violation> = charge_within_rating(&self.charge, rating, tol_power)
            .chain(discharge_within_rating(&self.discharge, rating, tol_power))
            .chain(energy_within_soc_bounds(&self.energy, battery, tol_energy))
            .chain(starts_at_initial_energy(&self.energy, initial, tol_energy))
            .chain(energy_balances(self, battery, prices, tol_energy))
            .chain(meets_terminal(
                &self.energy,
                initial,
                constraints.terminal,
                tol_energy,
            ))
            .chain(
                no_simultaneous_flows(&self.charge, &self.discharge, tol_power)
                    .filter(|_| constraints.exclusive),
            )
            .chain(constraints.cycle_cap.and_then(|cap| {
                within_cycle_cap(
                    self.metrics.cycles,
                    cap,
                    prices.durations().iter().copied().sum(),
                    tol,
                )
            }))
            .collect();
        if violations.is_empty() {
            Ok(())
        } else {
            Err(violations)
        }
    }
}

/// Whether `value` lies in `[low - tol, high + tol]`; false for NaN.
fn within<T: PartialOrd + Add<Output = T> + Sub<Output = T> + Copy>(
    value: T,
    low: T,
    high: T,
    tol: T,
) -> bool {
    low - tol <= value && value <= high + tol
}

/// Whether two energies agree within `tol`; false for NaN.
fn close(a: Energy, b: Energy, tol: Energy) -> bool {
    within(a, b, b, tol)
}

fn charge_within_rating(
    charge: &[Power],
    rating: Power,
    tol: Power,
) -> impl Iterator<Item = Violation> {
    charge
        .iter()
        .enumerate()
        .filter_map(move |(period, &value)| {
            (!within(value, Power::new(0.0), rating, tol))
                .then_some(Violation::ChargeOutOfBounds { period, value })
        })
}

fn discharge_within_rating(
    discharge: &[Power],
    rating: Power,
    tol: Power,
) -> impl Iterator<Item = Violation> {
    discharge
        .iter()
        .enumerate()
        .filter_map(move |(period, &value)| {
            (!within(value, Power::new(0.0), rating, tol))
                .then_some(Violation::DischargeOutOfBounds { period, value })
        })
}

fn energy_within_soc_bounds(
    energy: &[Energy],
    battery: &Battery,
    tol: Energy,
) -> impl Iterator<Item = Violation> {
    let (low, high) = (battery.energy_min(), battery.energy_max());
    energy
        .iter()
        .enumerate()
        .filter_map(move |(boundary, &value)| {
            (!within(value, low, high, tol))
                .then_some(Violation::EnergyOutOfBounds { boundary, value })
        })
}

fn starts_at_initial_energy(energy: &[Energy], initial: Energy, tol: Energy) -> Option<Violation> {
    let (expected, actual) = (initial, energy[0]);
    (!close(actual, expected, tol)).then_some(Violation::InitialEnergy { expected, actual })
}

fn energy_balances<'a>(
    schedule: &'a Schedule,
    battery: &'a Battery,
    prices: &'a PriceSeries,
    tol: Energy,
) -> impl Iterator<Item = Violation> + 'a {
    let (eta_c, eta_d) = (battery.eta_charge(), battery.eta_discharge());
    prices
        .durations()
        .iter()
        .enumerate()
        .filter_map(move |(period, &dt)| {
            let expected = schedule.energy[period] + schedule.charge[period] * dt * eta_c
                - schedule.discharge[period] * dt / eta_d;
            let actual = schedule.energy[period + 1];
            (!close(actual, expected, tol)).then_some(Violation::EnergyBalance {
                period,
                expected,
                actual,
            })
        })
}

fn meets_terminal(
    energy: &[Energy],
    initial: Energy,
    terminal: Terminal,
    tol: Energy,
) -> Option<Violation> {
    let actual = energy[energy.len() - 1];
    match terminal {
        Terminal::AtLeastInitial => {
            // Written as "holds" so NaN fails it.
            let holds = actual >= initial - tol;
            (!holds).then_some(Violation::TerminalBelowInitial { initial, actual })
        }
        Terminal::Exact(target) => {
            (!close(actual, target, tol)).then_some(Violation::TerminalNotExact { target, actual })
        }
        Terminal::Value(_) => None,
    }
}

fn no_simultaneous_flows<'a>(
    charge: &'a [Power],
    discharge: &'a [Power],
    tol: Power,
) -> impl Iterator<Item = Violation> + 'a {
    charge
        .iter()
        .zip(discharge)
        .enumerate()
        .filter_map(move |(period, (&charge, &discharge))| {
            (charge > tol && discharge > tol).then_some(Violation::SimultaneousFlows {
                period,
                charge,
                discharge,
            })
        })
}

fn within_cycle_cap(cycles: f64, cap: CycleCap, horizon: Duration, tol: f64) -> Option<Violation> {
    let Some(budget) = cap.budget(horizon) else {
        return Some(Violation::InvalidCycleCap { cap });
    };
    // Written as "holds" so NaN fails it; the floor of one cycle keeps a zero budget from demanding exact zero.
    let holds = cycles <= budget + tol * budget.max(1.0);
    (!holds).then_some(Violation::CycleCapExceeded { cycles, budget })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battery::BatteryParams;
    use crate::prices::Currency;
    use crate::units::{Duration, Timestamp};

    const TOL: f64 = 1e-9;

    /// The runs below start with 1 MWh stored.
    const INITIAL: Energy = Energy::new(1.0);

    /// 2 MWh, 1 MW, 81% round trip (so `η_c = η_d = 0.9`), SoC 0.1 to 1.0.
    fn battery() -> Battery {
        Battery::new(BatteryParams {
            capacity: Energy::new(2.0),
            power: Power::new(1.0),
            efficiency: 0.81,
            charge_efficiency: None,
            soc_min: 0.1,
            soc_max: 1.0,
            degradation_cost: Price::new(2.0),
        })
        .expect("valid battery")
    }

    /// Two one-hour periods, cheap then expensive.
    fn prices() -> PriceSeries {
        PriceSeries::contiguous(
            Timestamp::from_micros(0),
            vec![Price::new(10.0), Price::new(50.0)],
            vec![Duration::from_hours(1.0); 2],
            Currency::Gbp,
        )
        .expect("valid prices")
    }

    /// Integrates the energy balance, so only the rule a test targets can break.
    fn schedule(charge: [f64; 2], discharge: [f64; 2]) -> Schedule {
        let (b, p) = (battery(), prices());
        let (charge, discharge): (Vec<_>, Vec<_>) = (
            charge.map(Power::new).to_vec(),
            discharge.map(Power::new).to_vec(),
        );
        let mut energy = vec![INITIAL];
        for ((&c, &d), &dt) in charge.iter().zip(&discharge).zip(p.durations()) {
            let last = energy[energy.len() - 1];
            energy.push(last + c * dt * b.eta_charge() - d * dt / b.eta_discharge());
        }
        Schedule::new(&b, &p, charge, discharge, energy).expect("matching lengths")
    }

    fn violations(s: &Schedule, constraints: Constraints) -> Vec<Violation> {
        s.validate(&battery(), &prices(), INITIAL, &constraints, TOL)
            .expect_err("schedule should be invalid")
    }

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    /// Buy 1 MW for an hour, sell 0.81 MW for an hour: back to the initial 1 MWh.
    fn buy_low_sell_high() -> Schedule {
        schedule([1.0, 0.0], [0.0, 0.81])
    }

    #[test]
    fn valid_schedule_passes() {
        buy_low_sell_high()
            .validate(&battery(), &prices(), INITIAL, &Constraints::default(), TOL)
            .expect("valid schedule");
    }

    #[test]
    fn metrics_match_hand_calculation() {
        let m = *buy_low_sell_high().metrics();
        // -10 · 1 + 50 · 0.81
        assert!(approx(m.gross_margin.value(), 30.5));
        assert!(approx(m.energy_sold.value(), 0.81));
        // Cell side: 0.81 / 0.9 = 0.9 MWh, at 2 per MWh.
        assert!(approx(m.degradation.value(), 1.8));
        // 0.9 MWh over 1.8 MWh usable.
        assert!(approx(m.cycles, 0.5));
        assert!(approx(m.net_margin().value(), 28.7));
    }

    #[test]
    fn rejects_mismatched_lengths() {
        let (b, p) = (battery(), prices());
        assert_eq!(
            Schedule::new(
                &b,
                &p,
                vec![Power::new(0.0)],
                vec![Power::new(0.0); 2],
                vec![Energy::new(1.0); 3]
            ),
            Err(ScheduleError::FlowLength {
                periods: 2,
                charge: 1,
                discharge: 2
            })
        );
        assert_eq!(
            Schedule::new(
                &b,
                &p,
                vec![Power::new(0.0); 2],
                vec![Power::new(0.0); 2],
                vec![Energy::new(1.0); 2]
            ),
            Err(ScheduleError::EnergyLength {
                expected: 3,
                actual: 2
            })
        );
    }

    #[test]
    fn period_count() {
        let three = PriceSeries::contiguous(
            Timestamp::from_micros(0),
            vec![Price::new(1.0); 3],
            vec![Duration::from_hours(1.0); 3],
            Currency::Gbp,
        )
        .expect("valid prices");
        let v = buy_low_sell_high()
            .validate(&battery(), &three, INITIAL, &Constraints::default(), TOL)
            .expect_err("period count differs");
        assert_eq!(
            v,
            vec![Violation::PeriodCount {
                schedule: 2,
                prices: 3
            }]
        );
    }

    #[test]
    fn charge_out_of_bounds() {
        let v = violations(&schedule([-0.1, 0.0], [0.0, 0.0]), Constraints::default());
        assert!(v.contains(&Violation::ChargeOutOfBounds {
            period: 0,
            value: Power::new(-0.1)
        }));
    }

    #[test]
    fn non_finite_values_violate_their_bound() {
        let v = violations(
            &schedule([f64::NAN, 0.0], [0.0, 0.0]),
            Constraints::default(),
        );
        assert!(
            v.iter()
                .any(|v| matches!(v, Violation::ChargeOutOfBounds { period: 0, .. }))
        );
    }

    #[test]
    fn discharge_out_of_bounds() {
        let v = violations(&schedule([1.0, 0.0], [0.0, 1.2]), Constraints::default());
        assert!(v.contains(&Violation::DischargeOutOfBounds {
            period: 1,
            value: Power::new(1.2)
        }));
    }

    #[test]
    fn energy_out_of_bounds() {
        // Discharging 1 MW from 1 MWh draws 1.11 MWh from the cells, below the 0.2 MWh floor.
        let v = violations(&schedule([0.0, 0.0], [1.0, 0.0]), Constraints::default());
        assert!(
            v.iter()
                .any(|v| matches!(v, Violation::EnergyOutOfBounds { boundary: 1, .. }))
        );
    }

    #[test]
    fn initial_energy() {
        let s = buy_low_sell_high();
        let mut energy = s.energy().to_vec();
        energy[0] = Energy::new(1.1);
        let s = Schedule::new(
            &battery(),
            &prices(),
            s.charge().to_vec(),
            s.discharge().to_vec(),
            energy,
        )
        .expect("matching lengths");
        let v = violations(&s, Constraints::default());
        assert!(
            v.iter()
                .any(|v| matches!(v, Violation::InitialEnergy { .. }))
        );
    }

    #[test]
    fn energy_balance() {
        let s = buy_low_sell_high();
        let mut energy = s.energy().to_vec();
        energy[1] = Energy::new(1.5);
        let s = Schedule::new(
            &battery(),
            &prices(),
            s.charge().to_vec(),
            s.discharge().to_vec(),
            energy,
        )
        .expect("matching lengths");
        let v = violations(&s, Constraints::default());
        assert!(
            v.iter()
                .any(|v| matches!(v, Violation::EnergyBalance { period: 0, .. }))
        );
        assert!(
            v.iter()
                .any(|v| matches!(v, Violation::EnergyBalance { period: 1, .. }))
        );
    }

    #[test]
    fn terminal_below_initial() {
        // Sell 0.45 MW for an hour without recharging: ends at 0.5 MWh.
        let s = schedule([0.0, 0.0], [0.0, 0.45]);
        let v = violations(&s, Constraints::default());
        assert!(
            v.iter()
                .any(|v| matches!(v, Violation::TerminalBelowInitial { .. }))
        );
        // A terminal value imposes no constraint.
        let value = Constraints {
            terminal: Terminal::Value(Price::new(0.0)),
            ..Constraints::default()
        };
        s.validate(&battery(), &prices(), INITIAL, &value, TOL)
            .expect("no terminal constraint");
    }

    #[test]
    fn initial_energy_belongs_to_the_run() {
        // Idle at 0.5 MWh: valid for a run that starts there, invalid for one that starts at 1 MWh.
        let idle = Schedule::new(
            &battery(),
            &prices(),
            vec![Power::new(0.0); 2],
            vec![Power::new(0.0); 2],
            vec![Energy::new(0.5); 3],
        )
        .expect("matching lengths");
        idle.validate(
            &battery(),
            &prices(),
            Energy::new(0.5),
            &Constraints::default(),
            TOL,
        )
        .expect("starts and ends at the run's initial energy");
        let v = violations(&idle, Constraints::default());
        assert!(v.contains(&Violation::InitialEnergy {
            expected: INITIAL,
            actual: Energy::new(0.5),
        }));
        assert!(v.contains(&Violation::TerminalBelowInitial {
            initial: INITIAL,
            actual: Energy::new(0.5),
        }));
    }

    #[test]
    fn terminal_not_exact() {
        let exact = |target| Constraints {
            terminal: Terminal::Exact(Energy::new(target)),
            ..Constraints::default()
        };
        let v = violations(&buy_low_sell_high(), exact(1.5));
        assert!(
            v.iter()
                .any(|v| matches!(v, Violation::TerminalNotExact { .. }))
        );
        buy_low_sell_high()
            .validate(&battery(), &prices(), INITIAL, &exact(1.0), TOL)
            .expect("ends exactly at the target");
    }

    #[test]
    fn simultaneous_flows() {
        let s = schedule([1.0, 0.0], [0.5, 0.0]);
        let v = violations(&s, Constraints::default());
        assert!(
            v.iter()
                .any(|v| matches!(v, Violation::SimultaneousFlows { period: 0, .. }))
        );
        let relaxed = Constraints {
            exclusive: false,
            ..Constraints::default()
        };
        s.validate(&battery(), &prices(), INITIAL, &relaxed, TOL)
            .expect("allowed when not exclusive");
    }

    fn capped(cap: CycleCap) -> Constraints {
        Constraints {
            cycle_cap: Some(cap),
            ..Constraints::default()
        }
    }

    #[test]
    fn cycle_cap_exceeded() {
        // 0.5 cycles against a budget of 0.4.
        let v = violations(&buy_low_sell_high(), capped(CycleCap::Total(0.4)));
        assert_eq!(v.len(), 1);
        assert!(matches!(
            v[0],
            Violation::CycleCapExceeded { cycles, budget } if approx(cycles, 0.5) && approx(budget, 0.4)
        ));
    }

    #[test]
    fn cycle_cap_at_the_limit_passes() {
        let s = buy_low_sell_high();
        s.validate(
            &battery(),
            &prices(),
            INITIAL,
            &capped(CycleCap::Total(0.5)),
            TOL,
        )
        .expect("exactly at the cap");
        // The series lasts 2 h, so 6 cycles per day allows 6 · 2 / 24 = 0.5 cycles.
        s.validate(
            &battery(),
            &prices(),
            INITIAL,
            &capped(CycleCap::PerDay(6.0)),
            TOL,
        )
        .expect("exactly at the pro rata cap");
        let v = violations(&s, capped(CycleCap::PerDay(5.9)));
        assert!(matches!(v[..], [Violation::CycleCapExceeded { .. }]));
    }

    #[test]
    fn zero_cycle_cap_allows_only_rounding() {
        schedule([0.0, 0.0], [0.0, 0.0])
            .validate(
                &battery(),
                &prices(),
                INITIAL,
                &capped(CycleCap::Total(0.0)),
                TOL,
            )
            .expect("idle schedule uses no cycles");
        let v = violations(&buy_low_sell_high(), capped(CycleCap::Total(0.0)));
        assert!(matches!(v[..], [Violation::CycleCapExceeded { .. }]));
    }

    #[test]
    fn invalid_cycle_cap() {
        for cap in [
            CycleCap::PerDay(0.0),
            CycleCap::PerDay(-1.0),
            CycleCap::PerDay(f64::INFINITY),
            CycleCap::PerDay(f64::NAN),
            CycleCap::Total(-0.1),
            CycleCap::Total(f64::INFINITY),
            CycleCap::Total(f64::NAN),
        ] {
            let v = violations(&buy_low_sell_high(), capped(cap));
            assert!(
                matches!(v[..], [Violation::InvalidCycleCap { .. }]),
                "{cap:?} gave {v:?}"
            );
        }
    }

    #[test]
    fn cycle_budget() {
        let day = Duration::from_hours(24.0);
        assert_eq!(CycleCap::PerDay(1.5).budget(day * 2.0), Some(3.0));
        assert_eq!(CycleCap::Total(2.0).budget(day), Some(2.0));
        assert_eq!(CycleCap::Total(0.0).budget(day), Some(0.0));
        assert_eq!(CycleCap::PerDay(0.0).budget(day), None);
    }
}
