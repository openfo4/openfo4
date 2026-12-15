use std::fmt::Write;

use openfo4_animation::BoneWeights;
use openfo4_animation::debug::DebugGraph;
use openfo4_animation::driver::AnimationDriver;

pub fn dump_graph(driver: &AnimationDriver) {
    let graph = DebugGraph::new(driver.graph());
    let active = driver.active_nodes();

    let weights = active
        .iter()
        .map(|node| driver.global_weight(*node).unwrap())
        .collect::<Vec<_>>();

    let buf = draw(&graph, &active, &weights);

    std::fs::write("/tmp/graph", buf.as_bytes()).unwrap();
}

pub fn draw(graph: &DebugGraph, active: &[usize], weights: &[&BoneWeights]) -> String {
    let mut buf = String::from("digraph {");

    for (index, node) in &graph.nodes {
        let mut label = node.name.replace("\\", "\\\\");
        let mut color = "white";

        if let Some(index) = active.iter().position(|v| *v == node.id) {
            color = "green";

            let max_weight = match &weights[index] {
                BoneWeights::Shared(v) => *v,
                BoneWeights::Unique(v) => v.iter().copied().max_by(f32::total_cmp).unwrap_or(0.0),
            };

            if max_weight == 0.0 {
                color = "red";
            }

            write!(label, " [MW={}]", max_weight).unwrap();
        }

        writeln!(
            buf,
            "{} [label = \"{}\", fillcolor = {}]",
            index,
            label.replace("[", "\\[").replace("]", "\\]"),
            color,
        )
        .unwrap();
    }

    for (src, dst) in &graph.edges {
        writeln!(buf, "{} -> {}", src, dst).unwrap();
    }

    writeln!(buf, "}}").unwrap();

    buf
}
