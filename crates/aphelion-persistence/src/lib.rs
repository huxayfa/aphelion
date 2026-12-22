//! APHELION persistence.
//!
//! Versioned checkpoint records protected by CRC-32 (accidental corruption)
//! and SHA-256 (content integrity), stored through the HAL with atomic
//! replacement, and recovered newest-valid-first. A checkpoint that fails any
//! validation is never accepted.

pub mod checkpoint;
pub mod store;

pub use checkpoint::{Checkpoint, CheckpointError, MAGIC, VERSION};
pub use store::{CheckpointStore, LoadOutcome, PersistenceError, RejectedCheckpoint};
