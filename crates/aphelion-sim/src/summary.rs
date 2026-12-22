//! Machine-readable summaries and the human report.

use crate::scenario::RunResult;
use aphelion_core::json::Json;
use aphelion_core::stats::SampleStats;
use aphelion_core::time::format_mission_time;

fn policy_name(p: aphelion_kernel::Policy) -> &'static str {
    p.as_str()
}

fn queue_policy_name(p: aphelion_core::queue::OverflowPolicy) -> &'static str {
    match p {
        aphelion_core::queue::OverflowPolicy::RejectNewest => "reject-newest",
        aphelion_core::queue::OverflowPolicy::DropOldest => "drop-oldest",
    }
}

fn stats_json(s: &SampleStats) -> Json {
    Json::object([
        ("count", Json::from(s.count)),
        ("min", Json::from(s.min)),
        ("p50", Json::from(s.p50)),
        ("p95", Json::from(s.p95)),
        ("p99", Json::from(s.p99)),
        ("max", Json::from(s.max)),
        ("mean", Json::from(s.mean)),
    ])
}

/// The reproducible part of a run: identical for identical `(config, seed)`
/// on every machine.
pub fn deterministic_json(result: &RunResult) -> Json {
    let c = &result.config;
    let s = &result.summary;
    let k = &result.kernel;

    let tasks: Vec<Json> = k
        .tasks
        .iter()
        .map(|t| {
            Json::object([
                ("id", Json::from(t.id.0)),
                ("name", Json::from(t.name.as_str())),
                ("period_us", Json::from(t.period)),
                ("deadline_us", Json::from(t.deadline)),
                ("wcet_us", Json::from(t.wcet)),
                ("priority", Json::from(t.priority)),
                ("utilization", Json::from(t.utilization)),
                ("jobs_released", Json::from(t.jobs_released)),
                ("jobs_completed", Json::from(t.jobs_completed)),
                ("jobs_missed", Json::from(t.jobs_missed)),
                ("jobs_overrun", Json::from(t.jobs_overrun)),
                ("preemptions", Json::from(t.preemptions)),
                ("total_exec_us", Json::from(t.total_exec)),
                ("max_response_us", Json::from(t.max_response)),
                ("mean_response_us", Json::from(t.mean_response)),
            ])
        })
        .collect();

    let link = &s.link;
    Json::object([
        (
            "scenario",
            Json::object([
                ("policy", Json::from(policy_name(c.policy))),
                ("duration_us", Json::from(c.duration)),
                ("seed", Json::from(c.seed)),
                ("jitter_percent", Json::from(c.jitter_percent)),
                ("link_delay_us", Json::from(c.link_delay)),
                ("link_jitter_us", Json::from(c.link_jitter)),
                ("loss_rate", Json::from(c.loss_rate)),
                ("duplicate_rate", Json::from(c.duplicate_rate)),
                ("corruption_rate", Json::from(c.corruption_rate)),
                (
                    "outage",
                    match c.outage {
                        None => Json::Null,
                        Some((start, end)) => Json::Array(vec![Json::from(start), Json::from(end)]),
                    },
                ),
                ("queue_capacity", Json::from(c.queue_capacity)),
                (
                    "queue_policy",
                    Json::from(queue_policy_name(c.queue_policy)),
                ),
                ("drain_per_ms", Json::from(c.drain_per_ms)),
                (
                    "command_at",
                    c.command_at.map(Json::from).unwrap_or(Json::Null),
                ),
                ("command_id", Json::from(c.command_id)),
                ("command_role", Json::from(c.command_role)),
                ("command_tamper", Json::from(c.command_tamper)),
                (
                    "tasks",
                    Json::Array(
                        c.tasks
                            .iter()
                            .map(|t| {
                                Json::object([
                                    ("id", Json::from(t.id.0)),
                                    ("name", Json::from(t.name.as_str())),
                                    ("period_us", Json::from(t.period)),
                                    ("deadline_us", Json::from(t.deadline)),
                                    ("wcet_us", Json::from(t.wcet)),
                                    ("priority", Json::from(t.priority)),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ]),
        ),
        (
            "kernel",
            Json::object([
                ("horizon_us", Json::from(k.horizon)),
                ("busy_us", Json::from(k.busy)),
                ("idle_us", Json::from(k.idle)),
                ("utilization", Json::from(k.utilization)),
                ("context_switches", Json::from(k.context_switches)),
                ("preemptions", Json::from(k.preemptions)),
                ("jobs_released", Json::from(k.jobs_released)),
                ("jobs_completed", Json::from(k.jobs_completed)),
                ("deadline_misses", Json::from(k.deadline_misses)),
                ("jobs_overrun", Json::from(k.jobs_overrun)),
                ("trace_segments", Json::from(k.trace_segments)),
                ("trace_dropped", Json::from(k.trace_dropped)),
                ("tasks", Json::Array(tasks)),
            ]),
        ),
        (
            "telemetry",
            Json::object([
                ("generated", Json::from(s.telemetry_generated)),
                ("encode_errors", Json::from(s.telemetry_encode_errors)),
                ("queue_capacity", Json::from(s.queue_capacity)),
                ("queue_len", Json::from(s.queue_len)),
                ("queue_accepted", Json::from(s.queue_accepted)),
                ("queue_rejected", Json::from(s.queue_rejected)),
                ("queue_dropped_oldest", Json::from(s.queue_dropped_oldest)),
                ("queue_dequeued", Json::from(s.queue_dequeued)),
                ("queue_high_watermark", Json::from(s.queue_high_watermark)),
            ]),
        ),
        (
            "link",
            Json::object([
                ("sent", Json::from(link.sent)),
                ("queued", Json::from(link.queued)),
                ("delivered", Json::from(link.delivered)),
                ("lost", Json::from(link.lost)),
                ("duplicated", Json::from(link.duplicated)),
                ("corrupted", Json::from(link.corrupted)),
                ("dropped_link_down", Json::from(link.dropped_link_down)),
                ("dropped_capacity", Json::from(link.dropped_capacity)),
                ("bytes_sent", Json::from(link.bytes_sent)),
                ("bytes_delivered", Json::from(link.bytes_delivered)),
                ("outages", Json::from(link.outages)),
                ("max_in_flight", Json::from(link.max_in_flight)),
            ]),
        ),
        (
            "ground",
            Json::object([
                ("packets_received", Json::from(s.ground.packets_received)),
                ("invalid_packets", Json::from(s.ground.invalid_packets)),
                ("payload_errors", Json::from(s.ground.payload_errors)),
                ("frames_ok", Json::from(s.ground.frames_ok)),
                ("frame_crc_errors", Json::from(s.ground.frame_crc_errors)),
                (
                    "frame_length_errors",
                    Json::from(s.ground.frame_length_errors),
                ),
                ("resyncs", Json::from(s.ground.resyncs)),
                ("duplicates", Json::from(s.ground.duplicates)),
                ("sequence_gaps", Json::from(s.ground.sequence_gaps)),
                ("missed_numbers", Json::from(s.ground.missed_numbers)),
            ]),
        ),
        (
            "latency_us",
            Json::object([
                ("count", Json::from(s.latency.count)),
                ("min", Json::from(s.latency.min)),
                ("p50", Json::from(s.latency.p50)),
                ("p95", Json::from(s.latency.p95)),
                ("p99", Json::from(s.latency.p99)),
                ("max", Json::from(s.latency.max)),
                ("mean", Json::from(s.latency.mean)),
                ("retained", Json::from(s.latency_retained)),
                ("dropped_samples", Json::from(s.latency_dropped)),
            ]),
        ),
        (
            "faults",
            Json::object([
                ("detected", Json::from(s.faults.detected)),
                ("recovered", Json::from(s.faults.recovered)),
                ("degraded", Json::from(s.faults.degraded)),
                ("failed", Json::from(s.faults.failed)),
                ("missed_heartbeat", Json::from(s.faults.missed_heartbeat)),
                (
                    "checkpoint_corrupt",
                    Json::from(s.faults.checkpoint_corrupt),
                ),
            ]),
        ),
        (
            "persistence",
            Json::object([
                (
                    "checkpoints_written",
                    Json::from(s.persistence.checkpoints_written),
                ),
                (
                    "corruptions_injected",
                    Json::from(s.persistence.corruptions_injected),
                ),
                (
                    "recovery_attempts",
                    Json::from(s.persistence.recovery_attempts),
                ),
                (
                    "generations_rejected",
                    Json::from(s.persistence.generations_rejected),
                ),
                (
                    "restored_generation",
                    s.persistence
                        .restored_generation
                        .map(Json::from)
                        .unwrap_or(Json::Null),
                ),
                (
                    "restored_validated",
                    Json::from(s.persistence.restored_validated),
                ),
                (
                    "checkpoints_retained",
                    Json::from(s.persistence.checkpoints_retained),
                ),
            ]),
        ),
        (
            "commands",
            Json::object([
                ("submitted", Json::from(s.commands.submitted)),
                ("delivered", Json::from(s.commands.delivered)),
                ("executed", Json::from(s.commands.executed)),
                ("duplicates", Json::from(s.commands.duplicates)),
                ("rejected", Json::from(s.commands.rejected)),
                (
                    "last_ack_outcome",
                    s.commands
                        .last_ack
                        .map(|(o, _)| Json::from(o))
                        .unwrap_or(Json::Null),
                ),
                (
                    "last_ack_detail",
                    s.commands
                        .last_ack
                        .map(|(_, d)| Json::from(d))
                        .unwrap_or(Json::Null),
                ),
            ]),
        ),
    ])
}

/// Host-dependent measurements.
pub fn host_json(result: &RunResult) -> Json {
    Json::object([
        ("wall_time_ms", Json::from(result.host.wall_time_ms)),
        ("task_body_ns", stats_json(&result.host.task_body_ns)),
        (
            "checkpoint_recovery_ns",
            result
                .host
                .checkpoint_recovery_ns
                .map(Json::from)
                .unwrap_or(Json::Null),
        ),
        (
            "dashboard_url",
            result
                .dashboard_url
                .clone()
                .map(Json::from)
                .unwrap_or(Json::Null),
        ),
    ])
}

/// Complete JSON document.
pub fn full_json(result: &RunResult) -> Json {
    Json::object([
        ("deterministic", deterministic_json(result)),
        ("host", host_json(result)),
    ])
}

/// Print a compact human-readable report to stdout.
pub fn print_report(result: &RunResult) {
    let s = &result.summary;
    let k = &result.kernel;
    println!("APHELION simulation report");
    println!(
        "  scenario     {} · {} · seed {} · {} task(s)",
        policy_name(result.config.policy),
        format_mission_time(result.config.duration),
        result.config.seed,
        result.config.tasks.len()
    );
    if let Some((a, b)) = result.config.outage {
        println!(
            "  outage       {} .. {}",
            format_mission_time(a),
            format_mission_time(b)
        );
    }
    println!(
        "  kernel       released {} · completed {} · deadline misses {} · overruns {} · preemptions {}",
        k.jobs_released, k.jobs_completed, k.deadline_misses, k.jobs_overrun, k.preemptions
    );
    println!(
        "  cpu model    busy {} · idle {} · utilization {:.1}%",
        format_mission_time(k.busy),
        format_mission_time(k.idle),
        k.utilization * 100.0
    );
    println!(
        "  telemetry    generated {} · queued {} · rejected {} · queue {}/{} (hw {})",
        s.telemetry_generated,
        s.queue_accepted,
        s.queue_rejected,
        s.queue_len,
        s.queue_capacity,
        s.queue_high_watermark
    );
    println!(
        "  link         sent {} · delivered {} · lost {} · dup {} · corrupt {} · link-down {}",
        s.link.sent,
        s.link.delivered,
        s.link.lost,
        s.link.duplicated,
        s.link.corrupted,
        s.link.dropped_link_down
    );
    println!(
        "  ground       received {} · invalid {} · gaps {} · missed {} · dup {}",
        s.ground.packets_received,
        s.ground.invalid_packets,
        s.ground.sequence_gaps,
        s.ground.missed_numbers,
        s.ground.duplicates
    );
    println!(
        "  latency      p50 {} µs · p95 {} µs · p99 {} µs · max {} µs (n={})",
        s.latency.p50, s.latency.p95, s.latency.p99, s.latency.max, s.latency.count
    );
    println!(
        "  faults       detected {} · recovered {} · degraded {} · checkpoint-corrupt {} · missed-heartbeat {}",
        s.faults.detected,
        s.faults.recovered,
        s.faults.degraded,
        s.faults.checkpoint_corrupt,
        s.faults.missed_heartbeat
    );
    println!(
        "  persistence  written {} · retained {} · corruptions injected {} · restored {:?} (validated {}) · generations rejected {}",
        s.persistence.checkpoints_written,
        s.persistence.checkpoints_retained,
        s.persistence.corruptions_injected,
        s.persistence.restored_generation,
        s.persistence.restored_validated,
        s.persistence.generations_rejected
    );
    println!(
        "  commands     submitted {} · delivered {} · executed {} · rejected {} · last ack {:?}",
        s.commands.submitted,
        s.commands.delivered,
        s.commands.executed,
        s.commands.rejected,
        s.commands.last_ack
    );
    println!(
        "  host         wall {} ms · task body p50 {:.1} µs",
        result.host.wall_time_ms,
        result.host.task_body_ns.p50 as f64 / 1000.0
    );
    if let Some(url) = &result.dashboard_url {
        println!("  dashboard    {url}");
    }
    println!(
        "  note         model results, not hard real-time guarantees; host timings are not reproducible"
    );
}
