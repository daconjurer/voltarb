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
//! It is split evenly into a charge efficiency `η_c` and a discharge efficiency `η_d`, so `η_c = η_d = √η_rt`.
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
