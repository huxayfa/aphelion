//! Distribution statistics over bounded sample sets.
//!
//! Percentiles use the nearest-rank definition: for `n` sorted samples,
//! `p` is the value at 1-based rank `ceil(p/100 * n)`, clamped to `n`. This is
//! deterministic and documented; with small `n` the p99 equals the maximum.

/// Summary of a set of samples.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SampleStats {
    pub count: usize,
    pub min: u64,
    pub p50: u64,
    pub p95: u64,
    pub p99: u64,
    pub max: u64,
    pub mean: f64,
}

impl SampleStats {
    /// Compute statistics from unsorted samples. Empty input yields the
    /// default (all zeros).
    pub fn from_samples(samples: &[u64]) -> Self {
        if samples.is_empty() {
            return Self::default();
        }
        let mut sorted = samples.to_vec();
        sorted.sort_unstable();
        Self::from_sorted(&sorted)
    }

    /// Compute statistics from sorted samples.
    pub fn from_sorted(sorted: &[u64]) -> Self {
        if sorted.is_empty() {
            return Self::default();
        }
        let n = sorted.len();
        let rank = |p: usize| -> u64 {
            let r = (p * n).div_ceil(100).max(1).min(n);
            sorted[r - 1]
        };
        let sum: u128 = sorted.iter().map(|&v| v as u128).sum();
        Self {
            count: n,
            min: sorted[0],
            p50: rank(50),
            p95: rank(95),
            p99: rank(99),
            max: sorted[n - 1],
            mean: sum as f64 / n as f64,
        }
    }
}

/// Bounded window of samples for latency-style measurements.
///
/// Once full, the newest sample replaces the oldest. `dropped` counts the
/// replaced samples so that a consumer always knows the window is partial.
#[derive(Clone, Debug)]
pub struct SampleWindow {
    samples: Vec<u64>,
    capacity: usize,
    next: usize,
    dropped: u64,
}

impl SampleWindow {
    /// Create a window with a positive capacity.
    pub fn new(capacity: usize) -> Self {
        assert!(capacity > 0, "sample window capacity must be positive");
        Self {
            samples: Vec::with_capacity(capacity),
            capacity,
            next: 0,
            dropped: 0,
        }
    }

    /// Record one sample.
    pub fn record(&mut self, value: u64) {
        if self.samples.len() < self.capacity {
            self.samples.push(value);
        } else {
            self.samples[self.next] = value;
            self.next = (self.next + 1) % self.capacity;
            self.dropped += 1;
        }
    }

    /// Number of retained samples.
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// Whether the window holds no samples.
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Number of samples evicted because the window was full.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Statistics over the retained samples.
    pub fn stats(&self) -> SampleStats {
        SampleStats::from_samples(&self.samples)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_stats_are_default() {
        assert_eq!(SampleStats::from_samples(&[]), SampleStats::default());
    }

    #[test]
    fn nearest_rank_percentiles() {
        let samples: Vec<u64> = (1..=100).collect();
        let s = SampleStats::from_samples(&samples);
        assert_eq!(s.count, 100);
        assert_eq!(s.min, 1);
        assert_eq!(s.p50, 50);
        assert_eq!(s.p95, 95);
        assert_eq!(s.p99, 99);
        assert_eq!(s.max, 100);
        assert!((s.mean - 50.5).abs() < 1e-9);
    }

    #[test]
    fn single_sample() {
        let s = SampleStats::from_samples(&[42]);
        assert_eq!(s.count, 1);
        assert_eq!((s.min, s.p50, s.p95, s.p99, s.max), (42, 42, 42, 42, 42));
    }

    #[test]
    fn unsorted_input_is_handled() {
        let s = SampleStats::from_samples(&[9, 1, 5, 3]);
        assert_eq!(s.min, 1);
        assert_eq!(s.max, 9);
        // sorted [1, 3, 5, 9]; nearest-rank p50 = rank 2 = 3
        assert_eq!(s.p50, 3);
    }

    #[test]
    fn window_is_bounded_and_counts_drops() {
        let mut w = SampleWindow::new(4);
        for v in 0..10 {
            w.record(v);
        }
        assert_eq!(w.len(), 4);
        assert_eq!(w.dropped(), 6);
        let s = w.stats();
        assert_eq!(s.count, 4);
        assert_eq!(s.max, 9);
        assert_eq!(s.min, 6);
    }
}
