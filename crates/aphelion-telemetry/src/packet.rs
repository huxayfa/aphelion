//! Versioned packet envelope: `magic | version | kind | apid | sequence |
//! timestamp | length | payload | crc32`.
//!
//! All multi-byte fields are big-endian. The CRC covers the header and the
//! payload. Decoding is strict: unknown versions and kinds, oversized
//! payloads, wrong total lengths and CRC mismatches are all rejected.

use crate::TelemetryError;
use crate::codec::{Reader, Writer, crc32_ieee};
use crate::payload::TelemetryPayload;
use aphelion_core::time::Tick;

/// Magic bytes `'A' 'P'`.
pub const MAGIC: u16 = 0x4150;
/// Wire format version.
pub const VERSION: u8 = 1;
/// Fixed header size in bytes.
pub const HEADER_LEN: usize = 20;
/// Maximum payload size in bytes.
pub const MAX_PAYLOAD: usize = 1024;
/// CRC trailer size in bytes.
pub const CRC_LEN: usize = 4;

/// Application-level kind of a telemetry packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum PacketKind {
    Heartbeat = 1,
    TaskEvent = 2,
    Metric = 3,
    FaultEvent = 4,
    CommandAck = 5,
}

impl PacketKind {
    pub const ALL: [PacketKind; 5] = [
        PacketKind::Heartbeat,
        PacketKind::TaskEvent,
        PacketKind::Metric,
        PacketKind::FaultEvent,
        PacketKind::CommandAck,
    ];

    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(PacketKind::Heartbeat),
            2 => Some(PacketKind::TaskEvent),
            3 => Some(PacketKind::Metric),
            4 => Some(PacketKind::FaultEvent),
            5 => Some(PacketKind::CommandAck),
            _ => None,
        }
    }

    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn name(self) -> &'static str {
        match self {
            PacketKind::Heartbeat => "Heartbeat",
            PacketKind::TaskEvent => "TaskEvent",
            PacketKind::Metric => "Metric",
            PacketKind::FaultEvent => "FaultEvent",
            PacketKind::CommandAck => "CommandAck",
        }
    }
}

/// A decoded telemetry packet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    pub version: u8,
    pub kind: PacketKind,
    pub apid: u16,
    pub sequence: u32,
    pub timestamp: Tick,
    pub payload: Vec<u8>,
}

impl Packet {
    /// Build a packet from a typed payload, validating it.
    pub fn new<P: TelemetryPayload>(
        apid: u16,
        sequence: u32,
        timestamp: Tick,
        payload: &P,
    ) -> Result<Self, TelemetryError> {
        payload.validate()?;
        let mut w = Writer::new();
        payload.encode(&mut w);
        Ok(Self {
            version: VERSION,
            kind: P::KIND,
            apid,
            sequence,
            timestamp,
            payload: w.into_vec(),
        })
    }

    /// Serialize to bytes.
    pub fn encode(&self) -> Result<Vec<u8>, TelemetryError> {
        if self.version != VERSION {
            return Err(TelemetryError::UnsupportedVersion(self.version));
        }
        if self.payload.len() > MAX_PAYLOAD {
            return Err(TelemetryError::PayloadTooLarge {
                len: self.payload.len(),
                max: MAX_PAYLOAD,
            });
        }
        let mut w = Writer::with_capacity(HEADER_LEN + self.payload.len() + CRC_LEN);
        w.u16(MAGIC);
        w.u8(self.version);
        w.u8(self.kind.as_u8());
        w.u16(self.apid);
        w.u32(self.sequence);
        w.u64(self.timestamp);
        w.u16(self.payload.len() as u16);
        w.bytes(&self.payload);
        let crc = crc32_ieee(w.as_slice());
        w.u32(crc);
        Ok(w.into_vec())
    }

    /// Parse and validate a complete packet. The input must contain exactly
    /// one packet: trailing or missing bytes are errors.
    pub fn decode(bytes: &[u8]) -> Result<Self, TelemetryError> {
        let minimum = HEADER_LEN + CRC_LEN;
        if bytes.len() < minimum {
            return Err(TelemetryError::Truncated {
                needed: minimum,
                available: bytes.len(),
            });
        }
        let mut r = Reader::new(bytes);
        let magic = r.u16()?;
        if magic != MAGIC {
            return Err(TelemetryError::BadMagic(magic));
        }
        let version = r.u8()?;
        if version != VERSION {
            return Err(TelemetryError::UnsupportedVersion(version));
        }
        let kind_byte = r.u8()?;
        let kind =
            PacketKind::from_u8(kind_byte).ok_or(TelemetryError::UnknownPacketKind(kind_byte))?;
        let apid = r.u16()?;
        let sequence = r.u32()?;
        let timestamp = r.u64()?;
        let payload_len = r.u16()? as usize;
        if payload_len > MAX_PAYLOAD {
            return Err(TelemetryError::PayloadTooLarge {
                len: payload_len,
                max: MAX_PAYLOAD,
            });
        }
        let expected_total = HEADER_LEN + payload_len + CRC_LEN;
        if bytes.len() != expected_total {
            return Err(TelemetryError::LengthMismatch {
                declared: expected_total,
                actual: bytes.len(),
            });
        }
        let payload = r.bytes(payload_len)?.to_vec();
        let expected_crc = r.u32()?;
        let actual_crc = crc32_ieee(&bytes[..HEADER_LEN + payload_len]);
        if expected_crc != actual_crc {
            return Err(TelemetryError::CrcMismatch {
                expected: expected_crc,
                actual: actual_crc,
            });
        }
        Ok(Self {
            version,
            kind,
            apid,
            sequence,
            timestamp,
            payload,
        })
    }

    /// Decode the payload as a specific typed payload, validating kind,
    /// exact length and field ranges.
    pub fn decode_payload<P: TelemetryPayload>(&self) -> Result<P, TelemetryError> {
        if self.kind != P::KIND {
            return Err(TelemetryError::KindMismatch {
                expected: P::KIND,
                actual: self.kind,
            });
        }
        let mut r = Reader::new(&self.payload);
        let payload = P::decode(&mut r)?;
        r.finish()?;
        payload.validate()?;
        Ok(payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::payload::TaskEventPayload;

    fn task_event() -> TaskEventPayload {
        TaskEventPayload {
            task_id: 3,
            job_sequence: 17,
            response_us: 1_234,
            exec_us: 999,
            flags: TaskEventPayload::FLAG_DEADLINE_MISSED,
        }
    }

    #[test]
    fn roundtrip() {
        let p = Packet::new(0x0001, 42, 1_000_000, &task_event()).unwrap();
        let bytes = p.encode().unwrap();
        let decoded = Packet::decode(&bytes).unwrap();
        assert_eq!(decoded, p);
        assert_eq!(
            decoded.decode_payload::<TaskEventPayload>().unwrap(),
            task_event()
        );
    }

    #[test]
    fn crc_detects_corruption() {
        let p = Packet::new(0x0001, 1, 0, &task_event()).unwrap();
        let mut bytes = p.encode().unwrap();
        bytes[HEADER_LEN] ^= 0x01;
        assert!(matches!(
            Packet::decode(&bytes),
            Err(TelemetryError::CrcMismatch { .. })
        ));
    }

    #[test]
    fn rejects_bad_magic_version_and_kind() {
        let p = Packet::new(0x0001, 1, 0, &task_event()).unwrap();
        let bytes = p.encode().unwrap();

        let mut bad_magic = bytes.clone();
        bad_magic[0] = 0x00;
        assert!(matches!(
            Packet::decode(&bad_magic),
            Err(TelemetryError::BadMagic(_))
        ));

        let mut bad_version = bytes.clone();
        bad_version[2] = 99;
        assert!(matches!(
            Packet::decode(&bad_version),
            Err(TelemetryError::UnsupportedVersion(99))
        ));

        let mut bad_kind = bytes.clone();
        bad_kind[3] = 200;
        assert!(matches!(
            Packet::decode(&bad_kind),
            Err(TelemetryError::UnknownPacketKind(200))
        ));
    }

    #[test]
    fn rejects_truncation_and_trailing_bytes() {
        let p = Packet::new(0x0001, 1, 0, &task_event()).unwrap();
        let bytes = p.encode().unwrap();
        assert!(matches!(
            Packet::decode(&bytes[..bytes.len() - 1]),
            Err(TelemetryError::LengthMismatch { .. })
        ));
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(matches!(
            Packet::decode(&longer),
            Err(TelemetryError::LengthMismatch { .. })
        ));
        assert!(matches!(
            Packet::decode(&bytes[..5]),
            Err(TelemetryError::Truncated { .. })
        ));
    }

    #[test]
    fn payload_kind_must_match() {
        let p = Packet::new(0x0001, 1, 0, &task_event()).unwrap();
        let err = p.decode_payload::<crate::HeartbeatPayload>().unwrap_err();
        assert!(matches!(err, TelemetryError::KindMismatch { .. }));
    }

    #[test]
    fn payload_with_trailing_bytes_is_rejected() {
        let p = Packet {
            version: VERSION,
            kind: PacketKind::TaskEvent,
            apid: 1,
            sequence: 0,
            timestamp: 0,
            payload: vec![0u8; 28], // valid layout is 27 bytes
        };
        assert!(matches!(
            p.decode_payload::<TaskEventPayload>(),
            Err(TelemetryError::LengthMismatch { .. })
        ));
    }
}
