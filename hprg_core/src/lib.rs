use xxhash_rust::xxh3::{
    xxh3_64,
    //xxh3_128,
};

use crossbeam_channel::{
    bounded,
    Receiver,
    Sender,
    TrySendError,
};

use jiff::ZonedDateTime;
use serde_json::{Map, Value};
use uuid::Uuid;

use rayon::prelude::*;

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
mod algorithms;

mod generators;

// =============================================================================
// Public API
// =============================================================================

// -----------------------------------------------------------------------------
// Graph data and configuration
// -----------------------------------------------------------------------------
pub use public_types::{
    Node,
    Edge,
    Nodes,
    Edges,
    Direction,
    Multiplicity,
    TemporalMode,
    GraphConfig,
    GraphData,
};

// -----------------------------------------------------------------------------
// Graph construction
// -----------------------------------------------------------------------------
pub use builder::{
    GraphBuilder,
    GraphBuildState,
};

// -----------------------------------------------------------------------------
// Graph relationships and read-only views
// -----------------------------------------------------------------------------
pub use connection::{
    Connection,
    Link,
};

pub use adjacency::{
    AdjacencyView,
    ConnectionView,
    LinkView,
};

pub use core_graph::EdgeView;

// -----------------------------------------------------------------------------
// Errors
// -----------------------------------------------------------------------------
pub use errors::{
    GraphError,
    EdgeBuildErrors,
    InvalidEdgeEndpoint,
    DuplicateLogicalEdge,
};

// -----------------------------------------------------------------------------
// Algorithms
// -----------------------------------------------------------------------------
pub use algorithms::{
    basic_bfs,
    basic_dfs,
    basic_dijkstra,
    basic_bellman_ford,
    basic_kahn,
    basic_astar,
    basic_tarjan,
    basic_kosaraju,
};

// -----------------------------------------------------------------------------
// Graph generators
// -----------------------------------------------------------------------------
pub use generators::{
    complete_graph,
    complete_graph_with_temporal,
    sparse_graph,
    sparse_graph_with_temporal,
};

// =============================================================================
// Internal API - visible only within hprg_core
// =============================================================================

pub(crate) use adjacency::{
    Adjacency,
    Adjacencies,
};

pub(crate) use interface::{
    Interface,
    ExternalToEngineId,
    EngineToExternalId,
};

pub(crate) use metadata::{
    Metadata,
    NodeData,
    EdgeData,
    NodesById,
    EdgeDataById,
};

pub(crate) use core_graph::{
    CoreGraph,
    EdgeRecord,
    EdgesById,
    EdgesByConnectionHash,
};

pub(crate) use errors::{
    RelaxationDispatchError,
};

pub(crate) use algorithms::{
    LocalWork,
    LocalDistanceState,
    RelaxationBatch,
    RelaxationDispatcher,
    PipelineState,
    PipelineCoordinator,
    PipelineEvent,
    PipelineEventChannel,
};

// =============================================================================
// Shared types
// =============================================================================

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
//     Graph traits
// =============================================================================

/// Provides node resolution from external identifiers.
///
/// Implementations translate business-level node identifiers into
/// the internal EngineIds used by graph algorithms.
pub trait GraphNodeLookup {

    /// Resolves an external node identifier.
    ///
    /// Returns the corresponding EngineId if the node exists.
    fn resolve_node(
        &self,
        external_id: &str,
    ) -> Result<EngineId, GraphError>;

    /// Checks whether an external node identifier exists.
    ///
    /// This is a convenience method based on resolve_node().
    #[inline]
    fn has_node(&self, external_id: &str) -> bool {
        self.resolve_node(external_id).is_ok()
    }
}

pub trait GraphAdjacency {
    fn get_adjacency_view<'a>(
        &'a self,
        node_id: &'a EngineId,
    ) -> Result<Option<AdjacencyView<'a>>, GraphError>;
}

/// Provides read-only access to graph edges.
///
/// Supports lookup by internal edge ID, directed Link,
/// or direction-independent Connection.
///
/// Lookup operations preserve parallel edges and return
/// borrowed EdgeRecords through EdgeView.
pub trait GraphEdgeLookup {

    /// Retrieves an edge by its internal EngineId.
    ///
    /// Returns an error if the requested EngineId cannot be resolved.
    fn get_edge(
        &self,
        edge_id: &EngineId,
    ) -> Result<EdgeView<'_>, GraphError>;


    /// Retrieves all edges matching a directed Link.
    ///
    /// Returns an empty collection when no matching edges exist.
    /// Errors indicate lookup or internal consistency failures.
    fn get_link_edges(
        &self,
        link: &Link,
    ) -> Result<Vec<EdgeView<'_>>, GraphError>;


    /// Retrieves all edges associated with a Connection.
    ///
    /// Both directions and all parallel edges are included.
    ///
    /// Returns an empty collection when no matching edges exist.
    fn get_connection_edges(
        &self,
        connection: &Connection,
    ) -> Result<Vec<EdgeView<'_>>, GraphError>;
}

/// Provides lazy traversal over incoming and outgoing graph edges.
///
/// Implementations preserve parallel edges and return borrowed
/// EdgeRecords without materializing intermediate collections.
pub trait GraphEdgeTraversal {

    /// Lazily iterates over all outgoing edges of a node.
    ///
    /// An existing node without outgoing edges produces an empty iterator.
    ///
    /// Errors may occur during initialization or iteration.
    fn iter_outgoing_edges(
        &self,
        node_id: &EngineId,
    ) -> Result<
        impl Iterator<Item = Result<EdgeView<'_>, GraphError>> + '_,
        GraphError,
    >;


    /// Lazily iterates over all incoming edges of a node.
    ///
    /// An existing node without incoming edges produces an empty iterator.
    ///
    /// Errors may occur during initialization or iteration.
    fn iter_incoming_edges(
        &self,
        node_id: &EngineId,
    ) -> Result<
        impl Iterator<Item = Result<EdgeView<'_>, GraphError>> + '_,
        GraphError,
    >;
}



/// Provides structural information required by graph algorithms.
pub trait GraphStructuralInfo {
    /// Returns the total number of nodes in the graph.
    fn node_count(&self) -> usize;
}

/// Provides iteration over all internal node identifiers.
pub trait GraphNodeIteration {
    fn iter_node_ids(
        &self,
    ) -> impl Iterator<Item = EngineId> + '_;
}

// =============================================================================
// Internal structures
// =============================================================================

#[derive(Debug, Clone)]
pub struct GraphInfo {
    // =========================================================
    // Fundamental metrics
    // =========================================================

    pub node_count: usize,
    pub edge_count: usize,

    pub min_in_degree: usize,
    pub max_in_degree: usize,
    pub avg_in_degree: f64,

    pub min_out_degree: usize,
    pub max_out_degree: usize,
    pub avg_out_degree: f64,

    pub isolated_node_count: usize,
    pub self_loop_count: usize,

    pub density: f64,

    // =========================================================
    // Optional structural information
    // =========================================================

    pub has_cycles: Option<bool>,
    pub is_dag: Option<bool>,

    pub is_strongly_connected: Option<bool>,
    pub strongly_connected_components_count: Option<usize>,

    pub is_weakly_connected: Option<bool>,
    pub weakly_connected_components_count: Option<usize>,

    pub diameter: Option<f64>,
}

impl GraphInfo {
    pub fn new(config: &GraphConfig) -> Self {
        Self {
            node_count: 0,
            edge_count: 0,

            min_in_degree: 0,
            max_in_degree: 0,
            avg_in_degree: 0.0,

            min_out_degree: 0,
            max_out_degree: 0,
            avg_out_degree: 0.0,

            isolated_node_count: 0,
            self_loop_count: 0,

            density: 0.0,

            has_cycles: None,
            is_dag: None,

            is_strongly_connected: None,
            strongly_connected_components_count: None,

            is_weakly_connected: None,
            weakly_connected_components_count: None,

            diameter: None,
        }
    }
}

#[derive(Debug)]
pub struct Graph {
    pub interface: Interface,
    pub metadata: Metadata,
    pub core: CoreGraph,
    pub info: GraphInfo,
}

impl std::fmt::Display for Graph {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Graph [{}]", self.core.configs)
    }
}


impl GraphNodeLookup for Graph {

    #[inline]
    fn resolve_node(
        &self,
        external_id: &str,
    ) -> Result<EngineId, GraphError> {
        self.interface
            .get_node_engine_id(external_id)
            .copied()
    }
}

impl GraphAdjacency for Graph {
    #[inline]
    fn get_adjacency_view<'a>(
        &'a self,
        node_id: &'a EngineId,
    ) -> Result<Option<AdjacencyView<'a>>, GraphError> {
        self.interface.get_node_external_id(node_id)?;

        self.core.get_adjacency_view(node_id)
    }
}

impl GraphEdgeLookup for Graph {

    /// Retrieves an edge from the computational core.
    #[inline]
    fn get_edge(
        &self,
        edge_id: &EngineId,
    ) -> Result<EdgeView<'_>, GraphError> {
        self.core.get_edge(edge_id)
    }


    /// Retrieves all directed edges matching a Link.
    ///
    /// Bloom screening and exact endpoint verification
    /// are performed by CoreGraph.
    #[inline]
    fn get_link_edges(
        &self,
        link: &Link,
    ) -> Result<Vec<EdgeView<'_>>, GraphError> {
        self.core.get_link_edges(link)
    }


    /// Retrieves all edges associated with a Connection.
    ///
    /// Both directions and parallel edges are preserved.
    #[inline]
    fn get_connection_edges(
        &self,
        connection: &Connection,
    ) -> Result<Vec<EdgeView<'_>>, GraphError> {
        self.core.get_connection_edges(connection)
    }
}

impl GraphEdgeTraversal for Graph {

    /// Returns a lazy iterator over outgoing edges.
    ///
    /// Node existence is validated through Interface before
    /// delegating traversal to CoreGraph.
    #[inline]
    fn iter_outgoing_edges(
        &self,
        node_id: &EngineId,
    ) -> Result<
        impl Iterator<Item = Result<EdgeView<'_>, GraphError>> + '_,
        GraphError,
    > {
        self.interface
            .get_node_external_id(node_id)
            .map_err(|_| GraphError::FindingNodeId)?;

        self.core.iter_outgoing_edges(node_id)
    }


    /// Returns a lazy iterator over incoming edges.
    ///
    /// Node existence is validated through Interface before
    /// delegating traversal to CoreGraph.
    #[inline]
    fn iter_incoming_edges(
        &self,
        node_id: &EngineId,
    ) -> Result<
        impl Iterator<Item = Result<EdgeView<'_>, GraphError>> + '_,
        GraphError,
    > {
        self.interface
            .get_node_external_id(node_id)
            .map_err(|_| GraphError::FindingNodeId)?;

        self.core.iter_incoming_edges(node_id)
    }
}

impl GraphStructuralInfo for Graph {
    #[inline]
    fn node_count(&self) -> usize {
        self.info.node_count
    }
}

impl GraphNodeIteration for Graph {
    #[inline]
    fn iter_node_ids(
        &self,
    ) -> impl Iterator<Item = EngineId> + '_ {
        self.metadata
            .nodes_by_id
            .keys()
            .copied()
    }
}


pub fn collect_outgoing_edge_ids<G>(
    graph: &G,
    node_id: &EngineId,
) -> Result<Vec<EngineId>, GraphError>
where
    G: GraphEdgeTraversal,
{
    graph
        .iter_outgoing_edges(node_id)?
        .map(|edge| edge.map(|view| view.edge_id))
        .collect()
}


