//! Persistence: application settings plus the encrypted hosts data file.
//!
//! The hosts file lives in the user-configured data directory and is encrypted
//! with AES-256-GCM, so host addresses, usernames and passwords never hit disk
//! in plaintext.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use base64::{engine::general_purpose::STANDARD, Engine};

use crate::crypto;
use crate::fsio;
use crate::models::HostConfig;
use crate::settings::{Settings, SettingsView};

/// Shortest master password accepted when (re)setting one.
pub const MIN_PASSWORD_LEN: usize = 8;

/// Optional AI screening model configuration (see `aiGuard.ts`).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AiConfig {
    pub enabled: bool,
    pub endpoint: String,
    pub model: String,
    /// Plaintext API key. Filled in by [`Store::ai_config`] for the UI; when
    /// saving, `None` leaves the stored key untouched and `Some("")` clears it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
}

/// Central data manager: settings + hosts.
pub struct Store {
    settings_path: PathBuf,
    inner: Mutex<Settings>,
    /// Key derived from the master password after a successful unlock.
    unlocked_key: Mutex<Option<[u8; 32]>>,
    /// The settings file on disk is unusable and could not be moved aside.
    /// Nothing may be saved over it until the user fixes the file.
    settings_damaged: bool,
}

impl Store {
    pub fn new(config_dir: impl Into<PathBuf>) -> Self {
        let config_dir = config_dir.into();
        let settings_path = config_dir.join("settings.json");
        let (settings, settings_damaged) = Settings::load(&settings_path);
        Self {
            settings_path,
            inner: Mutex::new(settings),
            unlocked_key: Mutex::new(None),
            settings_damaged,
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
        *self.unlocked_key.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Forget the unlocked key: the hosts file needs the password again.
    pub fn lock_hosts(&self) {
        *self.unlocked_key.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    /// Refuse to write over a settings file that could not be read.
    fn ensure_writable(&self) -> Result<(), StoreError> {
        if self.settings_damaged {
            return Err(StoreError::Settings(format!(
                "设置文件 {} 无法读取且无法备份，为避免覆盖其中的密钥信息已停止保存；请手动修复或移走该文件后重启",
                self.settings_path.display()
            )));
        }
        Ok(())
    }

    /// Set (or change) the master password and re-encrypt existing hosts.
    ///
    /// Ordering matters here: a failure at any step must leave the hosts
    /// decryptable with the *old* credentials. So the hosts are first
    /// re-encrypted into a temporary file with the new key; only when that
    /// succeeded are the settings switched, and the new file is renamed into
    /// place last. Any read error while loading the hosts aborts the change —
    /// treating it as "no hosts" would have replaced every saved host with an
    /// empty list.
    pub fn set_password(&self, password: &str) -> Result<(), StoreError> {
        let password = password.trim();
        if password.chars().count() < MIN_PASSWORD_LEN {
            return Err(StoreError::Password(format!(
                "密码至少需要 {MIN_PASSWORD_LEN} 个字符"
            )));
        }
        if self.is_locked() {
            return Err(StoreError::Locked);
        }
        self.ensure_writable()?;

        // Read hosts with whatever key currently works (legacy or unlocked).
        let hosts_path = self.hosts_path();
        let mut hosts = match self.load_hosts() {
            Ok(hosts) => hosts,
            // No key exists at all (very old install): the file cannot be
            // decrypted by anything, so keep it beside the new one and start
            // fresh. Any other error may still be recoverable → stop here.
            Err(StoreError::NoKey) => {
                self.preserve_orphaned_hosts()?;
                Vec::new()
            }
            Err(e) => return Err(e),
        };
        // Make sure ids are stable for the merge-free rewrite below.
        Store::normalize(&mut hosts);

        let salt = crypto::random_bytes(16).map_err(StoreError::Crypto)?;
        let key = crypto::derive_key(password, &salt).map_err(StoreError::Crypto)?;
        let check =
            crypto::encrypt(&key, crypto::PASSWORD_CHECK_PLAINTEXT).map_err(StoreError::Crypto)?;

        // 1a) Re-encrypt the local UI data (history / snippets / send pages)
        //     with the new key as well. A read error aborts the change.
        let local_data_enc = match self.local_data() {
            Ok(None) => None,
            Ok(Some(plain)) => Some(
                STANDARD
                    .encode(crypto::encrypt(&key, plain.as_bytes()).map_err(StoreError::Crypto)?),
            ),
            // No old key exists: the blob is already unreadable, drop it.
            Err(StoreError::NoKey) => None,
            Err(e) => return Err(e),
        };

        // 1) Re-encrypt the hosts into a temporary file with the new key.
        let pending = match &hosts_path {
            Some(path) if path.exists() => {
                let tmp = adjacent_temp_path(path);
                let enc = encrypt_hosts(&key, &hosts)?;
                fsio::write_atomic(&tmp, &enc).map_err(StoreError::Io)?;
                Some((path.clone(), tmp))
            }
            _ => None,
        };

        // 2) Switch the settings to the new password (atomically).
        let previous = self.lock().clone();
        {
            let mut guard = self.lock();
            guard.password_salt = Some(STANDARD.encode(&salt));
            guard.password_check = Some(STANDARD.encode(&check));
            guard.local_data_enc = local_data_enc;
            // The raw key must never stay on disk once a password protects it.
            guard.encryption_key = None;
            if let Err(e) = guard.save(&self.settings_path) {
                if let Some((_, tmp)) = &pending {
                    let _ = std::fs::remove_file(tmp);
                }
                return Err(StoreError::Settings(e));
            }
        }

        // 3) Put the re-encrypted hosts in place. If that fails, roll the
        //    settings back so the old password still opens the old file.
        if let Some((path, tmp)) = pending {
            if let Err(e) = std::fs::rename(&tmp, &path) {
                let _ = std::fs::remove_file(&tmp);
                *self.lock() = previous;
                let rollback = self.lock().save(&self.settings_path);
                return Err(StoreError::Io(std::io::Error::other(format!(
                    "替换主机数据文件失败：{e}；设置已回滚{}",
                    if rollback.is_ok() {
                        ""
                    } else {
                        "（设置回滚也失败了，请勿关闭程序并立即备份设置目录）"
                    }
                ))));
            }
        }
        *self.unlocked_key.lock().unwrap_or_else(|p| p.into_inner()) = Some(key);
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
        self.ensure_writable()?;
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

    /// Configuration of the optional AI screening model. The API key is
    /// stored encrypted with the data key, so it is only available once the
    /// hosts are unlocked.
    pub fn ai_config(&self) -> Result<AiConfig, StoreError> {
        let (enabled, endpoint, model, enc) = {
            let guard = self.lock();
            (
                guard.ai_enabled,
                guard.ai_endpoint.clone(),
                guard.ai_model.clone(),
                guard.ai_api_key_enc.clone(),
            )
        };
        let mut config = AiConfig {
            enabled,
            endpoint,
            model,
            api_key: None,
        };
        if let Some(enc) = enc {
            let blob = STANDARD
                .decode(&enc)
                .map_err(|e| StoreError::Crypto(e.to_string()))?;
            let plain = crypto::decrypt(&self.key()?, &blob).map_err(StoreError::Crypto)?;
            config.api_key = Some(String::from_utf8_lossy(&plain).into_owned());
        }
        Ok(config)
    }

    /// Save the AI screening configuration. `api_key: None` keeps the stored
    /// key, `Some("")` removes it.
    pub fn save_ai_config(&self, config: &AiConfig) -> Result<(), StoreError> {
        self.ensure_writable()?;
        let encrypted = match &config.api_key {
            None => None,
            Some(key) if key.is_empty() => None,
            Some(key) => {
                let blob =
                    crypto::encrypt(&self.key()?, key.as_bytes()).map_err(StoreError::Crypto)?;
                Some(STANDARD.encode(blob))
            }
        };
        let mut guard = self.lock();
        guard.ai_enabled = config.enabled;
        guard.ai_endpoint = config.endpoint.trim().to_string();
        guard.ai_model = config.model.trim().to_string();
        if config.api_key.is_some() {
            guard.ai_api_key_enc = encrypted;
        }
        guard
            .save(&self.settings_path)
            .map_err(StoreError::Settings)
    }

    /// Local UI data (command history, snippets, send pages) that used to live
    /// in browser localStorage as plaintext. Stored as one AES-GCM blob inside
    /// the settings file, encrypted with the same key as the hosts.
    pub fn local_data(&self) -> Result<Option<String>, StoreError> {
        let enc = self.lock().local_data_enc.clone();
        let Some(enc) = enc else {
            return Ok(None);
        };
        let blob = STANDARD
            .decode(&enc)
            .map_err(|e| StoreError::Crypto(e.to_string()))?;
        let plain = crypto::decrypt(&self.key()?, &blob).map_err(StoreError::Crypto)?;
        Ok(Some(String::from_utf8_lossy(&plain).into_owned()))
    }

    pub fn save_local_data(&self, json: &str) -> Result<(), StoreError> {
        self.ensure_writable()?;
        let blob = crypto::encrypt(&self.key()?, json.as_bytes()).map_err(StoreError::Crypto)?;
        let mut guard = self.lock();
        guard.local_data_enc = Some(STANDARD.encode(blob));
        guard
            .save(&self.settings_path)
            .map_err(StoreError::Settings)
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
        let key = self.key()?;
        let enc = encrypt_hosts(&key, hosts)?;
        fsio::write_atomic(&path, &enc).map_err(StoreError::Io)?;
        Ok(())
    }

    /// Add imported hosts without discarding the ones already saved: an
    /// imported host replaces a saved host only when both have the same id.
    /// Returns how many hosts were added or updated.
    pub fn merge_hosts(&self, mut incoming: Vec<HostConfig>) -> Result<usize, StoreError> {
        Store::normalize(&mut incoming);
        if incoming.is_empty() {
            return Ok(0);
        }
        let mut hosts = self.load_hosts()?;
        let mut changed = 0;
        for host in incoming {
            match hosts.iter_mut().find(|h| h.id == host.id) {
                Some(existing) => {
                    *existing = host;
                    changed += 1;
                }
                None => {
                    hosts.push(host);
                    changed += 1;
                }
            }
        }
        self.save_hosts(&hosts)?;
        Ok(changed)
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
        // Only now, with the encrypted copy verified, drop the plaintext
        // original: it holds every password in clear text.
        self.remove_plaintext_after_migration(legacy_path);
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

    /// An existing hosts file that no available key can decrypt: keep it next
    /// to the new one instead of silently replacing it.
    fn preserve_orphaned_hosts(&self) -> Result<(), StoreError> {
        let Some(path) = self.hosts_path() else {
            return Ok(());
        };
        if !path.exists() {
            return Ok(());
        }
        let stamp = unix_stamp();
        let kept = path.with_extension(format!("enc.orphaned-{stamp}"));
        std::fs::rename(&path, kept).map_err(|e| {
            StoreError::Io(std::io::Error::other(format!(
                "无法备份旧的主机数据文件：{e}"
            )))
        })
    }

    /// Delete a legacy plaintext hosts file, but only after checking that the
    /// encrypted copy written from it can be read back.
    fn remove_plaintext_after_migration(&self, legacy_path: &Path) {
        let readable = self
            .load_hosts()
            .map(|hosts| !hosts.is_empty())
            .unwrap_or(false);
        if !readable {
            // Keep the original (renamed, as earlier releases did) for safety.
            let _ = std::fs::rename(legacy_path, legacy_path.with_extension("json.migrated"));
            return;
        }
        let _ = std::fs::remove_file(legacy_path);
        let _ = std::fs::remove_file(legacy_path.with_extension("json.migrated"));
    }

    /// Remove the `hosts.json.migrated` copies left behind by earlier releases
    /// (they still contain every password in plaintext), once the current
    /// encrypted hosts file is known to be readable.
    pub fn remove_migrated_plaintext_leftovers(&self, dir: &Path) {
        let leftover = dir.join("hosts.json").with_extension("json.migrated");
        if !leftover.exists() {
            return;
        }
        let readable = self
            .load_hosts()
            .map(|hosts| !hosts.is_empty())
            .unwrap_or(false);
        if readable {
            let _ = std::fs::remove_file(leftover);
        }
    }
}

fn unix_stamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn encrypt_hosts(key: &[u8; 32], hosts: &[HostConfig]) -> Result<Vec<u8>, StoreError> {
    let json = serde_json::to_vec(hosts).map_err(StoreError::Serialize)?;
    crypto::encrypt(key, &json).map_err(StoreError::Crypto)
}

/// A not-yet-existing path in the same directory as `path`.
fn adjacent_temp_path(path: &Path) -> PathBuf {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    dir.join(format!(".{name}.new-{}", uuid::Uuid::new_v4()))
}

/// Resolve a recording path supplied by the UI.
///
/// Only regular `.cast` files directly inside `<data_dir>/session` are
/// accepted, after resolving symlinks — the webview must not be able to read
/// or delete arbitrary files through the recording commands.
pub fn safe_recording_path(data_dir: &str, requested: &str) -> Result<PathBuf, String> {
    let requested = Path::new(requested);
    if requested
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("录屏路径无效".to_string());
    }
    let dir = Path::new(data_dir).join("session");
    let dir = std::fs::canonicalize(&dir).map_err(|_| "录屏目录不存在".to_string())?;
    let path = std::fs::canonicalize(requested).map_err(|e| format!("录屏文件不存在：{e}"))?;
    if !path.starts_with(&dir) || path.parent() != Some(dir.as_path()) {
        return Err("只允许访问录屏目录中的文件".to_string());
    }
    if path.extension().and_then(|e| e.to_str()) != Some("cast") {
        return Err("只允许访问 .cast 录屏文件".to_string());
    }
    if !path.is_file() {
        return Err("录屏路径无效".to_string());
    }
    Ok(path)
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
        assert!(
            store2.load_hosts().is_err(),
            "locked store must not load hosts"
        );

        // Wrong password is rejected, correct password unlocks.
        assert!(!store2.unlock("wrong-password").unwrap());
        assert!(store2.is_locked());
        assert!(store2.unlock("hunter2pass").unwrap());
        assert!(!store2.is_locked());
        assert_eq!(store2.load_hosts().unwrap()[0].name, "protected-host");
    }

    #[test]
    fn password_shorter_than_the_minimum_is_rejected() {
        let (store, _) = tmp_store();
        assert!(store.set_password("abc").is_err());
        assert!(store
            .set_password(&"x".repeat(MIN_PASSWORD_LEN - 1))
            .is_err());
        assert!(!store.has_password());
    }

    #[test]
    fn changing_the_password_keeps_every_host_readable_with_the_new_one() {
        let (store, data_dir) = tmp_store();
        store.upsert(host("one")).unwrap();
        store.upsert(host("two")).unwrap();
        store.set_password("first-password").unwrap();
        store.set_password("second-password").unwrap();

        // A fresh process is locked and only accepts the latest password.
        let reopened = Store::new(data_dir.parent().unwrap());
        assert!(reopened.is_locked());
        assert!(reopened.load_hosts().is_err());
        assert!(!reopened.unlock("first-password").unwrap());
        assert!(reopened.unlock("second-password").unwrap());
        let hosts = reopened.load_hosts().unwrap();
        assert_eq!(hosts.len(), 2);
        assert!(hosts.iter().any(|h| h.name == "one"));
        assert!(hosts.iter().any(|h| h.name == "two"));
    }

    #[test]
    fn changing_the_password_never_replaces_unreadable_hosts_with_nothing() {
        let (store, data_dir) = tmp_store();
        store.upsert(host("keep-me")).unwrap();
        let path = data_dir.join("hosts.enc");
        std::fs::write(&path, b"this is not ciphertext").unwrap();

        assert!(store.set_password("a-long-password").is_err());
        // The unreadable file is left exactly as it was, not overwritten with
        // an empty list encrypted under the new password.
        assert_eq!(std::fs::read(&path).unwrap(), b"this is not ciphertext");
        assert!(!store.has_password());
    }

    #[test]
    fn lock_requires_the_password_again() {
        let (store, _) = tmp_store();
        store.upsert(host("secret")).unwrap();
        store.set_password("a-long-password").unwrap();
        assert!(!store.is_locked());
        store.lock_hosts();
        assert!(store.is_locked());
        assert!(matches!(store.load_hosts(), Err(StoreError::Locked)));
        assert!(store.unlock("a-long-password").unwrap());
        assert_eq!(store.load_hosts().unwrap().len(), 1);
    }

    #[test]
    fn merge_adds_new_hosts_and_updates_matching_ids() {
        let (store, _) = tmp_store();
        let existing = host("old-name");
        store.upsert(existing.clone()).unwrap();

        let mut updated = existing.clone();
        updated.name = "new-name".into();
        let added = host("added");
        assert_eq!(store.merge_hosts(vec![updated, added.clone()]).unwrap(), 2);

        let hosts = store.load_hosts().unwrap();
        assert_eq!(hosts.len(), 2);
        assert_eq!(store.get(&existing.id).unwrap().unwrap().name, "new-name");
        assert!(store.get(&added.id).unwrap().is_some());
        assert_eq!(store.merge_hosts(Vec::new()).unwrap(), 0);
    }

    #[test]
    fn recording_paths_are_limited_to_the_session_folder() {
        let (_store, data_dir) = tmp_store();
        let session = data_dir.join("session");
        std::fs::create_dir_all(&session).unwrap();
        let inside = session.join("ok.cast");
        std::fs::write(&inside, "{}").unwrap();
        let data_dir = data_dir.to_string_lossy().into_owned();
        assert_eq!(
            safe_recording_path(&data_dir, &inside.to_string_lossy()).unwrap(),
            std::fs::canonicalize(&inside).unwrap()
        );

        let outside = data_dir.clone();
        let outside = Path::new(&outside).join("settings.json");
        std::fs::write(&outside, "{}").unwrap();
        assert!(safe_recording_path(&data_dir, &outside.to_string_lossy()).is_err());
        assert!(safe_recording_path(&data_dir, "/etc/passwd").is_err());
        assert!(
            safe_recording_path(&data_dir, &format!("{}/../hosts.enc", session.display())).is_err()
        );

        let wrong_type = session.join("notes.txt");
        std::fs::write(&wrong_type, "x").unwrap();
        assert!(safe_recording_path(&data_dir, &wrong_type.to_string_lossy()).is_err());

        #[cfg(unix)]
        {
            // A symlink inside the folder that points elsewhere is refused too.
            let link = session.join("link.cast");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert!(safe_recording_path(&data_dir, &link.to_string_lossy()).is_err());
        }
    }

    #[test]
    fn ai_config_round_trips_with_the_key_encrypted() {
        let (store, _) = tmp_store();
        store
            .save_ai_config(&AiConfig {
                enabled: true,
                endpoint: " http://10.0.0.1:11434/v1 ".into(),
                model: "qwen".into(),
                api_key: Some("sk-test-key".into()),
            })
            .unwrap();
        let raw = std::fs::read_to_string(store.settings_path.clone()).unwrap();
        assert!(
            !raw.contains("sk-test-key"),
            "api key must not be stored in plaintext"
        );
        let loaded = store.ai_config().unwrap();
        assert_eq!(loaded.endpoint, "http://10.0.0.1:11434/v1");
        assert_eq!(loaded.api_key.as_deref(), Some("sk-test-key"));

        // `None` keeps the stored key, an empty string clears it.
        store
            .save_ai_config(&AiConfig {
                api_key: None,
                ..loaded.clone()
            })
            .unwrap();
        assert_eq!(
            store.ai_config().unwrap().api_key.as_deref(),
            Some("sk-test-key")
        );
        store
            .save_ai_config(&AiConfig {
                api_key: Some(String::new()),
                ..loaded
            })
            .unwrap();
        assert_eq!(store.ai_config().unwrap().api_key, None);
    }

    #[test]
    fn local_data_is_encrypted_and_survives_password_changes() {
        let (store, _) = tmp_store();
        let payload = r#"{"version":1,"history":["ls -la"],"snippets":[],"send":null}"#;
        store.save_local_data(payload).unwrap();

        // Not stored in clear text in the settings file.
        let raw = std::fs::read_to_string(store.settings_path.clone()).unwrap();
        assert!(!raw.contains("ls -la"));
        assert!(raw.contains("localDataEnc"));
        assert_eq!(store.local_data().unwrap().as_deref(), Some(payload));

        // Re-encrypted with the new key when the master password changes.
        store.set_password("a-long-password").unwrap();
        assert_eq!(store.local_data().unwrap().as_deref(), Some(payload));

        // A fresh process cannot read it until the password is entered.
        let reopened = Store::new(store.settings_path.parent().unwrap());
        assert!(reopened.local_data().is_err());
        assert!(reopened.save_local_data(payload).is_err());
        assert!(reopened.unlock("a-long-password").unwrap());
        assert_eq!(reopened.local_data().unwrap().as_deref(), Some(payload));

        reopened.lock_hosts();
        assert!(reopened.local_data().is_err());
    }

    #[cfg(unix)]
    #[test]
    fn settings_that_cannot_be_moved_aside_are_never_overwritten() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("ssh-link-dmg-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), "{ broken").unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();

        let store = Store::new(&dir);
        let result = store.save_settings(SettingsView::default());

        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(result, Err(StoreError::Settings(_))));
        assert_eq!(
            std::fs::read_to_string(dir.join("settings.json")).unwrap(),
            "{ broken"
        );
        let _ = std::fs::remove_dir_all(dir);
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
        // The plaintext original is deleted once the encrypted copy verified.
        assert!(!legacy.exists());
        assert!(!data_dir.join("hosts.json.migrated").exists());

        // Second start must not duplicate anything.
        let store2 = Store::new(&dir);
        let _ = store2.import_previous_dir(&data_dir);
        assert_eq!(store2.load_hosts().unwrap().len(), 1);
    }
}
