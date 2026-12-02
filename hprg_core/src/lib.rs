use std::{fmt, ops::Mul};

use ahash::{AHashMap, AHashSet};
use fastbloom::BloomFilter;
use jiff::ZonedDateTime;
use serde_json::{Map, Value};
use uuid::Uuid;
use xxhash_rust::xxh3::xxh3_64;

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

#[derive(Debug, Clone)]
pub enum GraphError {
    DuplicateNodeIds(Vec<String>),
    DuplicateEdgeIds(Vec<String>),
    InvalidEdgeEndpoints(Vec<String>),
    NodesNotInitialized,
    NodeCreation,
    EdgeCreation,
    FindingEdge,
    FindingNode,
    FindingEdgeId,
    FindingNodeId,
    Loop,
    GenericError,
}

impl fmt::Display for GraphError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateNodeIds(ids) => write!(formatter, "duplicate node IDs: {ids:?}"),
            Self::DuplicateEdgeIds(ids) => write!(formatter, "duplicate edge IDs: {ids:?}"),
            Self::InvalidEdgeEndpoints(ids) => {
                write!(formatter, "edges referring to unknown nodes: {ids:?}")
            }
            Self::NodesNotInitialized => write!(formatter, "nodes must be initialized first"),
            _ => write!(formatter, "graph error: {self:?}"),
        }
    }
}

impl std::error::Error for GraphError {}

#[derive(Debug, Clone)]
pub enum GraphBuildState {
    Initilize,
    Setup,
    Ready,
    NodesBuilt,
    EdgesBuilt,
    ReadyForUse,
    Aborted,
}

// =============================================================================
// External structures
// =============================================================================

type Properties = Map<String, Value>;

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
}

impl GraphConfig {
    pub fn new(direction:Direction,multiplicity:Multiplicity,temporal:TemporalMode) -> GraphConfig {
        GraphConfig { direction, multiplicity, temporal }
    }

    pub fn default() -> GraphConfig {
        GraphConfig { direction: Direction::default(), multiplicity: Multiplicity::default(), temporal: TemporalMode::default() }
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
}


// =============================================================================
// Builder-only structures
// =============================================================================

pub type AdjacencyBuilders = AHashMap<EngineId, AdjacencyBuilder>;

/// Mutable and uniqueness-preserving representation used only while building.
/// It is converted to contiguous vectors before traversal.
#[derive(Debug, Default)]
pub struct AdjacencyBuilder {
    incoming_neighbors: AHashSet<EngineId>,
    outgoing_neighbors: AHashSet<EngineId>,
}

impl AdjacencyBuilder {
    #[inline]
    pub fn add_incoming_neighbor(&mut self, source_node_id: EngineId) -> bool {
        self.incoming_neighbors.insert(source_node_id)
    }

    #[inline]
    pub fn add_outgoing_neighbor(&mut self, target_node_id: EngineId) -> bool {
        self.outgoing_neighbors.insert(target_node_id)
    }

    /// Consumes the builder because its hash sets are no longer needed after
    /// materialization. The resulting vectors are compact and fast to iterate.
    pub fn into_adjacency(self) -> Adjacency {
        Adjacency {
            incoming_neighbors: self.incoming_neighbors.into_iter().collect(),
            outgoing_neighbors: self.outgoing_neighbors.into_iter().collect(),
        }
    }
}

/// Builds all graph components locally and commits them to its fields only after
/// a complete validation pass. UUIDs are deliberately retained as internal IDs
/// to keep ID stability across future persisted and partially materialized graphs.
pub struct GraphBuilder {
    building_state: GraphBuildState,
    configs:GraphConfig,

    node_ids_by_external_id: Option<ExternalToEngineId>,
    external_node_ids_by_engine_id: Option<EngineToExternalId>,
    edge_ids_by_external_id: Option<ExternalToEngineId>,
    external_edge_ids_by_engine_id: Option<EngineToExternalId>,

    nodes_by_id: Option<NodesById>,
    edges_by_id: Option<EdgesById>,
    edge_data_by_id: Option<EdgeDataById>,
    adjacencies: Option<Adjacencies>,
    edges_by_connection_hash: Option<EdgesByConnectionHash>,

    // Probabilistic screening layers. False positives are accepted; every
    // positive result that requires certainty is followed by an exact lookup.
    xor_connection_filter: Option<BloomFilter>,
    connection_hash_filter: Option<BloomFilter>,
    incoming_nodes_filter: Option<BloomFilter>,
    outgoing_nodes_filter: Option<BloomFilter>,
    incident_nodes_filter: Option<BloomFilter>,
}

impl Default for GraphBuilder {
    fn default() -> Self {
        Self::new(Direction::default(),Multiplicity::default(),TemporalMode::default())
    }
}

impl GraphBuilder {
    pub fn new(direction:Direction,multiplicity:Multiplicity,temporal:TemporalMode) -> Self {
        let gcnf = GraphConfig::new(direction, multiplicity, temporal);

        Self {
            building_state: GraphBuildState::Initilize,
            configs: gcnf,
            node_ids_by_external_id: None,
            external_node_ids_by_engine_id: None,
            edge_ids_by_external_id: None,
            external_edge_ids_by_engine_id: None,
            nodes_by_id: None,
            edges_by_id: None,
            edge_data_by_id: None,
            adjacencies: None,
            edges_by_connection_hash: None,
            xor_connection_filter: None,
            connection_hash_filter: None,
            incoming_nodes_filter: None,
            outgoing_nodes_filter: None,
            incident_nodes_filter: None,
        }
    }

    pub fn initialize_nodes(
        &mut self,
        nodes: Nodes,
    ) -> Result<GraphBuildState, GraphError> {
        let node_count = nodes.len();
        let mut duplicate_node_ids = Vec::new();

        let mut node_ids_by_external_id =
            ExternalToEngineId::with_capacity(node_count);
        let mut external_node_ids_by_engine_id =
            EngineToExternalId::with_capacity(node_count);
        let mut nodes_by_id = NodesById::with_capacity(node_count);

        for node in nodes {
            // Check before generating and inserting the UUID so a duplicate does
            // not create temporary records that will necessarily be discarded.
            if node_ids_by_external_id.contains_key(&node.id) {
                duplicate_node_ids.push(node.id);
                continue;
            }

            let node_id = Uuid::new_v4();
            node_ids_by_external_id.insert(node.id.clone(), node_id);
            external_node_ids_by_engine_id.insert(node_id, node.id);
            nodes_by_id.insert(
                node_id,
                NodeData {
                    name: node.name,
                    properties: node.properties,
                },
            );
        }

        if !duplicate_node_ids.is_empty() {
            return Err(GraphError::DuplicateNodeIds(duplicate_node_ids));
        }

        // Commit only after the complete input set has passed validation.
        self.node_ids_by_external_id = Some(node_ids_by_external_id);
        self.external_node_ids_by_engine_id = Some(external_node_ids_by_engine_id);
        self.nodes_by_id = Some(nodes_by_id);

        Ok(GraphBuildState::NodesBuilt)
    }

    pub fn initialize_edges(
        &mut self,
        edges: Edges,
    ) -> Result<GraphBuildState, GraphError> {
        let edge_count = edges.len();
        let node_ids_by_external_id = self
            .node_ids_by_external_id
            .as_ref()
            .ok_or(GraphError::NodesNotInitialized)?;

        let mut duplicate_edge_ids = Vec::new();
        let mut invalid_endpoint_edge_ids = Vec::new();

        let mut edge_ids_by_external_id =
            ExternalToEngineId::with_capacity(edge_count);
        let mut external_edge_ids_by_engine_id =
            EngineToExternalId::with_capacity(edge_count);
        let mut adjacency_builders = AdjacencyBuilders::with_capacity(node_ids_by_external_id.len());
        let mut edges_by_id = EdgesById::with_capacity(edge_count);
        let mut edge_data_by_id = EdgeDataById::with_capacity(edge_count);
        let mut edges_by_connection_hash =
            EdgesByConnectionHash::with_capacity(edge_count);

        // Temporary vectors are retained for this first implementation because
        // Bloom-filter sizing/configuration is still provisional. Once filter
        // configuration is passed into the builder, filters can be populated in
        // the most memory-efficient stage.
        let mut xor_signatures = Vec::with_capacity(edge_count);
        let mut connection_hashes = Vec::with_capacity(edge_count);
        let mut incoming_node_ids = Vec::with_capacity(edge_count);
        let mut outgoing_node_ids = Vec::with_capacity(edge_count);

        for edge in edges {
            if edge_ids_by_external_id.contains_key(&edge.id) {
                duplicate_edge_ids.push(edge.id);
                continue;
            }

            let Some(&source_node_id) = node_ids_by_external_id.get(&edge.from) else {
                invalid_endpoint_edge_ids.push(edge.id);
                continue;
            };
            let Some(&target_node_id) = node_ids_by_external_id.get(&edge.to) else {
                invalid_endpoint_edge_ids.push(edge.id);
                continue;
            };

            let edge_id = Uuid::new_v4();
            let connection = Connection::new(source_node_id, target_node_id);
            let xor_signature = connection.xor_signature();
            let connection_hash = connection.stable_hash();

            edge_ids_by_external_id.insert(edge.id.clone(), edge_id);
            external_edge_ids_by_engine_id.insert(edge_id, edge.id);

            edges_by_id.insert(
                edge_id,
                EdgeRecord {
                    from: source_node_id,
                    to: target_node_id,
                    weight: edge.weight,
                    timestamp: edge.timestamp,
                },
            );
            edge_data_by_id.insert(
                edge_id,
                EdgeData {
                    name: edge.name,
                    properties: edge.properties,
                },
            );

            // The adjacency catalogues neighboring nodes only. AHashSet prevents
            // parallel edges from producing duplicate neighbors.
            adjacency_builders
                .entry(source_node_id)
                .or_default()
                .add_outgoing_neighbor(target_node_id);
            adjacency_builders
                .entry(target_node_id)
                .or_default()
                .add_incoming_neighbor(source_node_id);

            // Multiple logical edges can share the same direction-independent
            // connection hash. The exact edge records retain the direction.
            edges_by_connection_hash
                .entry(connection_hash)
                .or_default()
                .push(edge_id);

            xor_signatures.push(xor_signature);
            connection_hashes.push(connection_hash);

            // For source -> target, source has outgoing connectivity and target
            // has incoming connectivity.
            outgoing_node_ids.push(source_node_id);
            incoming_node_ids.push(target_node_id);
        }

        if !duplicate_edge_ids.is_empty() {
            return Err(GraphError::DuplicateEdgeIds(duplicate_edge_ids));
        }
        if !invalid_endpoint_edge_ids.is_empty() {
            return Err(GraphError::InvalidEdgeEndpoints(
                invalid_endpoint_edge_ids,
            ));
        }

        // TODO: replace fixed bit counts with values provided by GraphBuilder
        // configuration, ideally derived from expected cardinality and the
        // requested false-positive rate.
        let mut xor_connection_filter =
            BloomFilter::with_num_bits(XOR_BLOOM_FILTER_BITS).expected_items(edge_count);
        let mut connection_hash_filter =
            BloomFilter::with_num_bits(CONNECTION_BLOOM_FILTER_BITS).expected_items(edge_count);
        let mut incoming_nodes_filter =
            BloomFilter::with_num_bits(NODE_BLOOM_FILTER_BITS).expected_items(edge_count);
        let mut outgoing_nodes_filter =
            BloomFilter::with_num_bits(NODE_BLOOM_FILTER_BITS).expected_items(edge_count);
        let mut incident_nodes_filter =
            BloomFilter::with_num_bits(NODE_BLOOM_FILTER_BITS).expected_items(edge_count);

        xor_connection_filter.insert_all(xor_signatures.iter());
        connection_hash_filter.insert_all(connection_hashes.iter());
        incoming_nodes_filter.insert_all(incoming_node_ids.iter());
        outgoing_nodes_filter.insert_all(outgoing_node_ids.iter());
        incident_nodes_filter.insert_all(
            incoming_node_ids.iter().chain(outgoing_node_ids.iter()),
        );

        let adjacencies = adjacency_builders
            .into_iter()
            .map(|(node_id, adjacency_builder)| {
                (node_id, adjacency_builder.into_adjacency())
            })
            .collect();

        // Commit all edge-related components together after validation.
        self.edge_ids_by_external_id = Some(edge_ids_by_external_id);
        self.external_edge_ids_by_engine_id = Some(external_edge_ids_by_engine_id);
        self.edges_by_id = Some(edges_by_id);
        self.edge_data_by_id = Some(edge_data_by_id);
        self.adjacencies = Some(adjacencies);
        self.edges_by_connection_hash = Some(edges_by_connection_hash);
        self.xor_connection_filter = Some(xor_connection_filter);
        self.connection_hash_filter = Some(connection_hash_filter);
        self.incoming_nodes_filter = Some(incoming_nodes_filter);
        self.outgoing_nodes_filter = Some(outgoing_nodes_filter);
        self.incident_nodes_filter = Some(incident_nodes_filter);

        Ok(GraphBuildState::EdgesBuilt)
    }
}
