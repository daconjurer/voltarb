- **Flows are non-negative and grid side.**
  `charge` is power bought from the grid and `discharge` is power sold to it, both in `[0, power rating]`.
  Stored energy is cell side; the [efficiencies][grid side and cell side] convert between the two.
- **Money is positive when earned.**
  [`ScheduleMetrics::gross_margin`] is `Σ p_t · (d_t - c_t) · Δ_t`, so charging at a negative price adds to it.
  [`ScheduleMetrics::degradation`] is a cost, non-negative, and [`ScheduleMetrics::net_margin`] subtracts it.
- **Wear is charged once per cycle, on the way out:** `k` per MWh discharged from the cells, see [degradation cost].
- **Cycles are cell side, volume is grid side.**
  [`ScheduleMetrics::cycles`] is cell-side discharged energy over usable capacity; [`ScheduleMetrics::energy_sold`] is what reached the grid, `η_d` times less.
- **Periods carry their own duration,** so energy in a period is power times `Δ_t` in hours, and series may mix resolutions.
