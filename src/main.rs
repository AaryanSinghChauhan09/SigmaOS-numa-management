#![forbid(unsafe_code)]
fn main() {
    let nodes = numa_management::topology();
    println!(
        "local_node={:?} nodes={}",
        numa_management::local_node(),
        nodes.len()
    );
    for n in &nodes {
        println!(
            "node{}: {} cpus [{}] mem {:.1}/{:.1} GiB free={} distances={:?}",
            n.id,
            n.cpu_count,
            n.cpus
                .iter()
                .map(|c| c.to_string())
                .collect::<Vec<_>>()
                .join(","),
            n.mem_total_gb(),
            n.mem_total_gb(),
            n.mem_free_gb(),
            n.distances
        );
    }
    println!(
        "cpu_only={:?} imbalance={:.3}",
        numa_management::cpu_only_nodes(&nodes),
        numa_management::mem_imbalance(&nodes)
    );
}
