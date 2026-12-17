use std::println;

use hprg_core::{
    Direction, Edge, Edges, EngineId, GraphBuilder, GraphConfig, Multiplicity, Node, Nodes, TemporalMode,GraphData,

};
use hprg_core::{
    complete_graph,
    sparse_graph
};

use hprg_core::{
    basic_bfs,
    basic_dfs,
    collect_outgoing_edge_ids,
};

use hprg_core::basic_dijkstra;
use hprg_core::basic_bellman_ford;
use hprg_core::basic_kahn;
use hprg_core::basic_astar;
use hprg_core::basic_tarjan ;
use hprg_core::basic_kosaraju ;

fn main() {

    // ---------------------------------------------------------------------
    // TEST NODES
    // ---------------------------------------------------------------------

    let node1 = Node {
        id: String::from("54321"),
        name: Some(String::from("Tizio")),
        weight: Some(1.0),
        capacity: None,
        cost: None,
        properties: None,
    };

    let node2 = Node {
        id: String::from("54322"),
        name: Some(String::from("Caio")),
        weight: Some(1.0),
        capacity: None,
        cost: None,
        properties: None,
    };

    let node3 = Node {
        id: String::from("54323"),
        name: Some(String::from("Sempronio")),
        weight: Some(1.0),
        capacity: None,
        cost: None,
        properties: None,
    };

    let node4 = Node {
        id: String::from("54324"),
        name: Some(String::from("Mevio")),
        weight: Some(1.0),
        capacity: None,
        cost: None,
        properties: None,
    };

    let node5 = Node {
        id: String::from("54325"),
        name: Some(String::from("Tizia")),
        weight: Some(1.0),
        capacity: None,
        cost: None,
        properties: None,
    };

    let node6 = Node {
        id: String::from("n5"),
        name: Some(String::from("Tizix")),
        weight: Some(1.0),
        capacity: None,
        cost: None,
        properties: None,
    };

    let node7 = Node {
        id: String::from("n6"),
        name: Some(String::from("Tizix")),
        weight: Some(1.0),
        capacity: None,
        cost: None,
        properties: None,
    };

    let node8 = Node {
        id: String::from("n7"),
        name: Some(String::from("Tizix")),
        weight: Some(1.0),
        capacity: None,
        cost: None,
        properties: None,
    };

    // ---------------------------------------------------------------------
    // TEST EDGES
    // ---------------------------------------------------------------------

    let edge1 = Edge {
        id: String::from("123"),
        from: String::from("54321"),
        to: String::from("54323"),
        name: None,
        weight: Some(1.0),
        timestamp: None,
        properties: None,
    };

    let edge2 = Edge {
        id: String::from("124"),
        from: String::from("54322"),
        to: String::from("54323"),
        name: None,
        weight: Some(1.0),
        timestamp: None,
        properties: None,
    };

    let edge3 = Edge {
        id: String::from("125"),
        from: String::from("54323"),
        to: String::from("54324"),
        name: None,
        weight: Some(1.0),
        timestamp: None,
        properties: None,
    };

    let edge4 = Edge {
        id: String::from("126"),
        from: String::from("54323"),
        to: String::from("54325"),
        name: None,
        weight: Some(1.0),
        timestamp: None,
        properties: None,
    };

    let edge5 = Edge {
        id: String::from("127"),
        from: String::from("54325"),
        to: String::from("54324"),
        name: None,
        weight: Some(1.0),
        timestamp: None,
        properties: None,
    };

    let edge6 = Edge {
        id: String::from("227"),
        from: String::from("54325"),
        to: String::from("54324"),
        name: None,
        weight: Some(1.0),
        timestamp: None,
        properties: None,
    };


    let edge7 = Edge {
        id: String::from("e9"),
        from: String::from("n7"),
        to: String::from("54322"),
        name: None,
        weight: Some(1.0),
        timestamp: None,
        properties: None,
    };

    let edge8 = Edge {
        id: String::from("e10"),
        from: String::from("n7"),
        to: String::from("n6"),
        name: None,
        weight: Some(1.0),
        timestamp: None,
        properties: None,
    };

    let edge9 = Edge {
        id: String::from("e11"),
        from: String::from("n6"),
        to: String::from("n5"),
        name: None,
        weight: Some(1.0),
        timestamp: None,
        properties: None,
    };

    let edge10 = Edge {
        id: String::from("e12"),
        from: String::from("54324"),
        to: String::from("n5"),
        name: None,
        weight: Some(1.0),
        timestamp: None,
        properties: None,
    };

    let edgel0 = Edge {
        id: String::from("110"),
        from: String::from("54325"),
        to: String::from("54325"),
        name: None,
        weight: Some(1.0),
        timestamp: None,
        properties: None,
    };

    let edgel1 = Edge {
        id: String::from("111"),
        from: String::from("54324"),
        to: String::from("54323"),
        name: None,
        weight: Some(1.0),
        timestamp: None,
        properties: None,
    };

    let edgel2 = Edge {
        id: String::from("112"),
        from: String::from("54324"),
        to: String::from("54321"),
        name: None,
        weight: Some(1.0),
        timestamp: None,
        properties: None,
    };



    // ---------------------------------------------------------------------
    // INPUT VECTORS
    // ---------------------------------------------------------------------

    let nodes: Nodes = vec![
        node1.clone(),
        node2.clone(),
        node3.clone(),
        node4.clone(),
        node5.clone(),
        node6.clone(),
        node7.clone(),
        node8.clone(),
    ];

    let edges: Edges = vec![
        edge1.clone(),
        edge2.clone(),
        edge3.clone(),
        edge4.clone(),
        edge5.clone(),
        edge6.clone(),
        edge7.clone(),
        edge8.clone(),
        edge9.clone(),
        edge10.clone(),
        edgel0.clone(),
        edgel1.clone(),
        edgel2.clone(),
    ];

    // let mut g_builder:GraphBuilder =GraphBuilder::default();

    // let nodeconstruction = g_builder.initialize_nodes(nodes);
    // println!("Construction:\n{:#?}", nodeconstruction);

    // let edgeconstruction = g_builder.initialize_edges(edges);
    // println!("Construction:\n{:#?}", edgeconstruction);

    // println!("\n{:#?}", g_builder);    

    // ---------------------------------------------------------------------
    // GRAPH CONFIGURATION
    // ---------------------------------------------------------------------

    let mut g_builder = GraphBuilder::new(
        Direction::Directed,
        Multiplicity::Multi,
        TemporalMode::Optional,
    );


    // ---------------------------------------------------------------------
    // BUILD NODES
    // ---------------------------------------------------------------------

    let node_construction =
        g_builder.initialize_nodes(nodes);

    println!(
        "\nNode construction:\n{:#?}",
        node_construction
    );


    // ---------------------------------------------------------------------
    // BUILD EDGES
    // ---------------------------------------------------------------------

    let edge_construction =
        g_builder.initialize_edges(edges);

    println!(
        "\nEdge construction:\n{:#?}",
        edge_construction
    );
    // ---------------------------------------------------------------------
    // BUILD Metrics
    // ---------------------------------------------------------------------

    let metrics =
        g_builder.calculate_metrics();

    println!(
        "\nCalculate metrics:\n{:#?}",
        metrics
    );



    // ---------------------------------------------------------------------
    // BUILDER STATE
    // ---------------------------------------------------------------------

    println!(
        "\nGraph builder:\n{}",
        g_builder
    );



    // ---------------------------------------------------------------------
    // Build Graph
    // ---------------------------------------------------------------------

    let graph = g_builder.build().unwrap();

    println!(
        "\nGraph:\n{}",
        graph
    );

    let node_id = graph
        .interface
        .get_node_engine_id("54324")
        .unwrap();

    println!(
        "\nEngine ID for node 54324:\n{:#?}",
        node_id
    );

    let connection = graph.interface.resolve_connection("54321", "54324").unwrap();
    println!(
        "\nConnection for 54324 -> 54321:\n{}",
        &connection
    );

    let link = graph.interface.resolve_link( "54324","54321").unwrap();
    println!(
        "\nLink for 54324 -> 54321:\n{}",
        &link
    );

    // ---------------------------------------------------------------------
    // Build Graph using GraphData
    // ---------------------------------------------------------------------
    
    let mut data = GraphData::new(GraphConfig::default(), true);

    data.add_node(node1.clone()).unwrap();
    data.add_node(node3.clone()).unwrap();

    data.add_edges(vec![edge1.clone()]);


    // ---------------------------------------------------------------------
    // Generators
    // ---------------------------------------------------------------------

    // let config = GraphConfig::new(
    //     Direction::Directed,
    //     Multiplicity::Single,
    //     TemporalMode::Disabled,
    //     false,
    // );

    let gdata = complete_graph(
        100, 
        GraphConfig::new(
            Direction::Directed,
            Multiplicity::Single,
            TemporalMode::Disabled,
            false,
        )
    ).unwrap();
    println!("Complete graph generator \n{}\n",gdata);

    let sg_data = sparse_graph(
        1000,
        GraphConfig::new(
            Direction::Directed,
            Multiplicity::Single,
            TemporalMode::Disabled,
            false,
        ),
        0.1,
        Some(42),
    ).unwrap();

    println!("Complete graph generator \n{}\n",sg_data);

    // ---------------------------------------------------------------------
    // TEST CORE GRAPH - BLOOM FILTERS
    // ---------------------------------------------------------------------

    println!("\n========== BLOOM FILTER TESTS ==========");

    // Node connectivity screening
    println!(
        "\nNode {:?}:\n\
        Possible neighbours: {}\n\
        Possible incoming neighbours: {}\n\
        Possible outgoing neighbours: {}",
        node_id,
        graph.core.possible_neighbours(node_id),
        graph.core.possible_incoming_neighbours(node_id),
        graph.core.possible_outgoing_neighbours(node_id),
    );

    // Connection screening (direction-independent)
    println!(
        "\nConnection {}:\n\
        Possible connection: {}",
        connection,
        graph.core.possible_connection(connection),
    );

    // Link screening (direction-dependent)
    println!(
        "\nLink {}:\n\
        Possible link: {}",
        link,
        graph.core.possible_link(&link),
    );

    // ---------------------------------------------------------------------
    // TEST ADJACENCY VIEW
    // ---------------------------------------------------------------------

    let adjacencyw = graph
        .core
        .get_adjacency_view(node_id)
        .unwrap()
        .unwrap();

    println!("\nAdjacency view:\n{:#?}", adjacencyw);


    // ---------------------------------------------------------------------
    // TEST DIRECTIONAL ITERATORS
    // ---------------------------------------------------------------------

    println!("\n--- Incoming connections iterator ---");

    for connection in adjacencyw.iter_incoming_connections() {
        println!("{}", connection);
    }

    println!("\n--- Outgoing connections iterator ---");

    for connection in adjacencyw.iter_outgoing_connections() {
        println!("{}", connection);
    }

    println!("\n--- Incoming links iterator ---");

    for link in adjacencyw.iter_incoming_links() {
        println!("{}", link);
    }

    println!("\n--- Outgoing links iterator ---");

    for link in adjacencyw.iter_outgoing_links() {
        println!("{}", link);
    }


    // ---------------------------------------------------------------------
    // TEST DIRECTIONAL MATERIALIZATION
    // ---------------------------------------------------------------------

    println!(
        "\nIncoming connections:\n{:#?}",
        adjacencyw.to_incoming_connections()
    );

    println!(
        "\nOutgoing connections:\n{:#?}",
        adjacencyw.to_outgoing_connections()
    );

    println!(
        "\nIncoming links:\n{:#?}",
        adjacencyw.to_incoming_links()
    );

    println!(
        "\nOutgoing links:\n{:#?}",
        adjacencyw.to_outgoing_links()
    );


    // ---------------------------------------------------------------------
    // TEST COMPLETE VIEWS
    // ---------------------------------------------------------------------

    let connections = adjacencyw.to_connections();

    println!(
        "\nComplete ConnectionView:\n{}",
        connections
    );

    let links = adjacencyw.to_links();

    println!(
        "\nComplete LinkView:\n{}",
        links
    );


    // ---------------------------------------------------------------------
    // CHECK ITERATOR / MATERIALIZATION CONSISTENCY
    // ---------------------------------------------------------------------

    assert_eq!(
        connections.incoming,
        adjacencyw.iter_incoming_connections().collect::<Vec<_>>()
    );

    assert_eq!(
        connections.outgoing,
        adjacencyw.iter_outgoing_connections().collect::<Vec<_>>()
    );

    assert_eq!(
        links.incoming,
        adjacencyw.iter_incoming_links().collect::<Vec<_>>()
    );

    assert_eq!(
        links.outgoing,
        adjacencyw.iter_outgoing_links().collect::<Vec<_>>()
    );

    println!("\nAll adjacency conversion checks passed.");

    // ---------------------------------------------------------------------
    // BFS e DFS Base
    // ---------------------------------------------------------------------

    let visited = basic_bfs(
        &graph,
        "54324",
        4,
    ).unwrap();

    println!(
        "\nParallel BFS visited {} nodes:",
        visited.len()
    );

    for node_id in visited {
        println!("{:?}", node_id);
    }

    let visited = basic_dfs(
        &graph,
        "54324",
        4,
    ).unwrap();

    println!(
        "\nParallel DFS visited {} nodes:",
        visited.len()
    );

    for node_id in visited {
        println!("{:?}", node_id);
    }
    
    // ---------------------------------------------------------------------
    // TEST EDGE LOOKUP
    // ---------------------------------------------------------------------

    println!("\n========== EDGE LOOKUP ==========");

    let connection_edges = graph
        .core
        .get_connection_edges(&connection)
        .unwrap();

    println!(
        "\nConnection edges:\n{:#?}",
        connection_edges
    );

    let link_edges = graph
        .core
        .get_link_edges(&link)
        .unwrap();

    println!(
        "\nLink edges:\n{:#?}",
        link_edges
    );


    // ---------------------------------------------------------------------
    // TEST EDGE TRAVERSAL
    // ---------------------------------------------------------------------

    println!("\n========== EDGE TRAVERSAL ==========");

    println!("\nOutgoing edges:");
    for edge in graph.core.iter_outgoing_edges(node_id).unwrap() {
        println!("{:#?}", edge.unwrap());
    }

    println!("\nIncoming edges:");
    for edge in graph.core.iter_incoming_edges(node_id).unwrap() {
        println!("{:#?}", edge.unwrap());
    }

    // ---------------------------------------------------------------------
    // TEST GENERIC GRAPH EDGE TRAVERSAL
    // ---------------------------------------------------------------------

    let outgoing_edge_ids = collect_outgoing_edge_ids(&graph, node_id).unwrap();

    println!("\nOutgoing edge IDs for node 54324:");
    for edge_id in &outgoing_edge_ids {
        println!("{:#?}", edge_id);
    }

    // Compare the generic trait-based API with the concrete CoreGraph API.
    let direct_edge_ids: Vec<_> = graph
        .core
        .iter_outgoing_edges(node_id)
        .unwrap()
        .map(|edge| edge.unwrap().edge_id)
        .collect();

    assert_eq!(outgoing_edge_ids, direct_edge_ids);
    println!("\nOutgoing edge ID checks passed.");



    // ---------------------------------------------------------------------
    // TEST BASIC DIJKSTRA
    // ---------------------------------------------------------------------

    println!("\n========== BASIC DIJKSTRA ==========");

    let start_node = "54324";

    let distances = basic_dijkstra(
        &graph,
        start_node,
    )
    .unwrap();

    println!(
        "\nDijkstra from node {} - {} reachable nodes:",
        start_node,
        distances.len()
    );

    // Print distances using external node IDs.
    for (node_id, distance) in &distances {
        let external_id = graph
            .interface
            .get_node_external_id(node_id)
            .unwrap();

        println!(
            "Node: {} | EngineId: {} | Distance: {}",
            external_id,
            node_id,
            distance
        );
    }


    // ---------------------------------------------------------------------
    // TEST DIJKSTRA RESULTS
    // ---------------------------------------------------------------------

    let start_id = graph
        .interface
        .get_node_engine_id(start_node)
        .unwrap();

    assert_eq!(
        distances.get(start_id),
        Some(&0.0)
    );

    // Check that all computed distances are valid.
    assert!(
        distances.values().all(|distance| {
            distance.is_finite() && *distance >= 0.0
        })
    );

    // Check a known direct edge from the test dataset:
    // 54324 -> 54321, weight = 1.0.
    let target_id = graph
        .interface
        .get_node_engine_id("54321")
        .unwrap();

    assert_eq!(
        distances.get(target_id),
        Some(&1.0)
    );

    println!("\nBasic Dijkstra checks passed.");

    // ---------------------------------------------------------------------
    // TEST BELLMAN FORD
    // ---------------------------------------------------------------------

    let start_node = "54324";
    let bf = basic_bellman_ford(
        &graph,
        &start_node,
        4
    );
    println!("\nBellman Ford:\n{:#?}",bf);

    // ---------------------------------------------------------------------
    // Build Graph acyclic
    // ---------------------------------------------------------------------
    let dag_nodes: Nodes = vec![
        node1,
        node2,
        node3,
        node4,
        node5,
        node6,
        node7,
        node8,
    ];

    let dag_edges: Edges = vec![
        edge1,
        edge2,
        edge3,
        edge4,
        edge5,
        edge6,
        edge7,
        edge8,
        edge9,
        edge10,
    ];
    let mut dag_builder = GraphBuilder::new(
        Direction::Directed,
        Multiplicity::Multi,
        TemporalMode::Optional,
    );

    let node_construction =
        dag_builder.initialize_nodes(dag_nodes);

    let edge_construction =
        dag_builder.initialize_edges(dag_edges);

    let metrics =
        dag_builder.calculate_metrics();

    let dag = dag_builder.build().unwrap();

    // ---------------------------------------------------------------------
    // TEST KAHN
    // ---------------------------------------------------------------------

    let bk = basic_kahn(
        &dag,
        4
    );
    println!("\nKahn:\n{:#?}",bk);

    // ---------------------------------------------------------------------
    // TEST A*
    // ---------------------------------------------------------------------

    let heuristic = |_current: EngineId, _goal: EngineId| -> f64 {
        0.0
    };

    let astar = basic_astar(
        &graph,
        "54324",
        "54325",
        4,
        heuristic,
    );

    println!("\nA *:\n{:#?}",astar);    

    // ---------------------------------------------------------------------
    // TEST Tarjan
    // ---------------------------------------------------------------------
    let tarjan = basic_tarjan(&graph);

    println!("\nTarjan:\n{:#?}",tarjan);

    // ---------------------------------------------------------------------
    // TEST Kosaraju
    // ---------------------------------------------------------------------
    let kosaraju = basic_kosaraju(&graph);
    println!("\nKosaraju:\n{:#?}",kosaraju);

}

