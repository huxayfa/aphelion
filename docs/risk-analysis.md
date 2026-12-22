# Risk and Failure Analysis

## 1. Engineering risks

| Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|
| Simulation timing mistaken for real-time guarantees | Medium | High (credibility) | Every results document states model vs host separation; no RT claims; host measurements labeled |
| Scope creep into a flight-software claim | Medium | High | Non-goals in README/architecture; "not flight software" notice everywhere |
| Benchmark numbers not reproducible | Medium | Medium | Fixed workloads, seeds, sample counts, distributions, JSON raw results, documented host |
| Flaky tests due to wall-clock dependence | Medium | Medium | Deterministic virtual time in all logic tests; wall-clock only in opt-in perf tests |
| RNG used in simulation confused with crypto RNG | Low | High | SplitMix64 named `SimRng`, documented non-cryptographic; crypto only from RustCrypto crates |
| CRC-32 mistaken for authentication | Low | High | Threat model states CRC is corruption detection only; HMAC/SHA-256 for security |
| Bounded queues hide loss | Medium | High | Conservation invariants and explicit counters; ground gap accounting |
| Checkpoint corruption silently accepted | Low | Critical | Multi-layer validation (magic, version, length, CRC, SHA-256) + negative tests |
| Dashboard showing fake data | Medium | High | Dashboard consumes only the ground-station snapshot derived from received telemetry/ground counters |
| Overloaded runner distorts real-time pacing | High | Low | Pacing affects display only; results identical in fast mode |
| Too many crates for a small team | Low | Medium | One-way dependency enforcement; each crate has a single responsibility |

## 2. Failure analysis of the vertical slice

| Failure | Injected by | Expected behavior | Test asserts |
|---|---|---|---|
| Link interruption 4 s-6 s | outage window | sends dropped and counted; queue fills; backpressure rejects; ground stream gaps; delivery resumes after reconnect | drops > 0, rejects > 0, gaps > 0, post-reconnect receives > 0 |
| Packet loss | seeded loss rate | ground sees gaps, sequence tracker accounts them | sent - received consistency within counters |
| Packet duplication | duplicate rate | ground counts duplicates, does not double-count payload metrics | duplicates > 0 when rate > 0 |
| Bit corruption | corruption rate | frame CRC fails, invalid frames counted | invalid >= 1 when rate high and seed chosen |
| Queue saturation | outage + bounded queue | no unbounded growth; rejected counter grows | queue depth <= capacity at all samples |
| Deadline pressure | heavy task set + jitter | misses counted, not hidden | matches analytic expectation qualitatively |

## 3. Open questions tracked as research items

- Checkpoint interval vs recovery overhead (experiment `checkpoint-interval`).
- RMS vs EDF under overload with execution-time variability.
- Queue capacity sizing for a given outage duration and downlink budget.
- Cost of SHA-256 checkpoint validation relative to write time.
