//! Task descriptions, jobs, states and kernel errors.

use aphelion_core::time::{Tick, ms_to_ticks};
use std::fmt;

/// Identifier of a task within a kernel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TaskId(pub u16);

impl fmt::Display for TaskId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "T{}", self.0)
    }
}

/// Static description of a periodic task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskSpec {
    pub id: TaskId,
    pub name: String,
    pub period: Tick,
    pub deadline: Tick,
    pub wcet: Tick,
    pub priority: u8,
}

impl TaskSpec {
    /// Build a task from millisecond parameters (convenience for scenarios).
    pub fn periodic(
        id: u16,
        name: &str,
        period_ms: u64,
        deadline_ms: u64,
        wcet_ms: u64,
        priority: u8,
    ) -> Self {
        Self {
            id: TaskId(id),
            name: name.to_string(),
            period: ms_to_ticks(period_ms),
            deadline: ms_to_ticks(deadline_ms),
            wcet: ms_to_ticks(wcet_ms),
            priority,
        }
    }

    /// `C / T` for this task.
    pub fn utilization(&self) -> f64 {
        self.wcet as f64 / self.period as f64
    }

    /// Check the model's assumptions: non-zero period, 1 <= C, and
    /// 0 < D <= T, C <= D.
    pub fn validate(&self) -> Result<(), KernelError> {
        let bad = |reason: &str| {
            Err(KernelError::InvalidTask {
                task: self.id,
                reason: reason.to_string(),
            })
        };
        if self.name.is_empty() {
            return bad("task name must not be empty");
        }
        if self.period == 0 {
            return bad("period must be positive");
        }
        if self.wcet == 0 {
            return bad("wcet must be positive");
        }
        if self.deadline == 0 {
            return bad("deadline must be positive");
        }
        if self.deadline > self.period {
            return bad("deadline must not exceed period (constrained-deadline model)");
        }
        if self.wcet > self.deadline {
            return bad("wcet must not exceed deadline");
        }
        Ok(())
    }
}

/// State of a task in the kernel state machine.
///
/// Allowed transitions:
/// `Dormant -> Ready` (release), `Ready -> Running` (dispatch),
/// `Running -> Ready` (preemption), `Running -> Dormant` (completion),
/// `Dormant | Ready | Running -> Cancelled` (cancellation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskState {
    /// Waiting for the next release.
    Dormant,
    /// A job is released and waiting for the CPU.
    Ready,
    /// A job currently owns the CPU.
    Running,
    /// No further jobs will be released.
    Cancelled,
}

impl TaskState {
    pub const fn as_str(self) -> &'static str {
        match self {
            TaskState::Dormant => "dormant",
            TaskState::Ready => "ready",
            TaskState::Running => "running",
            TaskState::Cancelled => "cancelled",
        }
    }
}

/// One released instance of a task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    /// Per-task monotonically increasing job number (starts at 0).
    pub sequence: u64,
    pub task: TaskId,
    pub released_at: Tick,
    pub deadline_at: Tick,
    /// Execution budget for this job (WCET or jittered sample).
    pub exec_time: Tick,
    /// Budget not yet consumed.
    pub remaining: Tick,
    pub started_at: Option<Tick>,
    pub finished_at: Option<Tick>,
    pub preemptions: u32,
    /// Whether a deadline miss has already been accounted for this job.
    pub missed: bool,
}

impl Job {
    /// Completion time minus release time, once finished.
    pub fn response_time(&self) -> Option<Tick> {
        self.finished_at.map(|f| f - self.released_at)
    }

    /// Signed lateness (finish - deadline) once finished.
    pub fn lateness(&self) -> Option<i64> {
        self.finished_at.map(|f| f as i64 - self.deadline_at as i64)
    }
}

/// Errors from kernel construction and control operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KernelError {
    EmptyTaskSet,
    InvalidTask { task: TaskId, reason: String },
    DuplicateTask(TaskId),
    UnknownTask(TaskId),
    TaskAlreadyCancelled(TaskId),
}

impl fmt::Display for KernelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KernelError::EmptyTaskSet => write!(f, "task set must not be empty"),
            KernelError::InvalidTask { task, reason } => {
                write!(f, "invalid task {task}: {reason}")
            }
            KernelError::DuplicateTask(id) => write!(f, "duplicate task id {id}"),
            KernelError::UnknownTask(id) => write!(f, "unknown task {id}"),
            KernelError::TaskAlreadyCancelled(id) => write!(f, "task {id} is already cancelled"),
        }
    }
}

impl std::error::Error for KernelError {}
