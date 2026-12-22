//! Fault classes and the recovery policy table.

/// Classes of faults the platform can detect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum FaultClass {
    TaskOverrun = 1,
    MissedHeartbeat = 2,
    CheckpointCorrupt = 3,
    QueueSaturation = 4,
    LinkDown = 5,
    StorageFailure = 6,
    ResourceExhaustion = 7,
    FrameCorruption = 8,
}

impl FaultClass {
    pub const ALL: [FaultClass; 8] = [
        FaultClass::TaskOverrun,
        FaultClass::MissedHeartbeat,
        FaultClass::CheckpointCorrupt,
        FaultClass::QueueSaturation,
        FaultClass::LinkDown,
        FaultClass::StorageFailure,
        FaultClass::ResourceExhaustion,
        FaultClass::FrameCorruption,
    ];

    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(FaultClass::TaskOverrun),
            2 => Some(FaultClass::MissedHeartbeat),
            3 => Some(FaultClass::CheckpointCorrupt),
            4 => Some(FaultClass::QueueSaturation),
            5 => Some(FaultClass::LinkDown),
            6 => Some(FaultClass::StorageFailure),
            7 => Some(FaultClass::ResourceExhaustion),
            8 => Some(FaultClass::FrameCorruption),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            FaultClass::TaskOverrun => "task-overrun",
            FaultClass::MissedHeartbeat => "missed-heartbeat",
            FaultClass::CheckpointCorrupt => "checkpoint-corrupt",
            FaultClass::QueueSaturation => "queue-saturation",
            FaultClass::LinkDown => "link-down",
            FaultClass::StorageFailure => "storage-failure",
            FaultClass::ResourceExhaustion => "resource-exhaustion",
            FaultClass::FrameCorruption => "frame-corruption",
        }
    }

    /// Recovery policy applied for this class. See docs/recovery.md.
    pub const fn recovery_action(self) -> RecoveryAction {
        match self {
            FaultClass::TaskOverrun => RecoveryAction::DiscardJob,
            FaultClass::MissedHeartbeat => RecoveryAction::ResetComponent,
            FaultClass::CheckpointCorrupt => RecoveryAction::RestoreCheckpoint,
            FaultClass::QueueSaturation => RecoveryAction::ShedTelemetry,
            FaultClass::LinkDown => RecoveryAction::ReconnectLink,
            FaultClass::StorageFailure => RecoveryAction::Degrade,
            FaultClass::ResourceExhaustion => RecoveryAction::Degrade,
            FaultClass::FrameCorruption => RecoveryAction::None,
        }
    }
}

/// Recovery action selected for a fault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RecoveryAction {
    None = 1,
    DiscardJob = 2,
    RestoreCheckpoint = 3,
    ResetComponent = 4,
    ShedTelemetry = 5,
    ReconnectLink = 6,
    Degrade = 7,
    Escalate = 8,
}

impl RecoveryAction {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn name(self) -> &'static str {
        match self {
            RecoveryAction::None => "none",
            RecoveryAction::DiscardJob => "discard-job",
            RecoveryAction::RestoreCheckpoint => "restore-checkpoint",
            RecoveryAction::ResetComponent => "reset-component",
            RecoveryAction::ShedTelemetry => "shed-telemetry",
            RecoveryAction::ReconnectLink => "reconnect-link",
            RecoveryAction::Degrade => "degrade",
            RecoveryAction::Escalate => "escalate",
        }
    }
}

/// Outcome of a fault-handling attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RecoveryOutcome {
    /// Full recovery to a validated state.
    Recovered = 1,
    /// Continued operation with reduced capability.
    Degraded = 2,
    /// Recovery failed.
    Failed = 3,
    /// Fault detected; no recovery attempted.
    DetectedOnly = 4,
}

impl RecoveryOutcome {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn name(self) -> &'static str {
        match self {
            RecoveryOutcome::Recovered => "recovered",
            RecoveryOutcome::Degraded => "degraded",
            RecoveryOutcome::Failed => "failed",
            RecoveryOutcome::DetectedOnly => "detected-only",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_roundtrip_and_policy() {
        for class in FaultClass::ALL {
            assert_eq!(FaultClass::from_u8(class.as_u8()), Some(class));
            assert!(!class.name().is_empty());
            let _ = class.recovery_action();
        }
        assert_eq!(FaultClass::from_u8(0), None);
        assert_eq!(FaultClass::from_u8(99), None);
        assert_eq!(
            FaultClass::CheckpointCorrupt.recovery_action(),
            RecoveryAction::RestoreCheckpoint
        );
        assert_eq!(
            FaultClass::QueueSaturation.recovery_action(),
            RecoveryAction::ShedTelemetry
        );
    }
}
