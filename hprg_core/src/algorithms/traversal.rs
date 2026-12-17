use crate::{EngineId, GraphAdjacency, GraphError, GraphNodeLookup};
use rayon::prelude::*;

use super::shared::{LocalWork, node_partition};

#[derive(Clone, Copy)]
enum TraversalOrder {
    BreadthFirst,
    DepthFirst,
}

fn discover_local_neighbors<G>(
    graph: &G,
    local_work: &mut LocalWork,
    order: TraversalOrder,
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
            discovered.extend(adjacency.iter_outgoing_links().map(|link| link.to_node_id));
        }
    }

    Ok(discovered)
}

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

    let start_node_id = graph.resolve_node(start_external_id)?;

    // ---------------------------------------------------------------------
    // 3. Initialize logical workers
    // ---------------------------------------------------------------------

    let mut workers: Vec<LocalWork> = (0..worker_count).map(|_| LocalWork::new()).collect();

    let start_owner = node_partition(&start_node_id, worker_count);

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

        let discovered: Result<Vec<Vec<EngineId>>, GraphError> = workers
            .par_iter_mut()
            .map(|local_work| {
                discover_local_neighbors(graph, local_work, TraversalOrder::BreadthFirst)
            })
            .collect();

        let discovered = discovered?;

        // -----------------------------------------------------------------
        // 5. Route discovered nodes to their owning logical workers
        // -----------------------------------------------------------------

        for worker_results in discovered {
            for node_id in worker_results {
                let owner = node_partition(&node_id, worker_count);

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
            .map(|local_work| {
                discover_local_neighbors(graph, local_work, TraversalOrder::DepthFirst)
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
