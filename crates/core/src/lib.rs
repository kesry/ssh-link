//! ssh-link core: connection profiles, persistence, SSH and serial sessions.

pub mod adb;
pub mod crypto;
pub mod guard;
pub mod mcp;
pub mod models;
pub mod serial;
pub mod session;
pub mod settings;
pub mod ssh;
pub mod store;
pub mod tunnel;
pub mod usbwatch;

pub use adb::AdbDevice;
pub use guard::{analyze_command, redact, CommandRisk, Risk};
pub use mcp::McpServer;
pub use models::{
    AuthMethod, ConnectionKind, DiskInfo, FileEntry, HostConfig, Metrics, SessionInfo,
    SessionStatus,
};
pub use session::{SessionEvent, SessionManager, SessionTask};
pub use settings::{Settings, SettingsView};
pub use store::{Store, StoreError};
pub use tunnel::{TunnelInfo, TunnelKind, TunnelManager, TunnelSpec};
