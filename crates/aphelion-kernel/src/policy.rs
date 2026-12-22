//! Scheduling policies.

use crate::task::{Job, TaskSpec};

/// Scheduling policy for the kernel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// Rate Monotonic: shorter period = higher priority.
    RateMonotonic,
    /// Earliest Deadline First: earlier absolute deadline wins.
    EarliestDeadlineFirst,
    /// Fixed Priority: larger `TaskSpec::priority` wins.
    FixedPriority,
}

impl Policy {
    pub const fn as_str(self) -> &'static str {
        match self {
            Policy::RateMonotonic => "rms",
            Policy::EarliestDeadlineFirst => "edf",
            Policy::FixedPriority => "fp",
        }
    }

    /// Parse a CLI-style name (`rms`, `edf`, `fp`).
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "rms" | "rm" | "rate-monotonic" => Some(Policy::RateMonotonic),
            "edf" | "earliest-deadline-first" => Some(Policy::EarliestDeadlineFirst),
            "fp" | "fixed-priority" => Some(Policy::FixedPriority),
            _ => None,
        }
    }

    /// Rank key for a job; lexicographically smaller is better.
    ///
    /// Final tie-breaker is always the per-task job sequence, which is unique
    /// per task, and task id before that, so ordering is total and
    /// deterministic.
    pub fn rank_key(self, spec: &TaskSpec, job: &Job) -> (u64, u16, u64) {
        match self {
            Policy::RateMonotonic => (spec.period, spec.id.0, job.sequence),
            Policy::EarliestDeadlineFirst => (job.deadline_at, spec.id.0, job.sequence),
            Policy::FixedPriority => ((u8::MAX - spec.priority) as u64, spec.id.0, job.sequence),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::TaskId;
    use aphelion_core::time::ms_to_ticks;

    fn spec(id: u16, period_ms: u64, prio: u8) -> TaskSpec {
        TaskSpec {
            id: TaskId(id),
            name: format!("t{id}"),
            period: ms_to_ticks(period_ms),
            deadline: ms_to_ticks(period_ms),
            wcet: ms_to_ticks(1),
            priority: prio,
        }
    }

    fn job(task: TaskId, seq: u64, release: u64, deadline: u64) -> Job {
        Job {
            sequence: seq,
            task,
            released_at: release,
            deadline_at: deadline,
            exec_time: 1,
            remaining: 1,
            started_at: None,
            finished_at: None,
            preemptions: 0,
            missed: false,
        }
    }

    #[test]
    fn parses_names() {
        assert_eq!(Policy::parse("RMS"), Some(Policy::RateMonotonic));
        assert_eq!(Policy::parse("edf"), Some(Policy::EarliestDeadlineFirst));
        assert_eq!(Policy::parse("fp"), Some(Policy::FixedPriority));
        assert_eq!(Policy::parse("bogus"), None);
    }

    #[test]
    fn rms_ranks_shorter_period_first() {
        let short = spec(1, 10, 0);
        let long = spec(2, 20, 0);
        let j = job(TaskId(1), 0, 0, 10);
        assert!(
            Policy::RateMonotonic.rank_key(&short, &j) < Policy::RateMonotonic.rank_key(&long, &j)
        );
    }

    #[test]
    fn edf_ranks_earlier_deadline_first() {
        let s = spec(1, 10, 0);
        let early = job(TaskId(1), 0, 0, 5);
        let late = job(TaskId(1), 1, 0, 9);
        assert!(
            Policy::EarliestDeadlineFirst.rank_key(&s, &early)
                < Policy::EarliestDeadlineFirst.rank_key(&s, &late)
        );
    }

    #[test]
    fn fp_ranks_higher_priority_first() {
        let low = spec(1, 10, 1);
        let high = spec(2, 20, 9);
        let j = job(TaskId(1), 0, 0, 10);
        assert!(
            Policy::FixedPriority.rank_key(&high, &j) < Policy::FixedPriority.rank_key(&low, &j)
        );
    }
}
