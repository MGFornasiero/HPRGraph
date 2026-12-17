use jiff::ZonedDateTime;
use uuid::Uuid;

use crate::{
    Properties,
    EngineId,
    Connection,
    GraphError,
};

use crate::connection::deterministic_uuid;



// =============================================================================
// External structures
// =============================================================================

#[derive(Debug,Clone)]
pub struct Node {
    pub id: String,
    pub name: Option<String> ,
    pub weight: Option<f64> ,
    pub capacity: Option<f64>,
    pub cost: Option<f64>, //costs or penalties
    pub properties: Option<Properties>,
}

impl Node {
    pub fn new(id: String) -> Node {
        Node {
            id,
            name: None,
            weight: None,
            capacity: None,
            cost: None,
            properties: None,
        }
    }
}

impl std::fmt::Display for Node {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.name {
            Some(name) => write!(f, "Node [{} | {}]", self.id, name),
            None => write!(f, "Node [{}]", self.id),
        }
    }
}


#[derive(Debug, Clone)]
pub struct Edge {
    pub id: String,
    pub from: String,
    pub to: String,
    pub name: Option<String>,
    pub weight: Option<f64>,
    pub timestamp: Option<ZonedDateTime>,
    pub properties: Option<Properties>,
}

impl Edge {
    pub fn new_basic(id: String, from: String, to: String) -> Edge {
        Edge { id, from, to, name: None, weight: None, timestamp: None, properties: None }
    }

    pub fn new(
        id: String,
        from: String,
        to: String,
        name: Option<String>,
        weight: Option<f64>,
        timestamp: Option<ZonedDateTime>,
        properties: Option<Properties>
    ) -> Edge {
        Edge { id, from, to, name, weight, timestamp, properties }
    }
}

pub type Nodes = Vec<Node>;
pub type Edges = Vec<Edge>;

#[derive(Debug, Clone, Default)]
pub enum Direction {
    #[default]
    Directed,
    Undirected,
}

#[derive(Debug, Clone, Default)]
pub enum Multiplicity {
    Single,
    #[default]
    Multi,
}

#[derive(Debug, Clone, Default)]
pub enum TemporalMode {
    Required,
    #[default]
    Optional,
    Disabled,
}

#[derive(Debug, Clone, Default)]
pub struct GraphConfig {
    pub(crate) direction: Direction,
    pub(crate) multiplicity: Multiplicity,
    pub(crate) temporal: TemporalMode,
    pub(crate) allow_loop: bool,
}

impl std::fmt::Display for GraphConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "GraphConfig [direction: {:?}, multiplicity: {:?}, temporal: {:?}, allow_loop: {}]",
            self.direction,
            self.multiplicity,
            self.temporal,
            self.allow_loop
        )
    }
}

impl GraphConfig {
    pub fn new(direction:Direction,multiplicity:Multiplicity,temporal:TemporalMode,allow_loop:bool) -> GraphConfig {
        GraphConfig { direction, multiplicity, temporal,allow_loop }
    }

    pub fn default() -> GraphConfig {
        GraphConfig { direction: Direction::default(), multiplicity: Multiplicity::default(), temporal: TemporalMode::default(),allow_loop:true }
    }

    #[inline]
    pub(crate) fn edge_id(
        &self,
        from: EngineId,
        to: EngineId,
        connection: &Connection,
    ) -> EngineId {
        match self.multiplicity {
            Multiplicity::Multi => {
                Uuid::new_v4()
            }

            Multiplicity::Single => {
                match self.direction {
                    Direction::Directed => {
                        deterministic_uuid(from, to)
                    }

                    Direction::Undirected => {
                        connection.deterministic_uuid()
                    }
                }
            }
        }
    }

    #[inline]
    fn timestamp_is_valid(
        &self,
        timestamp: Option<&ZonedDateTime>,
    ) -> bool {
        match self.temporal {
            TemporalMode::Required => {
                timestamp.is_some()
            }

            TemporalMode::Optional => true,

            TemporalMode::Disabled => {
                timestamp.is_none()
            }
        }
    }
}


// Graph data
#[derive(Debug, Clone)]
pub struct GraphData {
    pub nodes: Option<Vec<Node>>,
    pub edges: Vec<Edge>,
    config: GraphConfig,
}

impl std::fmt::Display for GraphData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "GraphData [nodes: {}, edges: {}, {}]",
            match &self.nodes {
                Some(nodes) => format!("Some({})", nodes.len()),
                None => "None".to_string(),
            },
            self.edges.len(),
            self.config,
        )
    }
}

impl GraphData {
    // ---------------------------------------------------------
    // Constructors
    // ---------------------------------------------------------

    pub fn new(
        config: GraphConfig,
        with_nodes: bool,
    ) -> Self {
        Self {
            config,
            nodes: with_nodes.then(Vec::new),
            edges: Vec::new(),
        }
    }

    pub fn from_lists(
        config: GraphConfig,
        nodes: Option<Vec<Node>>,
        edges: Vec<Edge>,
    ) -> Self {
        Self {
            config,
            nodes,
            edges,
        }
    }

    // ---------------------------------------------------------
    // Configuration
    // ---------------------------------------------------------

    pub fn config(&self) -> &GraphConfig {
        &self.config
    }

    // ---------------------------------------------------------
    // Nodes
    // ---------------------------------------------------------

    pub fn add_node(
        &mut self,
        node: Node,
    ) -> Result<(), GraphError> {
        match &mut self.nodes {
            Some(nodes) => {
                nodes.push(node);
                Ok(())
            }
            None => Err(GraphError::EdgeOnlyCollection),
        }
    }

    pub fn add_nodes<I>(
        &mut self,
        nodes: I,
    ) -> Result<(), GraphError>
    where
        I: IntoIterator<Item = Node>,
    {
        match &mut self.nodes {
            Some(existing) => {
                existing.extend(nodes);
                Ok(())
            }
            None => Err(GraphError::EdgeOnlyCollection),
        }
    }

    // ---------------------------------------------------------
    // Edges
    // ---------------------------------------------------------

    pub fn add_edge(
        &mut self,
        edge: Edge,
    ) {
        self.edges.push(edge);
    }

    pub fn add_edges<I>(
        &mut self,
        edges: I,
    )
    where
        I: IntoIterator<Item = Edge>,
    {
        self.edges.extend(edges);
    }
}
