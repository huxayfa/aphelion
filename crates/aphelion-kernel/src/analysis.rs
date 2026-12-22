//! Analytical schedulability tests.
//!
//! These are **estimates under the model assumptions** (independent
//! preemptive periodic tasks, constrained deadlines, worst-case execution
//! times, one CPU). They are reported separately from simulated results.

use crate::task::{TaskId, TaskSpec};
use aphelion_core::time::Tick;

/// Total processor utilization `U = sum(C_i / T_i)`.
pub fn utilization(tasks: &[TaskSpec]) -> f64 {
    tasks.iter().map(TaskSpec::utilization).sum()
}

/// Liu & Layland sufficient utilization bound for Rate Monotonic scheduling:
/// `n * (2^(1/n) - 1)`; tends to `ln 2` as `n` grows.
pub fn rm_utilization_bound(n: usize) -> f64 {
    if n == 0 {
        0.0
    } else {
        n as f64 * (2f64.powf(1.0 / n as f64) - 1.0)
    }
}

/// Exact EDF schedulability test for implicit deadlines: `U <= 1`.
pub fn edf_schedulable(tasks: &[TaskSpec]) -> bool {
    utilization(tasks) <= 1.0 + 1e-12
}

/// Worst-case response time of `target` under Rate Monotonic priorities, or
/// `None` if it exceeds its deadline or the iteration does not converge.
pub fn rm_response_time(tasks: &[TaskSpec], target: TaskId) -> Option<Tick> {
    let t = tasks.iter().find(|s| s.id == target)?;
    let hp: Vec<&TaskSpec> = tasks
        .iter()
        .filter(|s| s.period < t.period || (s.period == t.period && s.id < t.id))
        .collect();
    response_time(t, &hp)
}

/// Worst-case response time of `target` under Fixed Priority, or `None` if it
/// exceeds its deadline or the iteration does not converge.
pub fn fp_response_time(tasks: &[TaskSpec], target: TaskId) -> Option<Tick> {
    let t = tasks.iter().find(|s| s.id == target)?;
    let hp: Vec<&TaskSpec> = tasks
        .iter()
        .filter(|s| s.priority > t.priority || (s.priority == t.priority && s.id < t.id))
        .collect();
    response_time(t, &hp)
}

fn response_time(target: &TaskSpec, hp: &[&TaskSpec]) -> Option<Tick> {
    let mut r = target.wcet;
    loop {
        let mut next = target.wcet;
        for j in hp {
            let interference = r.div_ceil(j.period).saturating_mul(j.wcet);
            next = next.saturating_add(interference);
        }
        if next > target.deadline {
            return None;
        }
        if next == r {
            return Some(r);
        }
        r = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::TaskId;
    use aphelion_core::time::ms_to_ticks;

    fn task(id: u16, period_ms: u64, wcet_ms: u64, prio: u8) -> TaskSpec {
        TaskSpec::periodic(id, &format!("t{id}"), period_ms, period_ms, wcet_ms, prio)
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn utilization_sums() {
        let tasks = [task(1, 10, 2, 1), task(2, 20, 5, 2)];
        assert!(close(utilization(&tasks), 0.2 + 0.25));
        assert!(close(utilization(&[]), 0.0));
    }

    #[test]
    fn rm_bound_matches_classical_values() {
        assert!(close(rm_utilization_bound(1), 1.0));
        assert!(close(rm_utilization_bound(2), 0.828_427_124_746_190_1));
        assert!(close(rm_utilization_bound(3), 0.779_763_149_684_619_6));
        assert!(close(rm_utilization_bound(0), 0.0));
        // The bound decreases with n and stays above ln 2.
        let mut previous = rm_utilization_bound(1);
        for n in [2, 3, 10, 100, 1_000] {
            let b = rm_utilization_bound(n);
            assert!(b < previous, "bound must decrease: n={n}");
            assert!(
                b > std::f64::consts::LN_2,
                "bound must exceed ln 2: n={n} b={b}"
            );
            previous = b;
        }
    }

    #[test]
    fn edf_test_is_utilization_based() {
        assert!(edf_schedulable(&[task(1, 10, 3, 1), task(2, 10, 7, 2)]));
        assert!(!edf_schedulable(&[task(1, 10, 6, 1), task(2, 10, 6, 2)]));
    }

    #[test]
    fn rta_for_simple_task_set() {
        // T1 (C=1ms, T=5ms), T2 (C=2ms, T=8ms): R2 = 2 + ceil(R2/5)*1 -> 3ms
        let tasks = [task(1, 5, 1, 2), task(2, 8, 2, 1)];
        assert_eq!(rm_response_time(&tasks, TaskId(1)), Some(ms_to_ticks(1)));
        assert_eq!(rm_response_time(&tasks, TaskId(2)), Some(ms_to_ticks(3)));
    }

    #[test]
    fn rta_detects_unschedulable_set() {
        // T1 (C=2, T=5), T2 (C=4, T=7): U = 0.971..., R2 > 7
        let tasks = [task(1, 5, 2, 2), task(2, 7, 4, 1)];
        assert_eq!(rm_response_time(&tasks, TaskId(2)), None);
        assert!(edf_schedulable(&tasks));
    }

    #[test]
    fn fp_depends_on_assigned_priorities() {
        // Give the long-period task higher priority: T2 is fine, T1 misses.
        let tasks = [task(1, 5, 2, 1), task(2, 7, 4, 9)];
        assert_eq!(fp_response_time(&tasks, TaskId(2)), Some(ms_to_ticks(4)));
        assert_eq!(fp_response_time(&tasks, TaskId(1)), None);
    }

    #[test]
    fn unknown_task_yields_none() {
        assert_eq!(rm_response_time(&[], TaskId(1)), None);
        assert_eq!(fp_response_time(&[task(1, 5, 1, 1)], TaskId(9)), None);
    }
}
