use crate::{EngineId, GraphEdgeTraversal, GraphError, GraphNodeLookup, GraphStructuralInfo};
use ahash::AHashMap;
use rayon::prelude::*;
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::collections::hash_map::Entry;

use super::shared::{LocalDistanceState, RelaxationBatch, RelaxationDispatcher, node_partition};

fn collect_nonnegative_edges<G>(
    graph: &G,
    node_id: &EngineId,
) -> Result<Vec<(EngineId, f64)>, GraphError>
where
    G: GraphEdgeTraversal,
{
    graph
        .iter_outgoing_edges(node_id)?
        .map(|result| {
            let edge = result?;
            let weight = edge.record.weight.unwrap_or(1.0);

            if !weight.is_finite() || weight < 0.0 {
                return Err(GraphError::GenericError);
            }

            Ok((edge.record.to, weight))
        })
        .collect()
}

fn add_distance_to_edges(
    edges: Vec<(EngineId, f64)>,
    distance: f64,
) -> Result<Vec<(EngineId, f64)>, GraphError> {
    edges
        .into_par_iter()
        .map(|(node_id, weight)| {
            let proposed_distance = distance + weight;

            if !proposed_distance.is_finite() {
                return Err(GraphError::GenericError);
            }

            Ok((node_id, proposed_distance))
        })
        .collect()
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
        self.node_id == other.node_id && self.distance.total_cmp(&other.distance) == Ordering::Equal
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
        other
            .distance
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

    let start_node_id = graph.resolve_node(start_external_id)?;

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

        let edges = collect_nonnegative_edges(graph, &current.node_id)?;

        // -----------------------------------------------------------------
        // 5. Parallel computation of candidate distances
        // -----------------------------------------------------------------

        let candidates = add_distance_to_edges(edges, current.distance)?;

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
    G: GraphNodeLookup + GraphEdgeTraversal + GraphStructuralInfo + Sync,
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

    let start_node_id = graph.resolve_node(start_external_id)?;

    if node_count == 0 {
        return Err(GraphError::GenericError);
    }

    // ---------------------------------------------------------------------
    // 3. Initialize partitioned distance states
    // ---------------------------------------------------------------------

    let mut workers: Vec<LocalDistanceState> = (0..worker_count)
        .map(|_| LocalDistanceState::new())
        .collect();

    let start_owner = node_partition(&start_node_id, worker_count);

    workers[start_owner].relax(start_node_id, 0.0);

    // ---------------------------------------------------------------------
    // 4. Initialize Crossbeam relaxation dispatcher
    // ---------------------------------------------------------------------

    // One aggregated batch per destination partition and iteration.
    // Capacity 1 is sufficient for this synchronous execution model.

    let (dispatcher, receivers) = RelaxationDispatcher::new(worker_count, 1)?;

    // ---------------------------------------------------------------------
    // 5. Initialize frontier
    // ---------------------------------------------------------------------

    // Each entry contains the node and its distance at the beginning
    // of the iteration.

    let mut frontier: Vec<(EngineId, f64)> = vec![(start_node_id, 0.0)];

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

        let candidates: Result<Vec<Vec<(EngineId, f64)>>, GraphError> = frontier
            .par_iter()
            .map(|(node_id, current_distance)| {
                let mut local_candidates = Vec::new();

                let edges = graph.iter_outgoing_edges(node_id)?;

                for edge_result in edges {
                    let edge = edge_result?;

                    let weight = edge.record.weight.unwrap_or(1.0);

                    if !weight.is_finite() {
                        return Err(GraphError::GenericError);
                    }

                    let proposed_distance = *current_distance + weight;

                    if !proposed_distance.is_finite() {
                        return Err(GraphError::GenericError);
                    }

                    local_candidates.push((edge.record.to, proposed_distance));
                }

                Ok(local_candidates)
            })
            .collect();

        let candidates = candidates?;

        // -----------------------------------------------------------------
        // 6.2 Aggregate relaxation proposals by destination partition
        // -----------------------------------------------------------------

        let mut batches: Vec<RelaxationBatch> =
            (0..worker_count).map(|_| RelaxationBatch::new()).collect();

        for local_candidates in candidates {
            for (node_id, proposed_distance) in local_candidates {
                let owner = dispatcher.owner(&node_id);

                batches[owner].insert(node_id, proposed_distance);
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

        for (partition_id, batch) in batches.into_iter().enumerate() {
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

        let next_frontiers: Result<Vec<Vec<(EngineId, f64)>>, GraphError> = workers
            .par_iter_mut()
            .zip(receivers.par_iter())
            .map(|(local_state, receiver)| {
                let mut improved_nodes = Vec::new();

                while let Ok(batch) = receiver.try_recv() {
                    let accepted = local_state.relax_batch(batch);

                    for (node_id, distance) in accepted.into_distances() {
                        improved_nodes.push((node_id, distance));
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

        frontier = next_frontiers.into_iter().flatten().collect();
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
        let negative_cycle_detected: Result<Vec<bool>, GraphError> = frontier
            .par_iter()
            .map(|(node_id, current_distance)| {
                let edges = graph.iter_outgoing_edges(node_id)?;

                for edge_result in edges {
                    let edge = edge_result?;

                    let weight = edge.record.weight.unwrap_or(1.0);

                    if !weight.is_finite() {
                        return Err(GraphError::GenericError);
                    }

                    let proposed_distance = *current_distance + weight;

                    if !proposed_distance.is_finite() {
                        return Err(GraphError::GenericError);
                    }

                    let destination = edge.record.to;

                    let owner = node_partition(&destination, worker_count);

                    let current_best = workers[owner]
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
        distances.extend(local_state.into_distances());
    }

    Ok(distances)
}

// =============================================================================
// Degree batch
// =============================================================================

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

        let edges = collect_nonnegative_edges(graph, &current.node_id)?;

        // -----------------------------------------------------------------
        // 8.4 Parallel computation of candidate distances
        // -----------------------------------------------------------------

        let candidates = add_distance_to_edges(edges, current.g_score)?;

        // -----------------------------------------------------------------
        // 8.5 Aggregate relaxation proposals
        // -----------------------------------------------------------------

        let mut batches: Vec<RelaxationBatch> =
            (0..worker_count).map(|_| RelaxationBatch::new()).collect();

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
