# ADR 0001: Implementation Language and Build System

- **Status:** Accepted
- **Date:** 2026-12-22

## Context

The execution core must be memory-safe under adversarial inputs (malformed
telemetry, corrupted checkpoints), deterministic where possible, cheap to test,
and credible as a systems-engineering artifact. Candidates: C17 + CMake, Rust +
Cargo.

## Options considered

| Criterion | C + CMake | Rust + Cargo |
|---|---|---|
| Memory safety for parsers/decoders | Manual; attack surface | Compile-time guarantees |
| Bounded buffers and ownership | Convention | Type system + ownership |
| Test framework | CTest + custom harness | Built-in `cargo test` |
| Dependencies | System libs | Cargo lockfile |
| Embedded portability story | Direct | `no_std` possible but not exercised here |
| CI reproducibility | Toolchain-dependent | CI uses the stable toolchain; `Cargo.lock` is committed |

## Decision

Use **Rust (edition 2024)** for all systems components, **Cargo** as the build
system and workspace manager, **Python 3 (stdlib only)** for experiment
orchestration and analysis, and **vanilla HTML/JS** for the dashboard.

## Consequences

- Parsers get fuzzing-friendly panics-free APIs; errors are explicit enums.
- Cargo workspaces enforce the one-way dependency graph between subsystems.
- The project does not demonstrate manual C memory management or embedded
  cross-compilation; that remains future work and is documented as a
  limitation.
- No external Rust dependency is added without an ADR; cryptography is the
  only justified class (established RustCrypto crates).
