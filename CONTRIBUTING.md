# Contributing

APHELION is a research/portfolio project, but it follows the same discipline
as production systems work.

## Ground rules

1. **No unverifiable claims.** Every capability in the README or docs must be
   backed by code, a test, a benchmark or an experiment result. If a
   requirement is infeasible, say so and propose a smaller verifiable scope.
2. **Bounded everything.** Any queue, buffer, cache, log or history you add
   must have a capacity and a documented overflow behavior with counters.
3. **Model vs host separation.** Never present simulated timing as host
   timing or vice versa. Scheduling results are model results.
4. **Crypto is imported, never invented.** Use the established RustCrypto
   crates already in the workspace; the simulation RNG is not a crypto RNG.
5. **No silent test failures.** A failing test is fixed or explicitly
   explained; it is never ignored.

## Workflow

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Keep changes small and verifiable. Add tests next to the code (unit) or in
`crates/*/tests` (integration). If you change a documented interface, update
`docs/system-design.md`; if you make an architectural choice, add an ADR under
`docs/decisions/`.

Experiment results are regenerated, never hand-edited:

```sh
cargo build --release -p aphelion-sim
python3 experiments/run_experiments.py
python3 experiments/analysis.py
```

## Commit messages

Prefer imperative, scoped messages, e.g.:

```text
kernel: count deadline misses exactly once per job
comms: resynchronise after corrupted frame length
docs: add ADR 0007 on cryptography
```
