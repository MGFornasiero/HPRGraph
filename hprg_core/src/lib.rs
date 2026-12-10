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

    /// Applies a relaxation batch to the local distance partition.
    ///
    /// Returns a new batch containing only accepted improvements.
    ///
    /// The input batch is consumed without cloning its contents.
    pub fn relax_batch(
        &mut self,
        batch: RelaxationBatch,
    ) -> RelaxationBatch {
        let mut accepted = RelaxationBatch::new();

        for (node_id, distance) in batch.distances {
            if self.relax(node_id, distance) {
                accepted.insert(node_id, distance);
            }
        }

        accepted
    }
}

// Componente	            Implementazione
// Distanze locali	        AHashMap<EngineId, f64>
// Proposte locali	        RelaxationBatch
// Comunicazione	        crossbeam-channel
// Canali	                Uno per partizione
// Ricezione	            Un consumatore logico per partizione
// Elaborazione	            Rayon
// Sincronizzazione delle distanze	    Nessun lock interno
// Identificazione	        UUID nativi

/// Collection of proposed distance updates.
///
/// Each node appears at most once, associated with its
/// shortest proposed distance within the batch.
#[derive(Debug, Default)]
pub struct RelaxationBatch {
    distances: AHashMap<EngineId, f64>,
}

impl RelaxationBatch {

    /// Creates an empty relaxation batch.
    #[inline]
    pub fn new() -> Self {
        Self {
            distances: AHashMap::new(),
        }
    }

    /// Registers a proposed distance.
    ///
    /// Keeps only the smallest proposed distance for each node.
    ///
    /// Returns true if the proposal was inserted or improved.
    #[inline]
    pub fn insert(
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

    /// Returns the number of distinct nodes in the batch.
    #[inline]
    pub fn len(&self) -> usize {
        self.distances.len()
    }

    /// Returns true when the batch contains no proposals.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.distances.is_empty()
    }

    /// Consumes the batch and returns its underlying distance map.
    #[inline]
    pub fn into_distances(self) -> AHashMap<EngineId, f64> {
        self.distances
    }

    /// Sends a relaxation batch to its owning partition.
    ///
    /// The batch is transferred without cloning.
    ///
    /// Returns:
    /// - Ok(()): the batch was successfully delivered;
    /// - Err(InvalidPartition): the destination does not exist;
    /// - Err(ChannelFull): the bounded channel has no available capacity;
    /// - Err(ChannelDisconnected): the destination receiver is disconnected.
    ///
    /// On failure, ownership of the original batch is returned to the caller.
    ///
    /// This method never blocks the calling Rayon thread.
    #[inline]
    pub fn dispatch(
        &self,
        partition_id: usize,
        batch: RelaxationBatch,
    ) -> Result<(), RelaxationDispatchError> {
        let Some(sender) = self.senders.get(partition_id) else {
            return Err(
                RelaxationDispatchError::InvalidPartition(batch)
            );
        };

        if batch.is_empty() {
            return Ok(());
        }

        match sender.try_send(batch) {
            Ok(()) => Ok(()),

            Err(TrySendError::Full(batch)) => {
                Err(RelaxationDispatchError::ChannelFull(batch))
            }

            Err(TrySendError::Disconnected(batch)) => {
                Err(RelaxationDispatchError::ChannelDisconnected(batch))
            }
        }
    }

}

// =============================================================================
// Weighted algorithm pipeline coordinator
// =============================================================================

// =============================================================================
// Weighted algorithm pipeline coordinator
// =============================================================================

/// Execution state of the weighted algorithm pipeline.
///
/// Draining states are reversible.
/// Completed and Failed are terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipelineState {
    Running,
    DrainingExplorers,
    DrainingDispatchers,
    DrainingRelaxers,
    ReadyToComplete,
    Completed,
    Failed,
}


/// Coordinates the lifecycle of a continuous weighted-algorithm pipeline.
///
/// The coordinator tracks outstanding work across exploration,
/// dispatch and relaxation.
///
/// It does not own graph data, distance maps or worker queues.
///
/// Only the coordinator may modify this structure.
#[derive(Debug)]
pub struct PipelineCoordinator {
    state: PipelineState,

    /// Nodes waiting to be assigned to exploration.
    pending_unvisited: usize,

    /// Nodes currently assigned to exploration workers.
    active_explorations: usize,

    /// Batches produced but not yet accepted by relaxation channels.
    /// Includes batches waiting for retry.
    pending_dispatches: usize,

    /// Batches accepted by relaxation channels but not yet fully processed.
    active_relaxations: usize,
}


impl PipelineCoordinator {

    /// Creates an empty coordinator.
    ///
    /// The pipeline starts in Running state.
    pub fn new() -> Self {
        Self {
            state: PipelineState::Running,

            pending_unvisited: 0,
            active_explorations: 0,
            pending_dispatches: 0,
            active_relaxations: 0,
        }
    }


    /// Returns the current pipeline state.
    #[inline]
    pub fn state(&self) -> PipelineState {
        self.state
    }


    /// Returns true when the pipeline has completed successfully.
    #[inline]
    pub fn is_completed(&self) -> bool {
        self.state == PipelineState::Completed
    }


    /// Returns true when the pipeline has failed.
    #[inline]
    pub fn is_failed(&self) -> bool {
        self.state == PipelineState::Failed
    }


    /// Returns true when the pipeline can accept further work.
    #[inline]
    fn is_active(&self) -> bool {
        !matches!(
            self.state,
            PipelineState::Completed | PipelineState::Failed
        )
    }


    // =========================================================================
    // Scheduling
    // =========================================================================

    /// Registers nodes accepted into the unvisited scheduler.
    ///
    /// Newly scheduled work cancels any ongoing draining procedure.
    ///
    /// The caller must register only nodes actually accepted
    /// by the scheduler.
    pub fn register_unvisited(
        &mut self,
        count: usize,
    ) -> Result<(), GraphError> {
        if !self.is_active() {
            return Err(GraphError::GenericError);
        }

        self.pending_unvisited = self
            .pending_unvisited
            .checked_add(count)
            .ok_or(GraphError::GenericError)?;

        self.advance();

        Ok(())
    }


    // =========================================================================
    // Exploration
    // =========================================================================

    /// Transfers scheduled nodes into active exploration.
    ///
    /// Nodes are removed from unvisited and assigned to workers.
    pub fn start_exploration(
        &mut self,
        count: usize,
    ) -> Result<(), GraphError> {
        if !self.is_active()
            || count > self.pending_unvisited
        {
            return Err(GraphError::GenericError);
        }

        let active = self
            .active_explorations
            .checked_add(count)
            .ok_or(GraphError::GenericError)?;

        self.pending_unvisited -= count;
        self.active_explorations = active;

        self.advance();

        Ok(())
    }


    /// Records completed exploration work.
    ///
    /// All generated relaxation batches must already have been
    /// registered as pending dispatches before this notification.
    pub fn complete_exploration(
        &mut self,
        count: usize,
    ) -> Result<(), GraphError> {
        if !self.is_active()
            || count > self.active_explorations
        {
            return Err(GraphError::GenericError);
        }

        self.active_explorations -= count;

        self.advance();

        Ok(())
    }


    // =========================================================================
    // Dispatch
    // =========================================================================

    /// Registers batches awaiting delivery to relaxation partitions.
    ///
    /// Batches waiting for retry remain accounted for here.
    pub fn register_dispatch(
        &mut self,
        count: usize,
    ) -> Result<(), GraphError> {
        if !self.is_active() {
            return Err(GraphError::GenericError);
        }

        self.pending_dispatches = self
            .pending_dispatches
            .checked_add(count)
            .ok_or(GraphError::GenericError)?;

        self.advance();

        Ok(())
    }


    /// Records successful delivery of batches to relaxation channels.
    ///
    /// Responsibility is transferred from dispatch to relaxation.
    ///
    /// A batch is considered delivered only after the destination
    /// channel has accepted ownership.
    pub fn complete_dispatch(
        &mut self,
        count: usize,
    ) -> Result<(), GraphError> {
        if !self.is_active()
            || count > self.pending_dispatches
        {
            return Err(GraphError::GenericError);
        }

        let active = self
            .active_relaxations
            .checked_add(count)
            .ok_or(GraphError::GenericError)?;

        self.pending_dispatches -= count;
        self.active_relaxations = active;

        self.advance();

        Ok(())
    }


    // =========================================================================
    // Relaxation
    // =========================================================================

    /// Records completed relaxation batches.
    ///
    /// Accepted distance improvements must already have been
    /// delivered to the scheduler and registered as unvisited work.
    ///
    /// Only then can the relaxation batch be marked as completed.
    pub fn complete_relaxation(
        &mut self,
        count: usize,
    ) -> Result<(), GraphError> {
        if !self.is_active()
            || count > self.active_relaxations
        {
            return Err(GraphError::GenericError);
        }

        self.active_relaxations -= count;

        self.advance();

        Ok(())
    }


    // =========================================================================
    // State transitions
    // =========================================================================

    /// Recomputes the current pipeline state from outstanding work.
    ///
    /// This method never sets Completed.
    ///
    /// Final completion requires an explicit confirmation.
    fn advance(&mut self) {
        if !self.is_active() {
            return;
        }

        self.state =
            if self.pending_unvisited > 0 {
                PipelineState::Running

            } else if self.active_explorations > 0 {
                PipelineState::DrainingExplorers

            } else if self.pending_dispatches > 0 {
                PipelineState::DrainingDispatchers

            } else if self.active_relaxations > 0 {
                PipelineState::DrainingRelaxers

            } else {
                PipelineState::ReadyToComplete
            };
    }


    /// Confirms successful pipeline termination.
    ///
    /// Must only be called by the coordinator after:
    ///
    /// - all worker completion notifications have been processed;
    /// - all dispatch retries have been resolved;
    /// - all accepted improvements have reached the scheduler;
    /// - no further work-producing events remain in transit.
    ///
    /// Outstanding work prevents completion.
    pub fn confirm_completion(
        &mut self,
    ) -> Result<(), GraphError> {
        if self.state != PipelineState::ReadyToComplete {
            return Err(GraphError::GenericError);
        }

        if self.pending_unvisited != 0
            || self.active_explorations != 0
            || self.pending_dispatches != 0
            || self.active_relaxations != 0
        {
            return Err(GraphError::GenericError);
        }

        self.state = PipelineState::Completed;

        Ok(())
    }


    /// Marks the pipeline as failed.
    ///
    /// Failed is a terminal state.
    pub fn fail(&mut self) {
        if self.state != PipelineState::Completed {
            self.state = PipelineState::Failed;
        }
    }
}

/// Processes a pipeline event received from a worker.
///
/// All state transitions are handled exclusively by the coordinator.
/// Workers never modify the coordinator state directly.
///
/// Completion events must be sent only after all generated work
/// has been registered or delivered to the next pipeline stage.
pub fn process_event(
    &mut self,
    event: PipelineEvent,
) -> Result<(), GraphError> {
    match event {
        PipelineEvent::NodesScheduled { count } => {
            self.register_unvisited(count)?;
        }

        PipelineEvent::ExplorationStarted { count } => {
            self.start_exploration(count)?;
        }

        PipelineEvent::ExplorationCompleted { count } => {
            self.complete_exploration(count)?;
        }

        PipelineEvent::DispatchRegistered { count } => {
            self.register_dispatch(count)?;
        }

        PipelineEvent::DispatchCompleted { count } => {
            self.complete_dispatch(count)?;
        }

        PipelineEvent::RelaxationCompleted { count } => {
            self.complete_relaxation(count)?;
        }

        PipelineEvent::Failed { error } => {
            self.fail();
            return Err(error);
        }
    }

    Ok(())
}

impl Default for PipelineCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

/// Events exchanged between pipeline workers and the coordinator.
///
/// Workers report completed operations and newly generated work.
/// Only the coordinator updates the global pipeline state.
#[derive(Debug)]
pub enum PipelineEvent {

    /// New nodes have been accepted by the scheduler.
    NodesScheduled {
        count: usize,
    },

    /// Nodes have been assigned to exploration workers.
    ExplorationStarted {
        count: usize,
    },

    /// Exploration has completed for the specified number of nodes.
    ExplorationCompleted {
        count: usize,
    },

    /// Relaxation batches have been produced and await delivery.
    DispatchRegistered {
        count: usize,
    },

    /// Batches have been successfully transferred to relaxation channels.
    DispatchCompleted {
        count: usize,
    },

    /// Relaxation batches have been fully processed.
    RelaxationCompleted {
        count: usize,
    },

    /// A worker encountered an unrecoverable error.
    Failed {
        error: GraphError,
    },
}

use crossbeam_channel::{
    unbounded,
    Receiver,
    Sender,
};

/// Communication channel between workers and the pipeline coordinator.
///
/// Multiple workers can send events concurrently.
/// A single coordinator consumes and processes them.
#[derive(Debug)]
pub struct PipelineEventChannel {
    sender: Sender<PipelineEvent>,
    receiver: Receiver<PipelineEvent>,
}

impl PipelineEventChannel {

    /// Creates the pipeline event channel.
    pub fn new() -> Self {
        let (sender, receiver) = unbounded();

        Self {
            sender,
            receiver,
        }
    }

    /// Returns a cloneable sender for worker notifications.
    #[inline]
    pub fn sender(&self) -> Sender<PipelineEvent> {
        self.sender.clone()
    }

    /// Returns a receiver for the coordinator.
    #[inline]
    pub fn receiver(&self) -> Receiver<PipelineEvent> {
        self.receiver.clone()
    }
}

impl Default for PipelineEventChannel {
    fn default() -> Self {
        Self::new()
    }
}

impl PipelineCoordinator {

    /// Processes one pipeline event.
    ///
    /// All state transitions are serialized through the coordinator.
    ///
    /// Returns an error when an invalid transition or an
    /// unrecoverable worker failure is reported.
    pub fn process_event(
        &mut self,
        event: PipelineEvent,
    ) -> Result<(), GraphError> {

        match event {

            PipelineEvent::NodesScheduled { count } => {
                self.register_unvisited(count)?;
            }

            PipelineEvent::ExplorationStarted { count } => {
                self.start_exploration(count)?;
            }

            PipelineEvent::ExplorationCompleted { count } => {
                self.complete_exploration(count)?;
            }

            PipelineEvent::DispatchRegistered { count } => {
                self.register_dispatch(count)?;
            }

            PipelineEvent::DispatchCompleted { count } => {
                self.complete_dispatch(count)?;
            }

            PipelineEvent::RelaxationCompleted { count } => {
                self.complete_relaxation(count)?;
            }

            PipelineEvent::Failed { error } => {
                self.fail();
                return Err(error);
            }
        }

        Ok(())
    }
}

// =============================================================================
// Relaxation dispatcher
// =============================================================================

/// Concurrent dispatcher for partitioned relaxation batches.
///
/// Each logical distance partition has one dedicated bounded channel.
///
/// Multiple exploration workers can submit batches concurrently.
/// Each channel has one logical consumer responsible for updating
/// the corresponding LocalDistanceState.
///
/// The dispatcher does not inspect or modify proposed distances.
#[derive(Debug, Clone)]
pub struct RelaxationDispatcher {
    senders: Vec<Sender<RelaxationBatch>>,
}


impl RelaxationDispatcher {

    /// Creates one bounded channel for each logical distance partition.
    ///
    /// Returns:
    /// - the dispatcher containing all senders;
    /// - one receiver for each partition, in partition order.
    ///
    /// Channel capacity represents the maximum number of pending
    /// RelaxationBatch messages, not the number of individual nodes.
    pub fn new(
        partition_count: usize,
        channel_capacity: usize,
    ) -> Result<
        (
            Self,
            Vec<Receiver<RelaxationBatch>>,
        ),
        GraphError,
    > {
        if partition_count == 0 || channel_capacity == 0 {
            return Err(GraphError::GenericError);
        }

        let mut senders =
            Vec::with_capacity(partition_count);

        let mut receivers =
            Vec::with_capacity(partition_count);

        for _ in 0..partition_count {
            let (sender, receiver) =
                bounded::<RelaxationBatch>(
                    channel_capacity,
                );

            senders.push(sender);
            receivers.push(receiver);
        }

        Ok((
            Self { senders },
            receivers,
        ))
    }


    /// Returns the number of logical destination partitions.
    #[inline]
    pub fn partition_count(&self) -> usize {
        self.senders.len()
    }


    /// Returns the owning partition of an EngineId.
    ///
    /// Uses the existing deterministic node_partition() function.
    #[inline]
    pub fn owner(
        &self,
        node_id: &EngineId,
    ) -> usize {
        node_partition(
            node_id,
            self.partition_count(),
        )
    }


    /// Sends an already partitioned relaxation batch.
    ///
    /// The batch is moved into the destination channel without cloning.
    ///
    /// Uses non-blocking try_send() to avoid blocking Rayon threads
    /// when the bounded channel is full.
    ///
    /// Returns an error if:
    /// - the destination partition does not exist;
    /// - the destination channel is full;
    /// - the receiver has been disconnected.
    ///
    /// An empty batch is ignored.
    #[inline]
    pub fn dispatch(
        &self,
        partition_id: usize,
        batch: RelaxationBatch,
    ) -> Result<(), GraphError> {
        let sender = self
            .senders
            .get(partition_id)
            .ok_or(GraphError::GenericError)?;

        if batch.is_empty() {
            return Ok(());
        }

        sender
            .try_send(batch)
            .map_err(|error| {
                match error {
                    TrySendError::Full(_) => {
                        GraphError::GenericError
                    }

                    TrySendError::Disconnected(_) => {
                        GraphError::GenericError
                    }
                }
            })
    }
}

/// Dispatches and applies relaxation batches in parallel.
///
/// Each LocalDistanceState is exclusively accessed by one Rayon task.
///
/// Returns accepted improvements, grouped by destination partition.
pub fn parallel_relaxations(
    states: &mut [LocalDistanceState],
    batches: Vec<RelaxationBatch>,
) -> Result<Vec<RelaxationBatch>, GraphError> {
    let partition_count = states.len();

    if partition_count == 0 {
        return Err(GraphError::GenericError);
    }

    let partition_batches = RelaxationBatch::dispatch(
        batches,
        partition_count,
    );

    let accepted = states
        .par_iter_mut()
        .zip(partition_batches.into_par_iter())
        .map(|(state, batch)| {
            state.relax_batch(batch)
        })
        .collect();

    Ok(accepted)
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

// =============================================================================
// Basic Dijkstra
// =============================================================================

use std::cmp::Ordering;
use std::collections::BinaryHeap;

/// Priority queue entry for Dijkstra.
///
/// BinaryHeap is a max-heap, so ordering is reversed to extract
/// the node with the smallest tentative distance first.
#[derive(Debug, Clone, Copy)]
struct DijkstraEntry {
    node_id: EngineId,
    distance: f64,
}

impl PartialEq for DijkstraEntry {
    fn eq(&self, other: &Self) -> bool {
        self.node_id == other.node_id
            && self.distance.total_cmp(&other.distance) == Ordering::Equal
    }
}

impl Eq for DijkstraEntry {}

impl PartialOrd for DijkstraEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for DijkstraEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        other.distance
            .total_cmp(&self.distance)
            .then_with(|| self.node_id.cmp(&other.node_id))
    }
}


/// Computes shortest distances from a starting node.
///
/// Uses:
/// - GraphNodeLookup for external ID resolution;
/// - GraphEdgeTraversal for weighted edge access;
/// - Rayon for parallel processing of outgoing edges;
/// - UUIDs as native node identifiers.
///
/// Parallel edges are evaluated independently.
///
/// Weight None is interpreted as 1.0.
/// Negative or non-finite weights are rejected.
///
/// Returns the shortest distance for every reachable node.
///
/// This baseline uses a global priority queue and does not yet
/// implement the continuous exploration/relaxation pipeline.
pub fn basic_dijkstra<G>(
    graph: &G,
    start_external_id: &str,
) -> Result<AHashMap<EngineId, f64>, GraphError>
where
    G: GraphNodeLookup + GraphEdgeTraversal + Sync,
{
    // ---------------------------------------------------------------------
    // 1. Resolve starting node
    // ---------------------------------------------------------------------

    let start_node_id =
        graph.resolve_node(start_external_id)?;

    // ---------------------------------------------------------------------
    // 2. Initialize distances and priority queue
    // ---------------------------------------------------------------------

    let mut distances = AHashMap::new();
    let mut pending = BinaryHeap::new();

    distances.insert(start_node_id, 0.0);

    pending.push(DijkstraEntry {
        node_id: start_node_id,
        distance: 0.0,
    });

    // ---------------------------------------------------------------------
    // 3. Process nodes by minimum tentative distance
    // ---------------------------------------------------------------------

    while let Some(current) = pending.pop() {

        let best_distance = distances
            .get(&current.node_id)
            .copied()
            .ok_or(GraphError::FindingNodeId)?;

        // Ignore obsolete priority queue entries.
        if current.distance > best_distance {
            continue;
        }

        // -----------------------------------------------------------------
        // 4. Retrieve outgoing edges
        // -----------------------------------------------------------------

        let edges = graph
            .iter_outgoing_edges(&current.node_id)?
            .map(|result| {
                let edge = result?;

                let weight = edge.record.weight.unwrap_or(1.0);

                if !weight.is_finite() || weight < 0.0 {
                    return Err(GraphError::GenericError);
                }

                Ok((edge.record.to, weight))
            })
            .collect::<Result<Vec<_>, GraphError>>()?;

        // -----------------------------------------------------------------
        // 5. Parallel computation of candidate distances
        // -----------------------------------------------------------------

        let candidates = edges
            .into_par_iter()
            .map(|(node_id, weight)| {
                let proposed_distance = current.distance + weight;

                if !proposed_distance.is_finite() {
                    return Err(GraphError::GenericError);
                }

                Ok((node_id, proposed_distance))
            })
            .collect::<Result<Vec<_>, GraphError>>()?;

        // -----------------------------------------------------------------
        // 6. Relax distances
        // -----------------------------------------------------------------

        for (node_id, proposed_distance) in candidates {

            match distances.entry(node_id) {
                Entry::Occupied(mut entry) => {
                    if proposed_distance < *entry.get() {
                        *entry.get_mut() = proposed_distance;

                        pending.push(DijkstraEntry {
                            node_id,
                            distance: proposed_distance,
                        });
                    }
                }

                Entry::Vacant(entry) => {
                    entry.insert(proposed_distance);

                    pending.push(DijkstraEntry {
                        node_id,
                        distance: proposed_distance,
                    });
                }
            }
        }
    }

    // ---------------------------------------------------------------------
    // 7. Return shortest distances
    // ---------------------------------------------------------------------

    Ok(distances)
}


// Il passo successivo sarà definire lo stato locale per gli algoritmi pesati, mantenendo il parallelismo Rayon e il partizionamento degli UUID già introdotti.

// A (A-Star) Search

// Bellman-Ford

// Topological Sort. Implement using either DFS (reverse post-order) or Kahn’s Algorithm (BFS with node in-degrees)

// Kruskal’s Algorithm (great if you also implement a Disjoint Set / Union-Find data structure) or Prim’s Algorithm




