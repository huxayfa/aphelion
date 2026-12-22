//! APHELION execution kernel.
//!
//! A small, single-CPU, preemptive scheduling model for independent periodic
//! tasks with constrained deadlines. It is a *model*: simulated timing uses
//! declared WCETs (optionally perturbed by seeded execution-time
//! variability). It makes no claims about the host operating system.
//!
//! - [`task`]: task descriptions, jobs, states, errors
//! - [`policy`]: Rate-Monotonic, Earliest-Deadline-First, Fixed-Priority
//! - [`kernel`]: deterministic event-driven scheduler with statistics
//! - [`analysis`]: analytical schedulability tests (estimates, not measurements)

pub mod analysis;
pub mod kernel;
pub mod policy;
pub mod task;

pub use analysis::{
    edf_schedulable, fp_response_time, rm_response_time, rm_utilization_bound, utilization,
};
pub use kernel::{
    Kernel, KernelConfig, KernelEvent, KernelEventKind, KernelStats, TaskStats, TraceSegment,
};
pub use policy::Policy;
pub use task::{Job, KernelError, TaskId, TaskSpec, TaskState};
