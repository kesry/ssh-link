//! Session management: a registry of live terminal sessions and the events
//! they emit. The registry is deliberately UI-agnostic; the Tauri layer owns
//! an `UnboundedSender<SessionEvent>` and forwards events to the frontend.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use tokio::sync::{mpsc, Mutex as AsyncMutex, OnceCell};
use uuid::Uuid;

use crate::models::{FileEntry, HostConfig, Metrics, SessionInfo, SessionStatus};
use crate::ssh::{self, MetricsCollector, SharedHandle};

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
    /// Initial/updated working directory reported by an exec `pwd` probe.
    Cwd {
        id: String,
        cwd: String,
    },
    /// User-visible notice produced while establishing a session (for example
    /// a first-use host key being recorded in `known_hosts`).
    Notice {
        text: String,
    },
}

/// Cloneable handle to the session registry.
#[derive(Clone)]
pub struct SessionManager {
    inner: Arc<ManagerInner>,
}

struct ManagerInner {
    sessions: Mutex<HashMap<String, SessionEntry>>,
    events_tx: mpsc::UnboundedSender<SessionEvent>,
    /// In-progress chunked uploads, keyed by upload id.
    uploads: AsyncMutex<HashMap<String, UploadEntry>>,
}

struct UploadEntry {
    session_id: String,
    target: ssh::UploadTarget,
}

struct SessionEntry {
    info: SessionInfo,
    host: HostConfig,
    stdin_tx: mpsc::Sender<Vec<u8>>,
    resize_tx: mpsc::Sender<(u32, u32)>,
    /// Filled in once the SSH handshake completes.
    handle: Arc<OnceCell<SharedHandle>>,
    /// Per-session metrics state (previous samples + cached static data).
    collector: Arc<AsyncMutex<MetricsCollector>>,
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
                uploads: AsyncMutex::new(HashMap::new()),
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
        let handle_cell: Arc<OnceCell<SharedHandle>> = Arc::new(OnceCell::new());
        let entry = SessionEntry {
            info: info.clone(),
            host: host.clone(),
            stdin_tx,
            resize_tx,
            handle: handle_cell.clone(),
            collector: Arc::new(AsyncMutex::new(MetricsCollector::default())),
        };
        self.lock().insert(id.clone(), entry);

        let inner = self.inner.clone();
        let events = self.inner.events_tx.clone();
        let fut = async move {
            match host.kind {
                crate::models::ConnectionKind::Serial => {
                    crate::serial::run_serial_session(host, stdin_rx, id.clone(), events.clone())
                        .await;
                    let _ = events.send(SessionEvent::Exit {
                        id: id.clone(),
                        code: None,
                    });
                }
                crate::models::ConnectionKind::Adb => {
                    crate::adb::run_adb_session(host, stdin_rx, id.clone(), events.clone()).await;
                    let _ = events.send(SessionEvent::Exit {
                        id: id.clone(),
                        code: None,
                    });
                }
                crate::models::ConnectionKind::Ssh => {
                    match ssh::connect_and_shell(&host, cols, rows, &id, &events).await {
                        Ok((handle, channel)) => {
                            let _ = handle_cell.set(handle.clone());
                            // Probe cwd once immediately so the file browser can
                            // jump to the right directory without waiting for the
                            // 2s metrics poll.
                            let probe_handle = handle.clone();
                            let probe_events = events.clone();
                            let probe_id = id.clone();
                            tokio::spawn(async move {
                                if let Ok(out) = ssh::exec_capture(&probe_handle, "pwd").await {
                                    let cwd = out.trim().to_string();
                                    if !cwd.is_empty() {
                                        let _ = probe_events
                                            .send(SessionEvent::Cwd { id: probe_id, cwd });
                                    }
                                }
                            });
                            let code = ssh::drive_shell(
                                handle,
                                channel,
                                stdin_rx,
                                resize_rx,
                                id.clone(),
                                events.clone(),
                            )
                            .await;
                            let _ = events.send(SessionEvent::Exit {
                                id: id.clone(),
                                code,
                            });
                        }
                        Err(message) => {
                            let _ = events.send(SessionEvent::Status {
                                id: id.clone(),
                                status: SessionStatus::Error,
                                message,
                            });
                            let _ = events.send(SessionEvent::Exit {
                                id: id.clone(),
                                code: None,
                            });
                        }
                    }
                }
            }
            inner
                .sessions
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&id);
            abort_uploads(&inner, &id).await;
        };

        (info, SessionTask { fut: Box::pin(fut) })
    }

    /// Send bytes to a session's stdin. Returns `false` when the session is gone.
    pub fn write(&self, id: &str, data: Vec<u8>) -> bool {
        match self.lock().get(id) {
            Some(entry) => entry.stdin_tx.try_send(data).is_ok(),
            None => false,
        }
    }

    /// Resize a session's PTY. Returns `false` when the session is gone.
    /// SSH handle of a live session, once the handshake has completed.
    /// Used by the tunnelling feature to open forwarding channels.
    pub fn ssh_handle(&self, id: &str) -> Option<crate::ssh::SharedHandle> {
        let guard = self.lock();
        let entry = guard.get(id)?;
        entry.handle.get().cloned()
    }

    pub fn resize(&self, id: &str, cols: u32, rows: u32) -> bool {
        match self.lock().get(id) {
            Some(entry) => entry.resize_tx.try_send((cols, rows)).is_ok(),
            None => false,
        }
    }

    /// Close a session: dropping the senders tells the session task to tear down.
    pub fn close(&self, id: &str) {
        self.lock().remove(id);
        let inner = self.inner.clone();
        let session_id = id.to_string();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move { abort_uploads(&inner, &session_id).await });
        }
        let _ = self.events().send(SessionEvent::Status {
            id: id.to_string(),
            status: SessionStatus::Closed,
            message: "closed".to_string(),
        });
    }

    pub fn list(&self) -> Vec<SessionInfo> {
        self.lock().values().map(|e| e.info.clone()).collect()
    }

    pub fn host_of(&self, id: &str) -> Option<HostConfig> {
        self.lock().get(id).map(|e| e.host.clone())
    }

    // --- SFTP / metrics (need the shared connection handle) ---

    fn handle_for(&self, id: &str) -> Result<SharedHandle, String> {
        let cell = self
            .lock()
            .get(id)
            .map(|e| e.handle.clone())
            .ok_or_else(|| "session not found".to_string())?;
        cell.get()
            .cloned()
            .ok_or_else(|| "session is not connected yet".to_string())
    }

    pub async fn sftp_list(&self, id: &str, path: &str) -> Result<Vec<FileEntry>, String> {
        let handle = self.handle_for(id)?;
        ssh::sftp_list(&handle, path).await
    }

    pub async fn sftp_read(&self, id: &str, path: &str) -> Result<Vec<u8>, String> {
        let handle = self.handle_for(id)?;
        ssh::sftp_read(&handle, path).await
    }

    pub async fn sftp_write(&self, id: &str, path: &str, data: Vec<u8>) -> Result<(), String> {
        let handle = self.handle_for(id)?;
        ssh::sftp_write(&handle, path, &data).await
    }

    pub async fn sftp_download(
        &self,
        id: &str,
        path: &str,
        local_path: &str,
    ) -> Result<(), String> {
        let handle = self.handle_for(id)?;
        ssh::sftp_download(&handle, path, local_path).await
    }

    pub async fn sftp_delete(&self, id: &str, path: &str, is_dir: bool) -> Result<(), String> {
        let handle = self.handle_for(id)?;
        ssh::sftp_delete(&handle, path, is_dir).await
    }

    pub async fn sftp_rename(&self, id: &str, from: &str, to: &str) -> Result<(), String> {
        let handle = self.handle_for(id)?;
        ssh::sftp_rename(&handle, from, to).await
    }

    pub async fn sftp_mkdir(&self, id: &str, path: &str) -> Result<(), String> {
        let handle = self.handle_for(id)?;
        ssh::sftp_mkdir(&handle, path).await
    }

    /// Start a chunked upload to `path`. Returns the upload id.
    pub async fn upload_begin(&self, id: &str, path: &str) -> Result<String, String> {
        let handle = self.handle_for(id)?;
        let target = ssh::upload_begin(&handle, path).await?;
        let upload_id = Uuid::new_v4().to_string();
        self.inner.uploads.lock().await.insert(
            upload_id.clone(),
            UploadEntry {
                session_id: id.to_string(),
                target,
            },
        );
        Ok(upload_id)
    }

    pub async fn upload_chunk(&self, upload_id: &str, data: Vec<u8>) -> Result<(), String> {
        let mut uploads = self.inner.uploads.lock().await;
        let entry = uploads
            .get_mut(upload_id)
            .ok_or_else(|| "上传会话不存在或已结束".to_string())?;
        ssh::upload_chunk(&mut entry.target, &data).await
    }

    pub async fn upload_finish(&self, upload_id: &str) -> Result<(), String> {
        let entry = self
            .inner
            .uploads
            .lock()
            .await
            .remove(upload_id)
            .ok_or_else(|| "上传会话不存在或已结束".to_string())?;
        ssh::upload_finish(entry.target).await
    }

    pub async fn upload_abort(&self, upload_id: &str) {
        let entry = self.inner.uploads.lock().await.remove(upload_id);
        if let Some(entry) = entry {
            ssh::upload_abort(entry.target).await;
        }
    }

    pub async fn metrics(&self, id: &str) -> Result<Metrics, String> {
        let (handle, collector) = {
            let guard = self.lock();
            let entry = guard
                .get(id)
                .ok_or_else(|| "session not found".to_string())?;
            let handle = entry
                .handle
                .get()
                .cloned()
                .ok_or_else(|| "session is not connected yet".to_string())?;
            (handle, entry.collector.clone())
        };
        let mut collector = collector.lock().await;
        ssh::collect_metrics(&handle, &mut collector).await
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, SessionEntry>> {
        self.inner
            .sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn events(&self) -> &mpsc::UnboundedSender<SessionEvent> {
        &self.inner.events_tx
    }
}

/// Abort every upload started on `session_id` (its temporary files are removed).
async fn abort_uploads(inner: &ManagerInner, session_id: &str) {
    let targets: Vec<ssh::UploadTarget> = {
        let mut uploads = inner.uploads.lock().await;
        let keys: Vec<String> = uploads
            .iter()
            .filter(|(_, entry)| entry.session_id == session_id)
            .map(|(key, _)| key.clone())
            .collect();
        keys.into_iter()
            .filter_map(|key| uploads.remove(&key).map(|entry| entry.target))
            .collect()
    };
    for target in targets {
        ssh::upload_abort(target).await;
    }
}
