# Vertical Slice 01: Periodic Task to Ground Telemetry

## Objective

Demonstrate the smallest complete APHELION path with real code and real
measurements:

```text
periodic task (kernel) -> scheduler decision -> job completion
   -> typed telemetry packet -> bounded queue -> framed link
   -> (loss / duplication / corruption / outage)
   -> ground receiver -> sequence tracking -> dashboard metrics
```

## In scope

1. Kernel: task model, RMS/EDF/FP selection, deadline tracking, stats.
2. Telemetry: packet codec with CRC, typed task-event and metric payloads,
   bounded queue with backpressure.
3. Comms: framing, resynchronising decoder, seeded unreliable link with
   scheduled outage.
4. Ground: receiver, sequence tracker, latency sample window, JSON snapshot,
   HTTP dashboard fed from real state.
5. Simulator: deterministic scenario loop, summary JSON, CLI.
6. Tests: unit tests per component, end-to-end integration test including the
   outage/queue-saturation failure scenario and a determinism test.
7. Benchmarks: scheduler advance, packet codec, queue, sequence tracker.
8. Documentation: architecture, requirements, ADRs, status, experiment notes.

## Out of scope for this slice (tracked in docs/status.md)

Command authentication, checkpoint/recovery integration, fault-manager
recovery automation beyond link/queue faults, real-time pacing refinements,
cross-platform CI verification.

## Acceptance criteria

- `cargo test --workspace` passes.
- `cargo run -p aphelion-sim -- --duration 10 --outage 4:6 --dashboard` shows
  live metrics on the dashboard derived from received telemetry.
- The same configuration and seed produce byte-identical deterministic
  summary sections; a different seed changes link statistics but preserves
  all invariants.
- With an outage, the test observes link drops, queue rejections, and ground
  sequence gaps, and delivery resumes afterwards.
- A benchmark report with distributions (median/p95/p99/max) is produced by a
  single command.

## Results

Recorded 2026-12-22 on Linux x86_64 (Intel i5-8350U), Rust 1.100.1.

**Automated validation:** `cargo test --workspace` -> 170 tests, 0 failures;
`cargo clippy --workspace --all-targets -- -D warnings` -> clean;
`cargo fmt --all --check` -> clean.

**Default scenario** (`aphelion-sim`, RMS, 10 s, seed 42, 2% loss, 1%
duplication, 0.5% corruption, outage 4-6 s, queue 32, drain 2/ms):

| Counter | Value |
|---|---|
| Kernel jobs released / completed | 854 / 850 |
| Kernel deadline misses / overruns | 0 / 0 |
| CPU busy / utilization (model) | 4.4 s / 44% |
| Telemetry generated / queued / rejected | 965 / 804 / 161 |
| Queue high-watermark | 32 (capacity) |
| Link sent / delivered / lost / dup / corrupt | 802 / 786 / 20 / 4 / 4 |
| Ground packets received / missed numbers / gaps | 782 / 183 / 25 |
| Latency p50 / p95 / p99 / max | 5 ms / 10 ms / 1.956 s / 2.005 s |
| Faults detected / recovered / degraded | 2 / 1 / 1 |
| Checkpoints written / retained | 22 / 3 |
| Corrupted checkpoint restored generation | 14 rejected, 13 restored and validated |
| Commands submitted / executed | 1 / 1 (ack outcome 1) |

The outage pauses downlink consumption, saturating the bounded queue
(161 rejections), which the ground sees as sequence gaps and as multi-second
latency for packets that waited. After reconnection the queue drains, the
heartbeat re-arms, and the checkpoint corrupted at 7 s is detected at 7.5 s and
recovered from the previous generation. The authenticated command sent at
8.25 s executes; tampered and unauthorized variants are rejected by the
integration tests.

**Determinism:** identical configuration and seed produce byte-identical
deterministic summary JSON; a different seed produces different link
statistics (tested).

**Experiments:** 75 runs; RMS/FP 250 vs EDF 0 deadline misses on the overload
set, and 247 vs 111 with 30% execution jitter; queue capacity 8/32/128 during a
4 s outage yields 377/353/257 rejections with ~4 s worst-case latency in all
cases. Details in `experiments/results/summary.md`.

**Benchmarks** (release, p50/p99): kernel 1 ms step 30/39 ns, packet encode
623/708 ns, decode 180/340 ns, queue push+pop 6/6 ns, sequence observe 7/8 ns,
CRC-32 1 KiB 3.5/4.2 µs. Details in `benchmarks/results/bench.txt`.

## Remaining risks

- Dashboard UI has HTTP-level tests only; visual behavior is manually verified.
- Long-horizon runs grow the latency sample window; percentiles are over
  retained samples with the dropped count reported.
- The command key is a fixed development key.
