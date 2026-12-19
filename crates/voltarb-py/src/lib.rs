//! Python bindings for `voltarb-core`, built by maturin as the `voltarb._core` extension module.
//!
//! The typed, user-facing API lives in the `voltarb` Python package; this module only converts
//! arrays and errors at the boundary. Invalid input raises `ValueError`; a valid problem the
//! solver cannot answer raises `voltarb.OptimiseError`.

use numpy::{IntoPyArray, PyArray1, PyReadonlyArray1};
use pyo3::create_exception;
use pyo3::exceptions::{PyException, PyValueError};
use pyo3::prelude::*;
use voltarb_core::{
    Constraints, Currency, CycleCap, Duration, Energy, LpOptions, Method, Power, Price, PriceError,
    PriceSeries, Terminal, Timestamp, optimise,
};

create_exception!(
    voltarb,
    OptimiseError,
    PyException,
    "A valid problem the solver could not answer: infeasible constraints or a solver failure."
);

fn value_error(e: impl std::fmt::Display) -> PyErr {
    PyValueError::new_err(e.to_string())
}

/// Missing periods also name the function that fills them; overlaps, the other kind of
/// [`PriceError::Gap`], cannot be filled.
fn price_error(e: PriceError) -> PyErr {
    match e {
        PriceError::Gap {
            end, next_start, ..
        } if end < next_start => {
            value_error(format!("{e}; va.data.fill_gaps fills missing periods"))
        }
        _ => value_error(e),
    }
}

/// Invalid options are the caller's input, so they are a `ValueError`; the rest are solver outcomes.
fn optimise_error(e: voltarb_core::OptimiseError) -> PyErr {
    use voltarb_core::OptimiseError as E;
    match e {
        E::InvalidInitialEnergy { .. }
        | E::InvalidMipGap(_)
        | E::InvalidTerminal(_)
        | E::InvalidCycleCap(_) => value_error(e),
        E::Infeasible | E::Solver(_) | E::Internal(_) => OptimiseError::new_err(e.to_string()),
    }
}

/// A validated battery; see `voltarb_core::BatteryParams` for each parameter's meaning.
#[pyclass(frozen, module = "voltarb._core")]
struct Battery(voltarb_core::Battery);

#[pymethods]
impl Battery {
    #[new]
    #[pyo3(signature = (
        *, capacity_mwh, power_mw, efficiency, soc_min, soc_max, degradation_cost,
        charge_efficiency = None,
    ))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        capacity_mwh: f64,
        power_mw: f64,
        efficiency: f64,
        soc_min: f64,
        soc_max: f64,
        degradation_cost: f64,
        charge_efficiency: Option<f64>,
    ) -> PyResult<Self> {
        voltarb_core::Battery::new(voltarb_core::BatteryParams {
            capacity: Energy::new(capacity_mwh),
            power: Power::new(power_mw),
            efficiency,
            charge_efficiency,
            soc_min,
            soc_max,
            degradation_cost: Price::new(degradation_cost),
        })
        .map(Self)
        .map_err(value_error)
    }
}

/// An optimal schedule: per-period flows, per-boundary stored energy and summary metrics.
#[pyclass(frozen, get_all, module = "voltarb._core")]
struct Schedule {
    /// Grid-side charge power per period, MW.
    charge_mw: Py<PyArray1<f64>>,
    /// Grid-side discharge power per period, MW.
    discharge_mw: Py<PyArray1<f64>>,
    /// Cell-side stored energy per period boundary, MWh; one more entry than there are periods.
    soc_mwh: Py<PyArray1<f64>>,
    /// Sales minus the cost of charging.
    gross_margin: f64,
    /// Degradation cost of cell-side discharged energy.
    degradation: f64,
    /// Gross margin minus degradation.
    net_margin: f64,
    /// Grid-side discharged energy, MWh.
    energy_sold_mwh: f64,
    /// Equivalent full cycles, cell side.
    cycles: f64,
}

impl Schedule {
    fn new(py: Python<'_>, s: &voltarb_core::Schedule) -> Self {
        // `into_pyarray` hands each `Vec` to NumPy without copying it.
        let array = |values: Vec<f64>| values.into_pyarray(py).unbind();
        let m = s.metrics();
        Self {
            charge_mw: array(s.charge().iter().map(|p| p.value()).collect()),
            discharge_mw: array(s.discharge().iter().map(|p| p.value()).collect()),
            soc_mwh: array(s.energy().iter().map(|e| e.value()).collect()),
            gross_margin: m.gross_margin.value(),
            degradation: m.degradation.value(),
            net_margin: m.net_margin().value(),
            energy_sold_mwh: m.energy_sold.value(),
            cycles: m.cycles,
        }
    }
}

/// The currency label of the prices: `"EUR"` or `"GBP"`.
fn parse_currency(code: &str) -> PyResult<Currency> {
    match code {
        "EUR" => Ok(Currency::Eur),
        "GBP" => Ok(Currency::Gbp),
        _ => Err(PyValueError::new_err(format!(
            "unknown currency {code:?}, expected \"EUR\" or \"GBP\""
        ))),
    }
}

/// The terminal condition: at most one of a value per MWh left or an exact final energy.
fn terminal(value: Option<f64>, exact_mwh: Option<f64>) -> PyResult<Terminal> {
    match (value, exact_mwh) {
        (None, None) => Ok(Terminal::AtLeastInitial),
        (Some(v), None) => Ok(Terminal::Value(Price::new(v))),
        (None, Some(e)) => Ok(Terminal::Exact(Energy::new(e))),
        (Some(_), Some(_)) => Err(PyValueError::new_err(
            "give at most one of terminal_value and terminal_exact_mwh",
        )),
    }
}

/// Optimises `battery` over prices given per period, with each period's start in microseconds
/// since the Unix epoch (UTC) and its duration in hours, starting with `initial_energy_mwh` stored
/// in the cells. Periods must join up: each must end where the next starts.
///
/// `currency` labels the prices, `"EUR"` or `"GBP"`; money in the result is in the same currency.
/// With neither terminal argument the battery must end with at least its initial energy.
/// `cycle_cap` is a limit in equivalent full cycles per day, averaged over the series.
/// The solve runs with the GIL released.
#[pyfunction]
#[pyo3(signature = (
    battery, starts_us, prices, durations_h, *, initial_energy_mwh, currency, method = "lp", exclusive = true,
    terminal_value = None, terminal_exact_mwh = None, cycle_cap = None, mip_rel_gap = 1e-6,
))]
#[allow(clippy::too_many_arguments)]
fn optimise_arrays(
    py: Python<'_>,
    battery: &Battery,
    starts_us: PyReadonlyArray1<'_, i64>,
    prices: PyReadonlyArray1<'_, f64>,
    durations_h: PyReadonlyArray1<'_, f64>,
    initial_energy_mwh: f64,
    currency: &str,
    method: &str,
    exclusive: bool,
    terminal_value: Option<f64>,
    terminal_exact_mwh: Option<f64>,
    cycle_cap: Option<f64>,
    mip_rel_gap: f64,
) -> PyResult<Schedule> {
    if method != "lp" {
        return Err(PyValueError::new_err(format!(
            "unknown method {method:?}, expected \"lp\""
        )));
    }
    let series = PriceSeries::new(
        starts_us
            .as_array()
            .iter()
            .copied()
            .map(Timestamp::from_micros)
            .collect(),
        prices.as_array().iter().copied().map(Price::new).collect(),
        durations_h
            .as_array()
            .iter()
            .copied()
            .map(Duration::from_hours)
            .collect(),
        parse_currency(currency)?,
    )
    .map_err(price_error)?;
    let method = Method::Lp(LpOptions {
        constraints: Constraints {
            terminal: terminal(terminal_value, terminal_exact_mwh)?,
            exclusive,
            cycle_cap: cycle_cap.map(CycleCap::PerDay),
        },
        mip_rel_gap,
    });
    let (battery, initial) = (battery.0, Energy::new(initial_energy_mwh));
    let schedule = py
        .detach(|| optimise(&battery, &series, initial, method))
        .map_err(optimise_error)?;
    Ok(Schedule::new(py, &schedule))
}

/// The `voltarb._core` extension module.
#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add("OptimiseError", m.py().get_type::<OptimiseError>())?;
    m.add_class::<Battery>()?;
    m.add_class::<Schedule>()?;
    m.add_function(wrap_pyfunction!(optimise_arrays, m)?)?;
    Ok(())
}
