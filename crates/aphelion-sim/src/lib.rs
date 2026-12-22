//! APHELION end-to-end simulator.
//!
//! Composes the execution kernel, the telemetry pipeline, the unreliable
//! communication link and the ground station in one deterministic loop.
//! See [`scenario`] for the run model and `docs/vertical-slice-01.md` for the
//! slice this implements.

pub mod config;
pub mod scenario;
pub mod state;
pub mod summary;

pub use config::{ScenarioConfig, default_tasks, overload_tasks};
pub use scenario::{
    CommandSummary, FaultSummary, GroundCounters, HostMetrics, PersistenceSummary, RunOptions,
    RunResult, RunSummary, SimError, run, run_with,
};
pub use state::PlatformState;
