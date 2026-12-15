use std::fmt;
use crate::algorithms::RelaxationBatch;


impl std::error::Error for GraphError {}

#[derive(Debug, Clone)]
pub struct InvalidEdgeEndpoint {
    pub edge_id: String,
    pub from: String,
    pub to: String,
    pub missing_from: bool,
    pub missing_to: bool,
}

#[derive(Debug, Clone)]
pub struct DuplicateLogicalEdge {
    pub edge_id: String,
    pub conflicting_edge_id: String,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone)]
pub struct InvalidEdgeTimestamp { // Ancora da implementare come errore in builder
    pub edge_id: String,
    pub violation: TemporalViolation,
}

#[derive(Debug, Clone, Copy)]
pub enum TemporalViolation { // Ancora da implementare come errore in builder
    RequiredTimestampMissing,
    TimestampNotAllowed,
}

#[derive(Debug, Clone)]
pub struct ForbiddenLoop { // Ancora da implementare come errore in builder
    pub edge_id: String,
    pub node_id: String,
}

#[derive(Debug, Clone, Default)]
pub struct EdgeBuildErrors {
    pub duplicate_edge_ids: Vec<String>,
    pub invalid_endpoints: Vec<InvalidEdgeEndpoint>,
    pub forbidden_loop_edge_ids: Vec<String>,
    pub missing_timestamp_edge_ids: Vec<String>,
    pub forbidden_timestamp_edge_ids: Vec<String>,
    pub duplicate_logical_edges: Vec<DuplicateLogicalEdge>,
}

impl EdgeBuildErrors {
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.duplicate_edge_ids.is_empty()
            && self.invalid_endpoints.is_empty()
            && self.forbidden_loop_edge_ids.is_empty()
            && self.missing_timestamp_edge_ids.is_empty()
            && self.forbidden_timestamp_edge_ids.is_empty()
            && self.duplicate_logical_edges.is_empty()
    }
}

#[derive(Debug, Clone)]
pub enum GraphError {
    DuplicateNodeIds(Vec<String>),
    EdgeBuildFailed(EdgeBuildErrors),

    NodesNotInitialized,
    EdgesNotInitialized,
    NodeCreation,
    EdgeCreation,
    FindingEdge,
    FindingNode,
    FindingEdgeId,
    FindingNodeId,
    Loop,
    GenericError,
    TimeConstraint,

    NegativeCycle,
    CycleDetected,

    UserIdNotFound,
    EngineIdNotFound,
    ExternalIdNotFound,
    InternalIdNotFound,

    InvalidBuildState,

    ParallelWorkerZero,

    EdgeOnlyCollection,

    TemporalDataRequired,
    TemporalDataNotRequired,
    TemporalIteratorExhausted,
    TemporalGeneratorRequired,
    TemporalGeneratorNotAllowed,

    InvalidProbability(f64),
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
            
            Self::TemporalGeneratorRequired => {
                write!(
                    formatter,
                    "temporal generator required by graph configuration"
                )
            }

            Self::TemporalGeneratorNotAllowed => {
                write!(
                    formatter,
                    "temporal generator allowed only in Required mode"
                )
            }

            Self::TemporalIteratorExhausted => {
                write!(
                    formatter,
                    "temporal iterator exhausted before all edges were generated"
                )
            }

            Self::InvalidProbability(probability) => {
                write!(
                    formatter,
                    "invalid edge probability: {} (expected a value between 0 and 1)",
                    probability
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

/// Error returned when a relaxation batch cannot be dispatched.
///
/// The original batch is preserved so the caller can retry
/// or recover the pending work without losing proposals.
#[derive(Debug)]
pub enum RelaxationDispatchError {
    InvalidPartition(RelaxationBatch),
    ChannelFull(RelaxationBatch),
    ChannelDisconnected(RelaxationBatch),
}

//impl std::error::Error for GraphError {}

