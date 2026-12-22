//! Checkpoint record format.
//!
//! ```text
//! offset size field
//! 0      4    magic "APCK"
//! 4      1    format version
//! 5      1    flags (reserved, must be 0)
//! 6      8    generation (monotonic, big-endian)
//! 14     8    captured_at (mission ticks)
//! 22     4    payload length N
//! 26     N    payload
//! 26+N   4    CRC-32 over bytes [0, 26+N)
//! 30+N   32   SHA-256 over the payload
//! ```
//!
//! The CRC catches accidental corruption of the record; the digest binds the
//! payload content. `flags` is reserved and validated as zero.

use aphelion_core::checksum::crc32_ieee;
use aphelion_core::time::Tick;
use sha2::{Digest, Sha256};

/// Checkpoint magic.
pub const MAGIC: [u8; 4] = *b"APCK";
/// Checkpoint format version.
pub const VERSION: u8 = 1;
/// Fixed header size.
pub const HEADER_LEN: usize = 26;
/// Trailer size (CRC-32 + SHA-256).
pub const TRAILER_LEN: usize = 36;
/// Maximum payload accepted.
pub const MAX_PAYLOAD: usize = 1 << 20;

/// A versioned checkpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    pub version: u8,
    pub generation: u64,
    pub captured_at: Tick,
    pub payload: Vec<u8>,
}

/// Checkpoint encoding/validation errors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckpointError {
    Truncated { needed: usize, available: usize },
    BadMagic([u8; 4]),
    UnsupportedVersion(u8),
    ReservedFlags(u8),
    PayloadTooLarge { len: usize, max: usize },
    LengthMismatch { declared: usize, actual: usize },
    CrcMismatch { expected: u32, actual: u32 },
    DigestMismatch,
}

impl std::fmt::Display for CheckpointError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CheckpointError::Truncated { needed, available } => {
                write!(f, "truncated checkpoint: needed {needed}, have {available}")
            }
            CheckpointError::BadMagic(m) => write!(f, "bad checkpoint magic {m:02X?}"),
            CheckpointError::UnsupportedVersion(v) => {
                write!(f, "unsupported checkpoint version {v}")
            }
            CheckpointError::ReservedFlags(v) => write!(f, "reserved flags must be zero, got {v}"),
            CheckpointError::PayloadTooLarge { len, max } => {
                write!(f, "checkpoint payload too large: {len} > {max}")
            }
            CheckpointError::LengthMismatch { declared, actual } => {
                write!(
                    f,
                    "checkpoint length mismatch: declared {declared}, actual {actual}"
                )
            }
            CheckpointError::CrcMismatch { expected, actual } => {
                write!(
                    f,
                    "checkpoint CRC mismatch: stored 0x{expected:08X}, computed 0x{actual:08X}"
                )
            }
            CheckpointError::DigestMismatch => write!(f, "checkpoint SHA-256 digest mismatch"),
        }
    }
}

impl std::error::Error for CheckpointError {}

impl Checkpoint {
    /// Create a version-1 checkpoint.
    pub fn new(generation: u64, captured_at: Tick, payload: Vec<u8>) -> Self {
        Self {
            version: VERSION,
            generation,
            captured_at,
            payload,
        }
    }

    /// Encode the record.
    pub fn encode(&self) -> Result<Vec<u8>, CheckpointError> {
        if self.version != VERSION {
            return Err(CheckpointError::UnsupportedVersion(self.version));
        }
        if self.payload.len() > MAX_PAYLOAD {
            return Err(CheckpointError::PayloadTooLarge {
                len: self.payload.len(),
                max: MAX_PAYLOAD,
            });
        }
        let mut out = Vec::with_capacity(HEADER_LEN + self.payload.len() + TRAILER_LEN);
        out.extend_from_slice(&MAGIC);
        out.push(self.version);
        out.push(0);
        out.extend_from_slice(&self.generation.to_be_bytes());
        out.extend_from_slice(&self.captured_at.to_be_bytes());
        out.extend_from_slice(&(self.payload.len() as u32).to_be_bytes());
        out.extend_from_slice(&self.payload);
        let crc = crc32_ieee(&out);
        out.extend_from_slice(&crc.to_be_bytes());
        out.extend_from_slice(&Sha256::digest(&self.payload));
        Ok(out)
    }

    /// Decode and fully validate a record.
    pub fn decode(bytes: &[u8]) -> Result<Self, CheckpointError> {
        let minimum = HEADER_LEN + TRAILER_LEN;
        if bytes.len() < minimum {
            return Err(CheckpointError::Truncated {
                needed: minimum,
                available: bytes.len(),
            });
        }
        let mut magic = [0u8; 4];
        magic.copy_from_slice(&bytes[0..4]);
        if magic != MAGIC {
            return Err(CheckpointError::BadMagic(magic));
        }
        let version = bytes[4];
        if version != VERSION {
            return Err(CheckpointError::UnsupportedVersion(version));
        }
        let flags = bytes[5];
        if flags != 0 {
            return Err(CheckpointError::ReservedFlags(flags));
        }
        let generation = u64::from_be_bytes(bytes[6..14].try_into().expect("8 bytes"));
        let captured_at = u64::from_be_bytes(bytes[14..22].try_into().expect("8 bytes"));
        let payload_len = u32::from_be_bytes(bytes[22..26].try_into().expect("4 bytes")) as usize;
        if payload_len > MAX_PAYLOAD {
            return Err(CheckpointError::PayloadTooLarge {
                len: payload_len,
                max: MAX_PAYLOAD,
            });
        }
        let expected_total = HEADER_LEN + payload_len + TRAILER_LEN;
        if bytes.len() != expected_total {
            return Err(CheckpointError::LengthMismatch {
                declared: expected_total,
                actual: bytes.len(),
            });
        }
        let payload_end = HEADER_LEN + payload_len;
        let payload = bytes[HEADER_LEN..payload_end].to_vec();
        let stored_crc = u32::from_be_bytes(
            bytes[payload_end..payload_end + 4]
                .try_into()
                .expect("4 bytes"),
        );
        let computed_crc = crc32_ieee(&bytes[..payload_end]);
        if stored_crc != computed_crc {
            return Err(CheckpointError::CrcMismatch {
                expected: stored_crc,
                actual: computed_crc,
            });
        }
        let stored_digest = &bytes[payload_end + 4..expected_total];
        if stored_digest != Sha256::digest(&payload).as_slice() {
            return Err(CheckpointError::DigestMismatch);
        }
        Ok(Self {
            version,
            generation,
            captured_at,
            payload,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Checkpoint {
        Checkpoint::new(7, 123_456, b"task counters and sequence numbers".to_vec())
    }

    #[test]
    fn roundtrip() {
        let cp = sample();
        let bytes = cp.encode().unwrap();
        assert_eq!(bytes.len(), HEADER_LEN + cp.payload.len() + TRAILER_LEN);
        assert_eq!(Checkpoint::decode(&bytes).unwrap(), cp);
    }

    #[test]
    fn detects_payload_corruption_via_crc() {
        let mut bytes = sample().encode().unwrap();
        bytes[HEADER_LEN] ^= 0xFF;
        assert!(matches!(
            Checkpoint::decode(&bytes),
            Err(CheckpointError::CrcMismatch { .. })
        ));
    }

    #[test]
    fn detects_tampering_even_with_recomputed_crc() {
        let mut bytes = sample().encode().unwrap();
        let payload_end = HEADER_LEN + b"task counters and sequence numbers".len();
        bytes[HEADER_LEN] ^= 0xFF;
        let crc = crc32_ieee(&bytes[..payload_end]);
        bytes[payload_end..payload_end + 4].copy_from_slice(&crc.to_be_bytes());
        assert_eq!(
            Checkpoint::decode(&bytes),
            Err(CheckpointError::DigestMismatch)
        );
    }

    #[test]
    fn rejects_bad_magic_version_and_flags() {
        let bytes = sample().encode().unwrap();

        let mut bad = bytes.clone();
        bad[0] = b'X';
        assert!(matches!(
            Checkpoint::decode(&bad),
            Err(CheckpointError::BadMagic(_))
        ));

        let mut bad = bytes.clone();
        bad[4] = 9;
        assert_eq!(
            Checkpoint::decode(&bad),
            Err(CheckpointError::UnsupportedVersion(9))
        );

        let mut bad = bytes;
        bad[5] = 1;
        assert_eq!(
            Checkpoint::decode(&bad),
            Err(CheckpointError::ReservedFlags(1))
        );
    }

    #[test]
    fn rejects_truncation_and_trailing_bytes() {
        let bytes = sample().encode().unwrap();
        assert!(matches!(
            Checkpoint::decode(&bytes[..10]),
            Err(CheckpointError::Truncated { .. })
        ));
        assert!(matches!(
            Checkpoint::decode(&bytes[..bytes.len() - 1]),
            Err(CheckpointError::LengthMismatch { .. })
        ));
        let mut longer = bytes;
        longer.push(0);
        assert!(matches!(
            Checkpoint::decode(&longer),
            Err(CheckpointError::LengthMismatch { .. })
        ));
    }
}
