use crate::control_queue::EngineParameterUpdate;
use crate::dsp::{
    ChannelMapperProcessor, DspError, GainProcessor, LimiterProcessor, MeterProcessor,
    MeterReading, MuteProcessor, ParametricEqProcessor,
};
use crate::graph::{Graph, GraphError, GraphNode, NodeKind};
use std::error::Error;
use std::fmt::{Display, Formatter};

#[derive(Debug, Clone, Copy)]
pub struct GraphInput<'a> {
    pub node_id: &'a str,
    pub samples: &'a [f32],
}

/// Per-block endpoint buffer conditions reported by tolerant real-time processing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct GraphBlockIoStats {
    pub input_underrun_frames: u64,
    pub input_overrun_frames: u64,
    pub output_overrun_frames: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphExecutionError {
    Graph(GraphError),
    Dsp(DspError),
    InvalidSampleRate,
    InvalidMaxFrames,
    BufferSizeOverflow,
    UnknownNode(String),
    NotInputNode(String),
    NotOutputNode(String),
    WrongNodeKind {
        node: String,
        expected: &'static str,
    },
    MissingInputData(String),
    DuplicateInputData(String),
    MissingConnection {
        node: String,
        port: String,
    },
    BufferLengthMismatch {
        node: String,
    },
}

impl Display for GraphExecutionError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Graph(error) => Display::fmt(error, formatter),
            Self::Dsp(error) => Display::fmt(error, formatter),
            Self::InvalidSampleRate => formatter.write_str("Graph sample rate must be nonzero"),
            Self::InvalidMaxFrames => {
                formatter.write_str("Maximum graph block size must be nonzero")
            }
            Self::BufferSizeOverflow => {
                formatter.write_str("Graph buffer size exceeds addressable memory")
            }
            Self::UnknownNode(node) => write!(formatter, "Graph node does not exist: {node}"),
            Self::NotInputNode(node) => write!(
                formatter,
                "Graph input data was supplied for non-input node: {node}"
            ),
            Self::NotOutputNode(node) => write!(
                formatter,
                "Requested graph output is not an output node: {node}"
            ),
            Self::WrongNodeKind { node, expected } => {
                write!(formatter, "Graph node {node} is not a {expected} node")
            }
            Self::MissingInputData(node) => write!(
                formatter,
                "No audio block was supplied for input node: {node}"
            ),
            Self::DuplicateInputData(node) => write!(
                formatter,
                "More than one audio block was supplied for input node: {node}"
            ),
            Self::MissingConnection { node, port } => write!(
                formatter,
                "Required input {port} is not connected on node {node}"
            ),
            Self::BufferLengthMismatch { node } => write!(
                formatter,
                "Audio block has an invalid length for node: {node}"
            ),
        }
    }
}

impl Error for GraphExecutionError {}

impl From<GraphError> for GraphExecutionError {
    fn from(error: GraphError) -> Self {
        Self::Graph(error)
    }
}

impl From<DspError> for GraphExecutionError {
    fn from(error: DspError) -> Self {
        Self::Dsp(error)
    }
}

/// Allocation-free error result for applying a queued parameter update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphControlError {
    UnknownNodeIndex(usize),
    WrongNodeKind {
        node_index: usize,
        expected: &'static str,
    },
    Dsp(DspError),
}

impl Display for GraphControlError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownNodeIndex(index) => write!(formatter, "Unknown graph node index: {index}"),
            Self::WrongNodeKind {
                node_index,
                expected,
            } => write!(
                formatter,
                "Graph node {node_index} is not a {expected} node"
            ),
            Self::Dsp(error) => Display::fmt(error, formatter),
        }
    }
}

impl Error for GraphControlError {}

impl From<DspError> for GraphControlError {
    fn from(error: DspError) -> Self {
        Self::Dsp(error)
    }
}

enum Processor {
    Input,
    Gain(GainProcessor),
    Mute(MuteProcessor),
    Eq(ParametricEqProcessor),
    Limiter(LimiterProcessor),
    Meter(MeterProcessor),
    Mixer,
    ChannelMapper(ChannelMapperProcessor),
    Output,
}

struct RuntimeNode {
    id: String,
    kind: NodeKind,
    input_sources: Vec<Option<usize>>,
    processor: Processor,
}

/// A bounded block executor for compiled graphs.
///
/// All graph buffers and processors are prepared by `new`; `process` performs no
/// heap allocation. It is not a WASAPI callback or graph activation mechanism.
pub struct GraphProcessor {
    sample_rate_hz: f32,
    max_frames: usize,
    nodes: Vec<RuntimeNode>,
    buffers: Vec<Vec<f32>>,
}

impl GraphProcessor {
    pub fn new(
        graph: &Graph,
        sample_rate_hz: u32,
        max_frames: usize,
    ) -> Result<Self, GraphExecutionError> {
        if sample_rate_hz == 0 {
            return Err(GraphExecutionError::InvalidSampleRate);
        }
        if max_frames == 0 {
            return Err(GraphExecutionError::InvalidMaxFrames);
        }
        let compiled = graph.compile()?;
        let sample_rate = sample_rate_hz as f32;
        let mut nodes = Vec::with_capacity(compiled.processing_order.len());
        let mut buffers = Vec::with_capacity(compiled.processing_order.len());

        for id in &compiled.processing_order {
            let graph_node = graph
                .nodes
                .iter()
                .find(|node| node.id == *id)
                .ok_or_else(|| GraphExecutionError::UnknownNode(id.clone()))?;
            let processor = make_processor(graph_node, sample_rate)?;
            let buffer_len = max_frames
                .checked_mul(graph_node.kind.buffer_channels())
                .ok_or(GraphExecutionError::BufferSizeOverflow)?;
            nodes.push(RuntimeNode {
                id: id.clone(),
                kind: graph_node.kind,
                input_sources: vec![None; graph_node.kind.required_input_count()],
                processor,
            });
            buffers.push(vec![0.0; buffer_len]);
        }

        for edge in &graph.edges {
            let source = nodes
                .iter()
                .position(|node| node.id == edge.source)
                .ok_or_else(|| GraphExecutionError::UnknownNode(edge.source.clone()))?;
            let target = nodes
                .iter()
                .position(|node| node.id == edge.target)
                .ok_or_else(|| GraphExecutionError::UnknownNode(edge.target.clone()))?;
            let input_slot = nodes[target]
                .kind
                .input_slot(&edge.target_port)
                .ok_or_else(|| GraphExecutionError::MissingConnection {
                    node: edge.target.clone(),
                    port: edge.target_port.clone(),
                })?;
            nodes[target].input_sources[input_slot] = Some(source);
        }

        for node in &nodes {
            for (slot, source) in node.input_sources.iter().enumerate() {
                if source.is_none() {
                    let port = if matches!(node.kind, NodeKind::Mixer { .. }) {
                        format!("in{}", slot + 1)
                    } else {
                        "in".to_owned()
                    };
                    return Err(GraphExecutionError::MissingConnection {
                        node: node.id.clone(),
                        port,
                    });
                }
            }
        }

        Ok(Self {
            sample_rate_hz: sample_rate,
            max_frames,
            nodes,
            buffers,
        })
    }

    /// Processes one block and copies the requested output node's signal to `output`.
    pub fn process(
        &mut self,
        inputs: &[GraphInput<'_>],
        output_node_id: &str,
        frames: usize,
        output: &mut [f32],
    ) -> Result<(), GraphExecutionError> {
        self.process_inner(inputs, output_node_id, frames, output, false)
    }

    /// Processes a real-time block with silence padding and bounded frame truncation.
    pub(crate) fn process_realtime_block(
        &mut self,
        inputs: &[GraphInput<'_>],
        output_node_id: &str,
        frames: usize,
        output: &mut [f32],
    ) -> Result<GraphBlockIoStats, GraphExecutionError> {
        let output_index = self
            .nodes
            .iter()
            .position(|node| node.id == output_node_id)
            .ok_or_else(|| GraphExecutionError::UnknownNode(output_node_id.to_owned()))?;
        let output_node = &self.nodes[output_index];
        if !matches!(output_node.kind, NodeKind::Output { .. }) {
            return Err(GraphExecutionError::NotOutputNode(
                output_node_id.to_owned(),
            ));
        }
        let output_channels = output_node.kind.buffer_channels();
        let requested_output_len = frames
            .checked_mul(output_channels)
            .ok_or(GraphExecutionError::BufferSizeOverflow)?;
        if output.len() != requested_output_len {
            return Err(GraphExecutionError::BufferLengthMismatch {
                node: output_node_id.to_owned(),
            });
        }

        let processed_frames = frames.min(self.max_frames);
        let processed_output_len = processed_frames * output_channels;
        self.process_inner(
            inputs,
            output_node_id,
            processed_frames,
            &mut output[..processed_output_len],
            true,
        )?;
        output[processed_output_len..].fill(0.0);

        let mut stats = GraphBlockIoStats {
            output_overrun_frames: frame_count_to_u64(frames - processed_frames),
            ..GraphBlockIoStats::default()
        };
        for node in self
            .nodes
            .iter()
            .filter(|node| matches!(node.processor, Processor::Input))
        {
            let channels = node.kind.buffer_channels();
            let processed_samples = processed_frames.saturating_mul(channels);
            let requested_samples = frames.saturating_mul(channels);
            let Some(input) = inputs.iter().find(|input| input.node_id == node.id) else {
                stats.input_underrun_frames = stats
                    .input_underrun_frames
                    .saturating_add(frame_count_to_u64(processed_frames));
                continue;
            };
            if input.samples.len() < processed_samples {
                let missing_samples = processed_samples - input.samples.len();
                let missing_frames = missing_samples.saturating_add(channels - 1) / channels;
                stats.input_underrun_frames = stats
                    .input_underrun_frames
                    .saturating_add(frame_count_to_u64(missing_frames));
            }
            if input.samples.len() > requested_samples {
                let excess_samples = input.samples.len() - requested_samples;
                let excess_frames = excess_samples.saturating_add(channels - 1) / channels;
                stats.input_overrun_frames = stats
                    .input_overrun_frames
                    .saturating_add(frame_count_to_u64(excess_frames));
            }
        }
        Ok(stats)
    }

    fn process_inner(
        &mut self,
        inputs: &[GraphInput<'_>],
        output_node_id: &str,
        frames: usize,
        output: &mut [f32],
        tolerate_input_lengths: bool,
    ) -> Result<(), GraphExecutionError> {
        if frames > self.max_frames {
            return Err(GraphExecutionError::InvalidMaxFrames);
        }
        let output_index = self
            .nodes
            .iter()
            .position(|node| node.id == output_node_id)
            .ok_or_else(|| GraphExecutionError::UnknownNode(output_node_id.to_owned()))?;
        let output_channels = self.nodes[output_index].kind.buffer_channels();
        if !matches!(self.nodes[output_index].kind, NodeKind::Output { .. }) {
            return Err(GraphExecutionError::NotOutputNode(
                output_node_id.to_owned(),
            ));
        }
        let output_len = frames
            .checked_mul(output_channels)
            .ok_or(GraphExecutionError::BufferSizeOverflow)?;
        if output.len() != output_len {
            return Err(GraphExecutionError::BufferLengthMismatch {
                node: output_node_id.to_owned(),
            });
        }

        for (index, input) in inputs.iter().enumerate() {
            let node_index = self
                .nodes
                .iter()
                .position(|node| node.id == input.node_id)
                .ok_or_else(|| GraphExecutionError::UnknownNode(input.node_id.to_owned()))?;
            if !matches!(&self.nodes[node_index].processor, Processor::Input) {
                return Err(GraphExecutionError::NotInputNode(input.node_id.to_owned()));
            }
            let expected_len = frames * self.nodes[node_index].kind.buffer_channels();
            if !tolerate_input_lengths && input.samples.len() != expected_len {
                return Err(GraphExecutionError::BufferLengthMismatch {
                    node: input.node_id.to_owned(),
                });
            }
            if inputs[..index]
                .iter()
                .any(|previous| previous.node_id == input.node_id)
            {
                return Err(GraphExecutionError::DuplicateInputData(
                    input.node_id.to_owned(),
                ));
            }
        }

        let nodes = &mut self.nodes;
        let buffers = &mut self.buffers;
        for (node_index, node) in nodes.iter_mut().enumerate() {
            let output_len = frames * node.kind.buffer_channels();
            let node_id = node.id.as_str();
            let input_sources = node.input_sources.as_slice();
            match &mut node.processor {
                Processor::Input => {
                    if let Some(input) = inputs.iter().find(|input| input.node_id == node_id) {
                        if tolerate_input_lengths {
                            let copied_samples = input.samples.len().min(output_len);
                            for (destination, source) in buffers[node_index][..copied_samples]
                                .iter_mut()
                                .zip(input.samples.iter().copied())
                            {
                                *destination = if source.is_finite() { source } else { 0.0 };
                            }
                            buffers[node_index][copied_samples..output_len].fill(0.0);
                        } else {
                            for (destination, source) in buffers[node_index][..output_len]
                                .iter_mut()
                                .zip(input.samples.iter().copied())
                            {
                                *destination = if source.is_finite() { source } else { 0.0 };
                            }
                        }
                    } else if tolerate_input_lengths {
                        buffers[node_index][..output_len].fill(0.0);
                    } else {
                        return Err(GraphExecutionError::MissingInputData(node_id.to_owned()));
                    }
                }
                Processor::Gain(processor) => {
                    copy_upstream(buffers, input_sources, node_id, node_index, output_len)?;
                    processor.process(&mut buffers[node_index][..output_len]);
                }
                Processor::Mute(processor) => {
                    copy_upstream(buffers, input_sources, node_id, node_index, output_len)?;
                    processor.process(&mut buffers[node_index][..output_len]);
                }
                Processor::Eq(processor) => {
                    copy_upstream(buffers, input_sources, node_id, node_index, output_len)?;
                    processor.process(&mut buffers[node_index][..output_len])?;
                }
                Processor::Limiter(processor) => {
                    copy_upstream(buffers, input_sources, node_id, node_index, output_len)?;
                    processor.process(&mut buffers[node_index][..output_len])?;
                }
                Processor::Meter(processor) => {
                    copy_upstream(buffers, input_sources, node_id, node_index, output_len)?;
                    processor.process(&mut buffers[node_index][..output_len])?;
                }
                Processor::Mixer => {
                    buffers[node_index][..output_len].fill(0.0);
                    for source in input_sources.iter().flatten().copied() {
                        add_upstream(buffers, source, node_index, output_len);
                    }
                }
                Processor::ChannelMapper(processor) => {
                    let source = input_sources
                        .first()
                        .and_then(|source| *source)
                        .ok_or_else(|| missing_input(node_id, 0))?;
                    map_upstream(processor, buffers, source, node_index, frames, output_len)?;
                }
                Processor::Output => {
                    copy_upstream(buffers, input_sources, node_id, node_index, output_len)?;
                }
            }
        }

        output.copy_from_slice(&buffers[output_index][..output_len]);
        Ok(())
    }

    /// Resolves a node index for control-side command construction.
    pub fn node_index(&self, node_id: &str) -> Option<usize> {
        self.nodes.iter().position(|node| node.id == node_id)
    }

    /// Iterates node IDs in the deterministic order used by pre-resolved command indices.
    pub fn node_ids_in_order(&self) -> impl Iterator<Item = &str> {
        self.nodes.iter().map(|node| node.id.as_str())
    }

    /// Applies a typed command by pre-resolved index without allocating.
    pub fn apply_parameter_update(
        &mut self,
        node_index: usize,
        update: EngineParameterUpdate,
    ) -> Result<(), GraphControlError> {
        let sample_rate_hz = self.sample_rate_hz;
        let node = self
            .nodes
            .get_mut(node_index)
            .ok_or(GraphControlError::UnknownNodeIndex(node_index))?;
        match (&mut node.processor, update) {
            (Processor::Gain(processor), EngineParameterUpdate::GainDb(gain_db)) => {
                processor.set_gain_db(gain_db)?;
                Ok(())
            }
            (Processor::Mute(processor), EngineParameterUpdate::Muted(muted)) => {
                processor.set_muted(muted);
                Ok(())
            }
            (
                Processor::Eq(processor),
                EngineParameterUpdate::EqBand {
                    band_index,
                    parameters,
                },
            ) => processor
                .set_band(usize::from(band_index), sample_rate_hz, parameters)
                .map_err(GraphControlError::Dsp),
            (
                Processor::Limiter(processor),
                EngineParameterUpdate::Limiter {
                    ceiling_dbfs,
                    release_ms,
                },
            ) => processor
                .set_parameters(sample_rate_hz, ceiling_dbfs, release_ms)
                .map_err(GraphControlError::Dsp),
            _ => {
                let expected = match update {
                    EngineParameterUpdate::GainDb(_) => "Gain",
                    EngineParameterUpdate::Muted(_) => "Mute",
                    EngineParameterUpdate::EqBand { .. } => "EQ",
                    EngineParameterUpdate::Limiter { .. } => "Limiter",
                };
                Err(GraphControlError::WrongNodeKind {
                    node_index,
                    expected,
                })
            }
        }
    }

    pub fn set_gain_db(&mut self, node_id: &str, gain_db: f32) -> Result<(), GraphExecutionError> {
        let node = self.runtime_node_mut(node_id)?;
        let Processor::Gain(processor) = &mut node.processor else {
            return Err(GraphExecutionError::WrongNodeKind {
                node: node_id.to_owned(),
                expected: "Gain",
            });
        };
        processor.set_gain_db(gain_db)?;
        Ok(())
    }

    pub fn set_muted(&mut self, node_id: &str, muted: bool) -> Result<(), GraphExecutionError> {
        let node = self.runtime_node_mut(node_id)?;
        let Processor::Mute(processor) = &mut node.processor else {
            return Err(GraphExecutionError::WrongNodeKind {
                node: node_id.to_owned(),
                expected: "Mute",
            });
        };
        processor.set_muted(muted);
        Ok(())
    }

    pub fn set_eq_band(
        &mut self,
        node_id: &str,
        band_index: usize,
        parameters: crate::dsp::EqBandParameters,
    ) -> Result<(), GraphExecutionError> {
        let sample_rate = self.sample_rate_hz;
        let node = self.runtime_node_mut(node_id)?;
        let Processor::Eq(processor) = &mut node.processor else {
            return Err(GraphExecutionError::WrongNodeKind {
                node: node_id.to_owned(),
                expected: "EQ",
            });
        };
        processor.set_band(band_index, sample_rate, parameters)?;
        Ok(())
    }

    pub fn meter_reading(&self, node_id: &str) -> Result<MeterReading, GraphExecutionError> {
        let node = self
            .nodes
            .iter()
            .find(|node| node.id == node_id)
            .ok_or_else(|| GraphExecutionError::UnknownNode(node_id.to_owned()))?;
        let Processor::Meter(processor) = &node.processor else {
            return Err(GraphExecutionError::WrongNodeKind {
                node: node_id.to_owned(),
                expected: "Meter",
            });
        };
        Ok(processor.reading())
    }

    pub(crate) fn telemetry_node_count(&self) -> usize {
        self.nodes.len()
    }

    pub(crate) fn telemetry_meter_reading(&self, node_index: usize) -> Option<MeterReading> {
        match &self.nodes.get(node_index)?.processor {
            Processor::Meter(processor) => Some(processor.reading()),
            _ => None,
        }
    }

    pub(crate) fn telemetry_node_activity(
        &self,
        node_index: usize,
        frames: usize,
    ) -> Option<MeterReading> {
        let node = self.nodes.get(node_index)?;
        let channels = node.kind.buffer_channels();
        let sample_count = frames.min(self.max_frames).saturating_mul(channels);
        Some(MeterReading::from_samples(
            self.buffers.get(node_index)?.get(..sample_count)?,
        ))
    }

    pub fn set_limiter_parameters(
        &mut self,
        node_id: &str,
        ceiling_dbfs: f32,
        release_ms: f32,
    ) -> Result<(), GraphExecutionError> {
        let sample_rate_hz = self.sample_rate_hz;
        let node = self.runtime_node_mut(node_id)?;
        let NodeKind::Limiter { .. } = node.kind else {
            return Err(GraphExecutionError::WrongNodeKind {
                node: node_id.to_owned(),
                expected: "Limiter",
            });
        };
        let Processor::Limiter(processor) = &mut node.processor else {
            return Err(GraphExecutionError::WrongNodeKind {
                node: node_id.to_owned(),
                expected: "Limiter",
            });
        };
        processor.set_parameters(sample_rate_hz, ceiling_dbfs, release_ms)?;
        Ok(())
    }

    fn runtime_node_mut(&mut self, node_id: &str) -> Result<&mut RuntimeNode, GraphExecutionError> {
        self.nodes
            .iter_mut()
            .find(|node| node.id == node_id)
            .ok_or_else(|| GraphExecutionError::UnknownNode(node_id.to_owned()))
    }
}

fn make_processor(node: &GraphNode, sample_rate_hz: f32) -> Result<Processor, GraphExecutionError> {
    Ok(match node.kind {
        NodeKind::Input { .. } => Processor::Input,
        NodeKind::Gain { channels, gain_db } => Processor::Gain(GainProcessor::smoothed_from_db(
            gain_db,
            sample_rate_hz,
            channels.count(),
        )?),
        NodeKind::Mute { muted, .. } => Processor::Mute(MuteProcessor::new(muted)),
        NodeKind::Eq { channels, bands } => Processor::Eq(ParametricEqProcessor::new(
            sample_rate_hz,
            channels.count(),
            bands,
        )?),
        NodeKind::Limiter {
            channels,
            ceiling_dbfs,
            release_ms,
        } => Processor::Limiter(LimiterProcessor::new(
            sample_rate_hz,
            channels.count(),
            ceiling_dbfs,
            release_ms,
        )?),
        NodeKind::Meter { channels } => Processor::Meter(MeterProcessor::new(channels.count())?),
        NodeKind::Mixer { .. } => Processor::Mixer,
        NodeKind::ChannelMapper => Processor::ChannelMapper(ChannelMapperProcessor),
        NodeKind::Output { .. } => Processor::Output,
    })
}

fn frame_count_to_u64(frames: usize) -> u64 {
    u64::try_from(frames).unwrap_or(u64::MAX)
}

fn missing_input(node_id: &str, slot: usize) -> GraphExecutionError {
    GraphExecutionError::MissingConnection {
        node: node_id.to_owned(),
        port: format!("in{}", slot + 1),
    }
}

fn copy_upstream(
    buffers: &mut [Vec<f32>],
    input_sources: &[Option<usize>],
    node_id: &str,
    destination: usize,
    length: usize,
) -> Result<(), GraphExecutionError> {
    let source = input_sources
        .first()
        .and_then(|source| *source)
        .ok_or_else(|| missing_input(node_id, 0))?;
    if source < destination {
        let (before, after) = buffers.split_at_mut(destination);
        after[0][..length].copy_from_slice(&before[source][..length]);
    } else {
        let (before, after) = buffers.split_at_mut(source);
        before[destination][..length].copy_from_slice(&after[0][..length]);
    }
    Ok(())
}

fn map_upstream(
    processor: &ChannelMapperProcessor,
    buffers: &mut [Vec<f32>],
    source: usize,
    destination: usize,
    frames: usize,
    output_len: usize,
) -> Result<(), GraphExecutionError> {
    if source < destination {
        let (before, after) = buffers.split_at_mut(destination);
        processor.mono_to_stereo(&before[source][..frames], &mut after[0][..output_len])?;
    } else {
        let (before, after) = buffers.split_at_mut(source);
        processor.mono_to_stereo(&after[0][..frames], &mut before[destination][..output_len])?;
    }
    Ok(())
}

fn add_upstream(buffers: &mut [Vec<f32>], source: usize, destination: usize, length: usize) {
    if source < destination {
        let (before, after) = buffers.split_at_mut(destination);
        add_samples(&before[source][..length], &mut after[0][..length]);
    } else {
        let (before, after) = buffers.split_at_mut(source);
        add_samples(&after[0][..length], &mut before[destination][..length]);
    }
}

fn add_samples(source: &[f32], destination: &mut [f32]) {
    for (output, sample) in destination.iter_mut().zip(source.iter().copied()) {
        if sample.is_finite() {
            *output += sample;
            if !output.is_finite() {
                *output = 0.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{GraphExecutionError, GraphInput, GraphProcessor};
    use crate::dsp::{DspError, EqBandParameters};
    use crate::graph::{ChannelLayout as C, Graph, GraphEdge, GraphNode, NodeKind as K};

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
    fn flat_eq() -> [EqBandParameters; 3] {
        [
            EqBandParameters {
                frequency_hz: 120.0,
                gain_db: 0.0,
                q: 0.8,
            },
            EqBandParameters {
                frequency_hz: 1_000.0,
                gain_db: 0.0,
                q: 1.0,
            },
            EqBandParameters {
                frequency_hz: 8_000.0,
                gain_db: 0.0,
                q: 0.8,
            },
        ]
    }

    #[test]
    fn executes_mapper_gain_eq_mute_mixer_and_output_as_one_graph() {
        let graph = Graph {
            nodes: vec![
                node("mono", K::Input { channels: C::Mono }),
                node("map", K::ChannelMapper),
                node(
                    "gain",
                    K::Gain {
                        channels: C::Stereo,
                        gain_db: 6.0206,
                    },
                ),
                node(
                    "eq",
                    K::Eq {
                        channels: C::Stereo,
                        bands: flat_eq(),
                    },
                ),
                node(
                    "stereo",
                    K::Input {
                        channels: C::Stereo,
                    },
                ),
                node(
                    "mute",
                    K::Mute {
                        channels: C::Stereo,
                        muted: false,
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
                edge("mono", "out", "map", "in"),
                edge("map", "out", "gain", "in"),
                edge("gain", "out", "eq", "in"),
                edge("eq", "out", "mix", "in1"),
                edge("stereo", "out", "mute", "in"),
                edge("mute", "out", "mix", "in2"),
                edge("mix", "out", "out", "in"),
            ],
        };
        let mut processor = GraphProcessor::new(&graph, 48_000, 4).unwrap();
        let mono = [0.25, -0.5];
        let stereo = [0.1, 0.2, 0.3, 0.4];
        let inputs = [
            GraphInput {
                node_id: "mono",
                samples: &mono,
            },
            GraphInput {
                node_id: "stereo",
                samples: &stereo,
            },
        ];
        let mut output = [0.0; 4];
        processor.process(&inputs, "out", 2, &mut output).unwrap();
        let expected = [0.6, 0.7, -0.7, -0.6];
        for (actual, expected) in output.iter().zip(expected) {
            assert!((actual - expected).abs() < 0.0001);
        }
    }

    #[test]
    fn runtime_parameters_update_processors_without_rebuilding_buffers() {
        let graph = Graph {
            nodes: vec![
                node("in", K::Input { channels: C::Mono }),
                node(
                    "gain",
                    K::Gain {
                        channels: C::Mono,
                        gain_db: 0.0,
                    },
                ),
                node(
                    "mute",
                    K::Mute {
                        channels: C::Mono,
                        muted: false,
                    },
                ),
                node("out", K::Output { channels: C::Mono }),
            ],
            edges: vec![
                edge("in", "out", "gain", "in"),
                edge("gain", "out", "mute", "in"),
                edge("mute", "out", "out", "in"),
            ],
        };
        let mut processor = GraphProcessor::new(&graph, 48_000, 2).unwrap();
        let input_samples = [0.25, 0.5];
        let inputs = [GraphInput {
            node_id: "in",
            samples: &input_samples,
        }];
        let mut output = [0.0; 2];
        processor.set_gain_db("gain", 6.0206).unwrap();
        processor.process(&inputs, "out", 2, &mut output).unwrap();
        assert!(output[0] > 0.25 && output[0] < 0.5);
        for _ in 1..120 {
            processor.process(&inputs, "out", 2, &mut output).unwrap();
        }
        assert!(
            (output[1] - 1.0).abs() < 0.0001,
            "gain ramp ended at {} instead of 1.0",
            output[1]
        );
        processor.set_muted("mute", true).unwrap();
        processor.process(&inputs, "out", 2, &mut output).unwrap();
        assert_eq!(output, [0.0, 0.0]);
    }

    #[test]
    fn executes_meter_and_limiter_and_exposes_bounded_block_reading() {
        let graph = Graph {
            nodes: vec![
                node(
                    "in",
                    K::Input {
                        channels: C::Stereo,
                    },
                ),
                node(
                    "meter",
                    K::Meter {
                        channels: C::Stereo,
                    },
                ),
                node(
                    "limiter",
                    K::Limiter {
                        channels: C::Stereo,
                        ceiling_dbfs: -6.0,
                        release_ms: 80.0,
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
                edge("in", "out", "meter", "in"),
                edge("meter", "out", "limiter", "in"),
                edge("limiter", "out", "out", "in"),
            ],
        };
        let mut processor = GraphProcessor::new(&graph, 48_000, 4).unwrap();
        let input_samples = [1.0, -0.5, 2.0, 0.25];
        let inputs = [GraphInput {
            node_id: "in",
            samples: &input_samples,
        }];
        let mut output = [0.0; 4];
        processor.process(&inputs, "out", 2, &mut output).unwrap();
        let reading = processor.meter_reading("meter").unwrap();
        assert_eq!(reading.peak_linear, 2.0);
        assert!(reading.clipping);
        assert!(
            output
                .iter()
                .all(|sample| sample.abs() <= 10.0_f32.powf(-6.0 / 20.0) + 0.0001)
        );

        processor
            .set_limiter_parameters("limiter", -12.0, 100.0)
            .unwrap();
        processor.process(&inputs, "out", 2, &mut output).unwrap();
        assert!(
            output
                .iter()
                .all(|sample| sample.abs() <= 10.0_f32.powf(-12.0 / 20.0) + 0.0001)
        );
        assert!(matches!(
            processor.meter_reading("limiter"),
            Err(GraphExecutionError::WrongNodeKind { .. })
        ));
        assert!(matches!(
            processor.set_limiter_parameters("limiter", -25.0, 100.0),
            Err(GraphExecutionError::Dsp(DspError::LimiterCeilingOutOfRange))
        ));
    }

    #[test]
    fn runtime_eq_band_update_changes_the_executed_graph_signal() {
        let graph = Graph {
            nodes: vec![
                node("in", K::Input { channels: C::Mono }),
                node(
                    "eq",
                    K::Eq {
                        channels: C::Mono,
                        bands: flat_eq(),
                    },
                ),
                node("out", K::Output { channels: C::Mono }),
            ],
            edges: vec![
                edge("in", "out", "eq", "in"),
                edge("eq", "out", "out", "in"),
            ],
        };
        let frame_count = 48_000;
        let mut processor = GraphProcessor::new(&graph, 48_000, frame_count).unwrap();
        processor
            .set_eq_band(
                "eq",
                1,
                EqBandParameters {
                    frequency_hz: 1_000.0,
                    gain_db: 6.0,
                    q: 1.0,
                },
            )
            .unwrap();
        let input_samples = (0..frame_count)
            .map(|frame| (std::f32::consts::TAU * 1_000.0 * frame as f32 / 48_000.0).sin())
            .collect::<Vec<_>>();
        let mut output = vec![0.0; frame_count];
        let inputs = [GraphInput {
            node_id: "in",
            samples: &input_samples,
        }];
        processor
            .process(&inputs, "out", frame_count, &mut output)
            .unwrap();
        let steady_state = &output[24_000..];
        let rms = (steady_state
            .iter()
            .map(|sample| sample * sample)
            .sum::<f32>()
            / steady_state.len() as f32)
            .sqrt();
        assert!((rms / std::f32::consts::FRAC_1_SQRT_2 - 10.0_f32.powf(6.0 / 20.0)).abs() < 0.03);
    }

    #[test]
    fn rejects_missing_input_connections_and_invalid_blocks() {
        let graph = Graph {
            nodes: vec![
                node(
                    "gain",
                    K::Gain {
                        channels: C::Mono,
                        gain_db: 0.0,
                    },
                ),
                node("out", K::Output { channels: C::Mono }),
            ],
            edges: vec![edge("gain", "out", "out", "in")],
        };
        assert!(matches!(
            GraphProcessor::new(&graph, 48_000, 8),
            Err(GraphExecutionError::MissingConnection { .. })
        ));

        let connected = Graph {
            nodes: vec![
                node("in", K::Input { channels: C::Mono }),
                node("out", K::Output { channels: C::Mono }),
            ],
            edges: vec![edge("in", "out", "out", "in")],
        };
        let mut processor = GraphProcessor::new(&connected, 48_000, 2).unwrap();
        assert!(matches!(
            GraphProcessor::new(&connected, 48_000, 0),
            Err(GraphExecutionError::InvalidMaxFrames)
        ));
        let input_samples = [0.25];
        let inputs = [GraphInput {
            node_id: "in",
            samples: &input_samples,
        }];
        let mut output = [0.0];
        assert_eq!(
            processor.process(&inputs, "out", 3, &mut output),
            Err(GraphExecutionError::InvalidMaxFrames)
        );
    }
}
