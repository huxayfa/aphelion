//! Typed telemetry payloads.
//!
//! Payloads have a fixed layout per kind and are validated on both encoding
//! (via [`TelemetryPayload::validate`]) and decoding. Lengths are exact: an
//! under- or over-long payload is rejected, never padded or ignored.

use crate::TelemetryError;
use crate::codec::{Reader, Writer};
use crate::packet::PacketKind;

/// A typed telemetry payload.
pub trait TelemetryPayload: Sized {
    /// Packet kind this payload belongs to.
    const KIND: PacketKind;
    /// Write the payload fields.
    fn encode(&self, out: &mut Writer);
    /// Read the payload fields.
    fn decode(r: &mut Reader<'_>) -> Result<Self, TelemetryError>;
    /// Range validation; called before encoding and after decoding.
    fn validate(&self) -> Result<(), TelemetryError> {
        Ok(())
    }
}

/// Kernel task completion event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskEventPayload {
    pub task_id: u16,
    pub job_sequence: u64,
    pub response_us: u64,
    pub exec_us: u64,
    pub flags: u8,
}

impl TaskEventPayload {
    pub const FLAG_DEADLINE_MISSED: u8 = 1;

    pub const fn deadline_missed(&self) -> bool {
        self.flags & Self::FLAG_DEADLINE_MISSED != 0
    }
}

impl TelemetryPayload for TaskEventPayload {
    const KIND: PacketKind = PacketKind::TaskEvent;

    fn encode(&self, out: &mut Writer) {
        out.u16(self.task_id);
        out.u64(self.job_sequence);
        out.u64(self.response_us);
        out.u64(self.exec_us);
        out.u8(self.flags);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, TelemetryError> {
        Ok(Self {
            task_id: r.u16()?,
            job_sequence: r.u64()?,
            response_us: r.u64()?,
            exec_us: r.u64()?,
            flags: r.u8()?,
        })
    }

    fn validate(&self) -> Result<(), TelemetryError> {
        if self.flags & !Self::FLAG_DEADLINE_MISSED != 0 {
            return Err(TelemetryError::InvalidValue {
                field: "task_event.flags",
                value: self.flags as u64,
            });
        }
        Ok(())
    }
}

/// Onboard housekeeping: the only way the dashboard learns onboard metrics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MetricPayload {
    pub cpu_permille: u16,
    pub queue_depth: u16,
    pub queue_capacity: u16,
    pub queue_rejected: u32,
    pub deadline_misses: u32,
    pub uptime_us: u64,
}

impl TelemetryPayload for MetricPayload {
    const KIND: PacketKind = PacketKind::Metric;

    fn encode(&self, out: &mut Writer) {
        out.u16(self.cpu_permille);
        out.u16(self.queue_depth);
        out.u16(self.queue_capacity);
        out.u32(self.queue_rejected);
        out.u32(self.deadline_misses);
        out.u64(self.uptime_us);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, TelemetryError> {
        Ok(Self {
            cpu_permille: r.u16()?,
            queue_depth: r.u16()?,
            queue_capacity: r.u16()?,
            queue_rejected: r.u32()?,
            deadline_misses: r.u32()?,
            uptime_us: r.u64()?,
        })
    }

    fn validate(&self) -> Result<(), TelemetryError> {
        if self.cpu_permille > 1000 {
            return Err(TelemetryError::InvalidValue {
                field: "metric.cpu_permille",
                value: self.cpu_permille as u64,
            });
        }
        if self.queue_capacity > 0 && self.queue_depth > self.queue_capacity {
            return Err(TelemetryError::InvalidValue {
                field: "metric.queue_depth",
                value: self.queue_depth as u64,
            });
        }
        Ok(())
    }
}

/// Fault-manager event: class, detection time, recovery duration, outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultEventPayload {
    pub class: u8,
    pub detected_at: u64,
    pub recovery_us: u64,
    pub outcome: u8,
}

impl TelemetryPayload for FaultEventPayload {
    const KIND: PacketKind = PacketKind::FaultEvent;

    fn encode(&self, out: &mut Writer) {
        out.u8(self.class);
        out.u64(self.detected_at);
        out.u64(self.recovery_us);
        out.u8(self.outcome);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, TelemetryError> {
        Ok(Self {
            class: r.u8()?,
            detected_at: r.u64()?,
            recovery_us: r.u64()?,
            outcome: r.u8()?,
        })
    }
}

/// Periodic liveness beacon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeartbeatPayload {
    pub uptime_us: u64,
    pub tasks: u16,
    pub kernel_misses: u32,
}

impl TelemetryPayload for HeartbeatPayload {
    const KIND: PacketKind = PacketKind::Heartbeat;

    fn encode(&self, out: &mut Writer) {
        out.u64(self.uptime_us);
        out.u16(self.tasks);
        out.u32(self.kernel_misses);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, TelemetryError> {
        Ok(Self {
            uptime_us: r.u64()?,
            tasks: r.u16()?,
            kernel_misses: r.u32()?,
        })
    }
}

/// Outcome of a command request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandAckPayload {
    pub request_id: u64,
    pub command_id: u16,
    pub outcome: u8,
    pub detail: u32,
}

impl TelemetryPayload for CommandAckPayload {
    const KIND: PacketKind = PacketKind::CommandAck;

    fn encode(&self, out: &mut Writer) {
        out.u64(self.request_id);
        out.u16(self.command_id);
        out.u8(self.outcome);
        out.u32(self.detail);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, TelemetryError> {
        Ok(Self {
            request_id: r.u64()?,
            command_id: r.u16()?,
            outcome: r.u8()?,
            detail: r.u32()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Packet;

    fn roundtrip<P: TelemetryPayload + PartialEq + std::fmt::Debug>(p: P) {
        let packet = Packet::new(7, 1, 123, &p).unwrap();
        let bytes = packet.encode().unwrap();
        let decoded = Packet::decode(&bytes)
            .unwrap()
            .decode_payload::<P>()
            .unwrap();
        assert_eq!(decoded, p);
    }

    #[test]
    fn all_payloads_roundtrip() {
        roundtrip(TaskEventPayload {
            task_id: 1,
            job_sequence: 2,
            response_us: 3,
            exec_us: 4,
            flags: 0,
        });
        roundtrip(MetricPayload {
            cpu_permille: 500,
            queue_depth: 4,
            queue_capacity: 8,
            queue_rejected: 2,
            deadline_misses: 1,
            uptime_us: 9_000,
        });
        roundtrip(FaultEventPayload {
            class: 3,
            detected_at: 10,
            recovery_us: 20,
            outcome: 1,
        });
        roundtrip(HeartbeatPayload {
            uptime_us: 10,
            tasks: 2,
            kernel_misses: 0,
        });
        roundtrip(CommandAckPayload {
            request_id: 11,
            command_id: 2,
            outcome: 1,
            detail: 0,
        });
    }

    #[test]
    fn metric_ranges_are_validated() {
        let bad_cpu = MetricPayload {
            cpu_permille: 1001,
            queue_depth: 0,
            queue_capacity: 1,
            queue_rejected: 0,
            deadline_misses: 0,
            uptime_us: 0,
        };
        assert!(matches!(
            Packet::new(1, 0, 0, &bad_cpu),
            Err(TelemetryError::InvalidValue { .. })
        ));
        let bad_depth = MetricPayload {
            cpu_permille: 0,
            queue_depth: 2,
            queue_capacity: 1,
            queue_rejected: 0,
            deadline_misses: 0,
            uptime_us: 0,
        };
        assert!(matches!(
            Packet::new(1, 0, 0, &bad_depth),
            Err(TelemetryError::InvalidValue { .. })
        ));
    }

    #[test]
    fn unknown_task_event_flags_are_rejected() {
        let bad = TaskEventPayload {
            task_id: 1,
            job_sequence: 0,
            response_us: 0,
            exec_us: 0,
            flags: 0x80,
        };
        assert!(matches!(
            Packet::new(1, 0, 0, &bad),
            Err(TelemetryError::InvalidValue { .. })
        ));
    }

    #[test]
    fn deadline_flag_accessor() {
        let p = TaskEventPayload {
            task_id: 1,
            job_sequence: 0,
            response_us: 0,
            exec_us: 0,
            flags: TaskEventPayload::FLAG_DEADLINE_MISSED,
        };
        assert!(p.deadline_missed());
    }
}
