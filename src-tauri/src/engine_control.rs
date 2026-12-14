use crate::audio_engine::AudioBlockEngine;
use crate::audio_runtime::{
    WasapiGraphConfig, WasapiGraphWorker, WasapiStreamCounters, WasapiStreamState,
};
use crate::control_queue::engine_command_queue;
use crate::dsp::EqBandParameters;
use crate::graph::{ChannelLayout, Graph, GraphEdge, GraphNode, NodeKind};
use crate::graph_activation::graph_activation_queues;
use crate::project::{ProjectDocumentV1, ProjectNodeKindV1};
use crate::telemetry::{AudioTelemetryReceiver, audio_telemetry_queue};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, VecDeque};
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};

const ENGINE_SAMPLE_RATE_HZ: u32 = 48_000;
const ENGINE_MAX_BLOCK_FRAMES: usize = 256;
const QUEUE_CAPACITY: usize = 32;
const MAX_GRAPH_NODES: usize = 256;
const MAX_GRAPH_EDGES: usize = 1024;
const TELEMETRY_QUEUE_CAPACITY: usize = 4;
const TELEMETRY_REPORT_INTERVAL_FRAMES: usize = 2_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EngineLifecycle {
    Stopped,
    Starting,
    Running,
    Stopping,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeActivityResponse {
    pub node_id: String,
    pub peak_dbfs: f32,
    pub rms_dbfs: f32,
    pub clipping: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatusResponse {
    pub state: EngineLifecycle,
    pub graph_revision: Option<u64>,
    pub counters: Option<WasapiStreamCounters>,
    pub node_activity: Vec<NodeActivityResponse>,
    pub can_stop: bool,
    pub error: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EngineStartRequest {
    pub graph_revision: u64,
    pub project: ProjectDocumentV1,
}

#[derive(Default, Clone)]
pub struct EngineService {
    inner: Arc<Mutex<EngineServiceInner>>,
}

#[derive(Default)]
struct EngineServiceInner {
    state: EngineLifecycleDefault,
    graph_revision: Option<u64>,
    worker: Option<WasapiGraphWorker>,
    telemetry_receiver: Option<AudioTelemetryReceiver>,
    node_ids: Vec<String>,
    node_activity: Vec<NodeActivityResponse>,
    error: Option<String>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum EngineLifecycleDefault {
    #[default]
    Stopped,
    Starting,
    Running,
    Stopping,
    Failed,
}

impl EngineLifecycleDefault {
    fn public(self) -> EngineLifecycle {
        match self {
            Self::Stopped => EngineLifecycle::Stopped,
            Self::Starting => EngineLifecycle::Starting,
            Self::Running => EngineLifecycle::Running,
            Self::Stopping => EngineLifecycle::Stopping,
            Self::Failed => EngineLifecycle::Failed,
        }
    }
}

impl EngineService {
    pub fn start(&self, request: EngineStartRequest) -> Result<EngineStatusResponse, String> {
        {
            let mut inner = self.lock()?;
            if inner.worker.is_some()
                || matches!(
                    inner.state,
                    EngineLifecycleDefault::Starting | EngineLifecycleDefault::Stopping
                )
            {
                return Err("The audio engine is already active or changing state".into());
            }
            inner.state = EngineLifecycleDefault::Starting;
            inner.graph_revision = Some(request.graph_revision);
            inner.error = None;
        }

        let prepared = prepare_stream(request);
        match prepared {
            Ok((engine, config, telemetry_receiver, node_ids)) => {
                match WasapiGraphWorker::start(engine, config) {
                    Ok(worker) => {
                        let mut inner = self.lock()?;
                        inner.worker = Some(worker);
                        inner.telemetry_receiver = Some(telemetry_receiver);
                        inner.node_ids = node_ids;
                        inner.node_activity.clear();
                        inner.state = EngineLifecycleDefault::Starting;
                        drop(inner);
                        self.status()
                    }
                    Err(error) => self.fail_start(error.to_string()),
                }
            }
            Err(error) => self.fail_start(error),
        }
    }

    pub fn status(&self) -> Result<EngineStatusResponse, String> {
        let mut inner = self.lock()?;
        let mut counters = None;
        let worker_status = inner.worker.as_mut().map(|worker| {
            let snapshot = worker.snapshot();
            let worker_error = worker
                .try_result()
                .and_then(|result| result.as_ref().err().cloned());
            (snapshot, worker_error)
        });
        if let Some((snapshot, worker_error)) = worker_status {
            counters = Some(snapshot.counters);
            inner.state = match snapshot.state {
                WasapiStreamState::Starting => EngineLifecycleDefault::Starting,
                WasapiStreamState::Running => EngineLifecycleDefault::Running,
                WasapiStreamState::Stopped => EngineLifecycleDefault::Stopped,
                WasapiStreamState::Failed => EngineLifecycleDefault::Failed,
            };
            if let Some(error) = worker_error {
                inner.error = Some(error);
                inner.state = EngineLifecycleDefault::Failed;
            }
        }
        let latest_telemetry = inner
            .telemetry_receiver
            .as_mut()
            .and_then(|receiver| receiver.try_receive_latest());
        if let Some(snapshot) = latest_telemetry
            && Some(snapshot.graph_revision) == inner.graph_revision
        {
            let node_activity = snapshot.node_activities
                [..usize::from(snapshot.node_activity_count)]
                .iter()
                .filter_map(|activity| {
                    inner
                        .node_ids
                        .get(usize::from(activity.node_index))
                        .map(|node_id| NodeActivityResponse {
                            node_id: node_id.clone(),
                            peak_dbfs: activity.reading.peak_dbfs,
                            rms_dbfs: activity.reading.rms_dbfs,
                            clipping: activity.reading.clipping,
                        })
                })
                .collect();
            inner.node_activity = node_activity;
        }
        Ok(EngineStatusResponse {
            state: inner.state.public(),
            graph_revision: inner.graph_revision,
            counters,
            node_activity: inner.node_activity.clone(),
            can_stop: inner.worker.is_some(),
            error: inner.error.clone(),
        })
    }

    pub fn begin_stop(&self) -> Result<Option<WasapiGraphWorker>, String> {
        let mut inner = self.lock()?;
        if inner.state == EngineLifecycleDefault::Starting && inner.worker.is_none() {
            return Err("The audio engine is still preparing".into());
        }
        let worker = inner.worker.take();
        if worker.is_some() {
            inner.state = EngineLifecycleDefault::Stopping;
        }
        Ok(worker)
    }

    pub fn complete_stop(&self, result: Result<(), String>) -> Result<(), String> {
        let mut inner = self.lock()?;
        match result {
            Ok(()) => {
                inner.state = EngineLifecycleDefault::Stopped;
                inner.error = None;
            }
            Err(error) => {
                inner.state = EngineLifecycleDefault::Failed;
                inner.error = Some(error);
            }
        }
        inner.telemetry_receiver = None;
        inner.node_ids.clear();
        inner.node_activity.clear();
        Ok(())
    }

    fn fail_start(&self, error: String) -> Result<EngineStatusResponse, String> {
        let mut inner = self.lock()?;
        inner.state = EngineLifecycleDefault::Failed;
        inner.worker = None;
        inner.telemetry_receiver = None;
        inner.node_ids.clear();
        inner.node_activity.clear();
        inner.error = Some(error);
        drop(inner);
        self.status()
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, EngineServiceInner>, String> {
        self.inner
            .lock()
            .map_err(|_| "Audio engine control state is unavailable".to_string())
    }
}

fn prepare_stream(
    request: EngineStartRequest,
) -> Result<
    (
        AudioBlockEngine,
        WasapiGraphConfig,
        AudioTelemetryReceiver,
        Vec<String>,
    ),
    String,
> {
    if request.graph_revision == 0 {
        return Err("Graph revision must be greater than zero".into());
    }
    request
        .project
        .validate()
        .map_err(|error| error.to_string())?;
    if request.project.graph.nodes.len() > MAX_GRAPH_NODES
        || request.project.graph.edges.len() > MAX_GRAPH_EDGES
    {
        return Err(format!(
            "The real-time graph is limited to {MAX_GRAPH_NODES} nodes and {MAX_GRAPH_EDGES} edges"
        ));
    }

    let mut graph = Graph::default();
    let mut input: Option<(String, String, ChannelLayout, bool)> = None;
    let mut output: Option<(String, String, ChannelLayout)> = None;
    for project_node in &request.project.graph.nodes {
        let kind = match &project_node.kind {
            ProjectNodeKindV1::Microphone { channels, device } => {
                set_input_source(
                    &mut input,
                    &project_node.id,
                    device.as_ref().map(|device| device.endpoint_id.as_str()),
                    *channels,
                    false,
                )?;
                NodeKind::Input {
                    channels: *channels,
                }
            }
            ProjectNodeKindV1::System { channels, device } => {
                set_input_source(
                    &mut input,
                    &project_node.id,
                    device.as_ref().map(|device| device.endpoint_id.as_str()),
                    *channels,
                    true,
                )?;
                NodeKind::Input {
                    channels: *channels,
                }
            }
            ProjectNodeKindV1::Test { .. } => {
                return Err(format!(
                    "Test Signal node {} is not supported by the current WASAPI graph runtime",
                    project_node.id
                ));
            }
            ProjectNodeKindV1::Gain {
                channels,
                gain_db,
                bypass,
            } => NodeKind::Gain {
                channels: *channels,
                gain_db: if *bypass { 0.0 } else { *gain_db },
            },
            ProjectNodeKindV1::Mute {
                channels,
                muted,
                bypass,
            } => NodeKind::Mute {
                channels: *channels,
                muted: *muted && !*bypass,
            },
            ProjectNodeKindV1::Eq {
                channels,
                bands,
                bypass,
            } => NodeKind::Eq {
                channels: *channels,
                bands: std::array::from_fn(|index| {
                    let band = &bands[index];
                    EqBandParameters {
                        frequency_hz: band.frequency_hz,
                        gain_db: if *bypass { 0.0 } else { band.gain_db },
                        q: band.q,
                    }
                }),
            },
            ProjectNodeKindV1::Pan { .. } => {
                return Err(format!(
                    "Pan node {} is not supported by the current Rust graph executor",
                    project_node.id
                ));
            }
            ProjectNodeKindV1::Limiter {
                channels,
                ceiling_dbfs,
                release_ms,
                bypass,
            } => {
                if *bypass {
                    NodeKind::Gain {
                        channels: *channels,
                        gain_db: 0.0,
                    }
                } else {
                    NodeKind::Limiter {
                        channels: *channels,
                        ceiling_dbfs: *ceiling_dbfs,
                        release_ms: *release_ms,
                    }
                }
            }
            ProjectNodeKindV1::Mixer {
                channels,
                input_count,
            } => NodeKind::Mixer {
                channels: *channels,
                input_count: *input_count,
            },
            ProjectNodeKindV1::Mapper => NodeKind::ChannelMapper,
            ProjectNodeKindV1::Meter { channels } => NodeKind::Meter {
                channels: *channels,
            },
            ProjectNodeKindV1::Output { channels, device } => {
                if output.is_some() {
                    return Err("The current WASAPI graph runtime supports one output node".into());
                }
                let endpoint_id = device
                    .as_ref()
                    .map(|device| device.endpoint_id.clone())
                    .filter(|id| !id.trim().is_empty())
                    .ok_or_else(|| {
                        format!("Output node {} has no assigned endpoint", project_node.id)
                    })?;
                output = Some((project_node.id.clone(), endpoint_id, *channels));
                NodeKind::Output {
                    channels: *channels,
                }
            }
        };
        graph.nodes.push(GraphNode {
            id: project_node.id.clone(),
            kind,
        });
    }

    for edge in &request.project.graph.edges {
        let target_port = match edge.target_port.as_str() {
            "in-1" => "in1",
            "in-2" => "in2",
            other => other,
        };
        graph.edges.push(GraphEdge {
            source: edge.source.clone(),
            source_port: edge.source_port.clone(),
            target: edge.target.clone(),
            target_port: target_port.to_owned(),
        });
    }

    let (input_node_id, input_endpoint_id, input_layout, loopback_capture) =
        input.ok_or_else(|| {
            "The graph needs one assigned Microphone or System Audio source".to_string()
        })?;
    let (output_node_id, output_endpoint_id, output_layout) =
        output.ok_or_else(|| "The graph needs one assigned Audio Output node".to_string())?;
    validate_required_inputs(&graph)?;
    validate_source_to_output_route(&graph, &input_node_id, &output_node_id)?;
    graph
        .compile()
        .map_err(|error| format!("Invalid audio graph: {error}"))?;

    let input_channels = input_layout.count() as u16;
    let output_channels = output_layout.count() as u16;
    let config = WasapiGraphConfig {
        input_endpoint_id,
        output_endpoint_id,
        input_node_id,
        output_node_id,
        sample_rate_hz: ENGINE_SAMPLE_RATE_HZ,
        input_channels,
        output_channels,
        max_block_frames: ENGINE_MAX_BLOCK_FRAMES,
        loopback_capture,
    };
    let capacity = NonZeroUsize::new(QUEUE_CAPACITY)
        .ok_or_else(|| "Engine queue capacity must be nonzero".to_string())?;
    let (_command_sender, command_receiver) = engine_command_queue(capacity);
    let (_activation_control, activation_audio) = graph_activation_queues(capacity);
    let mut engine = AudioBlockEngine::prepare(
        &graph,
        request.graph_revision,
        ENGINE_SAMPLE_RATE_HZ,
        ENGINE_MAX_BLOCK_FRAMES,
        command_receiver,
        activation_audio,
    )
    .map_err(|error| format!("Could not prepare real-time graph: {error}"))?;
    let telemetry_capacity = NonZeroUsize::new(TELEMETRY_QUEUE_CAPACITY)
        .ok_or_else(|| "Telemetry queue capacity must be nonzero".to_string())?;
    let telemetry_interval = NonZeroUsize::new(TELEMETRY_REPORT_INTERVAL_FRAMES)
        .ok_or_else(|| "Telemetry report interval must be nonzero".to_string())?;
    let (publisher, receiver) = audio_telemetry_queue(telemetry_capacity, telemetry_interval);
    engine.attach_telemetry(publisher);
    let node_ids = engine.node_ids_in_order().map(str::to_owned).collect();
    Ok((engine, config, receiver, node_ids))
}

fn set_input_source(
    slot: &mut Option<(String, String, ChannelLayout, bool)>,
    node_id: &str,
    endpoint_id: Option<&str>,
    channels: ChannelLayout,
    loopback: bool,
) -> Result<(), String> {
    if slot.is_some() {
        return Err("The initial WASAPI graph runtime supports exactly one audio source".into());
    }
    let endpoint_id = endpoint_id
        .filter(|id| !id.trim().is_empty())
        .ok_or_else(|| format!("Audio source node {node_id} has no assigned endpoint"))?;
    *slot = Some((
        node_id.to_owned(),
        endpoint_id.to_owned(),
        channels,
        loopback,
    ));
    Ok(())
}

fn validate_required_inputs(graph: &Graph) -> Result<(), String> {
    let connections: BTreeSet<(&str, &str)> = graph
        .edges
        .iter()
        .map(|edge| (edge.target.as_str(), edge.target_port.as_str()))
        .collect();
    for node in &graph.nodes {
        match node.kind {
            NodeKind::Input { .. } => {}
            NodeKind::Mixer { input_count, .. } => {
                for index in 1..=input_count {
                    let port = format!("in{index}");
                    if !connections.contains(&(node.id.as_str(), port.as_str())) {
                        return Err(format!("Mixer node {} is missing input {port}", node.id));
                    }
                }
            }
            _ if !connections.contains(&(node.id.as_str(), "in")) => {
                return Err(format!(
                    "Graph node {} is missing its input connection",
                    node.id
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

fn validate_source_to_output_route(
    graph: &Graph,
    source_node_id: &str,
    output_node_id: &str,
) -> Result<(), String> {
    let mut forward = BTreeSet::new();
    let mut pending = VecDeque::from([source_node_id]);
    while let Some(node_id) = pending.pop_front() {
        if forward.insert(node_id) {
            pending.extend(
                graph
                    .edges
                    .iter()
                    .filter(|edge| edge.source == node_id)
                    .map(|edge| edge.target.as_str()),
            );
        }
    }
    if !forward.contains(output_node_id) {
        return Err("The selected audio source is not connected to the output".into());
    }
    let mut reverse = BTreeSet::new();
    let mut pending = VecDeque::from([output_node_id]);
    while let Some(node_id) = pending.pop_front() {
        if reverse.insert(node_id) {
            pending.extend(
                graph
                    .edges
                    .iter()
                    .filter(|edge| edge.target == node_id)
                    .map(|edge| edge.source.as_str()),
            );
        }
    }
    if graph
        .nodes
        .iter()
        .any(|node| !forward.contains(node.id.as_str()) || !reverse.contains(node.id.as_str()))
    {
        return Err("Every graph node must belong to the selected source-to-output route".into());
    }
    Ok(())
}
