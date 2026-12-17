use ahash::{AHashMap, AHashSet};
use crate::bloom::{
    Bloom,
    EnumLayers,
    XOR_BLOOM_FILTER_BITS,
    CONNECTION_BLOOM_FILTER_BITS,
    NODE_BLOOM_FILTER_BITS,
};
use uuid::Uuid;

use crate::{
    Adjacencies,
    Adjacency,
    Connection,
    Direction,
    Edge,
    EdgeData,
    EdgeDataById,
    Edges,
    EdgesByConnectionHash,
    EdgesById,
    EngineId,
    EngineToExternalId,
    ExternalToEngineId,
    GraphConfig,
    Multiplicity,
    NodeData,
    Nodes,
    NodesDataById,
    TemporalMode,

    Metadata, 
    Interface, 
    CoreGraph,
    GraphInfo, 
    Graph, 
};

use crate::core_graph::{
    EdgeRecord,
    NodeRecord,
    NodesById,
};

use crate::errors::{
    DuplicateLogicalEdge,
    EdgeBuildErrors,
    GraphError,
    InvalidEdgeEndpoint,
};

// =============================================================================
// Builder-only structures
// Builder represent the mutable graph form and utility to change the graph
// =============================================================================



#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphBuildState {
    Initialize,
    Setup,
    
    NodesBuilt,
    EdgesBuilt,
    TopologyFixed,
    MetricsCalculated,

    ReadyForUse, // Grafo costruito Ma non ancora passato da building ad output per grafo pronto
    Ready,
    Aborted,
}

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
        Self::with_id(
            edge,
            source_node_id,
            target_node_id,
            Uuid::new_v4(),
        )
    }

    fn with_id(
        edge: Edge,
        source_node_id: EngineId,
        target_node_id: EngineId,
        engine_id: EngineId,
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

    xor_connection_filter: Bloom,
    connection_hash_filter: Bloom,
    incoming_nodes_filter: Bloom,
    outgoing_nodes_filter: Bloom,
    incident_nodes_filter: Bloom,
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
        config: &GraphConfig,
    ) {
        // -------------------------------------------------------------------------
        // 1. External edge ID uniqueness
        // -------------------------------------------------------------------------

        if !self
            .seen_external_edge_ids
            .insert(edge.id.clone())
        {
            self.errors
                .duplicate_edge_ids
                .push(edge.id);

            return;
        }


        // -------------------------------------------------------------------------
        // 2. Resolve external node IDs
        // -------------------------------------------------------------------------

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


        // -------------------------------------------------------------------------
        // 3. Build canonical connection
        // -------------------------------------------------------------------------

        let connection = Connection::new(
            source_node_id,
            target_node_id,
        );

        let xor_signature =
            connection.xor_signature();


        // -------------------------------------------------------------------------
        // 4. Loop validation
        // -------------------------------------------------------------------------

        if !config.allow_loop && xor_signature == 0 {
            self.errors
                .forbidden_loop_edge_ids
                .push(edge.id);

            return;
        }


        // -------------------------------------------------------------------------
        // 5. TemporalMode validation
        // -------------------------------------------------------------------------

        match config.temporal {
            TemporalMode::Required => {
                if edge.timestamp.is_none() {
                    self.errors
                        .missing_timestamp_edge_ids
                        .push(edge.id);

                    return;
                }
            }

            TemporalMode::Optional => {
                // Both Some(timestamp) and None are valid.
            }

            TemporalMode::Disabled => {
                if edge.timestamp.is_some() {
                    self.errors
                        .forbidden_timestamp_edge_ids
                        .push(edge.id);

                    return;
                }
            }
        }


    // -------------------------------------------------------------------------
    // 6. Multiplicity validation and EngineId generation
    // -------------------------------------------------------------------------

    let primary_engine_id = config.edge_id(
        source_node_id,
        target_node_id,
        &connection,
    );

    if matches!(
        config.multiplicity,
        Multiplicity::Single
    ) {
        if let Some(conflicting_edge_id) = self
            .external_edge_ids_by_engine_id
            .get(&primary_engine_id)
        {
            self.errors
                .duplicate_logical_edges
                .push(
                    DuplicateLogicalEdge {
                        edge_id: edge.id,
                        conflicting_edge_id:
                            conflicting_edge_id.clone(),
                        from: edge.from,
                        to: edge.to,
                    },
                );

            return;
        }
    }


    // -------------------------------------------------------------------------
    // 7. Direction materialization
    // -------------------------------------------------------------------------

    match config.direction {
        Direction::Directed => {
            let artifact =
                EdgeBuildArtifact::with_id(
                    edge,
                    source_node_id,
                    target_node_id,
                    primary_engine_id,
                );

            self.insert(artifact);
        }

        Direction::Undirected => {
            let primary_artifact =
                EdgeBuildArtifact::with_id(
                    edge.clone(),
                    connection.lower_node_id,
                    connection.upper_node_id,
                    primary_engine_id,
                );

            if xor_signature == 0 {
                self.insert(primary_artifact);
                return;
            }

            let reverse_artifact =
                EdgeBuildArtifact::new(
                    edge,
                    connection.upper_node_id,
                    connection.lower_node_id,
                );

            self.insert(reverse_artifact);
            self.insert(primary_artifact);
        }
    }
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

        let mut xor_connection_filter = Bloom::new(
            XOR_BLOOM_FILTER_BITS,
            edge_count,
            EnumLayers::default(),
        );

        let mut connection_hash_filter = Bloom::new(
            CONNECTION_BLOOM_FILTER_BITS,
            edge_count,
            EnumLayers::default(),
        );

        let mut incoming_nodes_filter = Bloom::new(
            NODE_BLOOM_FILTER_BITS,
            incoming_node_ids.len(),
            EnumLayers::default(),
        );

        let mut outgoing_nodes_filter = Bloom::new(
            NODE_BLOOM_FILTER_BITS,
            outgoing_node_ids.len(),
            EnumLayers::default(),
        );

        let incident_node_count =
            incoming_node_ids
                .len()
                .saturating_add(
                    outgoing_node_ids.len(),
                );

        let mut incident_nodes_filter = Bloom::new(
            NODE_BLOOM_FILTER_BITS,
            incident_node_count,
            EnumLayers::default(),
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

/// Builds all graph components locally and commits them to its fields only after
/// a complete validation pass. UUIDs are deliberately retained as internal IDs
/// to keep ID stability across future persisted and partially materialized graphs.
#[derive(Debug)]
pub struct GraphBuilder {
    /// Current state of the graph construction process.
    ///
    /// Tracks the builder lifecycle from initialization to the point where
    /// all structures are ready to be materialized into the final graph.
    building_state: GraphBuildState,

    /// Business-level graph configuration used while translating the external
    /// representation into the internal directed multigraph representation.
    ///
    /// It controls:
    /// - directed vs undirected input semantics;
    /// - single-edge vs multiedge semantics;
    /// - temporal constraints;
    /// - self-loop allowance.
    configs: GraphConfig,


    // =========================================================================
    // Interface
    // =========================================================================

    /// Maps each external node identifier to the corresponding technical
    /// EngineId used internally by the graph engine.
    ///
    /// Final destination: Interface::node_external_to_engine.
    node_ids_by_external_id: Option<ExternalToEngineId>,

    /// Reverse node identifier mapping.
    ///
    /// Maps each internal EngineId back to the external node identifier
    /// exposed by the graph interface.
    ///
    /// Final destination: Interface::node_engine_to_external.
    external_node_ids_by_engine_id: Option<EngineToExternalId>,

    /// Maps each external edge identifier to its primary technical EngineId.
    ///
    /// For representations that materialize additional internal edges
    /// (for example an undirected edge represented by two directed edges),
    /// this mapping identifies the primary edge associated with the external
    /// edge.
    ///
    /// Final destination: Interface::edge_external_to_engine.
    edge_ids_by_external_id: Option<ExternalToEngineId>,

    /// Reverse edge identifier mapping.
    ///
    /// Maps internal edge EngineIds back to their external edge identifier.
    /// This also allows auxiliary internal edges materialized by the builder
    /// to be associated with the corresponding external edge.
    ///
    /// Final destination: Interface::edge_engine_to_external.
    external_edge_ids_by_engine_id: Option<EngineToExternalId>,


    // =========================================================================
    // Metadata
    // =========================================================================

    /// Optional descriptive data associated with nodes.
    ///
    /// Keyed by the node EngineId so metadata can be joined to computational
    /// results without requiring the core graph to carry business attributes.
    ///
    /// Currently contains NodeData such as:
    /// - optional node name;
    /// - optional free-form properties.
    ///
    /// Final destination: Metadata::nodes.
    node_data_by_id: Option<NodesDataById>,

    /// Optional descriptive data associated with edges.
    ///
    /// Keyed by the edge EngineId and intended to enrich graph outputs without
    /// participating directly in graph calculations.
    ///
    /// Currently contains EdgeData such as:
    /// - optional edge name;
    /// - optional free-form properties.
    ///
    /// Final destination: Metadata::edges.
    edge_data_by_id: Option<EdgeDataById>,


    // =========================================================================
    // Core graph
    // =========================================================================

    /// Internal computational edge records indexed by their EngineId.
    ///
    /// Contains the structural and computational information required by the
    /// engine, currently including:
    /// - source EngineId;
    /// - target EngineId;
    /// - optional weight;
    /// - optional timestamp.
    ///
    /// Final destination: CoreGraph.
    edges_by_id: Option<EdgesById>,

    nodes_by_id: Option<NodesById>,

    /// Traversal-oriented adjacency representation.
    ///
    /// For each node EngineId it stores incoming and outgoing neighboring
    /// EngineIds. Parallel edges do not duplicate neighbors here; exact edges
    /// are resolved through the connection index when required.
    ///
    /// Final destination: CoreGraph.
    adjacencies: Option<Adjacencies>,

    /// Maps a stable direction-independent connection hash to the internal
    /// EngineIds of the edges associated with that node pair.
    ///
    /// Used as a compact candidate index. Exact edge records remain the source
    /// of truth when direction or edge identity must be verified.
    ///
    /// Final destination: CoreGraph.
    edges_by_connection_hash: Option<EdgesByConnectionHash>,


    // =========================================================================
    // Core graph probabilistic indexes
    // =========================================================================

    /// Very cheap probabilistic screening filter based on the XOR signature
    /// of the EngineIds forming a connection.
    ///
    /// False positives are accepted; a positive result must be followed by an
    /// exact lookup when certainty is required.
    ///
    /// Final destination: CoreGraph.
    xor_connection_filter: Option<Bloom>,

    /// Probabilistic filter over stable connection hashes.
    ///
    /// Used to quickly reject node pairs for which no indexed connection is
    /// expected to exist before accessing the exact connection index.
    ///
    /// Final destination: CoreGraph.
    connection_hash_filter: Option<Bloom>,

    /// Probabilistic filter containing EngineIds of nodes having at least one
    /// incoming edge.
    ///
    /// Final destination: CoreGraph.
    incoming_nodes_filter: Option<Bloom>,

    /// Probabilistic filter containing EngineIds of nodes having at least one
    /// outgoing edge.
    ///
    /// Final destination: CoreGraph.
    outgoing_nodes_filter: Option<Bloom>,

    /// Probabilistic filter containing EngineIds of nodes incident to at least
    /// one edge, regardless of direction.
    ///
    /// Final destination: CoreGraph.
    incident_nodes_filter: Option<Bloom>,


    // =========================================================================
    // Graph information
    // =========================================================================

    /// Graph structural metrics calculated after topology finalization.
    /// Final destination: Graph::info.
    info: Option<GraphInfo>,
}

impl Default for GraphBuilder {
    fn default() -> Self {
        Self::new(Direction::default(),Multiplicity::default(),TemporalMode::default())
    }
}

impl std::fmt::Display for GraphBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GraphBuilder [state: {:?}]", self.building_state)
    }
}

impl GraphBuilder {
    pub fn new(direction:Direction,multiplicity:Multiplicity,temporal:TemporalMode) -> Self {
        let gcnf = GraphConfig::new(direction, multiplicity, temporal,true);

        Self {
            building_state: GraphBuildState::Initialize,
            configs: gcnf,
            node_ids_by_external_id: None,
            external_node_ids_by_engine_id: None,
            edge_ids_by_external_id: None,
            external_edge_ids_by_engine_id: None,
            node_data_by_id: None,
            edges_by_id: None,
            nodes_by_id: None,
            edge_data_by_id: None,
            adjacencies: None,
            edges_by_connection_hash: None,
            xor_connection_filter: None,
            connection_hash_filter: None,
            incoming_nodes_filter: None,
            outgoing_nodes_filter: None,
            incident_nodes_filter: None,
            info: None,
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

        let mut node_data_by_id =
            NodesDataById::with_capacity(node_count);

        let mut nodes_by_id =
            NodesById::with_capacity(node_count);

        for node in nodes {
            if node_ids_by_external_id.contains_key(&node.id) {
                duplicate_node_ids.push(node.id);
                continue;
            }

            let node_id = Uuid::new_v4();

            // Interface
            node_ids_by_external_id.insert(
                node.id.clone(),
                node_id,
            );

            external_node_ids_by_engine_id.insert(
                node_id,
                node.id,
            );

            // Metadata
            node_data_by_id.insert(
                node_id,
                NodeData {
                    name: node.name,
                    properties: node.properties,
                },
            );

            // CoreGraph
            nodes_by_id.insert(
                node_id,
                NodeRecord {
                    weight: node.weight,
                    capacity: node.capacity,
                    cost: node.cost,
                },
            );
        }

        if !duplicate_node_ids.is_empty() {
            return Err(
                GraphError::DuplicateNodeIds(duplicate_node_ids)
            );
        }

        // Commit only after successful validation.
        self.node_ids_by_external_id =
            Some(node_ids_by_external_id);

        self.external_node_ids_by_engine_id =
            Some(external_node_ids_by_engine_id);

        self.node_data_by_id =
            Some(node_data_by_id);

        self.nodes_by_id =
            Some(nodes_by_id);

        self.building_state =
            GraphBuildState::NodesBuilt;

        Ok(GraphBuildState::NodesBuilt)
    }

    pub fn initialize_edges(
        &mut self,
        edges: Edges,
    ) -> Result<GraphBuildState, GraphError> {
        let internal_edge_capacity = edges.len();

        let node_ids_by_external_id = self
            .node_ids_by_external_id
            .as_ref()
            .ok_or(GraphError::NodesNotInitialized)?;

        let mut artifacts = EdgeBuildArtifacts::new(
            node_ids_by_external_id,
            internal_edge_capacity,
        );

        for edge in edges {
            artifacts.process_edge(
                edge,
                &self.configs,
            );
        }

        let finalized = artifacts.finalize()?;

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

        self.building_state = GraphBuildState::TopologyFixed;

        Ok(GraphBuildState::TopologyFixed)
    }

    pub fn calculate_metrics(
        &mut self,
    ) -> Result<GraphBuildState, GraphError> {

        // if self.building_state != GraphBuildState::TopologyFixed {
        //     return Err(GraphError::InvalidBuildState);
        // }

        let nodes = self
            .node_ids_by_external_id
            .as_ref()
            .ok_or(GraphError::NodesNotInitialized)?;

        let edges = self
            .edges_by_id
            .as_ref()
            .ok_or(GraphError::EdgesNotInitialized)?;

        let node_count = nodes.len();
        let edge_count = edges.len();

        // =========================================================
        // Degree accumulation
        // =========================================================

        let mut in_degrees: AHashMap<EngineId, usize> =
            AHashMap::with_capacity(node_count);

        let mut out_degrees: AHashMap<EngineId, usize> =
            AHashMap::with_capacity(node_count);

        let mut self_loop_count = 0usize;

        for edge in edges.values() {

            *out_degrees.entry(edge.from).or_insert(0) += 1;
            *in_degrees.entry(edge.to).or_insert(0) += 1;

            if edge.from == edge.to {
                self_loop_count += 1;
            }
        }

        // =========================================================
        // Degree statistics
        // =========================================================

        let mut min_in_degree = usize::MAX;
        let mut max_in_degree = 0usize;

        let mut min_out_degree = usize::MAX;
        let mut max_out_degree = 0usize;

        let mut isolated_node_count = 0usize;

        for node_id in nodes.values() {

            let in_degree =
                *in_degrees.get(node_id).unwrap_or(&0);

            let out_degree =
                *out_degrees.get(node_id).unwrap_or(&0);

            min_in_degree = min_in_degree.min(in_degree);
            max_in_degree = max_in_degree.max(in_degree);

            min_out_degree = min_out_degree.min(out_degree);
            max_out_degree = max_out_degree.max(out_degree);

            if in_degree == 0 && out_degree == 0 {
                isolated_node_count += 1;
            }
        }

        if node_count == 0 {
            min_in_degree = 0;
            min_out_degree = 0;
        }

        // =========================================================
        // Average degrees
        // =========================================================

        let (avg_in_degree, avg_out_degree) =
            if node_count > 0 {

                let average =
                    edge_count as f64 / node_count as f64;

                (average, average)

            } else {
                (0.0, 0.0)
            };

        // =========================================================
        // Density
        // =========================================================

        let density = if node_count > 1 {

            edge_count as f64
                / ((node_count as f64)
                    * ((node_count - 1) as f64))

        } else {
            0.0
        };

        // =========================================================
        // GraphInfo
        // =========================================================

        self.info = Some(GraphInfo {

            node_count,
            edge_count,

            min_in_degree,
            max_in_degree,
            avg_in_degree,

            min_out_degree,
            max_out_degree,
            avg_out_degree,

            isolated_node_count,
            self_loop_count,

            density,

            has_cycles: None,
            is_dag: None,

            is_strongly_connected: None,
            strongly_connected_components_count: None,

            is_weakly_connected: None,
            weakly_connected_components_count: None,

            diameter: None,
        });

        self.building_state =
            GraphBuildState::ReadyForUse;

        Ok(GraphBuildState::ReadyForUse)
    }


}



impl GraphBuilder {

    // =========================================================================
    // Implementazioni per generare il grafo per il motore
    // =========================================================================

    fn build_interface(
        &mut self,
    ) -> Result<Interface, GraphError> {

        let interface = Interface {
            node_external_to_engine: self
                .node_ids_by_external_id
                .take()
                .ok_or(GraphError::NodesNotInitialized)?,

            node_engine_to_external: self
                .external_node_ids_by_engine_id
                .take()
                .ok_or(GraphError::NodesNotInitialized)?,

            edge_external_to_engine: self
                .edge_ids_by_external_id
                .take()
                .ok_or(GraphError::EdgesNotInitialized)?,

            edge_engine_to_external: self
                .external_edge_ids_by_engine_id
                .take()
                .ok_or(GraphError::EdgesNotInitialized)?,
        };

        Ok(interface)
    }


    fn build_metadata(
        &mut self,
    ) -> Result<Metadata, GraphError> {

        let metadata = Metadata {
            node_data_by_id: self
                .node_data_by_id
                .take()
                .ok_or(GraphError::NodesNotInitialized)?,

            edge_data_by_id: self
                .edge_data_by_id
                .take()
                .ok_or(GraphError::EdgesNotInitialized)?,
        };

        Ok(metadata)
    }


    fn build_core(
        &mut self,
    ) -> Result<CoreGraph, GraphError> {

        let core = CoreGraph {
            configs: self.configs.clone(),

            nodes_by_id: self
                .nodes_by_id
                .take()
                .ok_or(GraphError::NodesNotInitialized)?,

            edges_by_id: self
                .edges_by_id
                .take()
                .ok_or(GraphError::EdgesNotInitialized)?,

            adjacencies: self
                .adjacencies
                .take()
                .ok_or(GraphError::EdgesNotInitialized)?,

            edges_by_connection_hash: self
                .edges_by_connection_hash
                .take()
                .ok_or(GraphError::EdgesNotInitialized)?,

            xor_connection_filter: self
                .xor_connection_filter
                .take()
                .ok_or(GraphError::EdgesNotInitialized)?,

            connection_hash_filter: self
                .connection_hash_filter
                .take()
                .ok_or(GraphError::EdgesNotInitialized)?,

            incoming_nodes_filter: self
                .incoming_nodes_filter
                .take()
                .ok_or(GraphError::EdgesNotInitialized)?,

            outgoing_nodes_filter: self
                .outgoing_nodes_filter
                .take()
                .ok_or(GraphError::EdgesNotInitialized)?,

            incident_nodes_filter: self
                .incident_nodes_filter
                .take()
                .ok_or(GraphError::EdgesNotInitialized)?,
        };

        Ok(core)
    }

    fn build_info(
        &mut self,
    ) -> Result<GraphInfo, GraphError> {

        self.info
            .take()
            .ok_or(GraphError::InvalidBuildState)
    }


    pub fn build(
        mut self,
    ) -> Result<Graph, GraphError> {

        if self.building_state != GraphBuildState::ReadyForUse {
            return Err(GraphError::InvalidBuildState);
        }

        let interface = self.build_interface()?;
        let metadata = self.build_metadata()?;
        let core = self.build_core()?;
        let info = self.build_info()?;

        Ok(Graph {
            interface,
            metadata,
            core,
            info,
        })
    }
}
