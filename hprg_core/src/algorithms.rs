mod scc;
mod shared;
mod shortest_path;
mod topological;
mod traversal;

pub use scc::{basic_kosaraju, basic_tarjan};
pub use shared::{
    LocalDistanceState, LocalWork, PipelineCoordinator, PipelineEvent, PipelineEventChannel,
    PipelineState, RelaxationBatch, RelaxationDispatcher,
};
pub use shortest_path::{basic_astar, basic_bellman_ford, basic_dijkstra};
pub use topological::basic_kahn;
pub use traversal::{basic_bfs, basic_dfs};

// error[E0616]: field `distances` of struct `LocalDistanceState` is private
//    --> hprg_core/src/algorithms/shortest_path.rs:464:38
//     |
// 464 |         distances.extend(local_state.distances);
//     |                                      ^^^^^^^^^ private field

// error[E0425]: cannot find function `bounded` in this scope
//    --> hprg_core/src/algorithms/topological.rs:117:34
//     |
// 117 |         let (sender, receiver) = bounded::<DegreeBatch>(1);
//     |                                  ^^^^^^^ not found in this scope