//! SSH client built on top of [`russh`].
//!
//! The session lifecycle is event-driven: an SSH connection plus PTY is
//! established here and pushed/pulled through tokio channels, so the UI layer
//! (Tauri commands + events) stays a thin bridge.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};

use russh::client::{self, AuthResult, Config, DisconnectReason, Handler, Session};
use russh::keys::{self, agent, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{ChannelId, Disconnect};

use crate::models::{AuthMethod, HostConfig, SessionStatus};
use crate::session::SessionEvent;

/// A client [`Handler`]. Each terminal session owns one handler instance, so
/// inbound channel events can be attributed to the right session id without a
/// channel-id → session-id lookup table.
struct ClientHandler {
    session_id: String,
    events_tx: mpsc::UnboundedSender<SessionEvent>,
    /// Fired exactly once when the remote process exits or the channel closes.
    exit_signal: Option<oneshot::Sender<Option<u32>>>,
}

impl Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        _server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        // TODO(security): verify against a known_hosts file. For the first
        // release we accept the key after the key-exchange signature check;
        // a `known_hosts` store is the planned follow-up.
        Ok(true)
    }

    async fn data(
        &mut self,
        _channel: ChannelId,
        data: &[u8],
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let _ = self.events_tx.send(SessionEvent::Data {
            id: self.session_id.clone(),
            data: data.to_vec(),
        });
        Ok(())
    }

    async fn extended_data(
        &mut self,
        _channel: ChannelId,
        _ext: u32,
        data: &[u8],
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        // stderr is interleaved into the terminal stream.
        let _ = self.events_tx.send(SessionEvent::Data {
            id: self.session_id.clone(),
            data: data.to_vec(),
        });
        Ok(())
    }

    async fn channel_close(
        &mut self,
        _channel: ChannelId,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Some(tx) = self.exit_signal.take() {
            let _ = tx.send(None);
        }
        Ok(())
    }

    async fn exit_status(
        &mut self,
        _channel: ChannelId,
        code: u32,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Some(tx) = self.exit_signal.take() {
            let _ = tx.send(Some(code));
        }
        Ok(())
    }

    async fn disconnected(
        &mut self,
        reason: DisconnectReason<Self::Error>,
    ) -> Result<(), Self::Error> {
        if let Some(tx) = self.exit_signal.take() {
            let _ = tx.send(None);
        }
        match reason {
            DisconnectReason::ReceivedDisconnect(_) => Ok(()),
            DisconnectReason::Error(e) => Err(e),
        }
    }
}

/// Drive one SSH terminal session to completion, emitting [`SessionEvent`]s
/// along the way. This future is spawned by the [`crate::session::SessionManager`].
pub async fn run_ssh_session(
    host: HostConfig,
    cols: u32,
    rows: u32,
    stdin_rx: mpsc::Receiver<Vec<u8>>,
    resize_rx: mpsc::Receiver<(u32, u32)>,
    session_id: String,
    events: mpsc::UnboundedSender<SessionEvent>,
) {
    let outcome = establish(&host, cols, rows, stdin_rx, resize_rx, &session_id, &events).await;
    match outcome {
        Ok(code) => {
            let _ = events.send(SessionEvent::Exit {
                id: session_id,
                code,
            });
        }
        Err(message) => {
            let _ = events.send(SessionEvent::Status {
                id: session_id.clone(),
                status: SessionStatus::Error,
                message: message.clone(),
            });
            let _ = events.send(SessionEvent::Exit {
                id: session_id,
                code: None,
            });
        }
    }
}

async fn establish(
    host: &HostConfig,
    cols: u32,
    rows: u32,
    mut stdin_rx: mpsc::Receiver<Vec<u8>>,
    mut resize_rx: mpsc::Receiver<(u32, u32)>,
    session_id: &str,
    events: &mpsc::UnboundedSender<SessionEvent>,
) -> Result<Option<u32>, String> {
    let mut config = Config::default();
    config.inactivity_timeout = Some(Duration::from_secs(30));
    config.keepalive_interval = if host.keepalive_interval > 0 {
        Some(Duration::from_secs(host.keepalive_interval))
    } else {
        None
    };

    let (exit_tx, mut exit_rx) = oneshot::channel::<Option<u32>>();
    let handler = ClientHandler {
        session_id: session_id.to_string(),
        events_tx: events.clone(),
        exit_signal: Some(exit_tx),
    };

    let addr = (host.host.as_str(), host.port);
    let mut handle = client::connect(Arc::new(config), addr, handler)
        .await
        .map_err(|e| format!("connect failed: {e}"))?;

    authenticate(&mut handle, host).await?;

    let channel = handle
        .channel_open_session()
        .await
        .map_err(|e| format!("failed to open channel: {e}"))?;

    channel
        .request_pty(true, &host.terminal, cols, rows, 0, 0, &[])
        .await
        .map_err(|e| format!("failed to request PTY: {e}"))?;
    channel
        .request_shell(true)
        .await
        .map_err(|e| format!("failed to request shell: {e}"))?;

    let _ = events.send(SessionEvent::Status {
        id: session_id.to_string(),
        status: SessionStatus::Connected,
        message: "connected".to_string(),
    });

    let code = loop {
        tokio::select! {
            res = &mut exit_rx => break res.unwrap_or(None),
            incoming = stdin_rx.recv() => match incoming {
                Some(bytes) => {
                    if channel.data_bytes(bytes).await.is_err() {
                        break None;
                    }
                }
                // The UI dropped its end of the pipe (tab closed).
                None => break None,
            },
            dims = resize_rx.recv() => match dims {
                Some((c, r)) => {
                    let _ = channel.window_change(c, r, 0, 0).await;
                }
                // The UI dropped the resize channel (tab closed).
                None => break None,
            }
        }
    };

    // Best-effort teardown.
    let _ = channel.close().await;
    let _ = handle
        .disconnect(Disconnect::ByApplication, "session closed", "")
        .await;

    Ok(code)
}

async fn authenticate(
    handle: &mut client::Handle<ClientHandler>,
    host: &HostConfig,
) -> Result<(), String> {
    let user = host.username.clone();
    match &host.auth {
        AuthMethod::Agent => authenticate_agent(handle, &user).await,
        AuthMethod::Password { password } => {
            let result = handle
                .authenticate_password(user, password.clone())
                .await
                .map_err(|e| format!("password authentication error: {e}"))?;
            if result.success() {
                Ok(())
            } else {
                Err("password authentication failed".to_string())
            }
        }
        AuthMethod::PrivateKey {
            key_path,
            passphrase,
        } => {
            let key = keys::load_secret_key(key_path, passphrase.as_deref())
                .map_err(|e| format!("failed to load private key {key_path}: {e}"))?;
            let hash_alg = match handle.best_supported_rsa_hash().await {
                Ok(Some(alg)) => alg,
                _ => None,
            };
            let with_alg = PrivateKeyWithHashAlg::new(Arc::new(key), hash_alg);
            let result = handle
                .authenticate_publickey(user, with_alg)
                .await
                .map_err(|e| format!("public key authentication error: {e}"))?;
            if result.success() {
                Ok(())
            } else {
                Err("public key authentication failed".to_string())
            }
        }
    }
}

async fn authenticate_agent(
    handle: &mut client::Handle<ClientHandler>,
    user: &str,
) -> Result<(), String> {
    #[cfg(windows)]
    let mut agent = agent::client::AgentClient::connect_pageant()
        .await
        .map_err(|e| format!("failed to connect to Pageant: {e}"))?;
    #[cfg(not(windows))]
    let mut agent = agent::client::AgentClient::connect_env()
        .await
        .map_err(|e| format!("failed to connect to ssh-agent (SSH_AUTH_SOCK): {e}"))?;

    let identities = agent
        .request_identities()
        .await
        .map_err(|e| format!("failed to list agent identities: {e}"))?;
    if identities.is_empty() {
        return Err("ssh-agent has no identities".to_string());
    }

    for identity in identities {
        let public_key = identity.public_key().into_owned();
        let result = handle
            .authenticate_publickey_with(user.to_string(), public_key, None, &mut agent)
            .await
            .map_err(|e| format!("agent authentication error: {e:?}"))?;
        if matches!(result, AuthResult::Success) {
            return Ok(());
        }
    }
    Err("ssh-agent authentication failed".to_string())
}
