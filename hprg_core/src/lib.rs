use std::collections::{
    BTreeMap,
    HashSet,
    HashMap,
    VecDeque
};
use std::fmt;
use std::time::Instant;

use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};

use serde_json::{Map, Value};

use anyhow::{anyhow, Result,bail, Context};

use ahash::{
    AHashMap,
    AHashSet,
};

use xxhash_rust::xxh3::xxh3_64;

use fastbloom::BloomFilter;

// ######################################################################## //
//                               Utilities                                  //
// ######################################################################## //

const xor_bloomfilter_bits:usize = 1024;
const connection_bloomfilter_bits:usize = 1024;

#[derive(Debug,Clone)]
pub enum GraphError { 
    NodeInterfacePk (Vec<String>) ,
    EdgeInterfacePk (Vec<String>) ,
    AdjListCreation(EngineId) ,
    NodeCreation ,
    EdgeCreation ,
    FindingEdge ,
    FindingNode ,
    FindingEdgeId ,
    FindingNodeId ,
    Loop ,

    GenericError
}

impl fmt::Display for GraphError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Graph Error")
    }
}

#[derive(Debug,Clone)]
pub enum GraphBuildstate {
    Ready ,
    BuiltNodes ,
    BuiltEdges ,
    ToBeUsed ,
    Abort
}

// ######################################################################## //
//                        EXTERNAL STRUCTURES                               //
// ######################################################################## //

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

#[derive(Debug,Clone)]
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
pub enum Multiplicity{
    Single,
    #[default]
    Multi
}

#[derive(Debug, Clone, Default)]
pub enum TemporalMode {
    Required,
    #[default]
    Optional, 
    Disabled,
}

// ######################################################################## //
//                                      BUILDER                             //
// ######################################################################## //

type Adjacencies_builder = AHashMap<EngineId,Adjacency_builder>;

pub struct Adjacency_builder {
    pub incoming: AHashSet<EngineId>,
    pub outgoing: AHashSet<EngineId>,
}

impl Adjacency_builder {

    pub fn new() -> Self {
        Self {
            incoming: AHashSet::new(),
            outgoing: AHashSet::new(),
        }
    }

    pub fn add_incoming(&mut self, node_id: EngineId) {
        self.incoming.insert(node_id);
    }

    pub fn add_outgoing(&mut self, node_id: EngineId) {
        self.outgoing.insert(node_id);
    }

    pub fn to_adjacency(self) -> Adjacency {
        Adjacency {
            incoming: self.incoming.into_iter().collect(),
            outgoing: self.outgoing.into_iter().collect(),
        }
    }
}

type GraphComponents_builder<I> = Option<I>;

#[derive(Debug,Clone)]
pub struct Interfaces_builder {
    //BuildingState : GinterfaceBuilstate ,
    node_interface_in: GraphComponents_builder<InterfaceIn> ,
    node_interface_out: GraphComponents_builder<InterfaceOut> ,
    edge_interface_in: GraphComponents_builder<InterfaceIn> ,
    edge_interface_out: GraphComponents_builder<InterfaceOut>,
    vertices: GraphComponents_builder<Vertices> , 
    vertices_info: GraphComponents_builder<VerticesInfo> ,
    edge_xor_bloom: GraphComponents_builder<BloomFilter> ,
    edge_connection_bloom: GraphComponents_builder<BloomFilter> ,
    edge_connection_in_bloom: GraphComponents_builder<BloomFilter> ,
    edge_connection_out_bloom: GraphComponents_builder<BloomFilter> ,
    edge_node_bloom: GraphComponents_builder<BloomFilter> ,
    ajacencies: GraphComponents_builder<Adjacencies> ,
    arcs: GraphComponents_builder<Arcs>,
    links: GraphComponents_builder<Links>
}

impl Interfaces_builder {
    pub fn new() -> Interfaces_builder {
        Interfaces_builder {
            node_interface_in: None ,
            node_interface_out: None ,
            edge_interface_in: None ,
            edge_interface_out: None,
            vertices: None ,
            vertices_info: None ,
            edge_xor_bloom: None ,
            edge_connection_bloom: None ,
            edge_connection_in_bloom: None ,
            edge_connection_out_bloom: None ,
            edge_node_bloom: None ,
            ajacencies: None,
            arcs: None ,
            links: None,
        }
    }

    pub fn init_nodes_fromvec(&mut self ,nodes: Vec<Node>) -> Result<GraphBuildstate,GraphError> {

        let capacity = nodes.len();

        let mut n_errors = Vec::new();

        let mut potentialnodeinterfacein: InterfaceIn =
            AHashMap::with_capacity(capacity);

        let mut potentialnodeinterfaceout: InterfaceOut =
            AHashMap::with_capacity(capacity);
        
        let mut potentialvertices: Vertices =
            AHashMap::with_capacity(capacity);

        let mut potentialvertices_info: VerticesInfo =
            AHashMap::with_capacity(capacity);

        for n in nodes {
            let engine_id = Uuid::new_v4();

            match potentialnodeinterfacein.insert(n.id.clone(), engine_id) {
                Some(_) => n_errors.push(n.id.clone()),
                None => ()
            }

            potentialnodeinterfaceout.insert(engine_id, n.id.clone());

            potentialvertices.insert(engine_id, ());
            potentialvertices_info.insert(engine_id, VerticeInfo{name:n.name, properties:n.properties} );
        }

        if n_errors.len() >0 {
            Err(GraphError::NodeInterfacePk(n_errors))
        } else {
            self.node_interface_in = Some(potentialnodeinterfacein) ;
            self.node_interface_out = Some(potentialnodeinterfaceout) ;
            self.vertices = Some(potentialvertices);
            self.vertices_info = Some(potentialvertices_info);
            Ok(GraphBuildstate::BuiltNodes) 
        }
    }

    pub fn init_edges_fromvec(&mut self ,edges: Vec<Edge> ) -> Result<GraphBuildstate,GraphError> {

        let capacity = edges.len();

        let mut e_errors = Vec::new();

        let mut potentialedgeinterfacein: InterfaceIn = AHashMap::with_capacity(capacity);

        let mut potentialedgeinterfaceout: InterfaceOut = AHashMap::with_capacity(capacity);

        let mut potentialadjacencies: Adjacencies_builder = AHashMap::with_capacity(capacity);

        let mut potentialArcs: Arcs = AHashMap::with_capacity(capacity);

        let mut potentialarcs_info: ArcsInfo = AHashMap::with_capacity(capacity);

        let mut potential_Llinks: Links = AHashMap::with_capacity(capacity);

        let node_interface_in = self.node_interface_in
            .as_ref()
            .ok_or(GraphError::NodeCreation)?;

        let mut xors: Vec<u128> = Vec::with_capacity(capacity);
        let mut hashs: Vec<u64> = Vec::with_capacity(capacity);
        let mut in_nodes: Vec<EngineId> = Vec::with_capacity(capacity);
        let mut out_nodes: Vec<EngineId> = Vec::with_capacity(capacity);

        for e in edges {

            match (
                node_interface_in.get(&e.from),
                node_interface_in.get(&e.to)
            ) {
                (Some(&id_from), Some(&id_to)) => {
                    // Both nodes exist

                    let engine_id = Uuid::new_v4();

                    in_nodes.push(id_from.clone());
                    out_nodes.push(id_to.clone());

                    let connection: Connection = Connection::new(id_from, id_to);

                    xors.push(connection.xor());
                    let connection_hash = connection.hash()
                    hashs.push(connection_hash.clone());                    

                    match potentialedgeinterfacein.insert(e.id.clone(), engine_id) {
                        Some(_) => e_errors.push(e.id.clone()),
                        None => ()
                    }

                    potentialedgeinterfaceout.insert(engine_id, e.id.clone());


                    potentialArcs.insert(
                        engine_id,
                        Arc{
                            from: id_from,
                            to: id_to ,
                            weight: e.weight,
                            timestamp: e.timestamp
                        }
                    ) ;

                    potentialarcs_info.insert(
                        engine_id,
                        ArcInfo{
                            name: e.name,
                            properties: e.properties,
                        }
                    ) ;

                    match potentialadjacencies.get_mut(&id_from) {
                        Some(adjacency) => {
                            adjacency.add_outgoing(id_to);
                        }
                        None => {
                            let mut adjacency = Adjacency_builder::new();
                            adjacency.add_outgoing(id_to);
                            potentialadjacencies.insert(id_from, adjacency);
                        }
                    }

                    match potentialadjacencies.get_mut(&id_to) {
                        Some(adjacency) => {
                            adjacency.add_incoming(id_from);
                        }
                        None => {
                            let mut adjacency = Adjacency_builder::new();
                            adjacency.add_incoming(id_from);
                            potentialadjacencies.insert(id_to, adjacency);
                        }
                    }

                    
                    match potential_Llinks.get_mut(&connection_hash) {
                        Some(linkhashs) => {
                            linkhashs.push(engine_id);
                        }
                        None => {
                            potential_Llinks.insert(connection_hash, engine_id);
                        }
                    }

                },

                _ => {
                    e_errors.push(e.id.clone());
                }
            }
        }

        if e_errors.len() >0 {
            Err(GraphError::EdgeInterfacePk(e_errors))
        } else {
            let mut xor_filter: BloomFilter = BloomFilter::with_num_bits(1024).expected_items(capacity);
            let mut connection_filter: BloomFilter = BloomFilter::with_num_bits(1024).expected_items(capacity);
            let mut node_in_bloom: BloomFilter = BloomFilter::with_num_bits(1024).expected_items(capacity);
            let mut node_out_bloom: BloomFilter = BloomFilter::with_num_bits(1024).expected_items(capacity);
            let mut node_bloom: BloomFilter = BloomFilter::with_num_bits(1024).expected_items(capacity);

            xor_filter.insert_all(xors.iter());
            connection_filter.insert_all(hashs.iter());

            node_in_bloom.insert_all(in_nodes.iter());
            node_out_bloom.insert_all(out_nodes.iter());
            node_bloom.insert_all(in_nodes.iter().chain(out_nodes.iter()));

            let adjacencies: Adjacencies = potentialadjacencies
                .into_iter()
                .map(|(engine_id, adjacency_builder)| {
                    (engine_id, adjacency_builder.to_adjacency())
                })
                .collect();

            self.edge_interface_in = Some(potentialedgeinterfacein);
            self.edge_interface_out= Some(potentialedgeinterfaceout);
            self.edge_xor_bloom = Some(xor_filter);
            self.edge_connection_bloom = Some(connection_filter);
            self.edge_connection_in_bloom = Some(node_in_bloom);
            self.edge_connection_out_bloom = Some(node_out_bloom);
            self.edge_node_bloom = Some(node_bloom);
            self.ajacencies = Some(adjacencies);
            self.arcs = Some(potentialArcs);
            self.links = Some(potential_Llinks);
            
            Ok(GraphBuildstate::BuiltEdges) 
        }
    } 

}

// ######################################################################## //
//                        INTERFACES STRUCTURES                             //
// ######################################################################## //

use uuid::Uuid;

pub type EngineId = Uuid;

pub type InterfaceIn = AHashMap<String,EngineId>;
pub type InterfaceOut = AHashMap<EngineId,String>;

#[derive(Debug,Clone)]
pub struct Interface {
    pub In: InterfaceIn,
    pub Out: InterfaceOut,
}

type Vertices = AHashMap<EngineId,()>; //Vertice per il momento non esiste
//type Connections = AHashMap<EngineId,Connection>;
type Links = AHashMap<u64,Vec<EngineId>>;
type Arcs = AHashMap<EngineId,Arc>;


type VerticesInfo = AHashMap<EngineId,VerticeInfo>;
type ArcsInfo = AHashMap<EngineId,ArcInfo>;

type Adjacencies = AHashMap<EngineId,Adjacency>;

#[derive(Debug,Clone)]
pub struct Adjacency {
    pub incoming: Vec<EngineId>,
    pub outgoing: Vec<EngineId>,
}

type AdjacencyMap = AHashMap<EngineId, Adjacency>;

#[derive(Debug,Clone)]
pub struct VerticeInfo {
    //pub id: String, -> tramite interface diventa un id numerico
    pub name: Option<String> ,
    pub properties: Option<Properties>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Connection {
    pub node_a: EngineId,
    pub node_b: EngineId,
}

impl Connection {
    pub fn new(a: EngineId, b: EngineId) -> Self {
        if a <= b {
            Self {
                node_a: a,
                node_b: b,
            }
        } else {
            Self {
                node_a: b,
                node_b: a,
            }
        }
    }

    pub fn xor(&self) -> u128 {
        self.node_a.as_u128() ^ self.node_b.as_u128()
    }

    pub fn hash(&self) -> u64 {
        let mut bytes = [0u8; 32];

        bytes[..16].copy_from_slice(self.node_a.as_bytes());
        bytes[16..].copy_from_slice(self.node_b.as_bytes());

        xxh3_64(&bytes)
    }

}

#[derive(Debug,Clone)]
pub struct Arc {
    //pub id: String, -> tramite interface diventa un id numerico
    pub from: EngineId, // -> usa id tecnico preso dall' interfaccia
    pub to: EngineId,
    pub weight: Option<f64>,
    pub timestamp: Option<ZonedDateTime>, 
}

pub struct ArcInfo {
    //pub id: String, -> tramite interface diventa un id numerico
    pub name: Option<String>,
    pub properties: Option<Properties>,
}




