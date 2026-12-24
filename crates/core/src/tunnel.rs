//! SSH port forwarding ("隧道 / 打洞").
//!
//! Two modes are supported, both driven entirely from the client side over an
//! existing authenticated session:
//!
//! * **Local** — listen on `listen_host:listen_port`; every accepted connection
//!   is opened as an SSH `direct-tcpip` channel to `target_host:target_port`.
//! * **Dynamic** — a minimal SOCKS5 proxy: the client tells us where to connect
//!   and we open a `direct-tcpip` channel to that address.
//!
//! Remote forwarding (server-side listening) needs handler support in the SSH
//! client and is not part of this module yet.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

use crate::ssh::SharedHandle;

/// Direction of a tunnel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TunnelKind {
    /// Local port forwarding (`-L`).
    Local,
    /// Dynamic SOCKS5 forwarding (`-D`).
    Dynamic,
}

/// What the UI asks us to start.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelSpec {
    pub kind: TunnelKind,
    #[serde(default)]
    pub listen_host: String,
    pub listen_port: u16,
    #[serde(default)]
    pub target_host: String,
    #[serde(default)]
    pub target_port: u16,
}

/// A running tunnel, as reported to the UI.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelInfo {
    pub id: String,
    pub session_id: String,
    pub kind: TunnelKind,
    pub listen_host: String,
    pub listen_port: u16,
    pub target_host: String,
    pub target_port: u16,
    /// Connections currently open through this tunnel.
    pub active_connections: u64,
}

struct Entry {
    info: TunnelInfo,
    task: JoinHandle<()>,
    live: Arc<AtomicU64>,
}

/// Registry of running tunnels, keyed by tunnel id.
#[derive(Default, Clone)]
pub struct TunnelManager {
    inner: Arc<Mutex<HashMap<String, Entry>>>,
}

/// Object-safe byte stream used to pump a forwarded SSH channel.
///
/// Deliberately does not require `Unpin`: the channel stream is pinned in a Box,
/// and `Pin<Box<dyn Pump>>` is itself Unpin, so `copy_bidirectional` accepts it.
trait Pump: AsyncRead + AsyncWrite + Send {}
impl<T: AsyncRead + AsyncWrite + Send> Pump for T {}

/// A pinned forwarded stream (kept behind a Box so the concrete type stays hidden).
type ForwardStream = std::pin::Pin<Box<dyn Pump>>;

impl TunnelManager {
    /// Start a tunnel over an authenticated session.
    pub async fn start(
        &self,
        session_id: &str,
        handle: SharedHandle,
        spec: TunnelSpec,
    ) -> Result<TunnelInfo, String> {
        let listen_host = if spec.listen_host.trim().is_empty() {
            "127.0.0.1".to_string()
        } else {
            spec.listen_host.trim().to_string()
        };
        if spec.listen_port == 0 {
            return Err("请填写本地端口".to_string());
        }
        if spec.kind == TunnelKind::Local
            && (spec.target_host.trim().is_empty() || spec.target_port == 0)
        {
            return Err("请填写目标地址与端口".to_string());
        }

        let listener = TcpListener::bind((listen_host.as_str(), spec.listen_port))
            .await
            .map_err(|e| format!("监听 {listen_host}:{} 失败：{e}", spec.listen_port))?;

        let id = uuid::Uuid::new_v4().to_string();
        let live = Arc::new(AtomicU64::new(0));
        let info = TunnelInfo {
            id: id.clone(),
            session_id: session_id.to_string(),
            kind: spec.kind,
            listen_host: listen_host.clone(),
            listen_port: spec.listen_port,
            target_host: spec.target_host.trim().to_string(),
            target_port: spec.target_port,
            active_connections: 0,
        };

        let kind = spec.kind;
        let target_host = spec.target_host.trim().to_string();
        let target_port = spec.target_port as u32;
        let counter = live.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((inbound, _peer)) = listener.accept().await else {
                    break;
                };
                let handle = handle.clone();
                let host = target_host.clone();
                let counter = counter.clone();
                tokio::spawn(async move {
                    counter.fetch_add(1, Ordering::Relaxed);
                    let _ = match kind {
                        TunnelKind::Local => {
                            forward_local(handle, host, target_port, inbound).await
                        }
                        TunnelKind::Dynamic => forward_dynamic(handle, inbound).await,
                    };
                    counter.fetch_sub(1, Ordering::Relaxed);
                });
            }
        });

        self.inner.lock().await.insert(
            id,
            Entry {
                info: info.clone(),
                task,
                live,
            },
        );
        Ok(info)
    }

    /// Stop one tunnel and release its listening port.
    pub async fn stop(&self, id: &str) -> bool {
        let entry = self.inner.lock().await.remove(id);
        match entry {
            Some(entry) => {
                entry.task.abort();
                true
            }
            None => false,
        }
    }

    /// Stop every tunnel belonging to a session (used when it closes).
    pub async fn stop_session(&self, session_id: &str) {
        let ids: Vec<String> = {
            let guard = self.inner.lock().await;
            guard
                .iter()
                .filter(|(_, e)| e.info.session_id == session_id)
                .map(|(id, _)| id.clone())
                .collect()
        };
        for id in ids {
            self.stop(&id).await;
        }
    }

    /// Snapshot of running tunnels, optionally filtered by session.
    pub async fn list(&self, session_id: Option<&str>) -> Vec<TunnelInfo> {
        let guard = self.inner.lock().await;
        guard
            .values()
            .filter(|e| match session_id {
                None => true,
                Some(s) => e.info.session_id == s,
            })
            .map(|e| TunnelInfo {
                active_connections: e.live.load(Ordering::Relaxed),
                ..e.info.clone()
            })
            .collect()
    }
}

/// Open an SSH `direct-tcpip` channel to `host:port`.
async fn open_channel(
    handle: &SharedHandle,
    host: &str,
    port: u32,
    origin: std::net::SocketAddr,
) -> Result<ForwardStream, String> {
    let client = handle.lock().await;
    let channel = client
        .channel_open_direct_tcpip(
            host.to_string(),
            port,
            origin.ip().to_string(),
            origin.port() as u32,
        )
        .await
        .map_err(|e| format!("建立转发通道失败：{e}"))?;
    Ok(Box::pin(channel.into_stream()) as ForwardStream)
}

/// Pump bytes both ways until either side closes.
async fn pump(tcp: &mut TcpStream, channel: &mut ForwardStream) -> std::io::Result<()> {
    tokio::io::copy_bidirectional(tcp, channel)
        .await
        .map(|_| ())
}

/// Local forwarding: dial the fixed target through the SSH session.
async fn forward_local(
    handle: SharedHandle,
    target_host: String,
    target_port: u32,
    mut inbound: TcpStream,
) -> Result<(), String> {
    let origin = inbound
        .peer_addr()
        .unwrap_or_else(|_| "127.0.0.1:0".parse().expect("valid addr"));
    let mut channel = open_channel(&handle, &target_host, target_port, origin).await?;
    pump(&mut inbound, &mut channel)
        .await
        .map_err(|e| e.to_string())
}

/// Dynamic forwarding: minimal SOCKS5 (CONNECT, no auth).
async fn forward_dynamic(handle: SharedHandle, mut inbound: TcpStream) -> Result<(), String> {
    let origin = inbound
        .peer_addr()
        .unwrap_or_else(|_| "127.0.0.1:0".parse().expect("valid addr"));

    // The handshake is a few bytes; a client that stalls must not keep its
    // task (and its "active connection" slot) alive forever.
    let request =
        tokio::time::timeout(SOCKS_HANDSHAKE_TIMEOUT, read_socks_request(&mut inbound)).await;
    let (host, port) = match request {
        Ok(Ok(request)) => request,
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err("SOCKS 握手超时".to_string()),
    };

    match open_channel(&handle, &host, port, origin).await {
        Ok(mut channel) => {
            // Success reply with a dummy bound address.
            inbound
                .write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])
                .await
                .map_err(|e| e.to_string())?;
            pump(&mut inbound, &mut channel)
                .await
                .map_err(|e| e.to_string())
        }
        Err(e) => {
            // General failure.
            let _ = inbound.write_all(&[5, 1, 0, 1, 0, 0, 0, 0, 0, 0]).await;
            Err(e)
        }
    }
}

/// Seconds a SOCKS client may take to send its greeting and request.
const SOCKS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);

/// Read the SOCKS5 greeting and CONNECT request; returns the target.
async fn read_socks_request(inbound: &mut TcpStream) -> Result<(String, u32), String> {
    // Greeting: VER, NMETHODS, METHODS…
    let mut head = [0u8; 2];
    inbound
        .read_exact(&mut head)
        .await
        .map_err(|e| format!("读取 SOCKS 握手失败：{e}"))?;
    if head[0] != 5 {
        return Err("仅支持 SOCKS5".to_string());
    }
    let mut methods = vec![0u8; head[1] as usize];
    inbound
        .read_exact(&mut methods)
        .await
        .map_err(|e| format!("读取 SOCKS 方法失败：{e}"))?;
    // No authentication required.
    inbound
        .write_all(&[5, 0])
        .await
        .map_err(|e| e.to_string())?;

    // Request: VER, CMD, RSV, ATYP, ADDR, PORT
    let mut req = [0u8; 4];
    inbound
        .read_exact(&mut req)
        .await
        .map_err(|e| format!("读取 SOCKS 请求失败：{e}"))?;
    if req[0] != 5 {
        return Err("SOCKS 版本不支持".to_string());
    }
    if req[1] != 1 {
        // Only CONNECT is supported.
        let _ = inbound.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await;
        return Err("仅支持 CONNECT 命令".to_string());
    }

    let host = match req[3] {
        1 => {
            let mut buf = [0u8; 4];
            inbound
                .read_exact(&mut buf)
                .await
                .map_err(|e| e.to_string())?;
            std::net::Ipv4Addr::from(buf).to_string()
        }
        3 => {
            let mut len = [0u8; 1];
            inbound
                .read_exact(&mut len)
                .await
                .map_err(|e| e.to_string())?;
            let mut name = vec![0u8; len[0] as usize];
            inbound
                .read_exact(&mut name)
                .await
                .map_err(|e| e.to_string())?;
            String::from_utf8_lossy(&name).to_string()
        }
        4 => {
            let mut buf = [0u8; 16];
            inbound
                .read_exact(&mut buf)
                .await
                .map_err(|e| e.to_string())?;
            std::net::Ipv6Addr::from(buf).to_string()
        }
        _ => {
            let _ = inbound.write_all(&[5, 8, 0, 1, 0, 0, 0, 0, 0, 0]).await;
            return Err("不支持的地址类型".to_string());
        }
    };
    let mut port_buf = [0u8; 2];
    inbound
        .read_exact(&mut port_buf)
        .await
        .map_err(|e| e.to_string())?;
    let port = u16::from_be_bytes(port_buf) as u32;
    Ok((host, port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_round_trips_through_json() {
        let spec = TunnelSpec {
            kind: TunnelKind::Local,
            listen_host: "127.0.0.1".into(),
            listen_port: 8080,
            target_host: "10.0.0.5".into(),
            target_port: 80,
        };
        let json = serde_json::to_string(&spec).unwrap();
        let back: TunnelSpec = serde_json::from_str(&json).unwrap();
        assert_eq!(back.listen_port, 8080);
        assert_eq!(back.kind, TunnelKind::Local);
    }

    #[test]
    fn info_serialises_camel_case() {
        let info = TunnelInfo {
            id: "t1".into(),
            session_id: "s1".into(),
            kind: TunnelKind::Dynamic,
            listen_host: "127.0.0.1".into(),
            listen_port: 1080,
            target_host: String::new(),
            target_port: 0,
            active_connections: 3,
        };
        let json = serde_json::to_string(&info).unwrap();
        assert!(json.contains("\"activeConnections\":3"));
        assert!(json.contains("\"listenPort\":1080"));
    }
}
