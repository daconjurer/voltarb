# The optimisation model

What the solver optimises, with `P` the power rating, `E` the capacity, `η_c` and `η_d` the charge and discharge efficiencies, `k` the degradation cost and `p_t` the price.

{{#include ../../docs/domain/model.md}}

[terminal condition]: concepts.md#terminal-condition
[cycle cap]: concepts.md#cycle-cap
[exclusive]: concepts.md#exclusive-operation
[`Terminal::Value`]: ../api/rust/voltarb_core/schedule/enum.Terminal.html#variant.Value
