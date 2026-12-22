//! Per-stream telemetry sequence tracking.
//!
//! Each `(application id, packet kind)` stream carries a wrapping `u32`
//! sequence number. The tracker classifies observations and keeps a bounded
//! window of recently seen numbers to distinguish duplicates from very late
//! packets.
//!
//! Limitations (documented, not hidden): a stream restart (sequence reset to
//! zero) is indistinguishable from a very late packet and is reported as
//! `Late`; callers may explicitly [`SequenceTracker::reset`] on a known
//! restart.

use std::collections::VecDeque;

/// Classification of one observed sequence number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SequenceOutcome {
    /// First observation on this stream.
    First,
    /// Exactly the expected number.
    InOrder,
    /// Ahead of the expected number; `missed` numbers were never observed.
    Gap { missed: u32 },
    /// Repeated number still present in the recent window.
    Duplicate,
    /// Number behind the expected one and outside the recent window: a very
    /// late packet, or a duplicate older than the window, or a stream reset.
    Late,
}

/// Cumulative counters for one stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SequenceStats {
    pub first: u64,
    pub in_order: u64,
    pub gaps: u64,
    pub missed: u64,
    pub duplicates: u64,
    pub late: u64,
    pub resets: u64,
}

/// Tracks one telemetry stream.
#[derive(Clone, Debug)]
pub struct SequenceTracker {
    expected: Option<u32>,
    recent: VecDeque<u32>,
    window: usize,
    stats: SequenceStats,
}

impl Default for SequenceTracker {
    fn default() -> Self {
        Self::new(64)
    }
}

impl SequenceTracker {
    /// Create a tracker with a bounded recent window (must be positive).
    pub fn new(window: usize) -> Self {
        assert!(window > 0, "sequence window must be positive");
        Self {
            expected: None,
            recent: VecDeque::with_capacity(window),
            window,
            stats: SequenceStats::default(),
        }
    }

    /// The next expected sequence number, if any packet was observed.
    pub fn expected(&self) -> Option<u32> {
        self.expected
    }

    /// Cumulative statistics.
    pub fn stats(&self) -> SequenceStats {
        self.stats
    }

    /// Observe a sequence number.
    ///
    /// Wrapping arithmetic is interpreted relative to the expected value, so
    /// streams near `u32::MAX` work correctly as long as the number of
    /// consecutive losses stays below 2^31.
    pub fn observe(&mut self, seq: u32) -> SequenceOutcome {
        let Some(expected) = self.expected else {
            self.expected = Some(seq.wrapping_add(1));
            self.remember(seq);
            self.stats.first += 1;
            return SequenceOutcome::First;
        };
        let diff = seq.wrapping_sub(expected) as i32;
        if diff == 0 {
            self.expected = Some(expected.wrapping_add(1));
            self.remember(seq);
            self.stats.in_order += 1;
            SequenceOutcome::InOrder
        } else if diff > 0 {
            let missed = diff as u32;
            self.expected = Some(seq.wrapping_add(1));
            self.remember(seq);
            self.stats.gaps += 1;
            self.stats.missed += missed as u64;
            SequenceOutcome::Gap { missed }
        } else if self.recent.contains(&seq) {
            self.stats.duplicates += 1;
            SequenceOutcome::Duplicate
        } else {
            self.stats.late += 1;
            SequenceOutcome::Late
        }
    }

    /// Forget stream state (e.g. after a known spacecraft restart).
    pub fn reset(&mut self) {
        self.expected = None;
        self.recent.clear();
        self.stats.resets += 1;
    }

    fn remember(&mut self, seq: u32) {
        if self.recent.len() == self.window {
            self.recent.pop_front();
        }
        self.recent.push_back(seq);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_order_stream() {
        let mut t = SequenceTracker::new(8);
        assert_eq!(t.observe(0), SequenceOutcome::First);
        for seq in 1..100 {
            assert_eq!(t.observe(seq), SequenceOutcome::InOrder);
        }
        let s = t.stats();
        assert_eq!(s.first, 1);
        assert_eq!(s.in_order, 99);
        assert_eq!(s.gaps, 0);
        assert_eq!(t.expected(), Some(100));
    }

    #[test]
    fn gaps_count_missing_numbers() {
        let mut t = SequenceTracker::new(8);
        t.observe(10);
        assert_eq!(t.observe(13), SequenceOutcome::Gap { missed: 2 });
        assert_eq!(t.observe(14), SequenceOutcome::InOrder);
        assert_eq!(t.stats().missed, 2);
        assert_eq!(t.stats().gaps, 1);
    }

    #[test]
    fn duplicates_within_window() {
        let mut t = SequenceTracker::new(8);
        for seq in 0..5 {
            t.observe(seq);
        }
        assert_eq!(t.observe(3), SequenceOutcome::Duplicate);
        assert_eq!(t.stats().duplicates, 1);
    }

    #[test]
    fn old_numbers_are_late_not_duplicate() {
        let mut t = SequenceTracker::new(4);
        for seq in 0..10 {
            t.observe(seq);
        }
        // seq 0 fell out of the window long ago
        assert_eq!(t.observe(0), SequenceOutcome::Late);
        assert_eq!(t.stats().late, 1);
    }

    #[test]
    fn reordering_within_window_is_late() {
        let mut t = SequenceTracker::new(8);
        t.observe(0);
        t.observe(2); // gap: 1 missing
        assert_eq!(t.observe(1), SequenceOutcome::Late);
    }

    #[test]
    fn wraparound_is_in_order() {
        let mut t = SequenceTracker::new(8);
        let start = u32::MAX - 2;
        t.observe(start);
        assert_eq!(t.observe(start + 1), SequenceOutcome::InOrder);
        assert_eq!(t.observe(start + 2), SequenceOutcome::InOrder);
        assert_eq!(t.observe(0), SequenceOutcome::InOrder);
        assert_eq!(t.observe(1), SequenceOutcome::InOrder);
        assert_eq!(t.stats().gaps, 0);
    }

    #[test]
    fn explicit_reset() {
        let mut t = SequenceTracker::new(8);
        t.observe(100);
        t.reset();
        assert_eq!(t.observe(0), SequenceOutcome::First);
        assert_eq!(t.stats().resets, 1);
    }
}
