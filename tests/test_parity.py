"""Python side of the parity check against tests/fixtures/parity.json (Rust: tests/parity.rs)."""

import json
from pathlib import Path

import numpy as np
import pytest
from voltarb import _core

CASES = json.loads((Path(__file__).parent / "fixtures" / "parity.json").read_text())[
    "cases"
]
# Same tolerance as the Rust test: the same solver, allowing for last-bit platform differences.
REL_TOL = 1e-9


@pytest.mark.parametrize("case", CASES, ids=[c["name"] for c in CASES])
def test_margins_match_rust(case: dict) -> None:
    battery = _core.Battery(**case["battery"])
    schedule = _core.optimise_arrays(
        battery,
        np.array(case["prices"]),
        np.array(case["durations_h"]),
        currency="GBP",
        cycle_cap=case["cycle_cap"],
    )
    for key in ("gross_margin", "net_margin"):
        expected = case[key]
        assert getattr(schedule, key) == pytest.approx(
            expected, rel=REL_TOL, abs=REL_TOL
        )
    if case["cycle_cap"] is not None:
        days = sum(case["durations_h"]) / 24
        assert schedule.cycles <= case["cycle_cap"] * days * (1 + 1e-6)
