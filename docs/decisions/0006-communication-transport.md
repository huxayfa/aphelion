# ADR 0006: Communication Transport Model

- **Status:** Accepted
- **Date:** 2026-12-22

## Context

TCP and UDP over localhost would give realism at the socket layer, but the
interesting behaviors (loss, duplication, corruption, outage, reordering) are
hard to inject reproducibly and the results would depend on host scheduling.
The communication subsystem is a *model* of a space link, not a network
service.

## Options

| Option | Reproducible | Fault injection | Realism |
|---|---|---|---|
| TCP sockets | No | Limited | Stream semantics |
| UDP sockets | No | Moderate | Datagram semantics |
| In-process link model | Yes (seeded) | Full | Message semantics |
| Loopback sockets with a shim | Partially | Moderate | Some |

## Decision

Model the link **in-process** over a byte-oriented interface, with a documented
frame format (`SYNC | LEN | PAYLOAD | CRC-32`), a resynchronising stream
decoder, and a seeded `SimulatedLink` supporting delay, jitter, loss,
duplication, corruption, outage windows, and a bounded in-flight capacity. The
HAL keeps a `ByteLink` interface so a socket-backed link could be added without
changing upper layers.

The HTTP dashboard is the only real socket use, on localhost, for
observability.

## Consequences

- Every experiment is exactly repeatable from `(config, seed)`.
- The model captures message-level semantics but not TCP congestion behavior
  or real radio effects.
- Sockets can later implement the same `ByteLink` boundary.
