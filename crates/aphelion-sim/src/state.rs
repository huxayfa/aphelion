//! Checkpointed platform state.
//!
//! This is the application-level state APHELION persists and recovers. It is
//! deliberately explicit about what is *not* included: scheduler ready queue,
//! in-flight telemetry, partially executed jobs and ground state are not
//! recoverable (see docs/recovery.md).

use aphelion_core::time::Tick;
use aphelion_telemetry::{Reader, Writer};

/// Version of the payload schema.
pub const STATE_VERSION: u8 = 1;

/// Serializable state captured at checkpoint time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlatformState {
    pub mission_time: Tick,
    /// Telemetry sequence counters in `SequenceCounters::ORDER`.
    pub telemetry_sequences: [u32; 5],
    pub kernel_jobs_released: u64,
    pub kernel_jobs_completed: u64,
    pub deadline_misses: u64,
    pub faults_detected: u64,
}

impl PlatformState {
    /// Fixed payload size: version(1) + mission(8) + 5*seq(20) + 4*8.
    pub const ENCODED_LEN: usize = 1 + 8 + 5 * 4 + 4 * 8;

    /// Encode the payload.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::with_capacity(Self::ENCODED_LEN);
        w.u8(STATE_VERSION);
        w.u64(self.mission_time);
        for seq in self.telemetry_sequences {
            w.u32(seq);
        }
        w.u64(self.kernel_jobs_released);
        w.u64(self.kernel_jobs_completed);
        w.u64(self.deadline_misses);
        w.u64(self.faults_detected);
        w.into_vec()
    }

    /// Decode and validate the payload.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let mut r = Reader::new(bytes);
        let version = r.u8().map_err(|e| e.to_string())?;
        if version != STATE_VERSION {
            return Err(format!("unsupported platform state version {version}"));
        }
        let mission_time = r.u64().map_err(|e| e.to_string())?;
        let mut telemetry_sequences = [0u32; 5];
        for slot in &mut telemetry_sequences {
            *slot = r.u32().map_err(|e| e.to_string())?;
        }
        let kernel_jobs_released = r.u64().map_err(|e| e.to_string())?;
        let kernel_jobs_completed = r.u64().map_err(|e| e.to_string())?;
        let deadline_misses = r.u64().map_err(|e| e.to_string())?;
        let faults_detected = r.u64().map_err(|e| e.to_string())?;
        r.finish().map_err(|e| e.to_string())?;
        Ok(Self {
            mission_time,
            telemetry_sequences,
            kernel_jobs_released,
            kernel_jobs_completed,
            deadline_misses,
            faults_detected,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> PlatformState {
        PlatformState {
            mission_time: 123_456,
            telemetry_sequences: [1, 2, 3, 4, 5],
            kernel_jobs_released: 100,
            kernel_jobs_completed: 99,
            deadline_misses: 2,
            faults_detected: 1,
        }
    }

    #[test]
    fn roundtrip_and_exact_length() {
        let s = sample();
        let bytes = s.encode();
        assert_eq!(bytes.len(), PlatformState::ENCODED_LEN);
        assert_eq!(PlatformState::decode(&bytes).unwrap(), s);
    }

    #[test]
    fn rejects_bad_version_truncation_and_trailing() {
        let mut bytes = sample().encode();
        bytes[0] = 99;
        assert!(
            PlatformState::decode(&bytes)
                .unwrap_err()
                .contains("version")
        );

        let bytes = sample().encode();
        assert!(PlatformState::decode(&bytes[..bytes.len() - 1]).is_err());

        let mut longer = bytes;
        longer.push(0);
        assert!(PlatformState::decode(&longer).is_err());
    }
}
