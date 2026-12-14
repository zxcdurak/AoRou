use crate::control_queue::{EngineCommand, EngineCommandReceiver};
use crate::graph::Graph;
use crate::graph_activation::{GraphActivationAudio, ReclaimedGraph};
use crate::graph_executor::{GraphBlockIoStats, GraphExecutionError, GraphInput, GraphProcessor};
use crate::telemetry::{
    AudioTelemetryPublisher, AudioTelemetrySnapshot, MAX_TELEMETRY_METERS, MAX_TELEMETRY_NODE_SCAN,
    MeterTelemetry, NodeActivityTelemetry,
};
use std::mem;

/// The audio-side command budget applied before each graph block.
pub const MAX_CONTROL_COMMANDS_PER_BLOCK: usize = 32;

/// Bounded command counters owned by the audio-side block runtime.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ControlCommandStats {
    pub applied: u64,
    pub stale_revision: u64,
    pub rejected: u64,
}

/// Bounded graph replacement counters owned by the audio-side block runtime.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GraphActivationStats {
    pub activated: u64,
    pub rejected_stale: u64,
    pub deferred_retirements: u64,
}

/// Saturating counters for malformed and over/underrun audio blocks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AudioIoStats {
    pub input_underrun_frames: u64,
    pub input_overrun_frames: u64,
    pub output_overrun_frames: u64,
    pub rejected_blocks: u64,
}

/// A prepared block runtime that can be moved to an audio callback/thread.
///
/// Construct this value on the control side, then move it with its command and
/// activation receivers to the audio side. Each block drains bounded work before
/// executing the current graph. Retired graph processors are returned to the
/// control side instead of being destroyed on the audio side.
pub struct AudioBlockEngine {
    graph_revision: u64,
    processor: GraphProcessor,
    commands: EngineCommandReceiver,
    activation: GraphActivationAudio,
    pending_command: Option<EngineCommand>,
    pending_reclaim: Option<ReclaimedGraph>,
    command_stats: ControlCommandStats,
    activation_stats: GraphActivationStats,
    io_stats: AudioIoStats,
    telemetry: Option<AudioTelemetryPublisher>,
}

impl AudioBlockEngine {
    /// Validates and prepares all graph processors and buffers on the calling thread.
    pub fn prepare(
        graph: &Graph,
        graph_revision: u64,
        sample_rate_hz: u32,
        max_frames: usize,
        commands: EngineCommandReceiver,
        activation: GraphActivationAudio,
    ) -> Result<Self, GraphExecutionError> {
        Ok(Self {
            graph_revision,
            processor: GraphProcessor::new(graph, sample_rate_hz, max_frames)?,
            commands,
            activation,
            pending_command: None,
            pending_reclaim: None,
            command_stats: ControlCommandStats::default(),
            activation_stats: GraphActivationStats::default(),
            io_stats: AudioIoStats::default(),
            telemetry: None,
        })
    }

    /// Returns the active graph's node index for control-side command construction.
    pub fn node_index(&self, node_id: &str) -> Option<usize> {
        self.processor.node_index(node_id)
    }

    /// Iterates node IDs in the exact compiled order used by telemetry indices.
    pub fn node_ids_in_order(&self) -> impl Iterator<Item = &str> {
        self.processor.node_ids_in_order()
    }

    pub fn graph_revision(&self) -> u64 {
        self.graph_revision
    }

    pub fn command_stats(&self) -> ControlCommandStats {
        self.command_stats
    }

    pub fn activation_stats(&self) -> GraphActivationStats {
        self.activation_stats
    }

    pub fn io_stats(&self) -> AudioIoStats {
        self.io_stats
    }

    /// Attaches a bounded telemetry publisher before moving the engine to its worker.
    pub fn attach_telemetry(&mut self, publisher: AudioTelemetryPublisher) {
        self.telemetry = Some(publisher);
    }

    /// Applies bounded updates and at most one graph activation, then processes one block.
    pub fn process_block(
        &mut self,
        inputs: &[GraphInput<'_>],
        output_node_id: &str,
        frames: usize,
        output: &mut [f32],
    ) -> Result<(), GraphExecutionError> {
        self.activate_one_prepared_graph();
        self.apply_queued_commands();
        self.processor
            .process(inputs, output_node_id, frames, output)
    }

    /// Processes a callback-sized block with bounded silence padding and truncation.
    ///
    /// Short input buffers and absent input blocks are padded with silence. Extra
    /// input frames are ignored. Requests beyond the prepared frame capacity process
    /// the supported prefix and zero the remaining output frames. Invalid requests
    /// zero the provided output buffer and increment `rejected_blocks`.
    pub fn process_realtime_block(
        &mut self,
        inputs: &[GraphInput<'_>],
        output_node_id: &str,
        frames: usize,
        output: &mut [f32],
    ) -> Result<(), GraphExecutionError> {
        self.activate_one_prepared_graph();
        self.apply_queued_commands();
        let result =
            match self
                .processor
                .process_realtime_block(inputs, output_node_id, frames, output)
            {
                Ok(block_stats) => {
                    self.io_stats = accumulate_io_stats(self.io_stats, block_stats);
                    Ok(())
                }
                Err(error) => {
                    output.fill(0.0);
                    self.io_stats.rejected_blocks = self.io_stats.rejected_blocks.saturating_add(1);
                    Err(error)
                }
            };
        self.publish_telemetry_if_due(frames);
        result
    }

    /// Consumes the runtime on the control side after the audio side has stopped.
    pub fn stop(self) -> GraphProcessor {
        self.processor
    }

    fn publish_telemetry_if_due(&mut self, frames: usize) {
        let report_due = self
            .telemetry
            .as_mut()
            .is_some_and(|publisher| publisher.report_due(frames));
        if !report_due {
            return;
        }
        let snapshot = self.telemetry_snapshot(frames);
        if let Some(publisher) = &mut self.telemetry {
            publisher.try_publish(snapshot);
        }
    }

    fn telemetry_snapshot(&self, frames: usize) -> AudioTelemetrySnapshot {
        let mut snapshot = AudioTelemetrySnapshot {
            graph_revision: self.graph_revision,
            commands_applied: self.command_stats.applied,
            commands_stale_revision: self.command_stats.stale_revision,
            commands_rejected: self.command_stats.rejected,
            graphs_activated: self.activation_stats.activated,
            graphs_rejected_stale: self.activation_stats.rejected_stale,
            graph_retirements_deferred: self.activation_stats.deferred_retirements,
            input_underrun_frames: self.io_stats.input_underrun_frames,
            input_overrun_frames: self.io_stats.input_overrun_frames,
            output_overrun_frames: self.io_stats.output_overrun_frames,
            rejected_blocks: self.io_stats.rejected_blocks,
            ..AudioTelemetrySnapshot::default()
        };
        let node_count = self.processor.telemetry_node_count();
        let nodes_to_scan = node_count.min(MAX_TELEMETRY_NODE_SCAN);
        for node_index in 0..nodes_to_scan {
            if let Some(reading) = self.processor.telemetry_node_activity(node_index, frames) {
                snapshot.node_activities[node_index] = NodeActivityTelemetry {
                    node_index: node_index as u16,
                    reading,
                };
                snapshot.node_activity_count = snapshot.node_activity_count.saturating_add(1);
            }
            if let Some(reading) = self.processor.telemetry_meter_reading(node_index) {
                if usize::from(snapshot.meter_count) < MAX_TELEMETRY_METERS {
                    snapshot.meters[usize::from(snapshot.meter_count)] = MeterTelemetry {
                        node_index,
                        reading,
                    };
                    snapshot.meter_count += 1;
                } else {
                    snapshot.omitted_meter_nodes = snapshot.omitted_meter_nodes.saturating_add(1);
                }
            }
        }
        snapshot.meter_scan_truncated = node_count > MAX_TELEMETRY_NODE_SCAN;
        snapshot.node_activity_truncated = node_count > MAX_TELEMETRY_NODE_SCAN;
        snapshot
    }

    fn activate_one_prepared_graph(&mut self) {
        if let Some(reclaimed) = self.pending_reclaim.take()
            && let Err(reclaimed) = self.activation.try_reclaim(reclaimed)
        {
            self.pending_reclaim = Some(reclaimed);
            self.activation_stats.deferred_retirements =
                self.activation_stats.deferred_retirements.saturating_add(1);
            return;
        }

        let Some(prepared) = self.activation.try_receive() else {
            return;
        };
        let graph_revision = prepared.revision;
        let processor = prepared.processor;
        let reclaimed = if graph_revision > self.graph_revision {
            let previous_revision = self.graph_revision;
            let previous_processor = mem::replace(&mut self.processor, processor);
            self.graph_revision = graph_revision;
            self.activation_stats.activated = self.activation_stats.activated.saturating_add(1);
            ReclaimedGraph::activated(previous_processor, previous_revision, graph_revision)
        } else {
            self.activation_stats.rejected_stale =
                self.activation_stats.rejected_stale.saturating_add(1);
            ReclaimedGraph::rejected_stale(processor, graph_revision, self.graph_revision)
        };

        if let Err(reclaimed) = self.activation.try_reclaim(reclaimed) {
            self.pending_reclaim = Some(reclaimed);
            self.activation_stats.deferred_retirements =
                self.activation_stats.deferred_retirements.saturating_add(1);
        }
    }

    fn apply_queued_commands(&mut self) {
        for _ in 0..MAX_CONTROL_COMMANDS_PER_BLOCK {
            let command = self
                .pending_command
                .take()
                .or_else(|| self.commands.try_receive());
            let Some(command) = command else {
                break;
            };
            if command.graph_revision > self.graph_revision {
                self.pending_command = Some(command);
                break;
            }
            if command.graph_revision < self.graph_revision {
                self.command_stats.stale_revision =
                    self.command_stats.stale_revision.saturating_add(1);
                continue;
            }
            match self
                .processor
                .apply_parameter_update(command.node_index, command.update)
            {
                Ok(()) => {
                    self.command_stats.applied = self.command_stats.applied.saturating_add(1);
                }
                Err(_) => {
                    self.command_stats.rejected = self.command_stats.rejected.saturating_add(1);
                }
            }
        }
    }
}

fn accumulate_io_stats(totals: AudioIoStats, block: GraphBlockIoStats) -> AudioIoStats {
    AudioIoStats {
        input_underrun_frames: totals
            .input_underrun_frames
            .saturating_add(block.input_underrun_frames),
        input_overrun_frames: totals
            .input_overrun_frames
            .saturating_add(block.input_overrun_frames),
        output_overrun_frames: totals
            .output_overrun_frames
            .saturating_add(block.output_overrun_frames),
        rejected_blocks: totals.rejected_blocks,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AudioBlockEngine, AudioIoStats, ControlCommandStats, GraphActivationStats,
        MAX_CONTROL_COMMANDS_PER_BLOCK,
    };
    use crate::control_queue::{EngineCommand, EngineParameterUpdate, engine_command_queue};
    use crate::graph::{ChannelLayout, Graph, GraphEdge, GraphNode, NodeKind};
    use crate::graph_activation::{
        GraphActivationError, GraphActivationOutcome, graph_activation_queues,
    };
    use crate::graph_executor::GraphInput;
    use crate::telemetry::{MAX_TELEMETRY_METERS, audio_telemetry_queue};
    use std::num::NonZeroUsize;

    fn test_graph(gain_db: f32) -> Graph {
        Graph {
            nodes: vec![
                GraphNode {
                    id: "source".into(),
                    kind: NodeKind::Input {
                        channels: ChannelLayout::Mono,
                    },
                },
                GraphNode {
                    id: "gain".into(),
                    kind: NodeKind::Gain {
                        channels: ChannelLayout::Mono,
                        gain_db,
                    },
                },
                GraphNode {
                    id: "output".into(),
                    kind: NodeKind::Output {
                        channels: ChannelLayout::Mono,
                    },
                },
            ],
            edges: vec![
                GraphEdge {
                    source: "source".into(),
                    source_port: "out".into(),
                    target: "gain".into(),
                    target_port: "in".into(),
                },
                GraphEdge {
                    source: "gain".into(),
                    source_port: "out".into(),
                    target: "output".into(),
                    target_port: "in".into(),
                },
            ],
        }
    }

    fn test_engine(
        active_revision: u64,
        queue_capacity: usize,
    ) -> (
        crate::control_queue::EngineCommandSender,
        crate::graph_activation::GraphActivationControl,
        AudioBlockEngine,
    ) {
        let capacity = NonZeroUsize::new(queue_capacity).expect("queue capacity is nonzero");
        let (command_sender, command_receiver) = engine_command_queue(capacity);
        let (activation_control, activation_audio) = graph_activation_queues(capacity);
        let engine = AudioBlockEngine::prepare(
            &test_graph(0.0),
            active_revision,
            48_000,
            2,
            command_receiver,
            activation_audio,
        )
        .expect("test graph should prepare");
        (command_sender, activation_control, engine)
    }

    fn process_one_block(engine: &mut AudioBlockEngine) -> [f32; 2] {
        let input_samples = [1.0, -0.5];
        let inputs = [GraphInput {
            node_id: "source",
            samples: &input_samples,
        }];
        let mut output = [0.0; 2];
        engine
            .process_block(&inputs, "output", 2, &mut output)
            .expect("prepared graph should process valid blocks");
        output
    }

    #[test]
    fn publishes_bounded_meter_and_engine_stats_at_the_configured_interval() {
        let mut nodes = vec![GraphNode {
            id: "source".into(),
            kind: NodeKind::Input {
                channels: ChannelLayout::Mono,
            },
        }];
        let mut edges = Vec::new();
        let mut previous_id = "source".to_owned();
        for meter_index in 0..10 {
            let meter_id = format!("meter-{meter_index}");
            nodes.push(GraphNode {
                id: meter_id.clone(),
                kind: NodeKind::Meter {
                    channels: ChannelLayout::Mono,
                },
            });
            edges.push(GraphEdge {
                source: previous_id,
                source_port: "out".into(),
                target: meter_id.clone(),
                target_port: "in".into(),
            });
            previous_id = meter_id;
        }
        nodes.push(GraphNode {
            id: "output".into(),
            kind: NodeKind::Output {
                channels: ChannelLayout::Mono,
            },
        });
        edges.push(GraphEdge {
            source: previous_id,
            source_port: "out".into(),
            target: "output".into(),
            target_port: "in".into(),
        });
        let graph = Graph { nodes, edges };
        let capacity = NonZeroUsize::new(1).expect("queue capacity is nonzero");
        let interval = NonZeroUsize::new(2).expect("report interval is nonzero");
        let (publisher, mut telemetry_receiver) = audio_telemetry_queue(capacity, interval);
        let (_command_sender, command_receiver) = engine_command_queue(capacity);
        let (_activation_control, activation_audio) = graph_activation_queues(capacity);
        let mut engine =
            AudioBlockEngine::prepare(&graph, 23, 48_000, 2, command_receiver, activation_audio)
                .unwrap();
        let first_meter_index = engine.node_index("meter-0").unwrap();
        engine.attach_telemetry(publisher);

        let input_samples = [0.25, 1.25];
        let inputs = [GraphInput {
            node_id: "source",
            samples: &input_samples,
        }];
        let mut output = [0.0; 2];
        engine
            .process_realtime_block(&inputs, "output", 2, &mut output)
            .unwrap();

        let snapshot = telemetry_receiver.try_receive_latest().unwrap();
        assert_eq!(snapshot.graph_revision, 23);
        assert_eq!(snapshot.sequence, 0);
        assert_eq!(snapshot.meter_count as usize, MAX_TELEMETRY_METERS);
        assert_eq!(snapshot.omitted_meter_nodes, 2);
        assert!(!snapshot.meter_scan_truncated);
        assert_eq!(snapshot.meters[0].node_index, first_meter_index);
        assert_eq!(snapshot.meters[0].reading.peak_linear, 1.25);
        assert!(snapshot.meters[0].reading.clipping);
    }

    #[test]
    fn realtime_blocks_pad_input_underruns_and_bound_input_or_output_overruns() {
        let (_sender, _control, mut engine) = test_engine(1, 4);
        let short_input_samples = [0.75];
        let short_inputs = [GraphInput {
            node_id: "source",
            samples: &short_input_samples,
        }];
        let mut output = [9.0; 2];
        engine
            .process_realtime_block(&short_inputs, "output", 2, &mut output)
            .unwrap();
        assert_eq!(output, [0.75, 0.0]);

        let mut output = [9.0; 2];
        engine
            .process_realtime_block(&[], "output", 2, &mut output)
            .unwrap();
        assert_eq!(output, [0.0, 0.0]);

        let long_input_samples = [0.1, 0.2, 0.3, 0.4];
        let long_inputs = [GraphInput {
            node_id: "source",
            samples: &long_input_samples,
        }];
        let mut output = [9.0; 2];
        engine
            .process_realtime_block(&long_inputs, "output", 2, &mut output)
            .unwrap();
        assert_eq!(output, [0.1, 0.2]);

        let oversized_samples = [0.2, 0.3, 0.4, 0.5];
        let oversized_inputs = [GraphInput {
            node_id: "source",
            samples: &oversized_samples,
        }];
        let mut oversized_output = [9.0; 4];
        engine
            .process_realtime_block(&oversized_inputs, "output", 4, &mut oversized_output)
            .unwrap();
        assert_eq!(oversized_output, [0.2, 0.3, 0.0, 0.0]);

        let mut malformed_output = [9.0; 1];
        let result =
            engine.process_realtime_block(&short_inputs, "output", 2, &mut malformed_output);
        assert!(result.is_err());
        assert_eq!(malformed_output, [0.0]);
        assert_eq!(
            engine.io_stats(),
            AudioIoStats {
                input_underrun_frames: 3,
                input_overrun_frames: 2,
                output_overrun_frames: 2,
                rejected_blocks: 1,
            }
        );
    }

    #[test]
    fn applies_matching_revision_and_counts_stale_or_invalid_commands_on_audio_side() {
        let (mut sender, _activation_control, mut engine) = test_engine(12, 4);
        let gain_index = engine.node_index("gain").expect("gain node should exist");
        let gain_command = |revision, node_index, update| EngineCommand {
            graph_revision: revision,
            node_index,
            update,
        };

        sender
            .try_send(gain_command(
                12,
                gain_index,
                EngineParameterUpdate::GainDb(-6.0),
            ))
            .expect("first command should fit");
        sender
            .try_send(gain_command(
                11,
                gain_index,
                EngineParameterUpdate::GainDb(0.0),
            ))
            .expect("second command should fit");
        sender
            .try_send(gain_command(
                12,
                usize::MAX,
                EngineParameterUpdate::GainDb(0.0),
            ))
            .expect("third command should fit");

        let result = std::thread::spawn(move || {
            let mut output = process_one_block(&mut engine);
            for _ in 1..120 {
                output = process_one_block(&mut engine);
            }
            let stats = engine.command_stats();
            (engine, output, stats)
        })
        .join()
        .expect("audio-side processing thread should finish");

        let expected_gain = 10.0_f32.powf(-6.0 / 20.0);
        assert!((result.1[1] + 0.5 * expected_gain).abs() < 0.0001);
        assert_eq!(
            result.2,
            ControlCommandStats {
                applied: 1,
                stale_revision: 1,
                rejected: 1,
            }
        );
    }

    #[test]
    fn command_drain_is_bounded_per_audio_block() {
        let capacity = MAX_CONTROL_COMMANDS_PER_BLOCK + 1;
        let (mut sender, _activation_control, mut engine) = test_engine(3, capacity);
        let gain_index = engine.node_index("gain").expect("gain node should exist");
        for _ in 0..=MAX_CONTROL_COMMANDS_PER_BLOCK {
            sender
                .try_send(EngineCommand {
                    graph_revision: 3,
                    node_index: gain_index,
                    update: EngineParameterUpdate::GainDb(-1.0),
                })
                .expect("queue capacity should fit all test commands");
        }

        process_one_block(&mut engine);
        assert_eq!(
            engine.command_stats().applied,
            MAX_CONTROL_COMMANDS_PER_BLOCK as u64
        );

        process_one_block(&mut engine);
        assert_eq!(
            engine.command_stats().applied,
            (MAX_CONTROL_COMMANDS_PER_BLOCK + 1) as u64
        );
    }

    #[test]
    fn activates_only_newer_revisions_and_reclaims_processors_on_control_side() {
        let (mut command_sender, mut control, mut engine) = test_engine(10, 2);
        let prepared = control
            .prepare_graph(&test_graph(-6.0), 12, 48_000, 2)
            .expect("valid graph should prepare");
        let gain_index = prepared.node_index("gain").expect("gain index is returned");
        command_sender
            .try_send(EngineCommand {
                graph_revision: 12,
                node_index: gain_index,
                update: EngineParameterUpdate::GainDb(-3.0),
            })
            .expect("future revision update should fit");

        let mut output = process_one_block(&mut engine);
        for _ in 1..120 {
            output = process_one_block(&mut engine);
        }
        let active_gain = 10.0_f32.powf(-3.0 / 20.0);
        assert_eq!(engine.graph_revision(), 12);
        assert!((output[1] + 0.5 * active_gain).abs() < 0.0001);
        assert_eq!(
            engine.activation_stats(),
            GraphActivationStats {
                activated: 1,
                rejected_stale: 0,
                deferred_retirements: 0,
            }
        );
        let retired = control.try_reclaim().expect("old graph is returned");
        assert_eq!(
            retired.outcome(),
            GraphActivationOutcome::Activated {
                previous_revision: 10,
                active_revision: 12,
            }
        );
        drop(retired);

        control
            .prepare_graph(&test_graph(0.0), 11, 48_000, 2)
            .expect("stale candidate can still be queued for rejection");
        process_one_block(&mut engine);
        assert_eq!(engine.graph_revision(), 12);
        let stale = control.try_reclaim().expect("stale graph is returned");
        assert_eq!(
            stale.outcome(),
            GraphActivationOutcome::RejectedStale {
                candidate_revision: 11,
                active_revision: 12,
            }
        );
        assert_eq!(engine.activation_stats().rejected_stale, 1);
    }

    #[test]
    fn retirement_backpressure_defers_further_activation_without_dropping_graphs() {
        let (_command_sender, mut control, mut engine) = test_engine(1, 1);
        control
            .prepare_graph(&test_graph(-1.0), 2, 48_000, 2)
            .expect("revision 2 should prepare");
        process_one_block(&mut engine);
        assert_eq!(engine.graph_revision(), 2);

        control
            .prepare_graph(&test_graph(-2.0), 3, 48_000, 2)
            .expect("revision 3 should prepare");
        process_one_block(&mut engine);
        assert_eq!(engine.graph_revision(), 3);
        assert_eq!(engine.activation_stats().deferred_retirements, 1);

        control
            .prepare_graph(&test_graph(-3.0), 4, 48_000, 2)
            .expect("revision 4 should fit the now-empty activation queue");
        process_one_block(&mut engine);
        assert_eq!(engine.graph_revision(), 3);

        let first_retired = control
            .try_reclaim()
            .expect("revision 1 should be reclaimed");
        assert_eq!(
            first_retired.outcome(),
            GraphActivationOutcome::Activated {
                previous_revision: 1,
                active_revision: 2,
            }
        );
        drop(first_retired);

        process_one_block(&mut engine);
        assert_eq!(engine.graph_revision(), 4);
        let second_retired = control
            .try_reclaim()
            .expect("deferred revision 2 processor should be reclaimed");
        assert_eq!(
            second_retired.outcome(),
            GraphActivationOutcome::Activated {
                previous_revision: 2,
                active_revision: 3,
            }
        );
        drop(second_retired);
    }

    #[test]
    fn graph_replacement_stress_preserves_revisions_under_reclaim_backpressure() {
        const FINAL_REVISION: u64 = 128;
        let (mut command_sender, mut control, mut engine) = test_engine(1, 2);
        let mut reclaimed_outcomes = Vec::new();

        for revision in 2..=FINAL_REVISION {
            let gain_db = -((revision % 16) as f32) * 0.25;
            let prepared = control
                .prepare_graph(&test_graph(gain_db), revision, 48_000, 2)
                .expect("one candidate should fit the bounded activation queue");
            let gain_index = prepared
                .node_index("gain")
                .expect("gain index should exist");
            command_sender
                .try_send(EngineCommand {
                    graph_revision: revision,
                    node_index: gain_index,
                    update: EngineParameterUpdate::GainDb(gain_db),
                })
                .expect("one command should fit the bounded command queue");

            let mut attempts = 0;
            while engine.graph_revision() < revision {
                process_one_block(&mut engine);
                attempts += 1;
                if attempts % 3 == 0 {
                    while let Some(retired) = control.try_reclaim() {
                        reclaimed_outcomes.push(retired.outcome());
                        drop(retired);
                    }
                }
                assert!(
                    attempts < 16,
                    "revision {revision} should activate promptly"
                );
            }
            assert_eq!(engine.graph_revision(), revision);
            assert_eq!(engine.command_stats().applied, revision - 1);
        }

        for _ in 0..8 {
            process_one_block(&mut engine);
            while let Some(retired) = control.try_reclaim() {
                reclaimed_outcomes.push(retired.outcome());
                drop(retired);
            }
        }

        assert_eq!(engine.graph_revision(), FINAL_REVISION);
        assert_eq!(engine.activation_stats().activated, FINAL_REVISION - 1);
        assert!(engine.activation_stats().deferred_retirements > 0);
        assert_eq!(engine.activation_stats().rejected_stale, 0);
        assert_eq!(engine.command_stats().applied, FINAL_REVISION - 1);
        assert_eq!(engine.command_stats().stale_revision, 0);
        assert_eq!(engine.command_stats().rejected, 0);
        assert_eq!(reclaimed_outcomes.len() as u64, FINAL_REVISION - 1);
        for (index, outcome) in reclaimed_outcomes.into_iter().enumerate() {
            let previous_revision = index as u64 + 1;
            assert_eq!(
                outcome,
                GraphActivationOutcome::Activated {
                    previous_revision,
                    active_revision: previous_revision + 1,
                }
            );
        }
    }

    #[test]
    fn full_prepared_graph_queue_rejects_candidate_without_losing_queued_revisions() {
        let (_command_sender, mut control, mut engine) = test_engine(1, 2);
        for revision in 2..=3 {
            control
                .prepare_graph(&test_graph(-1.0), revision, 48_000, 2)
                .expect("each queued graph should fit the bounded queue");
        }
        assert_eq!(
            control.prepare_graph(&test_graph(-2.0), 4, 48_000, 2),
            Err(GraphActivationError::QueueFull { graph_revision: 4 })
        );

        process_one_block(&mut engine);
        assert_eq!(engine.graph_revision(), 2);
        control
            .prepare_graph(&test_graph(-2.0), 4, 48_000, 2)
            .expect("freed queue capacity should accept the retried candidate");
        process_one_block(&mut engine);
        assert_eq!(engine.graph_revision(), 3);
        process_one_block(&mut engine);
        assert_eq!(engine.graph_revision(), 4);
        assert_eq!(engine.activation_stats().activated, 3);

        let mut reclaimed = Vec::new();
        for _ in 0..4 {
            while let Some(retired) = control.try_reclaim() {
                reclaimed.push(retired.outcome());
                drop(retired);
            }
            process_one_block(&mut engine);
        }
        while let Some(retired) = control.try_reclaim() {
            reclaimed.push(retired.outcome());
            drop(retired);
        }
        assert_eq!(reclaimed.len(), 3);
        assert_eq!(
            reclaimed,
            vec![
                GraphActivationOutcome::Activated {
                    previous_revision: 1,
                    active_revision: 2,
                },
                GraphActivationOutcome::Activated {
                    previous_revision: 2,
                    active_revision: 3,
                },
                GraphActivationOutcome::Activated {
                    previous_revision: 3,
                    active_revision: 4,
                },
            ]
        );
    }

    #[test]
    fn future_revision_commands_wait_until_their_graph_is_activated() {
        let (mut sender, mut control, mut engine) = test_engine(1, 1);
        control
            .prepare_graph(&test_graph(-1.0), 2, 48_000, 2)
            .expect("revision 2 should prepare");
        process_one_block(&mut engine);
        control
            .prepare_graph(&test_graph(-3.0), 3, 48_000, 2)
            .expect("revision 3 should prepare");
        process_one_block(&mut engine);
        assert_eq!(engine.graph_revision(), 3);

        let prepared = control
            .prepare_graph(&test_graph(0.0), 4, 48_000, 2)
            .expect("revision 4 should prepare");
        let gain_index = prepared.node_index("gain").expect("gain index is returned");
        sender
            .try_send(EngineCommand {
                graph_revision: 4,
                node_index: gain_index,
                update: EngineParameterUpdate::GainDb(-6.0),
            })
            .expect("future revision update should fit");

        let still_active = process_one_block(&mut engine);
        assert_eq!(engine.graph_revision(), 3);
        assert!((still_active[0] - 10.0_f32.powf(-3.0 / 20.0)).abs() < 0.0001);
        assert_eq!(engine.command_stats().applied, 0);

        let first_retired = control
            .try_reclaim()
            .expect("revision 1 should be reclaimed");
        drop(first_retired);
        let mut activated_output = process_one_block(&mut engine);
        let requested_gain = 10.0_f32.powf(-6.0 / 20.0);
        assert!(activated_output[0] > requested_gain && activated_output[0] < 1.0);
        for _ in 1..120 {
            activated_output = process_one_block(&mut engine);
        }
        assert_eq!(engine.graph_revision(), 4);
        assert!((activated_output[1] + 0.5 * 10.0_f32.powf(-6.0 / 20.0)).abs() < 0.0001);
        assert_eq!(engine.command_stats().applied, 1);
    }
}
