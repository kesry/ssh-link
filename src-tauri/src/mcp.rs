//! Built-in MCP (Model Context Protocol) server.
//!
//! Exposes ssh-link hosts to an AI client over a tiny JSON-RPC/HTTP endpoint
//! bound to 127.0.0.1. Access requires an *unexpired* authorization issued from
//! the settings dialog, every command is screened by the shared safety guard and
//! all output is redacted before it leaves the machine.
//!
//! Commands the guard classes as "needs confirmation" are approved by the
//! **user**, in a dialog shown by the UI — not by the client that asked. The
//! client cannot talk its way past that: there is no parameter for it.

use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use ssh_link_core::guard::{analyze_command, redact, Risk};
use ssh_link_core::ssh;
use ssh_link_core::{Confirmations, HostConfig, Store, CONFIRM_TIMEOUT};
use tauri::{Emitter, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// Largest request head / body accepted from a client.
const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 1024 * 1024;
/// A client that stops sending must not hold its connection task forever.
const IO_TIMEOUT: Duration = Duration::from_secs(10);
/// Upper bound for one remote command (`tail -f` must not pin a connection).
const COMMAND_TIMEOUT: Duration = Duration::from_secs(120);

/// The running accept loop and the switch that ends it.
struct Running {
    stop: tokio::sync::watch::Sender<bool>,
    task: tauri::async_runtime::JoinHandle<()>,
}

/// Handles to the background server so it can be stopped again.
pub struct McpServer {
    running: Mutex<Option<Running>>,
    /// Serialises `start` so two concurrent starts cannot each spawn a loop.
    starting: tokio::sync::Mutex<()>,
    port: AtomicU16,
    /// Commands waiting for the user's approval.
    pub confirmations: Confirmations,
}

impl Default for McpServer {
    fn default() -> Self {
        Self {
            running: Mutex::new(None),
            starting: tokio::sync::Mutex::new(()),
            port: AtomicU16::new(0),
            confirmations: Confirmations::default(),
        }
    }
}

impl McpServer {
    pub fn is_running(&self) -> bool {
        self.running
            .lock()
            .map(|running| running.is_some())
            .unwrap_or(false)
    }

    pub fn port(&self) -> u16 {
        self.port.load(Ordering::SeqCst)
    }

    /// Listen on 127.0.0.1:`port`.
    ///
    /// Binding happens here, so a port that cannot be used is reported to the
    /// caller instead of leaving the service silently dead. A previous
    /// instance is stopped first and its socket fully released before the new
    /// one binds, which is what makes a restart on the same port reliable.
    pub async fn start(&self, app: tauri::AppHandle, port: u16) -> Result<(), String> {
        let _serial = self.starting.lock().await;
        if let Some(previous) = self.take_running() {
            // The old accept loop exits as soon as it sees the stop signal
            // and drops its listener with it.
            let _ = previous.task.await;
        }
        let listener = TcpListener::bind(("127.0.0.1", port))
            .await
            .map_err(|e| format!("监听 127.0.0.1:{port} 失败：{e}"))?;

        let (stop, mut stopped) = tokio::sync::watch::channel(false);
        let task = tauri::async_runtime::spawn(async move {
            loop {
                tokio::select! {
                    _ = stopped.changed() => break,
                    accepted = listener.accept() => match accepted {
                        Ok((stream, _addr)) => {
                            let app = app.clone();
                            tauri::async_runtime::spawn(async move {
                                let _ = handle_conn(app, stream).await;
                            });
                        }
                        // Transient errors (e.g. too many open files) must not
                        // take the whole service down.
                        Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                    }
                }
            }
        });

        *self.running.lock().unwrap_or_else(|p| p.into_inner()) = Some(Running { stop, task });
        self.port.store(port, Ordering::SeqCst);
        Ok(())
    }

    /// Stop the accept loop. Outstanding requests finish on their own.
    pub fn stop(&self) {
        // The loop ends by itself once signalled; nothing to wait for here.
        self.take_running();
    }

    /// Signal the running loop, if any, and hand its handle back.
    fn take_running(&self) -> Option<Running> {
        let running = self
            .running
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(running) = &running {
            let _ = running.stop.send(true);
            self.confirmations.cancel_all();
            self.port.store(0, Ordering::SeqCst);
        }
        running
    }
}

/// Read one HTTP request and reply with the JSON-RPC result.
async fn handle_conn(app: tauri::AppHandle, mut stream: TcpStream) -> Result<(), String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];

    // Headers
    let header_end = loop {
        if buf.len() > MAX_HEADER_BYTES {
            return reply(&mut stream, b"HTTP/1.1 431 Request Header Fields Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
        }
        let n = read_some(&mut stream, &mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
            break pos + 4;
        }
    };

    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let content_length = head
        .lines()
        .find_map(|l| {
            let lower = l.to_lowercase();
            lower
                .strip_prefix("content-length:")
                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
        })
        .unwrap_or(0);
    if content_length > MAX_BODY_BYTES {
        return reply(
            &mut stream,
            b"HTTP/1.1 413 Payload Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )
        .await;
    }

    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        let n = read_some(&mut stream, &mut chunk).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }

    let token = bearer_token(&head);
    let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let response = match handle_rpc(&app, request, token.as_deref()).await {
        Some(v) => v,
        None => {
            // Notification: no response body required.
            return reply(
                &mut stream,
                b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .await;
        }
    };

    let payload = response.to_string();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    stream
        .write_all(head.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    stream
        .write_all(payload.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// One bounded read from the socket.
async fn read_some(stream: &mut TcpStream, chunk: &mut [u8]) -> Result<usize, String> {
    match tokio::time::timeout(IO_TIMEOUT, stream.read(chunk)).await {
        Ok(Ok(n)) => Ok(n),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("客户端在读取超时前没有发完请求".to_string()),
    }
}

async fn reply(stream: &mut TcpStream, raw: &[u8]) -> Result<(), String> {
    stream.write_all(raw).await.map_err(|e| e.to_string())
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Dispatch one JSON-RPC message.
async fn handle_rpc(app: &tauri::AppHandle, req: Value, token: Option<&str>) -> Option<Value> {
    let id = req.get("id").cloned();

    // Notifications carry no id and expect no answer.
    let id = id?;
    let method = req
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();

    let reply = |result: Value| Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    let fail = |code: i64, message: &str| {
        Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message }
        }))
    };

    match method {
        "initialize" => reply(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "ssh-link", "version": env!("CARGO_PKG_VERSION") }
        })),
        "ping" => reply(json!({})),
        "tools/list" => reply(json!({ "tools": tool_definitions() })),
        "tools/call" => match call_tool(app, &req, token).await {
            Ok(text) => reply(json!({
                "content": [{ "type": "text", "text": text }],
                "isError": false
            })),
            Err(e) => reply(json!({
                "content": [{ "type": "text", "text": e }],
                "isError": true
            })),
        },
        _ => fail(-32601, "未知方法"),
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "list_hosts",
            "description": "列出 ssh-link 中已保存的主机（不含任何密码/密钥）。",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "run_command",
            "description": "在一个已授权的主机上执行单条命令。会摧毁系统的命令一律拒绝；有风险的命令需要用户在 ssh-link 窗口中点击确认后才会执行。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string", "description": "主机 ID 或主机名" },
                    "command": { "type": "string", "description": "要执行的命令" }
                },
                "required": ["host", "command"]
            }
        },
        {
            "name": "list_dir",
            "description": "列出远端目录内容（等价于 ls -la）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "path": { "type": "string" }
                },
                "required": ["host", "path"]
            }
        },
        {
            "name": "read_file",
            "description": "读取远端文本文件（最多 64KB，自动脱敏）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string" },
                    "path": { "type": "string" }
                },
                "required": ["host", "path"]
            }
        },
        {
            "name": "system_info",
            "description": "获取主机系统概览（内核、负载、内存、磁盘）。",
            "inputSchema": {
                "type": "object",
                "properties": { "host": { "type": "string" } },
                "required": ["host"]
            }
        }
    ])
}

/// Verify the service is on, a token exists, it has not expired, and the
/// request presented it via the header: Authorization: Bearer <token>.
fn check_authorized(app: &tauri::AppHandle, presented: Option<&str>) -> Result<(), String> {
    let store = app.state::<Store>();
    let view = store.settings_view();
    if !view.mcp_enabled {
        return Err("MCP 服务未开启：请在「设置 → AI 助手」中打开服务开关".to_string());
    }
    if view.mcp_token_hash.is_empty() {
        return Err("尚未签发访问令牌：请在「设置 → AI 助手」中申请令牌".to_string());
    }
    if view.mcp_authorized_until <= now_ms() {
        return Err("访问令牌已过期：请在「设置 → AI 助手」中重新申请".to_string());
    }
    let missing = "缺少访问令牌：请在请求头中携带 Authorization: Bearer <令牌>".to_string();
    let presented = presented.ok_or(missing)?;
    if ssh_link_core::crypto::token_hash(presented) != view.mcp_token_hash {
        return Err("访问令牌无效".to_string());
    }
    Ok(())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

/// Extract the bearer token from raw request headers.
fn bearer_token(headers: &str) -> Option<String> {
    headers.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if !name.trim().eq_ignore_ascii_case("authorization") {
            return None;
        }
        let value = value.trim();
        Some(
            value
                .strip_prefix("Bearer ")
                .or_else(|| value.strip_prefix("bearer "))
                .unwrap_or(value)
                .to_string(),
        )
    })
}

fn find_host(app: &tauri::AppHandle, key: &str) -> Result<HostConfig, String> {
    let store = app.state::<Store>();
    let hosts = store.load_hosts().map_err(|e| e.to_string())?;
    hosts
        .into_iter()
        .find(|h| h.id == key || h.name == key)
        .ok_or_else(|| format!("未找到主机：{key}"))
}

/// Ask the user to approve a risky command and wait for the answer.
async fn ask_user(
    app: &tauri::AppHandle,
    host: &HostConfig,
    command: &str,
    reason: &str,
) -> Result<(), String> {
    let server = app.state::<McpServer>();
    let id = uuid::Uuid::new_v4().to_string();
    let answer = server.confirmations.open(id.clone());
    let request = json!({
        "id": id,
        "host": host.summary(),
        "command": command,
        "reason": reason,
    });
    if let Err(e) = app.emit("mcp:confirm", request) {
        server.confirmations.cancel(&id);
        return Err(format!("无法请用户确认（界面不可用）：{e}"));
    }
    match tokio::time::timeout(CONFIRM_TIMEOUT, answer).await {
        Ok(Ok(true)) => Ok(()),
        Ok(Ok(false)) => Err("用户拒绝了这条命令，未执行".to_string()),
        Ok(Err(_)) => Err("确认请求已失效，命令未执行".to_string()),
        Err(_) => Err(format!(
            "等待用户确认超时（{} 秒），命令未执行",
            CONFIRM_TIMEOUT.as_secs()
        )),
    }
}

/// Run one command on `host` with a time limit.
async fn run_bounded(host: &HostConfig, command: &str) -> Result<String, String> {
    match tokio::time::timeout(COMMAND_TIMEOUT, ssh::exec_once(host, command)).await {
        Ok(out) => out,
        Err(_) => Err(format!(
            "命令执行超过 {} 秒，已中断",
            COMMAND_TIMEOUT.as_secs()
        )),
    }
}

async fn call_tool(
    app: &tauri::AppHandle,
    req: &Value,
    token: Option<&str>,
) -> Result<String, String> {
    let params = req.get("params").cloned().unwrap_or(Value::Null);
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let args = params.get("arguments").cloned().unwrap_or(Value::Null);

    check_authorized(app, token)?;

    let arg_str = |key: &str| -> Result<String, String> {
        args.get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| format!("缺少参数：{key}"))
    };

    match name {
        "list_hosts" => {
            let store = app.state::<Store>();
            let hosts = store.load_hosts().map_err(|e| e.to_string())?;
            let list: Vec<Value> = hosts
                .iter()
                .map(|h| {
                    json!({
                        "id": h.id,
                        "name": h.name,
                        "kind": if h.kind == ssh_link_core::ConnectionKind::Serial { "serial" } else { "ssh" },
                        "host": h.host,
                        "port": h.port,
                        "username": h.username,
                    })
                })
                .collect();
            Ok(redact(
                &serde_json::to_string_pretty(&list).unwrap_or_default(),
            ))
        }
        "run_command" => {
            let host = find_host(app, &arg_str("host")?)?;
            let command = arg_str("command")?;

            let risk = analyze_command(&command);
            match risk.level {
                Risk::Block => Err(format!("已拒绝执行：{}", risk.reason)),
                // Deliberately not a parameter the client can set: only the
                // user approves, by answering the dialog in the app window.
                Risk::Confirm => {
                    ask_user(app, &host, &command, &risk.reason).await?;
                    let out = run_bounded(&host, &command).await?;
                    Ok(redact(&out))
                }
                Risk::Safe => {
                    let out = run_bounded(&host, &command).await?;
                    Ok(redact(&out))
                }
            }
        }
        "list_dir" => {
            let host = find_host(app, &arg_str("host")?)?;
            let path = arg_str("path")?;
            let cmd = format!("ls -la {}", shell_quote(&path));
            let out = run_bounded(&host, &cmd).await?;
            Ok(redact(&out))
        }
        "read_file" => {
            let host = find_host(app, &arg_str("host")?)?;
            let path = arg_str("path")?;
            let cmd = format!("head -c 65536 {}", shell_quote(&path));
            let out = run_bounded(&host, &cmd).await?;
            Ok(redact(&out))
        }
        "system_info" => {
            let host = find_host(app, &arg_str("host")?)?;
            let cmd = "uname -a; echo ---; uptime; echo ---; free -m; echo ---; df -h";
            let out = run_bounded(&host, cmd).await?;
            Ok(redact(&out))
        }
        other => Err(format!("未知工具：{other}")),
    }
}

/// Quote a shell argument safely.
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
