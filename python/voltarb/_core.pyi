"""Types for the compiled `voltarb._core` extension; see crates/voltarb-py/src/lib.rs."""

from typing import Final, Literal, final

import numpy as np
import numpy.typing as npt

__all__ = ["Battery", "OptimiseError", "Schedule", "__version__", "optimise_arrays"]

__version__: Final[str]

class OptimiseError(Exception):
    """A valid problem the solver could not answer: infeasible constraints or a solver failure."""

@final
class Battery:
    """A validated battery; see `voltarb_core::BatteryParams` for each parameter's meaning."""

    def __new__(
        cls,
        *,
        capacity_mwh: float,
        power_mw: float,
        efficiency: float,
        soc_min: float,
        soc_max: float,
        degradation_cost: float,
        charge_efficiency: float | None = None,
    ) -> Battery: ...

@final
class Schedule:
    """An optimal schedule: per-period flows, per-boundary stored energy and summary metrics."""

    @property
    def charge_mw(self) -> npt.NDArray[np.float64]:
        """Grid-side charge power per period, MW."""
    @property
    def discharge_mw(self) -> npt.NDArray[np.float64]:
        """Grid-side discharge power per period, MW."""
    @property
    def soc_mwh(self) -> npt.NDArray[np.float64]:
        """Cell-side stored energy per period boundary, MWh; one more entry than periods."""
    @property
    def gross_margin(self) -> float:
        """Sales minus the cost of charging."""
    @property
    def degradation(self) -> float:
        """Degradation cost of cell-side discharged energy."""
    @property
    def net_margin(self) -> float:
        """Gross margin minus degradation."""
    @property
    def energy_sold_mwh(self) -> float:
        """Grid-side discharged energy, MWh."""
    @property
    def cycles(self) -> float:
        """Equivalent full cycles, cell side."""

def optimise_arrays(
    battery: Battery,
    starts_us: npt.NDArray[np.int64],
    prices: npt.NDArray[np.float64],
    durations_h: npt.NDArray[np.float64],
    *,
    initial_energy_mwh: float,
    currency: Literal["EUR", "GBP"],
    method: Literal["lp"] = "lp",
    exclusive: bool = True,
    terminal_value: float | None = None,
    terminal_exact_mwh: float | None = None,
    cycle_cap: float | None = None,
    mip_rel_gap: float = 1e-6,
) -> Schedule:
    """Optimises `battery` from `initial_energy_mwh` stored, over prices given per period.

    `starts_us` is each period's start in microseconds since the Unix epoch, UTC; periods must
    join up, or a `ValueError` names the first gap.
    """
