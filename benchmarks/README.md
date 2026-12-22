# Benchmarks

Host-level microbenchmarks for APHELION components. They measure the
implementation running on the host - they are **not** simulation results and
they are not portable claims.

## Run

```sh
cargo run --release -p aphelion-bench -- --json-out benchmarks/results/bench.json
```

`--quick` runs fewer repetitions for a fast smoke check.

## Methodology

- Each benchmark is warmed up, then executed in batches.
- Every batch yields one sample of per-operation nanoseconds.
- Percentiles are nearest-rank over samples (`docs` for the definition in
  `crates/aphelion-core/src/stats.rs`), reported as p50/p95/p99/max - never
  just a mean.
- Inputs are fixed and seeds are fixed, so the work per sample is stable.
- The harness reports the host CPU and architecture with the numbers.

## Benchmarks

| Name | What it measures |
|---|---|
| `packet_encode` | Build + encode a TaskEvent telemetry packet |
| `packet_decode` | Validate + parse a telemetry packet (CRC included) |
| `crc32_1kib` | CRC-32 over a 1 KiB buffer (table-driven) |
| `queue_push_pop` | Push + pop on a bounded queue |
| `sequence_observe` | One sequence-tracker observation |
| `frame_encode_64b` | Frame a 64-byte payload |
| `frame_decode_64b` | Feed one complete frame through the decoder |
| `link_send_deliver` | Send + deliver one message through the link model |
| `kernel_advance_1ms` | Advance the 4-task kernel by one simulated millisecond |

## Checked-in results

`results/bench.txt` (human-readable) and `results/bench.json` (machine
readable) are from a single run on:

- Linux x86_64, Intel Core i5-8350U @ 1.70 GHz, Rust 1.100.1, release profile.

Treat them as an order-of-magnitude reference only; rerun on your machine.
The interesting engineering point is the shape of the distributions (p99/max
vs p50), not absolute values.

## Limitations

- Microbenchmarks are sensitive to CPU frequency scaling, background load and
  allocator state.
- No memory-bandwidth or cache-miss analysis is performed.
- `kernel_advance_1ms` times only the kernel advance; statistics collection
  happens outside the timed region.
