use crate::dsp::EqBandParameters;
use rtrb::{Consumer, Producer, PushError, RingBuffer};
use std::num::NonZeroUsize;

/// A bounded parameter update addressed to a node in one compiled graph revision.
///
/// `node_index` is resolved by the control plane before enqueueing, so handling a
/// command does not need to look up or allocate a node identifier on the audio thread.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EngineCommand {
    pub graph_revision: u64,
    pub node_index: usize,
    pub update: EngineParameterUpdate,
}

/// Real-time parameter updates carried by the bounded command queue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EngineParameterUpdate {
    GainDb(f32),
    Muted(bool),
    EqBand {
        band_index: u8,
        parameters: EqBandParameters,
    },
    Limiter {
        ceiling_dbfs: f32,
        release_ms: f32,
    },
}

/// The control-thread end of an SPSC real-time command queue.
pub struct EngineCommandSender {
    producer: Producer<EngineCommand>,
}

impl EngineCommandSender {
    /// Adds a command without waiting. If full, returns the command unchanged.
    pub fn try_send(&mut self, command: EngineCommand) -> Result<(), EngineCommand> {
        match self.producer.push(command) {
            Ok(()) => Ok(()),
            Err(PushError::Full(command)) => Err(command),
        }
    }
}

/// The audio-thread end of an SPSC real-time command queue.
pub struct EngineCommandReceiver {
    consumer: Consumer<EngineCommand>,
}

impl EngineCommandReceiver {
    /// Reads the next command without waiting; returns `None` when the queue is empty.
    pub fn try_receive(&mut self) -> Option<EngineCommand> {
        self.consumer.pop().ok()
    }
}

/// Creates a fixed-capacity, lock-free single-producer/single-consumer command queue.
///
/// The producer must remain on the control thread and the consumer on one audio
/// thread. Queue creation allocates; `try_send` and `try_receive` do not allocate
/// or block. A full queue rejects new commands instead of overwriting old ones.
pub fn engine_command_queue(
    capacity: NonZeroUsize,
) -> (EngineCommandSender, EngineCommandReceiver) {
    let (producer, consumer) = RingBuffer::new(capacity.get());
    (
        EngineCommandSender { producer },
        EngineCommandReceiver { consumer },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gain_command(revision: u64, node_index: usize, gain_db: f32) -> EngineCommand {
        EngineCommand {
            graph_revision: revision,
            node_index,
            update: EngineParameterUpdate::GainDb(gain_db),
        }
    }

    #[test]
    fn command_queue_preserves_fifo_and_reports_full_without_overwriting() {
        let capacity = NonZeroUsize::new(2).expect("test capacity is nonzero");
        let (mut sender, mut receiver) = engine_command_queue(capacity);
        let first = gain_command(7, 1, -3.0);
        let second = gain_command(7, 2, 1.5);
        let rejected = gain_command(7, 3, 6.0);

        assert_eq!(sender.try_send(first), Ok(()));
        assert_eq!(sender.try_send(second), Ok(()));
        assert_eq!(sender.try_send(rejected), Err(rejected));
        assert_eq!(receiver.try_receive(), Some(first));
        assert_eq!(receiver.try_receive(), Some(second));
        assert_eq!(receiver.try_receive(), None);
    }

    #[test]
    fn command_queue_accepts_parameter_payloads_without_reinterpreting_them() {
        let capacity = NonZeroUsize::new(1).expect("test capacity is nonzero");
        let (mut sender, mut receiver) = engine_command_queue(capacity);
        let command = EngineCommand {
            graph_revision: 19,
            node_index: 4,
            update: EngineParameterUpdate::EqBand {
                band_index: 2,
                parameters: EqBandParameters {
                    frequency_hz: 2400.0,
                    gain_db: -2.0,
                    q: 1.2,
                },
            },
        };

        assert_eq!(sender.try_send(command), Ok(()));
        assert_eq!(receiver.try_receive(), Some(command));
    }
}
