//! Data models shared across the ssh-link backend.

use serde::{Deserialize, Serialize};

/// How a connection authenticates to the remote host.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AuthMethod {
    /// Try the SSH agent only (no credentials configured).
    #[default]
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

/// Connection transport: SSH over TCP, a local serial port, or an ADB device.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionKind {
    #[default]
    Ssh,
    Serial,
    Adb,
}

/// A saved host / connection profile (SSH or serial).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostConfig {
    /// Stable unique id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Optional group/folder name. Empty string means "ungrouped".
    #[serde(default)]
    pub group: String,
    /// Connection transport.
    #[serde(default)]
    pub kind: ConnectionKind,
    /// Hostname or IP address (SSH only).
    #[serde(default)]
    pub host: String,
    /// TCP port (SSH only).
    #[serde(default = "default_port")]
    pub port: u16,
    /// Login user (SSH only).
    #[serde(default)]
    pub username: String,
    /// Authentication method (SSH only).
    #[serde(default = "default_auth")]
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

    // --- serial fields ---
    #[serde(default)]
    pub serial_port: String,
    // --- adb fields ---
    /// adb device serial (also accepted in `serial_port`).
    #[serde(default)]
    pub adb_serial: String,
    #[serde(default = "default_baud")]
    pub baud_rate: u32,
    #[serde(default = "default_data_bits")]
    pub data_bits: u8,
    #[serde(default = "default_parity")]
    pub parity: String,
    #[serde(default = "default_stop_bits")]
    pub stop_bits: u8,
}

impl HostConfig {
    /// `user@host` style summary used in tabs and the status bar.
    pub fn summary(&self) -> String {
        match self.kind {
            ConnectionKind::Serial => format!("串口 {}", self.serial_port),
            ConnectionKind::Adb => format!("ADB {}", self.adb_serial),
            ConnectionKind::Ssh => format!("{}@{}", self.username, self.host),
        }
    }
}

fn default_auth() -> AuthMethod {
    AuthMethod::Agent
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

fn default_baud() -> u32 {
    115200
}

fn default_data_bits() -> u8 {
    8
}

fn default_parity() -> String {
    "none".to_string()
}

fn default_stop_bits() -> u8 {
    1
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

/// One partition / device node under a physical disk.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskPart {
    pub name: String,
    pub mountpoint: Option<String>,
    pub used: u64,
    pub total: u64,
    pub percent: f32,
}

/// A physical disk and its partitions (tree view).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicalDisk {
    pub name: String,
    pub model: String,
    pub size: u64,
    pub parts: Vec<DiskPart>,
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
    /// Per-interface network rates.
    pub net: Vec<NetIf>,
    /// Aggregate receive rate in bytes/second (all interfaces).
    pub rx_rate: f64,
    /// Aggregate transmit rate in bytes/second (all interfaces).
    pub tx_rate: f64,
    /// Top processes by CPU usage.
    pub processes: Vec<ProcInfo>,
    /// Current working directory reported by the shell (may be empty).
    pub cwd: String,
    /// Flat mount→usage list (legacy / df).
    pub disks: Vec<DiskInfo>,
    /// Physical disks and their partitions.
    pub disks_tree: Vec<PhysicalDisk>,
    /// Raw `lsblk` tree output (NAME/SIZE/MOUNTPOINT per line), for the disk card.
    pub lsblk: Vec<LsblkRow>,
}

/// One `lsblk` row (tree ordering preserved via depth).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LsblkRow {
    pub name: String,
    pub size: u64,
    pub mountpoint: Option<String>,
    /// Nesting depth (number of leading "└─"/"├─" ancestors).
    pub depth: usize,
}

/// One network interface's current rates.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetIf {
    pub name: String,
    pub rx_rate: f64,
    pub tx_rate: f64,
}

/// One process row.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcInfo {
    pub pid: u32,
    pub name: String,
    /// CPU usage percent.
    pub cpu: f32,
    /// Memory usage percent.
    pub mem: f32,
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
            host: "example.com".into(),
            port: 22,
            username: "root".into(),
            terminal: "xterm-256color".into(),
            keepalive_interval: 30,
            ..Default::default()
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
