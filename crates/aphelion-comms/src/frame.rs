//! Frame format and encoder.
//!
//! ```text
//! SYNC(4) = 1A CF FC 1D | LEN(u16, big-endian) | PAYLOAD | CRC-32(LEN || PAYLOAD)
//! ```
//!
//! The sync marker allows a receiver to resynchronise after arbitrary
//! corruption; the length allows framing in a byte stream; the CRC protects
//! the frame envelope. The payload is typically a telemetry packet that
//! carries its own CRC as well - independent layers, independent checks.

use aphelion_telemetry::crc32_ieee;

/// Synchronisation marker.
pub const SYNC: [u8; 4] = [0x1A, 0xCF, 0xFC, 0x1D];
/// Maximum payload accepted by the default frame model.
pub const MAX_FRAME_PAYLOAD: usize = 4096;
/// Bytes before the payload (sync + length).
pub const FRAME_HEADER: usize = 6;
/// Bytes after the payload (CRC).
pub const FRAME_TRAILER: usize = 4;

/// Encode one frame around `payload`.
///
/// Panics if `payload` exceeds [`MAX_FRAME_PAYLOAD`]; callers in APHELION
/// only frame bounded telemetry packets.
pub fn encode_frame(payload: &[u8]) -> Vec<u8> {
    assert!(
        payload.len() <= MAX_FRAME_PAYLOAD,
        "frame payload too large: {}",
        payload.len()
    );
    let len = payload.len() as u16;
    let mut crc_input = Vec::with_capacity(2 + payload.len());
    crc_input.extend_from_slice(&len.to_be_bytes());
    crc_input.extend_from_slice(payload);
    let crc = crc32_ieee(&crc_input);

    let mut out = Vec::with_capacity(FRAME_HEADER + payload.len() + FRAME_TRAILER);
    out.extend_from_slice(&SYNC);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(payload);
    out.extend_from_slice(&crc.to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_layout() {
        let f = encode_frame(b"abc");
        assert_eq!(&f[..4], &SYNC);
        assert_eq!(&f[4..6], &[0, 3]);
        assert_eq!(&f[6..9], b"abc");
        assert_eq!(f.len(), 6 + 3 + 4);
    }

    #[test]
    fn empty_payload_is_valid() {
        let f = encode_frame(b"");
        assert_eq!(f.len(), 10);
    }

    #[test]
    #[should_panic(expected = "frame payload too large")]
    fn oversized_payload_panics() {
        let big = vec![0u8; MAX_FRAME_PAYLOAD + 1];
        encode_frame(&big);
    }
}
