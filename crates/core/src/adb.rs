//! ADB device sessions: `adb shell` over a local USB/Wi-Fi connected device.
//!
//! Device discovery talks to the **adb host server socket** (127.0.0.1:5037)
//! instead of spawning `adb devices` over and over: spawning a process on every
//! poll flashed a console window on Windows. Process spawns we cannot avoid
//! (`adb start-server`, `adb shell`) are created with a hidden console.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::models::{HostConfig, SessionStatus};
use crate::session::SessionEvent;

/// Default port of the local adb host server.
const ADB_SERVER: &str = "127.0.0.1:5037";

/// One device reported by the adb server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdbDevice {
    pub serial: String,
    pub state: String,
    #[serde(default)]
    pub model: String,
}

/// Create an `adb` command whose console window never appears on Windows.
fn adb_command() -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new("adb");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: keep the GUI app from flashing a console window.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Start the adb server once (hidden console) when it is not running yet.
fn ensure_server() {
    let mut cmd = adb_command();
    cmd.arg("start-server")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let _ = cmd.status();
}

fn connect_server() -> Result<TcpStream, String> {
    let addr = ADB_SERVER
        .parse()
        .map_err(|e| format!("adb 地址无效：{e}"))?;
    let stream = TcpStream::connect_timeout(&addr, Duration::from_millis(800))
        .map_err(|e| format!("连接 adb 服务失败：{e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(1500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(1500)));
    Ok(stream)
}

/// Send one adb host service request and return its payload.
///
/// The adb host protocol is: 4-hex length + service name, then `OKAY` followed by
/// (for most host services) a 4-hex length and the payload.
fn host_request(service: &str) -> Result<String, String> {
    let mut stream = connect_server()?;
    let request = format!("{:04x}{}", service.len(), service);
    stream
        .write_all(request.as_bytes())
        .map_err(|e| format!("发送 adb 请求失败：{e}"))?;

    let mut status = [0u8; 4];
    stream
        .read_exact(&mut status)
        .map_err(|e| format!("读取 adb 响应失败：{e}"))?;
    if &status != b"OKAY" {
        return Err("adb 服务拒绝了请求".to_string());
    }

    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    // Strip the length prefix when present.
    if raw.len() >= 4 {
        if let Ok(text) = std::str::from_utf8(&raw[..4]) {
            if let Ok(len) = usize::from_str_radix(text, 16) {
                let rest = &raw[4..];
                if len <= rest.len() {
                    return Ok(String::from_utf8_lossy(&rest[..len]).to_string());
                }
            }
        }
    }
    Ok(String::from_utf8_lossy(&raw).to_string())
}

/// Parse the device table produced by `host:devices` / `host:devices-l`.
fn parse_devices(text: &str) -> Vec<AdbDevice> {
    let mut devices = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(serial) = parts.next() else { continue };
        let Some(state) = parts.next() else { continue };
        let model = parts
            .find_map(|p| p.strip_prefix("model:"))
            .unwrap_or_default()
            .replace('_', " ");
        devices.push(AdbDevice {
            serial: serial.to_string(),
            state: state.to_string(),
            model,
        });
    }
    devices
}

/// Current device list, queried through the adb server socket (no process spawn).
pub fn list_devices() -> Vec<AdbDevice> {
    if let Ok(text) = host_request("host:devices-l") {
        return parse_devices(&text);
    }
    // Server not running: start it once, then retry.
    ensure_server();
    std::thread::sleep(Duration::from_millis(400));
    host_request("host:devices-l")
        .map(|text| parse_devices(&text))
        .unwrap_or_default()
}

/// Device list queried without ever starting the adb server.
///
/// Used by the USB fingerprint loop: it must stay side-effect free, otherwise a
/// missing adb server would be spawned on every poll.
pub fn list_devices_quiet() -> Vec<AdbDevice> {
    host_request("host:devices-l")
        .map(|text| parse_devices(&text))
        .unwrap_or_default()
}

/// Long-lived device watcher.
///
/// Uses `host:track-devices` so the adb server pushes a new table on every
/// connect/disconnect — no polling, no console windows. Falls back to a socket
/// poll when the server does not support tracking.
pub fn watch_devices() -> mpsc::UnboundedReceiver<Vec<AdbDevice>> {
    let (tx, rx) = mpsc::unbounded_channel();
    std::thread::spawn(move || {
        let mut last = String::new();
        let mut failures = 0u32;
        loop {
            if track_once(&tx, &mut last).is_err() {
                // Server missing or tracking unsupported → query over the socket.
                let devices = list_devices();
                let key = format!("{devices:?}");
                if key != last {
                    last = key;
                    let _ = tx.send(devices);
                }
                // Back off when adb is unavailable so nothing is spawned in a loop.
                failures = failures.saturating_add(1);
                let wait = if failures > 5 { 10 } else { 2 };
                std::thread::sleep(Duration::from_secs(wait));
            } else {
                failures = 0;
            }
        }
    });
    rx
}

/// Stream `host:track-devices-l` frames until the socket dies.
fn track_once(tx: &mpsc::UnboundedSender<Vec<AdbDevice>>, last: &mut String) -> Result<(), String> {
    let mut stream = connect_server()?;
    let service = "host:track-devices-l";
    let request = format!("{:04x}{}", service.len(), service);
    stream
        .write_all(request.as_bytes())
        .map_err(|e| e.to_string())?;

    let mut status = [0u8; 4];
    stream.read_exact(&mut status).map_err(|e| e.to_string())?;
    if &status != b"OKAY" {
        return Err("track-devices 不可用".to_string());
    }
    // Tracking frames have no read timeout.
    let _ = stream.set_read_timeout(None);

    loop {
        let mut len_buf = [0u8; 4];
        stream
            .read_exact(&mut len_buf)
            .map_err(|e| format!("track 结束：{e}"))?;
        let len = usize::from_str_radix(std::str::from_utf8(&len_buf).unwrap_or("0"), 16)
            .map_err(|e| format!("帧长度无效：{e}"))?;
        let mut payload = vec![0u8; len];
        stream
            .read_exact(&mut payload)
            .map_err(|e| format!("读取设备表失败：{e}"))?;
        let text = String::from_utf8_lossy(&payload).to_string();
        if text != *last {
            *last = text.clone();
            let _ = tx.send(parse_devices(&text));
        }
    }
}

/// Resolve the device serial for a host profile.
fn serial_of(host: &HostConfig) -> String {
    if !host.adb_serial.trim().is_empty() {
        host.adb_serial.trim().to_string()
    } else {
        host.serial_port.trim().to_string()
    }
}

/// State of one device, read from the server socket.
fn device_state(serial: &str) -> Option<String> {
    if let Ok(text) = host_request("host:devices") {
        if let Some(state) = parse_devices(&text)
            .into_iter()
            .find(|d| d.serial == serial)
            .map(|d| d.state)
        {
            return Some(state);
        }
    }

    // Fallback: ask adb directly (hidden console). `get-state` reports
    // device / offline / unauthorized.
    let mut cmd = adb_command();
    cmd.args(["-s", serial, "get-state"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let out = cmd.output().ok()?;
    let mut text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        text = String::from_utf8_lossy(&out.stderr).trim().to_string();
    }
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Wait until the device reports `device` (authorized). Android shows its USB
/// debugging prompt the first time adb talks to an unauthorized device.
/// Human-readable guidance for a non-ready device state.
fn state_hint(state: &str) -> String {
    match state {
        "unauthorized" => {
            "设备未授权：请在手机上点击「允许 USB 调试」并勾选「一律允许」".to_string()
        }
        "offline" => "设备离线：请重新插拔 USB 数据线".to_string(),
        "rescue" | "sideload" => format!("设备处于 {state} 模式，无法打开 shell"),
        "no permissions" | "insufficient permissions" => {
            "没有访问设备的权限：请把当前用户加入 plugdev 组，或按提示配置 udev 规则".to_string()
        }
        other => format!("设备状态：{other}，等待就绪…"),
    }
}

/// Wait until the device reports `device` (authorized).
///
/// Android shows its USB-debugging prompt the first time adb talks to an
/// unauthorized device, so waiting is the correct behaviour — but the reason must
/// reach the UI, otherwise it just looks like "connecting forever".
async fn wait_authorized(
    serial: &str,
    session_id: &str,
    events: &mpsc::UnboundedSender<SessionEvent>,
) -> Result<(), String> {
    // 60 × 500ms = 30s：足够去手机上点授权，又不会让人对着转圈干等两分钟。
    const ATTEMPTS: u32 = 60;
    let mut last_state = String::new();

    for attempt in 0..ATTEMPTS {
        match device_state(serial) {
            Some(state) if state == "device" => return Ok(()),
            Some(state) => {
                last_state = state.clone();
                // 每秒刷新一次提示，让界面始终能看到当前进展/原因。
                if attempt % 2 == 0 {
                    let _ = events.send(SessionEvent::Status {
                        id: session_id.to_string(),
                        status: SessionStatus::Connecting,
                        message: format!(
                            "{}（已等待 {}s）",
                            state_hint(&state),
                            attempt / 2
                        ),
                    });
                }
            }
            None => {
                if attempt == 0 {
                    return Err(format!(
                        "未找到 ADB 设备 {serial}：请确认数据线已连接并开启 USB 调试"
                    ));
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    Err(if last_state.is_empty() {
        "等待设备就绪超时：请重新插拔设备后重试".to_string()
    } else {
        format!(
            "等待设备就绪超时（当前状态：{last_state}）：{}",
            state_hint(&last_state)
        )
    })
}

/// Drive an `adb shell` session until the shell exits.
pub async fn run_adb_session(
    host: HostConfig,
    mut stdin_rx: mpsc::Receiver<Vec<u8>>,
    session_id: String,
    events: mpsc::UnboundedSender<SessionEvent>,
) {
    let serial = serial_of(&host);
    if serial.is_empty() {
        let _ = events.send(SessionEvent::Status {
            id: session_id.clone(),
            status: SessionStatus::Error,
            message: "未选择 ADB 设备".to_string(),
        });
        return;
    }

    // Tell the UI which device we are waiting for (the overlay shows this).
    let _ = events.send(SessionEvent::Status {
        id: session_id.clone(),
        status: SessionStatus::Connecting,
        message: format!("正在连接 ADB 设备 {serial}…"),
    });

    // Trigger / wait for the on-device authorization prompt.
    if let Err(message) = wait_authorized(&serial, &session_id, &events).await {
        let _ = events.send(SessionEvent::Status {
            id: session_id.clone(),
            status: SessionStatus::Error,
            message,
        });
        return;
    }

    let mut cmd = adb_command();
    // `-t` forces a PTY on the device: without it the remote shell is
    // non-interactive, so keystrokes are not echoed and prompts never appear.
    cmd.args(["-s", &serial, "shell", "-t"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = events.send(SessionEvent::Status {
                id: session_id.clone(),
                status: SessionStatus::Error,
                message: format!("启动 adb shell 失败：{e}"),
            });
            return;
        }
    };

    // 给 adb 一点时间：设备离线、未授权、端口被占用时它会立刻退出并打印原因，
    // 这里提前捕获，避免界面一直停在「正在连接」。
    tokio::time::sleep(Duration::from_millis(700)).await;
    if let Ok(Some(status)) = child.try_wait() {
        let mut detail = String::new();
        if let Some(mut err) = child.stderr.take() {
            let mut buf = String::new();
            let _ = err.read_to_string(&mut buf);
            detail = buf.trim().to_string();
        }
        let message = if detail.is_empty() {
            format!(
                "adb shell 已退出（{status}）：请确认设备在线且已授权 USB 调试"
            )
        } else {
            format!("adb shell 启动失败：{detail}")
        };
        let _ = events.send(SessionEvent::Status {
            id: session_id.clone(),
            status: SessionStatus::Error,
            message,
        });
        return;
    }

    let _ = events.send(SessionEvent::Status {
        id: session_id.clone(),
        status: SessionStatus::Connected,
        message: "已连接".to_string(),
    });

    let stop = Arc::new(AtomicBool::new(false));

    // stdout / stderr → session events
    let mut readers = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        readers.push(spawn_reader(
            stdout,
            session_id.clone(),
            events.clone(),
            stop.clone(),
        ));
    }
    if let Some(stderr) = child.stderr.take() {
        readers.push(spawn_reader(
            stderr,
            session_id.clone(),
            events.clone(),
            stop.clone(),
        ));
    }

    // stdin writer thread
    let write_stop = stop.clone();
    let mut stdin = child.stdin.take();
    let writer = std::thread::spawn(move || {
        while !write_stop.load(Ordering::Relaxed) {
            match stdin_rx.blocking_recv() {
                Some(data) => {
                    let Some(si) = stdin.as_mut() else { break };
                    if si.write_all(&data).is_err() {
                        break;
                    }
                    let _ = si.flush();
                }
                None => break,
            }
        }
    });

    // Wait for the process to exit on a blocking thread.
    let exit_events = events.clone();
    let exit_id = session_id.clone();
    let waiter = std::thread::spawn(move || {
        let code = child.wait().ok().and_then(|s| s.code()).map(|c| c as u32);
        let _ = exit_events.send(SessionEvent::Exit { id: exit_id, code });
    });

    let _ = waiter.join();
    stop.store(true, Ordering::Relaxed);
    let _ = writer.join();
    for r in readers {
        let _ = r.join();
    }
}

fn spawn_reader<R: Read + Send + 'static>(
    mut reader: R,
    session_id: String,
    events: mpsc::UnboundedSender<SessionEvent>,
    stop: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while !stop.load(Ordering::Relaxed) {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let _ = events.send(SessionEvent::Data {
                        id: session_id.clone(),
                        data: buf[..n].to_vec(),
                    });
                }
                Err(_) => break,
            }
        }
    })
}
