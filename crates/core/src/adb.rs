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

/// ADB 日志目录（由外壳在启动时设置为数据目录）。
static LOG_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// 设置 ADB 日志目录（通常是数据目录），之后所有 adb 相关步骤都会写 adb.log。
pub fn set_log_dir(dir: impl Into<std::path::PathBuf>) {
    let _ = LOG_DIR.set(dir.into());
}

/// 日志开关与等级（由设置在保存时同步过来）。
static LOG_ENABLED: AtomicBool = AtomicBool::new(true);
static LOG_LEVEL: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(2);

/// 日志等级：0=off，1=error，2=info，3=debug。
pub fn set_log_config(enabled: bool, level: &str) {
    LOG_ENABLED.store(enabled, Ordering::Relaxed);
    let value = match level.trim().to_ascii_lowercase().as_str() {
        "off" => 0,
        "error" => 1,
        "debug" => 3,
        _ => 2,
    };
    LOG_LEVEL.store(value, Ordering::Relaxed);
}

fn log_allowed(level: u8) -> bool {
    LOG_ENABLED.load(Ordering::Relaxed) && LOG_LEVEL.load(Ordering::Relaxed) >= level
}

/// 日志文件完整路径（供界面提示用户去取）。
pub fn log_path() -> std::path::PathBuf {
    LOG_DIR
        .get()
        .cloned()
        .unwrap_or_else(std::env::temp_dir)
        .join("adb.log")
}

/// 追加一行 ADB 日志：同时写 stderr 与数据目录下的 adb.log。
pub(crate) fn adb_log(message: impl AsRef<str>) {
    if !log_allowed(2) {
        return;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let line = format!("[{now}] {}\n", message.as_ref());
    eprintln!("[adb] {}", message.as_ref());
    append_log(&line);
}

/// 只在高等级（error 及以上）记录的错误日志。
pub(crate) fn adb_log_error(message: impl AsRef<str>) {
    if !log_allowed(1) {
        return;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let line = format!("[{now}] [error] {}\n", message.as_ref());
    eprintln!("[adb][error] {}", message.as_ref());
    append_log(&line);
}

/// Append one line to `adb.log`, keeping the file bounded: past
/// [`ADB_LOG_LIMIT`] bytes it is rotated to `adb.log.1` (replacing the
/// previous rotated file).
fn append_log(line: &str) {
    let path = log_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let oversized = std::fs::metadata(&path)
        .map(|m| m.len() > ADB_LOG_LIMIT)
        .unwrap_or(false);
    if oversized {
        let rotated = path.with_file_name("adb.log.1");
        let _ = std::fs::rename(&path, rotated);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = file.write_all(line.as_bytes());
    }
}

/// Upper bound for `adb.log` before it is rotated.
const ADB_LOG_LIMIT: u64 = 1024 * 1024;

/// 缓存解析到的 adb 可执行文件路径。
static ADB_BIN: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// 在 PATH 目录里找可执行文件（纯文件系统查找，不启动任何进程）。
fn path_lookup(exe: &str) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(exe);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().to_string());
        }
    }
    None
}

/// 解析 adb 可执行文件。
///
/// 注意：这里**绝不启动 adb 进程**。早先用 `adb version` 探测会在 GUI 里闪出
/// 控制台黑框，而且一旦该进程卡住，OnceLock 的初始化会永久阻塞后续所有调用
/// （表现为「双击 ADB 设备后 shell 永远不出来」）。现在只做文件查找。
fn resolve_adb() -> String {
    ADB_BIN
        .get_or_init(|| {
            // 0) 显式指定优先
            if let Ok(custom) = std::env::var("SSH_LINK_ADB") {
                let custom = custom.trim().to_string();
                if !custom.is_empty() && std::path::Path::new(&custom).is_file() {
                    return custom;
                }
            }

            let exe = if cfg!(windows) { "adb.exe" } else { "adb" };

            // 1) PATH
            if let Some(found) = path_lookup(exe) {
                return found;
            }

            // 2) ANDROID_HOME / ANDROID_SDK_ROOT + 常见安装目录
            let mut roots: Vec<String> = Vec::new();
            for key in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
                if let Ok(value) = std::env::var(key) {
                    if !value.trim().is_empty() {
                        roots.push(value);
                    }
                }
            }
            #[cfg(windows)]
            {
                if let Ok(local) = std::env::var("LOCALAPPDATA") {
                    roots.push(format!("{local}\\Android\\Sdk"));
                }
                if let Ok(home) = std::env::var("USERPROFILE") {
                    roots.push(format!("{home}\\AppData\\Local\\Android\\Sdk"));
                    roots.push(format!("{home}\\scoop\\apps\\adb\\current"));
                    roots.push(home.clone());
                }
                roots.push("C:\\platform-tools".to_string());
                roots.push("C:\\Android\\platform-tools".to_string());
                roots.push("C:\\adb".to_string());
            }
            #[cfg(not(windows))]
            {
                if let Ok(home) = std::env::var("HOME") {
                    roots.push(format!("{home}/Android/Sdk"));
                    roots.push(format!("{home}/Library/Android/sdk"));
                    roots.push(format!("{home}/.local/share/android-sdk"));
                    roots.push(home.clone());
                }
                roots.push("/usr/lib/android-sdk".to_string());
                roots.push("/opt/android-sdk".to_string());
            }

            for root in roots {
                for candidate in [
                    std::path::Path::new(&root).join("platform-tools").join(exe),
                    std::path::Path::new(&root).join(exe),
                    std::path::Path::new(&root)
                        .join("platform-tools")
                        .join("adb"),
                ] {
                    if candidate.is_file() {
                        return candidate.to_string_lossy().to_string();
                    }
                }
            }

            // 3) 兜底：仍然用 exe 名，让调用方把 spawn 错误显示出来
            exe.to_string()
        })
        .clone()
}

/// 创建一个 adb 命令，且在 Windows 上永不显示控制台窗口。
fn adb_command() -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(resolve_adb());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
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

/// 重启设备。
///
/// `mode` 为空 = 普通重启（`adb reboot`）；否则追加参数：
/// `recovery` → 重启到 Recovery，`bootloader` → 重启到 Bootloader。
/// 带 8 秒超时，避免设备离线时把调用线程挂死。
pub fn reboot_device(serial: &str, mode: &str) -> Result<(), String> {
    let serial = serial.trim().to_string();
    if serial.is_empty() {
        return Err("未选择 ADB 设备".to_string());
    }
    let mode = mode.trim().to_string();
    adb_log(format!("重启设备：serial={serial} mode={mode:?}"));

    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut cmd = adb_command();
        cmd.args(["-s", &serial, "reboot"]);
        if !mode.is_empty() {
            cmd.arg(&mode);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let result = match cmd.output() {
            Ok(out) if out.status.success() => Ok(()),
            Ok(out) => {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let msg = if err.is_empty() {
                    format!("adb reboot 退出码 {:?}", out.status.code())
                } else {
                    err
                };
                adb_log_error(format!("重启失败：{msg}"));
                Err(msg)
            }
            Err(e) => {
                adb_log_error(format!("执行 adb reboot 失败：{e}"));
                Err(format!("执行 adb reboot 失败：{e}"))
            }
        };
        let _ = tx.send(result);
    });

    match rx.recv_timeout(Duration::from_secs(8)) {
        Ok(result) => result,
        Err(_) => Err("adb reboot 超时（8 秒），请确认设备在线".to_string()),
    }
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
                // Starting the server spawns a process, so only try that for
                // the first few misses; afterwards poll quietly (a machine
                // without a working adb must not get a process spawned every
                // few seconds forever).
                let devices = if failures < 3 {
                    list_devices()
                } else {
                    list_devices_quiet()
                };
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
/// 只走 adb host 协议（有 1.5s 读写超时，不会永久阻塞）。
fn device_state_via_host(serial: &str) -> Option<String> {
    let text = host_request("host:devices").ok()?;
    parse_devices(&text)
        .into_iter()
        .find(|d| d.serial == serial)
        .map(|d| d.state)
}

/// 设备状态查询：每一步都有硬超时，任何一个环节卡住都不会拖死会话。
async fn device_state(serial: &str) -> Option<String> {
    // 1) adb host 协议（阻塞套接字放到 blocking 线程，外层加超时）
    let serial_a = serial.to_string();
    if let Ok(Ok(Some(state))) = tokio::time::timeout(
        Duration::from_millis(2000),
        tokio::task::spawn_blocking(move || device_state_via_host(&serial_a)),
    )
    .await
    {
        return Some(state);
    }

    // 2) 兜底 `adb -s <serial> get-state`，硬超时 3 秒（关键：绝不允许无限阻塞）
    let serial_b = serial.to_string();
    let run = tokio::task::spawn_blocking(move || {
        let mut cmd = adb_command();
        cmd.args(["-s", &serial_b, "get-state"])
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
    });
    match tokio::time::timeout(Duration::from_secs(3), run).await {
        Ok(Ok(state)) => state,
        _ => None,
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
        match device_state(serial).await {
            Some(state) if state == "device" => return Ok(()),
            Some(state) => {
                last_state = state.clone();
                // 每秒刷新一次提示，让界面始终能看到当前进展/原因。
                if attempt % 2 == 0 {
                    let _ = events.send(SessionEvent::Status {
                        id: session_id.to_string(),
                        status: SessionStatus::Connecting,
                        message: format!("{}（已等待 {}s）", state_hint(&state), attempt / 2),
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

/// 探测设备上的 `adb shell` 是否支持 `-t`（分配 PTY）。
///
/// 部分设备/旧版 adb 在管道 stdin/stdout 下用 `-t` 会直接没有输出，
/// 表现出来就是「连上了但终端一片空白」。这里用一次带超时的探测来决定参数。
async fn shell_supports_tty(serial: &str) -> bool {
    let mut cmd = tokio::process::Command::new(resolve_adb());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.as_std_mut().creation_flags(0x0800_0000);
    }
    cmd.args(["-s", serial, "shell", "-t", "echo __ssh_link_ok__"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    match tokio::time::timeout(Duration::from_secs(3), cmd.output()).await {
        Ok(Ok(out)) => {
            let text = String::from_utf8_lossy(&out.stdout);
            let err = String::from_utf8_lossy(&out.stderr);
            text.contains("__ssh_link_ok__") || !err.trim().is_empty()
        }
        _ => false,
    }
}

/// PTY 模式下把落单的 `\r`（回车）补成 `\r\n`。
///
/// `adb shell -t` 分配的是设备 PTY，终端驱动在部分机型/组合下不会把 CR 翻成 LF，
/// 于是按一次回车命令不提交、按第二次才生效。补一个 LF 就能一次提交。
fn normalize_enter(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 8);
    let mut i = 0;
    while i < data.len() {
        let byte = data[i];
        if byte == b'\r' && data.get(i + 1) != Some(&b'\n') {
            out.push(b'\r');
            out.push(b'\n');
        } else {
            out.push(byte);
        }
        i += 1;
    }
    out
}

/// Drive an `adb shell` session until the shell exits.
pub async fn run_adb_session(
    host: HostConfig,
    mut stdin_rx: mpsc::Receiver<Vec<u8>>,
    session_id: String,
    events: mpsc::UnboundedSender<SessionEvent>,
) {
    let connected = Arc::new(AtomicBool::new(false));
    {
        let guard_events = events.clone();
        let guard_id = session_id.clone();
        let guard_flag = connected.clone();
        tokio::spawn(async move {
            for _ in 0..20 {
                tokio::time::sleep(Duration::from_secs(1)).await;
                if guard_flag.load(Ordering::Relaxed) {
                    return;
                }
            }
            if !guard_flag.load(Ordering::Relaxed) {
                adb_log_error("连接看门狗：20 秒仍未连上，判定超时");
                let _ = guard_events.send(SessionEvent::Status {
                    id: guard_id,
                    status: SessionStatus::Error,
                    message: format!("连接超时（20 秒）。诊断日志：{}", log_path().display()),
                });
            }
        });
    }

    adb_log(format!(
        "=== 新的 ADB 会话：name={:?} serial={:?} kind={:?}",
        host.name, host.adb_serial, host.kind
    ));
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

    // 等待设备就绪/授权；失败也继续尝试直接开 shell（很多设备 get-state 异常
    // 但 shell 是可用的），真正的失败由下面的早退检测兜底。
    adb_log("开始等待设备授权/就绪");
    if let Err(message) = wait_authorized(&serial, &session_id, &events).await {
        adb_log(format!("等待结束但有错误：{message}"));
        let _ = events.send(SessionEvent::Status {
            id: session_id.clone(),
            status: SessionStatus::Connecting,
            message: format!("{message}，仍尝试直接打开 shell…"),
        });
    }

    // 先探测是否需要 -t：支持就分配 PTY（有回显、有提示符），
    // 不支持则退回普通管道模式，避免「连上但终端空白」。
    adb_log("开始探测 -t 支持情况");
    let use_tty = shell_supports_tty(&serial).await;
    adb_log(format!("-t 探测结果：{use_tty}"));
    let _ = events.send(SessionEvent::Status {
        id: session_id.clone(),
        status: SessionStatus::Connecting,
        message: if use_tty {
            "正在打开 shell（PTY 模式）…".to_string()
        } else {
            "正在打开 shell（兼容模式）…".to_string()
        },
    });

    let mut cmd = adb_command();
    let mut args: Vec<String> = vec!["-s".to_string(), serial.clone(), "shell".to_string()];
    if use_tty {
        args.push("-t".to_string());
    }
    cmd.args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    adb_log(format!("准备执行：{:?} {:?}", resolve_adb(), args));

    let mut child = match cmd.spawn() {
        Ok(c) => {
            adb_log(format!("spawn 成功，pid={}", c.id()));
            c
        }
        Err(e) => {
            adb_log_error(format!("spawn 失败：{e}"));
            let _ = events.send(SessionEvent::Status {
                id: session_id.clone(),
                status: SessionStatus::Error,
                message: format!(
                    "启动 adb shell 失败（adb={}）：{e}。请确认已安装 Android platform-tools 且 adb 可用",
                    resolve_adb()
                ),
            });
            return;
        }
    };

    // 给 adb 一点时间：设备离线、未授权、端口被占用时它会立刻退出并打印原因，
    // 这里提前捕获，避免界面一直停在「正在连接」。
    tokio::time::sleep(Duration::from_millis(700)).await;
    adb_log(format!(
        "700ms 后 try_wait = {:?}",
        child.try_wait().map(|o| o.map(|s| s.to_string()))
    ));
    if let Ok(Some(status)) = child.try_wait() {
        let mut detail = String::new();
        if let Some(mut err) = child.stderr.take() {
            let mut buf = String::new();
            let _ = err.read_to_string(&mut buf);
            detail = buf.trim().to_string();
        }
        adb_log_error(format!("adb shell 提前退出：{status}；stderr={detail}"));
        let message = if detail.is_empty() {
            format!(
                "adb shell 已退出（{status}）：请确认设备在线且已授权 USB 调试。诊断日志：{}",
                log_path().display()
            )
        } else {
            format!(
                "adb shell 启动失败：{detail}。诊断日志：{}",
                log_path().display()
            )
        };
        let _ = events.send(SessionEvent::Status {
            id: session_id.clone(),
            status: SessionStatus::Error,
            message,
        });
        return;
    }

    connected.store(true, Ordering::Relaxed);
    adb_log("标记为已连接（尚未收到设备输出）");
    let _ = events.send(SessionEvent::Status {
        id: session_id.clone(),
        status: SessionStatus::Connected,
        message: "已连接".to_string(),
    });

    let stop = Arc::new(AtomicBool::new(false));
    let got_output = Arc::new(AtomicBool::new(false));

    // 看门狗：若 6 秒内一条设备输出都没收到，把状态提示换成更明确的信息，
    // 避免界面「已连接但空白」让人以为卡死。
    {
        let probe_events = events.clone();
        let probe_id = session_id.clone();
        let probe_stop = stop.clone();
        let probe_output = got_output.clone();
        tokio::spawn(async move {
            for _ in 0..6 {
                tokio::time::sleep(Duration::from_secs(1)).await;
                if probe_stop.load(Ordering::Relaxed) {
                    return;
                }
                if probe_output.load(Ordering::Relaxed) {
                    return;
                }
            }
            if !probe_output.load(Ordering::Relaxed) {
                adb_log("看门狗：6 秒内未收到设备输出");
                let _ = probe_events.send(SessionEvent::Status {
                    id: probe_id,
                    status: SessionStatus::Connected,
                    message: format!(
                        "已连接，但 6 秒内设备没有输出（可按回车试试）。诊断日志：{}",
                        log_path().display()
                    ),
                });
            }
        });
    }

    // stdout / stderr → session events
    let mut readers = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        readers.push(spawn_reader(
            stdout,
            session_id.clone(),
            events.clone(),
            stop.clone(),
            got_output.clone(),
        ));
    }
    if let Some(stderr) = child.stderr.take() {
        readers.push(spawn_reader(
            stderr,
            session_id.clone(),
            events.clone(),
            stop.clone(),
            got_output.clone(),
        ));
    }

    // stdin writer thread
    let write_stop = stop.clone();
    let mut stdin = child.stdin.take();
    let tty_write = use_tty;
    let writer = std::thread::spawn(move || {
        while !write_stop.load(Ordering::Relaxed) {
            match stdin_rx.blocking_recv() {
                Some(data) => {
                    let bytes = if tty_write {
                        normalize_enter(&data)
                    } else {
                        data
                    };
                    let Some(si) = stdin.as_mut() else { break };
                    if si.write_all(&bytes).is_err() {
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
        adb_log(format!("adb shell 进程退出，code={code:?}"));
        let _ = exit_events.send(SessionEvent::Exit { id: exit_id, code });
    });

    // Joining these blocking threads here would pin a runtime worker thread
    // for the whole life of the shell (and starve every other session with
    // it), so wait for them on the blocking pool instead.
    let _ = tokio::task::spawn_blocking(move || {
        let _ = waiter.join();
        stop.store(true, Ordering::Relaxed);
        let _ = writer.join();
        for r in readers {
            let _ = r.join();
        }
    })
    .await;
}

fn spawn_reader<R: Read + Send + 'static>(
    mut reader: R,
    session_id: String,
    events: mpsc::UnboundedSender<SessionEvent>,
    stop: Arc<AtomicBool>,
    got_output: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        let mut first = true;
        while !stop.load(Ordering::Relaxed) {
            match reader.read(&mut buf) {
                Ok(0) => {
                    adb_log("设备输出流结束（EOF）");
                    break;
                }
                Ok(n) => {
                    got_output.store(true, Ordering::Relaxed);
                    if first {
                        first = false;
                        adb_log(format!("收到首批设备输出（{n} 字节）"));
                    }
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
