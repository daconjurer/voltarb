# voltarb

Battery energy storage arbitrage optimiser: a Rust core with Python bindings.

Work in progress.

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
