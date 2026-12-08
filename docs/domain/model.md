For period `t` of length `Δ_t`, with grid-side charge `c_t`, discharge `d_t` and cell-side energy `e_t`:

- `0 ≤ c_t ≤ P`, `0 ≤ d_t ≤ P`
- `e_{t+1} = e_t + η_c · c_t · Δ_t - d_t · Δ_t / η_d`, with `e_0` the run's initial energy
- `soc_min · E ≤ e_t ≤ soc_max · E`
- the [terminal condition] on `e_T`
- with a [cycle cap]: `Σ d_t · Δ_t / η_d ≤ budget · usable E`
- when [exclusive]: a binary `u_t` with `c_t ≤ P · u_t`, `d_t ≤ P · (1 - u_t)`

and the objective is to maximise `Σ p_t · (d_t - c_t) · Δ_t - k · d_t · Δ_t / η_d`, plus `v · e_T` under [`Terminal::Value`].
