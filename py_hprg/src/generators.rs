use pyo3::prelude::*;
use pyo3::exceptions::PyValueError;

use jiff::ZonedDateTime;

use hprg_core::{
    complete_graph as core_complete_graph,
    complete_graph_with_temporal as core_complete_graph_with_temporal,
    sparse_graph as core_sparse_graph,
    sparse_graph_with_temporal as core_sparse_graph_with_temporal,
};

use crate::public_types::{
    GraphConfig,
    GraphData,
};


// =============================================================================
// Utilities
// =============================================================================

fn parse_timestamps(
    timestamps: Vec<String>,
) -> PyResult<Vec<ZonedDateTime>> {
    timestamps
        .into_iter()
        .enumerate()
        .map(|(index, value)| {
            value
                .parse::<ZonedDateTime>()
                .map_err(|e| {
                    PyValueError::new_err(format!(
                        "Invalid timestamp at index {}: {}",
                        index, e
                    ))
                })
        })
        .collect()
}


// =============================================================================
// Complete graph
// =============================================================================

#[pyfunction]
pub fn complete_graph(
    n: usize,
    config: PyRef<'_, GraphConfig>,
) -> PyResult<GraphData> {

    let core_config = config.to_core();
    let python_config = (*config).clone();

    let data = core_complete_graph(
        n,
        core_config,
    )
    .map_err(|e| PyValueError::new_err(e.to_string()))?;

    Ok(GraphData::from_core(data, python_config))
}


// =============================================================================
// Complete graph with temporal information
// =============================================================================

#[pyfunction]
pub fn complete_graph_with_temporal(
    n: usize,
    config: PyRef<'_, GraphConfig>,
    timestamps: Vec<String>,
) -> PyResult<GraphData> {

    let core_config = config.to_core();
    let python_config = (*config).clone();

    let timestamps = parse_timestamps(timestamps)?;

    let data = core_complete_graph_with_temporal(
        n,
        core_config,
        timestamps,
    )
    .map_err(|e| PyValueError::new_err(e.to_string()))?;

    Ok(GraphData::from_core(data, python_config))
}


// =============================================================================
// Sparse graph
// =============================================================================

#[pyfunction]
#[pyo3(signature = (
    n,
    config,
    probability,
    seed = None
))]
pub fn sparse_graph(
    n: usize,
    config: PyRef<'_, GraphConfig>,
    probability: f64,
    seed: Option<u64>,
) -> PyResult<GraphData> {

    let core_config = config.to_core();
    let python_config = (*config).clone();

    let data = core_sparse_graph(
        n,
        core_config,
        probability,
        seed,
    )
    .map_err(|e| PyValueError::new_err(e.to_string()))?;

    Ok(GraphData::from_core(data, python_config))
}


// =============================================================================
// Sparse graph with temporal information
// =============================================================================

#[pyfunction]
#[pyo3(signature = (
    n,
    config,
    probability,
    timestamps,
    seed = None
))]
pub fn sparse_graph_with_temporal(
    n: usize,
    config: PyRef<'_, GraphConfig>,
    probability: f64,
    timestamps: Vec<String>,
    seed: Option<u64>,
) -> PyResult<GraphData> {

    let core_config = config.to_core();
    let python_config = (*config).clone();

    let timestamps = parse_timestamps(timestamps)?;

    let data = core_sparse_graph_with_temporal(
        n,
        core_config,
        probability,
        seed,
        timestamps,
    )
    .map_err(|e| PyValueError::new_err(e.to_string()))?;

    Ok(GraphData::from_core(data, python_config))
}


// =============================================================================
// Module registration
// =============================================================================

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {

    m.add_function(
        wrap_pyfunction!(complete_graph, m)?
    )?;

    m.add_function(
        wrap_pyfunction!(complete_graph_with_temporal, m)?
    )?;

    m.add_function(
        wrap_pyfunction!(sparse_graph, m)?
    )?;

    m.add_function(
        wrap_pyfunction!(sparse_graph_with_temporal, m)?
    )?;

    Ok(())
}
