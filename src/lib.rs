#![forbid(unsafe_code)]
//! SigmaOS-numa-management — NUMA topology inspection.
//!
//! Reads /sys/devices/system/node/node*/{cpulist,meminfo} to
//! report per-node CPUs, memory, and distance matrix.

/// One NUMA node.
#[derive(Debug, Clone, Default)]
pub struct NumaNode {
    pub id: u32,
    pub cpus: Vec<usize>,
    pub cpu_count: usize,
    pub mem_total_kb: u64,
    pub mem_free_kb: u64,
    pub distances: Vec<u32>, // distance to each node (from nodeN/distance)
    pub online: bool,
}

impl NumaNode {
    pub fn mem_total_gb(&self) -> f64 {
        self.mem_total_kb as f64 / 1024.0 / 1024.0
    }
    pub fn mem_free_gb(&self) -> f64 {
        self.mem_free_kb as f64 / 1024.0 / 1024.0
    }
}

/// Parse cpulist "0-3,8-11,16".
pub fn parse_cpulist(s: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for part in s.trim().split(',') {
        if let Some((a, b)) = part.split_once('-') {
            if let (Ok(lo), Ok(hi)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>()) {
                out.extend(lo..=hi);
            }
        } else if let Ok(n) = part.trim().parse() {
            out.push(n);
        }
    }
    out
}

/// Parse node meminfo: "Node 0 MemTotal: 32847172 kB\nNode 0 MemFree: ..."
pub fn parse_node_meminfo(text: &str) -> BTreeMap2<u32, (u64, u64)> {
    let mut m = BTreeMap2::new();
    for l in text.lines() {
        let t = l.trim();
        if let Some(rest) = t.strip_prefix("Node ") {
            let mut it = rest.split_whitespace();
            if let Some(Ok(node)) = it.next().map(|s| s.parse::<u32>()) {
                let field = it.next().unwrap_or("");
                let val = it
                    .next()
                    .and_then(|v| v.trim_end_matches("kB").trim().parse::<u64>().ok())
                    .unwrap_or(0);
                let e = m.entry(node).or_insert((0, 0));
                if field == "MemTotal:" {
                    e.0 = val;
                } else if field == "MemFree:" {
                    e.1 = val;
                }
            }
        }
    }
    m
}

// tiny ordered map without importing BTreeMap twice
type BTreeMap2<K, V> = std::collections::BTreeMap<K, V>;

/// Read live NUMA topology.
pub fn topology() -> Vec<NumaNode> {
    let mut nodes = Vec::new();
    let base = "/sys/devices/system/node";
    if let Ok(rd) = std::fs::read_dir(base) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            let Some(id_s) = n.strip_prefix("node") else {
                continue;
            };
            let Ok(id) = id_s.parse::<u32>() else {
                continue;
            };
            let cpus = std::fs::read_to_string(e.path().join("cpulist"))
                .map(|s| parse_cpulist(&s))
                .unwrap_or_default();
            let meminfo = std::fs::read_to_string(e.path().join("meminfo"))
                .map(|s| parse_node_meminfo(&s))
                .unwrap_or_default();
            let (total, free) = meminfo.get(&id).copied().unwrap_or((0, 0));
            let online = std::fs::read_to_string(e.path().join("online"))
                .map(|s| s.trim() == "1")
                .unwrap_or(true); // no online file → assume online
                                  // distance matrix row: nodeN/distance
            let mut distances = Vec::new();
            for i in 0..16 {
                if let Ok(d) = std::fs::read_to_string(e.path().join(format!("distance/{i}"))) {
                    distances.push(d.trim().parse().unwrap_or(0));
                }
            }
            nodes.push(NumaNode {
                id,
                cpus: cpus.clone(),
                cpu_count: cpus.len(),
                mem_total_kb: total,
                mem_free_kb: free,
                distances,
                online,
            });
        }
    }
    nodes.sort_by_key(|n| n.id);
    nodes
}

/// Local node id via sched_getcpu-ish (/sys/devices/system/cpu/cpu*/node*).
pub fn local_node() -> Option<u32> {
    // /sys/devices/system/cpu/cpu0/node0 symlink exists per-cpu; use first online cpu
    if let Ok(rd) = std::fs::read_dir("/sys/devices/system/cpu") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with("cpu") && n[3..].chars().all(|c| c.is_ascii_digit()) {
                // online?
                if let Ok(t) = std::fs::read_to_string(e.path().join("online")) {
                    if t.trim() == "0" {
                        continue;
                    }
                }
                if let Ok(rd2) = std::fs::read_dir(e.path()) {
                    for sub in rd2.flatten() {
                        let sn = sub.file_name().to_string_lossy().to_string();
                        if let Some(rest) = sn.strip_prefix("node") {
                            return rest.parse().ok();
                        }
                    }
                }
                return Some(0);
            }
        }
    }
    None
}

/// Nodes without memory (CPU-only nodes).
pub fn cpu_only_nodes(nodes: &[NumaNode]) -> Vec<u32> {
    nodes
        .iter()
        .filter(|n| n.mem_total_kb == 0)
        .map(|n| n.id)
        .collect()
}

/// Imbalance: free memory variance across nodes.
pub fn mem_imbalance(nodes: &[NumaNode]) -> f64 {
    let frees: Vec<f64> = nodes.iter().map(|n| n.mem_free_gb()).collect();
    if frees.len() < 2 {
        return 0.0;
    }
    let mean = frees.iter().sum::<f64>() / frees.len() as f64;
    if mean == 0.0 {
        return 0.0;
    }
    let var = frees.iter().map(|f| (f - mean).powi(2)).sum::<f64>() / frees.len() as f64;
    var.sqrt() / mean
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpulist_parse() {
        assert_eq!(
            parse_cpulist("0-3,8-11,16"),
            vec![0, 1, 2, 3, 8, 9, 10, 11, 16]
        );
        assert_eq!(parse_cpulist("4"), vec![4]);
    }

    #[test]
    fn meminfo_parse() {
        let t = "Node 0 MemTotal:       32847172 kB\nNode 0 MemFree:         1234567 kB\nNode 1 MemTotal:        1000 kB\n";
        let m = parse_node_meminfo(t);
        assert_eq!(m.get(&0), Some(&(32847172, 1234567)));
        assert_eq!(m.get(&1), Some(&(1000, 0)));
    }

    #[test]
    fn live_topology() {
        let n = topology();
        assert!(!n.is_empty());
        assert!(n.iter().any(|x| x.cpu_count > 0));
    }
}
