//! SSH client built on top of [`russh`].
//!
//! One [`ClientHandler`] per connection; the interactive shell is driven by
//! draining its [`russh::Channel`] read half, while SFTP and metric commands
//! open their own short-lived channels from the shared connection handle.

use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use tokio::sync::{mpsc, Mutex};

use russh::client::{self, AuthResult, Config, Handler};
use russh::keys::{self, agent, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{ChannelMsg, Disconnect};
use russh_sftp::client::SftpSession;

use crate::models::{AuthMethod, FileEntry, HostConfig, Metrics, SessionStatus};
use crate::session::SessionEvent;

mod known_hosts;

/// Forget the stored host keys for `host:port` (after the user confirmed that
/// the server key change is legitimate). Returns how many entries were removed.
pub fn clear_known_host(host: &str, port: u16) -> Result<usize, String> {
    let path = known_hosts::default_known_hosts_path()?;
    known_hosts::remove_host_entries(host, port, &path)
}

/// Shared, lazily-populated connection handle. `Handle` is `Send` but not
/// `Sync`, so it lives behind an async mutex.
pub type SharedHandle = Arc<Mutex<client::Handle<ClientHandler>>>;

/// A client [`Handler`]. Only the server-key check is customised; channel data
/// is consumed through each channel's own read half.
pub struct ClientHandler {
    host: String,
    port: u16,
    known_hosts_path: PathBuf,
    /// Verification failure detail, read back after `client::connect` fails.
    failure: Arc<StdMutex<Option<String>>>,
    /// First-use TOFU notice, forwarded to the UI after a successful connect.
    notice: Arc<StdMutex<Option<String>>>,
}

impl Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let key = server_public_key.public_key();
        match known_hosts::verify_host_key(&self.host, self.port, &key, &self.known_hosts_path) {
            Ok(known_hosts::HostKeyStatus::Known) => Ok(true),
            Ok(known_hosts::HostKeyStatus::Learned { fingerprint }) => {
                let text = format!(
                    "首次连接 {}:{}，已记录主机密钥指纹 {} 到 {}",
                    self.host,
                    self.port,
                    fingerprint,
                    self.known_hosts_path.display()
                );
                if let Ok(mut slot) = self.notice.lock() {
                    *slot = Some(text);
                }
                Ok(true)
            }
            Err(message) => {
                if let Ok(mut slot) = self.failure.lock() {
                    *slot = Some(message);
                }
                Ok(false)
            }
        }
    }
}

/// Connect, authenticate, open a PTY shell and return the shared handle plus
/// the shell channel. Emits `Connected` on success.
pub async fn connect_and_shell(
    host: &HostConfig,
    cols: u32,
    rows: u32,
    session_id: &str,
    events: &mpsc::UnboundedSender<SessionEvent>,
) -> Result<(SharedHandle, russh::Channel<client::Msg>), String> {
    let config = Config {
        inactivity_timeout: Some(Duration::from_secs(30)),
        keepalive_interval: if host.keepalive_interval > 0 {
            Some(Duration::from_secs(host.keepalive_interval))
        } else {
            None
        },
        ..Config::default()
    };

    let known_hosts_path = known_hosts::default_known_hosts_path()?;
    let failure: Arc<StdMutex<Option<String>>> = Arc::new(StdMutex::new(None));
    let notice: Arc<StdMutex<Option<String>>> = Arc::new(StdMutex::new(None));
    let handler = ClientHandler {
        host: host.host.clone(),
        port: host.port,
        known_hosts_path,
        failure: failure.clone(),
        notice: notice.clone(),
    };
    let addr = (host.host.as_str(), host.port);
    let mut handle = match client::connect(Arc::new(config), addr, handler).await {
        Ok(handle) => handle,
        Err(e) => {
            let detail = failure.lock().ok().and_then(|slot| slot.clone());
            return Err(detail.unwrap_or_else(|| format!("connect failed: {e}")));
        }
    };
    if let Some(text) = notice.lock().ok().and_then(|slot| slot.clone()) {
        let _ = events.send(SessionEvent::Notice { text });
    }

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

    // NOTE: we deliberately do NOT inject a PROMPT_COMMAND / OSC-7 sequence
    // here. That approach echoed the command into the terminal, polluted the
    // prompt, and produced garbled paths on shells whose prompt escapes differ.
    // Directory sync is instead driven by the metrics collector's `pwd` probe.

    let _ = events.send(SessionEvent::Status {
        id: session_id.to_string(),
        status: SessionStatus::Connected,
        message: "connected".to_string(),
    });

    Ok((Arc::new(Mutex::new(handle)), channel))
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

// ---------------------------------------------------------------------------
// Shell driving
// ---------------------------------------------------------------------------

/// Drive one shell session to completion. Returns the remote exit code.
pub async fn drive_shell(
    handle: SharedHandle,
    channel: russh::Channel<client::Msg>,
    stdin_rx: mpsc::Receiver<Vec<u8>>,
    resize_rx: mpsc::Receiver<(u32, u32)>,
    session_id: String,
    events: mpsc::UnboundedSender<SessionEvent>,
) -> Option<u32> {
    let (mut read_half, write_half) = channel.split();
    let mut stdin_rx = stdin_rx;
    let mut resize_rx = resize_rx;
    let mut exit_code: Option<u32> = None;

    loop {
        tokio::select! {
            msg = read_half.wait() => match msg {
                Some(ChannelMsg::Data { data }) => {
                    let _ = events.send(SessionEvent::Data { id: session_id.clone(), data: data.to_vec() });
                }
                Some(ChannelMsg::ExtendedData { data, .. }) => {
                    let _ = events.send(SessionEvent::Data { id: session_id.clone(), data: data.to_vec() });
                }
                Some(ChannelMsg::ExitStatus { exit_status }) => exit_code = Some(exit_status),
                Some(ChannelMsg::Eof) => {}
                Some(ChannelMsg::Close) => break,
                None => break,
                _ => {}
            },
            incoming = stdin_rx.recv() => match incoming {
                Some(bytes) => { let _ = write_half.data_bytes(bytes).await; }
                None => break,
            },
            dims = resize_rx.recv() => match dims {
                Some((c, r)) => { let _ = write_half.window_change(c, r, 0, 0).await; }
                None => break,
            },
        }
    }

    let _ = write_half.close().await;
    let _ = handle
        .lock()
        .await
        .disconnect(Disconnect::ByApplication, "session closed", "")
        .await;
    exit_code
}

// ---------------------------------------------------------------------------
// Auxiliary channels: SFTP + exec
// ---------------------------------------------------------------------------

async fn open_channel(handle: &SharedHandle) -> Result<russh::Channel<client::Msg>, String> {
    let channel = handle
        .lock()
        .await
        .channel_open_session()
        .await
        .map_err(|e| format!("failed to open channel: {e}"))?;
    Ok(channel)
}

pub async fn exec_capture(handle: &SharedHandle, command: &str) -> Result<String, String> {
    let mut channel = open_channel(handle).await?;
    channel
        .exec(true, command.as_bytes().to_vec())
        .await
        .map_err(|e| format!("exec failed: {e}"))?;
    let mut out = Vec::new();
    loop {
        match channel.wait().await {
            Some(ChannelMsg::Data { data }) => out.extend_from_slice(&data),
            Some(ChannelMsg::ExtendedData { data, .. }) => out.extend_from_slice(&data),
            Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => break,
            _ => {}
        }
    }
    let _ = channel.close().await;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

async fn open_sftp(handle: &SharedHandle) -> Result<SftpSession, String> {
    let channel = open_channel(handle).await?;
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|e| format!("failed to start sftp subsystem: {e}"))?;
    SftpSession::new(channel.into_stream())
        .await
        .map_err(|e| format!("sftp handshake failed: {e}"))
}

/// List a remote directory over SFTP.
pub async fn sftp_list(handle: &SharedHandle, path: &str) -> Result<Vec<FileEntry>, String> {
    let sftp = open_sftp(handle).await?;
    let mut entries = Vec::new();
    for entry in sftp
        .read_dir(path)
        .await
        .map_err(|e| format!("read_dir({path}) failed: {e}"))?
    {
        let meta = entry.metadata();
        entries.push(FileEntry {
            name: entry.file_name().to_string(),
            path: entry.path().to_string(),
            is_dir: meta.is_dir(),
            size: meta.size.unwrap_or(0),
            modified: meta.mtime.unwrap_or(0) as u64,
            permissions: format_mode(meta.permissions.unwrap_or(0)),
        });
    }
    let _ = sftp.close().await;
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
    Ok(entries)
}

/// Download a remote file over SFTP.
pub async fn sftp_read(handle: &SharedHandle, path: &str) -> Result<Vec<u8>, String> {
    let sftp = open_sftp(handle).await?;
    let data = sftp
        .read(path)
        .await
        .map_err(|e| format!("read({path}) failed: {e}"))?;
    let _ = sftp.close().await;
    Ok(data)
}

/// Stream a remote file to `local_path`.
///
/// Unlike [`sftp_read`], the file is copied in small chunks straight to disk:
/// neither the backend nor the webview ever holds the whole file in memory.
/// The local file is written under a temporary name and renamed at the end,
/// so an interrupted download never truncates an existing local file.
pub async fn sftp_download(
    handle: &SharedHandle,
    path: &str,
    local_path: &str,
) -> Result<(), String> {
    use tokio::io::AsyncReadExt;
    let sftp = open_sftp(handle).await?;
    let mut remote = match sftp.open(path).await {
        Ok(file) => file,
        Err(e) => {
            let _ = sftp.close().await;
            return Err(format!("打开远端文件失败：{e}"));
        }
    };
    let temp = format!(
        "{local_path}.ssh-link-part-{}",
        uuid::Uuid::new_v4().simple()
    );
    let result = async {
        let mut local =
            std::fs::File::create(&temp).map_err(|e| format!("创建本地文件失败：{e}"))?;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = remote
                .read(&mut buf)
                .await
                .map_err(|e| format!("读取远端文件失败：{e}"))?;
            if n == 0 {
                break;
            }
            std::io::Write::write_all(&mut local, &buf[..n])
                .map_err(|e| format!("写入本地文件失败：{e}"))?;
        }
        std::io::Write::flush(&mut local).map_err(|e| format!("写入本地文件失败：{e}"))?;
        drop(local);
        std::fs::rename(&temp, local_path).map_err(|e| format!("保存文件失败：{e}"))?;
        Ok(())
    }
    .await;
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    drop(remote);
    let _ = sftp.close().await;
    result
}

/// Upload a file to the remote host over SFTP.
pub async fn sftp_write(handle: &SharedHandle, path: &str, data: &[u8]) -> Result<(), String> {
    let mut target = upload_begin(handle, path).await?;
    if let Err(e) = upload_chunk(&mut target, data).await {
        upload_abort(target).await;
        return Err(e);
    }
    upload_finish(target).await
}

/// One in-progress upload.
///
/// The bytes go to a temporary file beside the destination and are renamed
/// into place only after the last chunk arrived. A failed or interrupted
/// upload therefore never truncates an existing remote file.
pub struct UploadTarget {
    sftp: SftpSession,
    file: Option<russh_sftp::client::fs::File>,
    temp_path: String,
    final_path: String,
}

fn upload_temp_path(path: &str) -> String {
    let (dir, name) = match path.rfind('/') {
        Some(i) => (&path[..=i], &path[i + 1..]),
        None => ("", path),
    };
    let short: String = name.chars().take(80).collect();
    format!(
        "{dir}.{short}.ssh-link-part-{}",
        uuid::Uuid::new_v4().simple()
    )
}

/// Start an upload: create the temporary file and keep the SFTP session open.
pub async fn upload_begin(handle: &SharedHandle, path: &str) -> Result<UploadTarget, String> {
    if path.trim().is_empty() {
        return Err("远端路径为空".to_string());
    }
    let sftp = open_sftp(handle).await?;
    let temp_path = upload_temp_path(path);
    let file = match sftp.create(temp_path.as_str()).await {
        Ok(file) => file,
        Err(e) => {
            let _ = sftp.close().await;
            return Err(format!("创建临时文件失败：{e}"));
        }
    };
    Ok(UploadTarget {
        sftp,
        file: Some(file),
        temp_path,
        final_path: path.to_string(),
    })
}

/// Append one chunk to an upload.
pub async fn upload_chunk(target: &mut UploadTarget, data: &[u8]) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    let Some(file) = target.file.as_mut() else {
        return Err("上传已结束".to_string());
    };
    file.write_all(data)
        .await
        .map_err(|e| format!("写入失败：{e}"))
}

/// Flush, close and move the temporary file onto its final name.
pub async fn upload_finish(mut target: UploadTarget) -> Result<(), String> {
    let Some(file) = target.file.take() else {
        return Err("上传已结束".to_string());
    };
    if let Err(e) = file.close().await {
        let _ = target.sftp.remove_file(target.temp_path.as_str()).await;
        let _ = target.sftp.close().await;
        return Err(format!("写入未完成：{e}"));
    }
    let replaced = match target
        .sftp
        .posix_rename(target.temp_path.as_str(), target.final_path.as_str())
        .await
    {
        Ok(true) => Ok(()),
        Ok(false) => {
            // Server without posix-rename: remove the old file first.
            let _ = target.sftp.remove_file(target.final_path.as_str()).await;
            target
                .sftp
                .rename(target.temp_path.as_str(), target.final_path.as_str())
                .await
                .map_err(|e| format!("重命名文件失败：{e}"))
        }
        Err(e) => Err(format!("替换文件失败：{e}")),
    };
    if replaced.is_err() {
        let _ = target.sftp.remove_file(target.temp_path.as_str()).await;
    }
    let _ = target.sftp.close().await;
    replaced
}

/// Drop an upload and remove its temporary file.
pub async fn upload_abort(mut target: UploadTarget) {
    if let Some(file) = target.file.take() {
        let _ = file.close().await;
    }
    let _ = target.sftp.remove_file(target.temp_path.as_str()).await;
    let _ = target.sftp.close().await;
}

/// Delete a remote file or directory.
pub async fn sftp_delete(handle: &SharedHandle, path: &str, is_dir: bool) -> Result<(), String> {
    let sftp = open_sftp(handle).await?;
    let result = if is_dir {
        sftp.remove_dir(path).await
    } else {
        sftp.remove_file(path).await
    };
    result.map_err(|e| format!("delete({path}) failed: {e}"))?;
    let _ = sftp.close().await;
    Ok(())
}

/// Rename / move a remote path.
pub async fn sftp_rename(handle: &SharedHandle, from: &str, to: &str) -> Result<(), String> {
    let sftp = open_sftp(handle).await?;
    sftp.rename(from, to)
        .await
        .map_err(|e| format!("rename({from} -> {to}) failed: {e}"))?;
    let _ = sftp.close().await;
    Ok(())
}

/// Create a remote directory.
pub async fn sftp_mkdir(handle: &SharedHandle, path: &str) -> Result<(), String> {
    let sftp = open_sftp(handle).await?;
    sftp.create_dir(path)
        .await
        .map_err(|e| format!("mkdir({path}) failed: {e}"))?;
    let _ = sftp.close().await;
    Ok(())
}

fn format_mode(mode: u32) -> String {
    let mut s = String::with_capacity(10);
    s.push(match mode & 0o170000 {
        0o040000 => 'd',
        0o120000 => 'l',
        0o010000 => 'p',
        0o060000 => 'b',
        0o020000 => 'c',
        0o140000 => 's',
        _ => '-',
    });
    for (bit, ch) in [
        (0o400, 'r'),
        (0o200, 'w'),
        (0o100, 'x'),
        (0o040, 'r'),
        (0o020, 'w'),
        (0o010, 'x'),
        (0o004, 'r'),
        (0o002, 'w'),
        (0o001, 'x'),
    ] {
        s.push(if mode & bit != 0 { ch } else { '-' });
    }
    s
}

// ---------------------------------------------------------------------------
// System metrics
// ---------------------------------------------------------------------------

mod metrics;

pub use metrics::MetricsCollector;

/// Collect a system metrics snapshot from the remote host, reusing the
/// per-session [`MetricsCollector`] state for deltas and cached data.
pub async fn collect_metrics(
    handle: &SharedHandle,
    collector: &mut MetricsCollector,
) -> Result<Metrics, String> {
    collector.collect(handle).await
}

/// Test TCP reachability of an SSH host and read its banner (no auth).
/// Run a single command on a host without opening an interactive session.
/// Used by the MCP server so an AI client can execute commands.
pub async fn exec_once(host: &HostConfig, command: &str) -> Result<String, String> {
    let (tx, mut rx) = mpsc::unbounded_channel();
    // Drain events so the sender never blocks; the shell is dropped right away.
    tokio::spawn(async move { while rx.recv().await.is_some() {} });

    let (handle, channel) = connect_and_shell(host, 120, 30, "mcp-exec", &tx).await?;
    drop(channel);

    let output = exec_capture(&handle, command).await;
    let _ = handle
        .lock()
        .await
        .disconnect(Disconnect::ByApplication, "", "en")
        .await;
    output
}

pub async fn test_connection(host: &HostConfig) -> Result<String, String> {
    use tokio::io::AsyncReadExt;

    let addr = format!("{}:{}", host.host, host.port);
    let mut socket = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::TcpStream::connect(&addr),
    )
    .await
    .map_err(|_| format!("连接 {addr} 超时"))?
    .map_err(|e| format!("连接 {addr} 失败: {e}"))?;

    let mut buf = [0u8; 256];
    let n = tokio::time::timeout(Duration::from_secs(3), socket.read(&mut buf))
        .await
        .map_err(|_| "读取 SSH 标识超时".to_string())?
        .map_err(|e| format!("读取失败: {e}"))?;

    let banner = String::from_utf8_lossy(&buf[..n]).trim().to_string();
    if banner.starts_with("SSH-") {
        Ok(format!("连接成功: {banner}"))
    } else if banner.is_empty() {
        Ok("TCP 连接成功（未收到 SSH 标识）".to_string())
    } else {
        Ok(format!("TCP 连接成功（非 SSH 服务: {banner}）"))
    }
}
