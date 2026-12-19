"""The typed facade over `voltarb._core`: polars or pandas prices in, a `Result` out."""

from __future__ import annotations

import sys
from dataclasses import dataclass
from datetime import datetime
from typing import TYPE_CHECKING, Literal

import numpy as np
import polars as pl

from voltarb import _core
from voltarb.terminal import Exact, Value

if TYPE_CHECKING:
    import pandas as pd

type Currency = Literal["EUR", "GBP"]
type Terminal = Literal["at_least_initial", "free"] | Value | Exact
type Prices = pl.DataFrame | pd.Series[float]

type _Int64s = np.ndarray[tuple[int], np.dtype[np.int64]]
type _Float64s = np.ndarray[tuple[int], np.dtype[np.float64]]

_MICROSECONDS_PER_HOUR = 3_600_000_000
_MINUTES_PER_HOUR = 60


@dataclass(frozen=True)
class Battery:
    """A battery, validated on construction; invalid parameters raise `ValueError`.

    Every figure is measured at the grid connection, not at the cells:

    - `capacity_mwh`: usable energy between 0 and 100% state of charge, stored in the cells.
    - `power_mw`: the power conversion system's rating, for charging and discharging alike.
    - `efficiency`: AC-to-AC round-trip efficiency, in (0, 1]. Not a DC or cell-level figure
      from a data sheet: those leave out inverter and transformer losses.
    - `soc_min`, `soc_max`: the allowed state of charge range, as fractions of capacity.
    - `degradation_cost`: wear cost per MWh discharged from the cells.
    - `charge_efficiency`: the charge leg's efficiency, in [efficiency, 1]; the discharge leg is
      `efficiency / charge_efficiency`. When not given, losses are split evenly: both legs are
      the square root of `efficiency`.
    """

    capacity_mwh: float
    power_mw: float
    efficiency: float
    soc_min: float = 0.0
    soc_max: float = 1.0
    degradation_cost: float = 0.0
    charge_efficiency: float | None = None

    def __post_init__(self) -> None:
        _native(self)  # validates


def _native(battery: Battery) -> _core.Battery:
    """The battery as the extension module's validated type."""
    return _core.Battery(
        capacity_mwh=battery.capacity_mwh,
        power_mw=battery.power_mw,
        efficiency=battery.efficiency,
        soc_min=battery.soc_min,
        soc_max=battery.soc_max,
        degradation_cost=battery.degradation_cost,
        charge_efficiency=battery.charge_efficiency,
    )


@dataclass(frozen=True)
class Result:
    """An optimal schedule and its metrics; money is in `currency`.

    `schedule` has one row per input period:

    - `timestamp`: the period start, in the input's time zone.
    - `duration_h`: the period length in hours.
    - `price`: per MWh.
    - `charge_mw`, `discharge_mw`: grid-side power, both non-negative.
    - `net_mw`: `discharge_mw - charge_mw`, positive when exporting.
    - `soc_mwh`: energy stored in the cells at the end of the period.
    - `gross_margin`: `price * net_mw * duration_h`, the period's share of the total.
    """

    schedule: pl.DataFrame
    soc_start_mwh: float
    """Energy stored in the cells before the first period."""
    gross_margin: float
    degradation: float
    net_margin: float
    cycles: float
    """Equivalent full cycles: cell-side discharged energy over usable capacity."""
    energy_sold_mwh: float
    """Grid-side discharged energy."""
    currency: Currency


def optimise(
    battery: Battery,
    prices: Prices,
    method: Literal["lp"] = "lp",
    *,
    initial_energy_mwh: float,
    currency: Currency,
    exclusive: bool = True,
    terminal: Terminal = "at_least_initial",
    cycle_cap: float | None = None,
    period_end: datetime | None = None,
) -> Result:
    """Finds the schedule that earns the most from `prices`, within the battery's limits.

    `prices` is either a polars DataFrame with a `timestamp` and a `price` column, or a pandas
    Series of prices indexed by timestamp. Timestamps must be time zone aware, sorted and
    unique; each marks the start of a period. Periods must join up: a missing one is rejected,
    not covered by stretching the one before it, so fill gaps before optimising.

    A DataFrame's `duration_min` column, when present, gives each period's length in minutes.
    Otherwise a period lasts until the next start, unless that step is longer than both the step
    before it and the step after it, which marks a gap. Resolutions may therefore change, such
    as from hourly to 15-minute. Starts alone cannot show every gap, for example one right after
    the first period or every other period missing, so prefer `duration_min` when it is known.

    The last period lasts as long as the step before it. Give its end as `period_end` when that
    is wrong, for a single period, or when the last step is longer than the one before it.

    - `initial_energy_mwh`: the energy stored in the cells at the start, within the battery's
      SoC bounds. It belongs to the run, not the battery: a rolling backtest passes each
      window's final energy, and a live run the level the battery reports.
    - `currency`: the currency of the prices, which the result's money is in.
    - `exclusive`: forbid charging and discharging in the same period. A single battery cannot do
      both, so turn it off only to bound what the constraint costs, or for a site of several
      units where one can charge while another discharges.
    - `terminal`: what the battery must hold at the end, see `voltarb.terminal`.
    - `cycle_cap`: at most this many equivalent full cycles per day, averaged over the series.

    Invalid input raises `ValueError`, an unsupported `prices` type raises `TypeError`, and a
    problem with no feasible schedule raises `voltarb.OptimiseError`.
    """
    frame = _price_frame(prices)
    starts_us, duration_h = _periods(frame, period_end)
    price = frame["price"].cast(pl.Float64).to_numpy()
    terminal_value, terminal_exact_mwh = _terminal(terminal)
    s = _core.optimise_arrays(
        _native(battery),
        starts_us,
        np.ascontiguousarray(price),
        duration_h,
        initial_energy_mwh=initial_energy_mwh,
        currency=currency,
        method=method,
        exclusive=exclusive,
        terminal_value=terminal_value,
        terminal_exact_mwh=terminal_exact_mwh,
        cycle_cap=cycle_cap,
    )
    net_mw = s.discharge_mw - s.charge_mw
    schedule = pl.DataFrame(
        {
            "timestamp": frame["timestamp"],
            "duration_h": duration_h,
            "price": price,
            "charge_mw": s.charge_mw,
            "discharge_mw": s.discharge_mw,
            "net_mw": net_mw,
            "soc_mwh": s.soc_mwh[1:],
            "gross_margin": price * net_mw * duration_h,
        },
    )
    return Result(
        schedule=schedule,
        soc_start_mwh=float(s.soc_mwh[0]),
        gross_margin=s.gross_margin,
        degradation=s.degradation,
        net_margin=s.net_margin,
        cycles=s.cycles,
        energy_sold_mwh=s.energy_sold_mwh,
        currency=currency,
    )


def _price_frame(prices: Prices) -> pl.DataFrame:
    """`timestamp`, `price` and any `duration_min` columns, from either supported input type."""
    if isinstance(prices, pl.DataFrame):
        missing = {"timestamp", "price"} - set(prices.columns)
        if missing:
            msg = f"prices is missing column(s) {sorted(missing)}"
            raise ValueError(msg)
        if "duration_min" in prices.columns:
            return prices.select("timestamp", "price", "duration_min")
        return prices.select("timestamp", "price")
    # pandas is optional: if it was never imported, `prices` cannot be a pandas object.
    pd_module = sys.modules.get("pandas")
    if pd_module is not None and isinstance(prices, pd_module.Series):
        return _pandas_frame(prices)
    msg = (
        "prices must be a polars DataFrame or a pandas Series, "
        f"got {type(prices).__name__}"
    )
    raise TypeError(msg)


def _pandas_frame(prices: pd.Series[float]) -> pl.DataFrame:
    """The Series as a frame, converted through NumPy so pandas input needs no pyarrow."""
    import pandas as pd

    index = prices.index
    if not isinstance(index, pd.DatetimeIndex):
        msg = f"a pandas Series of prices needs a DatetimeIndex, got {type(index).__name__}"
        raise TypeError(msg)
    tz = index.tz
    naive_utc = index if tz is None else index.tz_convert("UTC").tz_localize(None)
    timestamps = pl.Series("timestamp", naive_utc.to_numpy())
    if tz is not None:
        timestamps = timestamps.dt.replace_time_zone("UTC").dt.convert_time_zone(
            str(tz),
        )
    price = pl.Series("price", prices.to_numpy(dtype=np.float64))
    return pl.DataFrame([timestamps, price])


def _periods(
    frame: pl.DataFrame,
    period_end: datetime | None,
) -> tuple[_Int64s, _Float64s]:
    """Each period's UTC start in microseconds, and its length in hours.

    The core checks that the periods join up.
    """
    timestamps = frame["timestamp"]
    dtype = timestamps.dtype
    if not isinstance(dtype, pl.Datetime):
        msg = f"timestamps must be datetimes, got {dtype}"
        raise TypeError(msg)
    if dtype.time_zone is None:
        msg = "timestamps must be time zone aware; localise them, for example to UTC"
        raise ValueError(msg)
    if timestamps.null_count():
        msg = "timestamps contain nulls"
        raise ValueError(msg)
    utc = timestamps.dt.convert_time_zone("UTC").dt.cast_time_unit("us")
    starts_us = utc.dt.epoch("us").to_numpy()
    steps = np.diff(starts_us)
    if (steps == 0).any():
        msg = f"duplicate timestamp {utc.filter(utc.is_duplicated())[0]}"
        raise ValueError(msg)
    if (steps < 0).any():
        msg = "timestamps must be sorted in ascending order"
        raise ValueError(msg)
    if "duration_min" in frame.columns:
        return starts_us, _given_durations_h(frame["duration_min"], period_end)
    last = _last_duration_us(utc, steps, period_end)
    return starts_us, _infer_durations_us(steps, last) / _MICROSECONDS_PER_HOUR


def _given_durations_h(
    duration_min: pl.Series,
    period_end: datetime | None,
) -> _Float64s:
    """The `duration_min` column in hours."""
    if period_end is not None:
        msg = "give either a duration_min column or period_end, not both"
        raise ValueError(msg)
    if not duration_min.dtype.is_numeric():
        msg = f"duration_min must be numeric, got {duration_min.dtype}"
        raise TypeError(msg)
    if duration_min.null_count():
        msg = "duration_min contains nulls"
        raise ValueError(msg)
    return duration_min.cast(pl.Float64).to_numpy() / _MINUTES_PER_HOUR


def _infer_durations_us(steps: _Int64s, last: int) -> _Int64s:
    """Each period's length: the step to the next start, or `last` for the last period.

    A step longer than both its neighbours is a gap, not a change of resolution, so its period
    keeps the length of the step before it and the core sees that it does not join up.
    """
    durations = np.append(steps, last)
    before, step, after = durations[:-2], durations[1:-1], durations[2:]
    durations[1:-1] = np.where((step > before) & (step > after), before, step)
    return durations


def _last_duration_us(
    utc: pl.Series,
    steps: _Int64s,
    period_end: datetime | None,
) -> int:
    """The last period's length in microseconds: up to `period_end`, else the last step."""
    if period_end is not None:
        if period_end.tzinfo is None:
            msg = "period_end must be time zone aware"
            raise ValueError(msg)
        end = (
            pl.Series([period_end]).dt.convert_time_zone("UTC").dt.cast_time_unit("us")
        )
        last = (end - utc[-1:]).dt.total_microseconds()[0]
        if not isinstance(last, int) or last <= 0:
            msg = f"period_end must be after the last timestamp {utc[-1]}"
            raise ValueError(msg)
        return last
    if len(steps) == 0:
        msg = "a single period needs period_end to give its length"
        raise ValueError(msg)
    if len(steps) > 1 and steps[-1] > steps[-2]:
        msg = (
            f"the last step, from {utc[-2]} to {utc[-1]}, is longer than the one before it: "
            "either a period is missing or the resolution changes, so give the last "
            "period's end as period_end"
        )
        raise ValueError(msg)
    return int(steps[-1])


def _terminal(terminal: Terminal) -> tuple[float | None, float | None]:
    """`terminal` as the `_core` arguments `(terminal_value, terminal_exact_mwh)`."""
    match terminal:
        case "at_least_initial":
            return None, None
        case "free":
            return 0.0, None
        case Value(price):
            return price, None
        case Exact(energy_mwh):
            return None, energy_mwh
        case _:  # pyright: ignore[reportUnnecessaryComparison] - untyped callers reach it
            msg = f"unknown terminal {terminal!r}"
            raise ValueError(msg)
