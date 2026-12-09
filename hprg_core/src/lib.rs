use std::hash::Hash;

use ahash::AHashMap;
use jiff::ZonedDateTime;
use serde_json::{Map, Value};
use uuid::Uuid;
use xxhash_rust::xxh3::{xxh3_64, xxh3_128};

mod errors;
mod builder;

pub use errors::{
    DuplicateLogicalEdge,
    EdgeBuildErrors,
    GraphError,
    InvalidEdgeEndpoint,
};

pub use builder::{
    GraphBuilder,
    GraphBuildState,
};

use fastbloom::BloomFilter;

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

pub type Properties = Map<String, Value>;
pub type EngineId = Uuid;

pub type LinkList = Vec<Link>;
pub type ConnectionList = Vec<Connection>;


#[inline]
fn deterministic_uuid(
    first_node_id: EngineId,
    second_node_id: EngineId,
) -> Uuid {
    let mut bytes = [0_u8; 32];

    bytes[..16]
        .copy_from_slice(first_node_id.as_bytes());

    bytes[16..]
        .copy_from_slice(second_node_id.as_bytes());

    let hash = xxh3_128(&bytes);

    Uuid::from_bytes(hash.to_be_bytes())
}

// =============================================================================
// External structures
// =============================================================================

#[derive(Debug,Clone)]
pub struct Node {
    pub id: String,
    pub name: Option<String> ,
    //pub weight: Option<f64> ,
    //pub capacity: Option<f64>,
    //pub cost: Option<f64>, //costs or penalties
    pub properties: Option<Properties>,
}


#[derive(Debug, Clone)]
pub struct Edge {
    pub id: String,
    pub from: String,
    pub to: String,
    pub name: Option<String>,
    pub weight: Option<f64>,
    pub timestamp: Option<ZonedDateTime>,
    pub properties: Option<Properties>,
}

pub type Nodes = Vec<Node>;
pub type Edges = Vec<Edge>;

#[derive(Debug, Clone, Default)]
pub enum Direction {
    #[default]
    Directed,
    Undirected,
}

#[derive(Debug, Clone, Default)]
pub enum Multiplicity {
    Single,
    #[default]
    Multi,
}

#[derive(Debug, Clone, Default)]
pub enum TemporalMode {
    Required,
    #[default]
    Optional,
    Disabled,
}

#[derive(Debug, Clone, Default)]
pub struct GraphConfig {
    direction:Direction,
    multiplicity:Multiplicity,
    temporal:TemporalMode,
    allow_loop:bool,
}

impl GraphConfig {
    pub fn new(direction:Direction,multiplicity:Multiplicity,temporal:TemporalMode,allow_loop:bool) -> GraphConfig {
        GraphConfig { direction, multiplicity, temporal,allow_loop }
    }

    pub fn default() -> GraphConfig {
        GraphConfig { direction: Direction::default(), multiplicity: Multiplicity::default(), temporal: TemporalMode::default(),allow_loop:true }
    }

    #[inline]
    fn edge_id(
        &self,
        from: EngineId,
        to: EngineId,
        connection: &Connection,
    ) -> EngineId {
        match self.multiplicity {
            Multiplicity::Multi => {
                Uuid::new_v4()
            }

            Multiplicity::Single => {
                match self.direction {
                    Direction::Directed => {
                        deterministic_uuid(from, to)
                    }

                    Direction::Undirected => {
                        connection.deterministic_uuid()
                    }
                }
            }
        }
    }

    #[inline]
    fn timestamp_is_valid(
        &self,
        timestamp: Option<&ZonedDateTime>,
    ) -> bool {
        match self.temporal {
            TemporalMode::Required => {
                timestamp.is_some()
            }

            TemporalMode::Optional => true,

            TemporalMode::Disabled => {
                timestamp.is_none()
            }
        }
    }
}


// =============================================================================
// Internal structures
// =============================================================================

pub type ExternalToEngineId = AHashMap<String, EngineId>;
pub type EngineToExternalId = AHashMap<EngineId, String>;

#[derive(Debug, Clone)]
pub struct IdInterface {
    pub external_to_engine: ExternalToEngineId,
    pub engine_to_external: EngineToExternalId,
}

pub type NodesById = AHashMap<EngineId, NodeData>;
pub type EdgesById = AHashMap<EngineId, EdgeRecord>;
pub type EdgeDataById = AHashMap<EngineId, EdgeData>;
pub type Adjacencies = AHashMap<EngineId, Adjacency>;
pub type EdgesByConnectionHash = AHashMap<u64, Vec<EngineId>>;

#[derive(Debug, Clone)]
pub struct NodeData {
    pub name: Option<String>,
    pub properties: Option<Properties>,
}

#[derive(Debug, Clone)]
pub struct EdgeRecord {
    pub from: EngineId,
    pub to: EngineId,
    pub weight: Option<f64>,
    pub timestamp: Option<ZonedDateTime>,
}

impl EdgeRecord {
    pub fn new(from: EngineId, to: EngineId, weight: Option<f64>, timestamp: Option<ZonedDateTime>) ->Self {
        EdgeRecord { from, to, weight, timestamp }
    }

    // fn new_cnfcompliant(from: EngineId, to: EngineId, weight: Option<f64>, timestamp: Option<ZonedDateTime>,gconf:GraphConfig) -> Result<Vec<Self>,GraphError> {
    //     let sanitized_timestamp = gconf.temporal_constraint(timestamp)?;
    //     let edgeout = vec![EdgeRecord { 
    //         from, 
    //         to, 
    //         weight, 
    //         sanitized_timestamp
    //     }];

    //     Ok(edgeout)
    // }
}

#[derive(Debug, Clone)]
pub struct EdgeData {
    pub name: Option<String>,
    pub properties: Option<Properties>,
}

/// Neighbor-only adjacency optimized for traversal.
///
/// Parallel edges between the same pair of nodes do not duplicate the neighbor:
/// their IDs are catalogued in `EdgesByConnectionHash` instead.
#[derive(Debug, Clone)]
pub struct Adjacency {
    pub incoming_neighbors: Vec<EngineId>,
    pub outgoing_neighbors: Vec<EngineId>,
}

impl Adjacency {
    pub fn get_incoming_neighbors(&self) -> Vec<EngineId> {
        &self.incoming_neighbors
    }
    pub fn get_outgoing_neighbors(&self) -> Vec<EngineId> {
        &self.outgoing_neighbors
    }
}

/// Read-only view of a node and its adjacency.
///
/// Borrows the node identifier and neighbor collections from the CoreGraph.
/// No node IDs or adjacency vectors are cloned or allocated.
#[derive(Debug, Clone, Copy)]
pub struct AdjacencyView<'a> {
    pub node_id: &'a EngineId,
    pub incoming_neighbors: &'a [EngineId],
    pub outgoing_neighbors: &'a [EngineId],
}

impl<'a> AdjacencyView<'a> {


}

impl<'a> AdjacencyView<'a> {

    /// Creates a read-only adjacency view without copying graph data.
    #[inline]
    pub fn new(
        node_id: &'a EngineId,
        adjacency: &'a Adjacency,
    ) -> Self {
        Self {
            node_id,
            incoming_neighbors: adjacency.get_incoming_neighbors(),
            outgoing_neighbors: adjacency.get_outgoing_neighbors(),
        }
    }


    // =========================================================================
    // Incoming iterators
    // =========================================================================

    /// Lazily iterates over connections associated with incoming neighbors.
    ///
    /// Connections are direction-independent, but only incoming adjacency
    /// is traversed.
    ///
    /// No intermediate collections are allocated.
    #[inline]
    pub fn iter_incoming_connections(
        &self,
    ) -> impl Iterator<Item = Connection> + '_ {
        self.incoming_neighbors
            .iter()
            .map(move |neighbor| {
                Connection::new(
                    *self.node_id,
                    *neighbor,
                )
            })
    }


    /// Lazily iterates over links directed toward the current node.
    ///
    /// Each incoming neighbor produces Link(neighbor, node).
    ///
    /// No intermediate collections are allocated.
    #[inline]
    pub fn iter_incoming_links(
        &self,
    ) -> impl Iterator<Item = Link> + '_ {
        self.incoming_neighbors
            .iter()
            .map(move |neighbor| {
                Link::new(
                    *neighbor,
                    *self.node_id,
                )
            })
    }


    // =========================================================================
    // Outgoing iterators
    // =========================================================================

    /// Lazily iterates over connections associated with outgoing neighbors.
    ///
    /// Connections are direction-independent, but only outgoing adjacency
    /// is traversed.
    ///
    /// No intermediate collections are allocated.
    #[inline]
    pub fn iter_outgoing_connections(
        &self,
    ) -> impl Iterator<Item = Connection> + '_ {
        self.outgoing_neighbors
            .iter()
            .map(move |neighbor| {
                Connection::new(
                    *self.node_id,
                    *neighbor,
                )
            })
    }


    /// Lazily iterates over links directed away from the current node.
    ///
    /// Each outgoing neighbor produces Link(node, neighbor).
    ///
    /// No intermediate collections are allocated.
    #[inline]
    pub fn iter_outgoing_links(
        &self,
    ) -> impl Iterator<Item = Link> + '_ {
        self.outgoing_neighbors
            .iter()
            .map(move |neighbor| {
                Link::new(
                    *self.node_id,
                    *neighbor,
                )
            })
    }


    // =========================================================================
    // Directional materialization
    // =========================================================================

    /// Materializes incoming connections into a ConnectionList.
    #[inline]
    pub fn to_incoming_connections(&self) -> ConnectionList {
        self.iter_incoming_connections().collect()
    }


    /// Materializes outgoing connections into a ConnectionList.
    #[inline]
    pub fn to_outgoing_connections(&self) -> ConnectionList {
        self.iter_outgoing_connections().collect()
    }


    /// Materializes incoming links into a LinkList.
    #[inline]
    pub fn to_incoming_links(&self) -> LinkList {
        self.iter_incoming_links().collect()
    }


    /// Materializes outgoing links into a LinkList.
    #[inline]
    pub fn to_outgoing_links(&self) -> LinkList {
        self.iter_outgoing_links().collect()
    }


    // =========================================================================
    // Complete directional views
    // =========================================================================

    /// Materializes incoming and outgoing connections separately.
    ///
    /// The two directional collections are preserved without merging
    /// or deduplicating connections across them.
    #[inline]
    pub fn to_connections(&self) -> ConnectionView {
        ConnectionView {
            incoming: self.to_incoming_connections(),
            outgoing: self.to_outgoing_connections(),
        }
    }


    /// Materializes incoming and outgoing links separately.
    ///
    /// The two directional collections are preserved without merging
    /// or deduplicating links across them.
    #[inline]
    pub fn to_links(&self) -> LinkView {
        LinkView {
            incoming: self.to_incoming_links(),
            outgoing: self.to_outgoing_links(),
        }
    }
}


#[derive(Debug, Clone)]
pub struct LinkView {
    pub incoming: LinkList,
    pub outgoing: LinkList,
}

#[derive(Debug, Clone)]
pub struct ConnectionView {
    pub incoming: ConnectionList,
    pub outgoing: ConnectionList,
}




/// Direction-independent node pair used for fast connection screening.
///
/// Ordering the UUIDs intentionally removes direction. This structure answers
/// only whether there may be a connection between two nodes. Exact direction
/// and matching edges are checked afterwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Connection {
    pub lower_node_id: EngineId,
    pub upper_node_id: EngineId,
}

impl Connection {
    #[inline]
    pub fn new(first_node_id: EngineId, second_node_id: EngineId) -> Self {
        if first_node_id <= second_node_id {
            Self {
                lower_node_id: first_node_id,
                upper_node_id: second_node_id,
            }
        } else {
            Self {
                lower_node_id: second_node_id,
                upper_node_id: first_node_id,
            }
        }
    }

    /// Very cheap, deliberately imprecise first-level screening value.
    ///
    /// A value of zero immediately identifies a self-loop candidate. Collisions
    /// are acceptable because the XOR value is used only in a Bloom filter and
    /// never as proof that a connection exists.
    #[inline]
    pub fn xor_signature(&self) -> u128 {
        self.lower_node_id.as_u128() ^ self.upper_node_id.as_u128()
    }

    /// Stable compact hash used to index the candidate edge list.
    ///
    /// The hash is direction-independent because the UUIDs were canonicalized
    /// in `Connection::new`. A match is only a candidate and must be verified
    /// against the referenced edges when an exact answer is required.
    #[inline]
    pub fn stable_hash(&self) -> u64 {
        let mut bytes = [0_u8; 32];
        bytes[..16].copy_from_slice(self.lower_node_id.as_bytes());
        bytes[16..].copy_from_slice(self.upper_node_id.as_bytes());
        xxh3_64(&bytes)
    }

    #[inline]
    pub fn deterministic_uuid(&self) -> Uuid {
        deterministic_uuid(
            self.lower_node_id,
            self.upper_node_id,
        )
    }

    #[inline]
    pub fn is_loop(&self) -> bool {
        self.xor_signature() == 0
    }
}








/// Direction-dependent node pair used for connection lookup and screening.
///
/// Unlike Connection, Link preserves the original direction of its endpoints.
///
/// Both EngineIds are owned values, allowing Link to be used independently
/// of the lifetime of the structures from which the IDs were obtained.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Link {
    pub from_node_id: EngineId,
    pub to_node_id: EngineId,
}


impl Link {

    /// Creates a directed link between two internal node IDs.
    ///
    /// The original endpoint order is preserved without canonicalization.
    /// EngineId implements Copy, so no heap allocation is required.
    #[inline]
    pub fn new(
        from: EngineId,
        to: EngineId,
    ) -> Self {
        Self {
            from_node_id: from,
            to_node_id: to,
        }
    }

    pub fn get_from(&self)-> &EngineId {
        &self.from_node_id
    }

    pub fn get_to(&self)-> &EngineId {
        &self.to_node_id
    }


    /// Computes a direction-independent XOR signature of the endpoints.
    ///
    /// The signature is used for probabilistic connection screening.
    /// Since XOR is commutative, reversing the link produces the same value.
    ///
    /// A zero signature identifies a self-loop.
    #[inline]
    pub fn xor_signature(&self) -> u128 {
        self.from_node_id.as_u128()
            ^ self.to_node_id.as_u128()
    }


    /// Computes a stable, direction-independent hash of the node pair.
    ///
    /// The endpoints are temporarily ordered before hashing, producing
    /// the same result as Connection::stable_hash().
    ///
    /// This allows a directed Link to access the shared connection index
    /// without constructing a separate Connection instance.
    ///
    /// The original direction remains available through from_node_id
    /// and to_node_id for subsequent exact edge verification.
    ///
    /// Hash collisions are possible and must not be treated as proof
    /// that a matching connection exists.
    #[inline]
    pub fn stable_hash(&self) -> u64 {
        let mut bytes = [0_u8; 32];

        if self.from_node_id <= self.to_node_id {
            bytes[..16]
                .copy_from_slice(self.from_node_id.as_bytes());

            bytes[16..]
                .copy_from_slice(self.to_node_id.as_bytes());
        } else {
            bytes[..16]
                .copy_from_slice(self.to_node_id.as_bytes());

            bytes[16..]
                .copy_from_slice(self.from_node_id.as_bytes());
        }

        xxh3_64(&bytes)
    }


    /// Returns true if both endpoints identify the same node.
    ///
    /// A self-loop is detected when the XOR signature equals zero.
    /// This check is exact and independent of link direction.
    #[inline]
    pub fn is_loop(&self) -> bool {
        self.xor_signature() == 0
    }
}

    

#[derive(Debug, Clone)]
pub struct Interface {
    pub node_external_to_engine: ExternalToEngineId,
    pub node_engine_to_external: EngineToExternalId,

    pub edge_external_to_engine: ExternalToEngineId,
    pub edge_engine_to_external: EngineToExternalId,
}

impl Interface {
    #[inline]
    pub fn get_node_engine_id(
        &self,
        external_id: &str,
    ) -> Result<&EngineId, GraphError> {
        self.node_external_to_engine
            .get(external_id)
            .ok_or(GraphError::EngineIdNotFound)
    }


    #[inline]
    pub fn get_node_external_id(
        &self,
        engine_id: &EngineId,
    ) -> Result<&str, GraphError> {
        self.node_engine_to_external
            .get(engine_id)
            .map(String::as_str)
            .ok_or(GraphError::ExternalIdNotFound)
    }


    #[inline]
    pub fn get_edge_engine_id(
        &self,
        external_id: &str,
    ) -> Result<&EngineId, GraphError> {
        self.edge_external_to_engine
            .get(external_id)
            .ok_or(GraphError::EngineIdNotFound)
    }


    #[inline]
    pub fn get_edge_external_id(
        &self,
        engine_id: &EngineId,
    ) -> Result<&str, GraphError> {
        self.edge_engine_to_external
            .get(engine_id)
            .map(String::as_str)
            .ok_or(GraphError::ExternalIdNotFound)
    }

    /// Resolves two external node IDs into a canonical internal Connection.
    ///
    /// The resulting Connection is direction-independent and does not
    /// imply that an edge actually exists between the nodes.
    #[inline]
    pub fn resolve_connection(
        &self,
        first_node: &str,
        second_node: &str,
    ) -> Result<Connection, GraphError> {
        let first_node_id = self.get_node_engine_id(first_node)?;
        let second_node_id = self.get_node_engine_id(second_node)?;

        Ok(Connection::new(
            *first_node_id,
            *second_node_id,
        ))
    }

    /// Resolves two external node IDs into a directed internal Link.
    ///
    /// Unlike Connection, Link preserves the original endpoint order:
    /// from identifies the source node and to identifies the target node.
    ///
    /// The resulting Link does not imply that an edge actually exists.
    #[inline]
    pub fn resolve_link(
        &self,
        from: &str,
        to: &str,
    ) -> Result<Link, GraphError> {
        let from_node_id = self.get_node_engine_id(from)?;
        let to_node_id = self.get_node_engine_id(to)?;

        Ok(Link::new(
            *from_node_id,
            *to_node_id,
        ))
    }    


}


#[derive(Debug, Clone)]
pub struct Metadata {
    pub nodes_by_id: NodesById,
    pub edge_data_by_id: EdgeDataById,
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
    /// Returns the adjacency associated with a node.
    ///
    /// The incident-node Bloom filter is used first as a fast negative check.
    #[inline]
    pub fn get_adjacency(
        &self,
        node_id: &EngineId,
    ) -> Option<&Adjacency> {
        if !self.possible_neighbours(node_id) {
            return None;
        }

        self.adjacencies.get(node_id)
    }

    /// Returns a read-only adjacency view for the requested node.
    ///
    /// The returned view borrows its data from the graph and the supplied
    /// node identifier. No adjacency data is copied.
    #[inline]
    pub fn get_adjacency_view<'a>(
        &'a self,
        node_id: &'a EngineId,
    ) -> Option<AdjacencyView<'a>> {
        let adjacency = self.get_adjacency(node_id)?;

        Some(AdjacencyView::new(
            node_id,
            adjacency,
        ))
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



#[derive(Debug)]
pub struct Graph {
    pub interface: Interface,
    pub metadata: Metadata,
    pub core: CoreGraph,
}


