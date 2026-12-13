use crate::graph::ChannelLayout;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::error::Error;
use std::fmt::{Display, Formatter};

pub const PROJECT_FORMAT: &str = "aurou-project";
pub const PROJECT_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectDocumentV1 {
    pub format: String,
    pub schema_version: u32,
    pub project_id: String,
    pub graph: ProjectGraphV1,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub viewport: Option<ProjectViewportV1>,
}

impl ProjectDocumentV1 {
    pub fn new(
        project_id: impl Into<String>,
        graph: ProjectGraphV1,
        viewport: Option<ProjectViewportV1>,
    ) -> Self {
        Self {
            format: PROJECT_FORMAT.into(),
            schema_version: PROJECT_SCHEMA_VERSION,
            project_id: project_id.into(),
            graph,
            viewport,
        }
    }

    /// Encodes this document as compact UTF-8 JSON after checking its invariants.
    pub fn to_json(&self) -> Result<String, ProjectFileError> {
        self.validate()?;
        serde_json::to_string(self)
            .map_err(|error| ProjectFileError::InvalidDocument(error.to_string()))
    }

    /// Decodes only the explicitly supported project format and schema version.
    pub fn from_json(json: &str) -> Result<Self, ProjectFileError> {
        let envelope: Value = serde_json::from_str(json)
            .map_err(|error| ProjectFileError::MalformedJson(error.to_string()))?;
        let format = envelope
            .get("format")
            .and_then(Value::as_str)
            .ok_or(ProjectFileError::MissingFormat)?;
        if format != PROJECT_FORMAT {
            return Err(ProjectFileError::UnsupportedFormat(format.to_owned()));
        }
        let version = envelope
            .get("schemaVersion")
            .and_then(Value::as_u64)
            .ok_or(ProjectFileError::MissingOrInvalidSchemaVersion)?;
        if version != u64::from(PROJECT_SCHEMA_VERSION) {
            return Err(ProjectFileError::UnsupportedSchemaVersion {
                found: version,
                supported: PROJECT_SCHEMA_VERSION,
            });
        }

        let document: Self = serde_json::from_value(envelope)
            .map_err(|error| ProjectFileError::InvalidDocument(error.to_string()))?;
        document.validate()?;
        Ok(document)
    }

    pub fn validate(&self) -> Result<(), ProjectFileError> {
        if self.format != PROJECT_FORMAT {
            return Err(ProjectFileError::UnsupportedFormat(self.format.clone()));
        }
        if self.schema_version != PROJECT_SCHEMA_VERSION {
            return Err(ProjectFileError::UnsupportedSchemaVersion {
                found: u64::from(self.schema_version),
                supported: PROJECT_SCHEMA_VERSION,
            });
        }
        if self.project_id.trim().is_empty() {
            return Err(ProjectFileError::EmptyProjectId);
        }
        self.graph.validate()?;
        if let Some(viewport) = &self.viewport
            && (!viewport.x.is_finite()
                || !viewport.y.is_finite()
                || !viewport.zoom.is_finite()
                || viewport.zoom <= 0.0)
        {
            return Err(ProjectFileError::InvalidViewport);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectGraphV1 {
    pub nodes: Vec<ProjectNodeV1>,
    pub edges: Vec<ProjectEdgeV1>,
}

impl ProjectGraphV1 {
    fn validate(&self) -> Result<(), ProjectFileError> {
        let mut node_ids = BTreeSet::new();
        for node in &self.nodes {
            if node.id.trim().is_empty() {
                return Err(ProjectFileError::EmptyNodeId);
            }
            if !node_ids.insert(node.id.as_str()) {
                return Err(ProjectFileError::DuplicateNodeId(node.id.clone()));
            }
            if !node.position.x.is_finite() || !node.position.y.is_finite() {
                return Err(ProjectFileError::InvalidNodePosition(node.id.clone()));
            }
            node.kind.validate(&node.id)?;
        }

        let mut edge_ids = BTreeSet::new();
        for edge in &self.edges {
            if edge.id.trim().is_empty() {
                return Err(ProjectFileError::EmptyEdgeId);
            }
            if !edge_ids.insert(edge.id.as_str()) {
                return Err(ProjectFileError::DuplicateEdgeId(edge.id.clone()));
            }
            if !node_ids.contains(edge.source.as_str()) {
                return Err(ProjectFileError::MissingEdgeNode {
                    edge: edge.id.clone(),
                    node: edge.source.clone(),
                });
            }
            if !node_ids.contains(edge.target.as_str()) {
                return Err(ProjectFileError::MissingEdgeNode {
                    edge: edge.id.clone(),
                    node: edge.target.clone(),
                });
            }
            if edge.source_port.trim().is_empty() || edge.target_port.trim().is_empty() {
                return Err(ProjectFileError::EmptyEdgePort(edge.id.clone()));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectPositionV1 {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectViewportV1 {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectNodeV1 {
    pub id: String,
    pub position: ProjectPositionV1,
    pub kind: ProjectNodeKindV1,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum ProjectNodeKindV1 {
    Microphone {
        channels: ChannelLayout,
        #[serde(skip_serializing_if = "Option::is_none")]
        device: Option<ProjectDeviceReferenceV1>,
    },
    System {
        channels: ChannelLayout,
        #[serde(skip_serializing_if = "Option::is_none")]
        device: Option<ProjectDeviceReferenceV1>,
    },
    Test {
        channels: ChannelLayout,
    },
    Gain {
        channels: ChannelLayout,
        gain_db: f32,
        bypass: bool,
    },
    Mute {
        channels: ChannelLayout,
        muted: bool,
        bypass: bool,
    },
    Eq {
        channels: ChannelLayout,
        bands: [ProjectEqBandV1; 3],
        bypass: bool,
    },
    Pan {
        channels: ChannelLayout,
        balance: f32,
        bypass: bool,
    },
    Limiter {
        channels: ChannelLayout,
        ceiling_dbfs: f32,
        release_ms: f32,
        bypass: bool,
    },
    Mixer {
        channels: ChannelLayout,
        input_count: u8,
    },
    Mapper,
    Meter {
        channels: ChannelLayout,
    },
    Output {
        channels: ChannelLayout,
        #[serde(skip_serializing_if = "Option::is_none")]
        device: Option<ProjectDeviceReferenceV1>,
    },
}

impl ProjectNodeKindV1 {
    fn validate(&self, node_id: &str) -> Result<(), ProjectFileError> {
        let invalid = |parameter| ProjectFileError::InvalidNodeParameter {
            node: node_id.to_owned(),
            parameter,
        };
        let check_device = |device: &Option<ProjectDeviceReferenceV1>| {
            if device
                .as_ref()
                .is_some_and(|reference| reference.endpoint_id.trim().is_empty())
            {
                Err(ProjectFileError::EmptyDeviceEndpointId(node_id.to_owned()))
            } else {
                Ok(())
            }
        };

        match self {
            Self::Microphone { device, .. }
            | Self::System { device, .. }
            | Self::Output { device, .. } => check_device(device),
            Self::Gain { gain_db, .. }
                if !gain_db.is_finite() || !(-120.0..=24.0).contains(gain_db) =>
            {
                Err(invalid("gainDb"))
            }
            Self::Eq { bands, .. } => {
                for band in bands {
                    if !band.frequency_hz.is_finite() || band.frequency_hz <= 0.0 {
                        return Err(invalid("bands.frequencyHz"));
                    }
                    if !band.gain_db.is_finite() || !(-24.0..=24.0).contains(&band.gain_db) {
                        return Err(invalid("bands.gainDb"));
                    }
                    if !band.q.is_finite() || !(0.1..=18.0).contains(&band.q) {
                        return Err(invalid("bands.q"));
                    }
                }
                Ok(())
            }
            Self::Pan { balance, .. }
                if !balance.is_finite() || !(-1.0..=1.0).contains(balance) =>
            {
                Err(invalid("balance"))
            }
            Self::Limiter {
                ceiling_dbfs,
                release_ms,
                ..
            } if !ceiling_dbfs.is_finite()
                || !(-24.0..=0.0).contains(ceiling_dbfs)
                || !release_ms.is_finite()
                || !(1.0..=1000.0).contains(release_ms) =>
            {
                Err(invalid("limiter"))
            }
            Self::Mixer { input_count, .. } if *input_count < 2 => {
                Err(ProjectFileError::InvalidMixerInputCount {
                    node: node_id.to_owned(),
                    input_count: *input_count,
                })
            }
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectEqBandV1 {
    pub frequency_hz: f32,
    pub gain_db: f32,
    pub q: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectDeviceReferenceV1 {
    pub endpoint_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectEdgeV1 {
    pub id: String,
    pub source: String,
    pub source_port: String,
    pub target: String,
    pub target_port: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectFileError {
    MalformedJson(String),
    MissingFormat,
    UnsupportedFormat(String),
    MissingOrInvalidSchemaVersion,
    UnsupportedSchemaVersion {
        found: u64,
        supported: u32,
    },
    InvalidDocument(String),
    EmptyProjectId,
    EmptyNodeId,
    DuplicateNodeId(String),
    InvalidNodePosition(String),
    InvalidNodeParameter {
        node: String,
        parameter: &'static str,
    },
    EmptyDeviceEndpointId(String),
    InvalidMixerInputCount {
        node: String,
        input_count: u8,
    },
    EmptyEdgeId,
    DuplicateEdgeId(String),
    MissingEdgeNode {
        edge: String,
        node: String,
    },
    EmptyEdgePort(String),
    InvalidViewport,
}

impl Display for ProjectFileError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MalformedJson(error) => write!(formatter, "Malformed project JSON: {error}"),
            Self::MissingFormat => {
                formatter.write_str("Project format field is missing or invalid")
            }
            Self::UnsupportedFormat(format) => {
                write!(formatter, "Unsupported project format: {format}")
            }
            Self::MissingOrInvalidSchemaVersion => {
                formatter.write_str("Project schemaVersion field is missing or invalid")
            }
            Self::UnsupportedSchemaVersion { found, supported } => write!(
                formatter,
                "Unsupported project schema version {found}; this build supports version {supported}"
            ),
            Self::InvalidDocument(error) => write!(formatter, "Invalid project document: {error}"),
            Self::EmptyProjectId => formatter.write_str("Project ID must not be empty"),
            Self::EmptyNodeId => formatter.write_str("Project node ID must not be empty"),
            Self::DuplicateNodeId(id) => write!(formatter, "Duplicate project node ID: {id}"),
            Self::InvalidNodePosition(id) => {
                write!(formatter, "Node {id} has a non-finite position")
            }
            Self::InvalidNodeParameter { node, parameter } => {
                write!(formatter, "Node {node} has an invalid {parameter} value")
            }
            Self::EmptyDeviceEndpointId(node) => {
                write!(formatter, "Node {node} has an empty device endpoint ID")
            }
            Self::InvalidMixerInputCount { node, input_count } => write!(
                formatter,
                "Mixer node {node} must have at least two inputs, got {input_count}"
            ),
            Self::EmptyEdgeId => formatter.write_str("Project edge ID must not be empty"),
            Self::DuplicateEdgeId(id) => write!(formatter, "Duplicate project edge ID: {id}"),
            Self::MissingEdgeNode { edge, node } => {
                write!(formatter, "Edge {edge} references missing node {node}")
            }
            Self::EmptyEdgePort(edge) => write!(formatter, "Edge {edge} has an empty port ID"),
            Self::InvalidViewport => formatter.write_str("Project viewport values are invalid"),
        }
    }
}

impl Error for ProjectFileError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_document() -> ProjectDocumentV1 {
        ProjectDocumentV1::new(
            "project-1",
            ProjectGraphV1 {
                nodes: vec![
                    ProjectNodeV1 {
                        id: "mic-1".into(),
                        position: ProjectPositionV1 { x: 120.0, y: 80.0 },
                        kind: ProjectNodeKindV1::Microphone {
                            channels: ChannelLayout::Mono,
                            device: Some(ProjectDeviceReferenceV1 {
                                endpoint_id: "stable-endpoint-id".into(),
                                display_name: Some("Saved device name".into()),
                            }),
                        },
                    },
                    ProjectNodeV1 {
                        id: "gain-1".into(),
                        position: ProjectPositionV1 { x: 380.0, y: 80.0 },
                        kind: ProjectNodeKindV1::Gain {
                            channels: ChannelLayout::Mono,
                            gain_db: -3.0,
                            bypass: false,
                        },
                    },
                ],
                edges: vec![ProjectEdgeV1 {
                    id: "mic-1-out-gain-1-in".into(),
                    source: "mic-1".into(),
                    source_port: "out".into(),
                    target: "gain-1".into(),
                    target_port: "in".into(),
                }],
            },
            Some(ProjectViewportV1 {
                x: 20.0,
                y: -15.0,
                zoom: 0.85,
            }),
        )
    }

    #[test]
    fn project_document_round_trips_layout_graph_and_missing_device_reference() {
        let original = sample_document();
        let json = original.to_json().expect("project should encode");
        let decoded = ProjectDocumentV1::from_json(&json).expect("project should decode");
        assert_eq!(decoded, original);
        assert!(json.contains("\"schemaVersion\":1"));
        assert!(json.contains("stable-endpoint-id"));
        assert!(json.contains("\"position\""));
    }

    #[test]
    fn round_trips_every_supported_node_kind() {
        let bands = std::array::from_fn(|_| ProjectEqBandV1 {
            frequency_hz: 1000.0,
            gain_db: 0.0,
            q: 0.707,
        });
        let kinds = vec![
            ProjectNodeKindV1::Microphone {
                channels: ChannelLayout::Mono,
                device: None,
            },
            ProjectNodeKindV1::System {
                channels: ChannelLayout::Stereo,
                device: None,
            },
            ProjectNodeKindV1::Test {
                channels: ChannelLayout::Stereo,
            },
            ProjectNodeKindV1::Gain {
                channels: ChannelLayout::Stereo,
                gain_db: -3.0,
                bypass: false,
            },
            ProjectNodeKindV1::Mute {
                channels: ChannelLayout::Stereo,
                muted: true,
                bypass: false,
            },
            ProjectNodeKindV1::Eq {
                channels: ChannelLayout::Stereo,
                bands,
                bypass: true,
            },
            ProjectNodeKindV1::Pan {
                channels: ChannelLayout::Stereo,
                balance: -0.25,
                bypass: false,
            },
            ProjectNodeKindV1::Limiter {
                channels: ChannelLayout::Stereo,
                ceiling_dbfs: -1.0,
                release_ms: 100.0,
                bypass: false,
            },
            ProjectNodeKindV1::Mixer {
                channels: ChannelLayout::Stereo,
                input_count: 2,
            },
            ProjectNodeKindV1::Mapper,
            ProjectNodeKindV1::Meter {
                channels: ChannelLayout::Stereo,
            },
            ProjectNodeKindV1::Output {
                channels: ChannelLayout::Stereo,
                device: None,
            },
        ];
        let document = ProjectDocumentV1::new(
            "all-node-kinds",
            ProjectGraphV1 {
                nodes: kinds
                    .into_iter()
                    .enumerate()
                    .map(|(index, kind)| ProjectNodeV1 {
                        id: format!("node-{index}"),
                        position: ProjectPositionV1 {
                            x: index as f64 * 10.0,
                            y: 0.0,
                        },
                        kind,
                    })
                    .collect(),
                edges: vec![],
            },
            None,
        );

        let json = document.to_json().expect("all node kinds should encode");
        let decoded = ProjectDocumentV1::from_json(&json).expect("all node kinds should decode");
        assert_eq!(decoded, document);
    }

    #[test]
    fn rejects_empty_project_ids() {
        let mut document = sample_document();
        document.project_id = "  ".into();
        assert_eq!(document.validate(), Err(ProjectFileError::EmptyProjectId));
    }

    #[test]
    fn rejects_unknown_schema_versions_before_decoding_version_one() {
        let error = ProjectDocumentV1::from_json(
            r#"{"format":"aurou-project","schemaVersion":2,"graph":{"nodes":[],"edges":[]}}"#,
        )
        .expect_err("future versions must not be interpreted as v1");
        assert_eq!(
            error,
            ProjectFileError::UnsupportedSchemaVersion {
                found: 2,
                supported: PROJECT_SCHEMA_VERSION,
            }
        );
    }

    #[test]
    fn rejects_unknown_fields_in_schema_version_one() {
        let error = ProjectDocumentV1::from_json(
            r#"{"format":"aurou-project","schemaVersion":1,"projectId":"project-1","unexpected":true,"graph":{"nodes":[],"edges":[]}}"#,
        )
        .expect_err("unknown v1 fields must be rejected");
        assert!(matches!(error, ProjectFileError::InvalidDocument(_)));
    }

    #[test]
    fn rejects_duplicate_node_ids_and_dangling_edges() {
        let mut document = sample_document();
        document.graph.nodes.push(document.graph.nodes[0].clone());
        assert!(matches!(
            document.validate(),
            Err(ProjectFileError::DuplicateNodeId(_))
        ));

        let mut document = sample_document();
        document.graph.edges[0].target = "missing-node".into();
        assert!(matches!(
            document.validate(),
            Err(ProjectFileError::MissingEdgeNode { .. })
        ));
    }

    #[test]
    fn rejects_non_finite_positions_and_invalid_parameters() {
        let mut document = sample_document();
        document.graph.nodes[0].position.x = f64::NAN;
        assert!(matches!(
            document.to_json(),
            Err(ProjectFileError::InvalidNodePosition(_))
        ));

        let mut document = sample_document();
        document.graph.nodes[1].kind = ProjectNodeKindV1::Gain {
            channels: ChannelLayout::Stereo,
            gain_db: f32::INFINITY,
            bypass: false,
        };
        assert!(matches!(
            document.validate(),
            Err(ProjectFileError::InvalidNodeParameter { .. })
        ));
    }
}
