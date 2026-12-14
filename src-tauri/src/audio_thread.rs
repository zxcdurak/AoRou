use crate::audio_engine::AudioBlockEngine;
use std::error::Error;
use std::fmt::{Display, Formatter};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

/// Errors that can occur while starting or joining the real-time worker.
#[derive(Debug)]
pub enum AudioThreadError {
    Spawn(io::Error),
    Panicked,
}

impl Display for AudioThreadError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Spawn(error) => write!(formatter, "Could not start audio worker: {error}"),
            Self::Panicked => formatter.write_str("Audio worker thread panicked"),
        }
    }
}

impl Error for AudioThreadError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Spawn(error) => Some(error),
            Self::Panicked => None,
        }
    }
}

/// Owns the audio runtime on one dedicated OS thread.
///
/// The task runs on the worker thread and is responsible for driving blocks (and,
/// when integrated, its audio device). It must poll `shutdown_requested` regularly;
/// device waits must be bounded or explicitly woken so shutdown and `join` can finish.
/// Do not allocate, log, or block inside the task's audio callback path.
pub struct AudioThreadWorker {
    shutdown_requested: Arc<AtomicBool>,
    join_handle: Option<JoinHandle<AudioBlockEngine>>,
}

impl AudioThreadWorker {
    /// Starts a named worker and transfers the prepared runtime to it.
    pub fn spawn<F>(engine: AudioBlockEngine, task: F) -> Result<Self, AudioThreadError>
    where
        F: FnOnce(&mut AudioBlockEngine, &AtomicBool) + Send + 'static,
    {
        let shutdown_requested = Arc::new(AtomicBool::new(false));
        let worker_shutdown = Arc::clone(&shutdown_requested);
        let join_handle = thread::Builder::new()
            .name("aurou-audio".to_owned())
            .spawn(move || {
                let mut engine = engine;
                task(&mut engine, worker_shutdown.as_ref());
                engine
            })
            .map_err(AudioThreadError::Spawn)?;

        Ok(Self {
            shutdown_requested,
            join_handle: Some(join_handle),
        })
    }

    /// Requests worker shutdown without waiting for its current callback to finish.
    pub fn request_stop(&self) {
        self.shutdown_requested.store(true, Ordering::Release);
    }

    /// Requests shutdown, joins the worker, and returns its runtime to the caller.
    pub fn join(mut self) -> Result<AudioBlockEngine, AudioThreadError> {
        self.request_stop();
        let Some(join_handle) = self.join_handle.take() else {
            return Err(AudioThreadError::Panicked);
        };
        join_handle.join().map_err(|_| AudioThreadError::Panicked)
    }
}

impl Drop for AudioThreadWorker {
    fn drop(&mut self) {
        self.request_stop();
        if let Some(join_handle) = self.join_handle.take() {
            let _ = join_handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AudioThreadWorker;
    use crate::audio_engine::AudioBlockEngine;
    use crate::control_queue::{EngineCommand, EngineParameterUpdate, engine_command_queue};
    use crate::graph::{ChannelLayout, Graph, GraphEdge, GraphNode, NodeKind};
    use crate::graph_activation::graph_activation_queues;
    use crate::graph_executor::GraphInput;
    use std::num::NonZeroUsize;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    fn test_graph() -> Graph {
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
                        gain_db: 0.0,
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

    #[test]
    fn control_thread_sends_commands_to_runtime_owned_by_audio_worker() {
        let capacity = NonZeroUsize::new(4).expect("test capacity is nonzero");
        let (mut command_sender, command_receiver) = engine_command_queue(capacity);
        let (_activation_control, activation_audio) = graph_activation_queues(capacity);
        let engine = AudioBlockEngine::prepare(
            &test_graph(),
            1,
            48_000,
            2,
            command_receiver,
            activation_audio,
        )
        .expect("test graph should prepare");
        let gain_index = engine.node_index("gain").expect("gain node should exist");
        let control_thread_id = thread::current().id();
        let (started_sender, started_receiver) = mpsc::channel();
        let (applied_sender, applied_receiver) = mpsc::channel();

        let worker = AudioThreadWorker::spawn(engine, move |engine, shutdown_requested| {
            started_sender
                .send(thread::current().id())
                .expect("test should receive worker thread ID");
            let input_samples = [1.0, 0.5];
            let inputs = [GraphInput {
                node_id: "source",
                samples: &input_samples,
            }];
            let mut output = [0.0; 2];
            while engine.command_stats().applied == 0 && !shutdown_requested.load(Ordering::Acquire)
            {
                engine
                    .process_block(&inputs, "output", 2, &mut output)
                    .expect("worker should process valid blocks");
                thread::yield_now();
            }
            applied_sender
                .send(engine.command_stats().applied)
                .expect("test should receive applied command count");
            while !shutdown_requested.load(Ordering::Acquire) {
                thread::yield_now();
            }
        })
        .expect("audio worker should start");

        let worker_thread_id = started_receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("worker should report its thread ID");
        assert_ne!(worker_thread_id, control_thread_id);
        command_sender
            .try_send(EngineCommand {
                graph_revision: 1,
                node_index: gain_index,
                update: EngineParameterUpdate::GainDb(-6.0),
            })
            .expect("control command should fit the bounded queue");
        assert_eq!(
            applied_receiver
                .recv_timeout(Duration::from_secs(2))
                .expect("audio worker should apply the control command"),
            1
        );

        let engine = worker.join().expect("audio worker should join cleanly");
        assert_eq!(engine.command_stats().applied, 1);
        drop(engine.stop());
    }

    #[test]
    fn drop_requests_worker_shutdown_and_joins() {
        let capacity = NonZeroUsize::new(1).expect("test capacity is nonzero");
        let (_command_sender, command_receiver) = engine_command_queue(capacity);
        let (_activation_control, activation_audio) = graph_activation_queues(capacity);
        let engine = AudioBlockEngine::prepare(
            &test_graph(),
            1,
            48_000,
            2,
            command_receiver,
            activation_audio,
        )
        .expect("test graph should prepare");
        let (started_sender, started_receiver) = mpsc::channel();
        let worker =
            AudioThreadWorker::spawn(engine, move |_engine, shutdown_requested: &AtomicBool| {
                started_sender
                    .send(())
                    .expect("test should observe worker startup");
                while !shutdown_requested.load(Ordering::Acquire) {
                    thread::yield_now();
                }
            })
            .expect("audio worker should start");
        started_receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("worker should start before it is dropped");

        drop(worker);
    }
}
