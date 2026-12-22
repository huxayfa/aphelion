//! Core primitives shared by APHELION subsystems.
//!
//! This crate is intentionally dependency-free. It provides:
//!
//! - mission time types ([`time`]),
//! - a deterministic, non-cryptographic simulation RNG ([`rng`]),
//! - distribution statistics ([`stats`]),
//! - a bounded queue with explicit overflow policy ([`queue`]),
//! - a minimal JSON writer ([`json`]),
//! - leveled logging macros ([`log`]).

pub mod checksum;
pub mod json;
pub mod log;
pub mod queue;
pub mod rng;
pub mod stats;
pub mod time;
