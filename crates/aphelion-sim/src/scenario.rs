//! End-to-end scenario execution.

use crate::config::ScenarioConfig;
use crate::state::PlatformState;
use aphelion_command::{
    CMD_ENTER_SAFE_MODE, CMD_REQUEST_HEARTBEAT, CMD_SET_TELEMETRY_PERIOD, CMD_TRIGGER_CHECKPOINT,
    Command, CommandConfig, CommandExecutor, CommandKey, CommandOutcome, CommandVerifier, Role,
};
use aphelion_comms::{LinkConfig, LinkStats, SendOutcome, SimulatedLink, encode_frame};
use aphelion_core::queue::BoundedQueue;
use aphelion_core::stats::SampleStats;
use aphelion_core::time::{TICKS_PER_MS, TICKS_PER_SEC, Tick, ms_to_ticks};
use aphelion_fault::{FaultClass, FaultConfig, FaultManager, FaultRecord, RecoveryOutcome};
use aphelion_ground::{DashboardServer, GroundConfig, GroundStation};
use aphelion_hal::{Clock, HostClock, MemoryStorage};
use aphelion_kernel::{Kernel, KernelConfig, KernelError, KernelEventKind, KernelStats, TaskId};
use aphelion_persistence::{Checkpoint, CheckpointStore};
use aphelion_telemetry::{
    CommandAckPayload, FaultEventPayload, HeartbeatPayload, MetricPayload, Packet, PacketKind,
    TaskEventPayload, TelemetryPayload,
};
use std::time::{Duration, Instant};

/// Telemetry application id for kernel task events.
pub const APID_TASK_EVENT: u16 = 0x0101;
/// Telemetry application id for housekeeping metrics.
pub const APID_METRIC: u16 = 0x0102;
/// Telemetry application id for heartbeats.
pub const APID_HEARTBEAT: u16 = 0x0103;
/// Telemetry application id for fault events.
pub const APID_FAULT: u16 = 0x0104;
/// Telemetry application id for command acknowledgements.
pub const APID_COMMAND_ACK: u16 = 0x0105;
/// Monitored component: the downlink agent.
pub const COMPONENT_DOWNLINK: u16 = 1;

/// Errors from scenario setup or execution.
#[derive(Debug)]
pub enum SimError {
    Kernel(KernelError),
    Http(aphelion_ground::HttpError),
    InvalidConfig(String),
}

impl std::fmt::Display for SimError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SimError::Kernel(e) => write!(f, "kernel error: {e}"),
            SimError::Http(e) => write!(f, "dashboard error: {e}"),
            SimError::InvalidConfig(msg) => write!(f, "invalid scenario configuration: {msg}"),
        }
    }
}

impl std::error::Error for SimError {}

impl From<KernelError> for SimError {
    fn from(e: KernelError) -> Self {
        SimError::Kernel(e)
    }
}

impl From<aphelion_ground::HttpError> for SimError {
    fn from(e: aphelion_ground::HttpError) -> Self {
        SimError::Http(e)
    }
}

/// Ground-side counters collected over the run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GroundCounters {
    pub packets_received: u64,
    pub invalid_packets: u64,
    pub payload_errors: u64,
    pub frames_ok: u64,
    pub frame_crc_errors: u64,
    pub frame_length_errors: u64,
    pub resyncs: u64,
    pub duplicates: u64,
    pub sequence_gaps: u64,
    pub missed_numbers: u64,
}

/// Deterministic result summary: identical for identical `(config, seed)`.
#[derive(Clone, Debug, PartialEq)]
pub struct RunSummary {
    pub telemetry_generated: u64,
    pub telemetry_encode_errors: u64,
    pub queue_capacity: usize,
    pub queue_len: usize,
    pub queue_accepted: u64,
    pub queue_rejected: u64,
    pub queue_dropped_oldest: u64,
    pub queue_dequeued: u64,
    pub queue_high_watermark: usize,
    pub link: LinkStats,
    pub ground: GroundCounters,
    pub latency: SampleStats,
    pub latency_retained: usize,
    pub latency_dropped: u64,
    pub outage: Option<(Tick, Tick)>,
    pub faults: FaultSummary,
    pub persistence: PersistenceSummary,
    pub commands: CommandSummary,
}

/// Fault-management outcome of a run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FaultSummary {
    pub detected: u64,
    pub recovered: u64,
    pub degraded: u64,
    pub failed: u64,
    pub missed_heartbeat: u64,
    pub checkpoint_corrupt: u64,
}

/// Checkpointing and recovery outcome of a run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PersistenceSummary {
    pub checkpoints_written: u64,
    pub corruptions_injected: u64,
    pub recovery_attempts: u64,
    pub generations_rejected: u64,
    pub restored_generation: Option<u64>,
    pub restored_validated: bool,
    pub checkpoints_retained: usize,
}

/// Command path outcome of a run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandSummary {
    pub submitted: u64,
    pub delivered: u64,
    pub executed: u64,
    pub duplicates: u64,
    pub rejected: u64,
    /// `(outcome code, detail code)` of the last ack, when any.
    pub last_ack: Option<(u8, u32)>,
}

/// Host measurements: depend on the machine and are NOT reproducible.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HostMetrics {
    pub wall_time_ms: u64,
    pub task_body_ns: SampleStats,
    /// Host time to load and validate a checkpoint during recovery.
    pub checkpoint_recovery_ns: Option<u64>,
}

/// Everything one scenario run produced.
#[derive(Clone, Debug, PartialEq)]
pub struct RunResult {
    pub config: ScenarioConfig,
    pub kernel: KernelStats,
    pub summary: RunSummary,
    pub host: HostMetrics,
    pub dashboard_url: Option<String>,
    pub final_snapshot: String,
}

/// Options that do not affect deterministic results.
#[derive(Clone, Debug, Default)]
pub struct RunOptions {
    /// Serve the dashboard on this localhost port (0 = ephemeral).
    pub dashboard_port: Option<u16>,
    /// Pace the simulation against the wall clock for live viewing.
    pub realtime: bool,
}

/// Run a scenario with default options.
pub fn run(config: ScenarioConfig) -> Result<RunResult, SimError> {
    run_with(config, RunOptions::default())
}

/// Run a scenario.
///
/// Deterministic ordering inside one 1 ms step: kernel events, then link
/// deliveries, then downlink queue drain, then scheduled metric/heartbeat
/// telemetry and dashboard sampling.
pub fn run_with(config: ScenarioConfig, options: RunOptions) -> Result<RunResult, SimError> {
    validate(&config)?;

    let mut kernel = Kernel::new(
        config.tasks.clone(),
        KernelConfig {
            policy: config.policy,
            jitter_percent: config.jitter_percent,
            seed: config.seed,
            trace_capacity: config.trace_capacity,
        },
    )?;
    let mut link = SimulatedLink::new(LinkConfig {
        delay: config.link_delay,
        jitter: config.link_jitter,
        loss_rate: config.loss_rate,
        duplicate_rate: config.duplicate_rate,
        corruption_rate: config.corruption_rate,
        seed: config.seed ^ 0x5EED_1234_ABCD_EF01,
        max_in_flight: 8192,
    });
    if let Some((start, end)) = config.outage {
        link.schedule_outage(start, end);
    }
    let mut queue = BoundedQueue::new(config.queue_capacity, config.queue_policy);
    let mut ground = GroundStation::new(GroundConfig {
        history_capacity: 600,
        fault_capacity: 128,
        latency_capacity: config.latency_capacity,
        max_frame_payload: aphelion_comms::MAX_FRAME_PAYLOAD,
    });
    let mut seqs = SequenceCounters::default();
    let mut telemetry_generated = 0u64;
    let mut encode_errors = 0u64;
    let mut host_samples: Vec<u64> = Vec::new();

    let mut fault_manager = FaultManager::new(
        FaultConfig {
            log_capacity: 64,
            watchdog_timeout: ms_to_ticks(500),
        },
        0,
    );
    fault_manager.register_component(COMPONENT_DOWNLINK, config.downlink_heartbeat_timeout, 0);
    let checkpoint_store =
        CheckpointStore::new(MemoryStorage::new(), "ckpt-", config.checkpoint_keep);
    let mut checkpoint_generation = 0u64;
    let mut checkpoints_written = 0u64;
    let mut corruptions_injected = 0u64;
    let mut recovery_attempts = 0u64;
    let mut generations_rejected = 0u64;
    let mut restored_generation = None;
    let mut restored_validated = false;
    let mut recovery_host_ns = None;

    let mut uplink = SimulatedLink::new(LinkConfig {
        delay: config.link_delay,
        jitter: config.link_jitter,
        loss_rate: 0.0,
        duplicate_rate: 0.0,
        corruption_rate: 0.0,
        seed: config.seed ^ 0xC0DE_1234_5678_9ABC,
        max_in_flight: 256,
    });
    if let Some((start, end)) = config.outage {
        uplink.schedule_outage(start, end);
    }
    let command_key = CommandKey::development_key();
    let mut command_verifier = CommandVerifier::new(command_key.clone(), CommandConfig::default());
    let mut command_summary = CommandSummary::default();
    let mut command_request_id = 0u64;
    let mut metric_period = config.metric_period;
    let mut force_checkpoint = false;
    let mut heartbeat_now = false;
    let mut safe_mode_requested = false;
    let mut safe_mode_applied = false;

    let dashboard = match options.dashboard_port {
        Some(port) => Some(DashboardServer::start(port)?),
        None => None,
    };

    let wall_start = Instant::now();
    let host_clock = HostClock::new();
    let mut now: Tick = 0;
    while now <= config.duration {
        kernel.advance_to(now, &mut |event| {
            if let KernelEventKind::Completed {
                task,
                job,
                response,
                exec,
                missed,
            } = event.kind
            {
                let started = Instant::now();
                emit(
                    &mut queue,
                    &mut seqs,
                    APID_TASK_EVENT,
                    event.at,
                    &TaskEventPayload {
                        task_id: task.0,
                        job_sequence: job,
                        response_us: response,
                        exec_us: exec,
                        flags: if missed {
                            TaskEventPayload::FLAG_DEADLINE_MISSED
                        } else {
                            0
                        },
                    },
                    &mut telemetry_generated,
                    &mut encode_errors,
                );
                host_samples.push(started.elapsed().as_nanos() as u64);
            }
        });

        let mut delivered_in_step = false;
        link.deliver_until(now, &mut |delivered_at, frame| {
            ground.receive_bytes(delivered_at, frame);
            delivered_in_step = true;
        });

        // Downlink liveness: a delivery proves the agent is alive. During an
        // outage no frames arrive and the heartbeat expires.
        if delivered_in_step {
            let _ = fault_manager.component_heartbeat(COMPONENT_DOWNLINK, now);
        }
        fault_manager.kick_watchdog(now);
        for record in fault_manager.poll(now) {
            emit_fault(
                &mut queue,
                &mut seqs,
                now,
                &record,
                &mut telemetry_generated,
                &mut encode_errors,
            );
        }

        // The downlink agent does not consume the queue while the link is
        // down: the radio is unavailable, so packets accumulate and the
        // bounded queue applies backpressure. Any send attempted during an
        // outage is still counted by the link itself.
        if !link.is_down(now) {
            for _ in 0..config.drain_per_ms {
                if let Some(bytes) = queue.pop() {
                    link.send(now, &encode_frame(&bytes));
                }
            }
        }

        if now.is_multiple_of(metric_period) {
            let ks = kernel.stats();
            let qs = queue.stats();
            let queue_depth = queue.len().min(u16::MAX as usize) as u16;
            let queue_capacity = queue.capacity().min(u16::MAX as usize) as u16;
            emit(
                &mut queue,
                &mut seqs,
                APID_METRIC,
                now,
                &MetricPayload {
                    cpu_permille: ((ks.utilization * 1000.0).round() as u16).min(1000),
                    queue_depth,
                    queue_capacity,
                    queue_rejected: qs.rejected.min(u32::MAX as u64) as u32,
                    deadline_misses: ks.deadline_misses.min(u32::MAX as u64) as u32,
                    uptime_us: now,
                },
                &mut telemetry_generated,
                &mut encode_errors,
            );
        }

        if now.is_multiple_of(TICKS_PER_SEC) {
            emit_heartbeat(
                &mut queue,
                &mut seqs,
                now,
                &kernel,
                &mut telemetry_generated,
                &mut encode_errors,
            );
        }

        // --- command uplink and verification --------------------------
        if config.command_at == Some(now) {
            let params = if config.command_id == CMD_SET_TELEMETRY_PERIOD {
                250u32.to_be_bytes().to_vec()
            } else {
                Vec::new()
            };
            let role = Role::from_u8(config.command_role).unwrap_or(Role::Operator);
            let command = Command::new(
                config.command_id,
                command_request_id,
                role,
                command_request_id,
                now,
                now + ms_to_ticks(5_000),
                params,
            );
            command_request_id += 1;
            if let Ok(mut bytes) = command.sign(&command_key) {
                if config.command_tamper && !bytes.is_empty() {
                    let last = bytes.len() - 1;
                    bytes[last] ^= 0xFF;
                }
                if uplink.send(now, &bytes) == SendOutcome::Queued {
                    command_summary.submitted += 1;
                }
            }
        }
        uplink.deliver_until(now, &mut |_delivered_at, bytes| {
            command_summary.delivered += 1;
            let mut executor = SimCommandExecutor {
                metric_period: &mut metric_period,
                force_checkpoint: &mut force_checkpoint,
                heartbeat_now: &mut heartbeat_now,
                safe_mode_requested: &mut safe_mode_requested,
            };
            let outcome = command_verifier.submit(now, bytes, &mut executor);
            match &outcome {
                CommandOutcome::Executed { .. } => command_summary.executed += 1,
                CommandOutcome::Duplicate { .. } => command_summary.duplicates += 1,
                CommandOutcome::Rejected { .. } => command_summary.rejected += 1,
            }
            command_summary.last_ack = Some(outcome.ack_codes());
            if let CommandOutcome::Executed {
                request_id,
                command_id,
                ..
            }
            | CommandOutcome::Duplicate {
                request_id,
                command_id,
                ..
            } = &outcome
            {
                let (code, detail) = outcome.ack_codes();
                emit(
                    &mut queue,
                    &mut seqs,
                    APID_COMMAND_ACK,
                    now,
                    &CommandAckPayload {
                        request_id: *request_id,
                        command_id: *command_id,
                        outcome: code,
                        detail,
                    },
                    &mut telemetry_generated,
                    &mut encode_errors,
                );
            }
        });
        if safe_mode_requested && !safe_mode_applied {
            safe_mode_applied = true;
            let _ = kernel.cancel(TaskId(4));
        }
        if heartbeat_now {
            heartbeat_now = false;
            emit_heartbeat(
                &mut queue,
                &mut seqs,
                now,
                &kernel,
                &mut telemetry_generated,
                &mut encode_errors,
            );
        }

        // --- checkpointing and recovery --------------------------------
        // Order is contractual: recovery first (so it sees the state left by
        // the previous interval), then a periodic save, then any scheduled
        // corruption of the newest generation.
        if config.checkpoint_recover_at == Some(now) {
            let started = Instant::now();
            match checkpoint_store.load_latest() {
                Ok(outcome) => {
                    recovery_attempts += 1;
                    generations_rejected += outcome.rejected.len() as u64;
                    restored_generation = outcome.checkpoint.as_ref().map(|c| c.generation);
                    if let Some(cp) = &outcome.checkpoint
                        && let Ok(state) = PlatformState::decode(&cp.payload)
                    {
                        // Merge monotonically: never regress a sequence number
                        // below one already transmitted.
                        seqs.restore_max(state.telemetry_sequences);
                        restored_validated = true;
                    }
                    let elapsed = started.elapsed().as_nanos() as u64;
                    recovery_host_ns = Some(elapsed);
                    if let Some(record) =
                        fault_manager.record_checkpoint_recovery(now, &outcome, elapsed / 1_000)
                    {
                        emit_fault(
                            &mut queue,
                            &mut seqs,
                            now,
                            &record,
                            &mut telemetry_generated,
                            &mut encode_errors,
                        );
                    }
                }
                Err(_) => {
                    let record = fault_manager.record_with_policy(
                        FaultClass::StorageFailure,
                        now,
                        RecoveryOutcome::Failed,
                        0,
                        "checkpoint recovery load failed".to_string(),
                    );
                    emit_fault(
                        &mut queue,
                        &mut seqs,
                        now,
                        &record,
                        &mut telemetry_generated,
                        &mut encode_errors,
                    );
                }
            }
        }

        if (config.checkpoint_period > 0 && now.is_multiple_of(config.checkpoint_period))
            || force_checkpoint
        {
            force_checkpoint = false;
            let ks = kernel.stats();
            let state = PlatformState {
                mission_time: now,
                telemetry_sequences: seqs.snapshot(),
                kernel_jobs_released: ks.jobs_released,
                kernel_jobs_completed: ks.jobs_completed,
                deadline_misses: ks.deadline_misses,
                faults_detected: fault_manager.counters().detected,
            };
            let checkpoint = Checkpoint::new(checkpoint_generation, now, state.encode());
            match checkpoint_store.save(&checkpoint) {
                Ok(()) => {
                    checkpoints_written += 1;
                    checkpoint_generation += 1;
                }
                Err(_) => {
                    let record = fault_manager.record_with_policy(
                        FaultClass::StorageFailure,
                        now,
                        RecoveryOutcome::Degraded,
                        0,
                        "checkpoint save failed".to_string(),
                    );
                    emit_fault(
                        &mut queue,
                        &mut seqs,
                        now,
                        &record,
                        &mut telemetry_generated,
                        &mut encode_errors,
                    );
                }
            }
        }

        if config.checkpoint_corrupt_at == Some(now)
            && let Ok(generations) = checkpoint_store.generations()
            && let Some(newest) = generations.last().copied()
            && checkpoint_store
                .inject_corruption(newest, |bytes| {
                    if !bytes.is_empty() {
                        let pos = bytes.len() / 2;
                        bytes[pos] ^= 0xFF;
                    }
                })
                .unwrap_or(false)
        {
            corruptions_injected += 1;
        }

        if now.is_multiple_of(config.history_period) {
            ground.record_history(now);
            if let Some(server) = &dashboard {
                server.set_state(ground.snapshot(now).to_json_string());
            }
        }

        if options.realtime {
            pace(wall_start, now);
        }
        now += TICKS_PER_MS;
    }

    // Bounded tail: deliver messages still in flight, drain nothing new.
    let tail_end = now + config.link_delay + config.link_jitter + TICKS_PER_MS;
    while now <= tail_end {
        link.deliver_until(now, &mut |delivered_at, frame| {
            ground.receive_bytes(delivered_at, frame);
        });
        now += TICKS_PER_MS;
    }

    let wall_time_ms = host_clock.now() / 1_000;
    let kernel_stats = kernel.stats();
    let qs = queue.stats();
    let frame_stats = ground.frame_stats();
    let summary = RunSummary {
        telemetry_generated,
        telemetry_encode_errors: encode_errors,
        queue_capacity: queue.capacity(),
        queue_len: queue.len(),
        queue_accepted: qs.accepted,
        queue_rejected: qs.rejected,
        queue_dropped_oldest: qs.dropped_oldest,
        queue_dequeued: qs.dequeued,
        queue_high_watermark: qs.high_watermark,
        link: *link.stats(),
        ground: GroundCounters {
            packets_received: ground.packets_received(),
            invalid_packets: ground.invalid_packets(),
            payload_errors: ground.payload_errors(),
            frames_ok: frame_stats.frames_ok,
            frame_crc_errors: frame_stats.crc_errors,
            frame_length_errors: frame_stats.length_errors,
            resyncs: frame_stats.resyncs,
            duplicates: ground.duplicates(),
            sequence_gaps: ground.sequence_gaps(),
            missed_numbers: ground.missed_numbers(),
        },
        latency: ground.latency_stats(),
        latency_retained: ground.latency_retained(),
        latency_dropped: ground.latency_dropped(),
        outage: config.outage,
        faults: FaultSummary {
            detected: fault_manager.counters().detected,
            recovered: fault_manager.counters().recovered,
            degraded: fault_manager.counters().degraded,
            failed: fault_manager.counters().failed,
            missed_heartbeat: fault_manager.count_for(FaultClass::MissedHeartbeat),
            checkpoint_corrupt: fault_manager.count_for(FaultClass::CheckpointCorrupt),
        },
        persistence: PersistenceSummary {
            checkpoints_written,
            corruptions_injected,
            recovery_attempts,
            generations_rejected,
            restored_generation,
            restored_validated,
            checkpoints_retained: checkpoint_store.generations().map(|g| g.len()).unwrap_or(0),
        },
        commands: command_summary,
    };
    let final_snapshot = ground.snapshot(config.duration).to_json_string();
    let dashboard_url = dashboard.as_ref().map(|d| d.url());

    Ok(RunResult {
        config,
        kernel: kernel_stats,
        summary,
        host: HostMetrics {
            wall_time_ms,
            task_body_ns: SampleStats::from_samples(&host_samples),
            checkpoint_recovery_ns: recovery_host_ns,
        },
        dashboard_url,
        final_snapshot,
    })
}

fn validate(config: &ScenarioConfig) -> Result<(), SimError> {
    let bad = |msg: &str| Err(SimError::InvalidConfig(msg.to_string()));
    if config.duration == 0 {
        return bad("duration must be positive");
    }
    if config.metric_period == 0 || config.history_period == 0 {
        return bad("metric and history periods must be positive");
    }
    if config.queue_capacity == 0 {
        return bad("queue capacity must be positive");
    }
    if config.drain_per_ms == 0 {
        return bad("drain rate must be positive");
    }
    for (name, rate) in [
        ("loss_rate", config.loss_rate),
        ("duplicate_rate", config.duplicate_rate),
        ("corruption_rate", config.corruption_rate),
    ] {
        if !(0.0..=1.0).contains(&rate) {
            return bad(&format!("{name} must be within [0, 1]"));
        }
    }
    if let Some((start, end)) = config.outage
        && start >= end
    {
        return bad("outage window must have positive duration");
    }
    Ok(())
}

/// Sleep until mission time `mission` has elapsed on the wall clock.
fn pace(start: Instant, mission: Tick) {
    let target = start + Duration::from_micros(mission);
    if let Some(remaining) = target.checked_duration_since(Instant::now()) {
        std::thread::sleep(remaining);
    }
}

/// Per-stream telemetry sequence counters.
#[derive(Clone, Debug, Default)]
pub struct SequenceCounters {
    task_event: u32,
    metric: u32,
    heartbeat: u32,
    fault: u32,
    command_ack: u32,
}

impl SequenceCounters {
    /// Stream order used by [`Self::snapshot`] and [`Self::restore_max`].
    pub const ORDER: [PacketKind; 5] = [
        PacketKind::TaskEvent,
        PacketKind::Metric,
        PacketKind::Heartbeat,
        PacketKind::FaultEvent,
        PacketKind::CommandAck,
    ];

    pub fn next(&mut self, kind: PacketKind) -> u32 {
        let slot = match kind {
            PacketKind::TaskEvent => &mut self.task_event,
            PacketKind::Metric => &mut self.metric,
            PacketKind::Heartbeat => &mut self.heartbeat,
            PacketKind::FaultEvent => &mut self.fault,
            PacketKind::CommandAck => &mut self.command_ack,
        };
        let value = *slot;
        *slot = slot.wrapping_add(1);
        value
    }

    /// Current counters in [`Self::ORDER`].
    pub fn snapshot(&self) -> [u32; 5] {
        [
            self.task_event,
            self.metric,
            self.heartbeat,
            self.fault,
            self.command_ack,
        ]
    }

    /// Merge restored counters monotonically: a restored value never moves a
    /// stream backwards below what was already transmitted.
    pub fn restore_max(&mut self, values: [u32; 5]) {
        let slots = [
            &mut self.task_event,
            &mut self.metric,
            &mut self.heartbeat,
            &mut self.fault,
            &mut self.command_ack,
        ];
        for (slot, value) in slots.into_iter().zip(values) {
            *slot = (*slot).max(value);
        }
    }
}

/// Emit a fault-manager record as fault-event telemetry.
fn emit_fault(
    queue: &mut BoundedQueue<Vec<u8>>,
    seqs: &mut SequenceCounters,
    at: Tick,
    record: &FaultRecord,
    generated: &mut u64,
    encode_errors: &mut u64,
) {
    emit(
        queue,
        seqs,
        APID_FAULT,
        at,
        &FaultEventPayload {
            class: record.class.as_u8(),
            detected_at: record.detected_at,
            recovery_us: record.recovery_us,
            outcome: record.outcome.as_u8(),
        },
        generated,
        encode_errors,
    );
}

/// Emit a heartbeat carrying current kernel counters.
fn emit_heartbeat(
    queue: &mut BoundedQueue<Vec<u8>>,
    seqs: &mut SequenceCounters,
    at: Tick,
    kernel: &Kernel,
    generated: &mut u64,
    encode_errors: &mut u64,
) {
    let ks = kernel.stats();
    emit(
        queue,
        seqs,
        APID_HEARTBEAT,
        at,
        &HeartbeatPayload {
            uptime_us: at,
            tasks: ks.tasks.len() as u16,
            kernel_misses: ks.deadline_misses.min(u32::MAX as u64) as u32,
        },
        generated,
        encode_errors,
    );
}

/// Executor for commands received over the uplink in the simulator.
struct SimCommandExecutor<'a> {
    metric_period: &'a mut Tick,
    force_checkpoint: &'a mut bool,
    heartbeat_now: &'a mut bool,
    safe_mode_requested: &'a mut bool,
}

impl CommandExecutor for SimCommandExecutor<'_> {
    fn execute(&mut self, command: &Command) -> Result<String, String> {
        match command.command_id {
            CMD_TRIGGER_CHECKPOINT => {
                *self.force_checkpoint = true;
                Ok("checkpoint requested".to_string())
            }
            CMD_REQUEST_HEARTBEAT => {
                *self.heartbeat_now = true;
                Ok("heartbeat requested".to_string())
            }
            CMD_SET_TELEMETRY_PERIOD => {
                let mut r = aphelion_telemetry::Reader::new(&command.params);
                let period_ms = r.u32().map_err(|e| e.to_string())?;
                *self.metric_period = ms_to_ticks(period_ms as u64);
                Ok(format!("housekeeping period set to {period_ms} ms"))
            }
            CMD_ENTER_SAFE_MODE => {
                *self.safe_mode_requested = true;
                Ok("safe mode requested".to_string())
            }
            other => Err(format!("no executor for command {other}")),
        }
    }
}

/// Encode a typed payload and push it into the bounded telemetry queue.
///
/// Encoding errors are counted, never panicked on. Queue overflow is handled
/// by the queue's configured policy and reflected in its counters.
fn emit<P: TelemetryPayload>(
    queue: &mut BoundedQueue<Vec<u8>>,
    seqs: &mut SequenceCounters,
    apid: u16,
    at: Tick,
    payload: &P,
    generated: &mut u64,
    encode_errors: &mut u64,
) {
    let sequence = seqs.next(P::KIND);
    let packet = match Packet::new(apid, sequence, at, payload) {
        Ok(p) => p,
        Err(_) => {
            *encode_errors += 1;
            return;
        }
    };
    let bytes = match packet.encode() {
        Ok(b) => b,
        Err(_) => {
            *encode_errors += 1;
            return;
        }
    };
    *generated += 1;
    let _ = queue.push(bytes);
}
