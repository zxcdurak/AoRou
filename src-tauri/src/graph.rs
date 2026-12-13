use crate::dsp::EqBandParameters;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt::{Display, Formatter};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChannelLayout {
    Mono,
    Stereo,
}

impl ChannelLayout {
    pub(crate) fn count(self) -> usize {
        match self {
            Self::Mono => 1,
            Self::Stereo => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NodeKind {
    Input {
        channels: ChannelLayout,
    },
    Gain {
        channels: ChannelLayout,
        gain_db: f32,
    },
    Mute {
        channels: ChannelLayout,
        muted: bool,
    },
    Eq {
        channels: ChannelLayout,
        bands: [EqBandParameters; 3],
    },
    Mixer {
        channels: ChannelLayout,
        input_count: u8,
    },
    Limiter {
        channels: ChannelLayout,
        ceiling_dbfs: f32,
        release_ms: f32,
    },
    Meter {
        channels: ChannelLayout,
    },
    ChannelMapper,
    Output {
        channels: ChannelLayout,
    },
}

impl NodeKind {
    pub(crate) fn input_slot(self, port: &str) -> Option<usize> {
        match self {
            Self::Input { .. } => None,
            Self::Mixer { input_count, .. } => mixer_port_index(port)
                .filter(|index| *index < input_count)
                .map(usize::from),
            _ if port == "in" => Some(0),
            _ => None,
        }
    }

    pub(crate) fn required_input_count(self) -> usize {
        match self {
            Self::Input { .. } => 0,
            Self::Mixer { input_count, .. } => usize::from(input_count),
            _ => 1,
        }
    }

    pub(crate) fn buffer_channels(self) -> usize {
        match self {
            Self::ChannelMapper => 2,
            Self::Input { channels }
            | Self::Gain { channels, .. }
            | Self::Mute { channels, .. }
            | Self::Eq { channels, .. }
            | Self::Mixer { channels, .. }
            | Self::Limiter { channels, .. }
            | Self::Meter { channels }
            | Self::Output { channels } => channels.count(),
        }
    }

    fn input_channels(self, port: &str) -> Option<ChannelLayout> {
        match (self, port) {
            (
                Self::Gain { channels, .. }
                | Self::Mute { channels, .. }
                | Self::Eq { channels, .. }
                | Self::Limiter { channels, .. }
                | Self::Meter { channels }
                | Self::Output { channels },
                "in",
            ) => Some(channels),
            (
                Self::Mixer {
                    channels,
                    input_count,
                },
                port,
            ) if mixer_port_index(port).is_some_and(|index| index < input_count) => Some(channels),
            (Self::ChannelMapper, "in") => Some(ChannelLayout::Mono),
            _ => None,
        }
    }

    fn output_channels(self, port: &str) -> Option<ChannelLayout> {
        match (self, port) {
            (
                Self::Input { channels }
                | Self::Gain { channels, .. }
                | Self::Mute { channels, .. }
                | Self::Eq { channels, .. }
                | Self::Mixer { channels, .. }
                | Self::Limiter { channels, .. }
                | Self::Meter { channels },
                "out",
            ) => Some(channels),
            (Self::ChannelMapper, "out") => Some(ChannelLayout::Stereo),
            _ => None,
        }
    }
}

fn mixer_port_index(port: &str) -> Option<u8> {
    port.strip_prefix("in")?.parse::<u8>().ok()?.checked_sub(1)
}

#[derive(Debug, Clone, PartialEq)]
pub struct GraphNode {
    pub id: String,
    pub kind: NodeKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphEdge {
    pub source: String,
    pub source_port: String,
    pub target: String,
    pub target_port: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Graph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledGraph {
    /// Node identifiers in deterministic source-to-sink execution order.
    pub processing_order: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphError {
    InvalidNodeId(String),
    DuplicateNodeId(String),
    MissingSource(String),
    MissingTarget(String),
    InvalidSourcePort { node: String, port: String },
    InvalidTargetPort { node: String, port: String },
    ChannelMismatch { source: String, target: String },
    DuplicateEdge { source: String, target: String },
    OccupiedInputPort { node: String, port: String },
    InvalidMixerInputCount { node: String, input_count: u8 },
    Cycle,
}

impl Display for GraphError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidNodeId(id) => write!(formatter, "Node identifier is empty: {id:?}"),
            Self::DuplicateNodeId(id) => write!(formatter, "Duplicate node identifier: {id}"),
            Self::MissingSource(id) => write!(formatter, "Connection source does not exist: {id}"),
            Self::MissingTarget(id) => write!(formatter, "Connection target does not exist: {id}"),
            Self::InvalidSourcePort { node, port } => write!(
                formatter,
                "Output port {port} does not exist on node {node}"
            ),
            Self::InvalidTargetPort { node, port } => {
                write!(formatter, "Input port {port} does not exist on node {node}")
            }
            Self::ChannelMismatch { source, target } => write!(
                formatter,
                "Audio channel layout mismatch: {source} -> {target}"
            ),
            Self::DuplicateEdge { source, target } => {
                write!(formatter, "Duplicate connection: {source} -> {target}")
            }
            Self::OccupiedInputPort { node, port } => write!(
                formatter,
                "Input port {port} on node {node} already has a connection"
            ),
            Self::InvalidMixerInputCount { node, input_count } => write!(
                formatter,
                "Mixer {node} must have at least two inputs; got {input_count}"
            ),
            Self::Cycle => formatter.write_str("Audio graph contains a cycle"),
        }
    }
}

impl Error for GraphError {}

impl Graph {
    /// Validates nodes, ports, channel layouts and cycles, then compiles a stable topological order.
    ///
    /// Compilation runs on the control/offline path. The result is metadata only;
    /// this module does not allocate or execute audio buffers in a callback.
    pub fn compile(&self) -> Result<CompiledGraph, GraphError> {
        let mut nodes = BTreeMap::new();
        for node in &self.nodes {
            if node.id.trim().is_empty() {
                return Err(GraphError::InvalidNodeId(node.id.clone()));
            }
            if let NodeKind::Mixer { input_count, .. } = node.kind
                && input_count < 2
            {
                return Err(GraphError::InvalidMixerInputCount {
                    node: node.id.clone(),
                    input_count,
                });
            }
            if nodes.insert(node.id.as_str(), node.kind).is_some() {
                return Err(GraphError::DuplicateNodeId(node.id.clone()));
            }
        }

        let mut indegree = nodes
            .keys()
            .map(|id| (*id, 0_usize))
            .collect::<BTreeMap<_, _>>();
        let mut outgoing = BTreeMap::<&str, Vec<&str>>::new();
        let mut seen_edges = BTreeSet::new();
        let mut occupied_inputs = BTreeSet::new();
        for edge in &self.edges {
            let Some(source_kind) = nodes.get(edge.source.as_str()).copied() else {
                return Err(GraphError::MissingSource(edge.source.clone()));
            };
            let Some(target_kind) = nodes.get(edge.target.as_str()).copied() else {
                return Err(GraphError::MissingTarget(edge.target.clone()));
            };
            if !seen_edges.insert((
                edge.source.as_str(),
                edge.source_port.as_str(),
                edge.target.as_str(),
                edge.target_port.as_str(),
            )) {
                return Err(GraphError::DuplicateEdge {
                    source: edge.source.clone(),
                    target: edge.target.clone(),
                });
            }
            let Some(source_channels) = source_kind.output_channels(&edge.source_port) else {
                return Err(GraphError::InvalidSourcePort {
                    node: edge.source.clone(),
                    port: edge.source_port.clone(),
                });
            };
            let Some(target_channels) = target_kind.input_channels(&edge.target_port) else {
                return Err(GraphError::InvalidTargetPort {
                    node: edge.target.clone(),
                    port: edge.target_port.clone(),
                });
            };
            if source_channels != target_channels {
                return Err(GraphError::ChannelMismatch {
                    source: edge.source.clone(),
                    target: edge.target.clone(),
                });
            }
            if !occupied_inputs.insert((edge.target.as_str(), edge.target_port.as_str())) {
                return Err(GraphError::OccupiedInputPort {
                    node: edge.target.clone(),
                    port: edge.target_port.clone(),
                });
            }
            let count = indegree
                .get_mut(edge.target.as_str())
                .ok_or_else(|| GraphError::MissingTarget(edge.target.clone()))?;
            *count += 1;
            outgoing
                .entry(edge.source.as_str())
                .or_default()
                .push(edge.target.as_str());
        }

        let mut ready = indegree
            .iter()
            .filter_map(|(id, count)| (*count == 0).then_some(*id))
            .collect::<BTreeSet<_>>();
        let mut processing_order = Vec::with_capacity(nodes.len());
        while let Some(id) = ready.pop_first() {
            processing_order.push(id.to_owned());
            if let Some(targets) = outgoing.get(id) {
                for target in targets {
                    let Some(count) = indegree.get_mut(*target) else {
                        return Err(GraphError::MissingTarget((*target).to_owned()));
                    };
                    *count -= 1;
                    if *count == 0 {
                        ready.insert(target);
                    }
                }
            }
        }
        if processing_order.len() != nodes.len() {
            return Err(GraphError::Cycle);
        }
        Ok(CompiledGraph { processing_order })
    }
}

#[cfg(test)]
mod tests {
    use super::{ChannelLayout as C, Graph, GraphEdge, GraphError, GraphNode, NodeKind as K};

    fn node(id: &str, kind: K) -> GraphNode {
        GraphNode {
            id: id.into(),
            kind,
        }
    }
    fn edge(source: &str, source_port: &str, target: &str, target_port: &str) -> GraphEdge {
        GraphEdge {
            source: source.into(),
            source_port: source_port.into(),
            target: target.into(),
            target_port: target_port.into(),
        }
    }

    #[test]
    fn compiles_deterministic_order_independent_of_insertion_order() {
        let graph = Graph {
            nodes: vec![
                node(
                    "out",
                    K::Output {
                        channels: C::Stereo,
                    },
                ),
                node(
                    "gain",
                    K::Gain {
                        channels: C::Stereo,
                        gain_db: 0.0,
                    },
                ),
                node(
                    "in",
                    K::Input {
                        channels: C::Stereo,
                    },
                ),
            ],
            edges: vec![
                edge("gain", "out", "out", "in"),
                edge("in", "out", "gain", "in"),
            ],
        };
        assert_eq!(
            graph.compile().unwrap().processing_order,
            ["in", "gain", "out"]
        );
    }

    #[test]
    fn rejects_empty_and_duplicate_node_ids() {
        let empty = Graph {
            nodes: vec![node("  ", K::Input { channels: C::Mono })],
            edges: vec![],
        };
        assert!(matches!(empty.compile(), Err(GraphError::InvalidNodeId(_))));
        let duplicate = Graph {
            nodes: vec![
                node("same", K::Input { channels: C::Mono }),
                node("same", K::Output { channels: C::Mono }),
            ],
            edges: vec![],
        };
        assert!(matches!(
            duplicate.compile(),
            Err(GraphError::DuplicateNodeId(_))
        ));
    }

    #[test]
    fn rejects_missing_nodes_invalid_ports_and_duplicate_edges() {
        let missing = Graph {
            nodes: vec![node("in", K::Input { channels: C::Mono })],
            edges: vec![edge("in", "out", "missing", "in")],
        };
        assert!(matches!(
            missing.compile(),
            Err(GraphError::MissingTarget(_))
        ));
        let invalid_port = Graph {
            nodes: vec![
                node("in", K::Input { channels: C::Mono }),
                node("out", K::Output { channels: C::Mono }),
            ],
            edges: vec![edge("in", "bad", "out", "in")],
        };
        assert!(matches!(
            invalid_port.compile(),
            Err(GraphError::InvalidSourcePort { .. })
        ));
        let duplicate = Graph {
            nodes: vec![
                node("in", K::Input { channels: C::Mono }),
                node("out", K::Output { channels: C::Mono }),
            ],
            edges: vec![
                edge("in", "out", "out", "in"),
                edge("in", "out", "out", "in"),
            ],
        };
        assert!(matches!(
            duplicate.compile(),
            Err(GraphError::DuplicateEdge { .. })
        ));
    }

    #[test]
    fn validates_channel_layouts_and_channel_mapper_ports() {
        let mismatch = Graph {
            nodes: vec![
                node("in", K::Input { channels: C::Mono }),
                node(
                    "out",
                    K::Output {
                        channels: C::Stereo,
                    },
                ),
            ],
            edges: vec![edge("in", "out", "out", "in")],
        };
        assert!(matches!(
            mismatch.compile(),
            Err(GraphError::ChannelMismatch { .. })
        ));
        let mapped = Graph {
            nodes: vec![
                node("in", K::Input { channels: C::Mono }),
                node("map", K::ChannelMapper),
                node(
                    "out",
                    K::Output {
                        channels: C::Stereo,
                    },
                ),
            ],
            edges: vec![
                edge("in", "out", "map", "in"),
                edge("map", "out", "out", "in"),
            ],
        };
        assert!(mapped.compile().is_ok());
    }

    #[test]
    fn allows_fan_out_and_requires_explicit_mixer_ports() {
        let fan_out = Graph {
            nodes: vec![
                node(
                    "in",
                    K::Input {
                        channels: C::Stereo,
                    },
                ),
                node(
                    "a",
                    K::Output {
                        channels: C::Stereo,
                    },
                ),
                node(
                    "b",
                    K::Output {
                        channels: C::Stereo,
                    },
                ),
            ],
            edges: vec![edge("in", "out", "a", "in"), edge("in", "out", "b", "in")],
        };
        assert!(fan_out.compile().is_ok());
        let mixer = Graph {
            nodes: vec![
                node(
                    "a",
                    K::Input {
                        channels: C::Stereo,
                    },
                ),
                node(
                    "b",
                    K::Input {
                        channels: C::Stereo,
                    },
                ),
                node(
                    "mix",
                    K::Mixer {
                        channels: C::Stereo,
                        input_count: 2,
                    },
                ),
                node(
                    "out",
                    K::Output {
                        channels: C::Stereo,
                    },
                ),
            ],
            edges: vec![
                edge("a", "out", "mix", "in1"),
                edge("b", "out", "mix", "in2"),
                edge("mix", "out", "out", "in"),
            ],
        };
        assert!(mixer.compile().is_ok());
        let occupied = Graph {
            nodes: vec![
                node(
                    "a",
                    K::Input {
                        channels: C::Stereo,
                    },
                ),
                node(
                    "b",
                    K::Input {
                        channels: C::Stereo,
                    },
                ),
                node(
                    "out",
                    K::Output {
                        channels: C::Stereo,
                    },
                ),
            ],
            edges: vec![edge("a", "out", "out", "in"), edge("b", "out", "out", "in")],
        };
        assert!(matches!(
            occupied.compile(),
            Err(GraphError::OccupiedInputPort { .. })
        ));
        let invalid_mixer_port = Graph {
            nodes: vec![
                node(
                    "a",
                    K::Input {
                        channels: C::Stereo,
                    },
                ),
                node(
                    "mix",
                    K::Mixer {
                        channels: C::Stereo,
                        input_count: 2,
                    },
                ),
            ],
            edges: vec![edge("a", "out", "mix", "in3")],
        };
        assert!(matches!(
            invalid_mixer_port.compile(),
            Err(GraphError::InvalidTargetPort { .. })
        ));
        let mixer_with_invalid_input_count = Graph {
            nodes: vec![node(
                "mix",
                K::Mixer {
                    channels: C::Stereo,
                    input_count: 1,
                },
            )],
            edges: vec![],
        };
        assert!(matches!(
            mixer_with_invalid_input_count.compile(),
            Err(GraphError::InvalidMixerInputCount { input_count: 1, .. })
        ));
    }

    #[test]
    fn rejects_cycles() {
        let graph = Graph {
            nodes: vec![
                node(
                    "a",
                    K::Gain {
                        channels: C::Stereo,
                        gain_db: 0.0,
                    },
                ),
                node(
                    "b",
                    K::Mute {
                        channels: C::Stereo,
                        muted: false,
                    },
                ),
            ],
            edges: vec![edge("a", "out", "b", "in"), edge("b", "out", "a", "in")],
        };
        assert_eq!(graph.compile(), Err(GraphError::Cycle));
    }
}
