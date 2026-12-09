# Rust quickstart

The core is the `voltarb-core` crate.
This example is in the repository, and runs with `cargo run -p voltarb-core --example quickstart`:

```rust,ignore
{{#include ../../crates/voltarb-core/examples/quickstart.rs}}
```

It prints:

```text
hour 0: charge  50.0 MW, discharge   0.0 MW, stored  46.9 MWh
hour 1: charge  50.0 MW, discharge   0.0 MW, stored  93.8 MWh
hour 2: charge   0.0 MW, discharge  50.0 MW, stored  40.5 MWh
hour 3: charge   0.0 MW, discharge  38.0 MW, stored   0.0 MWh
net margin £5201 after £469 of wear, 0.94 cycles
```

For a fuller day with losses, wear and a cycle limit, run the `arbitrage_day` example.
