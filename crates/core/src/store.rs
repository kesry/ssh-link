//! JSON-backed persistence for saved hosts.

use std::path::{Path, PathBuf};

use crate::models::HostConfig;
use uuid::Uuid;

/// A simple file-backed store for [`HostConfig`] records.
///
/// Persistence is a single JSON file (an array of hosts). Reads and writes are
/// small and synchronous; callers that do a lot of concurrent writes should
/// wrap this in a `tokio::sync::Mutex` themselves.
#[derive(Debug, Clone)]
pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Load all hosts. A missing file yields an empty list.
    pub fn load(&self) -> Result<Vec<HostConfig>, StoreError> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        let raw = std::fs::read_to_string(&self.path).map_err(|e| StoreError::Read {
            path: self.path.clone(),
            source: e,
        })?;
        if raw.trim().is_empty() {
            return Ok(Vec::new());
        }
        serde_json::from_str(&raw).map_err(|e| StoreError::Parse {
            path: self.path.clone(),
            source: e,
        })
    }

    /// Persist the full host list atomically.
    pub fn save(&self, hosts: &[HostConfig]) -> Result<(), StoreError> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| StoreError::Write {
                path: self.path.clone(),
                source: e,
            })?;
        }
        let json =
            serde_json::to_string_pretty(hosts).map_err(|e| StoreError::Serialize { source: e })?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, json).map_err(|e| StoreError::Write {
            path: tmp.clone(),
            source: e,
        })?;
        std::fs::rename(&tmp, &self.path).map_err(|e| StoreError::Write {
            path: self.path.clone(),
            source: e,
        })?;
        Ok(())
    }

    /// Look up one host by id.
    pub fn get(&self, id: &str) -> Result<Option<HostConfig>, StoreError> {
        Ok(self.load()?.into_iter().find(|h| h.id == id))
    }

    /// Insert or update a host. Returns the stored record.
    pub fn upsert(&self, host: HostConfig) -> Result<HostConfig, StoreError> {
        let mut hosts = self.load()?;
        match hosts.iter_mut().find(|h| h.id == host.id) {
            Some(existing) => *existing = host.clone(),
            None => hosts.push(host.clone()),
        }
        self.save(&hosts)?;
        Ok(host)
    }

    /// Remove a host. Returns `true` when a record was removed.
    pub fn delete(&self, id: &str) -> Result<bool, StoreError> {
        let mut hosts = self.load()?;
        let before = hosts.len();
        hosts.retain(|h| h.id != id);
        if hosts.len() == before {
            return Ok(false);
        }
        self.save(&hosts)?;
        Ok(true)
    }

    /// Replace the entire list with a new one (used by import).
    pub fn replace_all(&self, hosts: Vec<HostConfig>) -> Result<(), StoreError> {
        self.save(&hosts)
    }

    /// Ensure every host has an id, assigning one when missing.
    pub fn normalize(hosts: &mut [HostConfig]) {
        for h in hosts.iter_mut() {
            if h.id.trim().is_empty() {
                h.id = Uuid::new_v4().to_string();
            }
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("failed to read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to write {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse {path}: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("failed to serialize hosts: {source}")]
    Serialize {
        #[source]
        source: serde_json::Error,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::AuthMethod;

    fn tmp_store() -> Store {
        let dir = std::env::temp_dir().join(format!("ssh-link-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Store::new(dir.join("hosts.json"))
    }

    fn host(name: &str) -> HostConfig {
        HostConfig {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            group: String::new(),
            host: "127.0.0.1".into(),
            port: 22,
            username: "root".into(),
            auth: AuthMethod::Agent,
            terminal: "xterm-256color".into(),
            keepalive_interval: 30,
            notes: String::new(),
        }
    }

    #[test]
    fn upsert_and_delete_roundtrip() {
        let s = tmp_store();
        let h = host("a");
        s.upsert(h.clone()).unwrap();
        assert_eq!(s.load().unwrap().len(), 1);
        assert_eq!(s.get(&h.id).unwrap().unwrap().name, "a");

        let mut updated = h.clone();
        updated.name = "b".into();
        s.upsert(updated).unwrap();
        assert_eq!(s.load().unwrap().len(), 1);

        assert!(s.delete(&h.id).unwrap());
        assert!(s.load().unwrap().is_empty());
    }

    #[test]
    fn missing_file_is_empty() {
        let s = tmp_store();
        assert!(s.load().unwrap().is_empty());
    }
}
