use uuid::Uuid;

use xxhash_rust::xxh3::{
    xxh3_64,
    xxh3_128,
};

use crate::EngineId;


#[inline]
pub(crate) fn deterministic_uuid(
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

impl std::fmt::Display for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} == {}",
            self.lower_node_id,
            self.upper_node_id
        )
    }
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

impl std::fmt::Display for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} -> {}",
            self.from_node_id,
            self.to_node_id
        )
    }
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
