use jiff::ZonedDateTime;

use crate::{
    Direction,
    Edge,
    GraphConfig,
    GraphData,
    GraphError,
    Node,
    TemporalMode,
};

use rand::{
    rngs::StdRng,
    RngExt,
    SeedableRng,
};


// ============================================================================
// Sparse graph utilities
// ============================================================================

/// Initializes the random number generator.
///
/// A provided seed produces a deterministic sequence.
/// Without a seed, entropy is obtained from the system.
fn sparse_rng(seed: Option<u64>) -> StdRng {
    match seed {
        Some(seed) => StdRng::seed_from_u64(seed),
        None => rand::make_rng::<StdRng>(),
    }
}

/// Validates the probability parameter.
fn validate_probability(
    probability: f64,
) -> Result<(), GraphError> {
    if !probability.is_finite()
        || !(0.0..=1.0).contains(&probability)
    {
        return Err(GraphError::InvalidProbability(probability));
    }

    Ok(())
}

// ============================================================================
// Sparse graph
// ============================================================================

/// Generates a random sparse graph.
///
/// Each permitted edge is independently generated
/// with the specified probability.
///
/// Accepted temporal modes:
/// - Disabled
/// - Optional
///
/// Required mode returns an error. 
pub fn sparse_graph(
    n: usize,
    config: GraphConfig,
    probability: f64,
    seed: Option<u64>,
) -> Result<GraphData, GraphError> {
    if matches!(config.temporal, TemporalMode::Required) {
        return Err(GraphError::TemporalGeneratorRequired);
    }

    validate_probability(probability)?;

    let direction = config.direction.clone();
    let allow_loop = config.allow_loop;

    let mut data = complete_graph_data(n, config)?;

    let mut rng = sparse_rng(seed);

    let edges = complete_pairs(n, &direction, allow_loop)
        .filter(|_| rng.random::<f64>() <= probability)
        .enumerate()
        .map(|(id, (from, to))| {
            Edge::new_basic(
                id.to_string(),
                from.to_string(),
                to.to_string(),
            )
        });

    data.add_edges(edges);

    Ok(data)
}

// ============================================================================
// Sparse graph with temporal information
// ============================================================================

/// Generates a random sparse graph with temporal information.
///
/// Accepted temporal mode:
/// - Required
///
/// One timestamp is consumed for each generated edge.
/// No timestamp is consumed for rejected edge candidates.
pub fn sparse_graph_with_temporal<I>(
    n: usize,
    config: GraphConfig,
    probability: f64,
    seed: Option<u64>,
    timestamps: I,
) -> Result<GraphData, GraphError>
where
    I: IntoIterator<Item = ZonedDateTime>,
{
    if !matches!(config.temporal, TemporalMode::Required) {
        return Err(GraphError::TemporalGeneratorNotAllowed);
    }

    validate_probability(probability)?;

    let direction = config.direction.clone();
    let allow_loop = config.allow_loop;

    let mut data = complete_graph_data(n, config)?;

    let mut rng = sparse_rng(seed);
    let mut timestamps = timestamps.into_iter();

    for (id, (from, to)) in
        complete_pairs(n, &direction, allow_loop)
            .filter(|_| rng.random::<f64>() <= probability)
            .enumerate()
    {
        let timestamp = timestamps
            .next()
            .ok_or(GraphError::TemporalIteratorExhausted)?;

        let mut edge = Edge::new_basic(
            id.to_string(),
            from.to_string(),
            to.to_string(),
        );

        edge.timestamp = Some(timestamp);

        data.add_edge(edge);
    }

    Ok(data)
}

// ============================================================================
// Internal utilities
// ============================================================================

/// Generates all valid node pairs for a complete graph.
///
/// Directed:
///     (i, j) for every permitted ordered pair.
///
/// Undirected:
///     (i, j) with i < j, or i <= j when loops are enabled.
fn complete_pairs(
    n: usize,
    direction: &Direction,
    allow_loop: bool,
) -> impl Iterator<Item = (usize, usize)> {
    let directed = matches!(direction, Direction::Directed);

    (0..n).flat_map(move |i| {
        let start = if directed {
            0
        } else if allow_loop {
            i
        } else {
            i + 1
        };

        (start..n)
            .filter(move |&j| !directed || allow_loop || i != j)
            .map(move |j| (i, j))
    })
}

/// Initializes an empty graph collection with explicit nodes.
fn complete_graph_data(
    n: usize,
    config: GraphConfig,
) -> Result<GraphData, GraphError> {
    let mut data = GraphData::new(config, true);

    data.add_nodes(
        (0..n).map(|i| Node::new(i.to_string()))
    )?;

    Ok(data)
}

// ============================================================================
// Complete graph
// ============================================================================

/// Generates a complete graph without temporal information.
///
/// Accepted temporal modes:
/// - Disabled
/// - Optional
///
/// Required mode returns an error.
pub fn complete_graph(
    n: usize,
    config: GraphConfig,
) -> Result<GraphData, GraphError> {
    if matches!(config.temporal, TemporalMode::Required) {
        return Err(GraphError::TemporalGeneratorRequired);
    }

    let direction = config.direction.clone();
    let allow_loop = config.allow_loop;

    let mut data = complete_graph_data(n, config)?;

    let edges = complete_pairs(n, &direction, allow_loop)
        .enumerate()
        .map(|(id, (from, to))| {
            Edge::new_basic(
                id.to_string(),
                from.to_string(),
                to.to_string(),
            )
        });

    data.add_edges(edges);

    Ok(data)
}

// ============================================================================
// Complete graph with temporal information
// ============================================================================

/// Generates a complete graph with one timestamp per edge.
///
/// Accepted temporal mode:
/// - Required
///
/// The temporal iterator must provide at least one timestamp
/// for every generated edge.
///
/// Excess timestamps are ignored.
pub fn complete_graph_with_temporal<I>(
    n: usize,
    config: GraphConfig,
    timestamps: I,
) -> Result<GraphData, GraphError>
where
    I: IntoIterator<Item = ZonedDateTime>,
{
    if !matches!(config.temporal, TemporalMode::Required) {
        return Err(GraphError::TemporalGeneratorNotAllowed);
    }

    let direction = config.direction.clone();
    let allow_loop = config.allow_loop;

    let mut data = complete_graph_data(n, config)?;

    let mut timestamps = timestamps.into_iter();

    for (id, (from, to)) in
        complete_pairs(n, &direction, allow_loop).enumerate()
    {
        let timestamp = timestamps
            .next()
            .ok_or(GraphError::TemporalIteratorExhausted)?;

        let mut edge = Edge::new_basic(
            id.to_string(),
            from.to_string(),
            to.to_string(),
        );

        edge.timestamp = Some(timestamp);

        data.add_edge(edge);
    }

    Ok(data)
}
