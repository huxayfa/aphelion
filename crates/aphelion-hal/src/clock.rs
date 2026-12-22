//! Clocks.

use aphelion_core::time::Tick;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// A monotonic time source in mission ticks (1 µs).
pub trait Clock: Send + Sync {
    /// Current mission time.
    fn now(&self) -> Tick;
    /// Advertised resolution in ticks (conservative, not aspirational).
    fn resolution(&self) -> Tick;
}

/// A clock that only moves when the simulation advances it.
///
/// Clones share the same underlying value, so the simulator loop and the
/// components reading time observe one consistent mission clock.
#[derive(Clone, Debug, Default)]
pub struct VirtualClock {
    now: Arc<AtomicU64>,
}

impl VirtualClock {
    pub fn new(start: Tick) -> Self {
        Self {
            now: Arc::new(AtomicU64::new(start)),
        }
    }

    /// Set mission time (monotonicity is the caller's contract).
    pub fn set(&self, t: Tick) {
        self.now.store(t, Ordering::SeqCst);
    }

    /// Advance by `delta` ticks and return the new time.
    pub fn advance(&self, delta: Tick) -> Tick {
        self.now.fetch_add(delta, Ordering::SeqCst) + delta
    }
}

impl Clock for VirtualClock {
    fn now(&self) -> Tick {
        self.now.load(Ordering::SeqCst)
    }

    fn resolution(&self) -> Tick {
        1
    }
}

/// Wall-clock time since construction, in ticks.
///
/// The host clock has no guaranteed resolution or monotonic accuracy beyond
/// what the OS provides; [`Clock::resolution`] reports a conservative 1 ms.
#[derive(Debug)]
pub struct HostClock {
    origin: Instant,
}

impl HostClock {
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for HostClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for HostClock {
    fn now(&self) -> Tick {
        self.origin.elapsed().as_micros() as Tick
    }

    fn resolution(&self) -> Tick {
        1_000
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_clock_moves_only_when_advanced() {
        let clock = VirtualClock::new(100);
        assert_eq!(clock.now(), 100);
        assert_eq!(clock.advance(50), 150);
        assert_eq!(clock.now(), 150);
        clock.set(1_000);
        assert_eq!(clock.now(), 1_000);
        assert_eq!(clock.resolution(), 1);
    }

    #[test]
    fn virtual_clock_clones_share_state() {
        let a = VirtualClock::new(0);
        let b = a.clone();
        a.advance(10);
        assert_eq!(b.now(), 10);
    }

    #[test]
    fn host_clock_is_monotonic_enough() {
        let clock = HostClock::new();
        let a = clock.now();
        let b = clock.now();
        assert!(b >= a);
        assert_eq!(clock.resolution(), 1_000);
    }
}
