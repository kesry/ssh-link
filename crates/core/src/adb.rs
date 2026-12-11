//! ADB device sessions: `adb shell` over a local USB/Wi-Fi connected device.
//!
//! Unlike SSH there is no network stack to manage — we simply drive the local
//! `adb` binary. Opening a shell on an unauthorized device triggers Android's
//! "允许 USB 调试吗？" dialog on the phone, which is exactly what we want when
//! the user double-clicks an ADB host.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::models::{HostConfig, SessionStatus};
use crate::session::SessionEvent;

/// One device reported by `adb devices`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdbDevice {
    pub serial: String,
    pub state: String,
    #[serde(default)]
    pub model: String,
}

/// Run `adb devices -l` and parse the result. Returns an empty list when the
/// adb binary is missing.
pub fn list_devices() -> Vec<AdbDevice> {
    let output = Command::new("adb").arg("devices").arg("-l").output();
    let Ok(output) = output else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut devices = Vec::new();

    for line in text.lines().skip(1) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('*') {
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

/// Resolve the device serial for a host profile.
fn serial_of(host: &HostConfig) -> String {
    if !host.adb_serial.trim().is_empty() {
        host.adb_serial.trim().to_string()
    } else {
        host.serial_port.trim().to_string()
    }
}

fn adb_state(serial: &str) -> Result<String, String> {
    let output = Command::new("adb")
        .args(["-s", serial, "get-state"])
        .output()
        .map_err(|e| format!("无法执行 adb：{e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "设备不可用".to_string()
        } else {
            err
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Wait until the device reports `device` (authorized). Android shows its USB
/// debugging prompt the first time adb talks to an unauthorized device.
fn wait_authorized(
    serial: &str,
    session_id: &str,
    events: &mpsc::UnboundedSender<SessionEvent>,
) -> Result<(), String> {
    for attempt in 0..60 {
        match adb_state(serial) {
            Ok(state) if state == "device" => return Ok(()),
            Ok(state) => {
                let message = if state == "unauthorized" {
                    "等待设备授权：请在手机上点击「允许 USB 调试」".to_string()
                } else {
                    format!("设备状态：{state}，等待就绪…")
                };
                let _ = events.send(SessionEvent::Status {
                    id: session_id.to_string(),
                    status: SessionStatus::Connecting,
                    message,
                });
            }
            Err(e) => {
                if attempt == 0 {
                    return Err(format!("{e}\n请确认已安装 adb 并启用 USB 调试"));
                }
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err("等待设备授权超时，请在手机上允许 USB 调试后重试".to_string())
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

    // Trigger / wait for the on-device authorization prompt.
    if let Err(message) = wait_authorized(&serial, &session_id, &events) {
        let _ = events.send(SessionEvent::Status {
            id: session_id.clone(),
            status: SessionStatus::Error,
            message,
        });
        return;
    }

    let mut child = match Command::new("adb")
        .args(["-s", &serial, "shell"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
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
