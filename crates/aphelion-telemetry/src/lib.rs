//! APHELION telemetry.
//!
//! A compact, versioned, CRC-protected packet format with typed payloads and
//! per-stream sequence tracking. See `docs/telemetry.md` for the wire format.

pub mod codec;
pub mod packet;
pub mod payload;
pub mod sequence;

pub use codec::{Reader, Writer, crc32_ieee};
pub use packet::{HEADER_LEN, MAGIC, MAX_PAYLOAD, Packet, PacketKind, VERSION};
pub use payload::{
    CommandAckPayload, FaultEventPayload, HeartbeatPayload, MetricPayload, TaskEventPayload,
    TelemetryPayload,
};
pub use sequence::{SequenceOutcome, SequenceStats, SequenceTracker};

use std::fmt;

/// Errors produced by telemetry encoding, decoding and validation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TelemetryError {
    /// The input ended before a field could be read.
    Truncated { needed: usize, available: usize },
    /// Header magic did not match.
    BadMagic(u16),
    /// Packet format version is not supported.
    UnsupportedVersion(u8),
    /// Packet kind byte is not a known kind.
    UnknownPacketKind(u8),
    /// Declared payload exceeds the format limit.
    PayloadTooLarge { len: usize, max: usize },
    /// Total length does not match the declared payload length.
    LengthMismatch { declared: usize, actual: usize },
    /// CRC check failed.
    CrcMismatch { expected: u32, actual: u32 },
    /// Typed payload requested for the wrong packet kind.
    KindMismatch {
        expected: PacketKind,
        actual: PacketKind,
    },
    /// Payload contents failed validation.
    InvalidPayload { kind: PacketKind, reason: String },
    /// A numeric field is outside its documented range.
    InvalidValue { field: &'static str, value: u64 },
}

impl fmt::Display for TelemetryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TelemetryError::Truncated { needed, available } => {
                write!(
                    f,
                    "truncated input: needed {needed} bytes, have {available}"
                )
            }
            TelemetryError::BadMagic(m) => write!(f, "bad magic 0x{m:04X}"),
            TelemetryError::UnsupportedVersion(v) => write!(f, "unsupported version {v}"),
            TelemetryError::UnknownPacketKind(k) => write!(f, "unknown packet kind {k}"),
            TelemetryError::PayloadTooLarge { len, max } => {
                write!(f, "payload too large: {len} > {max}")
            }
            TelemetryError::LengthMismatch { declared, actual } => {
                write!(f, "length mismatch: declared {declared}, actual {actual}")
            }
            TelemetryError::CrcMismatch { expected, actual } => {
                write!(
                    f,
                    "crc mismatch: expected 0x{expected:08X}, computed 0x{actual:08X}"
                )
            }
            TelemetryError::KindMismatch { expected, actual } => {
                write!(f, "kind mismatch: expected {expected:?}, got {actual:?}")
            }
            TelemetryError::InvalidPayload { kind, reason } => {
                write!(f, "invalid {kind:?} payload: {reason}")
            }
            TelemetryError::InvalidValue { field, value } => {
                write!(f, "invalid value for {field}: {value}")
            }
        }
    }
}

impl std::error::Error for TelemetryError {}
