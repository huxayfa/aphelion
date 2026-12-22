# APHELION

**A spaceborne computing platform: a fault-tolerant, real-time-style execution
environment for spacecraft and remote autonomous payloads - built, tested,
benchmarked and documented as a host-executable simulation.**

> APHELION is a research and portfolio project. It is **not flight software**
> and makes no claim of flight readiness, hardware qualification or hard
> real-time guarantees on a general-purpose operating system.

---

## What this is

APHELION is an engineering study of how a constrained onboard computer can:

- execute periodic control workloads under an explicit scheduling policy,
- generate, bound and account for telemetry on an unreliable downlink,
- accept commands only from authenticated, authorized, fresh, non-replayed sources,
- survive and audit faults: link outages, queue saturation, missed heartbeats,
  corrupted checkpoints,
- expose exactly what happened through a ground-station dashboard.

Everything shown is produced by real code executing in a deterministic
simulation - no hardcoded dashboard values, no fabricated benchmark numbers.
When a result is a timing *model* result rather than a host measurement, the
documentation says so.

## Architecture

```mermaid
flowchart LR
  subgraph Onboard["Onboard flight software (simulated)"]
    K["Execution kernel<br/>RMS · EDF · Fixed priority"]
    T["Telemetry pipeline<br/>typed packets · bounded queue"]
    C["Command &amp; control<br/>HMAC · RBAC · replay guard"]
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

Design details: [`docs/architecture.md`](docs/architecture.md),
[`docs/system-design.md`](docs/system-design.md).

## Implemented and verified

| Area | What exists | Evidence |
|---|---|---|
| Scheduling | RMS / EDF / fixed-priority preemptive kernel, deadline and overrun accounting, bounded trace, RTA and utilization analysis | `crates/aphelion-kernel` tests; `docs/scheduling.md` |
| Telemetry | Versioned CRC-32 packet format, typed payloads with strict ranges, bounded queue with two overflow policies, per-stream sequence tracking | `crates/aphelion-telemetry` tests; `docs/telemetry.md` |
| Comms | Sync/length/CRC framing, resynchronising stream decoder, seeded link with delay, jitter, loss, duplication, corruption, outage windows and bounded in-flight capacity | `crates/aphelion-comms` tests |
| Ground | Aggregation, latency distributions, JSON snapshot, HTTP API and dependency-free dashboard | `crates/aphelion-ground` tests |
| Faults | Health monitor, watchdog, fault classes, recovery policy table, bounded audit log, heartbeat expiry during outages | `crates/aphelion-fault` tests; `docs/failure-model.md` |
| Persistence | Versioned checkpoints with CRC-32 + SHA-256, atomic replacement, generation pruning, newest-valid fallback, corruption injection | `crates/aphelion-persistence` tests; `docs/recovery.md` |
| Commands | HMAC-SHA256 authentication, role authorization, freshness, bounded replay window, idempotency, audit records, negative tests | `crates/aphelion-command` tests; `docs/threat-model.md` |
| HAL | Clock, storage (atomic file writes), watchdog, resource monitor, sensor and byte-link interfaces with host implementations | `crates/aphelion-hal` tests |
| End-to-end | Kernel -> telemetry -> queue -> link (outage) -> ground, with fault and command paths; deterministic replay test | `crates/aphelion-sim/tests/end_to_end.rs` |

170 automated tests across the workspace (`cargo test --workspace`).

## Measured results

All numbers below come from executed code on the machine described in the
checked-in result files. They are not portability claims.

### Scheduling and fault experiments

`experiments/results/summary.md`, 75 runs (5 seeds per configuration):

| Scenario | RMS | EDF |
|---|---|---|
| Normal load (U = 0.44), no jitter | 0 deadline misses | 0 deadline misses |
| Overload (U = 0.9825), no jitter | 250 misses (mean) | **0 misses** |
| Overload, 30% execution jitter | 247 misses | **111 misses** |

The overload set is constructed so response-time analysis provably fails for
one task under RM while the EDF utilization test passes - and the simulation
agrees with the analysis. Queue capacity during a 4 s outage: rejections fall
377 -> 353 -> 257 for capacities 8 -> 32 -> 128, while worst-case latency
stays ~4 s in all cases (queue sizing trades loss for memory, not for
worst-case residence).

### Host microbenchmarks

`benchmarks/results/bench.txt` (Intel i5-8350U, release build, nearest-rank
percentiles over 30 samples):

| Benchmark | p50 | p99 |
|---|---|---|
| Kernel advance, 1 ms step (4 tasks) | 30 ns | 39 ns |
| Telemetry packet encode | 623 ns | 708 ns |
| Telemetry packet decode + CRC | 180 ns | 340 ns |
| Bounded queue push+pop | 6 ns | 6 ns |
| Sequence tracker observe | 7 ns | 8 ns |
| CRC-32 over 1 KiB | 3.5 µs (~279 MB/s) | 4.2 µs |

## Quick start

Requires Rust 1.85+ (edition 2024), Python 3 for experiment tooling.

```sh
# Build and test everything
cargo build --workspace
cargo test --workspace

# Run the full onboard-to-ground scenario (10 s mission, link outage, fault
# injection, checkpoint corruption and recovery, one authenticated command)
cargo run -p aphelion-sim

# Live ground-station dashboard at http://127.0.0.1:8080/ (implies realtime)
cargo run -p aphelion-sim -- --dashboard --port 8080 --duration-ms 30000

# Reject a tampered command
cargo run -p aphelion-sim -- --command-tamper

# Reject an unauthorized command (safe mode requires admin)
cargo run -p aphelion-sim -- --command-id 3 --command-role operator

# Reproducible host benchmarks
cargo run --release -p aphelion-bench -- --json-out benchmarks/results/bench.json

# Experiment sweep + analysis
cargo build --release -p aphelion-sim
python3 experiments/run_experiments.py
python3 experiments/analysis.py
```

Useful simulator flags: `--policy rms|edf|fp`, `--seed`, `--jitter-pct`,
`--workload normal|overload`, `--outage START:END|none`, `--queue-cap`,
`--queue-policy reject|drop-oldest`, `--loss`, `--duplicate`, `--corrupt`,
`--command-at`, `--command-id`, `--command-role`, `--json-out`,
`--corrupt-checkpoint-at`, `--recover-checkpoint-at`. Run
`cargo run -p aphelion-sim -- --help` for all options.

## Repository layout

```text
.
├── ABOUT.md, README.md, CONTRIBUTING.md, LICENSE
├── Cargo.toml                  # workspace
├── crates/
│   ├── aphelion-core           # mission time, bounded queue, stats, RNG, JSON, CRC
│   ├── aphelion-hal            # hardware abstraction interfaces + host impls
│   ├── aphelion-kernel         # task model, scheduling policies, analysis
│   ├── aphelion-telemetry      # packet format, typed payloads, sequence tracking
│   ├── aphelion-comms          # framing, stream decoder, unreliable link model
│   ├── aphelion-ground         # ground receiver, metrics API, dashboard assets
│   ├── aphelion-fault          # health, watchdog, classification, recovery audit
│   ├── aphelion-persistence    # checkpoint format + store
│   ├── aphelion-command        # authenticated command pipeline
│   ├── aphelion-sim            # end-to-end scenario + CLI + integration tests
│   └── aphelion-bench          # reproducible microbenchmarks
├── docs/                       # architecture, requirements, models, ADRs, status
├── experiments/                # configuration, runner, analysis, results
├── benchmarks/                 # methodology and checked-in results
└── .github/workflows/ci.yml
```

## Documentation

| Document | Contents |
|---|---|
| [`docs/architecture.md`](docs/architecture.md) | System architecture, execution model, non-goals |
| [`docs/requirements.md`](docs/requirements.md) | Functional/non-functional requirements and invariants |
| [`docs/system-design.md`](docs/system-design.md) | Interfaces between subsystems |
| [`docs/scheduling.md`](docs/scheduling.md) | Task model, policies, analysis, assumptions |
| [`docs/telemetry.md`](docs/telemetry.md) | Packet format, payloads, queues, sequence tracking |
| [`docs/failure-model.md`](docs/failure-model.md) | Fault classes, injection, detection, limits |
| [`docs/recovery.md`](docs/recovery.md) | Checkpoint contents, recovery policies, guarantees |
| [`docs/threat-model.md`](docs/threat-model.md) | Assets, adversaries, controls, residual risks |
| [`docs/risk-analysis.md`](docs/risk-analysis.md) | Engineering risks and failure analysis |
| [`docs/status.md`](docs/status.md) | Living implementation status and honest gaps |
| [`docs/decisions/`](docs/decisions/) | Architecture Decision Records (language, execution model, encoding, queues, simulation, transport, cryptography) |
| [`experiments/README.md`](experiments/README.md) | Research questions, method, observed results, limitations |
| [`benchmarks/README.md`](benchmarks/README.md) | Benchmark methodology and interpretation |

## Engineering principles followed

- **Correctness before complexity**: small subsystems with explicit errors.
- **Explicit interfaces**: HAL traits and one-way crate dependencies.
- **Determinism**: virtual mission clock, seeded RNG, contractual event order.
- **Boundedness**: every queue, log, trace, window and decoder buffer has a
  capacity and a documented overflow behavior.
- **Observability**: every drop, rejection, miss, injection and recovery is
  counted and surfaced.
- **Honesty**: model timing is separated from host timing; failed tests were
  fixed, not hidden; limitations are stated in each document.

## Known limitations

- Host simulation only: no embedded target, no `no_std`, no cross-compilation.
- Scheduling results are timing-model results; the host OS is not a real-time
  system and no hard real-time guarantee is claimed or measured.
- Task bodies execute atomically on the host at dispatch; arbitrary
  instruction-level preemption is not modeled.
- The command key is a fixed development key; there is no provisioning,
  rotation or asymmetric signature scheme. The dashboard HTTP API is
  unauthenticated and localhost-oriented.
- Recovery restores application state from the newest valid checkpoint; it is
  not a full process crash with memory loss. State after the last checkpoint
  is lost by design (documented RPO = checkpoint interval).
- No shared-resource blocking analysis, no interrupt model, no multi-core.

## Roadmap

1. Longer scheduling and fault sweeps with more seeds; publication-quality
   charts and a recorded demo.
2. Process-level crash/restart harness with real checkpoint reload.
3. Priority telemetry path and persistent queue option.
4. `no_std` embedded target layer for the HAL.
5. Asymmetric command signatures and key rotation.

## License

MIT - see [`LICENSE`](LICENSE).
