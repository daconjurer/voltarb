# voltarb

Battery energy storage arbitrage optimiser: a Rust core with Python bindings.

Work in progress.

## Install

voltarb is not on PyPI yet.
Install it from a checkout; building the extension needs a [Rust toolchain](https://rustup.rs) and Python 3.13 or newer:

```sh
pip install ".[plot]"      # or ".[plot,pandas]" to pass pandas prices
```

## Usage

```python
from datetime import UTC, datetime, timedelta

import polars as pl
import voltarb as va

start = datetime(2026, 6, 1, tzinfo=UTC)
prices = pl.DataFrame(
    {
        "timestamp": [start + timedelta(hours=h) for h in range(4)],
        "price": [40.0, 25.0, 110.0, 90.0],  # per MWh
    },
)
battery = va.Battery(capacity_mwh=100.0, power_mw=50.0, efficiency=0.88)
result = va.optimise(battery, prices, initial_energy_mwh=0.0, currency="GBP")
print(result.net_margin, result.cycles)
result.schedule  # one row per period: charge, discharge, stored energy, margin
va.plot.schedule(result)  # needs the plot extra
```

Each timestamp is the start of a period that lasts until the next one, and must be time zone aware.
The initial energy belongs to the run, so chaining runs passes one run's final energy into the next.
Options cover the end-of-run condition (`terminal`), a warranty cycle limit (`cycle_cap`) and exclusive operation (`exclusive`); see `help(va.optimise)`.

The [quickstart](https://daconjurer.github.io/voltarb/book/quickstart-python.html) walks through a two-day example with plots and a cycle limit, from [`notebooks/01-quickstart.ipynb`](https://github.com/daconjurer/voltarb/blob/main/notebooks/01-quickstart.ipynb).

## Documentation

The [guide](https://daconjurer.github.io/voltarb/book/) covers the concepts, conventions and optimisation model, with the [Python API](https://daconjurer.github.io/voltarb/book/python/) and [Rust API](https://daconjurer.github.io/voltarb/api/rust/voltarb_core/) reference.

## Development

```sh
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

The workspace includes the PyO3 bindings, whose build script needs Python 3.13 or newer.
If `python3` is older, point cargo at the project environment with `export PYO3_PYTHON=$PWD/.venv/bin/python` after `uv sync`.

The Python package is built with [maturin](https://www.maturin.rs) through [uv](https://docs.astral.sh/uv/):

```sh
uv sync                    # builds the extension and installs it with the dev tools
uv run pytest
uv run ruff check && uv run ruff format --check
uv run basedpyright        # strict type checking, tests included
uv run python -m mypy.stubtest voltarb._core  # the stub matches the compiled module
```

`uv sync` and `uv run` rebuild the extension whenever the Rust sources change.

The project site (landing page, guide and API reference) builds into `dist/voltarb`, with every link checked:

```sh
scripts/build-site.sh      # needs mdbook, lychee and pnpm as well
python3 -m http.server -d dist   # then open http://localhost:8000/voltarb/
```

## Examples

The optimiser on a realistic battery over one day, against the same battery limited to one cycle and an ideal one:

```sh
cargo run -p voltarb-core --example arbitrage_day
```

Educational walkthroughs of the HiGHS models behind the optimiser:

```sh
cargo run -p voltarb-core --example highs_lp_basics       # a battery LP by hand, with shadow prices
cargo run -p voltarb-core --example highs_milp_exclusive  # why binaries, and how voltarb needs fewer
```

Set `HIGHS_LOG=1` to see the solver's own log.

## Licence

MIT, see [`LICENSE`](https://github.com/daconjurer/voltarb/blob/main/LICENSE).
