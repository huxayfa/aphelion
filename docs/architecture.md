# APHELION Architecture

APHELION is a host-executable model of a fault-tolerant spacecraft computing
platform. It is a research and portfolio artifact, **not flight software**.

## 1. Architectural stance

The platform is split into an *onboard* side and a *ground* side, joined by an
unreliable communication link. The onboard side is a small kernel-like
execution core with deterministic scheduling, a typed telemetry pipeline, a
command/control path, fault management, checkpoint persistence, and a hardware
abstraction layer (HAL). The ground side validates telemetry, tracks sequence
numbers, aggregates metrics, and exposes a monitoring dashboard.

All behavior that matters for reproducibility (scheduling, link loss, fault
injection) is driven by a **virtual mission clock** and seeded deterministic
pseudo-random generators. The host wall clock is only used for performance
measurement and optional real-time pacing of the dashboard demo.

```mermaid
flowchart LR
  subgraph Onboard["Onboard flight software (simulated)"]
    K["Execution kernel<br/>RMS · EDF · Fixed priority"]
    T["Telemetry pipeline<br/>typed packets · bounded queue"]
    C["Command &amp; control<br/>authentication · RBAC · replay guard"]
    F["Fault management<br/>watchdog · health · recovery"]
    P["Persistence<br/>versioned checkpoints"]
    H["HAL<br/>clock · storage · watchdog · link"]
    K --> T
    F --> K
    F --> P
    C --> K
    H --- K
    H --- P
  end
  subgraph Ground["Ground segment"]
    R["Ground station receiver<br/>frame validation · sequence tracking"]
    D["Metrics API + dashboard"]
    R --> D
  end
  T -- "framed telemetry<br/>delay · loss · duplication<br/>corruption · interruption" --> R
  D -- "authenticated commands" --> C
```

## 2. Subsystems

| Subsystem | Responsibility | Crate |
|---|---|---|
| Core primitives | Mission time, bounded queue, deterministic RNG, sample statistics, JSON writer | `aphelion-core` |
| HAL | Hardware-independent interfaces plus host implementations for clock, storage, watchdog, resource monitoring, sensor input, byte links | `aphelion-hal` |
| Execution kernel | Task model, state machine, RMS/EDF/FP scheduling, deadline tracking, preemption, cancellation, response-time analysis | `aphelion-kernel` |
| Telemetry | Versioned packet format, CRC-protected codec, typed payloads, sequence tracking, aggregation | `aphelion-telemetry` |
| Communication | Frame format, stream decoder with resynchronisation, unreliable link model, ground receiver | `aphelion-comms`, `aphelion-ground` |
| Command & control | Parsing, HMAC authentication, role authorisation, range validation, expiry, replay protection, idempotency, audit log | `aphelion-command` |
| Fault management | Health monitoring, watchdog, fault classification, recovery policy, fault injection | `aphelion-fault` |
| Persistence | Versioned checkpoints with CRC + digest integrity, atomic replacement, newest-valid recovery | `aphelion-persistence` |
| Simulator | Scenario wiring of the complete onboard-to-ground path | `aphelion-sim` |
| Benchmarks | Reproducible host-level performance measurements | `aphelion-bench` |

Dependency direction is one-way: `core` has no APHELION dependencies; `hal`
depends on `core`; kernel/telemetry/comms depend on `core` (and `hal` where a
hardware boundary is real); fault/persistence/command depend on their lower
layers; `sim` is the only crate that wires everything together.

## 3. Execution model

- **Deterministic simulation** is the reference mode. Virtual time advances in
  fixed 1 ms steps; the kernel delivers all events with `t <= now` before the
  link delivers messages with `t <= now`; the downlink drain runs afterwards.
  This ordering is part of the observable contract and is tested.
- **Real-time pacing** optionally maps virtual milliseconds onto host
  milliseconds for a live dashboard. It does not change simulation results.
- The host OS is never treated as a real-time system. Deadline statistics come
  from the simulated timing model (declared WCETs, optional seeded execution
  time variability), while host execution times are measured separately and
  reported as host measurements.

## 4. Failure model (summary)

Failures are injected only through documented mechanisms: link loss,
duplication, corruption, link interruption, queue saturation, task overruns
(via underestimated WCET / execution-time jitter), checkpoint corruption,
component restart, and storage failure. Recovery policies are explicit and
every recovery produces an audit record. The full model is in
[failure-model.md](failure-model.md) and recovery behavior in
[recovery.md](recovery.md).

## 5. Non-goals

- Flight certification, radiation qualification, or hardware timing claims.
- Hard real-time guarantees on a general-purpose host OS.
- A production ground segment or cryptography protocol design.
- Complex UI frameworks: the dashboard is deliberately dependency-free.
