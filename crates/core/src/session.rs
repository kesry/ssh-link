//! Session management: a registry of live terminal sessions and the events
//! they emit. The registry is deliberately UI-agnostic; the Tauri layer owns
//! an `UnboundedSender<SessionEvent>` and forwards events to the frontend.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use tokio::sync::mpsc;
use uuid::Uuid;

use crate::models::{HostConfig, SessionInfo, SessionStatus};
use crate::ssh;

/// An event produced by a session and forwarded to the frontend.
#[derive(Debug, Clone)]
pub enum SessionEvent {
    Data {
        id: String,
        data: Vec<u8>,
    },
    Exit {
        id: String,
        code: Option<u32>,
    },
    Status {
        id: String,
        status: SessionStatus,
        message: String,
    },
}

/// Cloneable handle to the session registry.
#[derive(Clone)]
pub struct SessionManager {
    inner: Arc<ManagerInner>,
}

struct ManagerInner {
    sessions: Mutex<HashMap<String, SessionHandle>>,
    events_tx: mpsc::UnboundedSender<SessionEvent>,
}

#[derive(Clone)]
pub struct SessionHandle {
    pub stdin_tx: mpsc::Sender<Vec<u8>>,
    pub resize_tx: mpsc::Sender<(u32, u32)>,
    pub info: SessionInfo,
}

/// A boxed future that drives one session; spawn it on a runtime.
pub struct SessionTask {
    fut: Pin<Box<dyn Future<Output = ()> + Send>>,
}

impl SessionTask {
    pub async fn run(self) {
        self.fut.await;
    }
}

impl SessionManager {
    pub fn new(events_tx: mpsc::UnboundedSender<SessionEvent>) -> Self {
        Self {
            inner: Arc::new(ManagerInner {
                sessions: Mutex::new(HashMap::new()),
                events_tx,
            }),
        }
    }

    /// Register a new session and return its info plus the task that must be
    /// spawned to drive it.
    pub fn spawn(&self, host: HostConfig, cols: u32, rows: u32) -> (SessionInfo, SessionTask) {
        let id = Uuid::new_v4().to_string();
        let (stdin_tx, stdin_rx) = mpsc::channel(1024);
        let (resize_tx, resize_rx) = mpsc::channel(32);

        let info = SessionInfo {
            id: id.clone(),
            host_id: host.id.clone(),
            name: host.name.clone(),
            user: host.username.clone(),
            host: host.host.clone(),
            port: host.port,
            status: SessionStatus::Connecting,
            message: String::new(),
        };
        let handle = SessionHandle {
            stdin_tx,
            resize_tx,
            info: info.clone(),
        };

        self.lock().insert(id.clone(), handle);

        let inner = self.inner.clone();
        let fut = async move {
            ssh::run_ssh_session(
                host,
                cols,
                rows,
                stdin_rx,
                resize_rx,
                id.clone(),
                inner.events_tx.clone(),
            )
            .await;
            inner
                .sessions
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&id);
        };

        (info, SessionTask { fut: Box::pin(fut) })
    }

    /// Send bytes to a session's stdin. Returns `false` when the session is gone.
    pub fn write(&self, id: &str, data: Vec<u8>) -> bool {
        match self.lock().get(id) {
            Some(handle) => handle.stdin_tx.try_send(data).is_ok(),
            None => false,
        }
    }

    /// Resize a session's PTY. Returns `false` when the session is gone.
    pub fn resize(&self, id: &str, cols: u32, rows: u32) -> bool {
        match self.lock().get(id) {
            Some(handle) => handle.resize_tx.try_send((cols, rows)).is_ok(),
            None => false,
        }
    }

    /// Close a session: dropping the handle's senders tells the session task
    /// to tear down the connection.
    pub fn close(&self, id: &str) {
        self.lock().remove(id);
        let _ = self.events().send(SessionEvent::Status {
            id: id.to_string(),
            status: SessionStatus::Closed,
            message: "closed".to_string(),
        });
    }

    pub fn list(&self) -> Vec<SessionInfo> {
        self.lock().values().map(|h| h.info.clone()).collect()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, SessionHandle>> {
        self.inner
            .sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn events(&self) -> &mpsc::UnboundedSender<SessionEvent> {
        &self.inner.events_tx
    }
}
