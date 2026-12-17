use ahash::AHashMap;
//use fastbloom::BloomFilter;
use crate::bloom::Bloom;
use jiff::ZonedDateTime;

use crate::{
    EngineId,
    GraphConfig,
    Adjacencies,
    Adjacency,
    AdjacencyView,
    Connection,
    Link,
    GraphError,
};


pub type EdgesById = AHashMap<EngineId, EdgeRecord>;
pub type NodesById = AHashMap<EngineId, NodeRecord>;
pub type EdgesByConnectionHash = AHashMap<u64, Vec<EngineId>>;

#[derive(Debug, Clone)]
pub struct NodeRecord {
    pub weight: Option<f64>,
    pub capacity: Option<f64>,
    pub cost: Option<f64>,
}

impl NodeRecord {
    #[inline]
    pub fn new(
        weight: Option<f64>,
        capacity: Option<f64>,
        cost: Option<f64>,
    ) -> Self {
        Self {
            weight,
            capacity,
            cost,
        }
    }
}

/// Internal computational representation of a directed edge.
///
/// Stores the source and target EngineIds together with optional
/// computational attributes.
///
/// Descriptive attributes such as name and properties are stored
/// separately in Metadata.
#[derive(Debug, Clone)]
pub struct EdgeRecord {
    pub from: EngineId,
    pub to: EngineId,
    pub weight: Option<f64>,
    pub timestamp: Option<ZonedDateTime>,
}

impl EdgeRecord {
    #[inline]
    pub fn new(
        from: EngineId,
        to: EngineId,
        weight: Option<f64>,
        timestamp: Option<ZonedDateTime>,
    ) -> Self {
        Self {
            from,
            to,
            weight,
            timestamp,
        }
    }
}

/// Read-only view of an internal directed edge.
///
/// The EngineId is copied, while the EdgeRecord is borrowed
/// directly from CoreGraph.
///
/// No EdgeRecord data is cloned or allocated.
#[derive(Debug, Clone, Copy)]
pub struct EdgeView<'a> {
    pub edge_id: EngineId,
    pub record: &'a EdgeRecord,
}

#[derive(Debug, Clone, Copy)]
pub struct NodeView<'a> {
    pub node_id: EngineId,
    pub record: &'a NodeRecord,
}

#[derive(Debug)] // valutare altri derive in itinere
pub struct CoreGraph {
    pub configs: GraphConfig,

    pub edges_by_id: EdgesById,
    pub nodes_by_id: NodesById,

    pub adjacencies: Adjacencies,
    pub edges_by_connection_hash: EdgesByConnectionHash,

    pub xor_connection_filter: Bloom,
    pub connection_hash_filter: Bloom,

    pub incoming_nodes_filter: Bloom,
    pub outgoing_nodes_filter: Bloom,
    pub incident_nodes_filter: Bloom,

}

impl CoreGraph {
    /// Returns a read-only adjacency view for the requested node.
    ///
    /// - Ok(Some(view)): adjacency data is available.
    /// - Ok(None): no adjacency is stored for the node.
    /// - Err(error): adjacency retrieval failed.
    ///
    /// Node existence is not verified by this method.
    #[inline]
    pub fn get_adjacency_view<'a>(
        &'a self,
        node_id: &'a EngineId,
    ) -> Result<Option<AdjacencyView<'a>>, GraphError> {
        let adjacency = match self.get_adjacency(node_id) {
            Some(adjacency) => adjacency,
            None => return Ok(None),
        };

        Ok(Some(AdjacencyView::new(
            node_id,
            adjacency,
        )))
    }

    /// Returns the adjacency associated with a node, if available.
    ///
    /// Uses the incident-node Bloom filter for fast negative screening.
    /// A positive Bloom result is verified against the adjacency map.
    ///
    /// None indicates that no adjacency is stored for the node.
    #[inline]
    fn get_adjacency(
        &self,
        node_id: &EngineId,
    ) -> Option<&Adjacency> {
        if !self.possible_neighbours(node_id) {
            return None;
        }

        self.adjacencies.get(node_id)
    }


    /// Returns whether the node may have at least one incoming or outgoing
    /// neighbour.
    ///
    /// False means definitely no neighbours.
    /// True means possibly, due to Bloom-filter false positives.
    #[inline]
    pub fn possible_neighbours(
        &self,
        node_id: &EngineId,
    ) -> bool {
        self.incident_nodes_filter.contains(node_id)
    }


    /// Returns whether the node may have at least one incoming neighbour.
    ///
    /// False means definitely no incoming neighbours.
    /// True means possibly, due to Bloom-filter false positives.
    #[inline]
    pub fn possible_incoming_neighbours(
        &self,
        node_id: &EngineId,
    ) -> bool {
        self.incoming_nodes_filter.contains(node_id)
    }


    /// Returns whether the node may have at least one outgoing neighbour.
    ///
    /// False means definitely no outgoing neighbours.
    /// True means possibly, due to Bloom-filter false positives.
    #[inline]
    pub fn possible_outgoing_neighbours(
        &self,
        node_id: &EngineId,
    ) -> bool {
        self.outgoing_nodes_filter.contains(node_id)
    }


    pub fn possible_connection(&self,connection: Connection) -> bool {
        self.connection_hash_filter.contains(&connection.stable_hash())
    }

    /// Screening optimized for sparse graphs.
    ///
    /// Checks node connectivity before computing the connection hash.
    #[inline]
    fn possible_link_sparsegraph(&self, link: &Link) -> bool {
        self.possible_incoming_neighbours(&link.to_node_id)
            && self.possible_outgoing_neighbours(&link.from_node_id)
            && self.connection_hash_filter.contains(&link.stable_hash())
    }


    /// Screening optimized for highly connected graphs.
    ///
    /// Checks the connection hash first, avoiding node-level Bloom lookups
    /// when the node pair is not connected.
    #[inline]
    fn possible_link_connectedgraph(&self, link: &Link) -> bool {
        self.connection_hash_filter.contains(&link.stable_hash())
            && self.possible_incoming_neighbours(&link.to_node_id)
            && self.possible_outgoing_neighbours(&link.from_node_id)
    }

    pub fn possible_link(&self,link: &Link) -> bool { //per ora solo alias di possible link per i grafi connessi
        self.possible_link_connectedgraph(link)
    }


    // =========================================================================
    // Direct edge lookup
    // =========================================================================

    /// Returns an internal edge by its EngineId.
    ///
    /// The EdgeView borrows the EdgeRecord directly from CoreGraph.
    ///
    /// Returns FindingEdgeId when the requested edge does not exist.
    #[inline]
    pub fn get_edge(
        &self,
        edge_id: &EngineId,
    ) -> Result<EdgeView<'_>, GraphError> {
        let record = self
            .edges_by_id
            .get(edge_id)
            .ok_or(GraphError::FindingEdgeId)?;

        Ok(EdgeView {
            edge_id: *edge_id,
            record,
        })
    }

    #[inline]
    pub fn get_node(
        &self,
        node_id: &EngineId,
    ) -> Result<NodeView<'_>, GraphError> {
        let record = self
            .nodes_by_id
            .get(node_id)
            .ok_or(GraphError::FindingNodeId)?;

        Ok(NodeView {
            node_id: *node_id,
            record,
        })
    }


    // =========================================================================
    // Exact link lookup without Bloom screening
    // =========================================================================

    /// Iterates over candidate edges matching a directed Link.
    ///
    /// Bloom screening is intentionally skipped.
    ///
    /// The Link is passed by value to avoid borrowing temporary objects.
    ///
    /// Every candidate is verified against its EdgeRecord.
    /// Missing edge records produce FindingEdgeId rather than being
    /// silently discarded.
    ///
    /// Parallel edges are preserved.
    /// No intermediate collections are allocated.
    #[inline]
    fn iter_link_edges_unchecked(
        &self,
        link: Link,
    ) -> impl Iterator<Item = Result<EdgeView<'_>, GraphError>> + '_ {
        let connection_hash = link.stable_hash();

        let from = link.from_node_id;
        let to = link.to_node_id;

        self.edges_by_connection_hash
            .get(&connection_hash)
            .into_iter()
            .flat_map(|edge_ids| edge_ids.iter())
            .filter_map(move |edge_id| {
                match self.get_edge(edge_id) {
                    Ok(edge) => {
                        if edge.record.from == from
                            && edge.record.to == to
                        {
                            Some(Ok(edge))
                        } else {
                            None
                        }
                    }

                    Err(error) => Some(Err(error)),
                }
            })
    }


    // =========================================================================
    // Exact connection lookup without Bloom screening
    // =========================================================================
    /// Iterates over candidate edges matching an unordered Connection.
    ///
    /// Both directions are accepted.
    ///
    /// Missing edge records produce FindingEdgeId.
    /// Hash collisions are rejected through exact endpoint verification.
    ///
    /// Parallel edges are preserved.
    #[inline]
    fn iter_connection_edges_unchecked(
        &self,
        connection: &Connection,
    ) -> impl Iterator<Item = Result<EdgeView<'_>, GraphError>> + '_ {
        let connection_hash = connection.stable_hash();

        let lower = connection.lower_node_id;
        let upper = connection.upper_node_id;

        self.edges_by_connection_hash
            .get(&connection_hash)
            .into_iter()
            .flat_map(|edge_ids| edge_ids.iter())
            .filter_map(move |edge_id| {
                match self.get_edge(edge_id) {
                    Ok(edge) => {
                        let matches =
                            (edge.record.from == lower
                                && edge.record.to == upper)
                            ||
                            (edge.record.from == upper
                                && edge.record.to == lower);

                        if matches {
                            Some(Ok(edge))
                        } else {
                            None
                        }
                    }

                    Err(error) => Some(Err(error)),
                }
            })
    }


    // =========================================================================
    // Arbitrary link lookup with Bloom screening
    // =========================================================================

    /// Retrieves all edges matching a directed Link.
    ///
    /// Uses Bloom screening before accessing the exact connection index.
    ///
    /// Returns:
    /// - Ok(edges): matching edges, possibly empty;
    /// - Err(error): an indexed edge could not be retrieved.
    pub fn get_link_edges(
        &self,
        link: &Link,
    ) -> Result<Vec<EdgeView<'_>>, GraphError> {
        if !self.possible_link(link) {
            return Ok(Vec::new());
        }

        self.iter_link_edges_unchecked(*link)
            .collect::<Result<Vec<_>, GraphError>>()
    }


    // =========================================================================
    // Arbitrary connection lookup with Bloom screening
    // =========================================================================

    /// Retrieves all edges associated with a direction-independent Connection.
    ///
    /// Both directions and parallel edges are included.
    ///
    /// Returns:
    /// - Ok(edges): matching edges, possibly empty;
    /// - Err(error): an indexed edge could not be retrieved.
    pub fn get_connection_edges(
        &self,
        connection: &Connection,
    ) -> Result<Vec<EdgeView<'_>>, GraphError> {
        if !self.possible_connection(*connection) {
            return Ok(Vec::new());
        }

        self.iter_connection_edges_unchecked(connection)
            .collect::<Result<Vec<_>, GraphError>>()
    }


    // =========================================================================
    // Outgoing edge traversal
    // =========================================================================

    /// Lazily iterates over outgoing edges of a node.
    ///
    /// Uses known adjacency data without Bloom screening.
    ///
    /// An existing node without outgoing edges produces an empty iterator.
    /// Missing indexed edge records produce FindingEdgeId.
    ///
    /// Node existence must be validated by the graph-level API.
    pub fn iter_outgoing_edges(
        &self,
        node_id: &EngineId,
    ) -> Result<
        impl Iterator<Item = Result<EdgeView<'_>, GraphError>> + '_,
        GraphError,
    > {
        let from = *node_id;

        let edges = self.adjacencies
            .get(node_id)
            .into_iter()
            .flat_map(|adjacency| {
                adjacency.outgoing_neighbors.iter()
            })
            .flat_map(move |neighbor| {
                let link = Link::new(from, *neighbor);

                self.iter_link_edges_unchecked(link)
            });

        Ok(edges)
    }


    // =========================================================================
    // Incoming edge traversal
    // =========================================================================

    /// Lazily iterates over incoming edges of a node.
    ///
    /// Uses known adjacency data without Bloom screening.
    ///
    /// An existing node without incoming edges produces an empty iterator.
    /// Missing indexed edge records produce FindingEdgeId.
    ///
    /// Node existence must be validated by the graph-level API.
    pub fn iter_incoming_edges(
        &self,
        node_id: &EngineId,
    ) -> Result<
        impl Iterator<Item = Result<EdgeView<'_>, GraphError>> + '_,
        GraphError,
    > {
        let to = *node_id;

        let edges = self.adjacencies
            .get(node_id)
            .into_iter()
            .flat_map(|adjacency| {
                adjacency.incoming_neighbors.iter()
            })
            .flat_map(move |neighbor| {
                let link = Link::new(*neighbor, to);

                self.iter_link_edges_unchecked(link)
            });

        Ok(edges)
    }

}




