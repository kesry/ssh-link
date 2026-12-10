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
