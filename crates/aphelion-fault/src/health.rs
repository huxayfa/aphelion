//! Per-component heartbeat tracking.

use aphelion_core::time::Tick;
use std::collections::BTreeMap;
use std::fmt;

/// Health of one monitored component.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComponentHealth {
    pub id: u16,
    pub timeout: Tick,
    pub last_heartbeat: Tick,
    /// True after an expiry was reported, until the next heartbeat.
    pub latched: bool,
}

impl ComponentHealth {
    /// Whether the component is expired at `now` (regardless of latching).
    pub fn expired(&self, now: Tick) -> bool {
        now >= self.last_heartbeat.saturating_add(self.timeout)
    }
}

/// Errors from health operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HealthError {
    UnknownComponent(u16),
}

impl fmt::Display for HealthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HealthError::UnknownComponent(id) => write!(f, "unknown component {id}"),
        }
    }
}

impl std::error::Error for HealthError {}

/// Tracks heartbeats of named components against per-component timeouts.
#[derive(Debug, Default)]
pub struct HealthMonitor {
    components: BTreeMap<u16, ComponentHealth>,
}

impl HealthMonitor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register (or re-register) a component with a timeout and an initial
    /// heartbeat at `now`.
    pub fn register(&mut self, id: u16, timeout: Tick, now: Tick) {
        assert!(timeout > 0, "component timeout must be positive");
        self.components.insert(
            id,
            ComponentHealth {
                id,
                timeout,
                last_heartbeat: now,
                latched: false,
            },
        );
    }

    /// Record a heartbeat and clear any latch.
    pub fn heartbeat(&mut self, id: u16, now: Tick) -> Result<(), HealthError> {
        match self.components.get_mut(&id) {
            Some(c) => {
                c.last_heartbeat = c.last_heartbeat.max(now);
                c.latched = false;
                Ok(())
            }
            None => Err(HealthError::UnknownComponent(id)),
        }
    }

    /// Collect newly expired components into `out` as `(id, overdue ticks)`.
    /// Each expiry is reported once; a heartbeat re-arms it.
    pub fn poll(&mut self, now: Tick, out: &mut Vec<(u16, Tick)>) {
        for c in self.components.values_mut() {
            if !c.latched && c.expired(now) {
                c.latched = true;
                out.push((c.id, now - (c.last_heartbeat + c.timeout)));
            }
        }
    }

    pub fn component(&self, id: u16) -> Option<&ComponentHealth> {
        self.components.get(&id)
    }

    pub fn len(&self) -> usize {
        self.components.len()
    }

    pub fn is_empty(&self) -> bool {
        self.components.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aphelion_core::time::ms_to_ticks;

    #[test]
    fn expiry_is_latched_until_heartbeat() {
        let mut hm = HealthMonitor::new();
        hm.register(1, ms_to_ticks(100), 0);
        let mut out = Vec::new();

        hm.poll(ms_to_ticks(99), &mut out);
        assert!(out.is_empty());

        hm.poll(ms_to_ticks(100), &mut out);
        assert_eq!(out, vec![(1, 0)]);

        out.clear();
        hm.poll(ms_to_ticks(250), &mut out);
        assert!(out.is_empty(), "latched expiry must not repeat");

        hm.heartbeat(1, ms_to_ticks(300)).unwrap();
        hm.poll(ms_to_ticks(399), &mut out);
        assert!(out.is_empty());
        hm.poll(ms_to_ticks(400), &mut out);
        assert_eq!(out, vec![(1, 0)]);
    }

    #[test]
    fn overdue_duration_is_reported() {
        let mut hm = HealthMonitor::new();
        hm.register(7, 10, 0);
        let mut out = Vec::new();
        hm.poll(25, &mut out);
        assert_eq!(out, vec![(7, 15)]);
    }

    #[test]
    fn unknown_component_errors() {
        let mut hm = HealthMonitor::new();
        assert_eq!(hm.heartbeat(3, 0), Err(HealthError::UnknownComponent(3)));
        hm.register(3, 5, 0);
        assert_eq!(hm.len(), 1);
        assert!(hm.heartbeat(3, 1).is_ok());
    }
}
