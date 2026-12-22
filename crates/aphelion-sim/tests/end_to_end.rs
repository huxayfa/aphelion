//! End-to-end tests for the complete onboard-to-ground path.
//!
//! These exercise real code through kernel -> telemetry -> queue -> link ->
//! ground, including the controlled failure scenario (link outage causing
//! queue saturation), corruption rejection, deterministic replay, and
//! bounded-resource behavior.

use aphelion_core::queue::OverflowPolicy;
use aphelion_core::time::ms_to_ticks;
use aphelion_kernel::Policy;
use aphelion_sim::config::{ScenarioConfig, overload_tasks};
use aphelion_sim::scenario::run;
use aphelion_sim::summary::deterministic_json;

/// Baseline: reliable link, no outage, generous queue.
fn clean_config() -> ScenarioConfig {
    ScenarioConfig {
        duration: ms_to_ticks(3_000),
        loss_rate: 0.0,
        duplicate_rate: 0.0,
        corruption_rate: 0.0,
        outage: None,
        queue_capacity: 1024,
        drain_per_ms: 64,
        seed: 1,
        ..ScenarioConfig::default()
    }
}

#[test]
fn clean_run_is_lossless_and_consistent() {
    let r = run(clean_config()).expect("run");
    let s = &r.summary;

    assert_eq!(s.link.lost, 0);
    assert_eq!(s.link.duplicated, 0);
    assert_eq!(s.link.corrupted, 0);
    assert_eq!(s.link.dropped_link_down, 0);
    assert_eq!(s.queue_rejected, 0);
    assert_eq!(s.ground.frame_crc_errors, 0);
    assert_eq!(s.ground.duplicates, 0);
    assert_eq!(s.ground.sequence_gaps, 0);
    assert_eq!(s.ground.missed_numbers, 0);

    // No fault: every sent frame is delivered by the tail and every packet is valid.
    assert_eq!(s.link.delivered, s.link.sent);
    assert_eq!(s.ground.packets_received, s.link.delivered);

    // Kernel invariants survive the whole pipeline.
    assert_eq!(r.kernel.busy + r.kernel.idle, r.kernel.horizon);
    assert_eq!(r.kernel.deadline_misses, 0);
}

#[test]
fn outage_saturates_queue_and_latency_spikes() {
    let config = ScenarioConfig {
        duration: ms_to_ticks(8_000),
        loss_rate: 0.0,
        duplicate_rate: 0.0,
        corruption_rate: 0.0,
        outage: Some((ms_to_ticks(3_000), ms_to_ticks(5_000))),
        queue_capacity: 16,
        drain_per_ms: 1,
        seed: 5,
        ..ScenarioConfig::default()
    };
    let r = run(config).expect("run");
    let s = &r.summary;

    // The outage is real: the queue filled to capacity and the producer was
    // pushed back, no packet vanished silently.
    assert!(s.queue_rejected > 0, "expected backpressure: {s:?}");
    assert_eq!(s.queue_high_watermark, 16);
    assert_eq!(
        s.queue_accepted,
        s.queue_dequeued + s.queue_dropped_oldest + s.queue_len as u64
    );

    // Loss is visible at the ground as sequence gaps.
    assert!(s.ground.sequence_gaps > 0, "expected gaps: {s:?}");
    assert!(
        s.ground.missed_numbers > 0,
        "expected missed sequence numbers: {s:?}"
    );

    // Packets spent ~2 s in the queue during the outage, versus 5 ms of
    // propagation delay in normal operation.
    assert!(
        s.latency.max >= ms_to_ticks(1_500),
        "expected multi-second queue residence, got {} µs",
        s.latency.max
    );
    assert!(
        s.latency.p50 <= ms_to_ticks(20),
        "p50 should stay near propagation delay"
    );

    // The downlink pauses during an outage, so no send is attempted while down.
    assert_eq!(s.link.dropped_link_down, 0);
    // Delivery resumed after the outage: most of what was queued eventually arrived.
    assert!(s.ground.packets_received > 100, "{s:?}");
    // Total latency samples equal total received packets (window not exhausted).
    assert_eq!(
        s.latency.count as u64 + s.latency_dropped,
        s.ground.packets_received
    );
}

#[test]
fn corruption_is_rejected_by_the_frame_crc() {
    let config = ScenarioConfig {
        duration: ms_to_ticks(2_000),
        loss_rate: 0.0,
        duplicate_rate: 0.0,
        corruption_rate: 1.0,
        outage: None,
        ..ScenarioConfig::default()
    };
    let r = run(config).expect("run");
    let s = &r.summary;
    assert!(s.link.corrupted > 0);
    assert_eq!(
        s.ground.packets_received, 0,
        "every corrupted frame must be rejected"
    );
    assert!(s.ground.frame_crc_errors > 0);
    assert!(
        s.ground.invalid_packets == 0,
        "rejection happens before packet decoding"
    );
}

#[test]
fn same_seed_replays_identically_different_seed_diverges() {
    let config = ScenarioConfig {
        duration: ms_to_ticks(3_000),
        loss_rate: 0.1,
        duplicate_rate: 0.05,
        corruption_rate: 0.02,
        seed: 7,
        ..ScenarioConfig::default()
    };
    let a = run(config.clone()).expect("run a");
    let b = run(config.clone()).expect("run b");
    assert_eq!(
        deterministic_json(&a).to_json_string(),
        deterministic_json(&b).to_json_string(),
        "same config and seed must replay identically"
    );

    let mut other = config;
    other.seed = 8;
    let c = run(other).expect("run c");
    assert_ne!(
        deterministic_json(&a).to_json_string(),
        deterministic_json(&c).to_json_string(),
        "a different seed must produce a different run"
    );
}

#[test]
fn drop_oldest_policy_never_rejects() {
    let config = ScenarioConfig {
        duration: ms_to_ticks(6_000),
        loss_rate: 0.0,
        duplicate_rate: 0.0,
        corruption_rate: 0.0,
        outage: Some((ms_to_ticks(2_000), ms_to_ticks(5_000))),
        queue_capacity: 8,
        queue_policy: OverflowPolicy::DropOldest,
        drain_per_ms: 1,
        seed: 3,
        ..ScenarioConfig::default()
    };
    let r = run(config).expect("run");
    let s = &r.summary;
    assert_eq!(s.queue_rejected, 0);
    assert!(s.queue_dropped_oldest > 0);
    assert_eq!(
        s.queue_accepted,
        s.queue_dequeued + s.queue_dropped_oldest + s.queue_len as u64
    );
}

#[test]
fn stress_run_stays_bounded() {
    let config = ScenarioConfig {
        duration: ms_to_ticks(20_000),
        jitter_percent: 40,
        tasks: overload_tasks(),
        queue_capacity: 4,
        drain_per_ms: 1,
        outage: Some((ms_to_ticks(1_000), ms_to_ticks(19_000))),
        loss_rate: 0.05,
        duplicate_rate: 0.05,
        corruption_rate: 0.05,
        seed: 11,
        ..ScenarioConfig::default()
    };
    let r = run(config).expect("run");
    let s = &r.summary;

    assert!(s.queue_high_watermark <= 4);
    assert!(s.queue_rejected > 0);
    assert_eq!(
        s.link.sent,
        s.link.queued + s.link.lost + s.link.dropped_link_down + s.link.dropped_capacity
    );
    assert!(s.ground.packets_received <= s.link.delivered);
    assert!(s.ground.frame_crc_errors <= s.link.delivered);
    assert_eq!(r.kernel.busy + r.kernel.idle, r.kernel.horizon);
}

#[test]
fn checkpoint_corruption_is_detected_and_recovered() {
    let config = ScenarioConfig {
        duration: ms_to_ticks(8_000),
        outage: None,
        checkpoint_period: ms_to_ticks(500),
        checkpoint_corrupt_at: Some(ms_to_ticks(7_000)),
        checkpoint_recover_at: Some(ms_to_ticks(7_500)),
        seed: 2,
        ..ScenarioConfig::default()
    };
    let r = run(config).expect("run");
    let p = &r.summary.persistence;
    assert_eq!(p.corruptions_injected, 1);
    assert_eq!(p.recovery_attempts, 1);
    assert_eq!(p.generations_rejected, 1);
    // Checkpoints are saved every 500 ms from t=0: generation 14 is written at
    // 7000 ms and corrupted; recovery at 7500 ms falls back to generation 13.
    assert_eq!(p.restored_generation, Some(13));
    assert!(p.restored_validated, "restored payload must decode");
    assert_eq!(p.checkpoints_retained, 3);

    let f = &r.summary.faults;
    assert_eq!(f.checkpoint_corrupt, 1);
    assert_eq!(f.recovered, 1);
    assert!(r.host.checkpoint_recovery_ns.is_some());
}

#[test]
fn clean_checkpointing_raises_no_faults() {
    let config = ScenarioConfig {
        duration: ms_to_ticks(3_000),
        outage: None,
        loss_rate: 0.0,
        duplicate_rate: 0.0,
        corruption_rate: 0.0,
        checkpoint_corrupt_at: None,
        checkpoint_recover_at: None,
        ..ScenarioConfig::default()
    };
    let r = run(config).expect("run");
    assert!(r.summary.persistence.checkpoints_written > 0);
    assert_eq!(r.summary.faults.detected, 0);
    assert_eq!(r.summary.persistence.corruptions_injected, 0);
}

#[test]
fn link_outage_expires_downlink_heartbeat() {
    let config = ScenarioConfig {
        duration: ms_to_ticks(6_000),
        outage: Some((ms_to_ticks(3_000), ms_to_ticks(5_000))),
        loss_rate: 0.0,
        duplicate_rate: 0.0,
        corruption_rate: 0.0,
        checkpoint_corrupt_at: None,
        checkpoint_recover_at: None,
        ..ScenarioConfig::default()
    };
    let r = run(config).expect("run");
    // Exactly one latching expiry during the outage; a delivery re-arms it.
    assert_eq!(r.summary.faults.missed_heartbeat, 1);
    assert!(r.summary.faults.degraded >= 1);
}

#[test]
fn authenticated_command_executes() {
    let config = ScenarioConfig {
        duration: ms_to_ticks(9_000),
        command_at: Some(ms_to_ticks(8_500)),
        ..ScenarioConfig::default()
    };
    let r = run(config).expect("run");
    let c = &r.summary.commands;
    assert_eq!(c.submitted, 1);
    assert_eq!(c.delivered, 1);
    assert_eq!(c.executed, 1);
    assert_eq!(c.rejected, 0);
    assert_eq!(c.last_ack, Some((1, 0)));
}

#[test]
fn tampered_command_is_rejected() {
    let config = ScenarioConfig {
        duration: ms_to_ticks(9_000),
        command_at: Some(ms_to_ticks(8_500)),
        command_tamper: true,
        ..ScenarioConfig::default()
    };
    let r = run(config).expect("run");
    let c = &r.summary.commands;
    assert_eq!(c.delivered, 1);
    assert_eq!(c.executed, 0);
    assert_eq!(c.rejected, 1);
    // outcome 3 = rejected, detail 7 = bad tag
    assert_eq!(c.last_ack, Some((3, 7)));
}

#[test]
fn unauthorized_command_is_rejected() {
    // Safe mode requires Admin; an Operator signed command must not execute.
    let config = ScenarioConfig {
        duration: ms_to_ticks(9_000),
        command_at: Some(ms_to_ticks(8_500)),
        command_id: aphelion_command::CMD_ENTER_SAFE_MODE,
        command_role: 1,
        ..ScenarioConfig::default()
    };
    let r = run(config).expect("run");
    let c = &r.summary.commands;
    assert_eq!(c.executed, 0);
    assert_eq!(c.rejected, 1);
    // outcome 3 = rejected, detail 14 = unauthorized
    assert_eq!(c.last_ack, Some((3, 14)));
}

#[test]
fn admin_safe_mode_command_cancels_payload_task() {
    let config = ScenarioConfig {
        duration: ms_to_ticks(9_000),
        command_at: Some(ms_to_ticks(8_500)),
        command_id: aphelion_command::CMD_ENTER_SAFE_MODE,
        command_role: 3,
        ..ScenarioConfig::default()
    };
    let r = run(config).expect("run");
    assert_eq!(r.summary.commands.executed, 1);
    let payload = r
        .kernel
        .tasks
        .iter()
        .find(|t| t.id == aphelion_kernel::TaskId(4))
        .expect("payload task");
    assert_eq!(payload.state, aphelion_kernel::TaskState::Cancelled);
}

#[test]
fn edf_never_worse_than_rms_on_implicit_deadlines() {
    let base = ScenarioConfig {
        duration: ms_to_ticks(5_000),
        jitter_percent: 60,
        tasks: overload_tasks(),
        seed: 21,
        ..ScenarioConfig::default()
    };
    let rms = run(ScenarioConfig {
        policy: Policy::RateMonotonic,
        ..base.clone()
    })
    .expect("rms");
    let edf = run(ScenarioConfig {
        policy: Policy::EarliestDeadlineFirst,
        ..base
    })
    .expect("edf");
    assert!(
        rms.kernel.deadline_misses >= edf.kernel.deadline_misses,
        "EDF is optimal for implicit deadlines: rms={} edf={}",
        rms.kernel.deadline_misses,
        edf.kernel.deadline_misses
    );
    assert!(
        rms.kernel.deadline_misses > 0,
        "overload should cause misses under RMS"
    );
}
