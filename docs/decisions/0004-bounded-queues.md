# ADR 0004: Bounded Queues and Backpressure

- **Status:** Accepted
- **Date:** 2026-12-22

## Context

An onboard telemetry pipeline has strictly finite memory. Under link outages
the producer can outrun the consumer; the system must choose a policy instead
of growing without bound.

## Options

1. **Unbounded in-memory queue** - never drops, eventually exhausts memory.
   Rejected.
2. **Bounded queue, reject newest** - preserves audit order, signals
   backpressure to the producer, newest data lost.
3. **Bounded queue, drop oldest** - keeps the freshest data, loses history.
4. **Persistent queue** - survives restart but adds storage wear and latency.
   Deferred.

## Decision

Implement a `BoundedQueue<T>` with fixed capacity and a selectable
`OverflowPolicy::{RejectNewest, DropOldest}`. The telemetry pipeline uses
`RejectNewest` so that rejection is visible to the producer and counted as
backpressure; experiments may compare policies. All counters are exposed:
accepted, rejected, dropped-oldest, dequeued, high-watermark.

Conservation invariant (tested): `accepted == dequeued + dropped_oldest + len`.

## Consequences

- Memory is provably bounded by `capacity * size_of::<T>()`.
- Loss is never silent: every rejection appears in telemetry/ground metrics.
- Persistent queues and priority-aware queues remain future work.
