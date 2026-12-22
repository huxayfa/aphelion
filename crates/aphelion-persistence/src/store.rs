//! Checkpoint store over the HAL storage interface.

use crate::checkpoint::{Checkpoint, CheckpointError};
use aphelion_hal::{HalError, Storage};

/// A checkpoint generation that failed validation during recovery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RejectedCheckpoint {
    pub generation: u64,
    pub reason: String,
}

/// Result of loading the newest valid checkpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadOutcome {
    /// Newest valid checkpoint, if any.
    pub checkpoint: Option<Checkpoint>,
    /// Newer generations that were rejected, newest first.
    pub rejected: Vec<RejectedCheckpoint>,
    /// Number of generations found in storage.
    pub generations_scanned: usize,
}

impl LoadOutcome {
    /// Whether a valid checkpoint was recovered.
    pub fn recovered(&self) -> bool {
        self.checkpoint.is_some()
    }
}

/// Errors from checkpoint storage operations.
#[derive(Debug)]
pub enum PersistenceError {
    Storage(HalError),
    Encode(CheckpointError),
}

impl std::fmt::Display for PersistenceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PersistenceError::Storage(e) => write!(f, "checkpoint storage error: {e}"),
            PersistenceError::Encode(e) => write!(f, "checkpoint encoding error: {e}"),
        }
    }
}

impl std::error::Error for PersistenceError {}

impl From<HalError> for PersistenceError {
    fn from(e: HalError) -> Self {
        PersistenceError::Storage(e)
    }
}

impl From<CheckpointError> for PersistenceError {
    fn from(e: CheckpointError) -> Self {
        PersistenceError::Encode(e)
    }
}

/// Stores checkpoints as individual keys `"{prefix}{generation:010}"` and
/// keeps the newest `keep` generations.
pub struct CheckpointStore<S: Storage> {
    storage: S,
    prefix: String,
    keep: usize,
}

impl<S: Storage> CheckpointStore<S> {
    /// `keep` is the number of generations retained after a successful save
    /// (must be positive).
    pub fn new(storage: S, prefix: impl Into<String>, keep: usize) -> Self {
        assert!(keep > 0, "must keep at least one checkpoint generation");
        Self {
            storage,
            prefix: prefix.into(),
            keep,
        }
    }

    /// Access the underlying storage (e.g. for fault injection in tests).
    pub fn storage(&self) -> &S {
        &self.storage
    }

    fn key(&self, generation: u64) -> String {
        format!("{}{:010}", self.prefix, generation)
    }

    fn parse_generation(&self, key: &str) -> Option<u64> {
        key.strip_prefix(&self.prefix)?.parse::<u64>().ok()
    }

    /// Existing generations, ascending.
    pub fn generations(&self) -> Result<Vec<u64>, PersistenceError> {
        let mut gens: Vec<u64> = self
            .storage
            .list()?
            .iter()
            .filter_map(|k| self.parse_generation(k))
            .collect();
        gens.sort_unstable();
        Ok(gens)
    }

    /// Durably write a checkpoint, then prune old generations.
    pub fn save(&self, checkpoint: &Checkpoint) -> Result<(), PersistenceError> {
        let bytes = checkpoint.encode()?;
        self.storage
            .store_atomic(&self.key(checkpoint.generation), &bytes)?;
        self.prune(checkpoint.generation)?;
        Ok(())
    }

    /// Deliberately mutate a stored generation through the storage backend.
    ///
    /// This exists for fault injection in tests and experiments; it bypasses
    /// atomic replacement by design so that corrupted-state handling can be
    /// exercised. Returns `false` if the generation does not exist.
    pub fn inject_corruption(
        &self,
        generation: u64,
        mutate: impl FnOnce(&mut Vec<u8>),
    ) -> Result<bool, PersistenceError> {
        let key = self.key(generation);
        match self.storage.load(&key)? {
            None => Ok(false),
            Some(mut bytes) => {
                mutate(&mut bytes);
                self.storage.store_atomic(&key, &bytes)?;
                Ok(true)
            }
        }
    }

    fn prune(&self, newest: u64) -> Result<(), PersistenceError> {
        let mut gens = self.generations()?;
        gens.retain(|g| *g != newest);
        gens.sort_unstable_by(|a, b| b.cmp(a));
        for generation in gens.into_iter().skip(self.keep - 1) {
            self.storage.remove(&self.key(generation))?;
        }
        Ok(())
    }

    /// Load the newest valid checkpoint, reporting every rejected one.
    pub fn load_latest(&self) -> Result<LoadOutcome, PersistenceError> {
        let mut gens = self.generations()?;
        let scanned = gens.len();
        gens.sort_unstable_by(|a, b| b.cmp(a));
        let mut rejected = Vec::new();
        for generation in gens {
            let bytes = match self.storage.load(&self.key(generation))? {
                Some(b) => b,
                None => {
                    // Listed but vanished: treat as rejected, keep scanning.
                    rejected.push(RejectedCheckpoint {
                        generation,
                        reason: "listed generation disappeared from storage".to_string(),
                    });
                    continue;
                }
            };
            match Checkpoint::decode(&bytes) {
                Ok(cp) => {
                    return Ok(LoadOutcome {
                        checkpoint: Some(cp),
                        rejected,
                        generations_scanned: scanned,
                    });
                }
                Err(e) => rejected.push(RejectedCheckpoint {
                    generation,
                    reason: e.to_string(),
                }),
            }
        }
        Ok(LoadOutcome {
            checkpoint: None,
            rejected,
            generations_scanned: scanned,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aphelion_hal::MemoryStorage;

    fn store() -> CheckpointStore<MemoryStorage> {
        CheckpointStore::new(MemoryStorage::new(), "ckpt-", 3)
    }

    fn cp(generation: u64, payload: &[u8]) -> Checkpoint {
        Checkpoint::new(generation, generation * 1000, payload.to_vec())
    }

    #[test]
    fn latest_generation_wins() {
        let s = store();
        s.save(&cp(1, b"one")).unwrap();
        s.save(&cp(2, b"two")).unwrap();
        let out = s.load_latest().unwrap();
        assert!(out.recovered());
        assert_eq!(out.checkpoint.unwrap().payload, b"two");
        assert!(out.rejected.is_empty());
        assert_eq!(out.generations_scanned, 2);
    }

    #[test]
    fn falls_back_when_newest_is_corrupt() {
        let s = store();
        s.save(&cp(1, b"one")).unwrap();
        s.save(&cp(2, b"two")).unwrap();
        s.save(&cp(3, b"three")).unwrap();
        s.storage()
            .store_atomic("ckpt-0000000003", b"garbage")
            .unwrap();
        let out = s.load_latest().unwrap();
        assert_eq!(out.checkpoint.unwrap().generation, 2);
        assert_eq!(out.rejected.len(), 1);
        assert_eq!(out.rejected[0].generation, 3);
    }

    #[test]
    fn all_corrupt_yields_none_not_a_silent_accept() {
        let s = store();
        for generation in 1..=3 {
            s.save(&cp(
                generation,
                format!("generation{generation}").as_bytes(),
            ))
            .unwrap();
        }
        for generation in 1..=3 {
            s.storage()
                .store_atomic(&format!("ckpt-{generation:010}"), b"broken")
                .unwrap();
        }
        let out = s.load_latest().unwrap();
        assert!(!out.recovered());
        assert_eq!(out.rejected.len(), 3);
    }

    #[test]
    fn retained_generations_are_pruned() {
        let s = store(); // keep 3
        for generation in 1..=6 {
            s.save(&cp(generation, b"x")).unwrap();
        }
        assert_eq!(s.generations().unwrap(), vec![4, 5, 6]);
    }

    #[test]
    fn payload_tamper_is_rejected_even_with_valid_crc() {
        use aphelion_core::checksum::crc32_ieee;
        let s = store();
        s.save(&cp(1, b"original payload")).unwrap();
        let key = "ckpt-0000000001";
        let mut bytes = s.storage().load(key).unwrap().unwrap();
        let payload_end = HEADER_LEN_TEST + b"original payload".len();
        bytes[HEADER_LEN_TEST] ^= 0xFF;
        let crc = crc32_ieee(&bytes[..payload_end]);
        bytes[payload_end..payload_end + 4].copy_from_slice(&crc.to_be_bytes());
        s.storage().store_atomic(key, &bytes).unwrap();
        let out = s.load_latest().unwrap();
        assert!(!out.recovered());
        assert!(out.rejected[0].reason.contains("SHA-256"));
    }

    const HEADER_LEN_TEST: usize = crate::checkpoint::HEADER_LEN;
}
