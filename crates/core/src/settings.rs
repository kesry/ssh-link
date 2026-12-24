//! Application settings, persisted to the config directory.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Settings as stored on disk (includes the data-encryption key).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default)]
    pub data_dir: Option<String>,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_font_family")]
    pub font_family: String,
    #[serde(default = "default_font_size")]
    pub font_size: u32,
    /// Terminal line height multiplier (x100, e.g. 100 = 1.0).
    #[serde(default = "default_line_height")]
    pub line_height: u32,
    /// Terminal letter spacing in pixels.
    #[serde(default = "default_letter_spacing")]
    pub letter_spacing: u32,
    #[serde(default = "default_keepalive")]
    pub keepalive_interval: u64,
    /// Base64-encoded 256-bit key used to encrypt the hosts file.
    /// Only used by pre-0.1.11 installs that never set a master password.
    #[serde(default)]
    pub encryption_key: Option<String>,
    /// Base64 salt for the master password (PBKDF2). Present once a password is set.
    #[serde(default)]
    pub password_salt: Option<String>,
    /// Base64 AES-GCM blob used to verify the password without decrypting hosts.
    #[serde(default)]
    pub password_check: Option<String>,
    /// Whether the MCP server may run (requires an unexpired authorization).
    #[serde(default)]
    pub mcp_enabled: bool,
    /// Local port the MCP server listens on.
    #[serde(default = "default_mcp_port")]
    pub mcp_port: u16,
    /// Unix epoch milliseconds until which the MCP access token is valid.
    #[serde(default)]
    pub mcp_authorized_until: i64,
    /// SHA-256 of the current MCP access token (the token itself is never stored).
    #[serde(default)]
    pub mcp_token_hash: String,
    /// Whether the optional AI command screening is switched on.
    #[serde(default)]
    pub ai_enabled: bool,
    /// OpenAI-compatible chat endpoint of the AI screening model.
    #[serde(default)]
    pub ai_endpoint: String,
    /// Model name asked for at `ai_endpoint`.
    #[serde(default)]
    pub ai_model: String,
    /// Base64 `nonce || ciphertext` of the AI API key, encrypted with the data
    /// key. The plaintext only ever exists in memory.
    #[serde(default)]
    pub ai_api_key_enc: Option<String>,
    /// 是否写入诊断日志（数据目录下的 adb.log）。
    #[serde(default = "default_true")]
    pub log_enabled: bool,
    /// 日志等级：off / error / info / debug。
    #[serde(default = "default_log_level")]
    pub log_level: String,
    /// 空闲多少分钟后重新锁上主密码，0 表示关闭。
    #[serde(default = "default_auto_lock")]
    pub auto_lock_minutes: u32,
    /// Base64 `nonce || ciphertext` of the local UI data (command history,
    /// snippets, send pages), encrypted with the data key. Those used to sit
    /// in browser localStorage as plaintext.
    #[serde(default)]
    pub local_data_enc: Option<String>,
}

/// Settings exposed to the UI (the encryption key is never sent to the frontend).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    #[serde(default)]
    pub data_dir: Option<String>,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_font_family")]
    pub font_family: String,
    #[serde(default = "default_font_size")]
    pub font_size: u32,
    /// Terminal line height multiplier (x100, e.g. 100 = 1.0).
    #[serde(default = "default_line_height")]
    pub line_height: u32,
    /// Terminal letter spacing in pixels.
    #[serde(default = "default_letter_spacing")]
    pub letter_spacing: u32,
    #[serde(default = "default_keepalive")]
    pub keepalive_interval: u64,
    #[serde(default)]
    pub mcp_enabled: bool,
    #[serde(default = "default_mcp_port")]
    pub mcp_port: u16,
    #[serde(default)]
    pub mcp_authorized_until: i64,
    /// SHA-256 of the current MCP access token (never sent as plaintext).
    #[serde(default)]
    pub mcp_token_hash: String,
    #[serde(default)]
    pub ai_enabled: bool,
    #[serde(default)]
    pub ai_endpoint: String,
    #[serde(default)]
    pub ai_model: String,
    /// 是否写入诊断日志。
    #[serde(default = "default_true")]
    pub log_enabled: bool,
    /// 日志等级：off / error / info / debug。
    #[serde(default = "default_log_level")]
    pub log_level: String,
    /// 空闲多少分钟后重新锁上主密码，0 表示关闭。
    #[serde(default = "default_auto_lock")]
    pub auto_lock_minutes: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            data_dir: None,
            theme: default_theme(),
            font_family: default_font_family(),
            font_size: default_font_size(),
            line_height: default_line_height(),
            letter_spacing: default_letter_spacing(),
            keepalive_interval: default_keepalive(),
            encryption_key: None,
            password_salt: None,
            password_check: None,
            mcp_enabled: false,
            mcp_port: default_mcp_port(),
            mcp_authorized_until: 0,
            mcp_token_hash: String::new(),
            ai_enabled: false,
            ai_endpoint: String::new(),
            ai_model: String::new(),
            ai_api_key_enc: None,
            log_enabled: default_true(),
            log_level: default_log_level(),
            auto_lock_minutes: default_auto_lock(),
            local_data_enc: None,
        }
    }
}

impl Default for SettingsView {
    fn default() -> Self {
        Self {
            data_dir: None,
            theme: default_theme(),
            font_family: default_font_family(),
            font_size: default_font_size(),
            line_height: default_line_height(),
            letter_spacing: default_letter_spacing(),
            keepalive_interval: default_keepalive(),
            mcp_enabled: false,
            mcp_port: default_mcp_port(),
            mcp_authorized_until: 0,
            mcp_token_hash: String::new(),
            ai_enabled: false,
            ai_endpoint: String::new(),
            ai_model: String::new(),
            log_enabled: default_true(),
            log_level: default_log_level(),
            auto_lock_minutes: default_auto_lock(),
        }
    }
}

impl Settings {
    /// Load settings from `path`.
    ///
    /// Returns the settings plus a flag saying whether a settings file is
    /// still sitting on disk in an unusable state. A damaged file is moved
    /// aside first (never overwritten: it may still hold the salt needed to
    /// decrypt `hosts.enc`); when even moving it aside fails the flag is
    /// `true` and callers must refuse to write a fresh file over it.
    pub fn load(path: &Path) -> (Self, bool) {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return (Self::default(), false);
            }
            Err(e) => {
                let damaged = preserve_damaged(path).is_err();
                eprintln!("[settings] cannot read {}: {e}", path.display());
                return (Self::default(), damaged);
            }
        };
        match serde_json::from_str(&text) {
            Ok(settings) => (settings, false),
            Err(e) => {
                let damaged = preserve_damaged(path).is_err();
                eprintln!("[settings] invalid settings {}: {e}", path.display());
                (Self::default(), damaged)
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        crate::fsio::write_atomic(path, json.as_bytes()).map_err(|e| e.to_string())
    }

    pub fn view(&self) -> SettingsView {
        SettingsView {
            data_dir: self.data_dir.clone(),
            theme: self.theme.clone(),
            font_family: self.font_family.clone(),
            font_size: self.font_size,
            line_height: self.line_height,
            letter_spacing: self.letter_spacing,
            keepalive_interval: self.keepalive_interval,
            mcp_enabled: self.mcp_enabled,
            mcp_port: self.mcp_port,
            mcp_authorized_until: self.mcp_authorized_until,
            mcp_token_hash: self.mcp_token_hash.clone(),
            ai_enabled: self.ai_enabled,
            ai_endpoint: self.ai_endpoint.clone(),
            ai_model: self.ai_model.clone(),
            log_enabled: self.log_enabled,
            log_level: self.log_level.clone(),
            auto_lock_minutes: self.auto_lock_minutes,
        }
    }

    pub fn apply_view(&mut self, view: &SettingsView) {
        self.data_dir = view.data_dir.clone();
        self.theme = view.theme.clone();
        self.font_family = view.font_family.clone();
        self.font_size = view.font_size;
        self.line_height = view.line_height;
        self.letter_spacing = view.letter_spacing;
        self.keepalive_interval = view.keepalive_interval;
        self.mcp_enabled = view.mcp_enabled;
        self.mcp_port = view.mcp_port;
        self.mcp_authorized_until = view.mcp_authorized_until;
        self.mcp_token_hash = view.mcp_token_hash.clone();
        self.ai_enabled = view.ai_enabled;
        self.ai_endpoint = view.ai_endpoint.clone();
        self.ai_model = view.ai_model.clone();
        self.log_enabled = view.log_enabled;
        self.log_level = view.log_level.clone();
        self.auto_lock_minutes = view.auto_lock_minutes.min(24 * 60);
    }
}

fn default_theme() -> String {
    "dark".to_string()
}

fn default_font_family() -> String {
    "'JetBrains Mono', Menlo, Consolas, monospace".to_string()
}

fn default_font_size() -> u32 {
    13
}

fn default_line_height() -> u32 {
    100
}

fn default_letter_spacing() -> u32 {
    0
}

fn default_auto_lock() -> u32 {
    15
}

fn default_keepalive() -> u64 {
    30
}

fn default_mcp_port() -> u16 {
    8642
}

fn default_true() -> bool {
    true
}

fn default_log_level() -> String {
    "info".to_string()
}

/// Move a damaged settings file aside so it is preserved for manual recovery.
fn preserve_damaged(path: &Path) -> std::io::Result<PathBuf> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let backup = path.with_extension(format!("json.damaged-{stamp}"));
    match std::fs::rename(path, &backup) {
        Ok(()) => {
            eprintln!("[settings] damaged file preserved as {}", backup.display());
            Ok(backup)
        }
        Err(e) => {
            eprintln!(
                "[settings] damaged file could not be moved aside ({}): {e}",
                path.display()
            );
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path() -> PathBuf {
        std::env::temp_dir()
            .join(format!("ssh-link-settings-{}", uuid::Uuid::new_v4()))
            .join("settings.json")
    }

    #[test]
    fn missing_file_means_defaults_and_not_damaged() {
        let path = temp_path();
        let (settings, damaged) = Settings::load(&path);
        assert!(!damaged);
        assert_eq!(settings.mcp_port, default_mcp_port());
    }

    #[test]
    fn damaged_file_is_preserved_instead_of_being_overwritten() {
        let path = temp_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{ not json").unwrap();
        let (settings, damaged) = Settings::load(&path);
        // The file was moved aside, so later writes cannot destroy it.
        assert!(!damaged);
        assert!(!path.exists());
        let preserved: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("settings.json.damaged-")
            })
            .collect();
        assert_eq!(preserved.len(), 1);
        assert_eq!(
            std::fs::read_to_string(preserved[0].path()).unwrap(),
            "{ not json"
        );
        assert_eq!(settings.mcp_port, default_mcp_port());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn round_trip_keeps_ai_fields_but_the_view_never_carries_the_key() {
        let path = temp_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let settings = Settings {
            ai_enabled: true,
            ai_endpoint: "http://10.0.0.1:11434/v1".into(),
            ai_model: "qwen".into(),
            ai_api_key_enc: Some("secret-blob".into()),
            ..Settings::default()
        };
        settings.save(&path).unwrap();
        let (loaded, damaged) = Settings::load(&path);
        assert!(!damaged);
        assert_eq!(loaded.ai_endpoint, "http://10.0.0.1:11434/v1");
        let view_json = serde_json::to_string(&loaded.view()).unwrap();
        assert!(view_json.contains("aiEndpoint"));
        assert!(!view_json.contains("secret-blob"));
        // Applying the view back must not drop the encrypted key.
        let mut again = loaded.clone();
        again.apply_view(&loaded.view());
        assert_eq!(again.ai_api_key_enc.as_deref(), Some("secret-blob"));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn auto_lock_defaults_and_view_round_trip() {
        let path = temp_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // Older files have no autoLockMinutes: fall back to the 15 minute default.
        std::fs::write(&path, r#"{"mcpPort":8642}"#).unwrap();
        let (loaded, damaged) = Settings::load(&path);
        assert!(!damaged);
        assert_eq!(loaded.auto_lock_minutes, 15);

        let mut view = loaded.view();
        assert_eq!(view.auto_lock_minutes, 15);
        view.auto_lock_minutes = 30;
        let mut settings = loaded.clone();
        settings.apply_view(&view);
        assert_eq!(settings.auto_lock_minutes, 30);

        // Out-of-range values are clamped instead of locking forever.
        view.auto_lock_minutes = 99_999;
        settings.apply_view(&view);
        assert_eq!(settings.auto_lock_minutes, 24 * 60);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
