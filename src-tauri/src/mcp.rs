//! Built-in MCP (Model Context Protocol) server.
//!
//! Exposes ssh-link hosts to an AI client over a tiny JSON-RPC/HTTP endpoint
//! bound to 127.0.0.1. Access requires an *unexpired* authorization issued from
//! the settings dialog, every command is screened by the shared safety guard and
//! all output is redacted before it leaves the machine.

use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use ssh_link_core::guard::{analyze_command, redact, Risk};
use ssh_link_core::ssh;
use ssh_link_core::{HostConfig, Store};
use tauri::Manager;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// Handles to the background server so it can be stopped again.
pub struct McpServer {
    running: Arc<AtomicBool>,
    port: Arc<AtomicU16>,
}

impl Default for McpServer {
    fn default() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            port: Arc::new(AtomicU16::new(0)),
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

impl McpServer {
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn port(&self) -> u16 {
        self.port.load(Ordering::SeqCst)
    }

    /// Start listening on 127.0.0.1:`port`. No-op when already running.
    pub fn start(&self, app: tauri::AppHandle, port: u16) -> Result<(), String> {
        if self.is_running() {
            return Ok(());
        }
        self.running.store(true, Ordering::SeqCst);
        self.port.store(port, Ordering::SeqCst);
        let running = Arc::clone(&self.running);
        let bound = Arc::clone(&self.port);

        tauri::async_runtime::spawn(async move {
            let listener = match TcpListener::bind(("127.0.0.1", port)).await {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("[mcp] bind 127.0.0.1:{port} failed: {e}");
                    running.store(false, Ordering::SeqCst);
                    bound.store(0, Ordering::SeqCst);
                    return;
                }
            };
            while running.load(Ordering::SeqCst) {
                match tokio::time::timeout(Duration::from_millis(400), listener.accept()).await {
                    Ok(Ok((stream, _addr))) => {
                        let app = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = handle_conn(app, stream).await;
                        });
                    }
                    Ok(Err(_)) => break,
                    Err(_) => continue, // timeout tick: re-check the running flag
                }
            }
        });
        Ok(())
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
        self.port.store(0, Ordering::SeqCst);
    }
}

/// Read one HTTP request and reply with the JSON-RPC result.
async fn handle_conn(app: tauri::AppHandle, mut stream: TcpStream) -> Result<(), String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];

    // Headers
    let header_end = loop {
        let n = stream.read(&mut chunk).await.map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
            break pos + 4;
        }
        if buf.len() > 64 * 1024 {
            return Ok(());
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

    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut chunk).await.map_err(|e| e.to_string())?;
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
            let _ = stream
                .write_all(
                    b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
            return Ok(());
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

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Dispatch one JSON-RPC message.
async fn handle_rpc(app: &tauri::AppHandle, req: Value, token: Option<&str>) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();

    // Notifications carry no id and expect no answer.
    id.as_ref()?;
    let id = id.unwrap_or(Value::Null);

    let reply =
        |result: Value| Some(json!({ "jsonrpc": "2.0", "id": id.clone(), "result": result }));
    let fail = |code: i64, message: &str| {
        Some(json!({
            "jsonrpc": "2.0",
            "id": id.clone(),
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
            "description": "在一个已授权的主机上执行单条命令。危险命令会被拒绝或要求 confirm=true。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": { "type": "string", "description": "主机 ID 或主机名" },
                    "command": { "type": "string", "description": "要执行的命令" },
                    "confirm": { "type": "boolean", "description": "危险命令需要显式确认" }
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
            let confirmed = args
                .get("confirm")
                .and_then(Value::as_bool)
                .unwrap_or(false);

            let risk = analyze_command(&command);
            match risk.level {
                Risk::Block => Err(format!("已拒绝执行：{}", risk.reason)),
                Risk::Confirm if !confirmed => Err(format!(
                    "该命令需要二次确认：{}\n如确认执行，请重新调用并传入 confirm=true",
                    risk.reason
                )),
                _ => {
                    let out = ssh::exec_once(&host, &command).await?;
                    Ok(redact(&out))
                }
            }
        }
        "list_dir" => {
            let host = find_host(app, &arg_str("host")?)?;
            let path = arg_str("path")?;
            let cmd = format!("ls -la {}", shell_quote(&path));
            let out = ssh::exec_once(&host, &cmd).await?;
            Ok(redact(&out))
        }
        "read_file" => {
            let host = find_host(app, &arg_str("host")?)?;
            let path = arg_str("path")?;
            let cmd = format!("head -c 65536 {}", shell_quote(&path));
            let out = ssh::exec_once(&host, &cmd).await?;
            Ok(redact(&out))
        }
        "system_info" => {
            let host = find_host(app, &arg_str("host")?)?;
            let cmd = "uname -a; echo ---; uptime; echo ---; free -m; echo ---; df -h";
            let out = ssh::exec_once(&host, cmd).await?;
            Ok(redact(&out))
        }
        other => Err(format!("未知工具：{other}")),
    }
}

/// Quote a shell argument safely.
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
