use pyo3::prelude::*;

use hprg_core::Graph as CoreGraph;


// =============================================================================
// Graph
// =============================================================================

#[pyclass(name = "Graph")]
pub struct Graph {
    inner: CoreGraph,
}

impl Graph {
    pub fn from_core(inner: CoreGraph) -> Self {
        Self { inner }
    }

    pub fn core(&self) -> &CoreGraph {
        &self.inner
    }

    pub fn core_mut(&mut self) -> &mut CoreGraph {
        &mut self.inner
    }
}


// =============================================================================
// Python methods
// =============================================================================

#[pymethods]
impl Graph {
    fn __repr__(&self) -> String {
        self.inner.to_string()
    }

    fn __str__(&self) -> String {
        self.__repr__()
    }
}


// =============================================================================
// Module registration
// =============================================================================

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Graph>()?;
    Ok(())
}


