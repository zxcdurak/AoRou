use crate::dsp::MeterReading;
use rtrb::{Consumer, Producer, PushError, RingBuffer};
use std::num::NonZeroUsize;

/// Maximum number of Meter nodes included in one fixed-size telemetry snapshot.
pub const MAX_TELEMETRY_METERS: usize = 8;

/// Maximum graph nodes inspected when collecting meter summaries per snapshot.
pub const MAX_TELEMETRY_NODE_SCAN: usize = 256;

/// One graph node's measured output level, addressed by compiled node index.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NodeActivityTelemetry {
    pub node_index: u16,
    pub reading: MeterReading,
}

/// One Meter node reading addressed by its deterministic graph node index.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MeterTelemetry {
    pub node_index: usize,
    pub reading: MeterReading,
}

/// Fixed-size, allocation-free summary of engine activity; it never contains PCM.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioTelemetrySnapshot {
    pub sequence: u64,
    pub graph_revision: u64,
    pub dropped_snapshots: u64,
    pub commands_applied: u64,
    pub commands_stale_revision: u64,
    pub commands_rejected: u64,
    pub graphs_activated: u64,
    pub graphs_rejected_stale: u64,
    pub graph_retirements_deferred: u64,
    pub input_underrun_frames: u64,
    pub input_overrun_frames: u64,
    pub output_overrun_frames: u64,
    pub rejected_blocks: u64,
    pub meter_count: u8,
    pub meters: [MeterTelemetry; MAX_TELEMETRY_METERS],
    pub omitted_meter_nodes: u64,
    pub meter_scan_truncated: bool,
    pub node_activity_count: u16,
    pub node_activities: [NodeActivityTelemetry; MAX_TELEMETRY_NODE_SCAN],
    pub node_activity_truncated: bool,
}

impl Default for AudioTelemetrySnapshot {
    fn default() -> Self {
        Self {
            sequence: 0,
            graph_revision: 0,
            dropped_snapshots: 0,
            commands_applied: 0,
            commands_stale_revision: 0,
            commands_rejected: 0,
            graphs_activated: 0,
            graphs_rejected_stale: 0,
            graph_retirements_deferred: 0,
            input_underrun_frames: 0,
            input_overrun_frames: 0,
            output_overrun_frames: 0,
            rejected_blocks: 0,
            meter_count: 0,
            meters: [MeterTelemetry::default(); MAX_TELEMETRY_METERS],
            omitted_meter_nodes: 0,
            meter_scan_truncated: false,
            node_activity_count: 0,
            node_activities: [NodeActivityTelemetry::default(); MAX_TELEMETRY_NODE_SCAN],
            node_activity_truncated: false,
        }
    }
}

/// Audio-side publisher for bounded, rate-limited telemetry snapshots.
pub struct AudioTelemetryPublisher {
    producer: Producer<AudioTelemetrySnapshot>,
    report_interval_frames: usize,
    frames_since_report: usize,
    next_sequence: u64,
    dropped_snapshots: u64,
}

impl AudioTelemetryPublisher {
    /// Advances the reporting cadence by one audio block and reports when due.
    pub(crate) fn report_due(&mut self, frames: usize) -> bool {
        self.frames_since_report = self.frames_since_report.saturating_add(frames);
        if self.frames_since_report < self.report_interval_frames {
            return false;
        }
        self.frames_since_report %= self.report_interval_frames;
        true
    }

    /// Publishes without waiting; a full queue drops this snapshot and counts it.
    pub(crate) fn try_publish(&mut self, mut snapshot: AudioTelemetrySnapshot) -> bool {
        snapshot.sequence = self.next_sequence;
        snapshot.dropped_snapshots = self.dropped_snapshots;
        self.next_sequence = self.next_sequence.saturating_add(1);
        match self.producer.push(snapshot) {
            Ok(()) => true,
            Err(PushError::Full(_)) => {
                self.dropped_snapshots = self.dropped_snapshots.saturating_add(1);
                false
            }
        }
    }
}

/// Control-side receiver for bounded audio telemetry.
pub struct AudioTelemetryReceiver {
    consumer: Consumer<AudioTelemetrySnapshot>,
}

impl AudioTelemetryReceiver {
    /// Receives one snapshot without waiting.
    pub fn try_receive(&mut self) -> Option<AudioTelemetrySnapshot> {
        self.consumer.pop().ok()
    }

    /// Drains the bounded queue and returns only its newest available snapshot.
    pub fn try_receive_latest(&mut self) -> Option<AudioTelemetrySnapshot> {
        let mut latest = self.try_receive();
        while let Some(snapshot) = self.try_receive() {
            latest = Some(snapshot);
        }
        latest
    }
}

/// Creates fixed-capacity SPSC telemetry endpoints.
///
/// `report_interval_frames` controls audio-side publication frequency. Queue
/// creation allocates; publishing and receiving do not allocate or block.
pub fn audio_telemetry_queue(
    capacity: NonZeroUsize,
    report_interval_frames: NonZeroUsize,
) -> (AudioTelemetryPublisher, AudioTelemetryReceiver) {
    let (producer, consumer) = RingBuffer::new(capacity.get());
    (
        AudioTelemetryPublisher {
            producer,
            report_interval_frames: report_interval_frames.get(),
            frames_since_report: 0,
            next_sequence: 0,
            dropped_snapshots: 0,
        },
        AudioTelemetryReceiver { consumer },
    )
}

#[cfg(test)]
mod tests {
    use super::{AudioTelemetrySnapshot, audio_telemetry_queue};
    use std::num::NonZeroUsize;

    #[test]
    fn telemetry_is_rate_limited_bounded_and_reports_dropped_snapshots() {
        let capacity = NonZeroUsize::new(1).expect("queue capacity is nonzero");
        let interval = NonZeroUsize::new(2).expect("interval is nonzero");
        let (mut publisher, mut receiver) = audio_telemetry_queue(capacity, interval);

        assert!(!publisher.report_due(1));
        assert!(publisher.report_due(1));
        assert!(publisher.try_publish(AudioTelemetrySnapshot::default()));

        assert!(publisher.report_due(2));
        assert!(!publisher.try_publish(AudioTelemetrySnapshot::default()));
        assert_eq!(receiver.try_receive_latest().unwrap().sequence, 0);

        assert!(publisher.report_due(2));
        assert!(publisher.try_publish(AudioTelemetrySnapshot::default()));
        let latest = receiver.try_receive_latest().unwrap();
        assert_eq!(latest.sequence, 2);
        assert_eq!(latest.dropped_snapshots, 1);
        assert!(receiver.try_receive_latest().is_none());
    }
}
