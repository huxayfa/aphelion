# APHELION — Spaceborne Computing Platform

> A fault-tolerant computing platform for spacecraft and remote autonomous payloads.

**Domain:** Space systems  
**Status:** Research prototype - host-based simulation implemented and tested  
**Project number:** 01 of 10

## About

APHELION explores how constrained onboard computers can execute critical workloads predictably, preserve state across faults, and communicate reliably with ground systems. The initial implementation is a host-executable simulator with hardware-facing interfaces designed for later evaluation on an embedded target.

## Core subsystems

- A small real-time kernel or kernel-like execution core with bounded scheduling behavior.
- A telemetry pipeline with typed packets, timestamps, validation, and bounded queues.
- A command-dispatch subsystem with authentication, authorization, range checks, and auditable outcomes.
- A fault-management layer for watchdogs, health monitoring, checkpointing, and controlled recovery.
- A hardware abstraction layer for timers, storage, communication links, and sensor interfaces.
- A fault-injection harness for dropped messages, delayed tasks, corrupted state, and resource exhaustion.

## Engineering approach

Build the system incrementally from explicit interfaces and testable components. Keep the first version runnable in a simulator or emulator where practical. Document the target architecture, assumptions, invariants, failure modes, and known limitations. Prefer small measurable milestones over broad feature claims.

## Validation goals

- Task response-time bounds and deadline-miss rates.
- Recovery time and state consistency after injected faults.
- Telemetry loss, queue occupancy, and end-to-end latency.
- Memory footprint and CPU utilization under representative workloads.

## Initial implementation direction

Use C or Rust for low-level components where appropriate, with Python or shell scripts only for test harnesses, tooling, and reproducible experiments. Keep hardware-specific code behind narrow interfaces. Add unit tests, integration tests, fault-injection tests, and benchmark scripts alongside each subsystem. Select the exact language, target, and build system after writing the first architecture note.

## Scope and limitations

Not flight software and not suitable for spacecraft deployment without formal assurance, hardware qualification, radiation testing, and domain review.

## Suggested repository structure

```text
aphelion/
├── ABOUT.md
├── docs/          # architecture, design decisions, threat/failure models
├── src/           # implementation
├── tests/         # unit, integration, and fault-injection tests
├── tools/         # build, debug, and experiment tooling
├── benchmarks/    # reproducible performance experiments
└── experiments/  # dated results and research notes
```

## First milestone

1. Write a one-page architecture note that defines the target, interfaces, invariants, and non-goals.
2. Build the smallest end-to-end vertical slice in a simulator or emulator.
3. Add automated tests for normal operation and at least one failure mode.
4. Publish reproducible build and test instructions with measured baseline results.

---

This document describes a project proposal. Capabilities should only be added to the resume after they have been implemented, tested, and supported by evidence.
