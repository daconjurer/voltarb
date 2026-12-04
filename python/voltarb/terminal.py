"""Terminal conditions for `voltarb.optimise`: what the battery must hold at the end.

Besides the strings `"at_least_initial"` (the default) and `"free"` (energy left at the end
is worth nothing), `optimise` accepts the two objects built here.
"""

from dataclasses import dataclass


@dataclass(frozen=True)
class Value:
    """No end-of-series constraint, but each MWh left at the end is worth `price`."""

    price: float


@dataclass(frozen=True)
class Exact:
    """End with exactly `energy_mwh` stored."""

    energy_mwh: float


def value(price: float) -> Value:
    """Values energy left at the end at `price` per MWh, for example the next window's price."""
    return Value(price)


def exact(energy_mwh: float) -> Exact:
    """Requires exactly `energy_mwh` stored at the end; infeasible targets raise OptimiseError."""
    return Exact(energy_mwh)
