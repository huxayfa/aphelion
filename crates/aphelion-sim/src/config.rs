//! Scenario configuration and task sets.

use aphelion_core::queue::OverflowPolicy;
use aphelion_core::time::{Tick, ms_to_ticks};
use aphelion_kernel::{Policy, TaskSpec};

/// One fully specified simulation scenario.
#[derive(Clone, Debug, PartialEq)]
pub struct ScenarioConfig {
    /// Simulated mission duration (inclusive horizon).
    pub duration: Tick,
    /// Scheduling policy.
    pub policy: Policy,
    /// Seed for link randomness and execution-time variability.
    pub seed: u64,
    /// Execution-time variability in percent of WCET.
    pub jitter_percent: u8,
    /// Base one-way link delay.
    pub link_delay: Tick,
    /// Additional uniform link delay.
    pub link_jitter: Tick,
    /// Frame loss probability.
    pub loss_rate: f64,
    /// Frame duplication probability.
    pub duplicate_rate: f64,
    /// Frame corruption probability.
    pub corruption_rate: f64,
    /// Scheduled outage `[start, end)` in mission time.
    pub outage: Option<(Tick, Tick)>,
    /// Telemetry queue capacity.
    pub queue_capacity: usize,
    /// Telemetry queue overflow policy.
    pub queue_policy: OverflowPolicy,
    /// Packets drained to the link per simulated millisecond.
    pub drain_per_ms: usize,
    /// Housekeeping telemetry period.
    pub metric_period: Tick,
    /// Dashboard history / snapshot period.
    pub history_period: Tick,
    /// Scheduling trace capacity.
    pub trace_capacity: usize,
    /// Ground latency sample window capacity.
    pub latency_capacity: usize,
    /// Checkpoint interval (0 disables checkpointing).
    pub checkpoint_period: Tick,
    /// Checkpoint generations retained.
    pub checkpoint_keep: usize,
    /// Inject corruption into the newest checkpoint at this mission time.
    pub checkpoint_corrupt_at: Option<Tick>,
    /// Attempt recovery from checkpoint at this mission time.
    pub checkpoint_recover_at: Option<Tick>,
    /// Downlink component heartbeat timeout.
    pub downlink_heartbeat_timeout: Tick,
    /// Uplink a command at this mission time (None disables).
    pub command_at: Option<Tick>,
    /// Command id to send.
    pub command_id: u16,
    /// Role used to sign the command (1 operator, 2 engineer, 3 admin).
    pub command_role: u8,
    /// Corrupt one byte of the command after signing (negative test).
    pub command_tamper: bool,
    /// Task set.
    pub tasks: Vec<TaskSpec>,
}

impl Default for ScenarioConfig {
    fn default() -> Self {
        Self {
            duration: ms_to_ticks(10_000),
            policy: Policy::RateMonotonic,
            seed: 42,
            jitter_percent: 0,
            link_delay: ms_to_ticks(5),
            link_jitter: 0,
            loss_rate: 0.02,
            duplicate_rate: 0.01,
            corruption_rate: 0.005,
            outage: Some((ms_to_ticks(4_000), ms_to_ticks(6_000))),
            queue_capacity: 32,
            queue_policy: OverflowPolicy::RejectNewest,
            drain_per_ms: 2,
            metric_period: ms_to_ticks(100),
            history_period: ms_to_ticks(100),
            trace_capacity: 4096,
            latency_capacity: 200_000,
            checkpoint_period: ms_to_ticks(500),
            checkpoint_keep: 3,
            checkpoint_corrupt_at: Some(ms_to_ticks(7_000)),
            checkpoint_recover_at: Some(ms_to_ticks(7_500)),
            downlink_heartbeat_timeout: ms_to_ticks(500),
            command_at: Some(ms_to_ticks(8_250)),
            command_id: aphelion_command::CMD_TRIGGER_CHECKPOINT,
            command_role: 2,
            command_tamper: false,
            tasks: default_tasks(),
        }
    }
}

/// Representative onboard task set.
///
/// Utilization: 3/20 + 2/50 + 5/100 + 40/200 = 0.15 + 0.04 + 0.05 + 0.20 = 0.44.
pub fn default_tasks() -> Vec<TaskSpec> {
    vec![
        TaskSpec::periodic(1, "adcs-control", 20, 20, 3, 3),
        TaskSpec::periodic(2, "telemetry-beacon", 50, 50, 2, 2),
        TaskSpec::periodic(3, "payload-hk", 100, 100, 5, 1),
        TaskSpec::periodic(4, "image-proc", 200, 200, 40, 0),
    ]
}

/// Heavy task set for deadline-pressure experiments.
///
/// Utilization: 4/10 + 9/16 + 1/100 + 2/200 = 0.4 + 0.5625 + 0.01 + 0.01 = 0.9825.
///
/// This set is deliberately chosen so that response-time analysis under Rate
/// Monotonic scheduling fails for `telemetry-beacon`
/// (`R = 9 + ceil(R/10)*4 = 17 > 16`) while the EDF utilization test passes
/// (`U <= 1`, implicit deadlines): a case where the policy choice is visible.
pub fn overload_tasks() -> Vec<TaskSpec> {
    vec![
        TaskSpec::periodic(1, "adcs-control", 10, 10, 4, 3),
        TaskSpec::periodic(2, "telemetry-beacon", 16, 16, 9, 2),
        TaskSpec::periodic(3, "payload-hk", 100, 100, 1, 1),
        TaskSpec::periodic(4, "image-proc", 200, 200, 2, 0),
    ]
}
