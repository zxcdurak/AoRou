use crate::control_queue::{EngineCommand, EngineCommandReceiver};
use crate::graph::Graph;
use crate::graph_activation::{GraphActivationAudio, ReclaimedGraph};
use crate::graph_executor::{GraphExecutionError, GraphInput, GraphProcessor};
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
        })
    }

    /// Returns the active graph's node index for control-side command construction.
    pub fn node_index(&self, node_id: &str) -> Option<usize> {
        self.processor.node_index(node_id)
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

    /// Consumes the runtime on the control side after the audio side has stopped.
    pub fn stop(self) -> GraphProcessor {
        self.processor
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

#[cfg(test)]
mod tests {
    use super::{
        AudioBlockEngine, ControlCommandStats, GraphActivationStats, MAX_CONTROL_COMMANDS_PER_BLOCK,
    };
    use crate::control_queue::{EngineCommand, EngineParameterUpdate, engine_command_queue};
    use crate::graph::{ChannelLayout, Graph, GraphEdge, GraphNode, NodeKind};
    use crate::graph_activation::{GraphActivationOutcome, graph_activation_queues};
    use crate::graph_executor::GraphInput;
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
            let output = process_one_block(&mut engine);
            let stats = engine.command_stats();
            (engine, output, stats)
        })
        .join()
        .expect("audio-side processing thread should finish");

        let expected_gain = 10.0_f32.powf(-6.0 / 20.0);
        assert!((result.1[0] - expected_gain).abs() < 0.0001);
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

        let output = process_one_block(&mut engine);
        let active_gain = 10.0_f32.powf(-3.0 / 20.0);
        assert_eq!(engine.graph_revision(), 12);
        assert!((output[0] - active_gain).abs() < 0.0001);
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
        let activated_output = process_one_block(&mut engine);
        assert_eq!(engine.graph_revision(), 4);
        assert!((activated_output[0] - 10.0_f32.powf(-6.0 / 20.0)).abs() < 0.0001);
        assert_eq!(engine.command_stats().applied, 1);
    }
}
