//! Application settings, persisted to the config directory.

use std::path::Path;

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
    #[serde(default = "default_keepalive")]
    pub keepalive_interval: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            data_dir: None,
            theme: default_theme(),
            font_family: default_font_family(),
            font_size: default_font_size(),
            keepalive_interval: default_keepalive(),
            encryption_key: None,
            password_salt: None,
            password_check: None,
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
            keepalive_interval: default_keepalive(),
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| e.to_string())
    }

    pub fn view(&self) -> SettingsView {
        SettingsView {
            data_dir: self.data_dir.clone(),
            theme: self.theme.clone(),
            font_family: self.font_family.clone(),
            font_size: self.font_size,
            keepalive_interval: self.keepalive_interval,
        }
    }

    pub fn apply_view(&mut self, view: &SettingsView) {
        self.data_dir = view.data_dir.clone();
        self.theme = view.theme.clone();
        self.font_family = view.font_family.clone();
        self.font_size = view.font_size;
        self.keepalive_interval = view.keepalive_interval;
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

fn default_keepalive() -> u64 {
    30
}
