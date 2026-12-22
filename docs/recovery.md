# Recovery Model

## 1. Recoverable state

A checkpoint contains the application state needed to resume the mission
software:

- checkpoint format version and generation number,
- mission time at capture,
- kernel per-task counters (released, completed, misses, overruns,
  accumulated execution),
- telemetry sequence counters per stream,
- fault-manager counters (detections, recoveries),
- a payload length and a CRC-32 plus SHA-256 digest over the payload.

The checkpoint does **not** contain: the scheduler ready queue contents,
in-flight telemetry, ground-station state, or partially executed job state.
These are documented as unrecoverable.

## 2. Checkpoint lifecycle

1. Capture state into a versioned payload.
2. Write `checkpoint.gen` to a temporary file, fsync, atomically rename.
3. Keep the previous `K` generations (default 2) for rollback.
4. On load, try generations newest to oldest:
   - reject on bad magic, unsupported version, length mismatch, CRC mismatch,
     SHA-256 mismatch;
   - the first valid one wins; every rejected generation is reported.
5. If none are valid, report `NoValidCheckpoint` and start clean.

## 3. Recovery policies

| Trigger | Action | Outcome record |
|---|---|---|
| Checkpoint corrupt on load | try older generation | `RecoveredFromGeneration(n)` with rejected list |
| No valid checkpoint | cold start | `ColdStart` |
| Component heartbeat loss | reset that component's state from last checkpoint | `ComponentRestarted` |
| Task overrun | discard job, continue scheduling | `JobDiscarded` |
| Queue saturation | backpressure + loss accounting | `TelemetryShed` |
| Link outage | buffer until full, then drop with counters | `LinkOutage` |
| Storage write failure | keep previous checkpoint, escalate | `StorageDegraded` |

## 4. Metrics

Recovery latency = time from fault detection to the first successful post-
recovery operation. Recovery success rate = successful recoveries / detected
faults. State consistency = whether the restored state passed integrity
validation and whether post-recovery counters are monotonically consistent
with the checkpoint.

## 5. Honest limitations

- Checkpointing at 1 ms time granularity in simulation means "crash" is modeled
  at a step boundary, not mid-instruction.
- The recovery point objective equals the checkpoint interval; the recovery
  time objective is measured, not guaranteed.
- Atomic rename semantics are host-filesystem semantics; the HAL documents
  this.
