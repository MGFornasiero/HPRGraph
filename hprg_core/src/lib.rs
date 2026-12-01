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

use ahash::AHashMap;

use rayon::prelude::*;

// ######################################################################## //
//                               Utilities                                  //
// ######################################################################## //

#[derive(Debug,Clone)]
enum GraphError { 
    NodeInterfacePk (Vec<String>) ,
    EdgeInterfacePk (Vec<String>) ,
    AdjListCreation(usize) ,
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
enum GraphBuildstate {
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

type GraphComponents_builder<I> = Option<I>;

#[derive(Debug,Clone)]
struct Interfaces_builder {
    //BuildingState : GinterfaceBuilstate ,
    node_interface_in: GraphComponents_builder<InterfaceIn> ,
    node_interface_out: GraphComponents_builder<InterfaceOut> ,
    edge_interface_in: GraphComponents_builder<InterfaceIn> ,
    edge_interface_out: GraphComponents_builder<InterfaceOut>,
    vertices: GraphComponents_builder<Vertices> , 
    vertices_info: GraphComponents_builder<VerticesInfo> ,
}

impl Interfaces_builder {
    fn new() -> Interfaces_builder {
        Interfaces_builder {
            node_interface_in: None ,
            node_interface_out: None ,
            edge_interface_in: None ,
            edge_interface_out: None,
            vertices: None ,
            vertices_info: None ,
        }
    }

    fn init_nodes_fromvec(&mut self ,nodes: Vec<Node>) -> Result<GraphBuildstate,GraphError> {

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

    // fn init_edges_fromvec(&mut self ,edges: Vec<Edge> ) -> Result<GraphBuildstate,GraphError> {
    //     let mut e_errors: Vec<String> = Vec::new();
    //     let mut potentialedgeinterfacein: InterfaceIn = AHashMap::new();
    //     let mut potentialedgeinterfaceout: InterfaceOut = AHashMap::new();

        
    //     let mut proarchi:Vec<(usize,Link)> = Vec::with_capacity(edges.len());


    //     for (j,e) in edges.into_iter().enumerate() {
    //         match (self.node_interface_in.as_ref().expect("REASON").get(&e.from),self.node_interface_in.as_ref().expect("REASON").get(&e.to)) {
    //             (Some(from_id),Some(to_id)) => {
    //                 match potentialedgeinterfacein.insert(e.id.clone(),j) {
    //                     Some(_) => e_errors.push(e.id.clone()), 
    //                     None => ()
    //                 };
    //                 potentialedgeinterfaceout.insert(j,e.id.clone());
    //                 proarchi.push((j,Link{from: from_id.clone(),to: to_id.clone() , weight: e.weight}));
    //                 },
    //                 _ =>e_errors.push(e.id.clone())
    //             };
    //     };
    //     self.edge_interface_in = Some(potentialedgeinterfacein);
    //     self.edge_interface_out = Some(potentialedgeinterfaceout);
    //     if e_errors.len() > 0 {
    //         Err(GraphError::EdgeInterfacePk(e_errors))
    //     } else {
    //         self.edges = Some(BTreeMap::new());
    //         //self.Adjacency = Some(Adjacency::new());
    //         //for arco in proarchi {
    //         //    self.Adjacency.as_mut().expect("REASONA").add_ingoing(&arco.1.to.clone(),arco.0) ;
    //         //}
    //         Ok(GraphBuildstate::BuiltEdges) //InterfaceStaging::<Link>{interface_in: edge_interface_in , interface_out:edge_interface_out , payloads: proarchi}
    //     }
        
    // }

    // fn init_fromvec(nodes: Vec<Node>,edges: Vec<Edge>) {
    //     let mut builderstruct = StdGraph_builder::new();
    //     builderstruct.init_nodes_fromvec(nodes);
    //     builderstruct.init_edges_fromvec(edges);
    // }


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
    cap: Option<EngineId>, // per mettere dove si è arrivati per aggiungere dopo altri elementi
}

type Vertices = AHashMap<EngineId,()>; //Vertice per il momento non esiste
type Connections = AHashMap<EngineId,Connection>;
type Arcs = AHashMap<EngineId,Arc>;

type VerticesInfo = AHashMap<EngineId,VerticeInfo>;
type ArcsInfo = AHashMap<EngineId,ArcInfo>;

#[derive(Debug,Clone)]
pub struct VerticeInfo {
    //pub id: String, -> tramite interface diventa un id numerico
    pub name: Option<String> ,
    pub properties: Option<Properties>,
}

#[derive(Debug,Clone)]
pub struct Connection { // definisce se c'è una connessione tra i nodi, poi dettagliata dagli archi
    pub from: usize, // -> usa id tecnico preso dall' interfaccia
    pub to: usize,
}

#[derive(Debug,Clone)]
pub struct Arc {
    //pub id: String, -> tramite interface diventa un id numerico
    pub from: usize, // -> usa id tecnico preso dall' interfaccia
    pub to: usize,
    pub weight: Option<f64>,
    pub timestamp: Option<ZonedDateTime>, 
}

pub struct ArcInfo {
    //pub id: String, -> tramite interface diventa un id numerico
    pub name: Option<String>,
    pub properties: Option<Properties>,
}




