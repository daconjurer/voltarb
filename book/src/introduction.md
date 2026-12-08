# Introduction

voltarb finds the most profitable way to run a grid battery against a series of electricity prices.
Given the battery's power, capacity, losses and wear cost, and the energy it starts with, it returns when to charge and discharge in every period, and what that earns.

The optimiser is a linear programme solved by [HiGHS](https://highs.dev), written in Rust and packaged as a Python library.
It handles what makes the problem real: round-trip losses, a wear cost per MWh, state of charge limits, warranty cycle limits, negative prices and periods of mixed length.

Every solve is perfect foresight: all prices are known before the plan is made.
That makes it an upper bound on what any trading strategy could earn on those prices.

## Where to go next

- [Python quickstart](quickstart-python.md) or [Rust quickstart](quickstart-rust.md) to run it.
- [Concepts](concepts.md) for the terms, [Conventions](conventions.md) for signs and units, and [the optimisation model](model.md) for the maths.
- The [Python API](python/index.md) and the [Rust API](rust-api.md) for every function and type.
