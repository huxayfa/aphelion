# Implementation Status

Living document. Status values: Planned, In progress, Implemented, Tested,
Benchmarked, Documented. A capability is only marked Tested when an automated
test exercises it, and Benchmarked only when a reproducible measurement exists.

Last updated: 2026-12-22 (milestone M1 + M2/M3 core subsystems).

## Subsystem status

| Subsystem | Capability | Status |
|---|---|---|
| Kernel | Task model, state machine, RMS/EDF/FP, preemption, deadline tracking, cancellation, overrun discard | Tested |
| Kernel | Response-time analysis, utilization bounds | Tested |
| Kernel | Bounded scheduling trace | Tested |
| Kernel | Aperiodic/sporadic tasks, multi-core, shared-resource blocking | Planned |
| Telemetry | Versioned packet format, CRC codec, typed payloads, strict validation | Tested |
| Telemetry | Bounded queue, backpressure, loss accounting | Tested |
| Telemetry | Per-stream sequence tracking (gap/duplicate/late/wrap) | Tested |
| Comms | Frame format and resynchronising decoder | Tested |
| Comms | Unreliable link (delay, jitter, loss, duplication, corruption, outage, capacity bound) | Tested |
| Comms | Socket-backed real transport | Planned |
| Ground | Receiver aggregation, latency window, metrics snapshot | Tested |
| Ground | HTTP metrics API + dependency-free dashboard | Tested (HTTP), Implemented (UI) |
| Fault | Health monitor, watchdog, classification, recovery policy, bounded audit log | Tested |
| Fault | Injection in the E2E scenario: link outage, loss/duplication/corruption, queue saturation, heartbeat expiry, checkpoint corruption | Tested |
| Fault | Injection in the E2E scenario: storage failure, resource exhaustion beyond queue capacity | Planned |
| Persistence | Versioned checkpoints, CRC-32 + SHA-256, atomic replace, newest-valid fallback, pruning | Tested |
| Command | HMAC-SHA256 auth, RBAC, freshness, replay window, idempotency, audit, negative tests | Tested |
| HAL | Clock, storage, watchdog, resource monitor, sensor, byte link + host implementations | Tested |
| Simulator | End-to-end deterministic scenario, summary JSON, CLI, dashboard wiring | Tested |
| Benchmarks | Scheduler, codec, CRC, queue, sequence tracker, framing, link | Benchmarked |
| Experiments | Scheduling sweep, outage/queue sweep, analysis, charts | Benchmarked |
| CI | GitHub Actions fmt + clippy + test + smoke run | Implemented (workflow file) |
| Docs | Architecture, requirements, ADRs, models, recovery, threat model | Documented |

## Milestones

- **M1 - vertical slice:** complete. Task -> scheduler -> telemetry ->
  bounded queue -> link with outage -> ground -> dashboard, with tests,
  benchmarks and an experiment report.
- **M2 - fault management + checkpoint recovery:** complete for the modeled
  scope: heartbeat expiry, checkpoint corruption injection, newest-valid
  recovery with audit, sequence merge. Not a process-level crash/restart.
- **M3 - authenticated command path:** complete at crate level and wired into
  the simulator (signed command over a simulated uplink, executed or rejected
  with ack telemetry).
- **M4 - extended research + portfolio polish:** in progress (README,
  experiments, CI). Remaining: longer sweeps, more seeds, final presentation.

## Honest gaps

- The dashboard is functional but has no automated UI test (only HTTP endpoint
  tests); visual inspection is manual.
- No real hardware target, no `no_std` build, no cross-compilation.
- Recovery models a component-level restart of application state, not a full
  process crash with memory loss.
- Command key handling is a development key; there is no key provisioning or
  rotation.
- No git repository has been initialized in this workspace; CI runs once the
  project is pushed to GitHub.
