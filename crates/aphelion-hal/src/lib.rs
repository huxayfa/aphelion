//! Hardware abstraction layer.
//!
//! APHELION's upper layers never touch host facilities directly. This crate
//! defines the hardware-independent interfaces and provides host-based
//! implementations used by the simulator and tests:
//!
//! | Interface | Host implementation |
//! |---|---|
//! | [`Clock`] | [`VirtualClock`], [`HostClock`] |
//! | [`Storage`] | [`MemoryStorage`], [`FileStorage`] (atomic replace) |
//! | [`Watchdog`] | [`ManualWatchdog`] |
//! | [`ResourceMonitor`] | [`HostResourceMonitor`], [`FixedResourceMonitor`] |
//! | [`Sensor`] | [`SimulatedSensor`] |
//! | [`ByteLink`] | [`LoopbackLink`] (bounded) |
//!
//! The interfaces are simulator-independent: an embedded target or a socket
//! transport can implement them without changing upper layers.

pub mod clock;
pub mod link;
pub mod resource;
pub mod sensor;
pub mod storage;
pub mod watchdog;

pub use clock::{Clock, HostClock, VirtualClock};
pub use link::{ByteLink, LoopbackLink};
pub use resource::{FixedResourceMonitor, HostResourceMonitor, ResourceMonitor, ResourceSnapshot};
pub use sensor::{Sensor, SensorSample, SimulatedSensor};
pub use storage::{FileStorage, MemoryStorage, Storage};
pub use watchdog::{ManualWatchdog, Watchdog};

use std::fmt;

/// Errors returned by HAL operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HalError {
    /// Underlying I/O failure, with a human-readable cause.
    Io(String),
    /// The requested key does not exist.
    NotFound(String),
    /// The key is syntactically invalid for this backend.
    InvalidKey(String),
    /// A bounded buffer has no room.
    Full { capacity: usize },
    /// A fault was deliberately injected by the test harness.
    Injected(String),
}

impl fmt::Display for HalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HalError::Io(msg) => write!(f, "I/O error: {msg}"),
            HalError::NotFound(key) => write!(f, "not found: {key}"),
            HalError::InvalidKey(key) => write!(f, "invalid key: {key}"),
            HalError::Full { capacity } => write!(f, "capacity exhausted ({capacity} bytes)"),
            HalError::Injected(msg) => write!(f, "injected fault: {msg}"),
        }
    }
}

impl std::error::Error for HalError {}
