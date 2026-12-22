# Failure Model

## 1. Scope

APHELION models software-level faults in the onboard platform and the
communication path. It does not model radiation-induced bit flips at the
hardware level, latch-ups, or physical bus failures; those would sit behind the
HAL.

## 2. Fault classes

| Class | Injection mechanism | Detection | Recovery policy |
|---|---|---|---|
| Task overrun | WCET underestimate / execution-time jitter / delayed task | next release finds previous job active, or deadline passed | discard job, count miss, emit fault event |
| Missed heartbeat | component stops updating heartbeat | health monitor deadline check | restart component state / escalate |
| Checkpoint corruption | bit flips in newest checkpoint file | CRC-32 or SHA-256 mismatch on load | fall back to newest older valid generation, log rejected generations |
| Queue saturation | slow downlink drain / outage | `push` returns Rejected (or drop-oldest counter grows) | apply backpressure, count loss, emit metric |
| Link down | scheduled outage window | sends during outage are dropped | drop telemetry, count, resume after reconnect |
| Frame corruption | bit flip injected by link | frame CRC or packet CRC mismatch | discard frame, count invalid |
| Storage failure | HAL injected error | `Storage` returns `HalError` | retain last good checkpoint, emit fault, degrade |
| Resource exhaustion | tiny queue/heap caps in scenario | capacity counters | shed low-priority telemetry, degrade mode |

## 3. Injection controls

Injection is configured per scenario (CLI flags / configuration JSON consumed
by the experiment runner) and is deterministic under a seed. Every injected
fault is recorded with mission time and parameters; every detection and
recovery is recorded in the audit log and emitted as FaultEvent telemetry.
Faults that are injected but *not detected* are reported as such - silence is
a result.

## 4. Detection assumptions

- Detection is sampled at the simulation step (1 ms) or at the next event of
  the relevant component; detection latency is therefore bounded by those
  granularities, and measured.
- The watchdog is kicked only by a live health signal; a dead component
  cannot kick it.
- Corrupted checkpoints are detected only when loaded, not on write.

## 5. What cannot be guaranteed after a simulated crash

- State produced after the last durable checkpoint is lost (documented
  recovery point objective = checkpoint interval).
- In-flight telemetry not yet received by the ground station may be lost;
  sequence gaps make this visible.
- Exact job-level state at an arbitrary instruction is not recoverable; only
  the checkpointed application state is.
- If *all* checkpoint generations are corrupt, the system starts from a clean
  state and reports this explicitly - it never silently accepts a checkpoint.
