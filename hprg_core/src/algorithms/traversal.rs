use crate::{EngineId, GraphAdjacency, GraphError, GraphNodeLookup};
use ahash::AHashSet;
use rayon::prelude::*;

use super::shared::{LocalWork, node_partition};

use dashmap::DashSet;
use crossbeam_queue::SegQueue;
use rayon::ThreadPoolBuilder;
use std::sync::Mutex;

use super::shared::{
    PipelineCoordinator,
    PipelineEvent,
    PipelineState,
};

#[derive(Clone, Copy)]
enum TraversalOrder {
    BreadthFirst,
    DepthFirst,
}

fn discover_local_neighbors<G>(
    graph: &G,
    local_work: &mut LocalWork,
    order: TraversalOrder,
    worker_index: usize,
    worker_count: usize,
) -> Result<Vec<EngineId>, GraphError>
where
    G: GraphAdjacency,
{
    let frontier_size = match order {
        TraversalOrder::BreadthFirst => Some(local_work.pending_count()),
        TraversalOrder::DepthFirst => None,
    };
    let mut processed = 0;
    let mut discovered = Vec::new();
    let mut discovered_set = AHashSet::new();

    while frontier_size.map_or(true, |size| processed < size) {
        let node_id = match order {
            TraversalOrder::BreadthFirst => local_work.next_bfs(),
            TraversalOrder::DepthFirst => local_work.next_dfs(),
        };
        let Some(node_id) = node_id else {
            break;
        };
        processed += 1;

        if let Some(adjacency) = graph.get_adjacency_view(&node_id)? {
            for neighbor_id in adjacency.outgoing_neighbors.iter().copied() {
                if node_partition(&neighbor_id, worker_count) == worker_index
                    && local_work.has_visited(&neighbor_id)
                {
                    continue;
                }

                if discovered_set.insert(neighbor_id) {
                    discovered.push(neighbor_id);
                }
            }
        }
    }

    Ok(discovered)
}

/// Performs a parallel graph traversal using a shared concurrent queue.
///
/// Workers dynamically acquire nodes from a shared SegQueue.
/// A shared DashSet guarantees that each node is explored at most once.
///
/// The existing PipelineCoordinator manages outstanding work and
/// determines when the traversal can terminate.
///
/// This is a parallel reachability traversal. It does not guarantee
/// strict breadth-first level ordering.
///
/// Returns the EngineIds of all reachable nodes.
pub fn basic_bfs<G>(
    graph: &G,
    start_external_id: &str,
    worker_count: usize,
) -> Result<Vec<EngineId>, GraphError>
where
    G: GraphNodeLookup + GraphAdjacency + Sync,
{
    // -------------------------------------------------------------
    // 1. Validate worker count
    // -------------------------------------------------------------

    if worker_count == 0 {
        return Err(GraphError::ParallelWorkerZero);
    }

    // -------------------------------------------------------------
    // 2. Resolve starting node
    // -------------------------------------------------------------

    let start_node_id = graph.resolve_node(start_external_id)?;

    // -------------------------------------------------------------
    // 3. Shared traversal structures
    // -------------------------------------------------------------

    let visited = DashSet::<EngineId>::new();
    let queue = SegQueue::<EngineId>::new();

    // The coordinator is shared, but only one worker can update
    // its state at a time.
    //
    // Queue acquisition and coordinator accounting are performed
    // in the same critical section to preserve termination safety.

    let coordinator = Mutex::new(PipelineCoordinator::new());

    // -------------------------------------------------------------
    // 4. Initialize scheduler
    // -------------------------------------------------------------

    {
        let mut state = coordinator
            .lock()
            .map_err(|_| GraphError::GenericError)?;

        queue.push(start_node_id);

        state.process_event(
            PipelineEvent::NodesScheduled { count: 1 },
        )?;
    }

    // -------------------------------------------------------------
    // 5. Initialize Rayon thread pool
    // -------------------------------------------------------------

    let pool = ThreadPoolBuilder::new()
        .num_threads(worker_count)
        .build()
        .map_err(|_| GraphError::GenericError)?;

    // -------------------------------------------------------------
    // 6. Parallel traversal
    // -------------------------------------------------------------

    pool.install(|| {
        (0..worker_count)
            .into_par_iter()
            .try_for_each(|_| -> Result<(), GraphError> {

                loop {

                    // -------------------------------------------------
                    // 6.1 Acquire work
                    // -------------------------------------------------

                    let node_id = {
                        let mut state = coordinator
                            .lock()
                            .map_err(|_| GraphError::GenericError)?;

                        if matches!(
                            state.state(),
                            PipelineState::Completed
                                | PipelineState::Failed
                        ) {
                            return Ok(());
                        }

                        match queue.pop() {
                            Some(node_id) => {

                                state.process_event(
                                    PipelineEvent::ExplorationStarted {
                                        count: 1,
                                    },
                                )?;

                                Some(node_id)
                            }

                            None => {

                                // The queue is empty, but other workers
                                // may still be exploring nodes.
                                //
                                // Only the existing coordinator can
                                // confirm that all work is finished.

                                if state.state()
                                    == PipelineState::ReadyToComplete
                                {
                                    state.confirm_completion()?;
                                    return Ok(());
                                }

                                None
                            }
                        }
                    };

                    let Some(node_id) = node_id else {
                        std::thread::yield_now();
                        continue;
                    };

                    // -------------------------------------------------
                    // 6.2 Check visited
                    // -------------------------------------------------

                    let is_new = visited.insert(node_id);

                    // -------------------------------------------------
                    // 6.3 Explore node
                    // -------------------------------------------------

                    let exploration_result = (|| -> Result<(), GraphError> {

                        if !is_new {
                            return Ok(());
                        }

                        if let Some(adjacency) =
                            graph.get_adjacency_view(&node_id)?
                        {
                            for neighbor_id in
                                adjacency.outgoing_neighbors.iter().copied()
                            {
                                // Register new pending work and enqueue
                                // the node in the same critical section.
                                //
                                // No local deduplication is performed.

                                let mut state = coordinator
                                    .lock()
                                    .map_err(|_| GraphError::GenericError)?;

                                state.process_event(
                                    PipelineEvent::NodesScheduled {
                                        count: 1,
                                    },
                                )?;

                                queue.push(neighbor_id);
                            }
                        }

                        Ok(())
                    })();

                    // -------------------------------------------------
                    // 6.4 Report exploration completion
                    // -------------------------------------------------

                    let mut state = coordinator
                        .lock()
                        .map_err(|_| GraphError::GenericError)?;

                    if let Err(error) = exploration_result {

                        state.process_event(
                            PipelineEvent::Failed {
                                error,
                            },
                        )?;

                        return Err(GraphError::GenericError);
                    }

                    state.process_event(
                        PipelineEvent::ExplorationCompleted {
                            count: 1,
                        },
                    )?;
                }
            })
    })?;

    // -------------------------------------------------------------
    // 7. Return visited nodes
    // -------------------------------------------------------------

    Ok(
        visited
            .into_iter()
            .collect()
    )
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

    let start_node_id = graph.resolve_node(start_external_id)?;

    // ---------------------------------------------------------------------
    // 3. Initialize logical workers
    // ---------------------------------------------------------------------

    let mut workers: Vec<LocalWork> = (0..worker_count).map(|_| LocalWork::new()).collect();

    let start_owner = node_partition(&start_node_id, worker_count);

    workers[start_owner].register(start_node_id);

    let mut visited_nodes = vec![start_node_id];

    // ---------------------------------------------------------------------
    // 4. Parallel traversal
    // ---------------------------------------------------------------------

    while workers.iter().any(|worker| !worker.is_empty()) {
        let discovered: Result<Vec<Vec<EngineId>>, GraphError> = workers
            .par_iter_mut()
            .enumerate()
            .map(|(worker_index, local_work)| {
                discover_local_neighbors(
                    graph,
                    local_work,
                    TraversalOrder::DepthFirst,
                    worker_index,
                    worker_count,
                )
            })
            .collect();

        let discovered = discovered?;

        // -----------------------------------------------------------------
        // 5. Route discovered nodes to their owning logical workers
        // -----------------------------------------------------------------

        for worker_results in discovered {
            for node_id in worker_results {
                let owner = node_partition(&node_id, worker_count);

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

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use crate::{Adjacency, AdjacencyView};

    use super::*;

    struct MockGraph {
        start_node: EngineId,
        adjacencies: HashMap<EngineId, Adjacency>,
    }

    impl GraphNodeLookup for MockGraph {
        fn resolve_node(&self, external_id: &str) -> Result<EngineId, GraphError> {
            if external_id == "start" {
                Ok(self.start_node)
            } else {
                Err(GraphError::ExternalIdNotFound)
            }
        }
    }

    impl GraphAdjacency for MockGraph {
        fn get_adjacency_view<'a>(
            &'a self,
            node_id: &'a EngineId,
        ) -> Result<Option<AdjacencyView<'a>>, GraphError> {
            Ok(self
                .adjacencies
                .get(node_id)
                .map(|adjacency| AdjacencyView::new(node_id, adjacency)))
        }
    }

    fn adjacency(outgoing_neighbors: Vec<EngineId>) -> Adjacency {
        Adjacency {
            incoming_neighbors: Vec::new(),
            outgoing_neighbors,
        }
    }

    #[test]
    fn local_discovery_deduplicates_neighbors_in_first_seen_order() {
        let first = EngineId::from_u128(1);
        let second = EngineId::from_u128(2);
        let shared = EngineId::from_u128(3);
        let first_only = EngineId::from_u128(4);
        let second_only = EngineId::from_u128(5);
        let graph = MockGraph {
            start_node: first,
            adjacencies: HashMap::from([
                (first, adjacency(vec![shared, first_only, shared])),
                (second, adjacency(vec![shared, second_only])),
            ]),
        };
        let mut local_work = LocalWork::new();
        local_work.register(first);
        local_work.register(second);

        let discovered =
            discover_local_neighbors(&graph, &mut local_work, TraversalOrder::BreadthFirst, 0, 1)
                .unwrap();

        assert_eq!(discovered, vec![shared, first_only, second_only]);
    }

    #[test]
    fn local_discovery_skips_neighbors_already_visited_by_owner() {
        let start = EngineId::from_u128(10);
        let visited_neighbor = EngineId::from_u128(11);
        let new_neighbor = EngineId::from_u128(12);
        let graph = MockGraph {
            start_node: start,
            adjacencies: HashMap::from([
                (
                    start,
                    adjacency(vec![visited_neighbor, new_neighbor, visited_neighbor]),
                ),
                (visited_neighbor, adjacency(Vec::new())),
            ]),
        };
        let mut local_work = LocalWork::new();
        local_work.register(start);
        local_work.register(visited_neighbor);

        let discovered =
            discover_local_neighbors(&graph, &mut local_work, TraversalOrder::BreadthFirst, 0, 1)
                .unwrap();

        assert_eq!(discovered, vec![new_neighbor]);
    }
}
