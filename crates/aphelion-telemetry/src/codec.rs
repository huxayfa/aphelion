//! Byte-level codec helpers.
//!
//! CRC-32 lives in [`aphelion_core::checksum`] and is re-exported here for
//! convenience.

pub use aphelion_core::checksum::crc32_ieee;

use crate::TelemetryError;

/// Big-endian byte writer.
#[derive(Clone, Debug, Default)]
pub struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            buf: Vec::with_capacity(capacity),
        }
    }

    pub fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    pub fn bool(&mut self, v: bool) {
        self.u8(u8::from(v));
    }

    pub fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub fn bytes(&mut self, v: &[u8]) {
        self.buf.extend_from_slice(v);
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.buf
    }

    pub fn into_vec(self) -> Vec<u8> {
        self.buf
    }
}

/// Big-endian byte reader with bounds checks.
#[derive(Clone, Debug)]
pub struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.bytes.len() - self.pos
    }

    pub fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], TelemetryError> {
        if self.remaining() < n {
            return Err(TelemetryError::Truncated {
                needed: n,
                available: self.remaining(),
            });
        }
        let slice = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        Ok(slice)
    }

    pub fn u8(&mut self) -> Result<u8, TelemetryError> {
        Ok(self.take(1)?[0])
    }

    pub fn bool(&mut self) -> Result<bool, TelemetryError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(TelemetryError::InvalidValue {
                field: "bool",
                value: other as u64,
            }),
        }
    }

    pub fn u16(&mut self) -> Result<u16, TelemetryError> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    pub fn u32(&mut self) -> Result<u32, TelemetryError> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn u64(&mut self) -> Result<u64, TelemetryError> {
        let b = self.take(8)?;
        Ok(u64::from_be_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8], TelemetryError> {
        self.take(n)
    }

    /// Ensure the reader is fully consumed.
    pub fn finish(self) -> Result<(), TelemetryError> {
        if self.is_empty() {
            Ok(())
        } else {
            Err(TelemetryError::LengthMismatch {
                declared: self.pos,
                actual: self.bytes.len(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_reader_roundtrip() {
        let mut w = Writer::new();
        w.u8(0xAB);
        w.u16(0x1234);
        w.u32(0xDEAD_BEEF);
        w.u64(0x0102_0304_0506_0708);
        w.bool(true);
        w.bytes(b"tail");
        let bytes = w.into_vec();

        let mut r = Reader::new(&bytes);
        assert_eq!(r.u8().unwrap(), 0xAB);
        assert_eq!(r.u16().unwrap(), 0x1234);
        assert_eq!(r.u32().unwrap(), 0xDEAD_BEEF);
        assert_eq!(r.u64().unwrap(), 0x0102_0304_0506_0708);
        assert!(r.bool().unwrap());
        assert_eq!(r.bytes(4).unwrap(), b"tail");
        assert!(r.finish().is_ok());
    }

    #[test]
    fn reader_reports_truncation() {
        let mut r = Reader::new(&[1, 2, 3]);
        assert_eq!(r.u8().unwrap(), 1);
        assert_eq!(
            r.u32().unwrap_err(),
            TelemetryError::Truncated {
                needed: 4,
                available: 2
            }
        );
    }

    #[test]
    fn reader_rejects_trailing_bytes() {
        let mut r = Reader::new(&[0, 1]);
        assert_eq!(r.u8().unwrap(), 0);
        assert!(matches!(
            r.finish(),
            Err(TelemetryError::LengthMismatch { .. })
        ));
    }

    #[test]
    fn bool_rejects_non_canonical_encoding() {
        let mut r = Reader::new(&[2]);
        assert!(matches!(r.bool(), Err(TelemetryError::InvalidValue { .. })));
    }
}
