//! Python bindings for `voltarb-core`, built by maturin as the `voltarb._core` extension module.

use pyo3::prelude::*;

/// The `voltarb._core` extension module.
#[pymodule]
mod _core {
    use super::*;

    /// Registers the package version, taken from the crate so Python and Rust cannot disagree.
    #[pymodule_init]
    fn init(m: &Bound<'_, PyModule>) -> PyResult<()> {
        m.add("__version__", env!("CARGO_PKG_VERSION"))
    }
}
