use pyo3::prelude::*;
use pyo3::exceptions::{PyRuntimeError, PyValueError};

use hprg_core::{
    GraphBuilder as CoreGraphBuilder,
    GraphBuildState as CoreGraphBuildState,
};

use hprg_core::{
    Direction as CoreDirection,
    Multiplicity as CoreMultiplicity,
    TemporalMode as CoreTemporalMode,
    GraphBuilder as CoreGraphBuilder,
};

use crate::public_types::{
    Direction,
    Multiplicity,
    TemporalMode,
    Node,
    Edge,
};

use crate::graph::Graph;


// =============================================================================
// GraphBuildState
// =============================================================================

#[pyclass(name = "GraphBuildState", eq, eq_int)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphBuildState {
    Initialize,
    Setup,
    NodesBuilt,
    EdgesBuilt,
    TopologyFixed,
    MetricsCalculated,
    ReadyForUse,
    Ready,
    Aborted,
}

impl From<CoreGraphBuildState> for GraphBuildState {
    fn from(value: CoreGraphBuildState) -> Self {
        match value {
            CoreGraphBuildState::Initialize => Self::Initialize,
            CoreGraphBuildState::Setup => Self::Setup,
            CoreGraphBuildState::NodesBuilt => Self::NodesBuilt,
            CoreGraphBuildState::EdgesBuilt => Self::EdgesBuilt,
            CoreGraphBuildState::TopologyFixed => Self::TopologyFixed,
            CoreGraphBuildState::MetricsCalculated => Self::MetricsCalculated,
            CoreGraphBuildState::ReadyForUse => Self::ReadyForUse,
            CoreGraphBuildState::Ready => Self::Ready,
            CoreGraphBuildState::Aborted => Self::Aborted,
        }
    }
}


// =============================================================================
// GraphBuilder
// =============================================================================

#[pyclass(name = "GraphBuilder")]
pub struct GraphBuilder {
    inner: Option<CoreGraphBuilder>,
    building_state: GraphBuildState,
}

impl GraphBuilder {

    fn core_mut(&mut self) -> PyResult<&mut CoreGraphBuilder> {
        self.inner.as_mut().ok_or_else(|| {
            PyRuntimeError::new_err(
                "GraphBuilder has already been consumed"
            )
        })
    }
}


// =============================================================================
// Python methods
// =============================================================================

#[pymethods]
impl GraphBuilder {

    // -------------------------------------------------------------------------
    // Constructor
    // -------------------------------------------------------------------------

    #[new]
    #[pyo3(signature = (
        direction = None,
        multiplicity = None,
        temporal = None
    ))]
    fn new(
        direction: Option<PyRef<'_, Direction>>,
        multiplicity: Option<PyRef<'_, Multiplicity>>,
        temporal: Option<PyRef<'_, TemporalMode>>,
    ) -> Self {

        let direction = direction
            .map(|value| *value)
            .unwrap_or(Direction::Directed);

        let multiplicity = multiplicity
            .map(|value| *value)
            .unwrap_or(Multiplicity::Multi);

        let temporal = temporal
            .map(|value| *value)
            .unwrap_or(TemporalMode::Optional);

        let direction: CoreDirection = direction.into();
        let multiplicity: CoreMultiplicity = multiplicity.into();
        let temporal: CoreTemporalMode = temporal.into();

        Self {
            inner: Some(CoreGraphBuilder::new(
                direction,
                multiplicity,
                temporal,
            )),
            building_state: GraphBuildState::Initialize,
        }
    }

    // -------------------------------------------------------------------------
    // Initialize nodes
    // -------------------------------------------------------------------------

    fn initialize_nodes(
        &mut self,
        nodes: Vec<PyRef<'_, Node>>,
    ) -> PyResult<GraphBuildState> {

        let nodes = nodes
            .iter()
            .map(|node| node.to_core())
            .collect();

        let state = self
            .core_mut()?
            .initialize_nodes(nodes)
            .map_err(|e| {
                PyValueError::new_err(e.to_string())
            })?;

        self.building_state = state.into();

        Ok(self.building_state)
    }

    // -------------------------------------------------------------------------
    // Initialize edges
    // -------------------------------------------------------------------------

    fn initialize_edges(
        &mut self,
        edges: Vec<PyRef<'_, Edge>>,
    ) -> PyResult<GraphBuildState> {

        let edges = edges
            .iter()
            .map(|edge| edge.to_core())
            .collect();

        let state = self
            .core_mut()?
            .initialize_edges(edges)
            .map_err(|e| {
                PyValueError::new_err(e.to_string())
            })?;

        self.building_state = state.into();

        Ok(self.building_state)
    }

    // -------------------------------------------------------------------------
    // Calculate metrics
    // -------------------------------------------------------------------------

    fn calculate_metrics(
        &mut self,
    ) -> PyResult<GraphBuildState> {

        let state = self
            .core_mut()?
            .calculate_metrics()
            .map_err(|e| {
                PyValueError::new_err(e.to_string())
            })?;

        self.building_state = state.into();

        Ok(self.building_state)
    }

    // -------------------------------------------------------------------------
    // Build
    // -------------------------------------------------------------------------

    fn build(&mut self) -> PyResult<Graph> {

        // The core build() consumes self.
        // Option::take() transfers ownership without cloning.

        let builder = self.inner.take().ok_or_else(|| {
            PyRuntimeError::new_err(
                "GraphBuilder has already been consumed"
            )
        })?;

        let graph = builder
            .build()
            .map_err(|e| {
                PyValueError::new_err(e.to_string())
            })?;

        self.building_state = GraphBuildState::Ready;

        Ok(Graph::from_core(graph))
    }

    // -------------------------------------------------------------------------
    // Display
    // -------------------------------------------------------------------------

    fn __repr__(&self) -> String {
        match &self.inner {
            Some(builder) => builder.to_string(),

            None => format!(
                "GraphBuilder [state: {:?}, consumed: true]",
                self.building_state
            ),
        }
    }

    fn __str__(&self) -> String {
        self.__repr__()
    }
}


// =============================================================================
// Module registration
// =============================================================================

pub fn register(
    m: &Bound<'_, PyModule>,
) -> PyResult<()> {

    m.add_class::<GraphBuildState>()?;
    m.add_class::<GraphBuilder>()?;

    Ok(())
}
