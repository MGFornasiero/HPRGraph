use crate::{
    EngineId,
    GraphError,
    GraphNodeLookup,
    GraphAdjacency,
    GraphEdgeTraversal,
};

use crate::errors::RelaxationDispatchError;

use ahash::{
    AHashMap,
    AHashSet,
};

use rayon::prelude::*;

use crossbeam_channel::{
    bounded,
    unbounded,
    Receiver,
    Sender,
    TrySendError,
};

use xxhash_rust::xxh3::xxh3_64;

use std::cmp::Ordering;
use std::collections::{
    BinaryHeap,
    VecDeque,
};
use std::collections::hash_map::Entry;

use crate::GraphStructuralInfo;

use crate::GraphNodeIteration;

use rayon::prelude::*;



// utilità per il partizionamento
fn node_partition( // Versione di base migliorabile
    node_id: &EngineId,
    worker_count: usize,
) -> usize {
    debug_assert!(worker_count > 0);

    (xxh3_64(node_id.as_bytes()) % worker_count as u64) as usize
}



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


// =============================================================================
// Bellman-Ford
// =============================================================================

/// Computes shortest distances from a starting node using Bellman-Ford.
///
/// The algorithm supports negative edge weights and detects negative
/// cycles reachable from the starting node.
///
/// Execution model:
/// - Rayon processes the current frontier in parallel.
/// - RelaxationBatch aggregates candidate distances.
/// - RelaxationDispatcher routes batches through Crossbeam channels.
/// - Each LocalDistanceState exclusively owns one distance partition.
/// - Iterations are synchronized: updates become visible only in the
///   following iteration.
///
/// Only nodes whose distances improved are included in the next frontier.
///
/// Parallel edges are evaluated independently.
/// Weight None is interpreted as 1.0.
/// Non-finite weights and distances are rejected.
///
/// Returns the shortest distance for every reachable node.
pub fn basic_bellman_ford<G>(
    graph: &G,
    start_external_id: &str,
    worker_count: usize,
) -> Result<AHashMap<EngineId, f64>, GraphError>
where
    G: GraphNodeLookup
        + GraphEdgeTraversal
        + GraphStructuralInfo
        + Sync,
{
    // ---------------------------------------------------------------------
    // 1. Validate parameters
    // ---------------------------------------------------------------------

    if worker_count == 0 {
        return Err(GraphError::ParallelWorkerZero);
    }

    let node_count = graph.node_count();

    // ---------------------------------------------------------------------
    // 2. Resolve starting node
    // ---------------------------------------------------------------------

    let start_node_id =
        graph.resolve_node(start_external_id)?;

    if node_count == 0 {
        return Err(GraphError::GenericError);
    }

    // ---------------------------------------------------------------------
    // 3. Initialize partitioned distance states
    // ---------------------------------------------------------------------

    let mut workers: Vec<LocalDistanceState> =
        (0..worker_count)
            .map(|_| LocalDistanceState::new())
            .collect();

    let start_owner = node_partition(
        &start_node_id,
        worker_count,
    );

    workers[start_owner].relax(start_node_id, 0.0);

    // ---------------------------------------------------------------------
    // 4. Initialize Crossbeam relaxation dispatcher
    // ---------------------------------------------------------------------

    // One aggregated batch per destination partition and iteration.
    // Capacity 1 is sufficient for this synchronous execution model.

    let (dispatcher, receivers) =
        RelaxationDispatcher::new(
            worker_count,
            1,
        )?;

    // ---------------------------------------------------------------------
    // 5. Initialize frontier
    // ---------------------------------------------------------------------

    // Each entry contains the node and its distance at the beginning
    // of the iteration.

    let mut frontier: Vec<(EngineId, f64)> =
        vec![(start_node_id, 0.0)];

    // ---------------------------------------------------------------------
    // 6. Bellman-Ford relaxation iterations
    // ---------------------------------------------------------------------

    for _iteration in 0..node_count.saturating_sub(1) {

        if frontier.is_empty() {
            break;
        }

        // -----------------------------------------------------------------
        // 6.1 Parallel exploration of the current frontier
        // -----------------------------------------------------------------

        // Every Rayon task reads only the distance snapshot carried
        // by its frontier entry.
        //
        // No distance state is modified during this phase.

        let candidates:
            Result<Vec<Vec<(EngineId, f64)>>, GraphError> =
            frontier
                .par_iter()
                .map(|(node_id, current_distance)| {

                    let mut local_candidates = Vec::new();

                    let edges =
                        graph.iter_outgoing_edges(node_id)?;

                    for edge_result in edges {

                        let edge = edge_result?;

                        let weight =
                            edge.record.weight.unwrap_or(1.0);

                        if !weight.is_finite() {
                            return Err(GraphError::GenericError);
                        }

                        let proposed_distance =
                            *current_distance + weight;

                        if !proposed_distance.is_finite() {
                            return Err(GraphError::GenericError);
                        }

                        local_candidates.push((
                            edge.record.to,
                            proposed_distance,
                        ));
                    }

                    Ok(local_candidates)
                })
                .collect();

        let candidates = candidates?;

        // -----------------------------------------------------------------
        // 6.2 Aggregate relaxation proposals by destination partition
        // -----------------------------------------------------------------

        let mut batches: Vec<RelaxationBatch> =
            (0..worker_count)
                .map(|_| RelaxationBatch::new())
                .collect();

        for local_candidates in candidates {

            for (node_id, proposed_distance) in local_candidates {

                let owner = dispatcher.owner(&node_id);

                batches[owner].insert(
                    node_id,
                    proposed_distance,
                );
            }
        }

        // -----------------------------------------------------------------
        // 6.3 Dispatch batches through Crossbeam
        // -----------------------------------------------------------------

        // Exactly one batch is submitted per non-empty partition.
        //
        // Because each channel has capacity 1 and is empty at the
        // beginning of the iteration, dispatch cannot encounter
        // backpressure under the established execution invariant.

        for (partition_id, batch) in
            batches.into_iter().enumerate()
        {
            if batch.is_empty() {
                continue;
            }

            dispatcher
                .dispatch(partition_id, batch)
                .map_err(|_| GraphError::GenericError)?;
        }

        // -----------------------------------------------------------------
        // 6.4 Apply received relaxation batches
        // -----------------------------------------------------------------

        // Each partition is processed exclusively.
        //
        // Rayon distributes partition processing across its thread pool.
        //
        // Accepted improvements become the next frontier.

        let next_frontiers: Result<
            Vec<Vec<(EngineId, f64)>>,
            GraphError,
        > = workers
            .par_iter_mut()
            .zip(receivers.par_iter())
            .map(|(local_state, receiver)| {

                let mut improved_nodes = Vec::new();

                while let Ok(batch) = receiver.try_recv() {

                    let accepted =
                        local_state.relax_batch(batch);

                    for (node_id, distance) in
                        accepted.into_distances()
                    {
                        improved_nodes.push((
                            node_id,
                            distance,
                        ));
                    }
                }

                Ok(improved_nodes)
            })
            .collect();

        let next_frontiers = next_frontiers?;

        // -----------------------------------------------------------------
        // 6.5 Synchronization barrier
        // -----------------------------------------------------------------

        // All partition updates have completed.
        //
        // No worker can observe distances from the next iteration
        // before the current iteration has finished.

        frontier = next_frontiers
            .into_iter()
            .flatten()
            .collect();
    }

    // ---------------------------------------------------------------------
    // 7. Detect reachable negative cycles
    // ---------------------------------------------------------------------

    // After at most |V|-1 iterations, any further improvement
    // indicates a reachable negative cycle.
    //
    // Only nodes improved in the last iteration need to be checked:
    // all other source distances were already stable.

    if !frontier.is_empty() {

        let negative_cycle_detected:
            Result<Vec<bool>, GraphError> =
            frontier
                .par_iter()
                .map(|(node_id, current_distance)| {

                    let edges =
                        graph.iter_outgoing_edges(node_id)?;

                    for edge_result in edges {

                        let edge = edge_result?;

                        let weight =
                            edge.record.weight.unwrap_or(1.0);

                        if !weight.is_finite() {
                            return Err(GraphError::GenericError);
                        }

                        let proposed_distance =
                            *current_distance + weight;

                        if !proposed_distance.is_finite() {
                            return Err(GraphError::GenericError);
                        }

                        let destination = edge.record.to;

                        let owner = node_partition(
                            &destination,
                            worker_count,
                        );

                        let current_best =
                            workers[owner]
                                .get_distance(&destination)
                                .unwrap_or(f64::INFINITY);

                        if proposed_distance < current_best {
                            return Ok(true);
                        }
                    }

                    Ok(false)
                })
                .collect();

        if negative_cycle_detected?.into_iter().any(|found| found) {
            return Err(GraphError::NegativeCycle);
        }
    }

    // ---------------------------------------------------------------------
    // 8. Collect final distances
    // ---------------------------------------------------------------------

    let mut distances = AHashMap::new();

    for local_state in workers {

        distances.extend(local_state.distances);
    }

    Ok(distances)
}

// =============================================================================
// Degree batch
// =============================================================================

/// Aggregated degree updates for a destination partition.
///
/// Each entry represents the number of degree updates
/// associated with a node.
///
/// The same structure is used for:
/// - initial in-degree construction;
/// - residual in-degree reduction during Kahn traversal.
#[derive(Debug, Default)]
struct DegreeBatch {
    updates: AHashMap<EngineId, usize>,
}

impl DegreeBatch {
    #[inline]
    fn new() -> Self {
        Self {
            updates: AHashMap::new(),
        }
    }

    #[inline]
    fn add(&mut self, node_id: EngineId) -> Result<(), GraphError> {
        let count = self.updates.entry(node_id).or_insert(0);

        *count = count
            .checked_add(1)
            .ok_or(GraphError::GenericError)?;

        Ok(())
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.updates.is_empty()
    }
}

// =============================================================================
// Kahn - Topological Sort
// =============================================================================

/// Computes a topological ordering using parallel Kahn traversal.
///
/// Execution model:
/// - Rayon processes nodes and frontiers in parallel.
/// - Crossbeam routes degree updates to destination partitions.
/// - Each partition exclusively owns its residual in-degree state.
/// - Frontiers are synchronized between iterations.
///
/// Parallel edges are treated as a single dependency because
/// adjacency contains distinct neighboring nodes.
///
/// The ordering is not necessarily deterministic.
///
/// Returns:
/// - Ok(ordering) if the graph is acyclic;
/// - Err(GraphError::CycleDetected) if a cycle exists.
pub fn basic_kahn<G>(
    graph: &G,
    worker_count: usize,
) -> Result<Vec<EngineId>, GraphError>
where
    G: GraphNodeIteration
        + GraphAdjacency
        + GraphStructuralInfo
        + Sync,
{
    // ---------------------------------------------------------------------
    // 1. Validate parameters
    // ---------------------------------------------------------------------

    if worker_count == 0 {
        return Err(GraphError::ParallelWorkerZero);
    }

    let node_count = graph.node_count();

    if node_count == 0 {
        return Ok(Vec::new());
    }

    // ---------------------------------------------------------------------
    // 2. Collect internal node identifiers
    // ---------------------------------------------------------------------

    let nodes: Vec<EngineId> =
        graph.iter_node_ids().collect();

    if nodes.len() != node_count {
        return Err(GraphError::GenericError);
    }

    // ---------------------------------------------------------------------
    // 3. Initialize partitioned in-degree states
    // ---------------------------------------------------------------------

    let mut in_degrees: Vec<AHashMap<EngineId, usize>> =
        (0..worker_count)
            .map(|_| AHashMap::new())
            .collect();

    // Every node must be registered, including isolated nodes.

    for &node_id in &nodes {
        let owner = node_partition(
            &node_id,
            worker_count,
        );

        in_degrees[owner].insert(node_id, 0);
    }

    // ---------------------------------------------------------------------
    // 4. Initialize Crossbeam channels
    // ---------------------------------------------------------------------

    // Each partition receives at most one aggregated batch
    // per synchronization phase.

    let mut senders = Vec::with_capacity(worker_count);
    let mut receivers = Vec::with_capacity(worker_count);

    for _ in 0..worker_count {
        let (sender, receiver) =
            bounded::<DegreeBatch>(1);

        senders.push(sender);
        receivers.push(receiver);
    }

    // ---------------------------------------------------------------------
    // 5. Parallel construction of initial in-degrees
    // ---------------------------------------------------------------------

    let initial_updates:
        Result<Vec<Vec<EngineId>>, GraphError> =
        nodes
            .par_iter()
            .map(|node_id| {

                let mut destinations = Vec::new();

                let adjacency =
                    graph.get_adjacency_view(node_id)?;

                if let Some(adjacency) = adjacency {

                    for link in adjacency.iter_outgoing_links() {
                        destinations.push(link.to_node_id);
                    }
                }

                Ok(destinations)
            })
            .collect();

    let initial_updates = initial_updates?;

    // ---------------------------------------------------------------------
    // 6. Aggregate initial increments by destination partition
    // ---------------------------------------------------------------------

    let mut batches: Vec<DegreeBatch> =
        (0..worker_count)
            .map(|_| DegreeBatch::new())
            .collect();

    for destinations in initial_updates {

        for destination in destinations {

            let owner = node_partition(
                &destination,
                worker_count,
            );

            batches[owner].add(destination)?;
        }
    }

    // ---------------------------------------------------------------------
    // 7. Dispatch initial increments through Crossbeam
    // ---------------------------------------------------------------------

    for (partition_id, batch) in
        batches.into_iter().enumerate()
    {
        if batch.is_empty() {
            continue;
        }

        senders[partition_id]
            .try_send(batch)
            .map_err(|_| GraphError::GenericError)?;
    }

    // ---------------------------------------------------------------------
    // 8. Apply initial increments in parallel
    // ---------------------------------------------------------------------

    let initialization:
        Result<Vec<()>, GraphError> =
        in_degrees
            .par_iter_mut()
            .zip(receivers.par_iter())
            .map(|(local_degrees, receiver)| {

                while let Ok(batch) = receiver.try_recv() {

                    for (node_id, increment) in batch.updates {

                        let degree = local_degrees
                            .get_mut(&node_id)
                            .ok_or(GraphError::FindingNodeId)?;

                        *degree = degree
                            .checked_add(increment)
                            .ok_or(GraphError::GenericError)?;
                    }
                }

                Ok(())
            })
            .collect();

    initialization?;

    // ---------------------------------------------------------------------
    // 9. Build initial zero-degree frontier
    // ---------------------------------------------------------------------

    let mut frontier: Vec<EngineId> =
        in_degrees
            .iter()
            .flat_map(|local_degrees| {
                local_degrees
                    .iter()
                    .filter_map(|(&node_id, &degree)| {
                        if degree == 0 {
                            Some(node_id)
                        } else {
                            None
                        }
                    })
            })
            .collect();

    // ---------------------------------------------------------------------
    // 10. Initialize topological ordering
    // ---------------------------------------------------------------------

    let mut ordering =
        Vec::with_capacity(node_count);

    // ---------------------------------------------------------------------
    // 11. Process synchronized topological frontiers
    // ---------------------------------------------------------------------

    while !frontier.is_empty() {

        // All nodes in the current frontier have residual
        // in-degree equal to zero.
        //
        // Their relative ordering is irrelevant.

        ordering.extend(frontier.iter().copied());

        // -----------------------------------------------------------------
        // 11.1 Parallel exploration of outgoing adjacency
        // -----------------------------------------------------------------

        let discovered:
            Result<Vec<Vec<EngineId>>, GraphError> =
            frontier
                .par_iter()
                .map(|node_id| {

                    let mut destinations = Vec::new();

                    let adjacency =
                        graph.get_adjacency_view(node_id)?;

                    if let Some(adjacency) = adjacency {

                        for link in adjacency.iter_outgoing_links() {
                            destinations.push(link.to_node_id);
                        }
                    }

                    Ok(destinations)
                })
                .collect();

        let discovered = discovered?;

        // -----------------------------------------------------------------
        // 11.2 Aggregate degree decrements
        // -----------------------------------------------------------------

        let mut batches: Vec<DegreeBatch> =
            (0..worker_count)
                .map(|_| DegreeBatch::new())
                .collect();

        for destinations in discovered {

            for destination in destinations {

                let owner = node_partition(
                    &destination,
                    worker_count,
                );

                batches[owner].add(destination)?;
            }
        }

        // -----------------------------------------------------------------
        // 11.3 Dispatch decrement batches through Crossbeam
        // -----------------------------------------------------------------

        for (partition_id, batch) in
            batches.into_iter().enumerate()
        {
            if batch.is_empty() {
                continue;
            }

            senders[partition_id]
                .try_send(batch)
                .map_err(|_| GraphError::GenericError)?;
        }

        // -----------------------------------------------------------------
        // 11.4 Apply decrements in parallel
        // -----------------------------------------------------------------

        let next_frontiers:
            Result<Vec<Vec<EngineId>>, GraphError> =
            in_degrees
                .par_iter_mut()
                .zip(receivers.par_iter())
                .map(|(local_degrees, receiver)| {

                    let mut ready_nodes = Vec::new();

                    while let Ok(batch) = receiver.try_recv() {

                        for (node_id, decrement) in batch.updates {

                            let degree = local_degrees
                                .get_mut(&node_id)
                                .ok_or(GraphError::FindingNodeId)?;

                            // A decrement larger than the residual
                            // degree indicates an inconsistent state.

                            *degree = degree
                                .checked_sub(decrement)
                                .ok_or(GraphError::GenericError)?;

                            if *degree == 0 {
                                ready_nodes.push(node_id);
                            }
                        }
                    }

                    Ok(ready_nodes)
                })
                .collect();

        let next_frontiers = next_frontiers?;

        // -----------------------------------------------------------------
        // 11.5 Synchronization barrier
        // -----------------------------------------------------------------

        // Every partition has completed its updates.
        //
        // Nodes that reached zero are now eligible
        // for the next topological frontier.

        frontier = next_frontiers
            .into_iter()
            .flatten()
            .collect();
    }

    // ---------------------------------------------------------------------
    // 12. Detect cycles
    // ---------------------------------------------------------------------

    if ordering.len() != node_count {
        return Err(GraphError::CycleDetected);
    }

    // ---------------------------------------------------------------------
    // 13. Return topological ordering
    // ---------------------------------------------------------------------

    Ok(ordering)
}

// =============================================================================
// A* priority queue entry
// =============================================================================

/// Priority queue entry for A*.
///
/// BinaryHeap is a max-heap, therefore ordering is reversed.
#[derive(Debug, Clone, Copy)]
struct AStarEntry {
    node_id: EngineId,
    g_score: f64,
    f_score: f64,
}

impl PartialEq for AStarEntry {
    fn eq(&self, other: &Self) -> bool {
        self.node_id == other.node_id
            && self.g_score.total_cmp(&other.g_score) == Ordering::Equal
            && self.f_score.total_cmp(&other.f_score) == Ordering::Equal
    }
}

impl Eq for AStarEntry {}

impl PartialOrd for AStarEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for AStarEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .f_score
            .total_cmp(&self.f_score)
            .then_with(|| other.g_score.total_cmp(&self.g_score))
            .then_with(|| self.node_id.cmp(&other.node_id))
    }
}

// =============================================================================
// A* Search
// =============================================================================

/// Computes the shortest distance between two nodes using A*.
///
/// The heuristic must be admissible, finite, non-negative,
/// and zero at the goal.
///
/// Execution model:
/// - BinaryHeap selects the minimum f-score.
/// - Rayon computes outgoing relaxations in parallel.
/// - RelaxationBatch aggregates candidate distances.
/// - RelaxationDispatcher routes updates through Crossbeam.
/// - LocalDistanceState owns partitioned shortest-known distances.
/// - Accepted improvements are inserted into the priority queue.
///
/// Nodes may be reopened when a better distance is discovered.
/// This supports admissible but inconsistent heuristics.
///
/// Returns:
/// - Ok(Some(distance)) when the goal is reachable.
/// - Ok(None) when the goal is unreachable.
/// - Err(GraphError) for invalid graph data or execution errors.
pub fn basic_astar<G, H>(
    graph: &G,
    start_external_id: &str,
    goal_external_id: &str,
    worker_count: usize,
    heuristic: H,
) -> Result<Option<f64>, GraphError>
where
    G: GraphNodeLookup + GraphEdgeTraversal + Sync,
    H: Fn(EngineId, EngineId) -> f64 + Sync,
{
    // ---------------------------------------------------------------------
    // 1. Validate parameters
    // ---------------------------------------------------------------------

    if worker_count == 0 {
        return Err(GraphError::ParallelWorkerZero);
    }

    // ---------------------------------------------------------------------
    // 2. Resolve source and destination
    // ---------------------------------------------------------------------

    let start_node_id = graph.resolve_node(start_external_id)?;
    let goal_node_id = graph.resolve_node(goal_external_id)?;

    // ---------------------------------------------------------------------
    // 3. Validate heuristic at goal
    // ---------------------------------------------------------------------

    let goal_heuristic = heuristic(goal_node_id, goal_node_id);

    if !goal_heuristic.is_finite() || goal_heuristic != 0.0 {
        return Err(GraphError::GenericError);
    }

    // ---------------------------------------------------------------------
    // 4. Handle identical source and destination
    // ---------------------------------------------------------------------

    if start_node_id == goal_node_id {
        return Ok(Some(0.0));
    }

    // ---------------------------------------------------------------------
    // 5. Initialize partitioned distance states
    // ---------------------------------------------------------------------

    let mut workers: Vec<LocalDistanceState> = (0..worker_count)
        .map(|_| LocalDistanceState::new())
        .collect();

    let start_owner = node_partition(&start_node_id, worker_count);
    workers[start_owner].relax(start_node_id, 0.0);

    // ---------------------------------------------------------------------
    // 6. Initialize Crossbeam relaxation dispatcher
    // ---------------------------------------------------------------------

    let (dispatcher, receivers) = RelaxationDispatcher::new(worker_count, 1)?;

    // ---------------------------------------------------------------------
    // 7. Initialize priority queue
    // ---------------------------------------------------------------------

    let initial_heuristic = heuristic(start_node_id, goal_node_id);

    if !initial_heuristic.is_finite() || initial_heuristic < 0.0 {
        return Err(GraphError::GenericError);
    }

    let mut pending = BinaryHeap::new();

    pending.push(AStarEntry {
        node_id: start_node_id,
        g_score: 0.0,
        f_score: initial_heuristic,
    });

    // ---------------------------------------------------------------------
    // 8. Main A* exploration loop
    // ---------------------------------------------------------------------

    while let Some(current) = pending.pop() {
        // -----------------------------------------------------------------
        // 8.1 Retrieve current best distance
        // -----------------------------------------------------------------

        let owner = dispatcher.owner(&current.node_id);

        let best_distance = workers[owner]
            .get_distance(&current.node_id)
            .ok_or(GraphError::FindingNodeId)?;

        // Ignore obsolete priority queue entries.
        if current.g_score > best_distance {
            continue;
        }

        // -----------------------------------------------------------------
        // 8.2 Check destination
        // -----------------------------------------------------------------

        if current.node_id == goal_node_id {
            return Ok(Some(current.g_score));
        }

        // -----------------------------------------------------------------
        // 8.3 Retrieve outgoing weighted edges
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
        // 8.4 Parallel computation of candidate distances
        // -----------------------------------------------------------------

        let candidates: Result<Vec<(EngineId, f64)>, GraphError> = edges
            .into_par_iter()
            .map(|(node_id, weight)| {
                let proposed_distance = current.g_score + weight;

                if !proposed_distance.is_finite() {
                    return Err(GraphError::GenericError);
                }

                Ok((node_id, proposed_distance))
            })
            .collect();

        let candidates = candidates?;

        // -----------------------------------------------------------------
        // 8.5 Aggregate relaxation proposals
        // -----------------------------------------------------------------

        let mut batches: Vec<RelaxationBatch> = (0..worker_count)
            .map(|_| RelaxationBatch::new())
            .collect();

        for (node_id, proposed_distance) in candidates {
            let owner = dispatcher.owner(&node_id);
            batches[owner].insert(node_id, proposed_distance);
        }

        // -----------------------------------------------------------------
        // 8.6 Dispatch batches through Crossbeam
        // -----------------------------------------------------------------

        for (partition_id, batch) in batches.into_iter().enumerate() {
            if batch.is_empty() {
                continue;
            }

            dispatcher
                .dispatch(partition_id, batch)
                .map_err(|_| GraphError::GenericError)?;
        }

        // -----------------------------------------------------------------
        // 8.7 Apply relaxations in parallel
        // -----------------------------------------------------------------

        let improvements: Vec<Vec<(EngineId, f64)>> = workers
            .par_iter_mut()
            .zip(receivers.par_iter())
            .map(|(local_state, receiver)| {
                let mut accepted_nodes = Vec::new();

                while let Ok(batch) = receiver.try_recv() {
                    let accepted = local_state.relax_batch(batch);
                    accepted_nodes.extend(accepted.into_distances());
                }

                accepted_nodes
            })
            .collect();

        // -----------------------------------------------------------------
        // 8.8 Evaluate heuristic and update priority queue
        // -----------------------------------------------------------------

        for partition_improvements in improvements {
            for (node_id, g_score) in partition_improvements {
                let h_score = heuristic(node_id, goal_node_id);

                if !h_score.is_finite() || h_score < 0.0 {
                    return Err(GraphError::GenericError);
                }

                let f_score = g_score + h_score;

                if !f_score.is_finite() {
                    return Err(GraphError::GenericError);
                }

                pending.push(AStarEntry {
                    node_id,
                    g_score,
                    f_score,
                });
            }
        }
    }

    // ---------------------------------------------------------------------
    // 9. Destination unreachable
    // ---------------------------------------------------------------------

    Ok(None)
}



// =============================================================================
// SCC preparation
// =============================================================================

struct SccPartition {
    nodes: Vec<EngineId>,
    outgoing: AHashMap<EngineId, Vec<EngineId>>,
    incoming: AHashMap<EngineId, Vec<EngineId>>,
}

fn prepare_scc_partitions<G>(graph: &G) -> Result<Vec<SccPartition>, GraphError>
where
    G: GraphNodeIteration + GraphAdjacency + GraphStructuralInfo + Sync,
{
    let nodes: Vec<EngineId> = graph.iter_node_ids().collect();

    if nodes.len() != graph.node_count() {
        return Err(GraphError::GenericError);
    }

    let known: AHashSet<EngineId> = nodes.iter().copied().collect();

    if known.len() != nodes.len() {
        return Err(GraphError::GenericError);
    }

    // Parallel adjacency extraction.
    let extracted: Result<Vec<(EngineId, Vec<EngineId>)>, GraphError> = nodes
        .par_iter()
        .map(|&node_id| {
            let mut neighbors = Vec::new();

            if let Some(view) = graph.get_adjacency_view(&node_id)? {
                neighbors.extend(view.iter_outgoing_links().map(|link| link.to_node_id));
            }

            Ok((node_id, neighbors))
        })
        .collect();

    let extracted = extracted?;

    // Local directed and undirected adjacency.
    let mut outgoing = AHashMap::with_capacity(nodes.len());
    let mut incoming = AHashMap::with_capacity(nodes.len());
    let mut undirected = AHashMap::with_capacity(nodes.len());

    for &node_id in &nodes {
        incoming.insert(node_id, Vec::<EngineId>::new());
        undirected.insert(node_id, Vec::<EngineId>::new());
    }

    for (node_id, neighbors) in extracted {
        for &neighbor in &neighbors {
            if !known.contains(&neighbor) {
                return Err(GraphError::FindingNodeId);
            }

            incoming.get_mut(&neighbor).unwrap().push(node_id);
            undirected.get_mut(&node_id).unwrap().push(neighbor);
            undirected.get_mut(&neighbor).unwrap().push(node_id);
        }

        outgoing.insert(node_id, neighbors);
    }

    // Identify weakly connected components.
    let mut visited = AHashSet::with_capacity(nodes.len());
    let mut partitions = Vec::new();

    for &root in &nodes {
        if !visited.insert(root) {
            continue;
        }

        let mut stack = vec![root];
        let mut component_nodes = Vec::new();

        while let Some(node_id) = stack.pop() {
            component_nodes.push(node_id);

            for &neighbor in &undirected[&node_id] {
                if visited.insert(neighbor) {
                    stack.push(neighbor);
                }
            }
        }

        let mut component_outgoing = AHashMap::new();
        let mut component_incoming = AHashMap::new();

        for &node_id in &component_nodes {
            component_outgoing.insert(node_id, outgoing.remove(&node_id).unwrap());
            component_incoming.insert(node_id, incoming.remove(&node_id).unwrap());
        }

        partitions.push(SccPartition {
            nodes: component_nodes,
            outgoing: component_outgoing,
            incoming: component_incoming,
        });
    }

    Ok(partitions)
}

// =============================================================================
// Tarjan - Parallel SCC
// =============================================================================

#[derive(Debug)]
struct TarjanFrame {
    node_id: EngineId,
    parent: Option<EngineId>,
    next_neighbor: usize,
}

pub fn basic_tarjan<G>(graph: &G) -> Result<Vec<Vec<EngineId>>, GraphError>
where
    G: GraphNodeIteration + GraphAdjacency + GraphStructuralInfo + Sync,
{
    let partitions = prepare_scc_partitions(graph)?;

    let results: Result<Vec<Vec<Vec<EngineId>>>, GraphError> = partitions
        .into_par_iter()
        .map(|partition| {
            let mut indices = AHashMap::<EngineId, usize>::new();
            let mut lowlinks = AHashMap::<EngineId, usize>::new();
            let mut on_stack = AHashSet::<EngineId>::new();

            let mut scc_stack = Vec::<EngineId>::new();
            let mut dfs_stack = Vec::<TarjanFrame>::new();
            let mut components = Vec::<Vec<EngineId>>::new();

            let mut next_index = 0usize;

            for &root in &partition.nodes {
                if indices.contains_key(&root) {
                    continue;
                }

                indices.insert(root, next_index);
                lowlinks.insert(root, next_index);
                next_index += 1;

                scc_stack.push(root);
                on_stack.insert(root);

                dfs_stack.push(TarjanFrame {
                    node_id: root,
                    parent: None,
                    next_neighbor: 0,
                });

                while let Some(frame) = dfs_stack.last_mut() {
                    let node_id = frame.node_id;
                    let neighbors = &partition.outgoing[&node_id];

                    if frame.next_neighbor < neighbors.len() {
                        let neighbor = neighbors[frame.next_neighbor];
                        frame.next_neighbor += 1;

                        if !indices.contains_key(&neighbor) {
                            indices.insert(neighbor, next_index);
                            lowlinks.insert(neighbor, next_index);
                            next_index += 1;

                            scc_stack.push(neighbor);
                            on_stack.insert(neighbor);

                            dfs_stack.push(TarjanFrame {
                                node_id: neighbor,
                                parent: Some(node_id),
                                next_neighbor: 0,
                            });

                            continue;
                        }

                        if on_stack.contains(&neighbor) {
                            let neighbor_index = indices[&neighbor];
                            let current_lowlink = lowlinks.get_mut(&node_id).unwrap();

                            *current_lowlink = (*current_lowlink).min(neighbor_index);
                        }

                        continue;
                    }

                    let completed = dfs_stack.pop().unwrap();
                    let node_id = completed.node_id;

                    let node_lowlink = lowlinks[&node_id];
                    let node_index = indices[&node_id];

                    if node_lowlink == node_index {
                        let mut component = Vec::new();

                        loop {
                            let member = scc_stack.pop().ok_or(GraphError::GenericError)?;

                            on_stack.remove(&member);
                            component.push(member);

                            if member == node_id {
                                break;
                            }
                        }

                        components.push(component);
                    }

                    if let Some(parent) = completed.parent {
                        let parent_lowlink = lowlinks.get_mut(&parent).unwrap();
                        *parent_lowlink = (*parent_lowlink).min(node_lowlink);
                    }
                }
            }

            Ok(components)
        })
        .collect();

    Ok(results?.into_iter().flatten().collect())
}

// =============================================================================
// Kosaraju - Parallel SCC
// =============================================================================

pub fn basic_kosaraju<G>(graph: &G) -> Result<Vec<Vec<EngineId>>, GraphError>
where
    G: GraphNodeIteration + GraphAdjacency + GraphStructuralInfo + Sync,
{
    let partitions = prepare_scc_partitions(graph)?;

    let results: Result<Vec<Vec<Vec<EngineId>>>, GraphError> = partitions
        .into_par_iter()
        .map(|partition| {
            let mut visited = AHashSet::<EngineId>::new();
            let mut finishing_order = Vec::<EngineId>::with_capacity(partition.nodes.len());
            let mut dfs_stack = Vec::<(EngineId, usize)>::new();

            // -------------------------------------------------------------
            // First DFS: finishing order
            // -------------------------------------------------------------

            for &root in &partition.nodes {
                if !visited.insert(root) {
                    continue;
                }

                dfs_stack.push((root, 0));

                while let Some((node_id, next_neighbor)) = dfs_stack.last_mut() {
                    let neighbors = &partition.outgoing[node_id];

                    if *next_neighbor < neighbors.len() {
                        let neighbor = neighbors[*next_neighbor];
                        *next_neighbor += 1;

                        if visited.insert(neighbor) {
                            dfs_stack.push((neighbor, 0));
                        }
                    } else {
                        let (completed, _) = dfs_stack.pop().unwrap();
                        finishing_order.push(completed);
                    }
                }
            }

            // -------------------------------------------------------------
            // Second DFS: transposed graph
            // -------------------------------------------------------------

            visited.clear();

            let mut components = Vec::<Vec<EngineId>>::new();

            for &root in finishing_order.iter().rev() {
                if !visited.insert(root) {
                    continue;
                }

                let mut component = Vec::new();
                let mut stack = vec![root];

                while let Some(node_id) = stack.pop() {
                    component.push(node_id);

                    for &neighbor in &partition.incoming[&node_id] {
                        if visited.insert(neighbor) {
                            stack.push(neighbor);
                        }
                    }
                }

                components.push(component);
            }

            Ok(components)
        })
        .collect();

    Ok(results?.into_iter().flatten().collect())
}



// Kruskal’s Algorithm (great if you also implement a Disjoint Set / Union-Find data structure) or Prim’s Algorithm
