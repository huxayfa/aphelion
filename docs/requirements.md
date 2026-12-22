# Requirements and Constraints

Status legend: implemented requirements are tracked in [status.md](status.md).
This document is the requirement baseline, not a completion claim.

## 1. Functional requirements

### Execution kernel
- **FR-K1** Create periodic tasks with period, relative deadline, declared
  WCET, fixed priority, and a name.
- **FR-K2** Track task state through an explicit, documented state machine.
- **FR-K3** Select the next job under Rate-Monotonic, Earliest-Deadline-First,
  and Fixed-Priority policies with deterministic tie-breaking.
- **FR-K4** Preemptively schedule; account for preemptions and context switches.
- **FR-K5** Detect and count deadline misses exactly once per job; record
  response times and lateness.
- **FR-K6** Support cooperative cancellation and firm-deadline discard of late
  jobs.
- **FR-K7** Measure per-job execution time in the timing model and report it.
- **FR-K8** Provide analytical schedulability tests (utilization bound for RMS,
  utilization test for EDF, response-time analysis for fixed priority).
- **FR-K9** Record a bounded scheduling trace.

### Telemetry
- **FR-T1** Encode and decode versioned packets with magic, packet kind,
  application id, sequence number, timestamp, length, payload, and CRC-32.
- **FR-T2** Provide typed payloads with strict length and range validation.
- **FR-T3** Deliver packets through a bounded queue with configurable overflow
  policy, backpressure signal, and loss accounting.
- **FR-T4** Track per-stream sequence state: in-order, duplicates, gaps,
  out-of-order, and late packets.
- **FR-T5** Aggregate counts and latency distributions. Percentiles are
  reported only over a documented, bounded retained sample window.

### Command & control
- **FR-C1** Parse a binary command frame with command id, request id, nonce,
  issue/expiry time, role, and parameters.
- **FR-C2** Authenticate with HMAC-SHA256 over the canonical command encoding
  using a pre-shared key from configuration.
- **FR-C3** Authorize per role (Operator, Engineer, Admin) and per command.
- **FR-C4** Validate parameter ranges per command.
- **FR-C5** Reject expired and not-yet-valid commands.
- **FR-C6** Reject replayed nonces within the acceptance window.
- **FR-C7** Provide idempotent execution: the same request id returns the
  recorded outcome instead of re-executing.
- **FR-C8** Produce an audit record for every accepted or rejected command,
  without logging key material.
- **FR-C9** Return explicit outcomes: Accepted, Rejected(reason), Duplicate.

### Fault management
- **FR-F1** Monitor per-component heartbeats against deadlines.
- **FR-F2** Provide a watchdog abstraction with kick and expiry semantics.
- **FR-F3** Classify faults (task overrun, missed heartbeat, checkpoint
  corruption, queue saturation, link down, storage failure, resource
  exhaustion).
- **FR-F4** Apply an explicit recovery policy per fault class and record the
  detection time, action, and outcome.
- **FR-F5** Support controlled fault injection for every class listed above.

### Persistence
- **FR-P1** Serialize versioned checkpoint payloads with generation numbers.
- **FR-P2** Verify CRC-32 and SHA-256 digest before accepting a checkpoint.
- **FR-P3** Replace checkpoints atomically.
- **FR-P4** Recover from the newest valid checkpoint, skipping corrupted,
  truncated, or version-incompatible ones, and report which generation was
  used and which were rejected.

### Communication
- **FR-M1** Frame messages with a sync marker, length, payload, and CRC.
- **FR-M2** Decode from a byte stream and resynchronise after corruption.
- **FR-M3** Simulate delay, jitter, loss, duplication, corruption, and link
  interruption/reconnection with a seeded RNG.
- **FR-M4** Track link statistics and enforce a bounded in-flight capacity.

### Ground segment
- **FR-G1** Receive frames, validate, decode packets, and update stream state.
- **FR-G2** Derive dashboard metrics from received telemetry only; onboard
  metrics shown on the dashboard must arrive as housekeeping telemetry.
- **FR-G3** Serve a dashboard and a JSON metrics endpoint over a documented
  local HTTP API.
- **FR-G4** Keep bounded history for time-series display.

## 2. Non-functional requirements

- **NFR-1 Reproducibility**: identical configuration and seed produce
  identical simulation results, independent of host wall-clock timing.
- **NFR-2 Boundedness**: every queue, history, trace, decoder buffer, and
  audit log has a documented capacity and overflow behavior.
- **NFR-3 Observability**: counters exist for every drop, rejection, miss,
  injection, detection, and recovery.
- **NFR-4 Portability**: the system builds and tests on Linux/macOS/Windows
  host toolchains; hardware specifics stay behind the HAL.
- **NFR-5 Dependency discipline**: standard library plus a small number of
  established crates for cryptography and nothing else without an ADR.
- **NFR-6 Testability**: unit, integration, property-style, stress,
  fault-injection, and end-to-end tests as described in the repository.
- **NFR-7 Documentation**: architecture decisions, assumptions, and
  limitations are documented before or alongside implementation.

## 3. Constraints

- Host OS scheduling is not analyzable; no hard real-time claim is permitted.
- CRC-32 is a corruption detector, not a security mechanism. Checkpoint
  tamper-evidence and command authentication use SHA-256/HMAC-SHA256.
- The command link simulation is not a substitute for a real space-link
  security architecture (key management, anti-replay at link layer, etc.).
- Dashboard and HTTP API bind to localhost by default and have no
  authentication; they are development observability tools.

## 4. Testable invariants

- **INV-1** A bounded queue never holds more than its capacity.
- **INV-2** A packet rejected or dropped is counted exactly once and never
  silently disappears.
- **INV-3** A command that fails authentication, authorization, expiry, range,
  or replay checks never reaches the executor.
- **INV-4** A checkpoint that fails version, length, CRC, or digest validation
  is never restored.
- **INV-5** Task states only follow the transitions in the documented state
  machine.
- **INV-6** A stream sequence number is classified exactly once as first,
  in-order, duplicate, gap, out-of-order, or late.
- **INV-7** Every injected fault that is detectable produces an audit record
  with detection time and outcome.
- **INV-8** Same seed and configuration imply identical deterministic outputs.
- **INV-9** Busy time plus idle time equals the simulated horizon.
- **INV-10** The dashboard never displays a value that was not derived from
  telemetry actually received or ground-side counters.
