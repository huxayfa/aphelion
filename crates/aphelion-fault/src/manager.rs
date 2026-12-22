//! Fault manager: watchdog, health polling, recovery policy, bounded audit log.

use crate::class::{FaultClass, RecoveryAction, RecoveryOutcome};
use crate::health::{HealthError, HealthMonitor};
use aphelion_core::time::Tick;
use aphelion_hal::{ManualWatchdog, Watchdog};
use aphelion_persistence::LoadOutcome;
use std::collections::VecDeque;
use std::fmt;

/// Fault-manager configuration.
#[derive(Clone, Copy, Debug)]
pub struct FaultConfig {
    /// Maximum audit records retained.
    pub log_capacity: usize,
    /// System watchdog timeout.
    pub watchdog_timeout: Tick,
}

impl Default for FaultConfig {
    fn default() -> Self {
        Self {
            log_capacity: 128,
            watchdog_timeout: aphelion_core::time::ms_to_ticks(500),
        }
    }
}

/// One auditable fault-handling record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaultRecord {
    pub class: FaultClass,
    pub detected_at: Tick,
    pub action: RecoveryAction,
    pub outcome: RecoveryOutcome,
    /// Time spent detecting/recovering, as measured by the caller.
    pub recovery_us: Tick,
    pub detail: String,
}

/// Aggregate fault counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FaultCounters {
    pub detected: u64,
    pub recovered: u64,
    pub degraded: u64,
    pub failed: u64,
}

/// Errors from fault operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FaultError {
    Health(HealthError),
}

impl fmt::Display for FaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FaultError::Health(e) => write!(f, "health monitor error: {e}"),
        }
    }
}

impl std::error::Error for FaultError {}

impl From<HealthError> for FaultError {
    fn from(e: HealthError) -> Self {
        FaultError::Health(e)
    }
}

/// Central fault handling state.
#[derive(Debug)]
pub struct FaultManager {
    watchdog: ManualWatchdog,
    watchdog_latched: bool,
    health: HealthMonitor,
    log: VecDeque<FaultRecord>,
    log_capacity: usize,
    counters: FaultCounters,
    per_class: [u64; 9],
}

impl FaultManager {
    pub fn new(config: FaultConfig, now: Tick) -> Self {
        assert!(
            config.log_capacity > 0,
            "fault log capacity must be positive"
        );
        Self {
            watchdog: ManualWatchdog::new(config.watchdog_timeout, now),
            watchdog_latched: false,
            health: HealthMonitor::new(),
            log: VecDeque::new(),
            log_capacity: config.log_capacity,
            counters: FaultCounters::default(),
            per_class: [0; 9],
        }
    }

    /// Kick the system watchdog (call only from a live health path).
    pub fn kick_watchdog(&mut self, now: Tick) {
        self.watchdog.kick(now);
        self.watchdog_latched = false;
    }

    /// Register a monitored component.
    pub fn register_component(&mut self, id: u16, timeout: Tick, now: Tick) {
        self.health.register(id, timeout, now);
    }

    /// Record a component heartbeat.
    pub fn component_heartbeat(&mut self, id: u16, now: Tick) -> Result<(), FaultError> {
        self.health.heartbeat(id, now)?;
        Ok(())
    }

    /// Poll the watchdog and all components, returning newly raised records.
    pub fn poll(&mut self, now: Tick) -> Vec<FaultRecord> {
        let mut records = Vec::new();
        if !self.watchdog_latched && self.watchdog.expired(now) {
            self.watchdog_latched = true;
            records.push(self.record(
                FaultClass::MissedHeartbeat,
                now,
                RecoveryAction::ResetComponent,
                RecoveryOutcome::Degraded,
                0,
                "system watchdog expired".to_string(),
            ));
        }
        let mut expired = Vec::new();
        self.health.poll(now, &mut expired);
        for (id, overdue) in expired {
            records.push(self.record(
                FaultClass::MissedHeartbeat,
                now,
                RecoveryAction::ResetComponent,
                RecoveryOutcome::Degraded,
                0,
                format!("component {id} heartbeat overdue by {overdue} µs"),
            ));
        }
        records
    }

    /// Record the outcome of a checkpoint load: only when some generation was
    /// rejected. Recovery duration is supplied by the caller.
    pub fn record_checkpoint_recovery(
        &mut self,
        now: Tick,
        outcome: &LoadOutcome,
        recovery_us: Tick,
    ) -> Option<FaultRecord> {
        if outcome.rejected.is_empty() {
            return None;
        }
        let restored = outcome
            .checkpoint
            .as_ref()
            .map(|c| c.generation.to_string())
            .unwrap_or_else(|| "none (cold start)".to_string());
        let rejected: Vec<String> = outcome
            .rejected
            .iter()
            .map(|r| format!("{} ({})", r.generation, r.reason))
            .collect();
        Some(self.record(
            FaultClass::CheckpointCorrupt,
            now,
            RecoveryAction::RestoreCheckpoint,
            if outcome.recovered() {
                RecoveryOutcome::Recovered
            } else {
                RecoveryOutcome::Degraded
            },
            recovery_us,
            format!(
                "rejected generations [{}]; restored {restored}",
                rejected.join("; ")
            ),
        ))
    }

    /// Record an arbitrary fault with the configured policy for its class.
    pub fn record_with_policy(
        &mut self,
        class: FaultClass,
        detected_at: Tick,
        outcome: RecoveryOutcome,
        recovery_us: Tick,
        detail: String,
    ) -> FaultRecord {
        self.record(
            class,
            detected_at,
            class.recovery_action(),
            outcome,
            recovery_us,
            detail,
        )
    }

    /// Record a fault. This is the single point where counters and the bounded
    /// log are updated.
    pub fn record(
        &mut self,
        class: FaultClass,
        detected_at: Tick,
        action: RecoveryAction,
        outcome: RecoveryOutcome,
        recovery_us: Tick,
        detail: String,
    ) -> FaultRecord {
        let record = FaultRecord {
            class,
            detected_at,
            action,
            outcome,
            recovery_us,
            detail,
        };
        self.counters.detected += 1;
        match outcome {
            RecoveryOutcome::Recovered => self.counters.recovered += 1,
            RecoveryOutcome::Degraded => self.counters.degraded += 1,
            RecoveryOutcome::Failed => self.counters.failed += 1,
            RecoveryOutcome::DetectedOnly => {}
        }
        self.per_class[class.as_u8() as usize] += 1;
        if self.log.len() == self.log_capacity {
            self.log.pop_front();
        }
        self.log.push_back(record.clone());
        record
    }

    pub fn counters(&self) -> FaultCounters {
        self.counters
    }

    /// Number of records for a class (not limited by the log capacity).
    pub fn count_for(&self, class: FaultClass) -> u64 {
        self.per_class[class.as_u8() as usize]
    }

    pub fn records(&self) -> impl Iterator<Item = &FaultRecord> {
        self.log.iter()
    }

    pub fn last(&self) -> Option<&FaultRecord> {
        self.log.back()
    }

    pub fn retained_records(&self) -> usize {
        self.log.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aphelion_core::time::ms_to_ticks;
    use aphelion_hal::{MemoryStorage, Storage};
    use aphelion_persistence::{Checkpoint, CheckpointStore};

    #[test]
    fn watchdog_expiry_is_reported_once_and_rearmed_by_kick() {
        let mut fm = FaultManager::new(FaultConfig::default(), 0);
        assert!(fm.poll(ms_to_ticks(100)).is_empty());
        let records = fm.poll(ms_to_ticks(500));
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].class, FaultClass::MissedHeartbeat);
        assert!(fm.poll(ms_to_ticks(600)).is_empty(), "latched until kick");
        fm.kick_watchdog(ms_to_ticks(700));
        assert!(fm.poll(ms_to_ticks(1_199)).is_empty());
        assert_eq!(fm.poll(ms_to_ticks(1_200)).len(), 1);
        assert_eq!(fm.counters().detected, 2);
        assert_eq!(fm.counters().degraded, 2);
    }

    #[test]
    fn component_heartbeats_are_monitored() {
        let mut fm = FaultManager::new(FaultConfig::default(), 0);
        fm.register_component(9, ms_to_ticks(50), 0);
        fm.kick_watchdog(ms_to_ticks(999));
        let records = fm.poll(ms_to_ticks(50));
        assert_eq!(records.len(), 1);
        assert!(records[0].detail.contains("component 9"));
        fm.component_heartbeat(9, ms_to_ticks(60)).unwrap();
        fm.kick_watchdog(ms_to_ticks(999));
        assert!(fm.poll(ms_to_ticks(109)).is_empty());
        assert_eq!(fm.poll(ms_to_ticks(110)).len(), 1);
    }

    #[test]
    fn audit_log_is_bounded_but_counters_are_not() {
        let mut fm = FaultManager::new(
            FaultConfig {
                log_capacity: 10,
                ..FaultConfig::default()
            },
            0,
        );
        for i in 0..200 {
            fm.record_with_policy(
                FaultClass::LinkDown,
                i,
                RecoveryOutcome::DetectedOnly,
                0,
                format!("event {i}"),
            );
        }
        assert_eq!(fm.retained_records(), 10);
        assert_eq!(fm.counters().detected, 200);
        assert_eq!(fm.count_for(FaultClass::LinkDown), 200);
        assert!(fm.last().unwrap().detail.contains("199"));
    }

    fn corrupt_newest(store: &CheckpointStore<MemoryStorage>, generation: u64) {
        store
            .storage()
            .store_atomic(&format!("ckpt-{generation:010}"), b"corrupt")
            .unwrap();
    }

    #[test]
    fn checkpoint_recovery_is_audited() {
        let store = CheckpointStore::new(MemoryStorage::new(), "ckpt-", 3);
        store
            .save(&Checkpoint::new(1, 100, b"state-1".to_vec()))
            .unwrap();
        store
            .save(&Checkpoint::new(2, 200, b"state-2".to_vec()))
            .unwrap();
        corrupt_newest(&store, 2);
        let outcome = store.load_latest().unwrap();
        assert!(outcome.recovered());

        let mut fm = FaultManager::new(FaultConfig::default(), 0);
        let record = fm
            .record_checkpoint_recovery(500, &outcome, 123)
            .expect("corruption must be recorded");
        assert_eq!(record.class, FaultClass::CheckpointCorrupt);
        assert_eq!(record.action, RecoveryAction::RestoreCheckpoint);
        assert_eq!(record.outcome, RecoveryOutcome::Recovered);
        assert_eq!(record.recovery_us, 123);
        assert!(record.detail.contains("restored 1"));
        assert_eq!(fm.counters().recovered, 1);
    }

    #[test]
    fn checkpoint_cold_start_is_degraded() {
        let store = CheckpointStore::new(MemoryStorage::new(), "ckpt-", 3);
        store
            .save(&Checkpoint::new(1, 100, b"state".to_vec()))
            .unwrap();
        corrupt_newest(&store, 1);
        let outcome = store.load_latest().unwrap();
        assert!(!outcome.recovered());
        let mut fm = FaultManager::new(FaultConfig::default(), 0);
        let record = fm.record_checkpoint_recovery(0, &outcome, 0).unwrap();
        assert_eq!(record.outcome, RecoveryOutcome::Degraded);
        assert_eq!(fm.counters().degraded, 1);
    }

    #[test]
    fn clean_load_records_nothing() {
        let store = CheckpointStore::new(MemoryStorage::new(), "ckpt-", 3);
        store
            .save(&Checkpoint::new(1, 100, b"state".to_vec()))
            .unwrap();
        let outcome = store.load_latest().unwrap();
        let mut fm = FaultManager::new(FaultConfig::default(), 0);
        assert_eq!(fm.record_checkpoint_recovery(0, &outcome, 0), None);
        assert_eq!(fm.counters().detected, 0);
    }
}
