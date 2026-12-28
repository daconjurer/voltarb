"""The public facade: input conversion, `Result`, terminal options and plotting."""

import math
from datetime import UTC, datetime, timedelta
from zoneinfo import ZoneInfo

import matplotlib as mpl
import numpy as np
import pandas as pd
import polars as pl
import pytest
import voltarb as va
from hypothesis import given, settings
from hypothesis import strategies as st

mpl.use("Agg")

BATTERY = va.Battery(capacity_mwh=1.0, power_mw=1.0, efficiency=0.81)
LONDON = "Europe/London"


def frame(
    prices: list[float],
    start: datetime = datetime(2026, 1, 1, tzinfo=UTC),
    step: timedelta = timedelta(hours=1),
) -> pl.DataFrame:
    return pl.DataFrame(
        {"timestamp": [start + i * step for i in range(len(prices))], "price": prices},
    )


def local_day(day: str, tz: str = LONDON) -> pl.DataFrame:
    """Half-hourly prices for one local calendar day, clock changes included."""
    start = pl.datetime(*map(int, day.split("-")), time_zone=tz)
    timestamps = pl.datetime_range(
        start,
        start.dt.offset_by("1d"),
        "30m",
        closed="left",
        eager=True,
    )
    prices = [50.0 + 40.0 * math.sin(i / 4) for i in range(len(timestamps))]
    return pl.DataFrame({"timestamp": timestamps, "price": prices})


def test_battery_defaults_and_validation() -> None:
    assert (BATTERY.soc_min, BATTERY.soc_max) == (0.0, 1.0)
    with pytest.raises(ValueError, match="charge_efficiency"):
        va.Battery(1.0, 1.0, 0.81, charge_efficiency=0.5)


def test_initial_energy_belongs_to_the_run() -> None:
    battery = va.Battery(2.0, 1.0, 0.81, soc_min=0.1, soc_max=0.9)
    prices = frame([50.0, 10.0])
    for energy_mwh in [0.2, 1.0, 1.8]:
        r = va.optimise(battery, prices, initial_energy_mwh=energy_mwh, currency="GBP")
        assert r.soc_start_mwh == pytest.approx(energy_mwh)
        assert r.schedule["soc_mwh"][-1] >= energy_mwh - 1e-6
    for outside in [0.1, 1.9, math.nan]:
        with pytest.raises(ValueError, match="initial energy"):
            va.optimise(battery, prices, initial_energy_mwh=outside, currency="GBP")
    with pytest.raises(TypeError, match="initial_energy_mwh"):
        va.optimise(battery, prices, currency="GBP")  # pyright: ignore[reportCallIssue]


def test_result_matches_the_core() -> None:
    r = va.optimise(
        BATTERY,
        frame([20.0, 100.0]),
        initial_energy_mwh=0.0,
        currency="GBP",
    )
    assert r.gross_margin == pytest.approx(0.81 * 100 - 20)
    assert r.cycles == pytest.approx(0.9)
    assert r.energy_sold_mwh == pytest.approx(0.81)
    assert r.soc_start_mwh == 0.0
    assert r.currency == "GBP"


def test_schedule_columns() -> None:
    prices = frame(
        [20.0, 100.0, 50.0],
        start=datetime(2026, 1, 1, tzinfo=ZoneInfo(LONDON)),
    )
    s = va.optimise(BATTERY, prices, initial_energy_mwh=0.0, currency="GBP").schedule
    assert s.columns == [
        "timestamp",
        "duration_h",
        "price",
        "charge_mw",
        "discharge_mw",
        "net_mw",
        "soc_mwh",
        "gross_margin",
    ]
    assert s.schema["timestamp"] == pl.Datetime("us", LONDON)  # the input's time zone
    assert all(s.schema[c] == pl.Float64 for c in s.columns[1:])
    assert s["timestamp"].equals(prices["timestamp"])
    assert s["net_mw"].to_list() == pytest.approx(
        (s["discharge_mw"] - s["charge_mw"]).to_list(),
    )


def test_period_margins_sum_to_the_total() -> None:
    r = va.optimise(
        BATTERY,
        local_day("2026-06-01"),
        initial_energy_mwh=0.0,
        currency="GBP",
    )
    assert r.schedule["gross_margin"].sum() == pytest.approx(r.gross_margin)


def test_pandas_and_polars_agree() -> None:
    prices = local_day("2026-06-01")
    series = pd.Series(
        prices["price"].to_numpy(),
        index=pd.DatetimeIndex(prices["timestamp"].to_list()),
    )
    from_polars = va.optimise(BATTERY, prices, initial_energy_mwh=0.0, currency="GBP")
    from_pandas = va.optimise(BATTERY, series, initial_energy_mwh=0.0, currency="GBP")
    assert from_pandas.schedule.equals(from_polars.schedule)
    assert from_pandas.net_margin == from_polars.net_margin


@pytest.mark.parametrize(("day", "periods"), [("2026-03-29", 46), ("2026-10-25", 50)])
def test_clock_change_days(day: str, periods: int) -> None:
    s = va.optimise(
        BATTERY,
        local_day(day),
        initial_energy_mwh=0.0,
        currency="GBP",
    ).schedule
    assert len(s) == periods
    assert s["duration_h"].to_list() == [0.5] * periods


def at(*hours: float) -> pl.DataFrame:
    """One price per start, given in hours after 2026-01-01T00:00Z."""
    start = datetime(2026, 1, 1, tzinfo=UTC)
    return pl.DataFrame(
        {
            "timestamp": [start + timedelta(hours=h) for h in hours],
            "price": [10.0] * len(hours),
        },
    )


def durations(prices: pl.DataFrame, end_h: float | None = None) -> list[float]:
    """The period lengths `optimise` works out, with `period_end` at `end_h` if given."""
    start = datetime(2026, 1, 1, tzinfo=UTC)
    return (
        va.optimise(
            BATTERY,
            prices,
            initial_energy_mwh=0.0,
            currency="EUR",
            period_end=None if end_h is None else start + timedelta(hours=end_h),
        )
        .schedule["duration_h"]
        .to_list()
    )


def test_resolution_changes_are_not_gaps() -> None:
    to_quarters = at(0, 1, 2, 2.25, 2.5, 2.75)
    expected = [1.0, 1.0, 0.25, 0.25, 0.25, 0.25]
    assert durations(to_quarters) == expected
    assert durations(to_quarters, end_h=3) == expected
    assert durations(at(0, 0.25, 0.5, 0.75, 1, 2, 3)) == [0.25] * 4 + [1.0] * 3


@pytest.mark.parametrize("end_h", [None, 8])
@pytest.mark.parametrize(
    ("hours", "end", "next_start"),
    [
        ((0, 1, 3, 4, 5, 6, 7), "02:00", "03:00"),
        ((0, 1, 5, 6, 7), "02:00", "05:00"),  # several missing in a row
        ((0, 1, 3, 4, 6, 7), "02:00", "03:00"),  # two gaps: the first is named
        ((0, 1, 2, 4, 4.25, 4.5, 4.75, *range(5, 8)), "03:00", "04:00"),
        ((0, 1, 2, 3.25, 3.5, 3.75, *range(4, 8)), "03:00", "03:15"),
    ],
)
def test_missing_periods_raise(
    hours: tuple[float, ...],
    end: str,
    next_start: str,
    end_h: float | None,
) -> None:
    message = (
        f"ends at 2026-01-01T{end}:00Z but the next starts at "
        rf"2026-01-01T{next_start}:00Z.*va\.data\.fill_gaps"
    )
    with pytest.raises(ValueError, match=message):
        durations(at(*hours), end_h)


def test_longer_last_step_needs_period_end() -> None:
    # Either 02:00 is missing, or the series changes to two-hourly: only the end can tell.
    prices = at(0, 1, 3)
    with pytest.raises(ValueError, match="period_end"):
        durations(prices)
    with pytest.raises(ValueError, match="ends at 2026-01-01T02:00:00Z"):
        durations(prices, end_h=4)
    assert durations(prices, end_h=5) == [1.0, 2.0, 2.0]


def test_duration_min_is_used_as_given() -> None:
    def with_minutes(prices: pl.DataFrame, minutes: list[int | None]) -> pl.DataFrame:
        return prices.with_columns(pl.Series("duration_min", minutes, dtype=pl.Int16))

    # Nothing is inferred: the last period's length needs no period_end.
    assert durations(with_minutes(at(0, 1, 1.25), [60, 15, 60])) == [1.0, 0.25, 1.0]
    assert durations(with_minutes(at(0), [30])) == [0.5]
    # Inference cannot see a gap after the first period; the durations can.
    with pytest.raises(ValueError, match="ends at 2026-01-01T01:00:00Z"):
        durations(with_minutes(at(0, 2, 3), [60, 60, 60]))
    with pytest.raises(ValueError, match="ends at 2026-01-01T02:00:00Z") as overlap:
        durations(with_minutes(at(0, 1), [120, 60]))
    assert "fill_gaps" not in str(overlap.value)
    with pytest.raises(ValueError, match="nulls"):
        durations(with_minutes(at(0, 1), [60, None]))
    with pytest.raises(ValueError, match="finite and positive"):
        durations(with_minutes(at(0, 1), [60, 0]))
    with pytest.raises(ValueError, match="period_end"):
        durations(with_minutes(at(0, 1), [60, 60]), end_h=2)
    with pytest.raises(TypeError, match="duration_min must be numeric"):
        durations(at(0, 1).with_columns(duration_min=pl.lit("60")))


def test_single_period_needs_period_end() -> None:
    with pytest.raises(ValueError, match="period_end"):
        va.optimise(BATTERY, frame([10.0]), initial_energy_mwh=0.0, currency="EUR")
    end = datetime(2026, 1, 1, 0, 15, tzinfo=UTC)
    s = va.optimise(
        BATTERY,
        frame([10.0]),
        initial_energy_mwh=0.0,
        currency="EUR",
        period_end=end,
    ).schedule
    assert s["duration_h"].to_list() == [0.25]


@pytest.mark.parametrize(
    ("prices", "message"),
    [
        (
            frame([1.0, 2.0]).with_columns(
                pl.col("timestamp").dt.replace_time_zone(None),
            ),
            "aware",
        ),
        (frame([1.0, 2.0, 3.0]).reverse(), "sorted"),
        (
            pl.concat(
                [
                    frame([1.0, 2.0]),
                    frame([3.0], start=datetime(2026, 1, 1, 1, tzinfo=UTC)),
                ],
            ),
            "duplicate",
        ),
        (frame([1.0, math.nan]), "not finite"),
        (frame([1.0, 2.0]).drop("price"), "missing column"),
    ],
)
def test_invalid_prices_raise_value_error(prices: pl.DataFrame, message: str) -> None:
    with pytest.raises(ValueError, match=message):
        va.optimise(BATTERY, prices, initial_energy_mwh=0.0, currency="EUR")


def test_naive_pandas_index_raises_value_error() -> None:
    series = pd.Series(
        [1.0, 2.0],
        index=pd.date_range("2026-01-01", periods=2, freq="h"),
    )
    with pytest.raises(ValueError, match="aware"):
        va.optimise(BATTERY, series, initial_energy_mwh=0.0, currency="EUR")


def test_invalid_period_end_raises_value_error() -> None:
    prices = frame([1.0, 2.0])
    with pytest.raises(ValueError, match="aware"):
        va.optimise(
            BATTERY,
            prices,
            initial_energy_mwh=0.0,
            currency="EUR",
            period_end=datetime(2026, 1, 2),
        )
    with pytest.raises(ValueError, match="after the last"):
        va.optimise(
            BATTERY,
            prices,
            initial_energy_mwh=0.0,
            currency="EUR",
            period_end=datetime(2026, 1, 1, 1, tzinfo=UTC),
        )


def test_unsupported_input_types_raise_type_error() -> None:
    with pytest.raises(TypeError, match="polars DataFrame or a pandas Series"):
        va.optimise(BATTERY, [1.0, 2.0], initial_energy_mwh=0.0, currency="EUR")  # pyright: ignore[reportArgumentType]
    with pytest.raises(TypeError, match="datetimes"):
        va.optimise(
            BATTERY,
            pl.DataFrame({"timestamp": [0, 1], "price": [1.0, 2.0]}),
            initial_energy_mwh=0.0,
            currency="EUR",
        )


def test_cycle_cap() -> None:
    prices = local_day("2026-06-01")
    capped = va.optimise(
        BATTERY,
        prices,
        initial_energy_mwh=0.0,
        currency="GBP",
        cycle_cap=0.5,
    )
    assert capped.cycles <= 0.5 + 1e-6
    assert (
        capped.cycles
        < va.optimise(BATTERY, prices, initial_energy_mwh=0.0, currency="GBP").cycles
    )
    with pytest.raises(ValueError, match="cycle cap"):
        va.optimise(
            BATTERY,
            prices,
            initial_energy_mwh=0.0,
            currency="GBP",
            cycle_cap=0.0,
        )


def test_negative_prices_never_charge_and_discharge_at_once() -> None:
    # Losses but no wear, and five hours of negative prices: cycling energy through the
    # losses would be paid for, so only exclusive operation stops it.
    battery = va.Battery(100.0, 50.0, 0.88, soc_min=0.05, soc_max=0.95)
    prices = frame([-50.0] * 10 + [60.0] * 38, step=timedelta(minutes=30))

    def overlapping(*, exclusive: bool) -> int:
        s = va.optimise(
            battery,
            prices,
            initial_energy_mwh=50.0,
            currency="GBP",
            exclusive=exclusive,
        ).schedule
        return s.filter(
            (pl.col("charge_mw") > 1e-6) & (pl.col("discharge_mw") > 1e-6),
        ).height

    assert overlapping(exclusive=True) == 0  # the default
    # Without the constraint the optimiser does burn energy, so the check above can fail.
    assert overlapping(exclusive=False) > 0


def test_terminal_options() -> None:
    full = 1.0  # MWh: the battery starts full
    prices = frame([50.0, 50.0])
    assert va.optimise(
        BATTERY,
        prices,
        initial_energy_mwh=full,
        currency="EUR",
    ).schedule["soc_mwh"][-1] == pytest.approx(1.0)
    # Nothing left at the end is worth anything, so it sells everything.
    free = va.optimise(
        BATTERY,
        prices,
        initial_energy_mwh=full,
        currency="EUR",
        terminal="free",
    )
    assert free.schedule["soc_mwh"][-1] == pytest.approx(0.0)
    kept = va.optimise(
        BATTERY,
        prices,
        initial_energy_mwh=full,
        currency="EUR",
        terminal=va.terminal.value(100.0),
    )
    assert kept.schedule["soc_mwh"][-1] == pytest.approx(1.0)
    half = va.optimise(
        BATTERY,
        prices,
        initial_energy_mwh=full,
        currency="EUR",
        terminal=va.terminal.exact(0.5),
    )
    assert half.schedule["soc_mwh"][-1] == pytest.approx(0.5)
    with pytest.raises(va.OptimiseError):
        va.optimise(
            BATTERY,
            prices,
            initial_energy_mwh=full,
            currency="EUR",
            terminal=va.terminal.exact(2.0),
        )
    with pytest.raises(ValueError, match="unknown terminal"):
        va.optimise(
            BATTERY,
            prices,
            initial_energy_mwh=full,
            currency="EUR",
            terminal="fre",  # pyright: ignore[reportArgumentType]
        )


def test_plot_schedule() -> None:
    fig = va.plot.schedule(
        va.optimise(
            BATTERY,
            local_day("2026-06-01"),
            initial_energy_mwh=0.0,
            currency="GBP",
        ),
    )
    axes = fig.get_axes()
    assert [ax.get_ylabel() for ax in axes[:3]] == [
        "Price (GBP/MWh)",
        "Power (MW)",
        "Stored energy (MWh)",
    ]
    assert axes[2].get_xlabel() == f"Time ({LONDON})"


@settings(max_examples=50, deadline=None)
@given(
    prices=st.lists(
        st.floats(min_value=-500.0, max_value=3000.0, allow_nan=False),
        min_size=2,
        max_size=96,
    ),
    efficiency=st.floats(min_value=0.5, max_value=1.0),
    soc_min=st.floats(min_value=0.0, max_value=0.45),
    soc_max=st.floats(min_value=0.55, max_value=1.0),
    start=st.floats(min_value=0.0, max_value=1.0),
)
def test_soc_stays_within_bounds(
    prices: list[float],
    efficiency: float,
    soc_min: float,
    soc_max: float,
    start: float,
) -> None:
    energy_mwh = 10.0 * (soc_min + start * (soc_max - soc_min))
    battery = va.Battery(
        capacity_mwh=10.0,
        power_mw=5.0,
        efficiency=efficiency,
        soc_min=soc_min,
        soc_max=soc_max,
    )
    stored = (
        va.optimise(
            battery,
            frame(prices, step=timedelta(minutes=30)),
            initial_energy_mwh=energy_mwh,
            currency="EUR",
        )
        .schedule["soc_mwh"]
        .to_numpy()
    )
    tolerance = 1e-6
    assert np.all(stored >= 10.0 * soc_min - tolerance)
    assert np.all(stored <= 10.0 * soc_max + tolerance)
