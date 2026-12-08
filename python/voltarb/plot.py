"""Plots of optimisation results; needs the `plot` extra (matplotlib)."""

from __future__ import annotations

from datetime import datetime, timedelta
from typing import TYPE_CHECKING
from zoneinfo import ZoneInfo

import polars as pl

if TYPE_CHECKING:
    from matplotlib.figure import Figure

    from voltarb._api import Result


def schedule(result: Result) -> Figure:
    """Price, net power and stored energy over time, on three stacked panels.

    Times are shown in the time zone of the input timestamps.
    """
    try:
        import matplotlib.dates as mdates
        import matplotlib.pyplot as plt
    except ImportError as e:
        msg = "voltarb.plot needs matplotlib: install voltarb[plot]"
        raise ImportError(msg) from e

    df = result.schedule
    dtype = df.schema["timestamp"]
    assert isinstance(dtype, pl.Datetime)
    assert dtype.time_zone is not None
    tz = ZoneInfo(dtype.time_zone)
    starts: list[datetime] = df["timestamp"].to_list()
    ends = [
        s + timedelta(hours=h) for s, h in zip(starts, df["duration_h"], strict=True)
    ]
    edges = [*starts, ends[-1]]

    fig, (ax_price, ax_power, ax_soc) = plt.subplots(
        3,
        1,
        sharex=True,
        figsize=(10, 7),
        layout="constrained",
    )
    ax_price.stairs(df["price"].to_numpy(), edges, baseline=None, color="tab:blue")
    ax_price.set_ylabel(f"Price ({result.currency}/MWh)")

    discharge = df["discharge_mw"].to_numpy()
    charge = df["charge_mw"].to_numpy()
    ax_power.stairs(discharge, edges, fill=True, color="tab:green", label="Discharging")
    ax_power.stairs(-charge, edges, fill=True, color="tab:red", label="Charging")
    ax_power.axhline(0, color="black", linewidth=0.5)
    ax_power.set_ylabel("Power (MW)")
    # Outside the axes, so it never covers a bar.
    ax_power.legend(loc="upper left", bbox_to_anchor=(1.0, 1.0))

    soc = [result.soc_start_mwh, *df["soc_mwh"].to_list()]
    ax_soc.plot(edges, soc, color="tab:orange")
    ax_soc.set_ylabel("Stored energy (MWh)")
    ax_soc.set_xlabel(f"Time ({dtype.time_zone})")

    locator = mdates.AutoDateLocator(tz=tz)
    ax_soc.xaxis.set_major_locator(locator)
    ax_soc.xaxis.set_major_formatter(mdates.ConciseDateFormatter(locator, tz=tz))
    for ax in (ax_price, ax_power, ax_soc):
        ax.grid(visible=True, alpha=0.3)
    ax_price.set_title(
        f"Net margin {result.net_margin:,.2f} {result.currency}, "
        f"{result.cycles:.2f} cycles",
    )
    return fig
