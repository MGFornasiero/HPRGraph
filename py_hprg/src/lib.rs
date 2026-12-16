use pyo3::prelude::*;

mod public_types;
mod builder;
mod graph;
mod generators;
mod algorithms;

#[pymodule]
fn py_hprg(m: &Bound<'_, PyModule>) -> PyResult<()> {

    public_types::register(m)?;
    builder::register(m)?;
    graph::register(m)?;
    generators::register(m)?;
    algorithms::register(m)?;

    Ok(())
}