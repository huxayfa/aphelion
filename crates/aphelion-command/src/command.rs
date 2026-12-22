//! Command frame, roles, parameter schemas and the command registry.
//!
//! Wire format (big-endian):
//!
//! ```text
//! offset size field
//! 0      4    magic "APCM"
//! 4      1    version (1)
//! 5      2    command id
//! 7      8    request id
//! 15     1    role
//! 16     8    nonce
//! 24     8    issued_at   (mission ticks)
//! 32     8    expires_at  (mission ticks)
//! 40     2    parameter length N
//! 42     N    parameters
//! 42+N   32   HMAC-SHA256 over bytes [0, 42+N)
//! ```
//!
//! The HMAC covers every field including the parameters, so any modification
//! invalidates the tag.

use aphelion_core::time::Tick;
use aphelion_telemetry::{Reader, Writer};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::fmt;

const MAGIC: [u8; 4] = *b"APCM";
const VERSION: u8 = 1;
const HEADER_LEN: usize = 42;
const TAG_LEN: usize = 32;
const MAX_PARAMS: usize = 256;

/// Command id: set the housekeeping telemetry period.
pub const CMD_SET_TELEMETRY_PERIOD: u16 = 1;
/// Command id: force a checkpoint.
pub const CMD_TRIGGER_CHECKPOINT: u16 = 2;
/// Command id: enter safe mode.
pub const CMD_ENTER_SAFE_MODE: u16 = 3;
/// Command id: emit a heartbeat immediately.
pub const CMD_REQUEST_HEARTBEAT: u16 = 4;

/// Role of the commanding operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Role {
    Operator = 1,
    Engineer = 2,
    Admin = 3,
}

impl Role {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Role::Operator),
            2 => Some(Role::Engineer),
            3 => Some(Role::Admin),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Role::Operator => "operator",
            Role::Engineer => "engineer",
            Role::Admin => "admin",
        }
    }
}

/// Parameter schema for a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamSpec {
    /// No parameters (empty payload).
    None,
    /// One big-endian u32 in `[min, max]`.
    U32 { min: u32, max: u32 },
}

impl ParamSpec {
    pub const fn len(self) -> usize {
        match self {
            ParamSpec::None => 0,
            ParamSpec::U32 { .. } => 4,
        }
    }

    /// Whether the command takes no parameters.
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Validate and, for u32 parameters, return the value.
    pub fn parse(self, params: &[u8]) -> Result<Option<u32>, CommandError> {
        if params.len() != self.len() {
            return Err(CommandError::InvalidParameter {
                detail: format!(
                    "expected {} parameter bytes, got {}",
                    self.len(),
                    params.len()
                ),
            });
        }
        match self {
            ParamSpec::None => Ok(None),
            ParamSpec::U32 { min, max } => {
                let mut r = Reader::new(params);
                let value = r.u32().map_err(|_| CommandError::InvalidParameter {
                    detail: "parameter truncated".to_string(),
                })?;
                if value < min || value > max {
                    return Err(CommandError::InvalidParameter {
                        detail: format!("value {value} outside [{min}, {max}]"),
                    });
                }
                Ok(Some(value))
            }
        }
    }
}

/// Static definition of a supported command.
#[derive(Clone, Copy, Debug)]
pub struct CommandDef {
    pub id: u16,
    pub name: &'static str,
    pub allowed_roles: &'static [Role],
    pub param: ParamSpec,
}

static TELEMETRY_PERIOD_ROLES: [Role; 2] = [Role::Engineer, Role::Admin];
static CHECKPOINT_ROLES: [Role; 3] = [Role::Operator, Role::Engineer, Role::Admin];
static SAFE_MODE_ROLES: [Role; 1] = [Role::Admin];
static HEARTBEAT_ROLES: [Role; 3] = [Role::Operator, Role::Engineer, Role::Admin];

const COMMANDS: [CommandDef; 4] = [
    CommandDef {
        id: CMD_SET_TELEMETRY_PERIOD,
        name: "set-telemetry-period",
        allowed_roles: &TELEMETRY_PERIOD_ROLES,
        param: ParamSpec::U32 {
            min: 50,
            max: 60_000,
        },
    },
    CommandDef {
        id: CMD_TRIGGER_CHECKPOINT,
        name: "trigger-checkpoint",
        allowed_roles: &CHECKPOINT_ROLES,
        param: ParamSpec::None,
    },
    CommandDef {
        id: CMD_ENTER_SAFE_MODE,
        name: "enter-safe-mode",
        allowed_roles: &SAFE_MODE_ROLES,
        param: ParamSpec::None,
    },
    CommandDef {
        id: CMD_REQUEST_HEARTBEAT,
        name: "request-heartbeat",
        allowed_roles: &HEARTBEAT_ROLES,
        param: ParamSpec::None,
    },
];

/// Look up a command definition by id.
pub fn command_def(id: u16) -> Option<&'static CommandDef> {
    COMMANDS.iter().find(|c| c.id == id)
}

/// A parsed command frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub version: u8,
    pub command_id: u16,
    pub request_id: u64,
    pub role: Role,
    pub nonce: u64,
    pub issued_at: Tick,
    pub expires_at: Tick,
    pub params: Vec<u8>,
}

/// Errors from command parsing, authentication and verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandError {
    Truncated { needed: usize, available: usize },
    BadMagic([u8; 4]),
    UnsupportedVersion(u8),
    ParameterTooLong { len: usize, max: usize },
    LengthMismatch { declared: usize, actual: usize },
    UnknownRole(u8),
    BadTag,
    InvalidWindow,
    NotYetValid { issued_at: Tick, now: Tick },
    Expired { expires_at: Tick, now: Tick },
    Replay,
    ReplayWindowFull,
    UnknownCommand(u16),
    Unauthorized { role: Role, command_id: u16 },
    InvalidParameter { detail: String },
    ExecutorFailed { detail: String },
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommandError::Truncated { needed, available } => {
                write!(f, "truncated command: needed {needed}, have {available}")
            }
            CommandError::BadMagic(m) => write!(f, "bad command magic {m:02X?}"),
            CommandError::UnsupportedVersion(v) => write!(f, "unsupported command version {v}"),
            CommandError::ParameterTooLong { len, max } => {
                write!(f, "parameters too long: {len} > {max}")
            }
            CommandError::LengthMismatch { declared, actual } => {
                write!(
                    f,
                    "command length mismatch: declared {declared}, actual {actual}"
                )
            }
            CommandError::UnknownRole(r) => write!(f, "unknown role {r}"),
            CommandError::BadTag => write!(f, "authentication tag rejected"),
            CommandError::InvalidWindow => write!(f, "invalid validity window"),
            CommandError::NotYetValid { issued_at, now } => {
                write!(f, "command not yet valid: issued {issued_at}, now {now}")
            }
            CommandError::Expired { expires_at, now } => {
                write!(f, "command expired at {expires_at}, now {now}")
            }
            CommandError::Replay => write!(f, "nonce replayed"),
            CommandError::ReplayWindowFull => write!(f, "replay window full of unexpired nonces"),
            CommandError::UnknownCommand(id) => write!(f, "unknown command id {id}"),
            CommandError::Unauthorized { role, command_id } => {
                write!(
                    f,
                    "role {} not authorized for command {command_id}",
                    role.name()
                )
            }
            CommandError::InvalidParameter { detail } => write!(f, "invalid parameter: {detail}"),
            CommandError::ExecutorFailed { detail } => write!(f, "executor failed: {detail}"),
        }
    }
}

impl std::error::Error for CommandError {}

/// HMAC key. Debug output is redacted and the bytes are zeroed on drop.
#[derive(Clone)]
pub struct CommandKey {
    bytes: [u8; 32],
}

impl CommandKey {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self { bytes }
    }

    /// A fixed, public key for development and tests. Never use in operations.
    pub fn development_key() -> Self {
        Self::from_bytes([0x42; 32])
    }

    fn as_slice(&self) -> &[u8] {
        &self.bytes
    }
}

impl fmt::Debug for CommandKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CommandKey(<redacted>)")
    }
}

impl Drop for CommandKey {
    fn drop(&mut self) {
        self.bytes.fill(0);
    }
}

impl Command {
    /// Build an unsigned command.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        command_id: u16,
        request_id: u64,
        role: Role,
        nonce: u64,
        issued_at: Tick,
        expires_at: Tick,
        params: Vec<u8>,
    ) -> Self {
        Self {
            version: VERSION,
            command_id,
            request_id,
            role,
            nonce,
            issued_at,
            expires_at,
            params,
        }
    }

    /// Canonical unsigned encoding.
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, CommandError> {
        if self.params.len() > MAX_PARAMS {
            return Err(CommandError::ParameterTooLong {
                len: self.params.len(),
                max: MAX_PARAMS,
            });
        }
        let mut w = Writer::with_capacity(HEADER_LEN + self.params.len());
        w.bytes(&MAGIC);
        w.u8(self.version);
        w.u16(self.command_id);
        w.u64(self.request_id);
        w.u8(self.role.as_u8());
        w.u64(self.nonce);
        w.u64(self.issued_at);
        w.u64(self.expires_at);
        w.u16(self.params.len() as u16);
        w.bytes(&self.params);
        Ok(w.into_vec())
    }

    /// Canonical encoding followed by the HMAC-SHA256 tag.
    pub fn sign(&self, key: &CommandKey) -> Result<Vec<u8>, CommandError> {
        let mut bytes = self.canonical_bytes()?;
        let tag = compute_tag(key, &bytes)?;
        bytes.extend_from_slice(&tag);
        Ok(bytes)
    }

    /// Parse a signed command frame (structure only; the tag is checked by
    /// the verifier).
    pub fn parse(bytes: &[u8]) -> Result<Self, CommandError> {
        let minimum = HEADER_LEN + TAG_LEN;
        if bytes.len() < minimum {
            return Err(CommandError::Truncated {
                needed: minimum,
                available: bytes.len(),
            });
        }
        let mut magic = [0u8; 4];
        magic.copy_from_slice(&bytes[0..4]);
        if magic != MAGIC {
            return Err(CommandError::BadMagic(magic));
        }
        let mut r = Reader::new(&bytes[4..]);
        let version = r.u8().map_err(map_codec)?;
        if version != VERSION {
            return Err(CommandError::UnsupportedVersion(version));
        }
        let command_id = r.u16().map_err(map_codec)?;
        let request_id = r.u64().map_err(map_codec)?;
        let role_byte = r.u8().map_err(map_codec)?;
        let role = Role::from_u8(role_byte).ok_or(CommandError::UnknownRole(role_byte))?;
        let nonce = r.u64().map_err(map_codec)?;
        let issued_at = r.u64().map_err(map_codec)?;
        let expires_at = r.u64().map_err(map_codec)?;
        let param_len = r.u16().map_err(map_codec)? as usize;
        if param_len > MAX_PARAMS {
            return Err(CommandError::ParameterTooLong {
                len: param_len,
                max: MAX_PARAMS,
            });
        }
        let expected_total = HEADER_LEN + param_len + TAG_LEN;
        if bytes.len() != expected_total {
            return Err(CommandError::LengthMismatch {
                declared: expected_total,
                actual: bytes.len(),
            });
        }
        let params = r.bytes(param_len).map_err(map_codec)?.to_vec();
        Ok(Self {
            version,
            command_id,
            request_id,
            role,
            nonce,
            issued_at,
            expires_at,
            params,
        })
    }

    /// Length of the signed portion (header + parameters).
    pub fn signed_len(&self) -> usize {
        HEADER_LEN + self.params.len()
    }
}

fn map_codec(_e: aphelion_telemetry::TelemetryError) -> CommandError {
    // The reader is bounded by the length checks above; a codec error here
    // means the frame is structurally truncated.
    CommandError::Truncated {
        needed: HEADER_LEN,
        available: 0,
    }
}

/// Compute an HMAC-SHA256 tag over `data`.
pub fn compute_tag(key: &CommandKey, data: &[u8]) -> Result<[u8; 32], CommandError> {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(key.as_slice()).map_err(|_| CommandError::BadTag)?;
    mac.update(data);
    let bytes = mac.finalize().into_bytes();
    let mut tag = [0u8; 32];
    tag.copy_from_slice(&bytes);
    Ok(tag)
}

/// Constant-time tag verification using the `hmac` crate.
pub fn verify_tag(key: &CommandKey, data: &[u8], tag: &[u8]) -> bool {
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(key.as_slice()) else {
        return false;
    };
    mac.update(data);
    mac.verify_slice(tag).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Command {
        Command::new(
            CMD_TRIGGER_CHECKPOINT,
            77,
            Role::Engineer,
            1234,
            1_000,
            5_000,
            Vec::new(),
        )
    }

    #[test]
    fn sign_and_parse_roundtrip() {
        let cmd = sample();
        let key = CommandKey::development_key();
        let bytes = cmd.sign(&key).unwrap();
        assert_eq!(bytes.len(), HEADER_LEN + TAG_LEN);
        assert_eq!(Command::parse(&bytes).unwrap(), cmd);
        assert!(verify_tag(
            &key,
            &bytes[..cmd.signed_len()],
            &bytes[cmd.signed_len()..]
        ));
    }

    #[test]
    fn parse_rejects_structural_errors() {
        let key = CommandKey::development_key();
        let bytes = sample().sign(&key).unwrap();

        let mut bad_magic = bytes.clone();
        bad_magic[0] = b'X';
        assert!(matches!(
            Command::parse(&bad_magic),
            Err(CommandError::BadMagic(_))
        ));

        let mut bad_version = bytes.clone();
        bad_version[4] = 9;
        assert!(matches!(
            Command::parse(&bad_version),
            Err(CommandError::UnsupportedVersion(9))
        ));

        let mut bad_role = bytes.clone();
        bad_role[15] = 9;
        assert!(matches!(
            Command::parse(&bad_role),
            Err(CommandError::UnknownRole(9))
        ));

        assert!(matches!(
            Command::parse(&bytes[..20]),
            Err(CommandError::Truncated { .. })
        ));

        let mut longer = bytes.clone();
        longer.push(0);
        assert!(matches!(
            Command::parse(&longer),
            Err(CommandError::LengthMismatch { .. })
        ));
    }

    #[test]
    fn parameter_specs_validate() {
        let spec = ParamSpec::U32 { min: 10, max: 20 };
        assert_eq!(spec.len(), 4);
        assert_eq!(spec.parse(&10u32.to_be_bytes()).unwrap(), Some(10));
        assert_eq!(spec.parse(&20u32.to_be_bytes()).unwrap(), Some(20));
        assert!(spec.parse(&9u32.to_be_bytes()).is_err());
        assert!(spec.parse(&21u32.to_be_bytes()).is_err());
        assert!(spec.parse(&[0, 0]).is_err());
        assert_eq!(ParamSpec::None.parse(&[]).unwrap(), None);
        assert!(ParamSpec::None.parse(&[1]).is_err());
    }

    #[test]
    fn registry_and_roles() {
        assert_eq!(
            command_def(CMD_ENTER_SAFE_MODE).unwrap().name,
            "enter-safe-mode"
        );
        assert!(command_def(999).is_none());
        assert_eq!(Role::from_u8(3), Some(Role::Admin));
        assert_eq!(Role::from_u8(0), None);
    }

    #[test]
    fn key_debug_is_redacted() {
        let key = CommandKey::development_key();
        assert_eq!(format!("{key:?}"), "CommandKey(<redacted>)");
    }

    #[test]
    fn tag_is_key_dependent() {
        let cmd = sample();
        let a = cmd.sign(&CommandKey::from_bytes([1; 32])).unwrap();
        let b = cmd.sign(&CommandKey::from_bytes([2; 32])).unwrap();
        assert_ne!(a, b);
        let key = CommandKey::from_bytes([1; 32]);
        assert!(!verify_tag(
            &key,
            &b[..cmd.signed_len()],
            &b[cmd.signed_len()..]
        ));
    }
}
