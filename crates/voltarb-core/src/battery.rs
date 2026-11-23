//! Validated battery parameters.

use crate::ensure;
use crate::units::{Energy, Power, Price};

/// Raw battery parameters, validated by [`Battery::new`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BatteryParams {
    /// Nameplate [capacity](crate::glossary#capacity), `> 0`.
    pub capacity: Energy,
    /// [Power rating](crate::glossary#power-rating) for both charge and discharge, `> 0`: the PCS
    /// rating at the grid connection.
    pub power: Power,
    /// [Round-trip efficiency](crate::glossary#round-trip-efficiency) in `(0, 1]`: AC to AC at the
    /// grid connection, so it includes PCS losses.
    pub efficiency: f64,
    /// Charge efficiency `η_c` in `[efficiency, 1]`; `None` splits `efficiency` evenly.
    /// The discharge efficiency is derived as `efficiency / η_c`, see
    /// [round-trip efficiency](crate::glossary#round-trip-efficiency).
    ///
    /// Capacity and the SoC bounds are cell side. If `capacity` is quoted as energy delivered at
    /// the grid connection, set `charge_efficiency = efficiency`: all losses then fall on charge,
    /// `η_d = 1`, and a full swing delivers exactly the usable capacity.
    pub charge_efficiency: Option<f64>,
    /// Lower [SoC](crate::glossary#soc) bound, `0 <= soc_min < soc_max`.
    pub soc_min: f64,
    /// Upper [SoC](crate::glossary#soc) bound, `soc_min < soc_max <= 1`.
    pub soc_max: f64,
    /// [SoC](crate::glossary#soc) at the start of the horizon, within `[soc_min, soc_max]`.
    pub soc_initial: f64,
    /// [Degradation cost](crate::glossary#degradation-cost) per MWh discharged from the cells, `>= 0`.
    pub degradation_cost: Price,
}

/// Why a [`BatteryParams`] was rejected by [`Battery::new`].
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum BatteryError {
    /// The named parameter is NaN or infinite.
    #[error("{0} must be finite")]
    NonFinite(&'static str),
    /// Capacity is zero or negative.
    #[error("capacity must be positive, got {0} MWh")]
    NonPositiveCapacity(f64),
    /// Power rating is zero or negative.
    #[error("power must be positive, got {0} MW")]
    NonPositivePower(f64),
    /// Round-trip efficiency is outside `(0, 1]`.
    #[error("efficiency must be in (0, 1], got {0}")]
    Efficiency(f64),
    /// Charge efficiency is outside `[efficiency, 1]`, which would put the discharge efficiency
    /// outside `(0, 1]`.
    #[error("charge_efficiency must be in [efficiency, 1], got {0}")]
    ChargeEfficiency(f64),
    /// SoC bounds violate `0 <= soc_min < soc_max <= 1`.
    #[error(
        "SoC bounds must satisfy 0 <= soc_min < soc_max <= 1, got soc_min={soc_min}, soc_max={soc_max}"
    )]
    SocBounds {
        /// The rejected lower bound.
        soc_min: f64,
        /// The rejected upper bound.
        soc_max: f64,
    },
    /// Initial SoC is outside `[soc_min, soc_max]`.
    #[error("soc_initial must be within [soc_min, soc_max], got {0}")]
    SocInitial(f64),
    /// Degradation cost is negative.
    #[error("degradation cost must be non-negative, got {0}")]
    NegativeDegradationCost(f64),
}

/// A battery whose parameters are known to be physically valid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Battery {
    /// The parameters, validated on construction.
    params: BatteryParams,
}

impl Battery {
    /// Validates `params`, returning the first rule they break.
    pub fn new(params: BatteryParams) -> Result<Self, BatteryError> {
        all_finite(&params)?;
        capacity_is_positive(params.capacity)?;
        power_is_positive(params.power)?;
        efficiency_is_in_unit_interval(params.efficiency)?;
        charge_efficiency_is_within_efficiency_and_one(&params)?;
        soc_bounds_are_ordered_within_unit_interval(params.soc_min, params.soc_max)?;
        soc_initial_is_within_bounds(&params)?;
        degradation_cost_is_non_negative(params.degradation_cost)?;
        Ok(Self { params })
    }

    /// The validated parameters.
    pub fn params(&self) -> &BatteryParams {
        &self.params
    }

    /// Charge efficiency `η_c`: `charge_efficiency` when set, otherwise `√η_rt`.
    ///
    /// See [round-trip efficiency](crate::glossary#round-trip-efficiency).
    pub fn eta_charge(&self) -> f64 {
        self.params
            .charge_efficiency
            .unwrap_or_else(|| self.params.efficiency.sqrt())
    }

    /// Discharge efficiency `η_d = η_rt / η_c`, so `η_c · η_d = η_rt` always holds.
    ///
    /// See [round-trip efficiency](crate::glossary#round-trip-efficiency).
    pub fn eta_discharge(&self) -> f64 {
        self.params.efficiency / self.eta_charge()
    }

    /// Lowest allowed stored energy, `soc_min · capacity`.
    pub fn energy_min(&self) -> Energy {
        self.params.capacity * self.params.soc_min
    }

    /// Highest allowed stored energy, `soc_max · capacity`.
    pub fn energy_max(&self) -> Energy {
        self.params.capacity * self.params.soc_max
    }

    /// Stored energy at the start of the horizon, `soc_initial · capacity`.
    pub fn energy_initial(&self) -> Energy {
        self.params.capacity * self.params.soc_initial
    }

    /// [Usable capacity](crate::glossary#usable-capacity), `energy_max - energy_min`.
    pub fn usable_energy(&self) -> Energy {
        self.energy_max() - self.energy_min()
    }
}

fn all_finite(p: &BatteryParams) -> Result<(), BatteryError> {
    [
        ("capacity", p.capacity.value()),
        ("power", p.power.value()),
        ("efficiency", p.efficiency),
        ("charge_efficiency", p.charge_efficiency.unwrap_or(1.0)),
        ("soc_min", p.soc_min),
        ("soc_max", p.soc_max),
        ("soc_initial", p.soc_initial),
        ("degradation_cost", p.degradation_cost.value()),
    ]
    .into_iter()
    .find(|(_, value)| !value.is_finite())
    .map_or(Ok(()), |(name, _)| Err(BatteryError::NonFinite(name)))
}

fn capacity_is_positive(capacity: Energy) -> Result<(), BatteryError> {
    ensure(capacity.value() > 0.0, || {
        BatteryError::NonPositiveCapacity(capacity.value())
    })
}

fn power_is_positive(power: Power) -> Result<(), BatteryError> {
    ensure(power.value() > 0.0, || {
        BatteryError::NonPositivePower(power.value())
    })
}

/// Above 1 the battery would create energy, and the optimiser would cycle it forever; at 0 every
/// discharge would divide by zero.
fn efficiency_is_in_unit_interval(efficiency: f64) -> Result<(), BatteryError> {
    ensure(efficiency > 0.0 && efficiency <= 1.0, || {
        BatteryError::Efficiency(efficiency)
    })
}

/// Charging cannot store more than was bought, so `η_c ≤ 1`. Below `efficiency`, the derived
/// `η_d = efficiency / η_c` would exceed 1 and discharging would deliver more than leaves the cells.
fn charge_efficiency_is_within_efficiency_and_one(p: &BatteryParams) -> Result<(), BatteryError> {
    p.charge_efficiency.map_or(Ok(()), |eta_c| {
        ensure((p.efficiency..=1.0).contains(&eta_c), || {
            BatteryError::ChargeEfficiency(eta_c)
        })
    })
}

/// Strictly ordered so usable capacity is above zero: cycles divide by it.
fn soc_bounds_are_ordered_within_unit_interval(
    soc_min: f64,
    soc_max: f64,
) -> Result<(), BatteryError> {
    ensure(
        0.0 <= soc_min && soc_min < soc_max && soc_max <= 1.0,
        || BatteryError::SocBounds { soc_min, soc_max },
    )
}

/// Every schedule starts at this energy, so outside the bounds none would be feasible.
fn soc_initial_is_within_bounds(p: &BatteryParams) -> Result<(), BatteryError> {
    ensure((p.soc_min..=p.soc_max).contains(&p.soc_initial), || {
        BatteryError::SocInitial(p.soc_initial)
    })
}

/// A negative cost would pay the battery to cycle, so the optimiser would discharge for its own
/// sake, even at a loss on prices.
fn degradation_cost_is_non_negative(cost: Price) -> Result<(), BatteryError> {
    ensure(cost.value() >= 0.0, || {
        BatteryError::NegativeDegradationCost(cost.value())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> BatteryParams {
        BatteryParams {
            capacity: Energy::new(2.0),
            power: Power::new(1.0),
            efficiency: 0.81,
            charge_efficiency: None,
            soc_min: 0.1,
            soc_max: 0.9,
            soc_initial: 0.5,
            degradation_cost: Price::new(2.0),
        }
    }

    fn err(f: impl FnOnce(&mut BatteryParams)) -> BatteryError {
        let mut p = params();
        f(&mut p);
        Battery::new(p).expect_err("params should be rejected")
    }

    #[test]
    fn derived_values() {
        let b = Battery::new(params()).expect("valid params");
        assert!((b.eta_charge() - 0.9).abs() < 1e-12);
        assert!((b.eta_discharge() - 0.9).abs() < 1e-12);
        assert!((b.energy_min().value() - 0.2).abs() < 1e-12);
        assert!((b.energy_max().value() - 1.8).abs() < 1e-12);
        assert!((b.energy_initial().value() - 1.0).abs() < 1e-12);
        assert!((b.usable_energy().value() - 1.6).abs() < 1e-12);
    }

    #[test]
    fn charge_efficiency_sets_the_split() {
        let with = |eta_c| {
            Battery::new(BatteryParams {
                charge_efficiency: eta_c,
                ..params()
            })
            .expect("valid params")
        };
        let even = with(None);
        assert!((even.eta_charge() - 0.9).abs() < 1e-12);
        assert!((even.eta_discharge() - 0.9).abs() < 1e-12);
        let skewed = with(Some(0.95));
        assert!((skewed.eta_charge() - 0.95).abs() < 1e-12);
        assert!((skewed.eta_discharge() - 0.81 / 0.95).abs() < 1e-12);
        let all_on_charge = with(Some(0.81));
        assert!((all_on_charge.eta_discharge() - 1.0).abs() < 1e-12);
        let lossless_charge = with(Some(1.0));
        assert!((lossless_charge.eta_discharge() - 0.81).abs() < 1e-12);
    }

    #[test]
    fn accepts_boundary_values() {
        let mut p = params();
        p.efficiency = 1.0;
        p.soc_min = 0.0;
        p.soc_max = 1.0;
        p.soc_initial = 0.0;
        p.degradation_cost = Price::new(0.0);
        Battery::new(p).expect("boundary values are valid");
    }

    #[test]
    fn rejects_non_finite() {
        assert_eq!(
            err(|p| p.capacity = Energy::new(f64::NAN)),
            BatteryError::NonFinite("capacity")
        );
        assert_eq!(
            err(|p| p.power = Power::new(f64::INFINITY)),
            BatteryError::NonFinite("power")
        );
        assert_eq!(
            err(|p| p.efficiency = f64::NAN),
            BatteryError::NonFinite("efficiency")
        );
        assert_eq!(
            err(|p| p.charge_efficiency = Some(f64::NAN)),
            BatteryError::NonFinite("charge_efficiency")
        );
        assert_eq!(
            err(|p| p.soc_min = f64::NAN),
            BatteryError::NonFinite("soc_min")
        );
        assert_eq!(
            err(|p| p.soc_max = f64::NAN),
            BatteryError::NonFinite("soc_max")
        );
        assert_eq!(
            err(|p| p.soc_initial = f64::NAN),
            BatteryError::NonFinite("soc_initial")
        );
        assert_eq!(
            err(|p| p.degradation_cost = Price::new(f64::NEG_INFINITY)),
            BatteryError::NonFinite("degradation_cost")
        );
    }

    #[test]
    fn rejects_out_of_range() {
        assert_eq!(
            err(|p| p.capacity = Energy::new(0.0)),
            BatteryError::NonPositiveCapacity(0.0)
        );
        assert_eq!(
            err(|p| p.power = Power::new(-1.0)),
            BatteryError::NonPositivePower(-1.0)
        );
        assert_eq!(err(|p| p.efficiency = 0.0), BatteryError::Efficiency(0.0));
        assert_eq!(err(|p| p.efficiency = 1.1), BatteryError::Efficiency(1.1));
        assert_eq!(
            err(|p| p.charge_efficiency = Some(0.8)),
            BatteryError::ChargeEfficiency(0.8)
        );
        assert_eq!(
            err(|p| p.charge_efficiency = Some(1.01)),
            BatteryError::ChargeEfficiency(1.01)
        );
        for (soc_min, soc_max) in [(-0.1, 0.9), (0.5, 0.5), (0.6, 0.4), (0.1, 1.1)] {
            assert_eq!(
                err(|p| {
                    p.soc_min = soc_min;
                    p.soc_max = soc_max;
                }),
                BatteryError::SocBounds { soc_min, soc_max }
            );
        }
        assert_eq!(
            err(|p| p.soc_initial = 0.05),
            BatteryError::SocInitial(0.05)
        );
        assert_eq!(
            err(|p| p.soc_initial = 0.95),
            BatteryError::SocInitial(0.95)
        );
        assert_eq!(
            err(|p| p.degradation_cost = Price::new(-0.5)),
            BatteryError::NegativeDegradationCost(-0.5)
        );
    }
}
