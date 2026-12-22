//! Byte-oriented communication link abstraction.

use crate::HalError;
use std::collections::VecDeque;

/// A byte-stream link. Implementations may be sockets, serial ports, or the
/// in-process loopback used here.
pub trait ByteLink: Send {
    /// Queue bytes for transmission. Fails if the link cannot accept them.
    fn send(&mut self, bytes: &[u8]) -> Result<(), HalError>;
    /// Take up to `max` received bytes, or `None` if nothing is pending.
    fn poll(&mut self, max: usize) -> Option<Vec<u8>>;
}

/// A bounded in-process loopback link.
#[derive(Debug)]
pub struct LoopbackLink {
    queue: VecDeque<u8>,
    capacity: usize,
}

impl LoopbackLink {
    pub fn new(capacity: usize) -> Self {
        assert!(capacity > 0, "link capacity must be positive");
        Self {
            queue: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    /// Number of bytes currently buffered.
    pub fn pending(&self) -> usize {
        self.queue.len()
    }
}

impl ByteLink for LoopbackLink {
    fn send(&mut self, bytes: &[u8]) -> Result<(), HalError> {
        if self.queue.len() + bytes.len() > self.capacity {
            return Err(HalError::Full {
                capacity: self.capacity,
            });
        }
        self.queue.extend(bytes.iter().copied());
        Ok(())
    }

    fn poll(&mut self, max: usize) -> Option<Vec<u8>> {
        if self.queue.is_empty() {
            return None;
        }
        let n = max.min(self.queue.len());
        Some(self.queue.drain(..n).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_roundtrip_and_bounds() {
        let mut link = LoopbackLink::new(8);
        link.send(b"hello").unwrap();
        assert_eq!(link.pending(), 5);
        assert_eq!(link.poll(3), Some(b"hel".to_vec()));
        assert_eq!(link.poll(10), Some(b"lo".to_vec()));
        assert_eq!(link.poll(10), None);
        assert_eq!(link.send(b"123456789"), Err(HalError::Full { capacity: 8 }));
        link.send(b"12345678").unwrap();
        assert_eq!(link.send(b"x"), Err(HalError::Full { capacity: 8 }));
    }
}
