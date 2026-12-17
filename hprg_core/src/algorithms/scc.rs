use crate::{EngineId, GraphAdjacency, GraphError, GraphNodeIteration, GraphStructuralInfo};
use ahash::{AHashMap, AHashSet};
use rayon::prelude::*;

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
