//! ssh-link core: connection profiles, persistence, SSH and serial sessions.

pub mod adb;
pub mod confirm;
pub mod crypto;
pub mod fsio;
pub mod guard;
pub mod models;
pub mod serial;
pub mod session;
pub mod settings;
pub mod ssh;
pub mod store;
pub mod tunnel;
pub mod usbwatch;

pub use adb::AdbDevice;
pub use confirm::{Confirmations, CONFIRM_TIMEOUT};
pub use guard::{analyze_command, redact, CommandRisk, Risk};
pub use models::{
    AuthMethod, ConnectionKind, DiskInfo, FileEntry, HostConfig, Metrics, SessionInfo,
    SessionStatus,
};
pub use session::{SessionEvent, SessionManager, SessionTask};
pub use settings::{Settings, SettingsView};
pub use store::{safe_recording_path, AiConfig, Store, StoreError, MIN_PASSWORD_LEN};
pub use tunnel::{TunnelInfo, TunnelKind, TunnelManager, TunnelSpec};
