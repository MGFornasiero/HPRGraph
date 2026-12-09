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


// =============================================================================
// Internal structures
// =============================================================================



#[derive(Debug)]
pub struct Graph {
    pub interface: Interface,
    pub metadata: Metadata,
    pub core: CoreGraph,
}


