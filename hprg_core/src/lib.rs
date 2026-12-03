use std::{fmt, fs::OpenOptions, hash::Hash, ops::Mul, str::pattern::SearchStep::Match};

use ahash::{AHashMap, AHashSet};
use fastbloom::BloomFilter;
use jiff::ZonedDateTime;
use serde_json::{Map, Value};
use uuid::{Uuid, timestamp};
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
pub struct InvalidEdgeEndpoint {
    pub edge_id: String,
    pub from: String,
    pub to: String,
    pub missing_from: bool,
    pub missing_to: bool,
}


#[derive(Debug, Clone, Default)]
pub struct EdgeBuildErrors {
    pub duplicate_edge_ids: Vec<String>,
    pub invalid_endpoints: Vec<InvalidEdgeEndpoint>,
    
    // pub missing_timestamp_edge_ids: Vec<String>,
    // pub forbidden_timestamp_edge_ids: Vec<String>,
    // pub loop_edge_ids: Vec<String>,
    // pub duplicate_connection_edge_ids: Vec<String>,
}


impl EdgeBuildErrors {
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.duplicate_edge_ids.is_empty()
            && self.invalid_endpoints.is_empty()
    }
}


#[derive(Debug, Clone)]
pub enum GraphError {
    DuplicateNodeIds(Vec<String>),
    EdgeBuildFailed(EdgeBuildErrors),

    NodesNotInitialized,
    NodeCreation,
    EdgeCreation,
    FindingEdge,
    FindingNode,
    FindingEdgeId,
    FindingNodeId,
    Loop,
    GenericError,
    TimeConstraint,
}


impl fmt::Display for GraphError {
    fn fmt(
        &self,
        formatter: &mut fmt::Formatter<'_>,
    ) -> fmt::Result {
        match self {
            Self::DuplicateNodeIds(ids) => {
                write!(
                    formatter,
                    "duplicate node IDs: {ids:?}"
                )
            }

            Self::EdgeBuildFailed(errors) => {
                write!(
                    formatter,
                    "edge build failed: {} duplicate edge IDs, \
                     {} edges with invalid endpoints",
                    errors.duplicate_edge_ids.len(),
                    errors.invalid_endpoints.len(),
                )
            }

            Self::NodesNotInitialized => {
                write!(
                    formatter,
                    "nodes must be initialized first"
                )
            }

            _ => {
                write!(
                    formatter,
                    "graph error: {self:?}"
                )
            }
        }
    }
}


impl std::error::Error for GraphError {}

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

    pub fn temporal_constraint(self,time_attribute:Option<ZonedDateTime>) -> Result<Option<ZonedDateTime>,GraphError> {
        match time_attribute {
            Some(tms) => {
                match self.temporal {
                    TemporalMode::Required | TemporalMode::Optional => Ok(Some(time_attribute)),
                    TemporalMode::Disabled => Err(GraphError::TimeConstraint),
                }
            },
            None => {
                match self.temporal {
                    TemporalMode::Disabled | TemporalMode::Optional => Ok(None),
                    TemporalMode::Required => Err(GraphError::TimeConstraint),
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

/// Internal representation produced by processing one valid external edge.
///
/// This structure owns all data moved from the external Edge. It exists only
/// between validation/resolution and insertion into the aggregate artifacts.
#[derive(Debug)]
struct EdgeBuildArtifact {
    external_id: String,
    engine_id: EngineId,

    record: EdgeRecord,
    data: EdgeData,

    connection_hash: u64,
    xor_signature: u128,
}


/// Final collection of edge-related structures produced by the edge build.
///
/// This structure no longer borrows the node ID map and can therefore be moved
/// into GraphBuilder after the complete build has passed validation.
#[derive(Debug)]
struct FinalizedEdgeBuild {
    edge_ids_by_external_id: ExternalToEngineId,
    external_edge_ids_by_engine_id: EngineToExternalId,

    edges_by_id: EdgesById,
    edge_data_by_id: EdgeDataById,

    adjacencies: Adjacencies,
    edges_by_connection_hash: EdgesByConnectionHash,

    xor_connection_filter: BloomFilter,
    connection_hash_filter: BloomFilter,
    incoming_nodes_filter: BloomFilter,
    outgoing_nodes_filter: BloomFilter,
    incident_nodes_filter: BloomFilter,
}


/// Temporary accumulator used while building all internal edge structures.
///
/// The external-to-engine node map is only borrowed. It is not cloned or
/// copied into this temporary structure.
#[derive(Debug)]
struct EdgeBuildArtifacts<'a> {
    node_ids_by_external_id: &'a ExternalToEngineId,

    errors: EdgeBuildErrors,
    seen_external_edge_ids: AHashSet<String>,

    edge_ids_by_external_id: ExternalToEngineId,
    external_edge_ids_by_engine_id: EngineToExternalId,

    edges_by_id: EdgesById,
    edge_data_by_id: EdgeDataById,

    adjacency_builders: AdjacencyBuilders,
    edges_by_connection_hash: EdgesByConnectionHash,

    xor_signatures: Vec<u128>,
    connection_hashes: Vec<u64>,
    incoming_node_ids: Vec<EngineId>,
    outgoing_node_ids: Vec<EngineId>,
}

impl<'a> EdgeBuildArtifacts<'a> {
    fn new(
        node_ids_by_external_id: &'a ExternalToEngineId,
        edge_count: usize,
    ) -> Self {
        Self {
            node_ids_by_external_id,

            errors: EdgeBuildErrors::default(),

            seen_external_edge_ids:
                AHashSet::with_capacity(edge_count),

            edge_ids_by_external_id:
                ExternalToEngineId::with_capacity(edge_count),

            external_edge_ids_by_engine_id:
                EngineToExternalId::with_capacity(edge_count),

            edges_by_id:
                EdgesById::with_capacity(edge_count),

            edge_data_by_id:
                EdgeDataById::with_capacity(edge_count),

            adjacency_builders:
                AdjacencyBuilders::with_capacity(
                    node_ids_by_external_id.len(),
                ),

            edges_by_connection_hash:
                EdgesByConnectionHash::with_capacity(edge_count),

            xor_signatures:
                Vec::with_capacity(edge_count),

            connection_hashes:
                Vec::with_capacity(edge_count),

            incoming_node_ids:
                Vec::with_capacity(edge_count),

            outgoing_node_ids:
                Vec::with_capacity(edge_count),
        }
    }


    /// Processes one external edge.
    ///
    /// Validation errors are accumulated instead of being immediately
    /// returned. A valid edge is consumed and inserted into the temporary
    /// aggregate structures.
    fn process_edge(
        &mut self,
        edge: Edge,
    ) {
        if !self
            .seen_external_edge_ids
            .insert(edge.id.clone())
        {
            self.errors
                .duplicate_edge_ids
                .push(edge.id);

            return;
        }

        let source_node_id = self
            .node_ids_by_external_id
            .get(&edge.from)
            .copied();

        let target_node_id = self
            .node_ids_by_external_id
            .get(&edge.to)
            .copied();

        let (
            Some(source_node_id),
            Some(target_node_id),
        ) = (
            source_node_id,
            target_node_id,
        )
        else {
            self.errors
                .invalid_endpoints
                .push(
                    InvalidEdgeEndpoint {
                        edge_id: edge.id,
                        from: edge.from,
                        to: edge.to,

                        missing_from:
                            source_node_id.is_none(),

                        missing_to:
                            target_node_id.is_none(),
                    },
                );

            return;
        };

        let artifact = EdgeBuildArtifact::new(
            edge,
            source_node_id,
            target_node_id,
        );

        self.insert(artifact);
    }


    /// Consumes one valid atomic artifact and updates every temporary index
    /// and lookup structure required by the internal graph representation.
    fn insert(
        &mut self,
        artifact: EdgeBuildArtifact,
    ) {
        let EdgeBuildArtifact {
            external_id,
            engine_id,
            record,
            data,
            connection_hash,
            xor_signature,
        } = artifact;

        let source_node_id = record.from;
        let target_node_id = record.to;

        self.edge_ids_by_external_id
            .insert(
                external_id.clone(),
                engine_id,
            );

        self.external_edge_ids_by_engine_id
            .insert(
                engine_id,
                external_id,
            );

        self.adjacency_builders
            .entry(source_node_id)
            .or_default()
            .add_outgoing_neighbor(
                target_node_id,
            );

        self.adjacency_builders
            .entry(target_node_id)
            .or_default()
            .add_incoming_neighbor(
                source_node_id,
            );

        self.edges_by_connection_hash
            .entry(connection_hash)
            .or_default()
            .push(engine_id);

        self.xor_signatures
            .push(xor_signature);

        self.connection_hashes
            .push(connection_hash);

        self.outgoing_node_ids
            .push(source_node_id);

        self.incoming_node_ids
            .push(target_node_id);

        self.edges_by_id
            .insert(
                engine_id,
                record,
            );

        self.edge_data_by_id
            .insert(
                engine_id,
                data,
            );
    }


    /// Validates the complete accumulated result, builds the probabilistic
    /// indexes and converts temporary adjacency hash sets into vectors.
    ///
    /// No partial result is returned when at least one edge validation error
    /// has been collected.
    fn finalize(
        self,
    ) -> Result<FinalizedEdgeBuild, GraphError> {
        if !self.errors.is_empty() {
            return Err(
                GraphError::EdgeBuildFailed(
                    self.errors,
                ),
            );
        }

        let Self {
            node_ids_by_external_id: _,
            errors: _,
            seen_external_edge_ids: _,

            edge_ids_by_external_id,
            external_edge_ids_by_engine_id,

            edges_by_id,
            edge_data_by_id,

            adjacency_builders,
            edges_by_connection_hash,

            xor_signatures,
            connection_hashes,
            incoming_node_ids,
            outgoing_node_ids,
        } = self;

        let edge_count = edges_by_id.len();

        let mut xor_connection_filter =
            BloomFilter::with_num_bits(
                XOR_BLOOM_FILTER_BITS,
            )
            .expected_items(edge_count);

        let mut connection_hash_filter =
            BloomFilter::with_num_bits(
                CONNECTION_BLOOM_FILTER_BITS,
            )
            .expected_items(edge_count);

        let mut incoming_nodes_filter =
            BloomFilter::with_num_bits(
                NODE_BLOOM_FILTER_BITS,
            )
            .expected_items(
                incoming_node_ids.len(),
            );

        let mut outgoing_nodes_filter =
            BloomFilter::with_num_bits(
                NODE_BLOOM_FILTER_BITS,
            )
            .expected_items(
                outgoing_node_ids.len(),
            );

        let incident_node_count =
            incoming_node_ids
                .len()
                .saturating_add(
                    outgoing_node_ids.len(),
                );

        let mut incident_nodes_filter =
            BloomFilter::with_num_bits(
                NODE_BLOOM_FILTER_BITS,
            )
            .expected_items(
                incident_node_count,
            );

        xor_connection_filter.insert_all(
            xor_signatures.iter(),
        );

        connection_hash_filter.insert_all(
            connection_hashes.iter(),
        );

        incoming_nodes_filter.insert_all(
            incoming_node_ids.iter(),
        );

        outgoing_nodes_filter.insert_all(
            outgoing_node_ids.iter(),
        );

        incident_nodes_filter.insert_all(
            incoming_node_ids
                .iter()
                .chain(
                    outgoing_node_ids.iter(),
                ),
        );

        let adjacencies = adjacency_builders
            .into_iter()
            .map(
                |(
                    node_id,
                    adjacency_builder,
                )| {
                    (
                        node_id,
                        adjacency_builder
                            .into_adjacency(),
                    )
                },
            )
            .collect();

        Ok(
            FinalizedEdgeBuild {
                edge_ids_by_external_id,
                external_edge_ids_by_engine_id,

                edges_by_id,
                edge_data_by_id,

                adjacencies,
                edges_by_connection_hash,

                xor_connection_filter,
                connection_hash_filter,
                incoming_nodes_filter,
                outgoing_nodes_filter,
                incident_nodes_filter,
            },
        )
    }
}

impl EdgeBuildArtifact {
    /// Consumes a valid external edge and creates its atomic internal build
    /// representation.
    ///
    /// Endpoint existence must already have been validated and resolved by
    /// EdgeBuildArtifacts.
    fn new(
        edge: Edge,
        source_node_id: EngineId,
        target_node_id: EngineId,
    ) -> Self {
        let Edge {
            id,
            from: _,
            to: _,
            name,
            weight,
            timestamp,
            properties,
        } = edge;

        let engine_id = Uuid::new_v4();

        let connection =
            Connection::new(source_node_id, target_node_id);

        Self {
            external_id: id,
            engine_id,

            record: EdgeRecord {
                from: source_node_id,
                to: target_node_id,
                weight,
                timestamp,
            },

            data: EdgeData {
                name,
                properties,
            },

            connection_hash: connection.stable_hash(),
            xor_signature: connection.xor_signature(),
        }
    }
}

impl EdgeBuildArtifact {
    /// Consumes a valid external edge and creates its atomic internal build
    /// representation.
    ///
    /// Endpoint existence must already have been validated and resolved by
    /// EdgeBuildArtifacts.
    fn new(
        edge: Edge,
        source_node_id: EngineId,
        target_node_id: EngineId,
    ) -> Self {
        let Edge {
            id,
            from: _,
            to: _,
            name,
            weight,
            timestamp,
            properties,
        } = edge;

        let engine_id = Uuid::new_v4();

        let connection =
            Connection::new(source_node_id, target_node_id);

        Self {
            external_id: id,
            engine_id,

            record: EdgeRecord {
                from: source_node_id,
                to: target_node_id,
                weight,
                timestamp,
            },

            data: EdgeData {
                name,
                properties,
            },

            connection_hash: connection.stable_hash(),
            xor_signature: connection.xor_signature(),
        }
    }
}


/// Builds all graph components locally and commits them to its fields only after
/// a complete validation pass. UUIDs are deliberately retained as internal IDs
/// to keep ID stability across future persisted and partially materialized graphs.
#[derive(Debug)]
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

    // pub fn initialize_edges(
    //     &mut self,
    //     edges: Edges,
    // ) -> Result<GraphBuildState, GraphError> {
    //     let edge_count = edges.len();
    //     let node_ids_by_external_id = self
    //         .node_ids_by_external_id
    //         .as_ref()
    //         .ok_or(GraphError::NodesNotInitialized)?;

    //     let mut duplicate_edge_ids = Vec::new();
    //     let mut invalid_endpoint_edge_ids = Vec::new();

    //     let mut edge_ids_by_external_id =
    //         ExternalToEngineId::with_capacity(edge_count);
    //     let mut external_edge_ids_by_engine_id =
    //         EngineToExternalId::with_capacity(edge_count);
    //     let mut adjacency_builders = AdjacencyBuilders::with_capacity(node_ids_by_external_id.len());
    //     let mut edges_by_id = EdgesById::with_capacity(edge_count);
    //     let mut edge_data_by_id = EdgeDataById::with_capacity(edge_count);
    //     let mut edges_by_connection_hash =
    //         EdgesByConnectionHash::with_capacity(edge_count);

    //     // Temporary vectors are retained for this first implementation because
    //     // Bloom-filter sizing/configuration is still provisional. Once filter
    //     // configuration is passed into the builder, filters can be populated in
    //     // the most memory-efficient stage.
    //     let mut xor_signatures = Vec::with_capacity(edge_count);
    //     let mut connection_hashes = Vec::with_capacity(edge_count);
    //     let mut incoming_node_ids = Vec::with_capacity(edge_count);
    //     let mut outgoing_node_ids = Vec::with_capacity(edge_count);

    //     // Logical checks
    //         //direction:Direction,
    //     let multiplicity_checks:Option<Vec<u64>> = match self.configs.multiplicity {
    //         Multiplicity::Multi => None,
    //         Multiplicity::Single=> Some(Vec::with_capacity(capacity)) 
    //     };
        
    //         multiplicity:Multiplicity,
    //         temporal:TemporalMode,

    //     for edge in edges {
    //         if edge_ids_by_external_id.contains_key(&edge.id) {
    //             duplicate_edge_ids.push(edge.id);
    //             continue;
    //         }

    //         let Some(&source_node_id) = node_ids_by_external_id.get(&edge.from) else {
    //             invalid_endpoint_edge_ids.push(edge.id);
    //             continue;
    //         };
    //         let Some(&target_node_id) = node_ids_by_external_id.get(&edge.to) else {
    //             invalid_endpoint_edge_ids.push(edge.id);
    //             continue;
    //         };

    //         let edge_id = Uuid::new_v4();
    //         let connection = Connection::new(source_node_id, target_node_id);
    //         let xor_signature = connection.xor_signature();
    //         let connection_hash = connection.stable_hash();

    //         edge_ids_by_external_id.insert(edge.id.clone(), edge_id);
    //         external_edge_ids_by_engine_id.insert(edge_id, edge.id);

    //         edges_by_id.insert(
    //             edge_id,
    //             EdgeRecord {
    //                 from: source_node_id,
    //                 to: target_node_id,
    //                 weight: edge.weight,
    //                 timestamp: edge.timestamp,
    //             },
    //         );
    //         edge_data_by_id.insert(
    //             edge_id,
    //             EdgeData {
    //                 name: edge.name,
    //                 properties: edge.properties,
    //             },
    //         );

    //         // The adjacency catalogues neighboring nodes only. AHashSet prevents
    //         // parallel edges from producing duplicate neighbors.
    //         adjacency_builders
    //             .entry(source_node_id)
    //             .or_default()
    //             .add_outgoing_neighbor(target_node_id);
    //         adjacency_builders
    //             .entry(target_node_id)
    //             .or_default()
    //             .add_incoming_neighbor(source_node_id);

    //         // Multiple logical edges can share the same direction-independent
    //         // connection hash. The exact edge records retain the direction.
    //         edges_by_connection_hash
    //             .entry(connection_hash)
    //             .or_default()
    //             .push(edge_id);

    //         xor_signatures.push(xor_signature);
    //         connection_hashes.push(connection_hash);

    //         // For source -> target, source has outgoing connectivity and target
    //         // has incoming connectivity.
    //         outgoing_node_ids.push(source_node_id);
    //         incoming_node_ids.push(target_node_id);
    //     }

    //     if !duplicate_edge_ids.is_empty() {
    //         return Err(GraphError::DuplicateEdgeIds(duplicate_edge_ids));
    //     }
    //     if !invalid_endpoint_edge_ids.is_empty() {
    //         return Err(GraphError::InvalidEdgeEndpoints(
    //             invalid_endpoint_edge_ids,
    //         ));
    //     }

    //     // TODO: replace fixed bit counts with values provided by GraphBuilder
    //     // configuration, ideally derived from expected cardinality and the
    //     // requested false-positive rate.
    //     let mut xor_connection_filter =
    //         BloomFilter::with_num_bits(XOR_BLOOM_FILTER_BITS).expected_items(edge_count);
    //     let mut connection_hash_filter =
    //         BloomFilter::with_num_bits(CONNECTION_BLOOM_FILTER_BITS).expected_items(edge_count);
    //     let mut incoming_nodes_filter =
    //         BloomFilter::with_num_bits(NODE_BLOOM_FILTER_BITS).expected_items(edge_count);
    //     let mut outgoing_nodes_filter =
    //         BloomFilter::with_num_bits(NODE_BLOOM_FILTER_BITS).expected_items(edge_count);
    //     let mut incident_nodes_filter =
    //         BloomFilter::with_num_bits(NODE_BLOOM_FILTER_BITS).expected_items(edge_count);

    //     xor_connection_filter.insert_all(xor_signatures.iter());
    //     connection_hash_filter.insert_all(connection_hashes.iter());
    //     incoming_nodes_filter.insert_all(incoming_node_ids.iter());
    //     outgoing_nodes_filter.insert_all(outgoing_node_ids.iter());
    //     incident_nodes_filter.insert_all(
    //         incoming_node_ids.iter().chain(outgoing_node_ids.iter()),
    //     );

    //     let adjacencies = adjacency_builders
    //         .into_iter()
    //         .map(|(node_id, adjacency_builder)| {
    //             (node_id, adjacency_builder.into_adjacency())
    //         })
    //         .collect();

    //     // Commit all edge-related components together after validation.
    //     self.edge_ids_by_external_id = Some(edge_ids_by_external_id);
    //     self.external_edge_ids_by_engine_id = Some(external_edge_ids_by_engine_id);
    //     self.edges_by_id = Some(edges_by_id);
    //     self.edge_data_by_id = Some(edge_data_by_id);
    //     self.adjacencies = Some(adjacencies);
    //     self.edges_by_connection_hash = Some(edges_by_connection_hash);
    //     self.xor_connection_filter = Some(xor_connection_filter);
    //     self.connection_hash_filter = Some(connection_hash_filter);
    //     self.incoming_nodes_filter = Some(incoming_nodes_filter);
    //     self.outgoing_nodes_filter = Some(outgoing_nodes_filter);
    //     self.incident_nodes_filter = Some(incident_nodes_filter);

    //     Ok(GraphBuildState::EdgesBuilt)
    // }

    pub fn initialize_edges(
        &mut self,
        edges: Edges,
    ) -> Result<GraphBuildState, GraphError> {

        let edge_count = edges.len();

        // Nodes must already exist because EdgeBuildArtifacts only borrows
        // the external-to-engine node ID mapping.
        let node_ids_by_external_id = self
            .node_ids_by_external_id
            .as_ref()
            .ok_or(GraphError::NodesNotInitialized)?;

        // Temporary accumulator for the complete edge build.
        let mut artifacts = EdgeBuildArtifacts::new(
            node_ids_by_external_id,
            edge_count,
        );

        // Each external Edge is consumed.
        // Validation errors are collected internally instead of stopping
        // the build at the first invalid edge.
        for edge in edges {
            artifacts.process_edge(edge);
        }

        // Finalization fails if any validation error was collected.
        // Otherwise it materializes adjacencies and Bloom filters and
        // returns all completed edge structures.
        let finalized = artifacts.finalize()?;

        // Commit only after the complete build has succeeded.
        self.edge_ids_by_external_id =
            Some(finalized.edge_ids_by_external_id);

        self.external_edge_ids_by_engine_id =
            Some(finalized.external_edge_ids_by_engine_id);

        self.edges_by_id =
            Some(finalized.edges_by_id);

        self.edge_data_by_id =
            Some(finalized.edge_data_by_id);

        self.adjacencies =
            Some(finalized.adjacencies);

        self.edges_by_connection_hash =
            Some(finalized.edges_by_connection_hash);

        self.xor_connection_filter =
            Some(finalized.xor_connection_filter);

        self.connection_hash_filter =
            Some(finalized.connection_hash_filter);

        self.incoming_nodes_filter =
            Some(finalized.incoming_nodes_filter);

        self.outgoing_nodes_filter =
            Some(finalized.outgoing_nodes_filter);

        self.incident_nodes_filter =
            Some(finalized.incident_nodes_filter);

        self.building_state = GraphBuildState::EdgesBuilt;

        Ok(GraphBuildState::EdgesBuilt)
    }

}








fn find_duplicates<T: Eq + Hash>(slice: &[T]) -> Vec<&T> { // genierico ma per ora lo uso solo sugli u64 dell' hash
    let mut seen = AHashMap::with_capacity(slice.len());
    let mut duplicates = Vec::new();

    for item in slice {
        match seen.get_mut(item) {
            // 1. First time seeing this item
            None => {
                seen.insert(item, false);
            }
            // 2. Second time seeing it: record it and mark as added
            Some(already_recorded) if !*already_recorded => {
                *already_recorded = true;
                duplicates.push(item);
            }
            // 3. Third+ time seeing it: do nothing
            Some(_) => {}
        }
    }

    duplicates
}
