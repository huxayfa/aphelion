//! APHELION command and control.
//!
//! A command is a signed frame carrying command id, request id, role, nonce,
//! issue/expiry times and parameters. The verifier:
//!
//! 1. parses strictly (magic, version, exact length),
//! 2. verifies HMAC-SHA256 in constant time (via the `hmac` crate),
//! 3. checks freshness (not-yet-valid / expired / invalid window),
//! 4. resolves idempotency by request id,
//! 5. authorizes the role and validates parameters,
//! 6. checks the nonce against a bounded replay window,
//! 7. executes and records the outcome.
//!
//! Every submission produces an audit record that never contains key or tag
//! material. See docs/threat-model.md for assumptions and residual risks.

pub mod command;
pub mod verifier;

pub use command::{
    CMD_ENTER_SAFE_MODE, CMD_REQUEST_HEARTBEAT, CMD_SET_TELEMETRY_PERIOD, CMD_TRIGGER_CHECKPOINT,
    Command, CommandError, CommandKey, ParamSpec, Role, command_def,
};
pub use verifier::{
    AuditRecord, AuditResult, AuditStats, CommandConfig, CommandExecutor, CommandOutcome,
    CommandVerifier,
};
