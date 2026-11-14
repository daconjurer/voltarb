//! Validated battery parameters.

use crate::units::{Energy, Power, Price};

/// Raw battery parameters, validated by [`Battery::new`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BatteryParams {
    pub capacity: Energy,
    pub power: Power,
    /// Round-trip efficiency in (0, 1].
    pub efficiency: f64,
    /// Lower SoC bound as a fraction of capacity.
    pub soc_min: f64,
    /// Upper SoC bound as a fraction of capacity.
    pub soc_max: f64,
    /// Initial SoC as a fraction of capacity.
    pub soc_initial: f64,
    /// Cost per MWh discharged from the cells (cell side).
    pub degradation_cost: Price,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum BatteryError {
    #[error("{0} must be finite")]
    NonFinite(&'static str),
    #[error("capacity must be positive, got {0} MWh")]
    NonPositiveCapacity(f64),
    #[error("power must be positive, got {0} MW")]
    NonPositivePower(f64),
    #[error("efficiency must be in (0, 1], got {0}")]
    Efficiency(f64),
    #[error(
        "SoC bounds must satisfy 0 <= soc_min < soc_max <= 1, got soc_min={soc_min}, soc_max={soc_max}"
    )]
    SocBounds { soc_min: f64, soc_max: f64 },
    #[error("soc_initial must be within [soc_min, soc_max], got {0}")]
    SocInitial(f64),
    #[error("degradation cost must be non-negative, got {0}")]
    NegativeDegradationCost(f64),
}

/// A battery whose parameters are known to be physically valid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Battery {
    params: BatteryParams,
}

impl Battery {
    pub fn new(params: BatteryParams) -> Result<Self, BatteryError> {
        let p = params;
        for (name, value) in [
            ("capacity", p.capacity.value()),
            ("power", p.power.value()),
            ("efficiency", p.efficiency),
            ("soc_min", p.soc_min),
            ("soc_max", p.soc_max),
            ("soc_initial", p.soc_initial),
            ("degradation_cost", p.degradation_cost.value()),
        ] {
            if !value.is_finite() {
                return Err(BatteryError::NonFinite(name));
            }
        }
        if p.capacity.value() <= 0.0 {
            return Err(BatteryError::NonPositiveCapacity(p.capacity.value()));
        }
        if p.power.value() <= 0.0 {
            return Err(BatteryError::NonPositivePower(p.power.value()));
        }
        if p.efficiency <= 0.0 || p.efficiency > 1.0 {
            return Err(BatteryError::Efficiency(p.efficiency));
        }
        if p.soc_min < 0.0 || p.soc_min >= p.soc_max || p.soc_max > 1.0 {
            return Err(BatteryError::SocBounds {
                soc_min: p.soc_min,
                soc_max: p.soc_max,
            });
        }
        if p.soc_initial < p.soc_min || p.soc_initial > p.soc_max {
            return Err(BatteryError::SocInitial(p.soc_initial));
        }
        if p.degradation_cost.value() < 0.0 {
            return Err(BatteryError::NegativeDegradationCost(
                p.degradation_cost.value(),
            ));
        }
        Ok(Self { params })
    }

    pub fn params(&self) -> &BatteryParams {
        &self.params
    }

    /// Charging efficiency, `√η_rt` (losses split evenly between charge and discharge).
    pub fn eta_charge(&self) -> f64 {
        self.params.efficiency.sqrt()
    }

    /// Discharging efficiency, `√η_rt`.
    pub fn eta_discharge(&self) -> f64 {
        self.params.efficiency.sqrt()
    }

    pub fn energy_min(&self) -> Energy {
        self.params.capacity * self.params.soc_min
    }

    pub fn energy_max(&self) -> Energy {
        self.params.capacity * self.params.soc_max
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> BatteryParams {
        BatteryParams {
            capacity: Energy::new(2.0),
            power: Power::new(1.0),
            efficiency: 0.81,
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
