# voltarb-core

Battery arbitrage optimiser core: units, battery model, schedules and solvers.

Given a [`Battery`], a [`PriceSeries`] and the energy stored at the start, [`optimise`] returns the [`Schedule`] of charge and discharge that earns the most, within the battery's physics and the chosen [`Constraints`].
Domain terms are defined in the [glossary], signs and units in the [conventions], and the maths in [the optimisation model][model].

## Example

A 1 MWh, 1 MW battery with 81% round-trip efficiency, starting empty, over two hours priced 20 and 100.
It buys 1 MWh, of which 0.9 MWh reaches the cells, and sells the 0.81 MWh that comes back out.

```rust
use voltarb_core::{
    Battery, BatteryParams, Currency, Duration, Energy, LpOptions, Method, Power, Price,
    PriceSeries, Timestamp, optimise,
};

let battery = Battery::new(BatteryParams {
    capacity: Energy::new(1.0),
    power: Power::new(1.0),
    efficiency: 0.81,
    charge_efficiency: None,
    soc_min: 0.0,
    soc_max: 1.0,
    degradation_cost: Price::new(5.0),
})?;
let prices = PriceSeries::contiguous(
    Timestamp::from_micros(1_780_304_400_000_000), // 2026-06-01T09:00:00Z
    vec![Price::new(20.0), Price::new(100.0)],
    vec![Duration::from_hours(1.0); 2],
    Currency::Gbp,
)?;

let empty = Energy::new(0.0);
let schedule = optimise(&battery, &prices, empty, Method::Lp(LpOptions::default()))?;
let m = schedule.metrics();
let close = |a: f64, b: f64| (a - b).abs() < 1e-6;

assert!(close(m.gross_margin.value(), 0.81 * 100.0 - 20.0)); // 61: sales minus purchases
assert!(close(m.degradation.value(), 5.0 * 0.9)); // 4.5: k per MWh drawn from the cells
assert!(close(m.net_margin().value(), 56.5));
assert!(close(m.energy_sold.value(), 0.81)); // grid side
assert!(close(m.cycles, 0.9)); // cell side: 0.9 MWh out of 1 MWh usable
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Solving

- [`optimise`]: the optimal [`Schedule`] for a battery, prices and initial energy, by a [`Method`].
- [`Method::Lp`]: the LP / MILP through HiGHS, with [`LpOptions`]: the [`Constraints`] and the solver's relative MIP gap.
- [`Constraints`]: the [`Terminal`] condition on the energy left at the end, exclusive operation (on by default), and an optional [`CycleCap`].
- [`Terminal`]: end with at least the initial energy (the default), value what is left at a price, or end with an exact amount.
- [`CycleCap`]: a warranty limit on equivalent full cycles, per day on average or in total.

## The battery

- [`BatteryParams`]: capacity, power rating, round-trip efficiency and its optional charge-side split, SoC bounds and degradation cost.
- [`Battery`]: validated parameters, built with [`Battery::new`].

## Prices

- [`PriceSeries`]: one start, one price and one duration per period, in a [`Currency`]; periods may differ in length but must join up, so a missing period is a [`PriceError::Gap`].
- [`PriceSeries::contiguous`] lays periods end to end from one start; [`PriceSeries::new`] takes each period's start and checks that they join up.

## Schedules

- [`Schedule`]: grid-side charge and discharge per period, and cell-side stored energy at every period boundary.
- [`ScheduleMetrics`]: gross margin, degradation, net margin, energy sold and equivalent full cycles, from [`Schedule::metrics`].
- [`Schedule::validate`]: every [`Violation`] of the battery's physics and the constraints, used to check every solve.

## Units

[`Power`] in MW, [`Energy`] in MWh, [`Duration`] in hours, [`Price`] per MWh and [`Money`], and [`Timestamp`] for a point in time in UTC.
Each is its own type, so power times duration gives energy and adding MW to MWh does not compile.

## Errors

[`BatteryError`], [`PriceError`] and [`ScheduleError`] reject invalid inputs on construction; [`OptimiseError`] says why a solve returned no schedule.
