# ADR 0005: Simulation Kernel

- **Status:** Accepted
- **Date:** 2026-12-22

## Context

Composability across kernel, link, queue, and fault injection could be done
with a priority-queue event loop or a fixed-step loop.

## Options

- **Discrete-event with a global event heap**: minimal work per event, but
  every subsystem must expose its internal events and a global ordering across
  equal timestamps must be specified anyway.
- **Fixed-step loop (1 ms)**: simple composition; each subsystem exposes
  `advance_to(t)`; deterministic ordering documented per step; cost is bounded
  and trivial for the target scenario sizes.

## Decision

Use a **fixed 1 ms step** for the end-to-end simulator. The kernel itself is
event-driven internally and is driven by `advance_to(now)`. Within one step:
kernel events, then link deliveries, then queue drain, then fault injection and
metrics. All task periods are integer multiples of 1 ms; the documented
resolution limit is 1 ms.

## Consequences

- Deterministic and easy to test.
- Sub-millisecond event ordering within the kernel is exact (tick resolution),
  but cross-subsystem ordering is quantized to 1 ms.
- The design does not scale to very long horizons or very high event rates;
  acceptable for experiment durations of seconds to minutes.
