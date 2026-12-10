//! Data models shared across the ssh-link backend.

use serde::{Deserialize, Serialize};

/// How a connection authenticates to the remote host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AuthMethod {
    /// Try the SSH agent only (no credentials configured).
    Agent,
    /// Password authentication.
    Password {
        #[serde(rename = "password")]
        password: String,
    },
    /// Private key authentication.
    PrivateKey {
        #[serde(rename = "keyPath")]
        key_path: String,
        #[serde(rename = "passphrase")]
        passphrase: Option<String>,
    },
}

impl AuthMethod {
    pub fn is_password(&self) -> bool {
        matches!(self, AuthMethod::Password { .. })
    }
}

/// A saved SSH host / connection profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostConfig {
    /// Stable unique id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Optional group/folder name. Empty string means "ungrouped".
    #[serde(default)]
    pub group: String,
    /// Hostname or IP address.
    pub host: String,
    /// TCP port.
    #[serde(default = "default_port")]
    pub port: u16,
    /// Login user.
    pub username: String,
    /// Authentication method.
    pub auth: AuthMethod,
    /// Terminal type reported to the server (usually `xterm-256color`).
    #[serde(default = "default_terminal")]
    pub terminal: String,
    /// Keep-alive interval in seconds. `0` disables keep-alive.
    #[serde(default = "default_keepalive")]
    pub keepalive_interval: u64,
    /// Free-form notes shown in the UI.
    #[serde(default)]
    pub notes: String,
}

impl HostConfig {
    /// `user@host` style summary used in tabs and the status bar.
    pub fn summary(&self) -> String {
        format!("{}@{}", self.username, self.host)
    }
}

fn default_port() -> u16 {
    22
}

fn default_terminal() -> String {
    "xterm-256color".to_string()
}

fn default_keepalive() -> u64 {
    30
}

/// Lifecycle state of a single terminal session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionStatus {
    Connecting,
    Connected,
    Error,
    Closed,
}

impl SessionStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            SessionStatus::Connecting => "connecting",
            SessionStatus::Connected => "connected",
            SessionStatus::Error => "error",
            SessionStatus::Closed => "closed",
        }
    }
}

/// A running terminal session (one open SSH connection + PTY).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub id: String,
    pub host_id: String,
    /// Display name for the tab.
    pub name: String,
    pub user: String,
    pub host: String,
    pub port: u16,
    pub status: SessionStatus,
    /// Human readable status/error message.
    #[serde(default)]
    pub message: String,
}

/// One entry in a remote directory listing.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    /// Modification time, Unix epoch seconds (0 when unknown).
    pub modified: u64,
    /// `ls -l` style permissions, e.g. `drwxr-xr-x`.
    pub permissions: String,
}

/// One mounted filesystem's usage.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskInfo {
    pub mount: String,
    pub used: u64,
    pub total: u64,
    pub percent: f32,
}

/// A snapshot of remote system metrics.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Metrics {
    pub hostname: String,
    pub os: String,
    pub arch: String,
    pub kernel: String,
    /// Uptime in seconds.
    pub uptime: u64,
    pub cpu_count: u32,
    pub cpu_percent: f32,
    pub user_percent: f32,
    pub sys_percent: f32,
    pub iowait_percent: f32,
    pub mem_total: u64,
    pub mem_used: u64,
    pub mem_percent: f32,
    pub swap_total: u64,
    pub swap_used: u64,
    pub swap_percent: f32,
    pub net_iface: String,
    /// Receive rate in bytes/second.
    pub rx_rate: f64,
    /// Transmit rate in bytes/second.
    pub tx_rate: f64,
    pub disks: Vec<DiskInfo>,
}

impl Metrics {
    pub fn disk_percent(&self) -> f32 {
        self.disks
            .iter()
            .find(|d| d.mount == "/")
            .map(|d| d.percent)
            .unwrap_or(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_summary_is_user_at_host() {
        let h = HostConfig {
            id: "1".into(),
            name: "prod".into(),
            group: String::new(),
            host: "example.com".into(),
            port: 22,
            username: "root".into(),
            auth: AuthMethod::Agent,
            terminal: "xterm-256color".into(),
            keepalive_interval: 30,
            notes: String::new(),
        };
        assert_eq!(h.summary(), "root@example.com");
    }

    #[test]
    fn auth_method_roundtrip_tagged_json() {
        let a = AuthMethod::PrivateKey {
            key_path: "/tmp/id_ed25519".into(),
            passphrase: None,
        };
        let s = serde_json::to_string(&a).unwrap();
        assert!(s.contains("\"type\":\"privateKey\""));
        let back: AuthMethod = serde_json::from_str(&s).unwrap();
        assert_eq!(a, back);
    }
}
