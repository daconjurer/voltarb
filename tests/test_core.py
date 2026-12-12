"""The `_core` boundary: arrays in and out, and each Rust error type mapped to a Python one."""

import math
import threading
import time
from typing import TypedDict, Unpack

import numpy as np
import pytest
import voltarb
from voltarb import _core

BATTERY: dict[str, float] = {
    "capacity_mwh": 1.0,
    "power_mw": 1.0,
    "efficiency": 0.81,
    "soc_min": 0.0,
    "soc_max": 1.0,
    "degradation_cost": 0.0,
}
HOURLY = np.ones(2)
HOUR_US = 3_600_000_000


def starts(durations_h: np.ndarray) -> np.ndarray:
    """Period starts in microseconds from the Unix epoch, laid end to end."""
    ends = np.cumsum(np.rint(durations_h * HOUR_US)).astype(np.int64)
    return np.concatenate(([0], ends[:-1])).astype(np.int64)


HOURLY_STARTS = starts(HOURLY)


class Options(TypedDict, total=False):
    """The numeric options of `optimise_arrays`."""

    terminal_value: float
    terminal_exact_mwh: float
    cycle_cap: float
    mip_rel_gap: float


def battery(**overrides: float) -> _core.Battery:
    return _core.Battery(**(BATTERY | overrides))


def solve(prices: list[float], **options: Unpack[Options]) -> _core.Schedule:
    """Hourly prices, starting empty."""
    return _core.optimise_arrays(
        battery(),
        starts(np.ones(len(prices))),
        np.array(prices),
        np.ones(len(prices)),
        initial_energy_mwh=0.0,
        currency="EUR",
        **options,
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
    burn = _core.optimise_arrays(
        battery(),
        starts(np.ones(1)),
        np.array([-50.0]),
        np.ones(1),
        initial_energy_mwh=1.0,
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
def test_battery_error_is_value_error(params: dict[str, float]) -> None:
    with pytest.raises(ValueError):
        battery(**params)


@pytest.mark.parametrize(
    ("prices", "durations"),
    [([], []), ([1.0, math.nan], [1.0, 1.0]), ([1.0], [0.0]), ([1.0, 2.0], [1.0])],
)
def test_price_error_is_value_error(
    prices: list[float],
    durations: list[float],
) -> None:
    with pytest.raises(ValueError):
        _core.optimise_arrays(
            battery(),
            np.arange(len(prices), dtype=np.int64) * HOUR_US,
            np.array(prices),
            np.array(durations),
            initial_energy_mwh=0.0,
            currency="EUR",
        )


def test_gap_is_value_error_naming_the_times() -> None:
    # 01:00 is missing, so the 00:00 period ends an hour before the next one starts.
    with pytest.raises(
        ValueError,
        match="period 0 ends at 1970-01-01T01:00:00Z but the next starts at 1970-01-01T02:00:00Z",
    ):
        _core.optimise_arrays(
            battery(),
            np.array([0, 2 * HOUR_US], dtype=np.int64),
            np.array([20.0, 100.0]),
            HOURLY,
            initial_energy_mwh=0.0,
            currency="EUR",
        )


def test_unsorted_starts_are_value_error() -> None:
    with pytest.raises(ValueError, match="not after the previous start"):
        _core.optimise_arrays(
            battery(),
            np.array([HOUR_US, 0], dtype=np.int64),
            np.array([20.0, 100.0]),
            HOURLY,
            initial_energy_mwh=0.0,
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
    ],
)
def test_invalid_options_are_value_errors(options: Options) -> None:
    with pytest.raises(ValueError):
        solve([20.0, 100.0], **options)


# The stub rejects these values; the tests check the runtime does too.
@pytest.mark.parametrize("currency", ["USD", "eur"])
def test_unknown_currency_is_value_error(currency: str) -> None:
    with pytest.raises(ValueError, match="unknown currency"):
        _core.optimise_arrays(
            battery(),
            HOURLY_STARTS,
            HOURLY,
            HOURLY,
            initial_energy_mwh=0.0,
            currency=currency,  # pyright: ignore[reportArgumentType]
        )


def test_unknown_method_is_value_error() -> None:
    with pytest.raises(ValueError, match="unknown method"):
        _core.optimise_arrays(
            battery(),
            HOURLY_STARTS,
            HOURLY,
            HOURLY,
            initial_energy_mwh=0.0,
            currency="EUR",
            method="dp",  # pyright: ignore[reportArgumentType]
        )


def test_infeasible_raises_optimise_error() -> None:
    # 2 MWh does not fit in a 1 MWh battery.
    with pytest.raises(voltarb.OptimiseError, match="no schedule satisfies"):
        solve([20.0, 100.0], terminal_exact_mwh=2.0)
    assert not issubclass(voltarb.OptimiseError, ValueError)


def test_currency_and_initial_energy_are_required() -> None:
    with pytest.raises(TypeError, match="currency"):
        _core.optimise_arrays(
            battery(),
            HOURLY_STARTS,
            HOURLY,
            HOURLY,
            initial_energy_mwh=0.0,
        )  # pyright: ignore[reportCallIssue]
    with pytest.raises(TypeError, match="initial_energy_mwh"):
        _core.optimise_arrays(battery(), HOURLY_STARTS, HOURLY, HOURLY, currency="EUR")  # pyright: ignore[reportCallIssue]


@pytest.mark.parametrize("initial", [-0.1, 1.1, math.nan])
def test_initial_energy_outside_the_bounds_is_value_error(initial: float) -> None:
    with pytest.raises(ValueError, match="initial energy"):
        _core.optimise_arrays(
            battery(),
            HOURLY_STARTS,
            HOURLY,
            HOURLY,
            initial_energy_mwh=initial,
            currency="EUR",
        )


def test_prices_must_be_float64() -> None:
    with pytest.raises(TypeError):
        _core.optimise_arrays(
            battery(),
            HOURLY_STARTS,
            np.array([1, 2]),
            HOURLY,
            initial_energy_mwh=0.0,
            currency="EUR",
        )


def test_solve_releases_the_gil() -> None:
    # A year of half-hours takes a few tenths of a second. With the GIL released the main
    # thread keeps running (about 170 ticks locally); held, it runs once before the solve
    # takes the GIL and not again until the solve ends.
    prices = np.random.default_rng(0).normal(60.0, 30.0, 17_520)
    worker = threading.Thread(
        target=_core.optimise_arrays,
        args=(
            battery(),
            starts(np.full(len(prices), 0.5)),
            prices,
            np.full(len(prices), 0.5),
        ),
        kwargs={"initial_energy_mwh": 0.0, "currency": "EUR"},
    )
    ticks = 0
    worker.start()
    while worker.is_alive():
        ticks += 1
        time.sleep(0.001)
    worker.join()
    assert ticks > 10
