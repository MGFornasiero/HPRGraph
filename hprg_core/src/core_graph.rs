use ahash::AHashMap;
use fastbloom::BloomFilter;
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
pub type EdgesByConnectionHash = AHashMap<u64, Vec<EngineId>>;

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

#[derive(Debug)] // valutare altri derive in itinere
pub struct CoreGraph {
    pub configs: GraphConfig,

    pub edges_by_id: EdgesById,
    pub adjacencies: Adjacencies,
    pub edges_by_connection_hash: EdgesByConnectionHash,

    pub xor_connection_filter: BloomFilter,
    pub connection_hash_filter: BloomFilter,

    pub incoming_nodes_filter: BloomFilter,
    pub outgoing_nodes_filter: BloomFilter,
    pub incident_nodes_filter: BloomFilter,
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

}
