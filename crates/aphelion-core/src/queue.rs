//! Bounded FIFO queue with explicit overflow policy.
//!
//! The queue never grows beyond its configured capacity. Overflow is a
//! first-class outcome, not an exception:
//!
//! - [`OverflowPolicy::RejectNewest`]: the incoming item is rejected and
//!   counted; the producer can treat this as backpressure.
//! - [`OverflowPolicy::DropOldest`]: the oldest item is evicted and counted to
//!   make room for the newest.
//!
//! Conservation invariant (checked by tests):
//! `accepted == dequeued + dropped_oldest + len`.

use std::collections::VecDeque;

/// What to do when an item is pushed into a full queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverflowPolicy {
    /// Refuse the incoming item.
    RejectNewest,
    /// Evict the oldest item to make room.
    DropOldest,
}

/// Result of a push.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushOutcome {
    /// The item is now in the queue.
    Accepted,
    /// The queue was full and the policy rejected the item.
    Rejected,
}

/// Cumulative counters for a queue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueueStats {
    pub accepted: u64,
    pub rejected: u64,
    pub dropped_oldest: u64,
    pub dequeued: u64,
    pub high_watermark: usize,
}

/// A fixed-capacity FIFO queue.
#[derive(Clone, Debug)]
pub struct BoundedQueue<T> {
    buf: VecDeque<T>,
    capacity: usize,
    policy: OverflowPolicy,
    stats: QueueStats,
}

impl<T> BoundedQueue<T> {
    /// Create a queue. `capacity` must be positive.
    pub fn new(capacity: usize, policy: OverflowPolicy) -> Self {
        assert!(capacity > 0, "queue capacity must be positive");
        Self {
            buf: VecDeque::with_capacity(capacity),
            capacity,
            policy,
            stats: QueueStats::default(),
        }
    }

    /// Push an item, applying the overflow policy when full.
    pub fn push(&mut self, item: T) -> PushOutcome {
        if self.buf.len() == self.capacity {
            match self.policy {
                OverflowPolicy::RejectNewest => {
                    self.stats.rejected += 1;
                    return PushOutcome::Rejected;
                }
                OverflowPolicy::DropOldest => {
                    self.buf.pop_front();
                    self.stats.dropped_oldest += 1;
                }
            }
        }
        self.buf.push_back(item);
        self.stats.accepted += 1;
        self.stats.high_watermark = self.stats.high_watermark.max(self.buf.len());
        PushOutcome::Accepted
    }

    /// Pop the oldest item.
    pub fn pop(&mut self) -> Option<T> {
        let item = self.buf.pop_front();
        if item.is_some() {
            self.stats.dequeued += 1;
        }
        item
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn is_full(&self) -> bool {
        self.buf.len() == self.capacity
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn policy(&self) -> OverflowPolicy {
        self.policy
    }

    pub fn stats(&self) -> QueueStats {
        self.stats
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::SimRng;

    fn check_invariant<T>(q: &BoundedQueue<T>) {
        let s = q.stats();
        assert!(q.len() <= q.capacity());
        assert_eq!(
            s.accepted,
            s.dequeued + s.dropped_oldest + q.len() as u64,
            "conservation invariant violated"
        );
        assert!(s.high_watermark <= q.capacity());
    }

    #[test]
    fn fifo_order() {
        let mut q = BoundedQueue::new(3, OverflowPolicy::RejectNewest);
        assert_eq!(q.push(1), PushOutcome::Accepted);
        assert_eq!(q.push(2), PushOutcome::Accepted);
        assert_eq!(q.pop(), Some(1));
        assert_eq!(q.pop(), Some(2));
        assert_eq!(q.pop(), None);
    }

    #[test]
    fn reject_newest_counts_rejections() {
        let mut q = BoundedQueue::new(2, OverflowPolicy::RejectNewest);
        assert_eq!(q.push(1), PushOutcome::Accepted);
        assert_eq!(q.push(2), PushOutcome::Accepted);
        assert_eq!(q.push(3), PushOutcome::Rejected);
        assert_eq!(q.len(), 2);
        assert_eq!(q.stats().rejected, 1);
        assert_eq!(q.pop(), Some(1));
        check_invariant(&q);
    }

    #[test]
    fn drop_oldest_evicts_head() {
        let mut q = BoundedQueue::new(2, OverflowPolicy::DropOldest);
        q.push(1);
        q.push(2);
        assert_eq!(q.push(3), PushOutcome::Accepted);
        assert_eq!(q.pop(), Some(2));
        assert_eq!(q.pop(), Some(3));
        assert_eq!(q.stats().dropped_oldest, 1);
        check_invariant(&q);
    }

    #[test]
    fn randomized_invariant() {
        let mut rng = SimRng::new(0xA9E1);
        for policy in [OverflowPolicy::RejectNewest, OverflowPolicy::DropOldest] {
            let capacity = 1 + (rng.range(1, 17) as usize);
            let mut q = BoundedQueue::new(capacity, policy);
            for _ in 0..20_000 {
                if rng.chance(0.6) {
                    q.push(rng.next_u64());
                } else {
                    q.pop();
                }
                assert!(q.len() <= capacity);
            }
            check_invariant(&q);
        }
    }
}
