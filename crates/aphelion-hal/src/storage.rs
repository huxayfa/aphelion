//! Persistent storage interfaces and host implementations.

use crate::HalError;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// A key-value store with atomic replacement semantics for whole values.
pub trait Storage: Send + Sync {
    /// Load a value; `Ok(None)` when the key does not exist.
    fn load(&self, key: &str) -> Result<Option<Vec<u8>>, HalError>;
    /// Atomically replace the value for `key`.
    fn store_atomic(&self, key: &str, bytes: &[u8]) -> Result<(), HalError>;
    /// Remove a key; missing keys are not an error.
    fn remove(&self, key: &str) -> Result<(), HalError>;
    /// List existing keys in sorted order.
    fn list(&self) -> Result<Vec<String>, HalError>;
}

/// In-memory storage for tests and simulation.
#[derive(Debug, Default)]
pub struct MemoryStorage {
    map: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl MemoryStorage {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Storage for MemoryStorage {
    fn load(&self, key: &str) -> Result<Option<Vec<u8>>, HalError> {
        Ok(self.map.lock().expect("storage lock").get(key).cloned())
    }

    fn store_atomic(&self, key: &str, bytes: &[u8]) -> Result<(), HalError> {
        self.map
            .lock()
            .expect("storage lock")
            .insert(key.to_string(), bytes.to_vec());
        Ok(())
    }

    fn remove(&self, key: &str) -> Result<(), HalError> {
        self.map.lock().expect("storage lock").remove(key);
        Ok(())
    }

    fn list(&self) -> Result<Vec<String>, HalError> {
        Ok(self
            .map
            .lock()
            .expect("storage lock")
            .keys()
            .cloned()
            .collect())
    }
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// File-backed storage rooted at a directory.
///
/// Keys map to files; valid keys are non-empty and contain only ASCII
/// alphanumerics, `.`, `_` and `-` (no path separators, no `..` tricks).
/// `store_atomic` writes a temporary file in the same directory, fsyncs it,
/// renames it over the target, and best-effort fsyncs the directory. This is
/// atomic on filesystems that provide atomic rename.
#[derive(Debug, Clone)]
pub struct FileStorage {
    root: PathBuf,
}

impl FileStorage {
    /// Create storage rooted at `root` (created on first write).
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn validate_key(key: &str) -> Result<(), HalError> {
        let mut chars = key.chars();
        let valid = match chars.next() {
            Some(first) if first.is_ascii_alphanumeric() => {
                chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            }
            _ => false,
        };
        if valid {
            Ok(())
        } else {
            Err(HalError::InvalidKey(key.to_string()))
        }
    }

    fn path(&self, key: &str) -> Result<PathBuf, HalError> {
        Self::validate_key(key)?;
        Ok(self.root.join(key))
    }
}

impl Storage for FileStorage {
    fn load(&self, key: &str) -> Result<Option<Vec<u8>>, HalError> {
        let path = self.path(key)?;
        match fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(HalError::Io(format!("read {}: {e}", path.display()))),
        }
    }

    fn store_atomic(&self, key: &str, bytes: &[u8]) -> Result<(), HalError> {
        let path = self.path(key)?;
        fs::create_dir_all(&self.root)
            .map_err(|e| HalError::Io(format!("create {}: {e}", self.root.display())))?;
        let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = self
            .root
            .join(format!(".{key}.tmp-{}-{n}", std::process::id()));
        fs::write(&tmp, bytes)
            .map_err(|e| HalError::Io(format!("write {}: {e}", tmp.display())))?;
        let file = fs::File::open(&tmp)
            .map_err(|e| HalError::Io(format!("open {}: {e}", tmp.display())))?;
        file.sync_all()
            .map_err(|e| HalError::Io(format!("fsync {}: {e}", tmp.display())))?;
        drop(file);
        fs::rename(&tmp, &path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            HalError::Io(format!("rename to {}: {e}", path.display()))
        })?;
        if let Ok(dir) = fs::File::open(&self.root) {
            let _ = dir.sync_all();
        }
        Ok(())
    }

    fn remove(&self, key: &str) -> Result<(), HalError> {
        let path = self.path(key)?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(HalError::Io(format!("remove {}: {e}", path.display()))),
        }
    }

    fn list(&self) -> Result<Vec<String>, HalError> {
        if !self.root.exists() {
            return Ok(Vec::new());
        }
        let mut keys = Vec::new();
        for entry in fs::read_dir(&self.root)
            .map_err(|e| HalError::Io(format!("read_dir {}: {e}", self.root.display())))?
        {
            let entry = entry.map_err(|e| HalError::Io(format!("dir entry: {e}")))?;
            let name = entry.file_name().to_string_lossy().to_string();
            if entry.file_type().map(|t| t.is_file()).unwrap_or(false) && !name.starts_with('.') {
                keys.push(name);
            }
        }
        keys.sort();
        Ok(keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(tag: &str) -> Self {
            let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "aphelion-hal-test-{tag}-{}-{n}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create test dir");
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn memory_storage_roundtrip() {
        let s = MemoryStorage::new();
        assert_eq!(s.load("a").unwrap(), None);
        s.store_atomic("a", b"one").unwrap();
        s.store_atomic("a", b"two").unwrap();
        assert_eq!(s.load("a").unwrap(), Some(b"two".to_vec()));
        s.store_atomic("b", b"x").unwrap();
        assert_eq!(s.list().unwrap(), vec!["a".to_string(), "b".to_string()]);
        s.remove("a").unwrap();
        s.remove("a").unwrap();
        assert_eq!(s.load("a").unwrap(), None);
    }

    #[test]
    fn file_storage_roundtrip_and_replace() {
        let dir = TestDir::new("roundtrip");
        let s = FileStorage::new(&dir.0);
        assert_eq!(s.load("ckpt").unwrap(), None);
        s.store_atomic("ckpt", b"first").unwrap();
        s.store_atomic("ckpt", b"second").unwrap();
        assert_eq!(s.load("ckpt").unwrap(), Some(b"second".to_vec()));
        assert_eq!(s.list().unwrap(), vec!["ckpt".to_string()]);
        s.remove("ckpt").unwrap();
        assert_eq!(s.load("ckpt").unwrap(), None);
    }

    #[test]
    fn file_storage_rejects_path_traversal_and_empty_keys() {
        let dir = TestDir::new("keys");
        let s = FileStorage::new(&dir.0);
        for bad in ["", "..", "../x", "a/b", "a\\b", "with space"] {
            assert!(matches!(s.load(bad), Err(HalError::InvalidKey(_))));
        }
    }

    #[test]
    fn file_storage_list_ignores_temporary_files() {
        let dir = TestDir::new("list");
        let s = FileStorage::new(&dir.0);
        s.store_atomic("visible", b"x").unwrap();
        fs::write(dir.0.join(".hidden.tmp"), b"y").unwrap();
        assert_eq!(s.list().unwrap(), vec!["visible".to_string()]);
    }
}
