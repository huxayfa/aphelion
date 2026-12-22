# System Design and Interfaces

This document defines the interfaces between APHELION subsystems. It is the
contract that the crates implement; deviations must update this document.

## 1. Component dependency graph

```text
aphelion-core            (no internal dependencies)
aphelion-hal             -> core
aphelion-kernel          -> core
aphelion-telemetry       -> core
aphelion-comms           -> core
aphelion-persistence     -> core, hal
aphelion-command         -> core, telemetry
aphelion-fault           -> core, hal, persistence
aphelion-ground          -> core, comms, telemetry
aphelion-sim             -> all of the above
aphelion-bench           -> core, kernel, telemetry, comms
```

No cycle is permitted. `aphelion-sim` is the only composition root.

## 2. Core interfaces (`aphelion-core`)

```rust
pub type Tick = u64;                       // mission time, 1 tick = 1 microsecond
pub const TICKS_PER_SEC: Tick = 1_000_000;

pub struct BoundedQueue<T> { /* ring buffer, fixed capacity */ }
impl<T> BoundedQueue<T> {
    pub fn new(capacity: usize, policy: OverflowPolicy) -> Self;
    pub fn push(&mut self, item: T) -> PushOutcome;   // Accepted | Rejected
    pub fn pop(&mut self) -> Option<T>;
    pub fn len(&self) -> usize;
    pub fn stats(&self) -> QueueStats;                // accepted, rejected, dropped_oldest, dequeued, high-watermark
}

pub struct SampleWindow { /* bounded latency/test samples */ }
impl SampleWindow {
    pub fn new(capacity: usize) -> Self;
    pub fn record(&mut self, value: u64);
    pub fn stats(&self) -> SampleStats;   // count, min, p50, p95, p99, max, mean over retained samples
}

pub struct SplitMix64;                    // deterministic, NOT cryptographic
pub struct Json;                         // minimal JSON value writer for metrics/experiments
```

## 3. HAL interfaces (`aphelion-hal`)

```rust
pub trait Clock: Send + Sync {
    fn now(&self) -> Tick;
    fn resolution(&self) -> Tick;
}

pub trait Storage: Send + Sync {
    fn load(&self, key: &str) -> Result<Option<Vec<u8>>, HalError>;
    fn store_atomic(&self, key: &str, bytes: &[u8]) -> Result<(), HalError>;
    fn remove(&self, key: &str) -> Result<(), HalError>;
    fn list(&self) -> Result<Vec<String>, HalError>;
}

pub trait Watchdog: Send {
    fn kick(&mut self, now: Tick);
    fn expired(&self, now: Tick) -> bool;
    fn timeout(&self) -> Tick;
}

pub trait ResourceMonitor: Send + Sync {
    fn snapshot(&self) -> ResourceSnapshot;   // resident memory, CPU time if available
}

pub trait Sensor: Send {
    fn sample(&mut self) -> Result<SensorSample, HalError>;
}

pub trait ByteLink: Send {
    fn send(&mut self, bytes: &[u8]) -> Result<(), HalError>;
    fn poll(&mut self, max: usize) -> Option<Vec<u8>>;
}
```

Host implementations: `VirtualClock`, `HostClock`, `MemoryStorage`,
`FileStorage` (temporary file + fsync + atomic rename), `ManualWatchdog`,
`HostResourceMonitor`, `SimulatedSensor`, `LoopbackLink`.

## 4. Kernel interfaces (`aphelion-kernel`)

```rust
pub struct TaskSpec {
    pub id: TaskId, pub name: String,
    pub period: Tick, pub deadline: Tick, pub wcet: Tick, pub priority: u8,
}

pub enum Policy { RateMonotonic, EarliestDeadlineFirst, FixedPriority }

pub struct Kernel;   // deterministic single-CPU scheduling model
impl Kernel {
    pub fn new(tasks: Vec<TaskSpec>, config: KernelConfig) -> Result<Self, KernelError>;
    pub fn advance_to(&mut self, horizon: Tick, on_event: &mut dyn FnMut(&KernelEvent));
    pub fn now(&self) -> Tick;
    pub fn stats(&self) -> &KernelStats;
    pub fn cancel(&mut self, task: TaskId) -> Result<(), KernelError>;
    pub fn trace(&self) -> &[TraceSegment];
}

pub fn utilization(tasks: &[TaskSpec]) -> f64;
pub fn rm_utilization_bound(n: usize) -> f64;
pub fn edf_schedulable(tasks: &[TaskSpec]) -> bool;
pub fn rm_response_time(tasks: &[TaskSpec], task: TaskId) -> Option<Tick>;
pub fn fp_response_time(tasks: &[TaskSpec], task: TaskId) -> Option<Tick>;
```

Event ordering at equal timestamps: releases, deadline checks, completions,
dispatch. Ties between ready jobs: policy key first, then ascending task id.
RMS key = shorter period first; EDF key = earlier absolute deadline; FP key =
higher priority.

## 5. Telemetry interfaces (`aphelion-telemetry`)

Wire format, big-endian:

```text
offset size field
0      2    magic 0x4150 ('A','P')
2      1    version (1)
3      1    packet kind (1 heartbeat, 2 task event, 3 metric, 4 fault, 5 command ack)
4      2    application id
6      4    sequence number (per application id + kind)
10     8    timestamp (mission ticks)
18     2    payload length
20     N    payload
20+N   4    CRC-32/ISO-HDLC over bytes 0..20+N
```

```rust
pub trait TelemetryPayload: Sized {
    const KIND: PacketKind;
    fn encode(&self, out: &mut Vec<u8>);
    fn decode(bytes: &[u8]) -> Result<Self, TelemetryError>;
}

pub struct Packet { /* header + payload */ }
impl Packet {
    pub fn new<P: TelemetryPayload>(apid: u16, sequence: u32, timestamp: Tick, payload: &P) -> Self;
    pub fn encode(&self) -> Result<Vec<u8>, TelemetryError>;
    pub fn decode(bytes: &[u8]) -> Result<Self, TelemetryError>;
    pub fn decode_payload<P: TelemetryPayload>(&self) -> Result<P, TelemetryError>;
}

pub struct SequenceTracker;
impl SequenceTracker {
    pub fn observe(&mut self, seq: u32) -> SequenceOutcome;
}
```

## 6. Communication interfaces (`aphelion-comms`)

Frame format: `SYNC(4) = 1A CF FC 1D | LEN(u16) | PAYLOAD | CRC-32(LEN || PAYLOAD)`.

```rust
pub struct FrameDecoder;   // streaming, resynchronising, bounded by max frame size
pub struct SimulatedLink;
impl SimulatedLink {
    pub fn send(&mut self, now: Tick, frame: &[u8]) -> SendOutcome;
    pub fn deliver_until(&mut self, now: Tick, on_frame: &mut dyn FnMut(Tick, &[u8]));
    pub fn schedule_outage(&mut self, start: Tick, end: Tick);
    pub fn stats(&self) -> &LinkStats;
}
```

## 7. Persistence / fault / command interfaces

Defined in their crates and summarized in [recovery.md](recovery.md),
[failure-model.md](failure-model.md), and [threat-model.md](threat-model.md).

## 8. Simulator composition

`aphelion-sim` owns the loop:

```text
for each 1 ms step:
    kernel.advance_to(now)          -> on job completion: generate telemetry
    link.deliver_until(now)         -> ground.receive_bytes
    drain bounded queue into link  (downlink budget)
    inject scheduled faults / checkpoint / collect metrics
```

The ordered contract is documented in `docs/architecture.md` §3 and tested by
the end-to-end integration tests.
