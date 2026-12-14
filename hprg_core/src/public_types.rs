use jiff::ZonedDateTime;
use uuid::Uuid;

use crate::{
    Properties,
    EngineId,
    Connection,
};

use crate::connection::deterministic_uuid;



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

impl std::fmt::Display for Node {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.name {
            Some(name) => write!(f, "Node [{} | {}]", self.id, name),
            None => write!(f, "Node [{}]", self.id),
        }
    }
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
    pub(crate) direction: Direction,
    pub(crate) multiplicity: Multiplicity,
    pub(crate) temporal: TemporalMode,
    pub(crate) allow_loop: bool,
}

impl std::fmt::Display for GraphConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "GraphConfig [direction: {:?}, multiplicity: {:?}, temporal: {:?}, allow_loop: {}]",
            self.direction,
            self.multiplicity,
            self.temporal,
            self.allow_loop
        )
    }
}

impl GraphConfig {
    pub fn new(direction:Direction,multiplicity:Multiplicity,temporal:TemporalMode,allow_loop:bool) -> GraphConfig {
        GraphConfig { direction, multiplicity, temporal,allow_loop }
    }

    pub fn default() -> GraphConfig {
        GraphConfig { direction: Direction::default(), multiplicity: Multiplicity::default(), temporal: TemporalMode::default(),allow_loop:true }
    }

    #[inline]
    pub(crate) fn edge_id(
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

