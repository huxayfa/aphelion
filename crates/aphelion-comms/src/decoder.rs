//! Streaming frame decoder with resynchronisation.
//!
//! The decoder accepts arbitrary byte chunks (split frames, garbage,
//! corrupted lengths) and emits only CRC-valid payloads. Its internal buffer
//! is bounded by the maximum frame size plus the current input chunk.

use crate::frame::{FRAME_HEADER, FRAME_TRAILER, SYNC};
use aphelion_telemetry::crc32_ieee;

/// Counters describing what the decoder saw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    /// Valid frames delivered.
    pub frames_ok: u64,
    /// Frames rejected because the envelope CRC failed.
    pub crc_errors: u64,
    /// Frames rejected because the declared length exceeded the limit.
    pub length_errors: u64,
    /// Number of times the decoder had to skip bytes to find a sync marker.
    pub resyncs: u64,
    /// Total input bytes.
    pub bytes_in: u64,
    /// Bytes skipped (garbage, corrupt headers).
    pub discarded_bytes: u64,
}

/// Incremental frame decoder.
#[derive(Clone, Debug)]
pub struct FrameDecoder {
    buf: Vec<u8>,
    max_payload: usize,
    stats: FrameStats,
}

impl Default for FrameDecoder {
    fn default() -> Self {
        Self::new(crate::frame::MAX_FRAME_PAYLOAD)
    }
}

impl FrameDecoder {
    /// Create a decoder that accepts payloads up to `max_payload` bytes.
    pub fn new(max_payload: usize) -> Self {
        assert!(max_payload > 0, "max payload must be positive");
        Self {
            buf: Vec::new(),
            max_payload,
            stats: FrameStats::default(),
        }
    }

    /// Feed bytes; `on_frame` is invoked for each valid payload in order.
    ///
    /// Zero-copy: the callback borrows the decoder buffer for the duration of
    /// the call and must copy the data if it needs to retain it.
    pub fn feed(&mut self, data: &[u8], on_frame: &mut dyn FnMut(&[u8])) {
        self.buf.extend_from_slice(data);
        self.stats.bytes_in += data.len() as u64;

        loop {
            let Some(pos) = self.buf.windows(SYNC.len()).position(|w| w == SYNC) else {
                // Keep a possible partial sync marker at the end.
                let keep = self.buf.len().min(SYNC.len() - 1);
                let discard = self.buf.len() - keep;
                if discard > 0 {
                    self.buf.drain(..discard);
                    self.stats.discarded_bytes += discard as u64;
                }
                break;
            };
            if pos > 0 {
                self.buf.drain(..pos);
                self.stats.discarded_bytes += pos as u64;
                self.stats.resyncs += 1;
            }
            if self.buf.len() < FRAME_HEADER {
                break;
            }
            let len = u16::from_be_bytes([self.buf[4], self.buf[5]]) as usize;
            if len > self.max_payload {
                self.stats.length_errors += 1;
                self.stats.discarded_bytes += 1;
                self.buf.drain(..1);
                continue;
            }
            let total = FRAME_HEADER + len + FRAME_TRAILER;
            if self.buf.len() < total {
                break;
            }
            let expected = u32::from_be_bytes([
                self.buf[6 + len],
                self.buf[6 + len + 1],
                self.buf[6 + len + 2],
                self.buf[6 + len + 3],
            ]);
            let actual = crc32_ieee(&self.buf[4..6 + len]);
            if expected != actual {
                self.stats.crc_errors += 1;
                self.stats.discarded_bytes += SYNC.len() as u64;
                self.buf.drain(..SYNC.len());
                continue;
            }
            on_frame(&self.buf[FRAME_HEADER..FRAME_HEADER + len]);
            self.buf.drain(..total);
            self.stats.frames_ok += 1;
        }
    }

    /// Decoder counters.
    pub fn stats(&self) -> FrameStats {
        self.stats
    }

    /// Bytes currently buffered (bounded by max frame size plus input chunk).
    pub fn buffered_bytes(&self) -> usize {
        self.buf.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::encode_frame;

    fn decode_all(chunks: &[&[u8]]) -> (Vec<Vec<u8>>, FrameStats) {
        let mut d = FrameDecoder::new(64);
        let mut frames = Vec::new();
        for chunk in chunks {
            d.feed(chunk, &mut |payload| frames.push(payload.to_vec()));
        }
        (frames, d.stats())
    }

    #[test]
    fn single_frame() {
        let f = encode_frame(b"hello");
        let (frames, stats) = decode_all(&[&f]);
        assert_eq!(frames, vec![b"hello".to_vec()]);
        assert_eq!(stats.frames_ok, 1);
        assert_eq!(stats.crc_errors, 0);
    }

    #[test]
    fn multiple_frames_in_one_chunk() {
        let mut data = encode_frame(b"one");
        data.extend(encode_frame(b"two"));
        data.extend(encode_frame(b"three"));
        let (frames, _) = decode_all(&[&data]);
        assert_eq!(
            frames,
            vec![b"one".to_vec(), b"two".to_vec(), b"three".to_vec()]
        );
    }

    #[test]
    fn frame_split_across_chunks() {
        let f = encode_frame(b"split me");
        let (a, b) = f.split_at(3);
        let (frames, _) = decode_all(&[a, b]);
        assert_eq!(frames, vec![b"split me".to_vec()]);
    }

    #[test]
    fn byte_by_byte() {
        let f = encode_frame(b"drip");
        let chunks: Vec<&[u8]> = f.chunks(1).collect();
        let (frames, _) = decode_all(&chunks);
        assert_eq!(frames, vec![b"drip".to_vec()]);
    }

    #[test]
    fn garbage_is_skipped() {
        let mut data = b"\x00\x01garbage".to_vec();
        data.extend(encode_frame(b"real"));
        let (frames, stats) = decode_all(&[&data]);
        assert_eq!(frames, vec![b"real".to_vec()]);
        assert_eq!(stats.frames_ok, 1);
        assert!(stats.resyncs >= 1);
    }

    #[test]
    fn crc_error_is_skipped_and_next_frame_recovers() {
        let good = encode_frame(b"good");
        let mut bad = encode_frame(b"bad!");
        let mid = bad.len() / 2;
        bad[mid] ^= 0xFF;
        let mut data = bad;
        data.extend_from_slice(&good);
        let (frames, stats) = decode_all(&[&data]);
        assert_eq!(frames, vec![b"good".to_vec()]);
        assert_eq!(stats.crc_errors, 1);
        assert_eq!(stats.frames_ok, 1);
    }

    #[test]
    fn oversized_length_is_rejected_and_resynchronises() {
        let good = encode_frame(b"after");
        let mut data = SYNC.to_vec();
        data.extend_from_slice(&u16::MAX.to_be_bytes());
        data.extend_from_slice(b"junk");
        data.extend_from_slice(&good);
        let (frames, stats) = decode_all(&[&data]);
        assert_eq!(frames, vec![b"after".to_vec()]);
        assert!(stats.length_errors >= 1);
    }

    #[test]
    fn buffer_stays_bounded_on_garbage() {
        let mut d = FrameDecoder::new(64);
        for _ in 0..100 {
            d.feed(&[0xAA; 1000], &mut |_| {});
            assert!(d.buffered_bytes() <= 3, "garbage should be discarded");
        }
        // A sync marker followed by an incomplete frame keeps at most one
        // maximum frame buffered.
        let mut partial = SYNC.to_vec();
        partial.extend_from_slice(&64u16.to_be_bytes());
        partial.extend_from_slice(&[0u8; 30]);
        d.feed(&partial, &mut |_| {});
        assert!(d.buffered_bytes() <= FRAME_HEADER + 64 + FRAME_TRAILER);
    }
}
