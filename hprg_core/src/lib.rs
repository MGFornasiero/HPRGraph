// =============================================================================
// Modules
// =============================================================================

mod public_types;
mod connection;
mod adjacency;
mod interface;
mod metadata;
mod core_graph;
mod builder;
mod errors;


// =============================================================================
// Public API
// =============================================================================

pub use public_types::{
    Node,
    Edge,
    Nodes,
    Edges,
    Direction,
    Multiplicity,
    TemporalMode,
    GraphConfig,
};

pub use connection::{
    Connection,
    Link,
};

pub use adjacency::{
    Adjacency,
    AdjacencyView,
    Adjacencies,
    ConnectionView,
    LinkView,
};

pub use interface::{
    Interface,
    ExternalToEngineId,
    EngineToExternalId,
};

pub use metadata::{
    Metadata,
    NodeData,
    EdgeData,
    NodesById,
    EdgeDataById,
};

pub use core_graph::{
    CoreGraph,
    EdgesById,
    EdgesByConnectionHash,
};

pub use builder::{
    GraphBuilder,
    GraphBuildState,
};

pub use errors::{
    GraphError,
    EdgeBuildErrors,
    InvalidEdgeEndpoint,
    DuplicateLogicalEdge,
};


// =============================================================================
// Shared types
// =============================================================================

use jiff::ZonedDateTime;
use serde_json::{Map, Value};
use uuid::Uuid;

pub type Properties = Map<String, Value>;
pub type EngineId = Uuid;

pub type LinkList = Vec<Link>;
pub type ConnectionList = Vec<Connection>;



// =============================================================================
// Configuration and utilities
// =============================================================================

/// Temporary Bloom-filter sizes.
///
/// These values are placeholders for the initial prototype. They should later be
/// supplied through the graph/builder configuration and calculated from the
/// expected number of items and the desired false-positive rate.
const XOR_BLOOM_FILTER_BITS: usize = 1_024;
const CONNECTION_BLOOM_FILTER_BITS: usize = 1_024;
const NODE_BLOOM_FILTER_BITS: usize = 1_024;

pub type Properties = Map<String, Value>;
pub type EngineId = Uuid;

pub type LinkList = Vec<Link>;
pub type ConnectionList = Vec<Connection>;



// =============================================================================
// Internal structures
// =============================================================================





#[derive(Debug, Clone)]
pub struct EdgeRecord {
    pub from: EngineId,
    pub to: EngineId,
    pub weight: Option<f64>,
    pub timestamp: Option<ZonedDateTime>,
}

impl EdgeRecord {
    pub fn new(from: EngineId, to: EngineId, weight: Option<f64>, timestamp: Option<ZonedDateTime>) ->Self {
        EdgeRecord { from, to, weight, timestamp }
    }

    // fn new_cnfcompliant(from: EngineId, to: EngineId, weight: Option<f64>, timestamp: Option<ZonedDateTime>,gconf:GraphConfig) -> Result<Vec<Self>,GraphError> {
    //     let sanitized_timestamp = gconf.temporal_constraint(timestamp)?;
    //     let edgeout = vec![EdgeRecord { 
    //         from, 
    //         to, 
    //         weight, 
    //         sanitized_timestamp
    //     }];

    //     Ok(edgeout)
    // }
}



#[derive(Debug)]
pub struct Graph {
    pub interface: Interface,
    pub metadata: Metadata,
    pub core: CoreGraph,
}


