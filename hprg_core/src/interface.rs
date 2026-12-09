use ahash::AHashMap;

use crate::{
    EngineId,
    Connection,
    Link,
    GraphError,
};


pub type ExternalToEngineId = AHashMap<String, EngineId>;
pub type EngineToExternalId = AHashMap<EngineId, String>;

// #[derive(Debug, Clone)]
// pub struct IdInterface {
//     pub external_to_engine: ExternalToEngineId,
//     pub engine_to_external: EngineToExternalId,
// }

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

