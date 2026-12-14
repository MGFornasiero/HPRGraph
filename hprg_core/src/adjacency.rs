use ahash::AHashMap;

use crate::{
    EngineId,
    Connection,
    Link,
    ConnectionList,
    LinkList,
};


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
    pub fn get_incoming_neighbors(&self) -> &[EngineId] {
        &self.incoming_neighbors
    }
    pub fn get_outgoing_neighbors(&self) -> &[EngineId] {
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

impl std::fmt::Display for AdjacencyView<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Adjacency [{} | incoming: {}, outgoing: {}]",
            self.node_id,
            self.incoming_neighbors.len(),
            self.outgoing_neighbors.len()
        )
    }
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

impl std::fmt::Display for LinkView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "LinkView:")?;

        writeln!(f, "  Incoming ({}):", self.incoming.len())?;
        for link in &self.incoming {
            writeln!(f, "    {}", link)?;
        }

        writeln!(f, "  Outgoing ({}):", self.outgoing.len())?;
        for link in &self.outgoing {
            writeln!(f, "    {}", link)?;
        }

        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct ConnectionView {
    pub incoming: ConnectionList,
    pub outgoing: ConnectionList,
}

impl std::fmt::Display for ConnectionView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "ConnectionView:")?;

        writeln!(f, "  Incoming ({}):", self.incoming.len())?;
        for connection in &self.incoming {
            writeln!(f, "    {}", connection)?;
        }

        writeln!(f, "  Outgoing ({}):", self.outgoing.len())?;
        for connection in &self.outgoing {
            writeln!(f, "    {}", connection)?;
        }

        Ok(())
    }
}

pub type Adjacencies = AHashMap<EngineId, Adjacency>;

