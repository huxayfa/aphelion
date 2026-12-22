//! Command verification pipeline: authentication, freshness, idempotency,
//! authorization, replay protection, execution and auditing.

use crate::command::{Command, CommandError, CommandKey, command_def, verify_tag};
use aphelion_core::time::Tick;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Executes a fully verified command. Implemented at the application boundary.
pub trait CommandExecutor {
    /// Perform the command's effect. `Ok(detail)` is recorded as the outcome,
    /// `Err(detail)` marks an execution failure (still cached for idempotency).
    fn execute(&mut self, command: &Command) -> Result<String, String>;
}

/// Verifier configuration.
#[derive(Clone, Copy, Debug)]
pub struct CommandConfig {
    /// How far in the future `issued_at` may be relative to the receiver clock.
    pub max_clock_skew: Tick,
    /// Maximum unexpired nonces remembered.
    pub replay_capacity: usize,
    /// Maximum remembered request-id outcomes.
    pub idempotency_capacity: usize,
    /// How long a request-id outcome is remembered.
    pub idempotency_ttl: Tick,
    /// Maximum audit records retained.
    pub audit_capacity: usize,
}

impl Default for CommandConfig {
    fn default() -> Self {
        Self {
            max_clock_skew: aphelion_core::time::ms_to_ticks(100),
            replay_capacity: 1024,
            idempotency_capacity: 256,
            idempotency_ttl: aphelion_core::time::ms_to_ticks(600_000),
            audit_capacity: 256,
        }
    }
}

/// Classification of an audit record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditResult {
    Executed,
    Duplicate,
    Rejected,
}

impl AuditResult {
    pub const fn name(self) -> &'static str {
        match self {
            AuditResult::Executed => "executed",
            AuditResult::Duplicate => "duplicate",
            AuditResult::Rejected => "rejected",
        }
    }
}

/// One audit entry. Contains no key or tag material by construction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditRecord {
    pub at: Tick,
    pub command_id: Option<u16>,
    pub request_id: Option<u64>,
    pub role: Option<u8>,
    pub result: AuditResult,
    pub detail: String,
}

/// Aggregate audit counters (not bounded by the log capacity).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AuditStats {
    pub executed: u64,
    pub duplicates: u64,
    pub rejected: u64,
}

/// Result of submitting a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandOutcome {
    Executed {
        request_id: u64,
        command_id: u16,
        detail: String,
    },
    Duplicate {
        request_id: u64,
        command_id: u16,
        detail: String,
    },
    Rejected {
        request_id: Option<u64>,
        reason: CommandError,
    },
}

impl CommandOutcome {
    /// Map to a telemetry ack: `(outcome code, detail code)`.
    /// Codes: 1 executed, 2 duplicate, 3 rejected.
    pub fn ack_codes(&self) -> (u8, u32) {
        match self {
            CommandOutcome::Executed { .. } => (1, 0),
            CommandOutcome::Duplicate { .. } => (2, 0),
            CommandOutcome::Rejected { reason, .. } => (3, reason_code(reason)),
        }
    }
}

/// Stable numeric code for a rejection reason (for telemetry).
pub fn reason_code(e: &CommandError) -> u32 {
    match e {
        CommandError::Truncated { .. } => 1,
        CommandError::BadMagic(_) => 2,
        CommandError::UnsupportedVersion(_) => 3,
        CommandError::ParameterTooLong { .. } => 4,
        CommandError::LengthMismatch { .. } => 5,
        CommandError::UnknownRole(_) => 6,
        CommandError::BadTag => 7,
        CommandError::InvalidWindow => 8,
        CommandError::NotYetValid { .. } => 9,
        CommandError::Expired { .. } => 10,
        CommandError::Replay => 11,
        CommandError::ReplayWindowFull => 12,
        CommandError::UnknownCommand(_) => 13,
        CommandError::Unauthorized { .. } => 14,
        CommandError::InvalidParameter { .. } => 15,
        CommandError::ExecutorFailed { .. } => 16,
    }
}

#[derive(Clone, Debug)]
struct CachedOutcome {
    command_id: u16,
    detail: String,
}

#[derive(Debug)]
struct IdempotencyCache {
    capacity: usize,
    ttl: Tick,
    map: BTreeMap<u64, (Tick, CachedOutcome)>,
    order: VecDeque<u64>,
}

impl IdempotencyCache {
    fn new(capacity: usize, ttl: Tick) -> Self {
        assert!(capacity > 0, "idempotency capacity must be positive");
        Self {
            capacity,
            ttl,
            map: BTreeMap::new(),
            order: VecDeque::new(),
        }
    }

    fn purge(&mut self, now: Tick) {
        while let Some(front) = self.order.front().copied() {
            match self.map.get(&front) {
                Some((stored_at, _)) if now.saturating_sub(*stored_at) > self.ttl => {
                    self.order.pop_front();
                    self.map.remove(&front);
                }
                None => {
                    self.order.pop_front();
                }
                _ => break,
            }
        }
    }

    fn get(&mut self, now: Tick, request_id: u64) -> Option<CachedOutcome> {
        self.purge(now);
        self.map.get(&request_id).map(|(_, o)| o.clone())
    }

    fn insert(&mut self, now: Tick, request_id: u64, outcome: CachedOutcome) {
        self.purge(now);
        if !self.map.contains_key(&request_id) {
            while self.map.len() >= self.capacity {
                match self.order.pop_front() {
                    Some(oldest) => {
                        self.map.remove(&oldest);
                    }
                    None => break,
                }
            }
            self.order.push_back(request_id);
        }
        self.map.insert(request_id, (now, outcome));
    }

    fn len(&self) -> usize {
        self.map.len()
    }
}

#[derive(Debug)]
struct ReplayWindow {
    capacity: usize,
    entries: VecDeque<(u64, Tick)>,
    seen: BTreeSet<u64>,
}

impl ReplayWindow {
    fn new(capacity: usize) -> Self {
        assert!(capacity > 0, "replay capacity must be positive");
        Self {
            capacity,
            entries: VecDeque::new(),
            seen: BTreeSet::new(),
        }
    }

    fn purge(&mut self, now: Tick) {
        let seen = &mut self.seen;
        self.entries.retain(|(nonce, expiry)| {
            if *expiry <= now {
                seen.remove(nonce);
                false
            } else {
                true
            }
        });
    }

    fn insert(&mut self, nonce: u64, expiry: Tick, now: Tick) -> Result<(), CommandError> {
        self.purge(now);
        if self.seen.contains(&nonce) {
            return Err(CommandError::Replay);
        }
        if self.seen.len() >= self.capacity {
            return Err(CommandError::ReplayWindowFull);
        }
        self.seen.insert(nonce);
        self.entries.push_back((nonce, expiry));
        Ok(())
    }

    fn len(&self) -> usize {
        self.seen.len()
    }
}

/// Verifies and dispatches commands. Single-owner mutable state; not `Sync`.
pub struct CommandVerifier {
    key: CommandKey,
    config: CommandConfig,
    replay: ReplayWindow,
    idempotency: IdempotencyCache,
    audit: VecDeque<AuditRecord>,
    audit_stats: AuditStats,
}

impl CommandVerifier {
    pub fn new(key: CommandKey, config: CommandConfig) -> Self {
        Self {
            key,
            replay: ReplayWindow::new(config.replay_capacity),
            idempotency: IdempotencyCache::new(config.idempotency_capacity, config.idempotency_ttl),
            audit: VecDeque::new(),
            audit_stats: AuditStats::default(),
            config,
        }
    }

    /// Submit a signed command frame.
    pub fn submit(
        &mut self,
        now: Tick,
        bytes: &[u8],
        executor: &mut dyn CommandExecutor,
    ) -> CommandOutcome {
        let command = match Command::parse(bytes) {
            Ok(c) => c,
            Err(e) => return self.reject(now, None, None, None, e),
        };
        let ids = (
            Some(command.command_id),
            Some(command.request_id),
            Some(command.role.as_u8()),
        );

        // 1. Authentication over every field.
        let signed_len = command.signed_len();
        if !verify_tag(&self.key, &bytes[..signed_len], &bytes[signed_len..]) {
            return self.reject(now, ids.0, ids.1, ids.2, CommandError::BadTag);
        }

        // 2. Freshness.
        if command.expires_at <= command.issued_at {
            return self.reject(now, ids.0, ids.1, ids.2, CommandError::InvalidWindow);
        }
        if command.expires_at < now {
            return self.reject(
                now,
                ids.0,
                ids.1,
                ids.2,
                CommandError::Expired {
                    expires_at: command.expires_at,
                    now,
                },
            );
        }
        if command.issued_at > now.saturating_add(self.config.max_clock_skew) {
            return self.reject(
                now,
                ids.0,
                ids.1,
                ids.2,
                CommandError::NotYetValid {
                    issued_at: command.issued_at,
                    now,
                },
            );
        }

        // 3. Idempotency: an authenticated repeat returns the recorded outcome.
        if let Some(cached) = self.idempotency.get(now, command.request_id) {
            self.push_audit(AuditRecord {
                at: now,
                command_id: ids.0,
                request_id: ids.1,
                role: ids.2,
                result: AuditResult::Duplicate,
                detail: format!("request already processed: {}", cached.detail),
            });
            return CommandOutcome::Duplicate {
                request_id: command.request_id,
                command_id: cached.command_id,
                detail: cached.detail,
            };
        }

        // 4. Registry, authorization, parameters.
        let Some(def) = command_def(command.command_id) else {
            return self.reject(
                now,
                ids.0,
                ids.1,
                ids.2,
                CommandError::UnknownCommand(command.command_id),
            );
        };
        if !def.allowed_roles.contains(&command.role) {
            return self.reject(
                now,
                ids.0,
                ids.1,
                ids.2,
                CommandError::Unauthorized {
                    role: command.role,
                    command_id: command.command_id,
                },
            );
        }
        if let Err(e) = def.param.parse(&command.params) {
            return self.reject(now, ids.0, ids.1, ids.2, e);
        }

        // 5. Replay protection: insert before execution.
        if let Err(e) = self.replay.insert(command.nonce, command.expires_at, now) {
            return self.reject(now, ids.0, ids.1, ids.2, e);
        }

        // 6. Execute.
        match executor.execute(&command) {
            Ok(detail) => {
                self.idempotency.insert(
                    now,
                    command.request_id,
                    CachedOutcome {
                        command_id: command.command_id,
                        detail: detail.clone(),
                    },
                );
                self.push_audit(AuditRecord {
                    at: now,
                    command_id: ids.0,
                    request_id: ids.1,
                    role: ids.2,
                    result: AuditResult::Executed,
                    detail: detail.clone(),
                });
                CommandOutcome::Executed {
                    request_id: command.request_id,
                    command_id: command.command_id,
                    detail,
                }
            }
            Err(detail) => {
                // Cache the failure too: a retry must not re-execute.
                self.idempotency.insert(
                    now,
                    command.request_id,
                    CachedOutcome {
                        command_id: command.command_id,
                        detail: format!("execution failed: {detail}"),
                    },
                );
                self.reject(
                    now,
                    ids.0,
                    ids.1,
                    ids.2,
                    CommandError::ExecutorFailed { detail },
                )
            }
        }
    }

    fn reject(
        &mut self,
        now: Tick,
        command_id: Option<u16>,
        request_id: Option<u64>,
        role: Option<u8>,
        reason: CommandError,
    ) -> CommandOutcome {
        self.push_audit(AuditRecord {
            at: now,
            command_id,
            request_id,
            role,
            result: AuditResult::Rejected,
            detail: reason.to_string(),
        });
        CommandOutcome::Rejected { request_id, reason }
    }

    fn push_audit(&mut self, record: AuditRecord) {
        match record.result {
            AuditResult::Executed => self.audit_stats.executed += 1,
            AuditResult::Duplicate => self.audit_stats.duplicates += 1,
            AuditResult::Rejected => self.audit_stats.rejected += 1,
        }
        if self.audit.len() == self.config.audit_capacity {
            self.audit.pop_front();
        }
        self.audit.push_back(record);
    }

    /// Retained audit records, oldest first.
    pub fn audit_records(&self) -> impl Iterator<Item = &AuditRecord> {
        self.audit.iter()
    }

    /// Aggregate audit counters.
    pub fn audit_stats(&self) -> AuditStats {
        self.audit_stats
    }

    /// Unexpired nonces currently remembered.
    pub fn replay_len(&self) -> usize {
        self.replay.len()
    }

    /// Request outcomes currently remembered.
    pub fn idempotency_len(&self) -> usize {
        self.idempotency.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{
        CMD_ENTER_SAFE_MODE, CMD_REQUEST_HEARTBEAT, CMD_SET_TELEMETRY_PERIOD,
        CMD_TRIGGER_CHECKPOINT, Role,
    };
    use aphelion_core::time::ms_to_ticks;

    #[derive(Default)]
    struct RecordingExecutor {
        calls: Vec<Command>,
    }

    impl CommandExecutor for RecordingExecutor {
        fn execute(&mut self, command: &Command) -> Result<String, String> {
            self.calls.push(command.clone());
            Ok(format!("executed command {}", command.command_id))
        }
    }

    struct FailingExecutor {
        calls: usize,
    }

    impl CommandExecutor for FailingExecutor {
        fn execute(&mut self, _command: &Command) -> Result<String, String> {
            self.calls += 1;
            Err("actuator stuck".to_string())
        }
    }

    fn key() -> CommandKey {
        CommandKey::development_key()
    }

    fn verifier() -> CommandVerifier {
        CommandVerifier::new(key(), CommandConfig::default())
    }

    fn signed(
        command_id: u16,
        request_id: u64,
        role: Role,
        nonce: u64,
        issued: Tick,
        expires: Tick,
        params: Vec<u8>,
    ) -> Vec<u8> {
        Command::new(command_id, request_id, role, nonce, issued, expires, params)
            .sign(&key())
            .unwrap()
    }

    #[test]
    fn valid_command_executes_once() {
        let mut v = verifier();
        let mut ex = RecordingExecutor::default();
        let bytes = signed(
            CMD_REQUEST_HEARTBEAT,
            1,
            Role::Operator,
            10,
            0,
            ms_to_ticks(1_000),
            vec![],
        );
        let outcome = v.submit(0, &bytes, &mut ex);
        assert!(matches!(
            outcome,
            CommandOutcome::Executed { request_id: 1, .. }
        ));
        assert_eq!(ex.calls.len(), 1);
        assert_eq!(v.audit_stats().executed, 1);
        assert_eq!(v.replay_len(), 1);
    }

    #[test]
    fn bad_tag_never_executes() {
        let mut v = verifier();
        let mut ex = RecordingExecutor::default();
        let mut bytes = signed(
            CMD_TRIGGER_CHECKPOINT,
            1,
            Role::Engineer,
            10,
            0,
            1_000,
            vec![],
        );
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        let outcome = v.submit(0, &bytes, &mut ex);
        assert!(matches!(
            outcome,
            CommandOutcome::Rejected {
                reason: CommandError::BadTag,
                ..
            }
        ));
        assert!(ex.calls.is_empty());
        assert_eq!(v.audit_stats().rejected, 1);
        assert_eq!(v.replay_len(), 0);
    }

    #[test]
    fn wrong_key_never_executes() {
        let mut v = verifier();
        let mut ex = RecordingExecutor::default();
        let bytes = Command::new(
            CMD_REQUEST_HEARTBEAT,
            1,
            Role::Operator,
            1,
            0,
            1_000,
            vec![],
        )
        .sign(&CommandKey::from_bytes([9; 32]))
        .unwrap();
        assert!(matches!(
            v.submit(0, &bytes, &mut ex),
            CommandOutcome::Rejected {
                reason: CommandError::BadTag,
                ..
            }
        ));
        assert!(ex.calls.is_empty());
    }

    #[test]
    fn expired_and_not_yet_valid_are_rejected() {
        let mut v = verifier();
        let mut ex = RecordingExecutor::default();
        let expired = signed(
            CMD_REQUEST_HEARTBEAT,
            1,
            Role::Operator,
            1,
            0,
            1_000,
            vec![],
        );
        assert!(matches!(
            v.submit(2_000, &expired, &mut ex),
            CommandOutcome::Rejected {
                reason: CommandError::Expired { .. },
                ..
            }
        ));
        // 200 ms in the future exceeds the 100 ms clock-skew allowance.
        let future = signed(
            CMD_REQUEST_HEARTBEAT,
            2,
            Role::Operator,
            2,
            200_000,
            300_000,
            vec![],
        );
        assert!(matches!(
            v.submit(0, &future, &mut ex),
            CommandOutcome::Rejected {
                reason: CommandError::NotYetValid { .. },
                ..
            }
        ));
        let inverted = signed(
            CMD_REQUEST_HEARTBEAT,
            3,
            Role::Operator,
            3,
            2_000,
            1_000,
            vec![],
        );
        assert!(matches!(
            v.submit(0, &inverted, &mut ex),
            CommandOutcome::Rejected {
                reason: CommandError::InvalidWindow,
                ..
            }
        ));
        assert!(ex.calls.is_empty());
    }

    #[test]
    fn role_authorization_is_enforced() {
        let mut v = verifier();
        let mut ex = RecordingExecutor::default();
        // Only Admin may enter safe mode.
        let bytes = signed(CMD_ENTER_SAFE_MODE, 1, Role::Operator, 1, 0, 1_000, vec![]);
        assert!(matches!(
            v.submit(0, &bytes, &mut ex),
            CommandOutcome::Rejected {
                reason: CommandError::Unauthorized { .. },
                ..
            }
        ));
        assert!(ex.calls.is_empty());
        let bytes = signed(CMD_ENTER_SAFE_MODE, 2, Role::Admin, 2, 0, 1_000, vec![]);
        assert!(matches!(
            v.submit(0, &bytes, &mut ex),
            CommandOutcome::Executed { .. }
        ));
        assert_eq!(ex.calls.len(), 1);
    }

    #[test]
    fn unknown_command_and_invalid_parameters_are_rejected() {
        let mut v = verifier();
        let mut ex = RecordingExecutor::default();
        let unknown = signed(99, 1, Role::Admin, 1, 0, 1_000, vec![]);
        assert!(matches!(
            v.submit(0, &unknown, &mut ex),
            CommandOutcome::Rejected {
                reason: CommandError::UnknownCommand(99),
                ..
            }
        ));
        let bad_param = signed(
            CMD_SET_TELEMETRY_PERIOD,
            2,
            Role::Engineer,
            2,
            0,
            1_000,
            10u32.to_be_bytes().to_vec(), // below the 50 ms minimum
        );
        assert!(matches!(
            v.submit(0, &bad_param, &mut ex),
            CommandOutcome::Rejected {
                reason: CommandError::InvalidParameter { .. },
                ..
            }
        ));
        let short_param = signed(
            CMD_SET_TELEMETRY_PERIOD,
            3,
            Role::Engineer,
            3,
            0,
            1_000,
            vec![0],
        );
        assert!(matches!(
            v.submit(0, &short_param, &mut ex),
            CommandOutcome::Rejected {
                reason: CommandError::InvalidParameter { .. },
                ..
            }
        ));
        assert!(ex.calls.is_empty());
    }

    #[test]
    fn replay_with_new_request_id_is_rejected() {
        let mut v = verifier();
        let mut ex = RecordingExecutor::default();
        let first = signed(
            CMD_REQUEST_HEARTBEAT,
            1,
            Role::Operator,
            77,
            0,
            1_000,
            vec![],
        );
        assert!(matches!(
            v.submit(0, &first, &mut ex),
            CommandOutcome::Executed { .. }
        ));
        let replayed = signed(
            CMD_REQUEST_HEARTBEAT,
            2,
            Role::Operator,
            77,
            0,
            1_000,
            vec![],
        );
        assert!(matches!(
            v.submit(0, &replayed, &mut ex),
            CommandOutcome::Rejected {
                reason: CommandError::Replay,
                ..
            }
        ));
        assert_eq!(ex.calls.len(), 1);
    }

    #[test]
    fn same_request_id_is_idempotent_and_does_not_reexecute() {
        let mut v = verifier();
        let mut ex = RecordingExecutor::default();
        let bytes = signed(
            CMD_TRIGGER_CHECKPOINT,
            42,
            Role::Engineer,
            5,
            0,
            1_000,
            vec![],
        );
        assert!(matches!(
            v.submit(0, &bytes, &mut ex),
            CommandOutcome::Executed { .. }
        ));
        assert!(matches!(
            v.submit(0, &bytes, &mut ex),
            CommandOutcome::Duplicate { request_id: 42, .. }
        ));
        assert_eq!(ex.calls.len(), 1);
        assert_eq!(v.audit_stats().duplicates, 1);
    }

    #[test]
    fn replay_window_is_bounded_and_expires() {
        let mut v = CommandVerifier::new(
            key(),
            CommandConfig {
                replay_capacity: 1,
                ..CommandConfig::default()
            },
        );
        let mut ex = RecordingExecutor::default();
        let a = signed(CMD_REQUEST_HEARTBEAT, 1, Role::Operator, 1, 0, 100, vec![]);
        assert!(matches!(
            v.submit(0, &a, &mut ex),
            CommandOutcome::Executed { .. }
        ));
        let b = signed(CMD_REQUEST_HEARTBEAT, 2, Role::Operator, 2, 0, 200, vec![]);
        assert!(matches!(
            v.submit(50, &b, &mut ex),
            CommandOutcome::Rejected {
                reason: CommandError::ReplayWindowFull,
                ..
            }
        ));
        // After A expires its nonce is purged, so B fits.
        assert!(matches!(
            v.submit(150, &b, &mut ex),
            CommandOutcome::Executed { .. }
        ));
        // A is now expired, which takes precedence over replay.
        assert!(matches!(
            v.submit(150, &a, &mut ex),
            CommandOutcome::Rejected {
                reason: CommandError::Expired { .. },
                ..
            }
        ));
        assert_eq!(ex.calls.len(), 2);
    }

    #[test]
    fn idempotency_eviction_still_cannot_reexecute() {
        let mut v = CommandVerifier::new(
            key(),
            CommandConfig {
                idempotency_capacity: 1,
                ..CommandConfig::default()
            },
        );
        let mut ex = RecordingExecutor::default();
        let a = signed(
            CMD_REQUEST_HEARTBEAT,
            1,
            Role::Operator,
            1,
            0,
            10_000,
            vec![],
        );
        let b = signed(
            CMD_REQUEST_HEARTBEAT,
            2,
            Role::Operator,
            2,
            0,
            10_000,
            vec![],
        );
        v.submit(0, &a, &mut ex);
        v.submit(0, &b, &mut ex);
        // A's outcome was evicted, but its nonce is still in the replay window.
        assert!(matches!(
            v.submit(100, &a, &mut ex),
            CommandOutcome::Rejected {
                reason: CommandError::Replay,
                ..
            }
        ));
        assert_eq!(ex.calls.len(), 2);
        assert_eq!(v.idempotency_len(), 1);
    }

    #[test]
    fn executor_failure_is_cached() {
        let mut v = verifier();
        let mut ex = FailingExecutor { calls: 0 };
        let bytes = signed(
            CMD_REQUEST_HEARTBEAT,
            9,
            Role::Operator,
            9,
            0,
            1_000,
            vec![],
        );
        assert!(matches!(
            v.submit(0, &bytes, &mut ex),
            CommandOutcome::Rejected {
                reason: CommandError::ExecutorFailed { .. },
                ..
            }
        ));
        assert!(matches!(
            v.submit(0, &bytes, &mut ex),
            CommandOutcome::Duplicate { .. }
        ));
        assert_eq!(ex.calls, 1);
    }

    #[test]
    fn audit_log_is_bounded_and_counters_are_not() {
        let mut v = CommandVerifier::new(
            key(),
            CommandConfig {
                audit_capacity: 4,
                ..CommandConfig::default()
            },
        );
        let mut ex = RecordingExecutor::default();
        for i in 0..10 {
            let mut bytes = signed(
                CMD_REQUEST_HEARTBEAT,
                i,
                Role::Operator,
                i,
                0,
                1_000,
                vec![],
            );
            let last = bytes.len() - 1;
            bytes[last] ^= 0xFF;
            v.submit(0, &bytes, &mut ex);
        }
        assert_eq!(v.audit_records().count(), 4);
        assert_eq!(v.audit_stats().rejected, 10);
        assert!(ex.calls.is_empty());
    }

    #[test]
    fn audit_contains_no_key_or_tag_material() {
        let mut v = verifier();
        let mut ex = RecordingExecutor::default();
        let bytes = signed(
            CMD_REQUEST_HEARTBEAT,
            1,
            Role::Operator,
            1,
            0,
            1_000,
            vec![],
        );
        v.submit(0, &bytes, &mut ex);
        let mut tampered = bytes.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0xFF;
        v.submit(0, &tampered, &mut ex);

        let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        let key_hex = hex(&[0x42; 32]);
        let tag_hex = hex(&bytes[bytes.len() - 32..]);
        let dump: String = v
            .audit_records()
            .map(|r| format!("{r:?}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !dump.contains(&key_hex),
            "key material leaked into audit log"
        );
        assert!(
            !dump.contains(&tag_hex),
            "tag material leaked into audit log"
        );
    }

    #[test]
    fn mutated_frames_never_execute_or_panic() {
        let base = signed(
            CMD_TRIGGER_CHECKPOINT,
            5,
            Role::Engineer,
            5,
            0,
            1_000,
            vec![],
        );
        let masks = [0x01u8, 0x80, 0xFF];
        for pos in 0..base.len() {
            for mask in masks {
                let mut bytes = base.clone();
                bytes[pos] ^= mask;
                let mut v = verifier();
                let mut ex = RecordingExecutor::default();
                let _ = v.submit(0, &bytes, &mut ex);
                assert!(
                    ex.calls.is_empty(),
                    "mutated frame executed: pos {pos} mask {mask:#x}"
                );
            }
        }
    }
}
