//! Definitions of the domain terms used across the crate.
//!
//! Link to a term from any doc comment with `[SoC](crate::glossary#soc)`.
//!
//! ## MW
//!
//! Megawatt, the unit of [power](#power-rating): the rate at which energy flows.
//! See [`Power`](crate::Power).
//!
//! ## MWh
//!
//! Megawatt-hour, the unit of energy: 1 MW sustained for 1 hour.
//! Prices are quoted per MWh.
//! See [`Energy`](crate::Energy) and [`Price`](crate::Price).
//!
//! ## Capacity
//!
//! The nameplate energy a battery can store, in [MWh](#mwh).
//! Only the part between the [SoC](#soc) bounds is usable.
//!
//! ## Power rating
//!
//! The maximum charge or discharge power, in [MW](#mw), measured at the grid connection.
//!
//! ## SoC
//!
//! State of charge: stored energy as a fraction of [capacity](#capacity), from 0 (empty) to 1 (full).
//! `soc_min` and `soc_max` bound the operating range, usually inside 0 to 1 to protect the cells.
//!
//! ## Usable capacity
//!
//! The energy between the SoC bounds, `(soc_max - soc_min) · capacity`.
//!
//! ## Round-trip efficiency
//!
//! The fraction of energy bought from the grid that can be sold back to it after a full charge and discharge, `η_rt` in `(0, 1]`.
//! It is measured AC to AC at the grid connection, so it includes the power conversion system's losses.
//! It splits into a charge efficiency `η_c` and a discharge efficiency `η_d` with `η_c · η_d = η_rt`.
//! By default the split is even, `η_c = η_d = √η_rt`.
//! Setting `charge_efficiency` overrides `η_c`, anywhere in `[η_rt, 1]`, and `η_d = η_rt / η_c` follows.
//!
//! The split does not change round-trip losses, but it does change grid-side volumes, because SoC bounds and cycles are cell side.
//! For a battery with 88% round-trip efficiency and 90 MWh usable, one full swing delivers about 84.4 MWh with the even split and 90 MWh with all losses on charge (`charge_efficiency = 0.88`).
//!
//! ## Grid side and cell side
//!
//! Energy measured at the grid connection versus energy actually stored in or drawn from the cells.
//! They differ by the [charge and discharge efficiencies](#round-trip-efficiency):
//! charging at `c` MW adds `η_c · c` MW to the cells, and discharging at `d` MW draws `d / η_d` MW from them.
//!
//! ## Degradation cost
//!
//! A cost per [MWh](#mwh) discharged from the cells ([cell side](#grid-side-and-cell-side)) that stands in for battery wear.
//! Charging is not charged, so one full cycle is costed once.
//!
//! ## Period
//!
//! One interval of a [`PriceSeries`](crate::PriceSeries), with a single price and a duration `Δ` in hours.
//! Durations may differ between periods (60, 30 or 15 minutes).
//!
//! ## Settlement period
//!
//! The GB market's trading interval: 30 minutes, numbered 1 to 48 within a day (46 or 50 on clock-change days).
//! A GB price series is one [period](#period) per settlement period; the core only sees durations, never the numbering.
//!
//! ## Trajectory
//!
//! A battery's path through a horizon of `n` [periods](#period), as stored in a [`Schedule`](crate::Schedule):
//!
//! - `charge` and `discharge`: [grid-side](#grid-side-and-cell-side) power held over each period, `n` entries each.
//! - `energy`: [cell-side](#grid-side-and-cell-side) stored energy at each period boundary, `n + 1` entries.
//!
//! Power is a flow, so it belongs to an interval; stored energy is a stock, so it belongs to an instant.
//! `n` intervals have `n + 1` boundaries: the start of each period plus the end of the last.
//!
//! ```text
//! energy:     e0        e1        e2        e3
//!             |---------|---------|---------|
//! flows:        c0, d0    c1, d1    c2, d2
//! ```
//!
//! Each period links its two boundaries through the [energy balance](#energy-balance).
//! `e0` must equal the run's initial energy, and the last entry is what the [terminal condition](#terminal-condition) checks.
//!
//! ## Energy balance
//!
//! How stored energy changes over period `t` of duration `Δ_t`: `e_{t+1} = e_t + η_c · c_t · Δ_t - d_t · Δ_t / η_d`.
//!
//! ## Terminal condition
//!
//! What the stored energy at the end of the horizon must satisfy, see [`Terminal`](crate::Terminal).
//! The default requires ending with at least the initial energy, so a schedule cannot profit by selling energy it was given for free.
//!
//! ## Exclusive operation
//!
//! Forbidding charge and discharge in the same period.
//! At negative prices an unconstrained optimiser can profit by doing both at once, burning energy through losses; exclusive operation rules that out.
//! A single battery cannot charge and discharge at once, so turning it off is not a realistic mode for one.
//! It is for an upper bound on what the constraint costs, or for an aggregated site where one unit charges while another discharges.
//!
//! ## Equivalent full cycle
//!
//! [Cell-side](#grid-side-and-cell-side) discharged energy divided by [usable capacity](#usable-capacity).
//! One full swing from `soc_min` to `soc_max` and back is exactly 1.0 cycle.
//!
//! ## Cycle cap
//!
//! A warranty limit on [equivalent full cycles](#equivalent-full-cycle), see [`CycleCap`](crate::CycleCap).
//! Warranties state it as an average (commonly about 1.5 cycles per day) or a lifetime total, so cycles may bunch within a series as long as the total stays within budget.
//! It is a hard limit; the [degradation cost](#degradation-cost) still prices each cycle inside it.
//!
//! ## Gross margin
//!
//! Money from trading, `Σ p_t · (d_t - c_t) · Δ_t`: sales minus the cost of the energy bought to charge, so losses are already paid for.
//! It is not revenue in the receipts sense, which would count sales only.
//!
//! ## Net margin
//!
//! [Gross margin](#gross-margin) minus [degradation cost](#degradation-cost).
//! Fees, auxiliary load and other operating costs are not modelled.
