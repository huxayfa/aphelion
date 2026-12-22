# ADR 0003: Telemetry Encoding

- **Status:** Accepted
- **Date:** 2026-12-22

## Context

Telemetry must be compact, versioned, validated, and trivially testable across
languages. Candidate encodings: JSON, Protocol Buffers, and a hand-defined
binary format.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| JSON lines | Readable, zero schema code | Fat, no fixed layout, weak validation |
| Protobuf | Schema tooling | Build dependency, opaque wire format, overkill |
| Fixed binary header + typed payloads | Compact, explicit offsets, strict length checks, CCSDS-like flavor | Manual codec code |

## Decision

Use a **custom binary format with a fixed 20-byte header, big-endian fields,
typed payloads, and a CRC-32/ISO-HDLC trailer**. The format is documented in
`docs/telemetry.md` and `docs/system-design.md` §5. Payload schemas are typed
Rust structs implementing `TelemetryPayload` with exact-length decoding.

CRC-32 is implemented in-tree from the standard IEEE polynomial with a
compile-time table, verified against the canonical check value
`crc32("123456789") == 0xCBF43926`.

## Consequences

- Zero serialization dependency; strict decoder with explicit errors.
- Every packet is self-delimiting and corruption-detectable.
- Schema evolution relies on the `version` byte and per-kind payload versions;
  unknown versions are rejected, never guessed.
- CRC is not authentication. Commands and checkpoints use SHA-256/HMAC.
