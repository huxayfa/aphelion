# Telemetry Pipeline

## 1. Packet format

Big-endian, 20-byte header + payload + 4-byte CRC:

| Offset | Size | Field |
|---|---|---|
| 0 | 2 | magic `0x4150` |
| 2 | 1 | format version (`1`) |
| 3 | 1 | packet kind |
| 4 | 2 | application id |
| 6 | 4 | sequence number (per application id + kind) |
| 10 | 8 | timestamp (mission ticks, µs) |
| 18 | 2 | payload length |
| 20 | N | payload |
| 20+N | 4 | CRC-32/ISO-HDLC over bytes `0..20+N` |

Limits: `N <= 1024`; total packet `<= 1048` bytes.

Packet kinds: `1 Heartbeat`, `2 TaskEvent`, `3 Metric`, `4 FaultEvent`,
`5 CommandAck`. Unknown kinds are rejected by the decoder.

## 2. Typed payloads

Payloads are length-checked exactly. A payload with trailing or missing bytes is
invalid.

- **TaskEvent:** `task_id u16 | job_sequence u64 | response_us u64 |
  exec_us u64 | flags u8` (bit 0 = deadline missed).
- **Metric:** `cpu_permille u16 | queue_depth u16 | queue_capacity u16 |
  queue_rejected u32 | deadline_misses u32 | uptime_us u64`.
- **FaultEvent:** `class u8 | detected_at u64 | recovery_us u64 | outcome u8`.
- **Heartbeat:** `uptime_us u64 | tasks u16 | kernel_misses u32`.
- **CommandAck:** `request_id u64 | command_id u16 | outcome u8 | detail u32`.

## 3. Bounded queue and backpressure

The onboard pipeline is a `BoundedQueue<Vec<u8>>` (already-encoded packets) of
configurable capacity. Default policy: `RejectNewest`, so the producer observes
`PushOutcome::Rejected` and counts backpressure. `DropOldest` is available for
comparison experiments. Counters are exported to the ground segment through
Metric telemetry.

## 4. Sequence tracking

The ground receiver maintains a `SequenceTracker` per `(application id,
kind)` stream:

- first packet -> initialize expected;
- exact expected -> in-order;
- ahead -> gap of `diff` sequence numbers;
- behind within a bounded 64-entry recent window -> duplicate;
- behind outside the window -> late/out-of-order.

Wrapping `u32` arithmetic uses the signed difference relative to the expected
value (valid for windows smaller than 2^31). A stream reset (sequence going
backwards by more than the window) is counted as a gap, not silently accepted.

## 5. Latency accounting

Latency = ground receive mission time − packet timestamp. It includes the
telemetry generation time, queue residence, and simulated link delay. The
receiver keeps a bounded sample window (default 200 000 samples, newest kept);
percentiles are reported over retained samples only and the number of dropped
samples is always reported with them.

## 6. Metrics published by the ground station

Received packets by kind, invalid frames, CRC failures, duplicates, sequence
gaps, late packets, latency p50/p95/p99/max, per-stream state, and the last
housekeeping values received from the spacecraft (with their age).
