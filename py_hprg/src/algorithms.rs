use std::collections::HashMap;

use pyo3::prelude::*;
use pyo3::exceptions::PyValueError;

use hprg_core::{
    EngineId,
    Graph as CoreGraph,

    basic_bfs as core_bfs,
    basic_dfs as core_dfs,
    basic_dijkstra as core_dijkstra,
    basic_bellman_ford as core_bellman_ford,
    basic_kahn as core_kahn,
    basic_astar as core_astar,
    basic_tarjan as core_tarjan,
    basic_kosaraju as core_kosaraju,
};

use crate::graph::Graph;


// =============================================================================
// Error conversion
// =============================================================================

fn graph_error<E: std::fmt::Display>(error: E) -> PyErr {
    PyValueError::new_err(error.to_string())
}


// =============================================================================
// EngineId -> External ID
// =============================================================================

fn external_id(
    graph: &CoreGraph,
    engine_id: &EngineId,
) -> PyResult<String> {

    graph
        .interface
        .get_node_external_id(engine_id)
        .map(|id| id.to_string())
        .map_err(graph_error)
}


// =============================================================================
// Convert Vec<EngineId> -> Vec<String>
// =============================================================================

fn external_ids(
    graph: &CoreGraph,
    engine_ids: Vec<EngineId>,
) -> PyResult<Vec<String>> {

    engine_ids
        .iter()
        .map(|id| external_id(graph, id))
        .collect()
}


// =============================================================================
// Convert distances
//
// AHashMap<EngineId, f64> -> HashMap<String, f64>
// =============================================================================

fn external_distances(
    graph: &CoreGraph,
    distances: impl IntoIterator<Item = (EngineId, f64)>,
) -> PyResult<HashMap<String, f64>> {

    distances
        .into_iter()
        .map(|(engine_id, distance)| {

            let id = external_id(graph, &engine_id)?;

            Ok((id, distance))
        })
        .collect()
}


// =============================================================================
// Convert strongly connected components
//
// Vec<Vec<EngineId>> -> Vec<Vec<String>>
// =============================================================================

fn external_components(
    graph: &CoreGraph,
    components: Vec<Vec<EngineId>>,
) -> PyResult<Vec<Vec<String>>> {

    components
        .into_iter()
        .map(|component| external_ids(graph, component))
        .collect()
}


// =============================================================================
// A* Heuristics
// =============================================================================

#[pyclass(name = "Heuristic", eq, eq_int)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heuristic {

    // No heuristic information.
    // A* behaves as a uniform-cost shortest-path search.
    Zero,
}


// =============================================================================
// BFS
// =============================================================================

#[pyfunction]
fn basic_bfs(
    graph: PyRef<'_, Graph>,
    start_external_id: &str,
    worker_count: usize,
) -> PyResult<Vec<String>> {

    let core = graph.core();

    // Execute the original Rust algorithm.
    let result = core_bfs(
        core,
        start_external_id,
        worker_count,
    )
    .map_err(graph_error)?;

    // Convert internal IDs only after computation.
    external_ids(core, result)
}


// =============================================================================
// DFS
// =============================================================================

#[pyfunction]
fn basic_dfs(
    graph: PyRef<'_, Graph>,
    start_external_id: &str,
    worker_count: usize,
) -> PyResult<Vec<String>> {

    let core = graph.core();

    let result = core_dfs(
        core,
        start_external_id,
        worker_count,
    )
    .map_err(graph_error)?;

    external_ids(core, result)
}


// =============================================================================
// Dijkstra
// =============================================================================

#[pyfunction]
fn basic_dijkstra(
    graph: PyRef<'_, Graph>,
    start_external_id: &str,
) -> PyResult<HashMap<String, f64>> {

    let core = graph.core();

    let result = core_dijkstra(
        core,
        start_external_id,
    )
    .map_err(graph_error)?;

    external_distances(core, result)
}


// =============================================================================
// Bellman-Ford
// =============================================================================

#[pyfunction]
fn basic_bellman_ford(
    graph: PyRef<'_, Graph>,
    start_external_id: &str,
    worker_count: usize,
) -> PyResult<HashMap<String, f64>> {

    let core = graph.core();

    let result = core_bellman_ford(
        core,
        start_external_id,
        worker_count,
    )
    .map_err(graph_error)?;

    external_distances(core, result)
}


// =============================================================================
// Kahn - Topological sorting
// =============================================================================

#[pyfunction]
fn basic_kahn(
    graph: PyRef<'_, Graph>,
    worker_count: usize,
) -> PyResult<Vec<String>> {

    let core = graph.core();

    let result = core_kahn(
        core,
        worker_count,
    )
    .map_err(graph_error)?;

    external_ids(core, result)
}


// =============================================================================
// A* Search
// =============================================================================

#[pyfunction]
#[pyo3(signature = (
    graph,
    start_external_id,
    goal_external_id,
    worker_count,
    heuristic = None
))]
fn basic_astar(
    graph: PyRef<'_, Graph>,
    start_external_id: &str,
    goal_external_id: &str,
    worker_count: usize,
    heuristic: Option<PyRef<'_, Heuristic>>,
) -> PyResult<Option<f64>> {

    let selected = heuristic
        .as_deref()
        .copied()
        .unwrap_or(Heuristic::Zero);

    let core = graph.core();

    match selected {

        Heuristic::Zero => {

            // The basic heuristic does not require
            // information about the current node or goal.
            let heuristic_fn =
                |_current: EngineId, _goal: EngineId| -> f64 {
                    0.0
                };

            core_astar(
                core,
                start_external_id,
                goal_external_id,
                worker_count,
                heuristic_fn,
            )
            .map_err(graph_error)
        }
    }
}


// =============================================================================
// Tarjan - Strongly connected components
// =============================================================================

#[pyfunction]
fn basic_tarjan(
    graph: PyRef<'_, Graph>,
) -> PyResult<Vec<Vec<String>>> {

    let core = graph.core();

    let result = core_tarjan(core)
        .map_err(graph_error)?;

    external_components(core, result)
}


// =============================================================================
// Kosaraju - Strongly connected components
// =============================================================================

#[pyfunction]
fn basic_kosaraju(
    graph: PyRef<'_, Graph>,
) -> PyResult<Vec<Vec<String>>> {

    let core = graph.core();

    let result = core_kosaraju(core)
        .map_err(graph_error)?;

    external_components(core, result)
}


// =============================================================================
// Module registration
// =============================================================================

pub fn register(
    m: &Bound<'_, PyModule>,
) -> PyResult<()> {

    // -------------------------------------------------------------------------
    // Heuristics
    // -------------------------------------------------------------------------

    m.add_class::<Heuristic>()?;

    // -------------------------------------------------------------------------
    // Traversal algorithms
    // -------------------------------------------------------------------------

    m.add_function(
        wrap_pyfunction!(basic_bfs, m)?
    )?;

    m.add_function(
        wrap_pyfunction!(basic_dfs, m)?
    )?;

    // -------------------------------------------------------------------------
    // Shortest-path algorithms
    // -------------------------------------------------------------------------

    m.add_function(
        wrap_pyfunction!(basic_dijkstra, m)?
    )?;

    m.add_function(
        wrap_pyfunction!(basic_bellman_ford, m)?
    )?;

    m.add_function(
        wrap_pyfunction!(basic_astar, m)?
    )?;

    // -------------------------------------------------------------------------
    // Topological sorting
    // -------------------------------------------------------------------------

    m.add_function(
        wrap_pyfunction!(basic_kahn, m)?
    )?;

    // -------------------------------------------------------------------------
    // Strongly connected components
    // -------------------------------------------------------------------------

    m.add_function(
        wrap_pyfunction!(basic_tarjan, m)?
    )?;

    m.add_function(
        wrap_pyfunction!(basic_kosaraju, m)?
    )?;

    Ok(())
}