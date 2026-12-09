use ahash::AHashMap;

use crate::{
    EngineId,
    Properties,
};

pub type NodesById = AHashMap<EngineId, NodeData>;
pub type EdgeDataById = AHashMap<EngineId, EdgeData>;

#[derive(Debug, Clone)]
pub struct NodeData {
    pub name: Option<String>,
    pub properties: Option<Properties>,
}


#[derive(Debug, Clone)]
pub struct EdgeData {
    pub name: Option<String>,
    pub properties: Option<Properties>,
}


#[derive(Debug, Clone)]
pub struct Metadata {
    pub nodes_by_id: NodesById,
    pub edge_data_by_id: EdgeDataById,
}
