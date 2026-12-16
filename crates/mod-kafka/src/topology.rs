//! Kafka Streams topologies, from the text `TopologyDescription` prints
//! (what a running app logs or exposes), as a graph and as Mermaid.
//!
//! ```text
//! Topologies:
//!    Sub-topology: 0
//!     Source: KSTREAM-SOURCE-0000000000 (topics: [orders])
//!       --> KSTREAM-FILTER-0000000001
//!     Processor: KSTREAM-FILTER-0000000001 (stores: [])
//!       --> KSTREAM-SINK-0000000002
//!       <-- KSTREAM-SOURCE-0000000000
//!     Sink: KSTREAM-SINK-0000000002 (topic: big-orders)
//!       <-- KSTREAM-FILTER-0000000001
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

/// A node of the topology.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Node {
    pub id: String,
    pub kind: &'static str,
    pub sub: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stores: Vec<String>,
}

/// A parsed topology.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Topology {
    pub subtopologies: Vec<String>,
    pub nodes: Vec<Node>,
    /// From → to, between nodes.
    pub edges: Vec<(String, String)>,
    pub sources: BTreeSet<String>,
    pub sinks: BTreeSet<String>,
    pub stores: BTreeSet<String>,
}

static SUB: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^\s*Sub-topology:\s*(\S+)(.*)$").ok());
static NODE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^\s*(Source|Processor|Sink):\s*(\S+)\s*(?:\((.*)\))?\s*$").ok());
static GLOBAL: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^\s*Global Stores:\s*(.*)$").ok());

fn list(s: &str) -> Vec<String> {
    s.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split(',')
        .map(|x| x.trim().to_owned())
        .filter(|x| !x.is_empty())
        .collect()
}

/// Parses the first topology description found in `text` (which may be a
/// log with other lines around it, or with log prefixes before each line).
///
/// # Errors
/// No topology in the text.
pub fn parse(text: &str) -> Result<Topology, String> {
    let (Some(sub_re), Some(node_re), Some(global_re)) =
        (SUB.as_ref(), NODE.as_ref(), GLOBAL.as_ref())
    else {
        return Err("internal pattern error".to_owned());
    };
    let mut t = Topology::default();
    let mut sub = String::new();
    let mut current: Option<usize> = None;
    let mut started = false;
    let mut edges: BTreeSet<(String, String)> = BTreeSet::new();
    for raw in text.lines() {
        // Log prefixes come before the description's own text.
        let line = [
            "Sub-topology:",
            "Source:",
            "Processor:",
            "Sink:",
            "-->",
            "<--",
            "Topologies:",
            "Global Stores:",
        ]
        .iter()
        .filter_map(|k| raw.find(k))
        .min()
        .map_or(raw, |i| &raw[i..]);
        if line.trim_start().starts_with("Topologies:") {
            if started && !t.nodes.is_empty() {
                break;
            }
            started = true;
            continue;
        }
        if let Some(c) = sub_re.captures(line) {
            started = true;
            sub = c[1].to_owned();
            t.subtopologies.push(sub.clone());
            current = None;
            continue;
        }
        if global_re.is_match(line) {
            continue;
        }
        if let Some(c) = node_re.captures(line) {
            if !started {
                continue;
            }
            let kind = match &c[1] {
                "Source" => "source",
                "Processor" => "processor",
                _ => "sink",
            };
            let attrs = c.get(3).map_or("", |m| m.as_str());
            let mut node = Node {
                id: c[2].to_owned(),
                kind,
                sub: sub.clone(),
                topics: Vec::new(),
                pattern: None,
                stores: Vec::new(),
            };
            // `topics: [a, b]`, `topicPattern: x.*`, `topic: out`,
            // `stores: [s1]`, `extractor class: …`.
            if let Some(i) = attrs.find("topics:") {
                let rest = &attrs[i + 7..];
                let end = rest.find(']').map_or(rest.len(), |e| e + 1);
                node.topics = list(&rest[..end]);
            } else if let Some(i) = attrs.find("topicPattern:") {
                node.pattern = Some(attrs[i + 13..].trim().to_owned());
            } else if let Some(i) = attrs.find("topic:") {
                node.topics = vec![attrs[i + 6..].trim().trim_end_matches(')').to_owned()];
            }
            if let Some(i) = attrs.find("stores:") {
                let rest = &attrs[i + 7..];
                let end = rest.find(']').map_or(rest.len(), |e| e + 1);
                node.stores = list(&rest[..end]);
            }
            match kind {
                "source" => t.sources.extend(node.topics.iter().cloned()),
                "sink" => t.sinks.extend(node.topics.iter().cloned()),
                _ => {}
            }
            t.stores.extend(node.stores.iter().cloned());
            t.nodes.push(node);
            current = Some(t.nodes.len() - 1);
            continue;
        }
        let trimmed = line.trim();
        if let (Some(rest), Some(i)) = (trimmed.strip_prefix("-->"), current) {
            for to in list(rest) {
                if to != "none" {
                    edges.insert((t.nodes[i].id.clone(), to));
                }
            }
            continue;
        }
        if let (Some(rest), Some(i)) = (trimmed.strip_prefix("<--"), current) {
            for from in list(rest) {
                if from != "none" {
                    edges.insert((from, t.nodes[i].id.clone()));
                }
            }
            continue;
        }
        if started
            && !t.nodes.is_empty()
            && !trimmed.is_empty()
            && !raw.starts_with([' ', '\t'])
            && !raw.contains("-->")
        {
            // The description has ended.
            break;
        }
    }
    if t.nodes.is_empty() {
        return Err("no Kafka Streams topology description found".to_owned());
    }
    t.edges = edges.into_iter().collect();
    Ok(t)
}

fn mid(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

impl Topology {
    /// Mermaid flowchart text: topics as rounded nodes, stores as
    /// cylinders, one box per sub-topology.
    #[must_use]
    pub fn mermaid(&self) -> String {
        let mut out = String::from("flowchart LR\n");
        let mut by_sub: BTreeMap<&str, Vec<&Node>> = BTreeMap::new();
        for n in &self.nodes {
            by_sub.entry(n.sub.as_str()).or_default().push(n);
        }
        for (sub, nodes) in &by_sub {
            out.push_str(&format!(
                "  subgraph st{} [\"Sub-topology {sub}\"]\n",
                mid(sub)
            ));
            for n in nodes {
                let short =
                    n.id.trim_start_matches("KSTREAM-")
                        .trim_start_matches("KTABLE-");
                out.push_str(&format!("    n_{}[\"{} {short}\"]\n", mid(&n.id), n.kind));
            }
            out.push_str("  end\n");
        }
        for t in self.sources.union(&self.sinks) {
            out.push_str(&format!("  t_{}([\"{t}\"])\n", mid(t)));
        }
        for s in &self.stores {
            out.push_str(&format!("  s_{}[(\"{s}\")]\n", mid(s)));
        }
        for n in &self.nodes {
            for t in &n.topics {
                match n.kind {
                    "source" => out.push_str(&format!("  t_{} --> n_{}\n", mid(t), mid(&n.id))),
                    _ => out.push_str(&format!("  n_{} --> t_{}\n", mid(&n.id), mid(t))),
                }
            }
            for s in &n.stores {
                out.push_str(&format!("  n_{} -.- s_{}\n", mid(&n.id), mid(s)));
            }
        }
        for (a, b) in &self.edges {
            out.push_str(&format!("  n_{} --> n_{}\n", mid(a), mid(b)));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    pub const SAMPLE: &str =
        "2026-12-16 10:00:01.000  INFO 1 --- [main] o.a.k.s.KafkaStreams : Topologies:
   Sub-topology: 0
    Source: KSTREAM-SOURCE-0000000000 (topics: [orders, orders-retry])
      --> KSTREAM-FILTER-0000000001
    Processor: KSTREAM-FILTER-0000000001 (stores: [])
      --> KSTREAM-MAPVALUES-0000000002, KSTREAM-SINK-0000000004
      <-- KSTREAM-SOURCE-0000000000
    Processor: KSTREAM-MAPVALUES-0000000002 (stores: [])
      --> KSTREAM-SINK-0000000003
      <-- KSTREAM-FILTER-0000000001
    Sink: KSTREAM-SINK-0000000003 (topic: KSTREAM-AGG-repartition)
      <-- KSTREAM-MAPVALUES-0000000002
    Sink: KSTREAM-SINK-0000000004 (topic: big-orders)
      <-- KSTREAM-FILTER-0000000001

  Sub-topology: 1
    Source: KSTREAM-SOURCE-0000000005 (topicPattern: payments-.*)
      --> KSTREAM-AGGREGATE-0000000006
    Processor: KSTREAM-AGGREGATE-0000000006 (stores: [totals-store])
      --> none
      <-- KSTREAM-SOURCE-0000000005

2026-12-16 10:00:02.000  INFO 1 --- [main] demo.App : Started";

    #[test]
    fn parses_a_logged_topology() {
        let t = parse(SAMPLE).unwrap();
        assert_eq!(t.subtopologies, ["0", "1"]);
        assert_eq!(t.nodes.len(), 7);
        assert_eq!(t.nodes[0].topics, ["orders", "orders-retry"]);
        assert_eq!(t.nodes[5].pattern.as_deref(), Some("payments-.*"));
        assert_eq!(t.nodes[6].stores, ["totals-store"]);
        assert!(t.sources.contains("orders"));
        assert!(t.sinks.contains("big-orders"));
        assert!(t.edges.contains(&(
            "KSTREAM-FILTER-0000000001".into(),
            "KSTREAM-SINK-0000000004".into()
        )));
        assert_eq!(
            t.edges.len(),
            5,
            "forward and backward links agree, no duplicates"
        );
        let m = t.mermaid();
        assert!(m.starts_with("flowchart LR"));
        assert!(m.contains("t_orders --> n_KSTREAM_SOURCE_0000000000"));
        assert!(m.contains("n_KSTREAM_SINK_0000000004 --> t_big_orders"));
        assert!(m.contains("s_totals_store[(\"totals-store\")]"));
        assert!(parse("nothing here").is_err());
    }
}
