use pyo3::prelude::*;
use pyo3::exceptions::PyValueError;
use pyo3::types::PyAny;
use pyo3::types::PyDict;

use pythonize::{depythonize, pythonize};

use hprg_core::{
    Direction as CoreDirection,
    Multiplicity as CoreMultiplicity,
    TemporalMode as CoreTemporalMode,
    GraphConfig as CoreGraphConfig,
    Node as CoreNode,
    Edge as CoreEdge,
    GraphData as CoreGraphData,
    Properties,
};

use jiff::ZonedDateTime;


// =============================================================================
// Conversion utilities
// =============================================================================

fn properties_from_python(
    value: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<Properties>> {
    match value {
        None => Ok(None),

        Some(value) if value.is_none() => Ok(None),

        Some(value) => {
            let properties: Properties = depythonize(value)
                .map_err(|e| PyValueError::new_err(e.to_string()))?;

            Ok(Some(properties))
        }
    }
}

fn properties_to_python(
    py: Python<'_>,
    properties: &Option<Properties>,
) -> PyResult<Py<PyAny>> {
    match properties {
        Some(properties) => {
            Ok(pythonize(py, properties)?.unbind())
        }

        None => Ok(py.None()),
    }
}

fn timestamp_from_python(
    timestamp: Option<String>,
) -> PyResult<Option<ZonedDateTime>> {
    timestamp
        .map(|value| {
            value
                .parse::<ZonedDateTime>()
                .map_err(|e| PyValueError::new_err(e.to_string()))
        })
        .transpose()
}

fn timestamp_to_python(
    timestamp: &Option<ZonedDateTime>,
) -> Option<String> {
    timestamp.as_ref().map(|value| value.to_string())
}


// =============================================================================
// Direction
// =============================================================================

#[pyclass(name = "Direction", eq, eq_int)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Directed,
    Undirected,
}

impl From<Direction> for CoreDirection {
    fn from(value: Direction) -> Self {
        match value {
            Direction::Directed => CoreDirection::Directed,
            Direction::Undirected => CoreDirection::Undirected,
        }
    }
}

impl From<&CoreDirection> for Direction {
    fn from(value: &CoreDirection) -> Self {
        match value {
            CoreDirection::Directed => Direction::Directed,
            CoreDirection::Undirected => Direction::Undirected,
        }
    }
}


// =============================================================================
// Multiplicity
// =============================================================================

#[pyclass(name = "Multiplicity", eq, eq_int)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Multiplicity {
    Single,
    Multi,
}

impl From<Multiplicity> for CoreMultiplicity {
    fn from(value: Multiplicity) -> Self {
        match value {
            Multiplicity::Single => CoreMultiplicity::Single,
            Multiplicity::Multi => CoreMultiplicity::Multi,
        }
    }
}

impl From<&CoreMultiplicity> for Multiplicity {
    fn from(value: &CoreMultiplicity) -> Self {
        match value {
            CoreMultiplicity::Single => Multiplicity::Single,
            CoreMultiplicity::Multi => Multiplicity::Multi,
        }
    }
}


// =============================================================================
// TemporalMode
// =============================================================================

#[pyclass(name = "TemporalMode", eq, eq_int)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemporalMode {
    Required,
    Optional,
    Disabled,
}

impl From<TemporalMode> for CoreTemporalMode {
    fn from(value: TemporalMode) -> Self {
        match value {
            TemporalMode::Required => CoreTemporalMode::Required,
            TemporalMode::Optional => CoreTemporalMode::Optional,
            TemporalMode::Disabled => CoreTemporalMode::Disabled,
        }
    }
}

impl From<&CoreTemporalMode> for TemporalMode {
    fn from(value: &CoreTemporalMode) -> Self {
        match value {
            CoreTemporalMode::Required => TemporalMode::Required,
            CoreTemporalMode::Optional => TemporalMode::Optional,
            CoreTemporalMode::Disabled => TemporalMode::Disabled,
        }
    }
}


// =============================================================================
// GraphConfig
// =============================================================================

#[pyclass(name = "GraphConfig")]
#[derive(Debug, Clone)]
pub struct GraphConfig {
    inner: CoreGraphConfig,
    direction: Direction,
    multiplicity: Multiplicity,
    temporal: TemporalMode,
    allow_loop: bool,
}

impl GraphConfig {
    pub fn to_core(&self) -> CoreGraphConfig {
        self.inner.clone()
    }

    pub fn from_core(
        inner: CoreGraphConfig,
        direction: Direction,
        multiplicity: Multiplicity,
        temporal: TemporalMode,
        allow_loop: bool,
    ) -> Self {
        Self {
            inner,
            direction,
            multiplicity,
            temporal,
            allow_loop,
        }
    }
}

#[pymethods]
impl GraphConfig {

    #[new]
    #[pyo3(signature = (
        direction = None,
        multiplicity = None,
        temporal = None,
        allow_loop = true
    ))]
    fn new(
        direction: Option<PyRef<'_, Direction>>,
        multiplicity: Option<PyRef<'_, Multiplicity>>,
        temporal: Option<PyRef<'_, TemporalMode>>,
        allow_loop: bool,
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

        let inner = CoreGraphConfig::new(
            direction.into(),
            multiplicity.into(),
            temporal.into(),
            allow_loop,
        );

        Self {
            inner,
            direction,
            multiplicity,
            temporal,
            allow_loop,
        }
    }

    #[getter]
    fn direction(&self) -> Direction {
        self.direction
    }

    #[getter]
    fn multiplicity(&self) -> Multiplicity {
        self.multiplicity
    }

    #[getter]
    fn temporal(&self) -> TemporalMode {
        self.temporal
    }

    #[getter]
    fn allow_loop(&self) -> bool {
        self.allow_loop
    }

    fn __repr__(&self) -> String {
        self.inner.to_string()
    }
}

// =============================================================================
// Node
// =============================================================================

#[pyclass(name = "Node")]
#[derive(Debug, Clone)]
pub struct Node {
    inner: CoreNode,
}

impl Node {
    pub fn to_core(&self) -> CoreNode {
        self.inner.clone()
    }

    pub fn from_core(inner: CoreNode) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl Node {
    // -------------------------------------------------------------------------
    // Constructor
    // -------------------------------------------------------------------------
    #[new]
    #[pyo3(signature = (
        id,
        name = None,
        weight = None,
        capacity = None,
        cost = None,
        properties = None
    ))]
    fn new(
        id: String,
        name: Option<String>,
        weight: Option<f64>,
        capacity: Option<f64>,
        cost: Option<f64>,
        properties: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let mut inner = CoreNode::new(id);

        inner.name = name;
        inner.weight = weight;
        inner.capacity = capacity;
        inner.cost = cost;
        inner.properties = properties_from_python(properties)?;

        Ok(Self { inner })
    }

    // -------------------------------------------------------------------------
    // ID
    // -------------------------------------------------------------------------
    #[getter]
    fn id(&self) -> String {
        self.inner.id.clone()
    }

    // -------------------------------------------------------------------------
    // Name
    // -------------------------------------------------------------------------
    #[getter]
    fn name(&self) -> Option<String> {
        self.inner.name.clone()
    }

    #[setter]
    fn set_name(&mut self, value: Option<String>) {
        self.inner.name = value;
    }

    // -------------------------------------------------------------------------
    // Weight
    // -------------------------------------------------------------------------
    #[getter]
    fn weight(&self) -> Option<f64> {
        self.inner.weight
    }

    #[setter]
    fn set_weight(&mut self, value: Option<f64>) {
        self.inner.weight = value;
    }

    // -------------------------------------------------------------------------
    // Capacity
    // -------------------------------------------------------------------------
    #[getter]
    fn capacity(&self) -> Option<f64> {
        self.inner.capacity
    }

    #[setter]
    fn set_capacity(&mut self, value: Option<f64>) {
        self.inner.capacity = value;
    }

    // -------------------------------------------------------------------------
    // Cost
    // -------------------------------------------------------------------------
    #[getter]
    fn cost(&self) -> Option<f64> {
        self.inner.cost
    }

    #[setter]
    fn set_cost(&mut self, value: Option<f64>) {
        self.inner.cost = value;
    }

    // -------------------------------------------------------------------------
    // Properties
    // -------------------------------------------------------------------------
    #[getter]
    fn properties(
        &self,
        py: Python<'_>,
    ) -> PyResult<Py<PyAny>> {
        properties_to_python(
            py,
            &self.inner.properties,
        )
    }

    #[setter]
    fn set_properties(
        &mut self,
        value: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        self.inner.properties =
            properties_from_python(Some(value))?;

        Ok(())
    }

    // -------------------------------------------------------------------------
    // Representation
    // -------------------------------------------------------------------------
    fn __repr__(&self) -> String {
        self.inner.to_string()
    }
}


// =============================================================================
// Edge
// =============================================================================

// =============================================================================
// Edge
// =============================================================================

#[pyclass(name = "Edge")]
#[derive(Debug, Clone)]
pub struct Edge {
    inner: CoreEdge,
}

impl Edge {
    pub fn to_core(&self) -> CoreEdge {
        self.inner.clone()
    }

    pub fn from_core(inner: CoreEdge) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl Edge {

    // -------------------------------------------------------------------------
    // Constructor
    // -------------------------------------------------------------------------

    #[new]
    #[pyo3(signature = (
        id,
        from_,
        to,
        name = None,
        weight = None,
        timestamp = None,
        properties = None
    ))]
    fn new(
        id: String,
        from_: String,
        to: String,
        name: Option<String>,
        weight: Option<f64>,
        timestamp: Option<String>,
        properties: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {

        let timestamp = timestamp_from_python(timestamp)?;

        let properties = properties_from_python(properties)?;

        let inner = CoreEdge::new(
            id,
            from_,
            to,
            name,
            weight,
            timestamp,
            properties,
        );

        Ok(Self { inner })
    }

    // -------------------------------------------------------------------------
    // ID
    // -------------------------------------------------------------------------

    #[getter]
    fn id(&self) -> String {
        self.inner.id.clone()
    }

    // -------------------------------------------------------------------------
    // From
    // -------------------------------------------------------------------------

    #[getter]
    fn from_(&self) -> String {
        self.inner.from.clone()
    }

    // -------------------------------------------------------------------------
    // To
    // -------------------------------------------------------------------------

    #[getter]
    fn to(&self) -> String {
        self.inner.to.clone()
    }

    // -------------------------------------------------------------------------
    // Name
    // -------------------------------------------------------------------------

    #[getter]
    fn name(&self) -> Option<String> {
        self.inner.name.clone()
    }

    #[setter]
    fn set_name(&mut self, value: Option<String>) {
        self.inner.name = value;
    }

    // -------------------------------------------------------------------------
    // Weight
    // -------------------------------------------------------------------------

    #[getter]
    fn weight(&self) -> Option<f64> {
        self.inner.weight
    }

    #[setter]
    fn set_weight(&mut self, value: Option<f64>) {
        self.inner.weight = value;
    }

    // -------------------------------------------------------------------------
    // Timestamp
    // -------------------------------------------------------------------------

    #[getter]
    fn timestamp(&self) -> Option<String> {
        timestamp_to_python(&self.inner.timestamp)
    }

    #[setter]
    fn set_timestamp(
        &mut self,
        value: Option<String>,
    ) -> PyResult<()> {

        self.inner.timestamp = timestamp_from_python(value)?;

        Ok(())
    }

    // -------------------------------------------------------------------------
    // Properties
    // -------------------------------------------------------------------------

    #[getter]
    fn properties(
        &self,
        py: Python<'_>,
    ) -> PyResult<Py<PyAny>> {

        properties_to_python(
            py,
            &self.inner.properties,
        )
    }

    #[setter]
    fn set_properties(
        &mut self,
        value: &Bound<'_, PyAny>,
    ) -> PyResult<()> {

        self.inner.properties =
            properties_from_python(Some(value))?;

        Ok(())
    }

    // -------------------------------------------------------------------------
    // Representation
    // -------------------------------------------------------------------------

    fn __repr__(&self) -> String {
        format!(
            "Edge [id: {}, from: {}, to: {}]",
            self.inner.id,
            self.inner.from,
            self.inner.to,
        )
    }

    fn __str__(&self) -> String {
        self.__repr__()
    }
}

// =============================================================================
// GraphData
// =============================================================================

#[pyclass(name = "GraphData")]
#[derive(Debug, Clone)]
pub struct GraphData {
    inner: CoreGraphData,
    config: GraphConfig,
}

impl GraphData {
    pub fn to_core(&self) -> CoreGraphData {
        self.inner.clone()
    }

    pub fn from_core(
        inner: CoreGraphData,
        config: GraphConfig,
    ) -> Self {
        Self { inner, config }
    }
}

#[pymethods]
impl GraphData {

    // -------------------------------------------------------------------------
    // Constructors
    // -------------------------------------------------------------------------

    #[new]
    #[pyo3(signature = (config, with_nodes = true))]
    fn new(
        config: PyRef<'_, GraphConfig>,
        with_nodes: bool,
    ) -> Self {
        let config = config.clone();

        let inner = CoreGraphData::new(
            config.to_core(),
            with_nodes,
        );

        Self { inner, config }
    }

    #[staticmethod]
    fn from_lists(
        config: PyRef<'_, GraphConfig>,
        nodes: Option<Vec<PyRef<'_, Node>>>,
        edges: Vec<PyRef<'_, Edge>>,
    ) -> Self {
        let config = config.clone();

        let nodes = nodes.map(|items| {
            items
                .iter()
                .map(|node| node.to_core())
                .collect()
        });

        let edges = edges
            .iter()
            .map(|edge| edge.to_core())
            .collect();

        let inner = CoreGraphData::from_lists(
            config.to_core(),
            nodes,
            edges,
        );

        Self { inner, config }
    }

    // -------------------------------------------------------------------------
    // Nodes
    // -------------------------------------------------------------------------

    fn add_node(
        &mut self,
        node: PyRef<'_, Node>,
    ) -> PyResult<()> {
        self.inner
            .add_node(node.to_core())
            .map_err(|e| {
                PyValueError::new_err(e.to_string())
            })
    }

    fn add_nodes(
        &mut self,
        nodes: Vec<PyRef<'_, Node>>,
    ) -> PyResult<()> {
        let nodes = nodes
            .iter()
            .map(|node| node.to_core());

        self.inner
            .add_nodes(nodes)
            .map_err(|e| {
                PyValueError::new_err(e.to_string())
            })
    }

    // -------------------------------------------------------------------------
    // Edges
    // -------------------------------------------------------------------------

    fn add_edge(
        &mut self,
        edge: PyRef<'_, Edge>,
    ) {
        self.inner.add_edge(edge.to_core());
    }

    fn add_edges(
        &mut self,
        edges: Vec<PyRef<'_, Edge>>,
    ) {
        let edges = edges
            .iter()
            .map(|edge| edge.to_core());

        self.inner.add_edges(edges);
    }

    fn to_networkx_edges(
        &self,
        py: Python<'_>,
    ) -> PyResult<Vec<(String, String, Py<PyDict>)>> {

        let mut result = Vec::with_capacity(self.inner.edges.len());

        for edge in &self.inner.edges {

            let attributes = PyDict::new(py);

            attributes.set_item("id", &edge.id)?;
            attributes.set_item("name", &edge.name)?;
            attributes.set_item("weight", edge.weight)?;

            attributes.set_item(
                "timestamp",
                edge.timestamp.as_ref().map(|t| t.to_string()),
            )?;

            result.push((
                edge.from.clone(),
                edge.to.clone(),
                attributes.unbind(),
            ));
        }

        Ok(result)
    }

    // -------------------------------------------------------------------------
    // Properties
    // -------------------------------------------------------------------------

    #[getter]
    fn nodes(&self) -> Option<Vec<Node>> {
        self.inner.nodes.as_ref().map(|nodes| {
            nodes
                .iter()
                .cloned()
                .map(Node::from_core)
                .collect()
        })
    }

    #[getter]
    fn edges(&self) -> Vec<Edge> {
        self.inner.edges
            .iter()
            .cloned()
            .map(Edge::from_core)
            .collect()
    }

    #[getter]
    fn config(&self) -> GraphConfig {
        self.config.clone()
    }

    // -------------------------------------------------------------------------
    // Display
    // -------------------------------------------------------------------------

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

pub fn register(
    m: &Bound<'_, PyModule>,
) -> PyResult<()> {
    m.add_class::<Direction>()?;
    m.add_class::<Multiplicity>()?;
    m.add_class::<TemporalMode>()?;

    m.add_class::<GraphConfig>()?;

    m.add_class::<Node>()?;
    m.add_class::<Edge>()?;
    m.add_class::<GraphData>()?;

    Ok(())
}



