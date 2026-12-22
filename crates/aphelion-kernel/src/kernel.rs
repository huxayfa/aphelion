//! Deterministic preemptive scheduling kernel.
//!
//! The kernel is event-driven in mission time: releases, completions,
//! deadline expiries and dispatches are processed in timestamp order. It is a
//! timing *model*, not an RTOS: execution times come from declared WCETs
//! (optionally perturbed by seeded variability) and the host operating system
//! is not involved.
//!
//! Ordering at equal timestamps: completion, release (with overrun discard),
//! deadline expiry, dispatch. Ties between ready jobs use
//! [`Policy::rank_key`], then task id.

use crate::policy::Policy;
use crate::task::{Job, KernelError, TaskId, TaskSpec, TaskState};
use aphelion_core::rng::SimRng;
use aphelion_core::time::Tick;

/// Kernel configuration.
#[derive(Clone, Debug)]
pub struct KernelConfig {
    pub policy: Policy,
    /// Execution-time variability as a percentage of WCET (`0` = exact WCET).
    /// Per-job execution time is uniform in `[C*(1-v), C*(1+v)]`, at least 1 tick.
    pub jitter_percent: u8,
    /// Seed for execution-time variability.
    pub seed: u64,
    /// Maximum number of scheduling trace segments retained.
    pub trace_capacity: usize,
}

impl Default for KernelConfig {
    fn default() -> Self {
        Self {
            policy: Policy::RateMonotonic,
            jitter_percent: 0,
            seed: 1,
            trace_capacity: 4096,
        }
    }
}

/// A scheduling event emitted during [`Kernel::advance_to`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelEvent {
    pub at: Tick,
    pub kind: KernelEventKind,
}

/// Kind of a scheduling event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelEventKind {
    Released {
        task: TaskId,
        job: u64,
    },
    Started {
        task: TaskId,
        job: u64,
    },
    Preempted {
        task: TaskId,
        job: u64,
    },
    Completed {
        task: TaskId,
        job: u64,
        response: Tick,
        exec: Tick,
        missed: bool,
    },
    DeadlineMissed {
        task: TaskId,
        job: u64,
        lateness: Tick,
    },
    Overrun {
        task: TaskId,
        job: u64,
    },
}

/// One interval during which a task held the CPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceSegment {
    pub start: Tick,
    pub end: Tick,
    pub task: TaskId,
}

/// Per-task statistics snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskStats {
    pub id: TaskId,
    pub name: String,
    pub period: Tick,
    pub deadline: Tick,
    pub wcet: Tick,
    pub priority: u8,
    pub utilization: f64,
    pub state: TaskState,
    pub jobs_released: u64,
    pub jobs_completed: u64,
    pub jobs_missed: u64,
    pub jobs_overrun: u64,
    pub preemptions: u64,
    pub total_exec: Tick,
    pub max_response: Tick,
    pub mean_response: f64,
}

/// System statistics snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct KernelStats {
    pub horizon: Tick,
    pub busy: Tick,
    pub idle: Tick,
    /// CPU utilization over the horizon (`busy / horizon`).
    pub utilization: f64,
    pub context_switches: u64,
    pub preemptions: u64,
    pub jobs_released: u64,
    pub jobs_completed: u64,
    pub deadline_misses: u64,
    pub jobs_overrun: u64,
    pub trace_segments: usize,
    pub trace_dropped: u64,
    pub tasks: Vec<TaskStats>,
}

/// Outcome of cancelling a task.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CancellationOutcome {
    pub discarded_ready: bool,
    pub discarded_running: bool,
}

#[derive(Clone, Debug)]
struct TaskControl {
    spec: TaskSpec,
    state: TaskState,
    next_release: Tick,
    next_job_seq: u64,
    active: Option<Job>,
    jobs_released: u64,
    jobs_completed: u64,
    jobs_missed: u64,
    jobs_overrun: u64,
    preemptions: u64,
    total_exec: Tick,
    total_response: u128,
    max_response: Tick,
}

impl TaskControl {
    fn new(spec: TaskSpec) -> Self {
        Self {
            spec,
            state: TaskState::Dormant,
            next_release: 0,
            next_job_seq: 0,
            active: None,
            jobs_released: 0,
            jobs_completed: 0,
            jobs_missed: 0,
            jobs_overrun: 0,
            preemptions: 0,
            total_exec: 0,
            total_response: 0,
            max_response: 0,
        }
    }
}

/// A deterministic single-CPU preemptive scheduler.
#[derive(Debug)]
pub struct Kernel {
    tasks: Vec<TaskControl>,
    policy: Policy,
    now: Tick,
    horizon: Tick,
    running: Option<Job>,
    rng: SimRng,
    jitter_percent: u8,
    trace: Vec<TraceSegment>,
    trace_open: Option<(Tick, TaskId)>,
    trace_capacity: usize,
    trace_dropped: u64,
    busy: Tick,
    context_switches: u64,
    preemptions: u64,
    jobs_released: u64,
    jobs_completed: u64,
    deadline_misses: u64,
    jobs_overrun: u64,
}

impl Kernel {
    /// Build a kernel for a validated task set.
    pub fn new(tasks: Vec<TaskSpec>, config: KernelConfig) -> Result<Self, KernelError> {
        if tasks.is_empty() {
            return Err(KernelError::EmptyTaskSet);
        }
        let mut sorted = tasks;
        sorted.sort_by_key(|t| t.id);
        for (i, t) in sorted.iter().enumerate() {
            t.validate()?;
            if i > 0 && sorted[i - 1].id == t.id {
                return Err(KernelError::DuplicateTask(t.id));
            }
        }
        Ok(Self {
            tasks: sorted.into_iter().map(TaskControl::new).collect(),
            policy: config.policy,
            now: 0,
            horizon: 0,
            running: None,
            rng: SimRng::new(config.seed),
            jitter_percent: config.jitter_percent,
            trace: Vec::new(),
            trace_open: None,
            trace_capacity: config.trace_capacity,
            trace_dropped: 0,
            busy: 0,
            context_switches: 0,
            preemptions: 0,
            jobs_released: 0,
            jobs_completed: 0,
            deadline_misses: 0,
            jobs_overrun: 0,
        })
    }

    /// Current mission time.
    pub fn now(&self) -> Tick {
        self.now
    }

    /// Task specifications in id order.
    pub fn tasks(&self) -> impl Iterator<Item = &TaskSpec> {
        self.tasks.iter().map(|t| &t.spec)
    }

    /// Current state of a task.
    pub fn task_state(&self, id: TaskId) -> Option<TaskState> {
        self.tasks.iter().find(|t| t.spec.id == id).map(|t| t.state)
    }

    /// Scheduling trace (bounded; see `trace_dropped` in the stats).
    pub fn trace(&self) -> &[TraceSegment] {
        &self.trace
    }

    /// Advance mission time to `horizon`, processing every event up to and
    /// including it and invoking `on_event` for each. Safe to call repeatedly
    /// with increasing horizons; calling with an earlier time is a no-op past
    /// `now`.
    pub fn advance_to(&mut self, horizon: Tick, on_event: &mut dyn FnMut(&KernelEvent)) {
        let target = horizon.max(self.now);
        while let Some(t) = self.next_event_time() {
            if t > target {
                break;
            }
            self.advance_clock(t);
            self.process_at(t, on_event);
        }
        self.advance_clock(target);
        self.horizon = self.horizon.max(target);
    }

    /// Cancel a task: no further jobs are released and any active job is
    /// discarded. The CPU is released; dispatch resumes at the next event or
    /// `advance_to` call.
    pub fn cancel(&mut self, id: TaskId) -> Result<CancellationOutcome, KernelError> {
        let idx = self.index_of(id).ok_or(KernelError::UnknownTask(id))?;
        if self.tasks[idx].state == TaskState::Cancelled {
            return Err(KernelError::TaskAlreadyCancelled(id));
        }
        let discarded_ready = self.tasks[idx].active.take().is_some();
        let discarded_running = if self.running.as_ref().is_some_and(|j| j.task == id) {
            self.running = None;
            self.close_trace();
            true
        } else {
            false
        };
        self.tasks[idx].state = TaskState::Cancelled;
        Ok(CancellationOutcome {
            discarded_ready,
            discarded_running,
        })
    }

    /// Snapshot of system and per-task statistics.
    pub fn stats(&self) -> KernelStats {
        let idle = self.horizon.saturating_sub(self.busy);
        KernelStats {
            horizon: self.horizon,
            busy: self.busy,
            idle,
            utilization: if self.horizon > 0 {
                self.busy as f64 / self.horizon as f64
            } else {
                0.0
            },
            context_switches: self.context_switches,
            preemptions: self.preemptions,
            jobs_released: self.jobs_released,
            jobs_completed: self.jobs_completed,
            deadline_misses: self.deadline_misses,
            jobs_overrun: self.jobs_overrun,
            trace_segments: self.trace.len(),
            trace_dropped: self.trace_dropped,
            tasks: self
                .tasks
                .iter()
                .map(|t| TaskStats {
                    id: t.spec.id,
                    name: t.spec.name.clone(),
                    period: t.spec.period,
                    deadline: t.spec.deadline,
                    wcet: t.spec.wcet,
                    priority: t.spec.priority,
                    utilization: t.spec.utilization(),
                    state: t.state,
                    jobs_released: t.jobs_released,
                    jobs_completed: t.jobs_completed,
                    jobs_missed: t.jobs_missed,
                    jobs_overrun: t.jobs_overrun,
                    preemptions: t.preemptions,
                    total_exec: t.total_exec,
                    max_response: t.max_response,
                    mean_response: if t.jobs_completed > 0 {
                        t.total_response as f64 / t.jobs_completed as f64
                    } else {
                        0.0
                    },
                })
                .collect(),
        }
    }

    // -- internals ---------------------------------------------------------

    fn index_of(&self, id: TaskId) -> Option<usize> {
        self.tasks.iter().position(|t| t.spec.id == id)
    }

    fn next_event_time(&self) -> Option<Tick> {
        let mut next: Option<Tick> = None;
        let mut consider = |t: Tick| {
            next = Some(match next {
                Some(n) => n.min(t),
                None => t,
            });
        };
        for task in &self.tasks {
            if task.state != TaskState::Cancelled {
                consider(task.next_release);
            }
            if let Some(job) = &task.active
                && !job.missed
            {
                consider(job.deadline_at);
            }
        }
        if let Some(job) = &self.running {
            consider(self.now + job.remaining);
            if !job.missed {
                consider(job.deadline_at);
            }
        }
        next
    }

    /// Move mission time forward, charging the running job for the elapsed
    /// CPU time it actually consumed.
    fn advance_clock(&mut self, to: Tick) {
        debug_assert!(to >= self.now);
        let dt = to - self.now;
        if dt > 0 {
            if let Some(job) = &mut self.running {
                let ran = job.remaining.min(dt);
                debug_assert!(ran == dt, "advanced past the running job's completion");
                job.remaining -= ran;
                self.busy += ran;
            }
            self.now = to;
        }
    }

    fn process_at(&mut self, at: Tick, on_event: &mut dyn FnMut(&KernelEvent)) {
        debug_assert_eq!(self.now, at);
        self.complete_running(on_event);
        self.release_jobs(on_event);
        self.check_deadlines(on_event);
        self.dispatch(on_event);
    }

    fn release_jobs(&mut self, on_event: &mut dyn FnMut(&KernelEvent)) {
        for idx in 0..self.tasks.len() {
            if self.tasks[idx].state == TaskState::Cancelled {
                continue;
            }
            while self.tasks[idx].next_release <= self.now {
                self.tasks[idx].next_release += self.tasks[idx].spec.period;
                let id = self.tasks[idx].spec.id;

                // Overrun: previous job of this task is still active/running.
                if let Some(old) = self.tasks[idx].active.take() {
                    self.discard_overrun(idx, old, on_event);
                }
                if self.running.as_ref().is_some_and(|j| j.task == id) {
                    self.close_trace();
                    let old = self.running.take().expect("running job checked above");
                    self.discard_overrun(idx, old, on_event);
                }

                let exec = sample_exec(&mut self.rng, self.jitter_percent, &self.tasks[idx].spec);
                let seq = self.tasks[idx].next_job_seq;
                self.tasks[idx].next_job_seq += 1;
                self.tasks[idx].jobs_released += 1;
                self.jobs_released += 1;
                self.tasks[idx].active = Some(Job {
                    sequence: seq,
                    task: id,
                    released_at: self.now,
                    deadline_at: self.now + self.tasks[idx].spec.deadline,
                    exec_time: exec,
                    remaining: exec,
                    started_at: None,
                    finished_at: None,
                    preemptions: 0,
                    missed: false,
                });
                self.tasks[idx].state = TaskState::Ready;
                on_event(&KernelEvent {
                    at: self.now,
                    kind: KernelEventKind::Released { task: id, job: seq },
                });
            }
        }
    }

    fn discard_overrun(&mut self, idx: usize, job: Job, on_event: &mut dyn FnMut(&KernelEvent)) {
        let consumed = job.exec_time - job.remaining;
        self.tasks[idx].total_exec += consumed;
        self.tasks[idx].jobs_overrun += 1;
        self.jobs_overrun += 1;
        if !job.missed && self.now >= job.deadline_at {
            self.tasks[idx].jobs_missed += 1;
            self.deadline_misses += 1;
            on_event(&KernelEvent {
                at: self.now,
                kind: KernelEventKind::DeadlineMissed {
                    task: job.task,
                    job: job.sequence,
                    lateness: self.now - job.deadline_at,
                },
            });
        }
        on_event(&KernelEvent {
            at: self.now,
            kind: KernelEventKind::Overrun {
                task: job.task,
                job: job.sequence,
            },
        });
    }

    fn check_deadlines(&mut self, on_event: &mut dyn FnMut(&KernelEvent)) {
        for idx in 0..self.tasks.len() {
            let mut missed = None;
            if let Some(job) = &mut self.tasks[idx].active
                && !job.missed
                && job.deadline_at <= self.now
            {
                job.missed = true;
                missed = Some((job.task, job.sequence, self.now - job.deadline_at));
            }
            if let Some((task, job, lateness)) = missed {
                self.tasks[idx].jobs_missed += 1;
                self.deadline_misses += 1;
                on_event(&KernelEvent {
                    at: self.now,
                    kind: KernelEventKind::DeadlineMissed {
                        task,
                        job,
                        lateness,
                    },
                });
            }
        }
        if let Some(job) = &mut self.running
            && !job.missed
            && job.deadline_at <= self.now
        {
            job.missed = true;
            let (task, seq, lateness) = (job.task, job.sequence, self.now - job.deadline_at);
            let idx = self.index_of(task).expect("running task exists");
            self.tasks[idx].jobs_missed += 1;
            self.deadline_misses += 1;
            on_event(&KernelEvent {
                at: self.now,
                kind: KernelEventKind::DeadlineMissed {
                    task,
                    job: seq,
                    lateness,
                },
            });
        }
    }

    fn complete_running(&mut self, on_event: &mut dyn FnMut(&KernelEvent)) {
        if !self.running.as_ref().is_some_and(|j| j.remaining == 0) {
            return;
        }
        let mut job = self.running.take().expect("checked above");
        self.close_trace();
        job.finished_at = Some(self.now);
        let response = self.now - job.released_at;
        let missed = job.missed || self.now > job.deadline_at;
        if missed && !job.missed {
            // Defensive: a completion after the deadline without an expiry event.
            job.missed = true;
            self.deadline_misses += 1;
            let idx = self.index_of(job.task).expect("task exists");
            self.tasks[idx].jobs_missed += 1;
            on_event(&KernelEvent {
                at: self.now,
                kind: KernelEventKind::DeadlineMissed {
                    task: job.task,
                    job: job.sequence,
                    lateness: self.now - job.deadline_at,
                },
            });
        }
        let idx = self.index_of(job.task).expect("task exists");
        self.tasks[idx].state = TaskState::Dormant;
        self.tasks[idx].jobs_completed += 1;
        self.tasks[idx].total_exec += job.exec_time;
        self.tasks[idx].total_response += response as u128;
        self.tasks[idx].max_response = self.tasks[idx].max_response.max(response);
        self.jobs_completed += 1;
        on_event(&KernelEvent {
            at: self.now,
            kind: KernelEventKind::Completed {
                task: job.task,
                job: job.sequence,
                response,
                exec: job.exec_time,
                missed,
            },
        });
    }

    fn dispatch(&mut self, on_event: &mut dyn FnMut(&KernelEvent)) {
        let mut best_ready: Option<(usize, (u64, u16, u64))> = None;
        for (idx, tc) in self.tasks.iter().enumerate() {
            if let Some(job) = &tc.active {
                let key = self.policy.rank_key(&tc.spec, job);
                if best_ready.as_ref().is_none_or(|(_, k)| key < *k) {
                    best_ready = Some((idx, key));
                }
            }
        }
        let running_key = self.running.as_ref().map(|job| {
            let idx = self.index_of(job.task).expect("running task exists");
            self.policy.rank_key(&self.tasks[idx].spec, job)
        });

        let Some((idx, key)) = best_ready else {
            return;
        };
        if running_key.is_some_and(|rk| key >= rk) {
            return;
        }

        if let Some(mut current) = self.running.take() {
            self.close_trace();
            current.preemptions += 1;
            self.preemptions += 1;
            let cidx = self.index_of(current.task).expect("task exists");
            self.tasks[cidx].preemptions += 1;
            self.tasks[cidx].state = TaskState::Ready;
            on_event(&KernelEvent {
                at: self.now,
                kind: KernelEventKind::Preempted {
                    task: current.task,
                    job: current.sequence,
                },
            });
            self.tasks[cidx].active = Some(current);
        }

        let job = self.tasks[idx]
            .active
            .take()
            .expect("best ready job exists");
        self.start_job(job, on_event);
    }

    fn start_job(&mut self, mut job: Job, on_event: &mut dyn FnMut(&KernelEvent)) {
        let idx = self.index_of(job.task).expect("task exists");
        if job.started_at.is_none() {
            job.started_at = Some(self.now);
        }
        self.tasks[idx].state = TaskState::Running;
        self.context_switches += 1;
        self.open_trace(job.task);
        on_event(&KernelEvent {
            at: self.now,
            kind: KernelEventKind::Started {
                task: job.task,
                job: job.sequence,
            },
        });
        self.running = Some(job);
    }

    fn open_trace(&mut self, task: TaskId) {
        debug_assert!(self.trace_open.is_none(), "trace already open");
        self.trace_open = Some((self.now, task));
    }

    fn close_trace(&mut self) {
        if let Some((start, task)) = self.trace_open.take()
            && self.now > start
        {
            if self.trace.len() < self.trace_capacity {
                self.trace.push(TraceSegment {
                    start,
                    end: self.now,
                    task,
                });
            } else {
                self.trace_dropped += 1;
            }
        }
    }
}

/// Sample a job execution time: WCET, or uniform in
/// `[C*(1-v), C*(1+v)]` (at least 1 tick) when variability is enabled.
fn sample_exec(rng: &mut SimRng, jitter_percent: u8, spec: &TaskSpec) -> Tick {
    if jitter_percent == 0 {
        return spec.wcet;
    }
    let base = spec.wcet as u128;
    let spread = base * jitter_percent as u128 / 100;
    let lo = base.saturating_sub(spread).max(1);
    let hi = base + spread;
    let span = hi - lo + 1;
    (lo + rng.range(0, span as u64) as u128) as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use aphelion_core::time::ms_to_ticks;

    fn task(id: u16, period_ms: u64, deadline_ms: u64, wcet_ms: u64, prio: u8) -> TaskSpec {
        TaskSpec::periodic(id, &format!("t{id}"), period_ms, deadline_ms, wcet_ms, prio)
    }

    fn run(tasks: Vec<TaskSpec>, policy: Policy, horizon_ms: u64) -> (Kernel, Vec<KernelEvent>) {
        let mut k = Kernel::new(
            tasks,
            KernelConfig {
                policy,
                ..KernelConfig::default()
            },
        )
        .expect("valid tasks");
        let mut events = Vec::new();
        k.advance_to(ms_to_ticks(horizon_ms), &mut |e| events.push(*e));
        (k, events)
    }

    #[test]
    fn single_task_is_scheduled_every_period() {
        let (k, events) = run(vec![task(1, 10, 10, 2, 1)], Policy::RateMonotonic, 100);
        let s = k.stats();
        // Horizon is inclusive: releases at 0, 10, ..., 100 -> 11 jobs.
        assert_eq!(s.jobs_released, 11);
        // The job released exactly at the horizon cannot complete within it.
        assert_eq!(s.jobs_completed, 10);
        assert_eq!(s.deadline_misses, 0);
        assert_eq!(s.busy, ms_to_ticks(20));
        assert_eq!(s.idle, ms_to_ticks(80));
        assert_eq!(s.busy + s.idle, s.horizon);
        assert!(
            events
                .iter()
                .any(|e| matches!(e.kind, KernelEventKind::Completed { .. }))
        );
    }

    #[test]
    fn rejects_invalid_task_sets() {
        assert_eq!(
            Kernel::new(vec![], KernelConfig::default()).unwrap_err(),
            KernelError::EmptyTaskSet
        );
        let dup = vec![task(1, 10, 10, 1, 1), task(1, 20, 20, 1, 1)];
        assert_eq!(
            Kernel::new(dup, KernelConfig::default()).unwrap_err(),
            KernelError::DuplicateTask(TaskId(1))
        );
        let bad = vec![task(1, 10, 20, 1, 1)];
        assert!(matches!(
            Kernel::new(bad, KernelConfig::default()),
            Err(KernelError::InvalidTask { .. })
        ));
        let zero_wcet = vec![task(1, 10, 10, 0, 1)];
        assert!(matches!(
            Kernel::new(zero_wcet, KernelConfig::default()),
            Err(KernelError::InvalidTask { .. })
        ));
    }

    #[test]
    fn rm_schedulable_classic_set() {
        // U = 0.2 + 0.25 + 0.1 = 0.55 < RM bound for 3 tasks
        let tasks = vec![
            task(1, 10, 10, 2, 3),
            task(2, 20, 20, 5, 2),
            task(3, 40, 40, 4, 1),
        ];
        let (k, _) = run(tasks, Policy::RateMonotonic, 400);
        assert_eq!(k.stats().deadline_misses, 0);
    }

    #[test]
    fn rm_misses_where_edf_does_not() {
        // C=(2,4), T=(5,7): U ~ 0.971. RM response-time analysis fails for T2;
        // EDF's utilization test passes. This must be visible in simulation.
        let tasks = vec![task(1, 5, 5, 2, 2), task(2, 7, 7, 4, 1)];
        let (rm, _) = run(tasks.clone(), Policy::RateMonotonic, 700);
        let (edf, _) = run(tasks, Policy::EarliestDeadlineFirst, 700);
        assert!(
            rm.stats().deadline_misses > 0,
            "RM should miss: {:?}",
            rm.stats()
        );
        assert_eq!(
            edf.stats().deadline_misses,
            0,
            "EDF should not miss: {:?}",
            edf.stats()
        );
    }

    #[test]
    fn fixed_priority_respects_priority_field() {
        // T2 (long period, big WCET) gets top priority under FP.
        let tasks = vec![task(1, 5, 5, 2, 1), task(2, 7, 7, 4, 9)];
        let (fp, _) = run(tasks, Policy::FixedPriority, 700);
        let s = fp.stats();
        assert!(
            s.tasks[0].jobs_missed > 0,
            "low-priority T1 should miss: {s:?}"
        );
        assert_eq!(
            s.tasks[1].jobs_missed, 0,
            "high-priority T2 should not miss: {s:?}"
        );
    }

    #[test]
    fn deadline_miss_is_counted_once_per_job() {
        // Severely overloaded: C sums to more than the period.
        let tasks = vec![task(1, 5, 5, 4, 1), task(2, 5, 5, 4, 2)];
        let (k, events) = run(tasks, Policy::RateMonotonic, 200);
        let s = k.stats();
        let miss_events = events
            .iter()
            .filter(|e| matches!(e.kind, KernelEventKind::DeadlineMissed { .. }))
            .count() as u64;
        assert_eq!(s.deadline_misses, miss_events);
        assert_eq!(
            s.tasks[0].jobs_missed + s.tasks[1].jobs_missed,
            s.deadline_misses
        );
        assert!(s.deadline_misses > 0);
    }

    #[test]
    fn preemption_occurs_with_overlapping_priorities() {
        // A long low-priority job is preempted by a short high-priority task.
        let tasks = vec![task(1, 5, 5, 1, 9), task(2, 20, 20, 10, 1)];
        let (k, _) = run(tasks, Policy::FixedPriority, 20);
        assert!(k.stats().preemptions > 0);
    }

    #[test]
    fn jitter_is_seeded_and_changes_misses() {
        let tasks = vec![task(1, 10, 10, 4, 2), task(2, 10, 10, 4, 1)];
        let cfg = |seed| KernelConfig {
            policy: Policy::RateMonotonic,
            jitter_percent: 50,
            seed,
            trace_capacity: 64,
        };
        let mut a = Kernel::new(tasks.clone(), cfg(7)).unwrap();
        let mut b = Kernel::new(tasks.clone(), cfg(7)).unwrap();
        let mut c = Kernel::new(tasks, cfg(8)).unwrap();
        a.advance_to(ms_to_ticks(500), &mut |_| {});
        b.advance_to(ms_to_ticks(500), &mut |_| {});
        c.advance_to(ms_to_ticks(500), &mut |_| {});
        assert_eq!(a.stats(), b.stats());
        assert_ne!(a.stats().tasks[0].total_exec, 0);
        let sa = format!("{:?}", a.stats());
        let sc = format!("{:?}", c.stats());
        assert_ne!(
            sa, sc,
            "different seeds should produce different execution histories"
        );
    }

    #[test]
    fn trace_is_bounded() {
        let tasks = vec![task(1, 5, 5, 2, 2), task(2, 7, 7, 3, 1)];
        let mut k = Kernel::new(
            tasks,
            KernelConfig {
                trace_capacity: 5,
                ..KernelConfig::default()
            },
        )
        .unwrap();
        k.advance_to(ms_to_ticks(1000), &mut |_| {});
        let s = k.stats();
        assert_eq!(s.trace_segments, 5);
        assert!(s.trace_dropped > 0);
        assert!(k.trace().len() <= 5);
        for seg in k.trace() {
            assert!(seg.end >= seg.start);
        }
    }

    #[test]
    fn cancellation_stops_releases_and_running_job() {
        let mut k = Kernel::new(
            vec![task(1, 10, 10, 5, 1), task(2, 10, 10, 1, 2)],
            KernelConfig::default(),
        )
        .unwrap();
        // At t=3ms T2 has run 0-1 and T1 is mid-execution (1-3 of 5ms).
        k.advance_to(ms_to_ticks(3), &mut |_| {});
        let outcome = k.cancel(TaskId(1)).unwrap();
        assert!(outcome.discarded_running, "T1 should be running at t=3ms");
        assert_eq!(k.task_state(TaskId(1)), Some(TaskState::Cancelled));
        k.advance_to(ms_to_ticks(100), &mut |_| {});
        let s = k.stats();
        assert_eq!(s.tasks[0].jobs_released, 1);
        assert_eq!(
            k.cancel(TaskId(1)).unwrap_err(),
            KernelError::TaskAlreadyCancelled(TaskId(1))
        );
        assert_eq!(
            k.cancel(TaskId(9)).unwrap_err(),
            KernelError::UnknownTask(TaskId(9))
        );
        // The other task keeps running.
        assert!(s.tasks[1].jobs_completed >= 9, "{:?}", s.tasks[1]);
    }

    #[test]
    fn state_machine_transitions_are_enforced() {
        let mut k = Kernel::new(
            vec![task(1, 10, 10, 5, 1), task(2, 10, 10, 1, 2)],
            KernelConfig {
                policy: Policy::FixedPriority,
                ..KernelConfig::default()
            },
        )
        .unwrap();
        let states: Vec<TaskState> = k.tasks().map(|t| k.task_state(t.id).unwrap()).collect();
        assert_eq!(states, vec![TaskState::Dormant, TaskState::Dormant]);

        // After 1 ms: T2 (1 ms job) has completed, T1 (5 ms job) is running.
        k.advance_to(ms_to_ticks(1), &mut |_| {});
        let states: Vec<TaskState> = k.tasks().map(|t| k.task_state(t.id).unwrap()).collect();
        assert_eq!(states, vec![TaskState::Running, TaskState::Dormant]);

        // Cancellation is terminal: no later state change is possible.
        k.cancel(TaskId(1)).unwrap();
        k.advance_to(ms_to_ticks(50), &mut |_| {});
        assert_eq!(k.task_state(TaskId(1)), Some(TaskState::Cancelled));
        assert_eq!(k.task_state(TaskId(2)), Some(TaskState::Running));
    }

    #[test]
    fn randomized_invariants_hold() {
        let mut rng = SimRng::new(0x5EED);
        for _case in 0..40 {
            let n = 1 + rng.range(0, 4) as usize;
            let mut tasks = Vec::new();
            for i in 0..n {
                let period = 5 + rng.range(0, 40);
                let deadline = period;
                let wcet = 1 + rng.range(1, period.max(2));
                tasks.push(task(
                    i as u16,
                    period,
                    deadline,
                    wcet.min(deadline),
                    rng.range(0, 10) as u8,
                ));
            }
            let policy = match rng.range(0, 3) {
                0 => Policy::RateMonotonic,
                1 => Policy::EarliestDeadlineFirst,
                _ => Policy::FixedPriority,
            };
            let mut k = Kernel::new(
                tasks,
                KernelConfig {
                    policy,
                    jitter_percent: rng.range(0, 30) as u8,
                    seed: rng.next_u64(),
                    trace_capacity: 128,
                },
            )
            .unwrap();
            k.advance_to(ms_to_ticks(300), &mut |_| {});
            let s = k.stats();
            assert_eq!(s.busy + s.idle, s.horizon);
            assert!(s.busy <= s.horizon);
            assert_eq!(
                s.jobs_released,
                s.tasks.iter().map(|t| t.jobs_released).sum::<u64>()
            );
            assert_eq!(
                s.jobs_completed,
                s.tasks.iter().map(|t| t.jobs_completed).sum::<u64>()
            );
            assert_eq!(
                s.deadline_misses,
                s.tasks.iter().map(|t| t.jobs_missed).sum::<u64>()
            );
            for t in &s.tasks {
                assert!(t.jobs_completed + t.jobs_overrun <= t.jobs_released);
            }
        }
    }
}
