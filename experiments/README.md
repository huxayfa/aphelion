# Experiments

Reproducible research runs over the APHELION simulator. Every number in
`results/summary.md` is generated from raw JSON by `analysis.py`; nothing is
hand-written.

## Pipeline

```sh
cargo build --release -p aphelion-sim
python3 experiments/run_experiments.py     # raw JSON -> experiments/results/raw/
python3 experiments/analysis.py           # tables + CSV + SVG -> experiments/results/
```

- `configurations/sweep.json` defines families, parameter axes and seeds.
- `run_experiments.py` expands the Cartesian product per family and executes
  the simulator once per seed, saving the complete JSON result.
- `analysis.py` groups runs, aggregates over seeds (mean and min-max range),
  writes `summary.md`, one CSV per family and one SVG chart per family.

Seeds affect only stochastic parts (link loss/duplication/corruption and
execution-time variability). With jitter disabled the scheduler is completely
deterministic, so all five seeds of a group agree exactly - visible in the
ranges above as `[x-x]`.

## Families

### `scheduling` - policy comparison

**Question:** How do RMS, EDF and Fixed Priority compare on deadline misses
and utilization as workload and execution-time variability grow?

**Hypothesis:** EDF dominates RMS on implicit deadlines; at low utilization
all policies have zero misses; with jitter at high load RMS/FP degrade first.

**Workloads:**
- `normal`: U = 0.44 (4 tasks, below the RM bound 0.757 for n = 4).
- `overload`: U = 0.9825, constructed so response-time analysis fails for one
  task under RM (`R = 17 ms > D = 16 ms`) while EDF's utilization test passes.
- `jitter 30`: per-job execution time uniform in ±30% of WCET.

### `outage-queue` - queue sizing

**Question:** How does telemetry queue capacity affect loss and latency
during a 4 s link outage?

**Hypothesis:** Larger queues reduce rejections and sequence gaps but increase
worst-case queue residence; bounded capacity always caps memory.

Configuration: outage 3-7 s, no link loss/duplication/corruption, drain
2 packets/ms, queue capacities 8/32/128.

## Observed results (from `results/summary.md`)

- **Normal load:** zero deadline misses for all three policies, with and
  without jitter. A null result: at U = 0.44 the RM sufficient bound is not
  even close to being challenged.
- **Overload without jitter:** RMS and FP average 250 deadline misses over
  5 seeds; EDF has 0. This matches the analysis exactly: RM's response-time
  test fails for the 16 ms task, EDF's utilization test passes at U ≤ 1.
- **Overload with 30% jitter:** EDF averages ~111 misses vs ~247 for RMS/FP.
  Variability pushes instantaneous utilization above 1, so EDF also misses,
  but remains substantially better.
- **FP equals RMS in these presets** because the declared priorities happen
  to be rate-monotonic. This is expected, not a bug; a different priority
  assignment would change it.
- **Queue capacity during an outage:** increasing capacity 8 -> 32 -> 128
  reduces rejections (377 -> 353 -> 257) but the maximum latency stays ~4 s
  in every case, because the oldest packet waits for the link to return
  regardless of queue size. Queue capacity buys loss reduction, not
  worst-case latency.

Rejection counts can exceed the ground's observed missed sequence numbers by
one: the final rejected packet has no later packet to reveal its gap.

## Limitations

- 5 seeds per group: ranges are honest but coarse; percentiles over more seeds
  would be needed for tail claims.
- The timing model assumes independent preemptive periodic tasks with
  constrained deadlines and WCET-bounded execution. Shared resources,
  interrupts and multi-core are out of scope.
- Host-OS timing is excluded from scheduling results by construction.
- The link model captures message-level loss/duplication/corruption, not radio
  physics.

Full methodology for each subsystem: `docs/scheduling.md`,
`docs/telemetry.md`, `docs/failure-model.md`.
