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
    /// Run dangerous-command detection for AI/MCP driven commands.
    #[serde(default = "default_ai_guard")]
    pub ai_guard: bool,
    /// 是否写入诊断日志（数据目录下的 adb.log）。
    #[serde(default = "default_true")]
    pub log_enabled: bool,
    /// 日志等级：off / error / info / debug。
    #[serde(default = "default_log_level")]
    pub log_level: String,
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
    #[serde(default = "default_ai_guard")]
    pub ai_guard: bool,
    /// 是否写入诊断日志。
    #[serde(default = "default_true")]
    pub log_enabled: bool,
    /// 日志等级：off / error / info / debug。
    #[serde(default = "default_log_level")]
    pub log_level: String,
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
            ai_guard: default_ai_guard(),
            log_enabled: default_true(),
            log_level: default_log_level(),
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
            ai_guard: default_ai_guard(),
            log_enabled: default_true(),
            log_level: default_log_level(),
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
            line_height: self.line_height,
            letter_spacing: self.letter_spacing,
            keepalive_interval: self.keepalive_interval,
            mcp_enabled: self.mcp_enabled,
            mcp_port: self.mcp_port,
            mcp_authorized_until: self.mcp_authorized_until,
            mcp_token_hash: self.mcp_token_hash.clone(),
            ai_guard: self.ai_guard,
            log_enabled: self.log_enabled,
            log_level: self.log_level.clone(),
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
        self.ai_guard = view.ai_guard;
        self.log_enabled = view.log_enabled;
        self.log_level = view.log_level.clone();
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

fn default_keepalive() -> u64 {
    30
}

fn default_mcp_port() -> u16 {
    8642
}

fn default_ai_guard() -> bool {
    true
}

fn default_true() -> bool {
    true
}

fn default_log_level() -> String {
    "info".to_string()
}
