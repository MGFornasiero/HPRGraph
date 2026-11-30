use std::collections::{
    BTreeMap,
    HashSet,
    HashMap,
    VecDeque
};
use std::fmt;
use std::time::Instant;

use serde_json::{Map, Value};

use anyhow::{anyhow, Result,bail, Context};

use ahash::AHashMap;

// ######################################################################## //
//                        EXTERNAL STRUCTURES                               //
// ######################################################################## //

type Properties = Map<String, Value>;

#[derive(Debug,Clone)]
pub struct Node {
    pub id: String,
    pub name: Option<String> ,
    pub properties: Option<Properties>,
}

#[derive(Debug,Clone)]
pub struct Edge {
    pub id: String,
    pub from: String,
    pub to: String,
    pub name: Option<String>,
    pub weight: Option<f64>,
    pub timestamp: Option<chrono::DateTime<Utc>>,
    pub properties: Option<Properties>,
}

pub type Nodes = Vec<Node>;
pub type Edges = Vec<Edge>;

#[derive(Debug, Clone, Default)]
pub enum Direction {
    Directed,
    Undirected,
}

#[derive(Debug, Clone, Default)]
pub enum Multiplicity{
    Single,
    Multi
}

#[derive(Debug, Clone, Default)]
pub enum TemporalMode {
    Required, 
    Optional, 
    Disabled,
}

// ######################################################################## //
//                        INTERFACES STRUCTURES                             //
// ######################################################################## //

pub type InterfaceIn = AHashMap<String,usize>;
pub type InterfaceOut = AHashMap<usize,String>;



