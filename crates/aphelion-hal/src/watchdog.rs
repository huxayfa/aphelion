//! Watchdog abstraction.
//!
//! A watchdog expires when it has not been kicked within its timeout. The
//! time base is supplied by the caller (mission ticks), so the abstraction is
//! independent of any particular clock implementation.

use aphelion_core::time::Tick;

/// A kickable watchdog with an explicit timeout.
pub trait Watchdog: Send {
    /// Record a health signal at mission time `now`.
    fn kick(&mut self, now: Tick);
    /// Whether the watchdog has expired at mission time `now`.
    fn expired(&self, now: Tick) -> bool;
    /// Configured timeout in ticks.
    fn timeout(&self) -> Tick;
}

/// Deterministic software watchdog for simulation and tests.
///
/// Expiry semantics: expired at `now` iff `now >= last_kick + timeout`.
#[derive(Clone, Debug)]
pub struct ManualWatchdog {
    timeout: Tick,
    last_kick: Tick,
}

impl ManualWatchdog {
    /// Create a watchdog that already has one kick at `now`.
    pub fn new(timeout: Tick, now: Tick) -> Self {
        assert!(timeout > 0, "watchdog timeout must be positive");
        Self {
            timeout,
            last_kick: now,
        }
    }

    /// Mission time of the last kick.
    pub fn last_kick(&self) -> Tick {
        self.last_kick
    }
}

impl Watchdog for ManualWatchdog {
    fn kick(&mut self, now: Tick) {
        self.last_kick = now;
    }

    fn expired(&self, now: Tick) -> bool {
        now >= self.last_kick.saturating_add(self.timeout)
    }

    fn timeout(&self) -> Tick {
        self.timeout
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expires_at_deadline() {
        let mut wd = ManualWatchdog::new(100, 0);
        assert!(!wd.expired(99));
        assert!(wd.expired(100));
        assert!(wd.expired(101));
        wd.kick(50);
        assert!(!wd.expired(149));
        assert!(wd.expired(150));
    }

    #[test]
    fn kick_backdates_safely() {
        let mut wd = ManualWatchdog::new(10, 5);
        wd.kick(5);
        assert!(!wd.expired(14));
        assert!(wd.expired(15));
    }
}
