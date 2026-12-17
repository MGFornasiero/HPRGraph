use crate::{EngineId, GraphAdjacency, GraphError, GraphNodeIteration, GraphStructuralInfo};
use ahash::AHashMap;
use crossbeam_channel::bounded;
use rayon::prelude::*;

use super::shared::node_partition;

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

        *count = count.checked_add(1).ok_or(GraphError::GenericError)?;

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
pub fn basic_kahn<G>(graph: &G, worker_count: usize) -> Result<Vec<EngineId>, GraphError>
where
    G: GraphNodeIteration + GraphAdjacency + GraphStructuralInfo + Sync,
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

    let nodes: Vec<EngineId> = graph.iter_node_ids().collect();

    if nodes.len() != node_count {
        return Err(GraphError::GenericError);
    }

    // ---------------------------------------------------------------------
    // 3. Initialize partitioned in-degree states
    // ---------------------------------------------------------------------

    let mut in_degrees: Vec<AHashMap<EngineId, usize>> =
        (0..worker_count).map(|_| AHashMap::new()).collect();

    // Every node must be registered, including isolated nodes.

    for &node_id in &nodes {
        let owner = node_partition(&node_id, worker_count);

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
        let (sender, receiver) = bounded::<DegreeBatch>(1);

        senders.push(sender);
        receivers.push(receiver);
    }

    // ---------------------------------------------------------------------
    // 5. Parallel construction of initial in-degrees
    // ---------------------------------------------------------------------

    let initial_updates: Result<Vec<Vec<EngineId>>, GraphError> = nodes
        .par_iter()
        .map(|node_id| {
            let mut destinations = Vec::new();

            let adjacency = graph.get_adjacency_view(node_id)?;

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

    let mut batches: Vec<DegreeBatch> = (0..worker_count).map(|_| DegreeBatch::new()).collect();

    for destinations in initial_updates {
        for destination in destinations {
            let owner = node_partition(&destination, worker_count);

            batches[owner].add(destination)?;
        }
    }

    // ---------------------------------------------------------------------
    // 7. Dispatch initial increments through Crossbeam
    // ---------------------------------------------------------------------

    for (partition_id, batch) in batches.into_iter().enumerate() {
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

    let initialization: Result<Vec<()>, GraphError> = in_degrees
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

    let mut frontier: Vec<EngineId> = in_degrees
        .iter()
        .flat_map(|local_degrees| {
            local_degrees.iter().filter_map(
                |(&node_id, &degree)| {
                    if degree == 0 { Some(node_id) } else { None }
                },
            )
        })
        .collect();

    // ---------------------------------------------------------------------
    // 10. Initialize topological ordering
    // ---------------------------------------------------------------------

    let mut ordering = Vec::with_capacity(node_count);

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

        let discovered: Result<Vec<Vec<EngineId>>, GraphError> = frontier
            .par_iter()
            .map(|node_id| {
                let mut destinations = Vec::new();

                let adjacency = graph.get_adjacency_view(node_id)?;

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

        let mut batches: Vec<DegreeBatch> = (0..worker_count).map(|_| DegreeBatch::new()).collect();

        for destinations in discovered {
            for destination in destinations {
                let owner = node_partition(&destination, worker_count);

                batches[owner].add(destination)?;
            }
        }

        // -----------------------------------------------------------------
        // 11.3 Dispatch decrement batches through Crossbeam
        // -----------------------------------------------------------------

        for (partition_id, batch) in batches.into_iter().enumerate() {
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

        let next_frontiers: Result<Vec<Vec<EngineId>>, GraphError> = in_degrees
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

        frontier = next_frontiers.into_iter().flatten().collect();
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
