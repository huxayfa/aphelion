//! APHELION ground segment.
//!
//! The ground station receives framed telemetry, validates and decodes it,
//! tracks per-stream sequence state, aggregates metrics and exposes a JSON
//! snapshot. [`http::DashboardServer`] serves that snapshot and a static
//! dashboard. Everything displayed is derived from telemetry actually
//! received (or from ground-side counters) - never from hardcoded demo values.

pub mod http;
pub mod station;

pub use http::{DashboardServer, HttpError};
pub use station::{
    FaultRecord, GroundConfig, GroundStation, HistorySample, LatestHousekeeping, StreamState,
    TaskAggregate,
};
