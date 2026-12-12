"""Python side of the parity check against tests/fixtures/parity.json (Rust: tests/parity.rs)."""

import json
from datetime import UTC, datetime, timedelta
from pathlib import Path
from typing import TypedDict

import numpy as np
import polars as pl
import pytest
import voltarb as va
from voltarb import _core


class Case(TypedDict):
    """One entry of the fixture's `cases`."""

    name: str
    battery: dict[str, float]
    initial_energy_mwh: float
    cycle_cap: float | None
    prices: list[float]
    durations_h: list[float]
    gross_margin: float
    net_margin: float


FIXTURE = Path(__file__).parent / "fixtures" / "parity.json"
CASES: list[Case] = json.loads(FIXTURE.read_text())["cases"]
# Same tolerance as the Rust test: the same solver, allowing for last-bit platform differences.
REL_TOL = 1e-9


def _starts_us(durations_h: list[float]) -> np.ndarray:
    """Period starts in microseconds from the Unix epoch, laid end to end like the Rust test."""
    ends = np.cumsum(np.rint(np.array(durations_h) * 3_600_000_000)).astype(np.int64)
    return np.concatenate(([0], ends[:-1])).astype(np.int64)


@pytest.mark.parametrize("case", CASES, ids=[c["name"] for c in CASES])
def test_margins_match_rust(case: Case) -> None:
    battery = _core.Battery(**case["battery"])
    schedule = _core.optimise_arrays(
        battery,
        _starts_us(case["durations_h"]),
        np.array(case["prices"]),
        np.array(case["durations_h"]),
        initial_energy_mwh=case["initial_energy_mwh"],
        currency="GBP",
        cycle_cap=case["cycle_cap"],
    )
    for actual, expected in [
        (schedule.gross_margin, case["gross_margin"]),
        (schedule.net_margin, case["net_margin"]),
    ]:
        assert actual == pytest.approx(expected, rel=REL_TOL, abs=REL_TOL)
    if case["cycle_cap"] is not None:
        days = sum(case["durations_h"]) / 24
        assert schedule.cycles <= case["cycle_cap"] * days * (1 + 1e-6)


@pytest.mark.parametrize("case", CASES, ids=[c["name"] for c in CASES])
def test_facade_matches_rust(case: Case) -> None:
    start = datetime(2026, 1, 1, tzinfo=UTC)
    timestamps: list[datetime] = []
    for hours in case["durations_h"]:
        timestamps.append(start)
        start += timedelta(hours=hours)
    prices = pl.DataFrame({"timestamp": timestamps, "price": case["prices"]})
    result = va.optimise(
        va.Battery(**case["battery"]),
        prices,
        initial_energy_mwh=case["initial_energy_mwh"],
        currency="GBP",
        cycle_cap=case["cycle_cap"],
        period_end=start,
    )
    assert result.gross_margin == pytest.approx(
        case["gross_margin"],
        rel=REL_TOL,
        abs=REL_TOL,
    )
    assert result.net_margin == pytest.approx(
        case["net_margin"],
        rel=REL_TOL,
        abs=REL_TOL,
    )
