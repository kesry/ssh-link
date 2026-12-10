//! ssh-link core: connection profiles, persistence and SSH session management.

pub mod models;
pub mod session;
pub mod ssh;
pub mod store;

pub use models::{
    AuthMethod, DiskInfo, FileEntry, HostConfig, Metrics, SessionInfo, SessionStatus,
};
pub use session::{SessionEvent, SessionManager, SessionTask};
pub use store::{Store, StoreError};
