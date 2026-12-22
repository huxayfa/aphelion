# ADR 0007: Cryptographic Libraries for Integrity and Authentication

- **Status:** Accepted
- **Date:** 2026-12-22

## Context

APHELION needs content integrity for checkpoints and authenticated commands.
Implementing cryptographic primitives in-tree would be exactly the kind of
mistake this project must not make: subtle, unauditable, and insecure.

## Options

1. **No cryptography**: CRC-32 only. Rejected - CRC is corruption detection,
   not tamper evidence, and commands need authentication.
2. **Hand-written SHA-256/HMAC**: rejected. Not audited, not constant-time,
   high risk of subtle error.
3. **Established RustCrypto crates** (`sha2`, `hmac`): audited, widely used,
   pure Rust, no system dependencies.

## Decision

Use **`sha2`** for SHA-256 (checkpoint digest, command canonicalization) and
**`hmac`** for HMAC-SHA256 command authentication. Tag comparison uses the
`hmac` crate's constant-time verification, not `==` on byte slices.

Dependencies are pinned in `Cargo.lock`. The simulation RNG (`SplitMix64`) is
explicitly non-cryptographic and is never used for keys, nonces, or tags.

## Consequences

- Two small, well-maintained dependencies instead of zero.
- Cryptographic code is not written or reviewed by this project; the threat
  model states that assumption.
- Key management (provisioning, rotation) is out of scope and documented as a
  residual risk.
