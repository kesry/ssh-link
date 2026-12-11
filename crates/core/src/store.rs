//! Persistence: application settings plus the encrypted hosts data file.
//!
//! The hosts file lives in the user-configured data directory and is encrypted
//! with AES-256-GCM, so host addresses, usernames and passwords never hit disk
//! in plaintext.

use std::path::PathBuf;
use std::sync::Mutex;

use base64::{engine::general_purpose::STANDARD, Engine};

use crate::crypto;
use crate::models::HostConfig;
use crate::settings::{Settings, SettingsView};

/// Central data manager: settings + hosts.
pub struct Store {
    settings_path: PathBuf,
    inner: Mutex<Settings>,
    /// Key derived from the master password after a successful unlock.
    unlocked_key: Mutex<Option<[u8; 32]>>,
}

impl Store {
    pub fn new(config_dir: impl Into<PathBuf>) -> Self {
        let config_dir = config_dir.into();
        let settings_path = config_dir.join("settings.json");
        let settings = Settings::load(&settings_path);
        Self {
            settings_path,
            inner: Mutex::new(settings),
            unlocked_key: Mutex::new(None),
        }
    }

    pub fn settings_view(&self) -> SettingsView {
        self.lock().view()
    }

    /// Whether a master password has been configured.
    pub fn has_password(&self) -> bool {
        self.lock().password_salt.is_some()
    }

    /// Whether a password is configured but not yet entered this session.
    pub fn is_locked(&self) -> bool {
        self.has_password() && self.unlocked().is_none()
    }

    fn unlocked(&self) -> Option<[u8; 32]> {
        *self
            .unlocked_key
            .lock()
            .unwrap_or_else(|p| p.into_inner())
    }

    /// Set (or change) the master password and re-encrypt existing hosts.
    pub fn set_password(&self, password: &str) -> Result<(), StoreError> {
        let password = password.trim();
        if password.chars().count() < 4 {
            return Err(StoreError::Password("密码至少需要 4 个字符".into()));
        }
        // Refuse to (re)encrypt while locked: load_hosts would fail and we would
        // overwrite the existing hosts file with an empty list.
        if self.is_locked() {
            return Err(StoreError::Locked);
        }
        // Read hosts with whatever key currently works (legacy or unlocked).
        let hosts = self.load_hosts().unwrap_or_default();

        let salt = crypto::random_bytes(16).map_err(StoreError::Crypto)?;
        let key = crypto::derive_key(password, &salt).map_err(StoreError::Crypto)?;
        let check = crypto::encrypt(&key, crypto::PASSWORD_CHECK_PLAINTEXT)
            .map_err(StoreError::Crypto)?;

        {
            let mut guard = self.lock();
            guard.password_salt = Some(STANDARD.encode(&salt));
            guard.password_check = Some(STANDARD.encode(&check));
            // The raw key must never stay on disk once a password protects it.
            guard.encryption_key = None;
            guard
                .save(&self.settings_path)
                .map_err(StoreError::Settings)?;
        }
        *self.unlocked_key.lock().unwrap_or_else(|p| p.into_inner()) = Some(key);

        // Re-encrypt hosts with the new password-derived key.
        if self.data_dir().is_some() {
            self.save_hosts(&hosts)?;
        }
        Ok(())
    }

    /// Verify `password` and unlock the hosts file for this session.
    pub fn unlock(&self, password: &str) -> Result<bool, StoreError> {
        let (salt_b64, check_b64) = {
            let guard = self.lock();
            (guard.password_salt.clone(), guard.password_check.clone())
        };
        if salt_b64.is_none() {
            return Ok(true); // no password configured
        }
        // A configured password without a verifier means the settings file is
        // damaged; refuse rather than silently exposing the data.
        let (Some(salt_b64), Some(check_b64)) = (salt_b64, check_b64) else {
            return Err(StoreError::Password("密码校验信息缺失".into()));
        };
        let salt = STANDARD
            .decode(&salt_b64)
            .map_err(|e| StoreError::Password(e.to_string()))?;
        let check = STANDARD
            .decode(&check_b64)
            .map_err(|e| StoreError::Password(e.to_string()))?;
        let key = crypto::derive_key(password.trim(), &salt).map_err(StoreError::Crypto)?;
        match crypto::decrypt(&key, &check) {
            Ok(plain) if plain == crypto::PASSWORD_CHECK_PLAINTEXT => {
                *self.unlocked_key.lock().unwrap_or_else(|p| p.into_inner()) = Some(key);
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    pub fn save_settings(&self, view: SettingsView) -> Result<SettingsView, StoreError> {
        {
            let mut guard = self.lock();
            guard.apply_view(&view);
            // Only generate a raw key when no master password protects the data.
            if guard.encryption_key.is_none() && guard.password_salt.is_none() {
                let key = crypto::generate_key().map_err(StoreError::Crypto)?;
                guard.encryption_key = Some(STANDARD.encode(key));
            }
            guard
                .save(&self.settings_path)
                .map_err(StoreError::Settings)?;
        }

        // The user just picked a data folder: import any host data an older
        // release left there (plaintext hosts.json or encrypted hosts.enc).
        if let Some(dir) = self.data_dir() {
            let _ = self.import_previous_dir(std::path::Path::new(&dir));
        }
        Ok(self.settings_view())
    }

    pub fn data_dir(&self) -> Option<String> {
        self.lock()
            .data_dir
            .clone()
            .filter(|d| !d.trim().is_empty())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Settings> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn key(&self) -> Result<[u8; 32], StoreError> {
        // Password-derived key takes precedence once unlocked.
        if let Some(k) = self.unlocked() {
            return Ok(k);
        }
        if self.has_password() {
            return Err(StoreError::Locked);
        }
        let b64 = self
            .lock()
            .encryption_key
            .clone()
            .ok_or(StoreError::NoKey)?;
        decode_key(&b64).ok_or_else(|| StoreError::Crypto("加密密钥无效".to_string()))
    }

    fn hosts_path(&self) -> Option<PathBuf> {
        self.data_dir().map(|d| PathBuf::from(d).join("hosts.enc"))
    }

    pub fn load_hosts(&self) -> Result<Vec<HostConfig>, StoreError> {
        let Some(path) = self.hosts_path() else {
            return Ok(Vec::new());
        };
        if !path.exists() {
            return Ok(Vec::new());
        }
        let data = std::fs::read(&path).map_err(StoreError::Io)?;
        let key = self.key()?;
        let plain = crypto::decrypt(&key, &data).map_err(StoreError::Crypto)?;
        serde_json::from_slice(&plain).map_err(StoreError::Parse)
    }

    pub fn save_hosts(&self, hosts: &[HostConfig]) -> Result<(), StoreError> {
        let path = self.hosts_path().ok_or(StoreError::NoDataDir)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(StoreError::Io)?;
        }
        let key = self.key()?;
        let json = serde_json::to_vec(hosts).map_err(StoreError::Serialize)?;
        let enc = crypto::encrypt(&key, &json).map_err(StoreError::Crypto)?;
        std::fs::write(&path, enc).map_err(StoreError::Io)?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Result<Option<HostConfig>, StoreError> {
        Ok(self.load_hosts()?.into_iter().find(|h| h.id == id))
    }

    pub fn upsert(&self, host: HostConfig) -> Result<HostConfig, StoreError> {
        let mut hosts = self.load_hosts()?;
        match hosts.iter_mut().find(|h| h.id == host.id) {
            Some(existing) => *existing = host.clone(),
            None => hosts.push(host.clone()),
        }
        self.save_hosts(&hosts)?;
        Ok(host)
    }

    pub fn delete(&self, id: &str) -> Result<bool, StoreError> {
        let mut hosts = self.load_hosts()?;
        let before = hosts.len();
        hosts.retain(|h| h.id != id);
        if hosts.len() == before {
            return Ok(false);
        }
        self.save_hosts(&hosts)?;
        Ok(true)
    }

    pub fn replace_all(&self, hosts: Vec<HostConfig>) -> Result<(), StoreError> {
        self.save_hosts(&hosts)
    }

    pub fn normalize(hosts: &mut [HostConfig]) {
        for h in hosts.iter_mut() {
            if h.id.trim().is_empty() {
                h.id = uuid::Uuid::new_v4().to_string();
            }
        }
    }

    /// Import hosts saved by an older, plaintext release (`hosts.json`).
    ///
    /// Runs once: skipped when encrypted data already exists. The legacy file
    /// is renamed to `hosts.json.migrated` afterwards so it is never re-imported.
    /// Returns the number of migrated hosts.
    pub fn migrate_legacy_json(&self, legacy_path: &std::path::Path) -> Result<usize, StoreError> {
        if !legacy_path.exists() {
            return Ok(0);
        }
        if self.hosts_path().map(|p| p.exists()).unwrap_or(false) {
            return Ok(0);
        }
        let raw = std::fs::read_to_string(legacy_path)?;
        let mut hosts: Vec<HostConfig> = match serde_json::from_str(&raw) {
            Ok(h) => h,
            Err(_) => return Ok(0),
        };
        if hosts.is_empty() {
            return Ok(0);
        }
        Store::normalize(&mut hosts);

        // Encryption needs a data directory: default to the legacy file's folder.
        if self.data_dir().is_none() {
            if let Some(parent) = legacy_path.parent() {
                self.set_data_dir(&parent.to_string_lossy())?;
            }
        }
        self.save_hosts(&hosts)?;

        let backup = legacy_path.with_extension("json.migrated");
        let _ = std::fs::rename(legacy_path, backup);
        Ok(hosts.len())
    }

    /// Scan `dir` for host data left by an older release and import it.
    ///
    /// Handles both the plaintext `hosts.json` (0.1.0) and the encrypted
    /// `hosts.enc` (0.1.1+); for the latter the old `settings.json` in the same
    /// folder is used to recover the decryption key when available.
    /// Returns the number of imported hosts.
    pub fn import_previous_dir(&self, dir: &std::path::Path) -> Result<usize, StoreError> {
        if self.hosts_path().map(|p| p.exists()).unwrap_or(false) {
            return Ok(0);
        }

        // The old settings may sit in this folder (it holds the key + data dir).
        let mut keys: Vec<[u8; 32]> = Vec::new();
        let mut extra_dirs: Vec<PathBuf> = Vec::new();
        if let Ok(raw) = std::fs::read_to_string(dir.join("settings.json")) {
            if let Ok(s) = serde_json::from_str::<Settings>(&raw) {
                if let Some(k) = s.encryption_key.as_deref().and_then(decode_key) {
                    keys.push(k);
                }
                if let Some(d) = s.data_dir.filter(|d| !d.trim().is_empty()) {
                    extra_dirs.push(PathBuf::from(d));
                }
            }
        }
        if let Ok(k) = self.key() {
            keys.push(k);
        }

        let mut candidates = vec![dir.join("hosts.json"), dir.join("hosts.enc")];
        for d in &extra_dirs {
            candidates.push(d.join("hosts.json"));
            candidates.push(d.join("hosts.enc"));
        }

        for path in candidates {
            if !path.exists() {
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) == Some("json") {
                if let Ok(n) = self.migrate_legacy_json(&path) {
                    if n > 0 {
                        return Ok(n);
                    }
                }
                continue;
            }
            let Ok(data) = std::fs::read(&path) else {
                continue;
            };
            for key in &keys {
                let Ok(plain) = crypto::decrypt(key, &data) else {
                    continue;
                };
                let Ok(mut hosts) = serde_json::from_slice::<Vec<HostConfig>>(&plain) else {
                    continue;
                };
                if hosts.is_empty() {
                    continue;
                }
                Store::normalize(&mut hosts);
                let count = hosts.len();
                self.save_hosts(&hosts)?;
                return Ok(count);
            }
        }
        Ok(0)
    }

    fn set_data_dir(&self, dir: &str) -> Result<(), StoreError> {
        let mut guard = self.lock();
        guard.data_dir = Some(dir.to_string());
        guard
            .save(&self.settings_path)
            .map_err(StoreError::Settings)
    }
}

fn decode_key(b64: &str) -> Option<[u8; 32]> {
    let bytes = STANDARD.decode(b64).ok()?;
    if bytes.len() != 32 {
        return None;
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&bytes);
    Some(key)
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("尚未在设置中配置数据保存位置")]
    NoDataDir,
    #[error("数据加密密钥未初始化")]
    NoKey,
    #[error("主机数据已加密，请先输入密码解锁")]
    Locked,
    #[error("密码错误或密码配置无效: {0}")]
    Password(String),
    #[error("数据文件读写失败: {0}")]
    Io(#[from] std::io::Error),
    #[error("数据文件解析失败: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("数据序列化失败: {0}")]
    Serialize(serde_json::Error),
    #[error("加密/解密失败: {0}")]
    Crypto(String),
    #[error("设置保存失败: {0}")]
    Settings(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{AuthMethod, ConnectionKind, HostConfig};

    fn tmp_store() -> (Store, PathBuf) {
        let dir = std::env::temp_dir().join(format!("ssh-link-test-{}", uuid::Uuid::new_v4()));
        let data_dir = dir.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let store = Store::new(&dir);
        store
            .save_settings(SettingsView {
                data_dir: Some(data_dir.to_string_lossy().to_string()),
                ..Default::default()
            })
            .unwrap();
        (store, data_dir)
    }

    fn host(name: &str) -> HostConfig {
        HostConfig {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            group: String::new(),
            kind: ConnectionKind::Ssh,
            host: "127.0.0.1".into(),
            port: 22,
            username: "root".into(),
            auth: AuthMethod::Agent,
            terminal: "xterm-256color".into(),
            keepalive_interval: 30,
            notes: String::new(),
            ..Default::default()
        }
    }

    #[test]
    fn upsert_and_delete_roundtrip() {
        let (store, _) = tmp_store();
        let h = host("a");
        store.upsert(h.clone()).unwrap();
        assert_eq!(store.load_hosts().unwrap().len(), 1);
        assert_eq!(store.get(&h.id).unwrap().unwrap().name, "a");

        let mut updated = h.clone();
        updated.name = "b".into();
        store.upsert(updated).unwrap();
        assert_eq!(store.load_hosts().unwrap().len(), 1);

        assert!(store.delete(&h.id).unwrap());
        assert!(store.load_hosts().unwrap().is_empty());
    }

    #[test]
    fn hosts_file_is_encrypted() {
        let (store, data_dir) = tmp_store();
        store.upsert(host("top-secret-host")).unwrap();
        let raw = std::fs::read(data_dir.join("hosts.enc")).unwrap();
        let text = String::from_utf8_lossy(&raw);
        assert!(!text.contains("top-secret-host"));
        assert!(!text.contains("127.0.0.1"));
    }

    #[test]
    fn password_protects_hosts_file() {
        let (store, _data_dir) = tmp_store();
        store.upsert(host("protected-host")).unwrap();
        // No password yet: readable without unlocking.
        assert!(!store.has_password());
        assert!(!store.is_locked());

        store.set_password("hunter2pass").unwrap();
        assert!(store.has_password());

        // A fresh process (same config dir) must be locked until unlocked.
        let store2 = Store::new(store.settings_path.parent().unwrap());
        assert!(store2.has_password());
        assert!(store2.is_locked());
        assert!(store2.load_hosts().is_err(), "locked store must not load hosts");

        // Wrong password is rejected, correct password unlocks.
        assert!(!store2.unlock("wrong-password").unwrap());
        assert!(store2.is_locked());
        assert!(store2.unlock("hunter2pass").unwrap());
        assert!(!store2.is_locked());
        assert_eq!(store2.load_hosts().unwrap()[0].name, "protected-host");
    }

    #[test]
    fn password_shorter_than_four_chars_is_rejected() {
        let (store, _) = tmp_store();
        assert!(store.set_password("abc").is_err());
        assert!(!store.has_password());
    }

    #[test]
    fn migrates_legacy_plaintext_hosts_from_data_dir() {
        let dir = std::env::temp_dir().join(format!("ssh-link-mig-{}", uuid::Uuid::new_v4()));
        let data_dir = dir.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();

        // Plaintext hosts.json left behind by the 0.1.0 release.
        let legacy = data_dir.join("hosts.json");
        std::fs::write(
            &legacy,
            serde_json::to_string(&vec![host("legacy-host")]).unwrap(),
        )
        .unwrap();

        let store = Store::new(&dir);
        store
            .save_settings(SettingsView {
                data_dir: Some(data_dir.to_string_lossy().to_string()),
                ..Default::default()
            })
            .unwrap();

        let loaded = store.load_hosts().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "legacy-host");
        // Legacy file renamed so it is never imported twice.
        assert!(!legacy.exists());

        // Second start must not duplicate anything.
        let store2 = Store::new(&dir);
        let _ = store2.import_previous_dir(&data_dir);
        assert_eq!(store2.load_hosts().unwrap().len(), 1);
    }
}
