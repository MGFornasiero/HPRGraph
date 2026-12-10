use xxhash_rust::xxh3::{
    xxh3_64,
    //xxh3_128,
};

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
    EdgeRecord,
    EdgeView,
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

use rayon::prelude::*;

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



// =============================================================================
// Internal structures
// =============================================================================



#[derive(Debug)]
pub struct Graph {
    pub interface: Interface,
    pub metadata: Metadata,
    pub core: CoreGraph,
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


// utilità per il partizionamento
fn node_partition( // Versione di base migliorabile
    node_id: &EngineId,
    worker_count: usize,
) -> usize {
    debug_assert!(worker_count > 0);

    (xxh3_64(node_id.as_bytes()) % worker_count as u64) as usize
}


use std::collections::VecDeque;
use ahash::{
    AHashSet,
    AHashMap,
};
use std::collections::hash_map::Entry;

// use crate::EngineId;


/// Local traversal state.
///
/// Maintains the set of discovered nodes and the queue of nodes
/// waiting to be processed.
///
/// Each node is inserted into the queue at most once.
#[derive(Debug, Default)]
pub struct LocalWork {
    visited: AHashSet<EngineId>,
    queue: VecDeque<EngineId>,
}


impl LocalWork {

    /// Creates an empty local traversal state.
    #[inline]
    pub fn new() -> Self {
        Self {
            visited: AHashSet::new(),
            queue: VecDeque::new(),
        }
    }


    /// Registers a node if it has not already been discovered.
    ///
    /// If the node is new:
    /// - adds it to the visited set;
    /// - appends it to the processing queue.
    ///
    /// Returns true if the node was newly registered.
    /// Returns false if the node was already visited.
    ///
    /// This method is used both for locally discovered nodes and
    /// for nodes received from other workers.
    #[inline]
    pub fn register(&mut self, node_id: EngineId) -> bool {
        if self.visited.insert(node_id) {
            self.queue.push_back(node_id);
            true
        } else {
            false
        }
    }


    /// Returns the next node using FIFO order.
    ///
    /// Suitable for breadth-first traversal (BFS).
    #[inline]
    pub fn next_bfs(&mut self) -> Option<EngineId> {
        self.queue.pop_front()
    }


    /// Returns the next node using LIFO order.
    ///
    /// Suitable for depth-first traversal (DFS).
    #[inline]
    pub fn next_dfs(&mut self) -> Option<EngineId> {
        self.queue.pop_back()
    }


    /// Returns true if no nodes are waiting for processing.
    ///
    /// The visited set may still contain previously processed nodes.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }


    /// Returns the number of nodes waiting for processing.
    #[inline]
    pub fn pending_count(&self) -> usize {
        self.queue.len()
    }


    /// Returns the number of distinct nodes discovered.
    #[inline]
    pub fn visited_count(&self) -> usize {
        self.visited.len()
    }
}

// =============================================================================
// Local distance state
// =============================================================================


/// Local partition of shortest-known node distances.
///
/// Each instance is exclusively owned by one logical relaxation worker.
///
/// Stores the shortest-known distance for each node assigned to the
/// partition, using EngineId as the lookup key.
///
/// No internal synchronization is required because concurrent writes
/// to the same partition are not permitted.
#[derive(Debug, Default)]
pub struct LocalDistanceState {
    distances: AHashMap<EngineId, f64>,
}


impl LocalDistanceState {

    /// Creates an empty local distance state.
    #[inline]
    pub fn new() -> Self {
        Self {
            distances: AHashMap::new(),
        }
    }


    /// Inserts or improves the shortest-known distance for a node.
    ///
    /// If the node is not present, its proposed distance is inserted.
    /// If the node exists, its distance is updated only when the
    /// proposed value is strictly smaller.
    ///
    /// Returns:
    /// - true: the distance was inserted or improved;
    /// - false: the existing distance was already equal or better.
    ///
    /// Uses the Entry API to perform a single hash-map lookup.
    ///
    /// The caller must ensure that proposed_distance is finite
    /// and satisfies the numerical constraints of the algorithm.
    #[inline]
    pub fn relax(
        &mut self,
        node_id: EngineId,
        proposed_distance: f64,
    ) -> bool {
        match self.distances.entry(node_id) {
            Entry::Occupied(mut entry) => {
                if proposed_distance < *entry.get() {
                    *entry.get_mut() = proposed_distance;
                    true
                } else {
                    false
                }
            }

            Entry::Vacant(entry) => {
                entry.insert(proposed_distance);
                true
            }
        }
    }


    /// Returns the shortest-known distance for a node.
    ///
    /// None indicates that no distance has been recorded.
    #[inline]
    pub fn get_distance(
        &self,
        node_id: &EngineId,
    ) -> Option<f64> {
        self.distances.get(node_id).copied()
    }


    /// Returns the number of nodes with a recorded distance.
    #[inline]
    pub fn len(&self) -> usize {
        self.distances.len()
    }


    /// Returns true when no distances have been recorded.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.distances.is_empty()
    }
}



// BFS

/// Performs a parallel breadth-first traversal using Rayon.
///
/// Each logical worker owns an independent LocalWork containing:
/// - the set of visited nodes;
/// - the queue of nodes waiting for processing.
///
/// Nodes are assigned to logical workers through node_partition().
///
/// Rayon distributes the computational work across its thread pool.
/// Logical workers are not permanently bound to physical threads.
///
/// The traversal proceeds through synchronized BFS levels:
/// 1. Each worker processes its current frontier.
/// 2. Discovered neighbors are collected locally.
/// 3. The coordinator routes them to their owning workers.
/// 4. Newly registered nodes form the next frontier.
///
/// Returns the EngineIds of all discovered nodes.
pub fn basic_bfs<G>(
    graph: &G,
    start_external_id: &str,
    worker_count: usize,
) -> Result<Vec<EngineId>, GraphError>
where
    G: GraphNodeLookup + GraphAdjacency + Sync,
{
    // ---------------------------------------------------------------------
    // 1. Validate worker count
    // ---------------------------------------------------------------------

    if worker_count == 0 {
        return Err(GraphError::ParallelWorkerZero);
    }

    // ---------------------------------------------------------------------
    // 2. Resolve starting node
    // ---------------------------------------------------------------------

    let start_node_id =
        graph.resolve_node(start_external_id)?;

    // ---------------------------------------------------------------------
    // 3. Initialize logical workers
    // ---------------------------------------------------------------------

    let mut workers: Vec<LocalWork> = (0..worker_count)
        .map(|_| LocalWork::new())
        .collect();

    let start_owner = node_partition(
        &start_node_id,
        worker_count,
    );

    workers[start_owner].register(start_node_id);

    let mut visited_nodes = vec![start_node_id];

    // ---------------------------------------------------------------------
    // 4. Process synchronized BFS frontiers
    // ---------------------------------------------------------------------

    while workers.iter().any(|worker| !worker.is_empty()) {

        // Each logical worker processes its own current frontier.
        //
        // Rayon schedules these tasks dynamically across the available
        // physical threads.
        //
        // No synchronization is required inside LocalWork because each
        // parallel task receives exclusive mutable access to its worker.

        let discovered: Result<Vec<Vec<EngineId>>, GraphError> =
            workers
                .par_iter_mut()
                .map(|local_work| {

                    let frontier_size =
                        local_work.pending_count();

                    let mut discovered_nodes =
                        Vec::new();

                    // Process only the nodes belonging to the current
                    // BFS level. Newly discovered nodes are not inserted
                    // until all workers have completed this phase.

                    for _ in 0..frontier_size {

                        let Some(node_id) =
                            local_work.next_bfs()
                        else {
                            break;
                        };

                        let adjacency =
                            graph.get_adjacency_view(&node_id)?;

                        if let Some(adjacency) = adjacency {

                            for link in adjacency.iter_outgoing_links() {
                                discovered_nodes.push(
                                    link.to_node_id
                                );
                            }
                        }
                    }

                    Ok(discovered_nodes)
                })
                .collect();

        let discovered = discovered?;

        // -----------------------------------------------------------------
        // 5. Route discovered nodes to their owning logical workers
        // -----------------------------------------------------------------

        for worker_results in discovered {

            for node_id in worker_results {

                let owner = node_partition(
                    &node_id,
                    worker_count,
                );

                // Only the owning LocalWork updates its visited set.
                //
                // register() returns true only when the node is new.
                // The node is simultaneously marked visited and queued
                // for the next BFS level.

                if workers[owner].register(node_id) {
                    visited_nodes.push(node_id);
                }
            }
        }
    }

    // ---------------------------------------------------------------------
    // 6. Return all discovered nodes
    // ---------------------------------------------------------------------

    Ok(visited_nodes)
}

// DFS

/// Performs a basic parallel depth-first-oriented traversal using Rayon.
///
/// Each logical worker owns an independent LocalWork containing:
/// - the set of visited nodes;
/// - the stack of nodes waiting for processing.
///
/// Nodes are assigned deterministically using node_partition().
///
/// Each worker processes its local pending nodes in LIFO order.
/// Newly discovered nodes are routed to their owning workers after
/// the parallel processing phase.
///
/// Returns all discovered EngineIds.
///
/// This is a parallel reachability traversal with local DFS ordering.
/// It does not guarantee the global discovery order of a sequential DFS.
///
/// No traversal tree, predecessors, or discovery/completion times
/// are constructed.
pub fn basic_dfs<G>(
    graph: &G,
    start_external_id: &str,
    worker_count: usize,
) -> Result<Vec<EngineId>, GraphError>
where
    G: GraphNodeLookup + GraphAdjacency + Sync,
{
    // ---------------------------------------------------------------------
    // 1. Validate worker count
    // ---------------------------------------------------------------------

    if worker_count == 0 {
        return Err(GraphError::GenericError);
    }

    // ---------------------------------------------------------------------
    // 2. Resolve starting node
    // ---------------------------------------------------------------------

    let start_node_id =
        graph.resolve_node(start_external_id)?;

    // ---------------------------------------------------------------------
    // 3. Initialize logical workers
    // ---------------------------------------------------------------------

    let mut workers: Vec<LocalWork> = (0..worker_count)
        .map(|_| LocalWork::new())
        .collect();

    let start_owner = node_partition(
        &start_node_id,
        worker_count,
    );

    workers[start_owner].register(start_node_id);

    let mut visited_nodes = vec![start_node_id];

    // ---------------------------------------------------------------------
    // 4. Parallel traversal
    // ---------------------------------------------------------------------

    while workers.iter().any(|worker| !worker.is_empty()) {

        let discovered: Result<Vec<Vec<EngineId>>, GraphError> =
            workers
                .par_iter_mut()
                .map(|local_work| {

                    let mut discovered_nodes = Vec::new();

                    // Process all nodes currently available in the
                    // local stack, using LIFO extraction.
                    //
                    // Nodes discovered during this phase are collected
                    // for subsequent routing to their owning workers.

                    while let Some(node_id) =
                        local_work.next_dfs()
                    {
                        let adjacency =
                            graph.get_adjacency_view(&node_id)?;

                        if let Some(adjacency) = adjacency {

                            for link in adjacency.iter_outgoing_links() {
                                discovered_nodes.push(
                                    link.to_node_id
                                );
                            }
                        }
                    }

                    Ok(discovered_nodes)
                })
                .collect();

        let discovered = discovered?;

        // -----------------------------------------------------------------
        // 5. Route discovered nodes to their owning logical workers
        // -----------------------------------------------------------------

        for worker_results in discovered {

            for node_id in worker_results {

                let owner = node_partition(
                    &node_id,
                    worker_count,
                );

                if workers[owner].register(node_id) {
                    visited_nodes.push(node_id);
                }
            }
        }
    }

    // ---------------------------------------------------------------------
    // 6. Return discovered nodes
    // ---------------------------------------------------------------------

    Ok(visited_nodes)
}


// Dijkstra’s Algorithm

//verifica preliminare
/// Collects the EngineIds of all outgoing edges of a node.
///
/// Works with any graph implementing GraphEdgeTraversal.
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
// Il passo successivo sarà definire lo stato locale per gli algoritmi pesati, mantenendo il parallelismo Rayon e il partizionamento degli UUID già introdotti.

// A (A-Star) Search

// Bellman-Ford

// Topological Sort. Implement using either DFS (reverse post-order) or Kahn’s Algorithm (BFS with node in-degrees)

// Kruskal’s Algorithm (great if you also implement a Disjoint Set / Union-Find data structure) or Prim’s Algorithm




