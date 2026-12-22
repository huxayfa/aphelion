//! APHELION fault management.
//!
//! Faults are classified, mapped to an explicit recovery action, and recorded
//! with detection time, action, outcome and recovery duration. Records are
//! bounded. Nothing here claims to repair hardware: recovery outcomes describe
//! what the software actually did.

pub mod class;
pub mod health;
pub mod manager;

pub use class::{FaultClass, RecoveryAction, RecoveryOutcome};
pub use health::{ComponentHealth, HealthError, HealthMonitor};
pub use manager::{FaultConfig, FaultCounters, FaultError, FaultManager, FaultRecord};
