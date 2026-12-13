use crate::graph::Graph;
use crate::graph_executor::{GraphExecutionError, GraphProcessor};
use rtrb::{Consumer, Producer, PushError, RingBuffer};
use std::error::Error;
use std::fmt::{Display, Formatter};
use std::num::NonZeroUsize;

pub(crate) struct PreparedGraph {
    pub(crate) revision: u64,
    pub(crate) processor: GraphProcessor,
}

/// The result returned to the control side after the audio side handles a graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphActivationOutcome {
    Activated {
        previous_revision: u64,
        active_revision: u64,
    },
    RejectedStale {
        candidate_revision: u64,
        active_revision: u64,
    },
}

/// A graph processor reclaimed from the audio side and safe to drop on the control side.
pub struct ReclaimedGraph {
    outcome: GraphActivationOutcome,
    processor: GraphProcessor,
}

impl ReclaimedGraph {
    pub(crate) fn activated(
        processor: GraphProcessor,
        previous_revision: u64,
        active_revision: u64,
    ) -> Self {
        Self {
            outcome: GraphActivationOutcome::Activated {
                previous_revision,
                active_revision,
            },
            processor,
        }
    }

    pub(crate) fn rejected_stale(
        processor: GraphProcessor,
        candidate_revision: u64,
        active_revision: u64,
    ) -> Self {
        Self {
            outcome: GraphActivationOutcome::RejectedStale {
                candidate_revision,
                active_revision,
            },
            processor,
        }
    }

    pub fn outcome(&self) -> GraphActivationOutcome {
        self.outcome
    }

    /// Returns ownership of the prepared or retired processor to the control side.
    pub fn into_processor(self) -> GraphProcessor {
        self.processor
    }
}

/// Errors from preparing a graph or placing it in the bounded activation queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphActivationError {
    Prepare(GraphExecutionError),
    QueueFull { graph_revision: u64 },
}

impl Display for GraphActivationError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Prepare(error) => write!(formatter, "Could not prepare graph: {error}"),
            Self::QueueFull { graph_revision } => write!(
                formatter,
                "Graph activation queue is full; revision {graph_revision} was not queued"
            ),
        }
    }
}

impl Error for GraphActivationError {}

impl From<GraphExecutionError> for GraphActivationError {
    fn from(error: GraphExecutionError) -> Self {
        Self::Prepare(error)
    }
}

/// Node ordering for a successfully queued graph, used to address later commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedGraphInfo {
    pub revision: u64,
    node_ids: Vec<String>,
}

impl PreparedGraphInfo {
    /// Resolves an ID using the exact deterministic order used by its processor.
    pub fn node_index(&self, node_id: &str) -> Option<usize> {
        self.node_ids.iter().position(|id| id == node_id)
    }
}

/// The control-side endpoints for graph preparation and reclamation.
pub struct GraphActivationControl {
    prepared: Producer<PreparedGraph>,
    reclaimed: Consumer<ReclaimedGraph>,
}

impl GraphActivationControl {
    /// Builds the graph and its buffers here, then transfers ownership without waiting.
    pub fn prepare_graph(
        &mut self,
        graph: &Graph,
        graph_revision: u64,
        sample_rate_hz: u32,
        max_frames: usize,
    ) -> Result<PreparedGraphInfo, GraphActivationError> {
        let processor = GraphProcessor::new(graph, sample_rate_hz, max_frames)?;
        let node_ids = processor.node_ids_in_order().map(str::to_owned).collect();
        let prepared = PreparedGraph {
            revision: graph_revision,
            processor,
        };
        match self.prepared.push(prepared) {
            Ok(()) => Ok(PreparedGraphInfo {
                revision: graph_revision,
                node_ids,
            }),
            Err(PushError::Full(prepared)) => Err(GraphActivationError::QueueFull {
                graph_revision: prepared.revision,
            }),
        }
    }

    /// Reclaims one processor after it leaves the audio side; drop it here, not in a callback.
    pub fn try_reclaim(&mut self) -> Option<ReclaimedGraph> {
        self.reclaimed.pop().ok()
    }
}

/// The audio-side endpoints for graph activation and safe reclamation.
pub struct GraphActivationAudio {
    prepared: Consumer<PreparedGraph>,
    reclaimed: Producer<ReclaimedGraph>,
}

impl GraphActivationAudio {
    pub(crate) fn try_receive(&mut self) -> Option<PreparedGraph> {
        self.prepared.pop().ok()
    }

    pub(crate) fn try_reclaim(&mut self, graph: ReclaimedGraph) -> Result<(), ReclaimedGraph> {
        match self.reclaimed.push(graph) {
            Ok(()) => Ok(()),
            Err(PushError::Full(graph)) => Err(graph),
        }
    }
}

/// Creates control/audio SPSC queues for prepared graphs and returned processors.
///
/// Both queues have the given fixed capacity. Their endpoints must each remain on
/// their designated side and be destroyed after audio processing has stopped.
pub fn graph_activation_queues(
    capacity: NonZeroUsize,
) -> (GraphActivationControl, GraphActivationAudio) {
    let (prepared_sender, prepared_receiver) = RingBuffer::new(capacity.get());
    let (reclaimed_sender, reclaimed_receiver) = RingBuffer::new(capacity.get());
    (
        GraphActivationControl {
            prepared: prepared_sender,
            reclaimed: reclaimed_receiver,
        },
        GraphActivationAudio {
            prepared: prepared_receiver,
            reclaimed: reclaimed_sender,
        },
    )
}
