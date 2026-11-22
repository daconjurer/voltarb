# voltarb

Battery energy storage arbitrage optimiser: a Rust core with Python bindings.

Work in progress.

## Development

```sh
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

## Examples

Educational walkthroughs of the HiGHS models behind the optimiser:

```sh
cargo run -p voltarb-core --example highs_lp_basics       # a battery LP by hand, with shadow prices
cargo run -p voltarb-core --example highs_milp_exclusive  # why binaries, and how voltarb needs fewer
```

Set `HIGHS_LOG=1` to see the solver's own log.
