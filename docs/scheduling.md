# Scheduling Model and Analysis

## 1. Task model and assumptions

A task set is a finite set of independent, preemptive periodic tasks with:

- period `T_i`, relative deadline `D_i` (constrained: `0 < D_i <= T_i`),
- declared worst-case execution time `C_i` (constant unless the seeded
  execution-time variability model is enabled),
- a fixed priority for FP scheduling,
- no blocking, no shared resources, no self-suspension, one CPU.

These assumptions are strong and are stated on every result: real spacecraft
task sets have shared buses, mutexes, interrupts, and variable execution times.
APHELION models only what is listed above.

## 2. Policies

| Policy | Key | Preemptive |
|---|---|---|
| Rate Monotonic (RMS) | shorter period = higher priority | yes |
| Earliest Deadline First (EDF) | earlier absolute deadline | yes |
| Fixed Priority (FP) | larger `priority` field | yes |

Tie-breaking is deterministic: policy key, then ascending task id.

## 3. Analytical tests (estimates, not measurements)

- **Utilization:** `U = sum(C_i / T_i)`.
- **RMS sufficient bound:** `U <= n * (2^(1/n) - 1)`. Sufficient, not necessary;
  failure of the test does not mean the task set is unschedulable.
- **EDF exact test (implicit deadlines):** `U <= 1`.
- **Response-time analysis (fixed priority):**
  `R_i = C_i + sum_{j in hp(i)} ceil(R_i / T_j) * C_j`, iterated from `C_i`
  until a fixed point or `R_i > D_i`. This is an exact test under the
  assumptions above when priorities are fixed.

All analytical results are reported separately from simulated results.

## 4. Simulation semantics

- A job is released at `k * T_i`, with absolute deadline `release + D_i`.
- A job that has not completed when its deadline is strictly exceeded is
  counted as missed **once**.
- Firm-deadline assumption: if a task's next job is released while its
  previous job is still active, the previous job is discarded and counted as
  an overrun (and a miss if not already counted).
- Execution time per job is `C_i` or a seeded uniform sample in
  `[C_i * (1 - v), C_i * (1 + v)]` clamped to at least 1 tick.
- Busy time accumulates while a job runs; idle time is the remainder of the
  horizon (INV-9).

## 5. Known limitations

- No shared-resource blocking (no priority inheritance).
- No interrupt / ISR model.
- No multi-core.
- Host OS scheduling does not participate; results are model results.
- Fixed-step outer simulation has 1 ms cross-subsystem resolution.
