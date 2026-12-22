//! Ground station receiver and aggregation.

use aphelion_comms::{FrameDecoder, MAX_FRAME_PAYLOAD};
use aphelion_core::json::Json;
use aphelion_core::stats::SampleWindow;
use aphelion_core::time::Tick;
use aphelion_telemetry::{
    FaultEventPayload, MetricPayload, Packet, PacketKind, SequenceTracker, TaskEventPayload,
};
use std::collections::{BTreeMap, VecDeque};

/// Stream identity: application id plus packet kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StreamKey {
    pub apid: u16,
    pub kind: u8,
}

/// Per-stream state exposed in the snapshot.
#[derive(Clone, Debug)]
pub struct StreamState {
    pub apid: u16,
    pub kind: u8,
    pub tracker: SequenceTracker,
}

/// Latest housekeeping received from the spacecraft.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LatestHousekeeping {
    pub received_at: Tick,
    pub packet_timestamp: Tick,
    pub payload: MetricPayload,
}

/// Aggregated per-task event statistics.
#[derive(Clone, Debug, Default)]
pub struct TaskAggregate {
    pub task_id: u16,
    pub events: u64,
    pub missed: u64,
    pub last_response_us: u64,
    pub max_response_us: u64,
    pub total_response_us: u128,
}

/// A fault event received over telemetry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultRecord {
    pub received_at: Tick,
    pub class: u8,
    pub detected_at: u64,
    pub recovery_us: u64,
    pub outcome: u8,
}

/// One point in the bounded dashboard history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistorySample {
    pub at: Tick,
    pub packets_received: u64,
    pub invalid_packets: u64,
    pub sequence_gaps: u64,
    pub missed_numbers: u64,
    pub latency_p95_us: u64,
    pub queue_depth: Option<u16>,
    pub cpu_permille: Option<u16>,
}

/// Ground station sizing parameters.
#[derive(Clone, Copy, Debug)]
pub struct GroundConfig {
    pub history_capacity: usize,
    pub fault_capacity: usize,
    pub latency_capacity: usize,
    pub max_frame_payload: usize,
}

impl Default for GroundConfig {
    fn default() -> Self {
        Self {
            history_capacity: 600,
            fault_capacity: 128,
            latency_capacity: 200_000,
            max_frame_payload: MAX_FRAME_PAYLOAD,
        }
    }
}

/// Ground station: receives frames, decodes packets, aggregates.
pub struct GroundStation {
    decoder: FrameDecoder,
    streams: BTreeMap<StreamKey, StreamState>,
    kind_counts: BTreeMap<u8, u64>,
    tasks: BTreeMap<u16, TaskAggregate>,
    faults: VecDeque<FaultRecord>,
    fault_capacity: usize,
    history: VecDeque<HistorySample>,
    history_capacity: usize,
    latency: SampleWindow,
    housekeeping: Option<LatestHousekeeping>,
    packets_received: u64,
    bytes_received: u64,
    invalid_packets: u64,
    payload_errors: u64,
    last_error: Option<String>,
}

impl GroundStation {
    /// Create a ground station.
    pub fn new(config: GroundConfig) -> Self {
        assert!(
            config.history_capacity > 0,
            "history capacity must be positive"
        );
        assert!(config.fault_capacity > 0, "fault capacity must be positive");
        Self {
            decoder: FrameDecoder::new(config.max_frame_payload),
            streams: BTreeMap::new(),
            kind_counts: BTreeMap::new(),
            tasks: BTreeMap::new(),
            faults: VecDeque::new(),
            fault_capacity: config.fault_capacity,
            history: VecDeque::new(),
            history_capacity: config.history_capacity,
            latency: SampleWindow::new(config.latency_capacity),
            housekeeping: None,
            packets_received: 0,
            bytes_received: 0,
            invalid_packets: 0,
            payload_errors: 0,
            last_error: None,
        }
    }

    /// Feed received frame bytes at mission time `now`.
    pub fn receive_bytes(&mut self, now: Tick, bytes: &[u8]) {
        self.bytes_received += bytes.len() as u64;
        let mut decoder = std::mem::take(&mut self.decoder);
        decoder.feed(bytes, &mut |payload| self.on_frame(now, payload));
        self.decoder = decoder;
    }

    fn on_frame(&mut self, now: Tick, payload: &[u8]) {
        let packet = match Packet::decode(payload) {
            Ok(p) => p,
            Err(e) => {
                self.invalid_packets += 1;
                self.last_error = Some(format!("{e}"));
                return;
            }
        };
        self.packets_received += 1;
        *self.kind_counts.entry(packet.kind.as_u8()).or_default() += 1;

        let key = StreamKey {
            apid: packet.apid,
            kind: packet.kind.as_u8(),
        };
        let stream = self.streams.entry(key).or_insert_with(|| StreamState {
            apid: packet.apid,
            kind: packet.kind.as_u8(),
            tracker: SequenceTracker::default(),
        });
        stream.tracker.observe(packet.sequence);

        self.latency.record(now.saturating_sub(packet.timestamp));

        match packet.kind {
            PacketKind::TaskEvent => match packet.decode_payload::<TaskEventPayload>() {
                Ok(p) => {
                    let agg = self.tasks.entry(p.task_id).or_insert(TaskAggregate {
                        task_id: p.task_id,
                        ..TaskAggregate::default()
                    });
                    agg.events += 1;
                    if p.deadline_missed() {
                        agg.missed += 1;
                    }
                    agg.last_response_us = p.response_us;
                    agg.max_response_us = agg.max_response_us.max(p.response_us);
                    agg.total_response_us += p.response_us as u128;
                }
                Err(e) => {
                    self.payload_errors += 1;
                    self.last_error = Some(format!("{e}"));
                }
            },
            PacketKind::Metric => match packet.decode_payload::<MetricPayload>() {
                Ok(p) => {
                    self.housekeeping = Some(LatestHousekeeping {
                        received_at: now,
                        packet_timestamp: packet.timestamp,
                        payload: p,
                    });
                }
                Err(e) => {
                    self.payload_errors += 1;
                    self.last_error = Some(format!("{e}"));
                }
            },
            PacketKind::FaultEvent => match packet.decode_payload::<FaultEventPayload>() {
                Ok(p) => {
                    if self.faults.len() == self.fault_capacity {
                        self.faults.pop_front();
                    }
                    self.faults.push_back(FaultRecord {
                        received_at: now,
                        class: p.class,
                        detected_at: p.detected_at,
                        recovery_us: p.recovery_us,
                        outcome: p.outcome,
                    });
                }
                Err(e) => {
                    self.payload_errors += 1;
                    self.last_error = Some(format!("{e}"));
                }
            },
            _ => {}
        }
    }

    /// Total valid packets received.
    pub fn packets_received(&self) -> u64 {
        self.packets_received
    }

    /// Total bytes fed into the receiver.
    pub fn bytes_received(&self) -> u64 {
        self.bytes_received
    }

    /// Frames/packets that failed validation.
    pub fn invalid_packets(&self) -> u64 {
        self.invalid_packets
    }

    /// Payloads that decoded but failed validation.
    pub fn payload_errors(&self) -> u64 {
        self.payload_errors
    }

    /// Sum of sequence gaps across all streams.
    pub fn sequence_gaps(&self) -> u64 {
        self.streams.values().map(|s| s.tracker.stats().gaps).sum()
    }

    /// Sum of missed sequence numbers across all streams.
    pub fn missed_numbers(&self) -> u64 {
        self.streams
            .values()
            .map(|s| s.tracker.stats().missed)
            .sum()
    }

    /// Sum of duplicate packets across all streams.
    pub fn duplicates(&self) -> u64 {
        self.streams
            .values()
            .map(|s| s.tracker.stats().duplicates)
            .sum()
    }

    /// Latest housekeeping, if any.
    pub fn housekeeping(&self) -> Option<LatestHousekeeping> {
        self.housekeeping
    }

    /// Frame decoder counters.
    pub fn frame_stats(&self) -> aphelion_comms::FrameStats {
        self.decoder.stats()
    }

    /// Latency statistics over retained samples.
    pub fn latency_stats(&self) -> aphelion_core::stats::SampleStats {
        self.latency.stats()
    }

    /// Latency samples evicted from the bounded window.
    pub fn latency_dropped(&self) -> u64 {
        self.latency.dropped()
    }

    /// Latency samples retained.
    pub fn latency_retained(&self) -> usize {
        self.latency.len()
    }

    /// Append a history point from the current state.
    pub fn record_history(&mut self, now: Tick) {
        if self.history.len() == self.history_capacity {
            self.history.pop_front();
        }
        let hk = self.housekeeping;
        self.history.push_back(HistorySample {
            at: now,
            packets_received: self.packets_received,
            invalid_packets: self.invalid_packets,
            sequence_gaps: self.sequence_gaps(),
            missed_numbers: self.missed_numbers(),
            latency_p95_us: self.latency.stats().p95,
            queue_depth: hk.map(|h| h.payload.queue_depth),
            cpu_permille: hk.map(|h| h.payload.cpu_permille),
        });
    }

    /// Complete JSON snapshot for the dashboard API.
    pub fn snapshot(&self, now: Tick) -> Json {
        let frame_stats = self.decoder.stats();
        let latency = self.latency.stats();
        let streams: Vec<Json> = self
            .streams
            .values()
            .map(|s| {
                let st = s.tracker.stats();
                Json::object([
                    ("apid", Json::from(s.apid)),
                    (
                        "kind",
                        Json::from(
                            PacketKind::from_u8(s.kind)
                                .map(|k| k.name())
                                .unwrap_or("Unknown"),
                        ),
                    ),
                    ("expected", option_u32(s.tracker.expected())),
                    ("in_order", Json::from(st.in_order)),
                    ("gaps", Json::from(st.gaps)),
                    ("missed", Json::from(st.missed)),
                    ("duplicates", Json::from(st.duplicates)),
                    ("late", Json::from(st.late)),
                    ("resets", Json::from(st.resets)),
                ])
            })
            .collect();

        let kinds: Vec<(String, Json)> = self
            .kind_counts
            .iter()
            .map(|(&k, &v)| {
                (
                    PacketKind::from_u8(k)
                        .map(|p| p.name().to_string())
                        .unwrap_or_else(|| format!("Unknown({k})")),
                    Json::from(v),
                )
            })
            .collect();

        let tasks: Vec<Json> = self
            .tasks
            .values()
            .map(|t| {
                Json::object([
                    ("task_id", Json::from(t.task_id)),
                    ("events", Json::from(t.events)),
                    ("missed", Json::from(t.missed)),
                    ("last_response_us", Json::from(t.last_response_us)),
                    ("max_response_us", Json::from(t.max_response_us)),
                    (
                        "mean_response_us",
                        Json::from(if t.events > 0 {
                            t.total_response_us as f64 / t.events as f64
                        } else {
                            0.0
                        }),
                    ),
                ])
            })
            .collect();

        let faults: Vec<Json> = self
            .faults
            .iter()
            .map(|f| {
                Json::object([
                    ("received_at", Json::from(f.received_at)),
                    ("class", Json::from(f.class)),
                    ("detected_at", Json::from(f.detected_at)),
                    ("recovery_us", Json::from(f.recovery_us)),
                    ("outcome", Json::from(f.outcome)),
                ])
            })
            .collect();

        let history: Vec<Json> = self
            .history
            .iter()
            .map(|h| {
                Json::object([
                    ("at", Json::from(h.at)),
                    ("received", Json::from(h.packets_received)),
                    ("invalid", Json::from(h.invalid_packets)),
                    ("gaps", Json::from(h.sequence_gaps)),
                    ("missed_numbers", Json::from(h.missed_numbers)),
                    ("latency_p95_us", Json::from(h.latency_p95_us)),
                    ("queue_depth", option_u16(h.queue_depth)),
                    ("cpu_permille", option_u16(h.cpu_permille)),
                ])
            })
            .collect();

        let housekeeping = match self.housekeeping {
            None => Json::Null,
            Some(h) => Json::object([
                ("age_us", Json::from(now.saturating_sub(h.received_at))),
                ("packet_timestamp", Json::from(h.packet_timestamp)),
                ("cpu_permille", Json::from(h.payload.cpu_permille)),
                ("queue_depth", Json::from(h.payload.queue_depth)),
                ("queue_capacity", Json::from(h.payload.queue_capacity)),
                ("queue_rejected", Json::from(h.payload.queue_rejected)),
                ("deadline_misses", Json::from(h.payload.deadline_misses)),
                ("uptime_us", Json::from(h.payload.uptime_us)),
            ]),
        };

        Json::object([
            ("mission_time_us", Json::from(now)),
            (
                "ground",
                Json::object([
                    ("bytes_received", Json::from(self.bytes_received)),
                    ("packets_received", Json::from(self.packets_received)),
                    ("invalid_packets", Json::from(self.invalid_packets)),
                    ("payload_errors", Json::from(self.payload_errors)),
                    ("frames_ok", Json::from(frame_stats.frames_ok)),
                    ("frame_crc_errors", Json::from(frame_stats.crc_errors)),
                    ("frame_length_errors", Json::from(frame_stats.length_errors)),
                    ("resyncs", Json::from(frame_stats.resyncs)),
                    ("duplicates", Json::from(self.duplicates())),
                    ("sequence_gaps", Json::from(self.sequence_gaps())),
                    ("missed_numbers", Json::from(self.missed_numbers())),
                ]),
            ),
            (
                "latency_us",
                Json::object([
                    ("count", Json::from(latency.count)),
                    ("min", Json::from(latency.min)),
                    ("p50", Json::from(latency.p50)),
                    ("p95", Json::from(latency.p95)),
                    ("p99", Json::from(latency.p99)),
                    ("max", Json::from(latency.max)),
                    ("mean", Json::from(latency.mean)),
                    ("retained", Json::from(self.latency.len())),
                    ("dropped_samples", Json::from(self.latency.dropped())),
                ]),
            ),
            ("kinds", Json::Object(kinds)),
            ("streams", Json::Array(streams)),
            ("tasks", Json::Array(tasks)),
            ("housekeeping", housekeeping),
            ("faults", Json::Array(faults)),
            ("history", Json::Array(history)),
            (
                "last_error",
                self.last_error
                    .clone()
                    .map(Json::from)
                    .unwrap_or(Json::Null),
            ),
        ])
    }
}

fn option_u16(v: Option<u16>) -> Json {
    v.map(Json::from).unwrap_or(Json::Null)
}

fn option_u32(v: Option<u32>) -> Json {
    v.map(Json::from).unwrap_or(Json::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aphelion_comms::encode_frame;
    use aphelion_telemetry::{HeartbeatPayload, TelemetryPayload, Writer};

    fn packet_bytes<P: TelemetryPayload>(seq: u32, ts: Tick, payload: &P) -> Vec<u8> {
        Packet::new(1, seq, ts, payload).unwrap().encode().unwrap()
    }

    #[test]
    fn receives_and_aggregates() {
        let mut g = GroundStation::new(GroundConfig::default());
        let hb = HeartbeatPayload {
            uptime_us: 5,
            tasks: 2,
            kernel_misses: 0,
        };
        for seq in 0..3 {
            let frame = encode_frame(&packet_bytes(seq, 100, &hb));
            g.receive_bytes(1_000 + seq as Tick, &frame);
        }
        assert_eq!(g.packets_received(), 3);
        assert_eq!(g.invalid_packets(), 0);
        assert_eq!(g.sequence_gaps(), 0);
    }

    #[test]
    fn counts_gaps_and_duplicates() {
        let mut g = GroundStation::new(GroundConfig::default());
        let hb = HeartbeatPayload {
            uptime_us: 0,
            tasks: 1,
            kernel_misses: 0,
        };
        for seq in [0u32, 1, 4, 4, 5] {
            let frame = encode_frame(&packet_bytes(seq, 0, &hb));
            g.receive_bytes(0, &frame);
        }
        assert_eq!(g.packets_received(), 5);
        assert_eq!(g.sequence_gaps(), 1);
        assert_eq!(g.missed_numbers(), 2);
        assert_eq!(g.duplicates(), 1);
    }

    #[test]
    fn rejects_corrupted_frames_and_packets() {
        let mut g = GroundStation::new(GroundConfig::default());
        let hb = HeartbeatPayload {
            uptime_us: 0,
            tasks: 1,
            kernel_misses: 0,
        };
        let mut frame = encode_frame(&packet_bytes(0, 0, &hb));
        frame[7] ^= 0xFF;
        g.receive_bytes(0, &frame);
        assert_eq!(g.packets_received(), 0);
        // Frame CRC fails, so the packet decoder never sees it.
        assert_eq!(g.invalid_packets(), 0);
        let snap = g.snapshot(0).to_json_string();
        assert!(snap.contains("\"frame_crc_errors\":1"), "{snap}");
    }

    #[test]
    fn housekeeping_and_tasks_aggregate() {
        let mut g = GroundStation::new(GroundConfig::default());
        let metric = MetricPayload {
            cpu_permille: 250,
            queue_depth: 3,
            queue_capacity: 8,
            queue_rejected: 1,
            deadline_misses: 2,
            uptime_us: 100,
        };
        let event = TaskEventPayload {
            task_id: 7,
            job_sequence: 0,
            response_us: 50,
            exec_us: 40,
            flags: TaskEventPayload::FLAG_DEADLINE_MISSED,
        };
        g.receive_bytes(10, &encode_frame(&packet_bytes(0, 10, &metric)));
        g.receive_bytes(20, &encode_frame(&packet_bytes(0, 20, &event)));
        let hk = g.housekeeping().unwrap();
        assert_eq!(hk.payload.cpu_permille, 250);
        assert_eq!(hk.received_at, 10);
        assert_eq!(hk.packet_timestamp, 10);
        let snap = g.snapshot(30).to_json_string();
        assert!(snap.contains("\"age_us\":20"), "{snap}");
        assert!(snap.contains("\"task_id\":7"), "{snap}");
        assert!(snap.contains("\"missed\":1"), "{snap}");
    }

    #[test]
    fn history_is_bounded() {
        let mut g = GroundStation::new(GroundConfig {
            history_capacity: 10,
            ..GroundConfig::default()
        });
        for t in 0..100 {
            g.record_history(t);
        }
        let snap = g.snapshot(100).to_json_string();
        // 10 history entries => 10 occurrences of the "at" key inside history.
        assert_eq!(snap.matches("\"at\":").count(), 10);
    }

    #[test]
    fn payload_validation_errors_are_counted() {
        let mut g = GroundStation::new(GroundConfig::default());
        // Hand-craft a Metric packet with an invalid queue depth.
        let mut w = Writer::new();
        w.u16(10); // cpu
        w.u16(9); // depth
        w.u16(8); // capacity
        w.u32(0);
        w.u32(0);
        w.u64(0);
        let p = Packet {
            version: aphelion_telemetry::VERSION,
            kind: PacketKind::Metric,
            apid: 1,
            sequence: 0,
            timestamp: 0,
            payload: w.into_vec(),
        };
        g.receive_bytes(0, &encode_frame(&p.encode().unwrap()));
        assert_eq!(g.packets_received(), 1);
        assert_eq!(g.payload_errors(), 1);
    }
}
