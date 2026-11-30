use pyo3::prelude::*;

#[pyfunction]
fn add(left: u64, right: u64) -> u64 {
    // Make sure this matches your core crate's name
    hprg_core::add(left, right)
}

#[pymodule]
fn py_hprg(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(add, m)?)?;
    Ok(())
}
