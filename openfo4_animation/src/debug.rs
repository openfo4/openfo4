use std::collections::{HashMap, VecDeque};

use openfo4_common::collections::slab::Slab;

use crate::AnimationGraph;
use crate::nodes::GraphNode;

#[derive(Clone, Debug)]
pub struct DebugGraph {
    pub nodes: Slab<usize, Node>,
    pub edges: Vec<(usize, usize)>,
}

impl DebugGraph {
    pub fn new(graph: &AnimationGraph) -> Self {
        let mut nodes = Slab::new();
        let mut edges = Vec::new();

        let mut queue = VecDeque::new();

        let mut node_to_id = HashMap::new();

        if let Some(root) = &graph.root {
            let id = nodes.insert(Node {
                id: *root,
                name: "Root".to_owned(),
            });
            // node_to_id.insert(*root, id);
            queue.push_back((id, *root));
        }

        while let Some((parent, node_id)) = queue.pop_front() {
            let node = &graph.nodes[node_id];

            if let Some(id) = node_to_id.get(&node_id) {
                edges.push((parent, *id));
                continue;
            }

            let id = nodes.insert(Node {
                id: node_id,
                name: node.name.clone(),
            });
            node_to_id.insert(node_id, id);

            edges.push((parent, id));

            for children in node.children() {
                queue.push_back((id, children));
            }
        }

        Self { nodes, edges }
    }
}

#[derive(Clone, Debug)]
pub struct Node {
    pub id: usize,
    pub name: String,
}
