# ADR 0002: Execution Model and Time Base

- **Status:** Accepted
- **Date:** 2026-12-22

## Context

Two needs pull in different directions:

1. Scheduling research needs exact, repeatable deadline statistics, which a
   general-purpose host OS cannot provide.
2. The end-to-end demonstration should execute real code and feed a live
   dashboard.

Threads with host priorities would be neither deterministic nor honestly
real-time. A pure discrete-event simulator without real code execution would be
a toy.

## Options considered

- **Host threads + OS priorities**: real concurrency, non-reproducible, no
  priority control without privileges, cannot measure hard deadlines honestly.
- **Pure discrete-event simulation**: fully deterministic but task bodies never
  execute.
- **Hybrid**: deterministic virtual-time kernel model drives real task bodies;
  host wall time measured separately; optional real-time pacing for display.

## Decision

Adopt the **hybrid model**:

- Mission time is `u64` ticks at 1 µs resolution, driven by a virtual clock.
- The kernel advances in a deterministic event loop; task execution time in the
  timing model is the declared WCET (optionally perturbed by a seeded
  execution-time variability model).
- Task bodies are real Rust code invoked by the simulator when the kernel
  reports a job completion; their host wall time is measured and reported as a
  host measurement, never mixed with simulated timing.
- The fixed-step simulation loop advances at 1 ms for composability with the
  communication and telemetry subsystems. Event ordering is contractual.
- `--realtime` paces the loop against the host clock for the dashboard only;
  results are identical to fast mode.

## Consequences

- Deadline statistics are statements about the *model*, not the host OS. This
  is stated in every results document.
- The host measurement gives a real performance signal for the executed code.
- Thread-based preemption at arbitrary instruction boundaries is not modeled;
  job preemption is modeled at event granularity (the kernel may preempt a job
  whose remaining time is preserved). Task bodies are atomic host calls.
- Real-time pacing can be disrupted by host load; this only affects display.
