"""The `_core` boundary: arrays in and out, and each Rust error type mapped to a Python one."""

import math
import threading
import time

import numpy as np
import pytest
import voltarb
from voltarb import _core

BATTERY = {
    "capacity_mwh": 1.0,
    "power_mw": 1.0,
    "efficiency": 0.81,
    "soc_min": 0.0,
    "soc_max": 1.0,
    "soc_initial": 0.0,
    "degradation_cost": 0.0,
}
HOURLY = np.ones(2)


def solve(prices: list[float], **options: object) -> _core.Schedule:
    return _core.optimise_arrays(
        _core.Battery(**BATTERY),
        np.array(prices),
        np.ones(len(prices)),
        **({"currency": "EUR"} | options),
    )


def test_schedule_arrays_and_metrics() -> None:
    s = solve([20.0, 100.0])
    assert s.charge_mw.dtype == np.float64
    assert s.charge_mw.tolist() == pytest.approx([1.0, 0.0])
    assert s.discharge_mw.tolist() == pytest.approx([0.0, 0.81])
    assert len(s.soc_mwh) == 3  # one entry per period boundary
    assert s.gross_margin == pytest.approx(0.81 * 100 - 20)
    assert s.energy_sold_mwh == pytest.approx(0.81)
    assert s.cycles == pytest.approx(0.9)


def test_terminal_and_exclusive_options() -> None:
    # Stored energy valued above every price: fill up and keep it.
    kept = solve([20.0, 100.0], terminal_value=200.0)
    assert kept.soc_mwh[-1] == pytest.approx(1.0)
    exact = solve([20.0, 100.0], terminal_exact_mwh=0.45)
    assert exact.soc_mwh[-1] == pytest.approx(0.45)
    # A full battery at a negative price burns energy only when operation is not exclusive.
    full = dict(BATTERY, soc_initial=1.0)
    burn = _core.optimise_arrays(
        _core.Battery(**full),
        np.array([-50.0]),
        np.ones(1),
        currency="EUR",
        exclusive=False,
    )
    assert burn.charge_mw[0] > 0 and burn.discharge_mw[0] > 0


@pytest.mark.parametrize(
    "params",
    [
        {"efficiency": 1.5},
        {"capacity_mwh": math.nan},
        {"soc_min": 0.8, "soc_max": 0.2},
        {"charge_efficiency": 0.5},  # below efficiency
    ],
)
def test_battery_error_is_value_error(params: dict) -> None:
    with pytest.raises(ValueError):
        _core.Battery(**(BATTERY | params))


@pytest.mark.parametrize(
    ("prices", "durations"),
    [([], []), ([1.0, math.nan], [1.0, 1.0]), ([1.0], [0.0]), ([1.0, 2.0], [1.0])],
)
def test_price_error_is_value_error(
    prices: list[float], durations: list[float]
) -> None:
    with pytest.raises(ValueError):
        _core.optimise_arrays(
            _core.Battery(**BATTERY),
            np.array(prices),
            np.array(durations),
            currency="EUR",
        )


@pytest.mark.parametrize(
    "options",
    [
        {"cycle_cap": 0.0},
        {"cycle_cap": math.inf},
        {"mip_rel_gap": 0.0},
        {"terminal_value": math.nan},
        {"terminal_value": 1.0, "terminal_exact_mwh": 0.5},
        {"method": "dp"},
        {"currency": "USD"},
        {"currency": "eur"},
    ],
)
def test_invalid_options_are_value_errors(options: dict) -> None:
    with pytest.raises(ValueError):
        solve([20.0, 100.0], **options)


def test_infeasible_raises_optimise_error() -> None:
    # 2 MWh does not fit in a 1 MWh battery.
    with pytest.raises(voltarb.OptimiseError, match="no schedule satisfies"):
        solve([20.0, 100.0], terminal_exact_mwh=2.0)
    assert not issubclass(voltarb.OptimiseError, ValueError)


def test_currency_is_required() -> None:
    with pytest.raises(TypeError):
        _core.optimise_arrays(_core.Battery(**BATTERY), np.array([20.0, 100.0]), HOURLY)


def test_prices_must_be_float64() -> None:
    with pytest.raises(TypeError):
        _core.optimise_arrays(
            _core.Battery(**BATTERY), np.array([1, 2]), HOURLY, currency="EUR"
        )


def test_solve_releases_the_gil() -> None:
    # A year of half-hours takes a few tenths of a second. With the GIL released the main
    # thread keeps running (about 170 ticks locally); held, it runs once before the solve
    # takes the GIL and not again until the solve ends.
    prices = np.random.default_rng(0).normal(60.0, 30.0, 17_520)
    worker = threading.Thread(
        target=_core.optimise_arrays,
        args=(_core.Battery(**BATTERY), prices, np.full(len(prices), 0.5)),
        kwargs={"currency": "EUR"},
    )
    ticks = 0
    worker.start()
    while worker.is_alive():
        ticks += 1
        time.sleep(0.001)
    worker.join()
    assert ticks > 10
