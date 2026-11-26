"""Python side of the parity check against tests/fixtures/parity.json (Rust: tests/parity.rs)."""

import json
from pathlib import Path
from typing import TypedDict

import numpy as np
import pytest
from voltarb import _core


class Case(TypedDict):
    """One entry of the fixture's `cases`."""

    name: str
    battery: dict[str, float]
    cycle_cap: float | None
    prices: list[float]
    durations_h: list[float]
    gross_margin: float
    net_margin: float


FIXTURE = Path(__file__).parent / "fixtures" / "parity.json"
CASES: list[Case] = json.loads(FIXTURE.read_text())["cases"]
# Same tolerance as the Rust test: the same solver, allowing for last-bit platform differences.
REL_TOL = 1e-9


@pytest.mark.parametrize("case", CASES, ids=[c["name"] for c in CASES])
def test_margins_match_rust(case: Case) -> None:
    battery = _core.Battery(**case["battery"])
    schedule = _core.optimise_arrays(
        battery,
        np.array(case["prices"]),
        np.array(case["durations_h"]),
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
