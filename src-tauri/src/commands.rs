//! Tauri command layer: bridges the frontend to the core library.

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use ssh_link_core::{
    FileEntry, HostConfig, Metrics, SessionInfo, SessionManager, SettingsView, Store,
};
use tauri::State;

// --- settings --------------------------------------------------------------

#[tauri::command]
pub fn get_settings(store: State<'_, Store>) -> SettingsView {
    store.settings_view()
}

#[tauri::command]
pub fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

// --- master password -------------------------------------------------------

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PasswordState {
    /// A master password has been configured.
    pub has_password: bool,
    /// Password configured but not yet entered in this session.
    pub locked: bool,
}

#[tauri::command]
pub fn password_state(store: State<'_, Store>) -> PasswordState {
    PasswordState {
        has_password: store.has_password(),
        locked: store.is_locked(),
    }
}

#[tauri::command]
pub fn set_password(
    app: tauri::AppHandle,
    store: State<'_, Store>,
    password: String,
) -> Result<(), String> {
    use tauri::Manager;
    store.set_password(&password).map_err(|e| e.to_string())?;

    // Startup migration runs before a password exists, so it cannot encrypt
    // legacy data yet. Retry it now that a key is available.
    if let Some(dir) = store.data_dir() {
        let _ = store.import_previous_dir(std::path::Path::new(&dir));
    }
    let mut legacy_dirs = Vec::new();
    if let Ok(d) = app.path().app_data_dir() {
        legacy_dirs.push(d);
    }
    if let Ok(d) = app.path().app_config_dir() {
        legacy_dirs.push(d);
    }
    for dir in legacy_dirs {
        let _ = store.migrate_legacy_json(&dir.join("hosts.json"));
    }
    Ok(())
}

#[tauri::command]
pub fn unlock_hosts(store: State<'_, Store>, password: String) -> Result<bool, String> {
    store.unlock(&password).map_err(|e| e.to_string())
}

/// Forget the unlocked key: the hosts file needs the master password again.
#[tauri::command]
pub fn lock_hosts(store: State<'_, Store>) {
    store.lock_hosts();
}

/// Local UI data (command history, snippets, send pages). Stored encrypted
/// inside the settings file, so it is only readable while unlocked.
#[tauri::command]
pub fn get_local_data(store: State<'_, Store>) -> Result<Option<String>, String> {
    store.local_data().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_local_data(store: State<'_, Store>, data: String) -> Result<(), String> {
    store.save_local_data(&data).map_err(|e| e.to_string())
}

/// AI screening model configuration (the API key is stored encrypted).
#[tauri::command]
pub fn get_ai_config(store: State<'_, Store>) -> Result<ssh_link_core::AiConfig, String> {
    store.ai_config().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_ai_config(
    store: State<'_, Store>,
    config: ssh_link_core::AiConfig,
) -> Result<(), String> {
    store.save_ai_config(&config).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_settings(
    store: State<'_, Store>,
    settings: SettingsView,
) -> Result<SettingsView, String> {
    let log_enabled = settings.log_enabled;
    let log_level = settings.log_level.clone();
    let saved = store.save_settings(settings).map_err(|e| e.to_string())?;
    // 日志开关/等级即时生效
    ssh_link_core::adb::set_log_config(log_enabled, &log_level);
    Ok(saved)
}

#[tauri::command]
pub async fn test_connection(host: HostConfig) -> Result<String, String> {
    ssh_link_core::ssh::test_connection(&host).await
}

/// Remove stored host keys for `host:port` from `known_hosts` after the user
/// confirmed that the server key change is legitimate.
#[tauri::command]
pub fn clear_known_host(host: String, port: u16) -> Result<usize, String> {
    ssh_link_core::ssh::clear_known_host(&host, port)
}

// --- saved hosts -----------------------------------------------------------

#[tauri::command]
pub fn list_hosts(store: State<'_, Store>) -> Result<Vec<HostConfig>, String> {
    store.load_hosts().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_host(store: State<'_, Store>, host: HostConfig) -> Result<HostConfig, String> {
    store.upsert(host).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_host(store: State<'_, Store>, id: String) -> Result<bool, String> {
    store.delete(&id).map_err(|e| e.to_string())
}

/// Import hosts from a JSON export. Existing hosts are kept: an imported host
/// replaces a saved one only when both have the same id.
#[tauri::command]
pub fn import_hosts(store: State<'_, Store>, json: String) -> Result<usize, String> {
    let hosts: Vec<HostConfig> = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    store.merge_hosts(hosts).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn export_hosts(store: State<'_, Store>) -> Result<String, String> {
    let hosts = store.load_hosts().map_err(|e| e.to_string())?;
    serde_json::to_string_pretty(&hosts).map_err(|e| e.to_string())
}

// --- sessions --------------------------------------------------------------

#[tauri::command]
pub fn session_start(
    manager: State<'_, SessionManager>,
    store: State<'_, Store>,
    host_id: String,
    cols: Option<u32>,
    rows: Option<u32>,
) -> Result<SessionInfo, String> {
    let host = store
        .get(&host_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "host not found".to_string())?;
    let (info, task) = manager.spawn(host, cols.unwrap_or(80), rows.unwrap_or(24));
    tauri::async_runtime::spawn(task.run());
    Ok(info)
}

/// Start a session from ad-hoc connection-bar fields (no saved host required).
#[tauri::command]
pub fn session_start_raw(
    manager: State<'_, SessionManager>,
    host: HostConfig,
    cols: Option<u32>,
    rows: Option<u32>,
) -> Result<SessionInfo, String> {
    let mut host = host;
    if host.id.trim().is_empty() {
        host.id = uuid::Uuid::new_v4().to_string();
    }
    let (info, task) = manager.spawn(host, cols.unwrap_or(80), rows.unwrap_or(24));
    tauri::async_runtime::spawn(task.run());
    Ok(info)
}

#[tauri::command]
pub fn session_write(manager: State<'_, SessionManager>, id: String, data: Vec<u8>) -> bool {
    manager.write(&id, data)
}

#[tauri::command]
pub fn session_resize(
    manager: State<'_, SessionManager>,
    id: String,
    cols: u32,
    rows: u32,
) -> bool {
    manager.resize(&id, cols, rows)
}

#[tauri::command]
pub async fn session_close(
    manager: State<'_, SessionManager>,
    tunnels: State<'_, ssh_link_core::TunnelManager>,
    id: String,
) -> Result<(), String> {
    // Tear down the session's tunnels so their ports are released.
    tunnels.stop_session(&id).await;
    manager.close(&id);
    Ok(())
}

#[tauri::command]
pub fn list_sessions(manager: State<'_, SessionManager>) -> Vec<SessionInfo> {
    manager.list()
}

#[tauri::command]
pub fn session_host(manager: State<'_, SessionManager>, id: String) -> Option<HostConfig> {
    manager.host_of(&id)
}

// --- SFTP + metrics --------------------------------------------------------

#[tauri::command]
pub async fn sftp_list(
    manager: State<'_, SessionManager>,
    id: String,
    path: String,
) -> Result<Vec<FileEntry>, String> {
    manager.sftp_list(&id, &path).await
}

#[tauri::command]
pub async fn sftp_read(
    manager: State<'_, SessionManager>,
    id: String,
    path: String,
) -> Result<String, String> {
    let data = manager.sftp_read(&id, &path).await?;
    Ok(BASE64.encode(&data))
}

#[tauri::command]
pub async fn sftp_write(
    manager: State<'_, SessionManager>,
    id: String,
    path: String,
    data: String,
) -> Result<(), String> {
    let bytes = BASE64.decode(&data).map_err(|e| e.to_string())?;
    manager.sftp_write(&id, &path, bytes).await
}

#[tauri::command]
pub async fn sftp_download(
    manager: State<'_, SessionManager>,
    id: String,
    path: String,
    local_path: String,
) -> Result<(), String> {
    manager.sftp_download(&id, &path, &local_path).await
}

/// Start a chunked upload. Large files are sent in pieces so neither the
/// webview IPC nor the backend ever holds the whole file in memory.
#[tauri::command]
pub async fn sftp_upload_begin(
    manager: State<'_, SessionManager>,
    id: String,
    path: String,
) -> Result<String, String> {
    manager.upload_begin(&id, &path).await
}

#[tauri::command]
pub async fn sftp_upload_chunk(
    manager: State<'_, SessionManager>,
    upload_id: String,
    data: String,
) -> Result<(), String> {
    let bytes = BASE64.decode(&data).map_err(|e| e.to_string())?;
    manager.upload_chunk(&upload_id, bytes).await
}

#[tauri::command]
pub async fn sftp_upload_finish(
    manager: State<'_, SessionManager>,
    upload_id: String,
) -> Result<(), String> {
    manager.upload_finish(&upload_id).await
}

#[tauri::command]
pub async fn sftp_upload_abort(
    manager: State<'_, SessionManager>,
    upload_id: String,
) -> Result<(), String> {
    manager.upload_abort(&upload_id).await;
    Ok(())
}

#[tauri::command]
pub async fn sftp_delete(
    manager: State<'_, SessionManager>,
    id: String,
    path: String,
    is_dir: bool,
) -> Result<(), String> {
    manager.sftp_delete(&id, &path, is_dir).await
}

#[tauri::command]
pub async fn sftp_rename(
    manager: State<'_, SessionManager>,
    id: String,
    from: String,
    to: String,
) -> Result<(), String> {
    manager.sftp_rename(&id, &from, &to).await
}

#[tauri::command]
pub async fn sftp_mkdir(
    manager: State<'_, SessionManager>,
    id: String,
    path: String,
) -> Result<(), String> {
    manager.sftp_mkdir(&id, &path).await
}

#[tauri::command]
pub async fn session_metrics(
    manager: State<'_, SessionManager>,
    id: String,
) -> Result<Metrics, String> {
    manager.metrics(&id).await
}

#[tauri::command]
pub fn list_serial_ports() -> Result<Vec<String>, String> {
    let mut ports = serialport::available_ports().map_err(|e| e.to_string())?;
    ports.sort_by(|a, b| a.port_name.cmp(&b.port_name));
    Ok(ports.into_iter().map(|p| p.port_name).collect())
}

/// Save a recorded asciicast (.cast) file into `<data_dir>/session/`.
///
/// File name: `<name>-<uuid>.cast`; returns the absolute path.
#[tauri::command]
pub fn save_recording(
    store: State<'_, Store>,
    content: String,
    name: String,
) -> Result<String, String> {
    let data_dir = store
        .data_dir()
        .ok_or_else(|| "请先在设置中选择数据保存位置".to_string())?;
    let dir = std::path::Path::new(&data_dir).join("session");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建目录失败：{e}"))?;

    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let safe = if safe.trim().is_empty() {
        "session".to_string()
    } else {
        safe
    };
    let file = format!("{}-{}.cast", safe, uuid::Uuid::new_v4());
    let path = dir.join(file);
    // A recording is a transcript of everything the terminal showed.
    std::fs::write(&path, content).map_err(|e| format!("写入失败：{e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(path.to_string_lossy().into_owned())
}

/// One recording entry shown in the playback picker.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingInfo {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub modified: u64,
}

/// List recorded sessions from `<data_dir>/session/`, newest first.
#[tauri::command]
pub fn list_recordings(store: State<'_, Store>) -> Result<Vec<RecordingInfo>, String> {
    let Some(data_dir) = store.data_dir() else {
        return Ok(Vec::new());
    };
    let dir = std::path::Path::new(&data_dir).join("session");
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("cast") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        out.push(RecordingInfo {
            name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: path.to_string_lossy().into_owned(),
            size: meta.len(),
            modified,
        });
    }
    out.sort_by_key(|r| std::cmp::Reverse(r.modified));
    Ok(out)
}

/// Read one `.cast` file for playback.
#[tauri::command]
pub fn read_recording(store: State<'_, Store>, path: String) -> Result<String, String> {
    let path = recording_path(&store, &path)?;
    std::fs::read_to_string(&path).map_err(|e| format!("读取录屏失败：{e}"))
}

/// Resolve a recording path supplied by the webview: only `.cast` files
/// directly inside `<data_dir>/session` are accepted, so the recording
/// commands can never read or delete other files on this machine.
fn recording_path(store: &Store, requested: &str) -> Result<std::path::PathBuf, String> {
    let data_dir = store
        .data_dir()
        .ok_or_else(|| "请先在设置中选择数据保存位置".to_string())?;
    ssh_link_core::safe_recording_path(&data_dir, requested)
}

/// Delete one recording file.
#[tauri::command]
pub fn delete_recording(store: State<'_, Store>, path: String) -> Result<(), String> {
    let path = recording_path(&store, &path)?;
    std::fs::remove_file(&path).map_err(|e| format!("删除录屏失败：{e}"))
}

/// Write text straight to the OS clipboard from the Rust side.
#[tauri::command]
pub fn clipboard_write(app: tauri::AppHandle, text: String) -> Result<(), String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    app.clipboard()
        .write_text(text)
        .map_err(|e| format!("写入剪贴板失败：{e}"))
}

/// Read text from the OS clipboard from the Rust side.
#[tauri::command]
pub fn clipboard_read(app: tauri::AppHandle) -> Result<String, String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    app.clipboard()
        .read_text()
        .map_err(|e| format!("读取剪贴板失败：{e}"))
}

// --- MCP / AI authorization ------------------------------------------------

/// Snapshot of the MCP server state exposed to the UI.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpStatus {
    pub running: bool,
    pub port: u16,
    pub enabled: bool,
    pub authorized_until: i64,
    /// A token has been issued and is still valid.
    pub has_token: bool,
}

/// Issued token: the plaintext is returned once and never stored again.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpTokenIssued {
    #[serde(flatten)]
    pub status: McpStatus,
    pub token: String,
}

fn mcp_snapshot(store: &Store, server: &crate::mcp::McpServer) -> McpStatus {
    let view = store.settings_view();
    McpStatus {
        running: server.is_running(),
        port: server.port(),
        enabled: view.mcp_enabled,
        authorized_until: view.mcp_authorized_until,
        has_token: !view.mcp_token_hash.is_empty() && view.mcp_authorized_until > now_ms(),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

/// Current MCP server state.
#[tauri::command]
pub fn mcp_status(store: State<'_, Store>, server: State<'_, crate::mcp::McpServer>) -> McpStatus {
    mcp_snapshot(&store, &server)
}

/// Issue a new access token valid for the chosen duration. The plaintext is
/// returned to the caller exactly once; only its hash is persisted.
#[tauri::command]
pub async fn mcp_authorize(
    app: tauri::AppHandle,
    store: State<'_, Store>,
    server: State<'_, crate::mcp::McpServer>,
    minutes: i64,
    port: Option<u16>,
) -> Result<McpTokenIssued, String> {
    let token = ssh_link_core::crypto::generate_token()?;
    let mut view = store.settings_view();
    let minutes = minutes.clamp(1, 24 * 60);
    if let Some(p) = port {
        view.mcp_port = p;
    }
    view.mcp_authorized_until = now_ms() + minutes * 60_000;
    view.mcp_token_hash = ssh_link_core::crypto::token_hash(&token);
    let port = view.mcp_port;
    let enabled = view.mcp_enabled;
    // Already switched on → bind the (possibly new) port right away, before
    // anything is saved, so a port that cannot be used changes nothing.
    if enabled {
        server.start(app, port).await?;
    }
    store.save_settings(view).map_err(|e| e.to_string())?;
    Ok(McpTokenIssued {
        status: mcp_snapshot(&store, &server),
        token,
    })
}

/// Switch the MCP service on or off (independent of the access token).
#[tauri::command]
pub async fn mcp_start(
    app: tauri::AppHandle,
    store: State<'_, Store>,
    server: State<'_, crate::mcp::McpServer>,
    enabled: Option<bool>,
) -> Result<McpStatus, String> {
    let mut view = store.settings_view();
    let turn_on = enabled.unwrap_or(true);
    // Bind first: an unusable port is reported and leaves the switch off.
    if turn_on {
        server.start(app, view.mcp_port).await?;
    } else {
        server.stop();
    }
    view.mcp_enabled = turn_on;
    store.save_settings(view).map_err(|e| e.to_string())?;
    Ok(mcp_snapshot(&store, &server))
}

/// Deliver the user's decision on a command an AI client wants to run
/// (see the `mcp:confirm` event). Unknown or expired requests return false.
#[tauri::command]
pub fn mcp_answer(server: State<'_, crate::mcp::McpServer>, id: String, approved: bool) -> bool {
    server.confirmations.answer(&id, approved)
}

/// Switch the service off. The access token is left alone.
#[tauri::command]
pub fn mcp_stop(
    store: State<'_, Store>,
    server: State<'_, crate::mcp::McpServer>,
) -> Result<McpStatus, String> {
    server.stop();
    let mut view = store.settings_view();
    view.mcp_enabled = false;
    store.save_settings(view).map_err(|e| e.to_string())?;
    Ok(mcp_snapshot(&store, &server))
}

// --- ADB -------------------------------------------------------------------

/// 重启 ADB 设备：mode 为空 / recovery / bootloader。
#[tauri::command]
pub fn adb_reboot(serial: String, mode: Option<String>) -> Result<(), String> {
    ssh_link_core::adb::reboot_device(&serial, mode.as_deref().unwrap_or(""))
}

/// Devices currently reported by the local adb server.
#[tauri::command]
pub fn list_adb_devices() -> Vec<ssh_link_core::AdbDevice> {
    ssh_link_core::adb::list_devices()
}

/// Revoke the access token immediately (the service switch is left as is).
#[tauri::command]
pub fn mcp_revoke(
    store: State<'_, Store>,
    server: State<'_, crate::mcp::McpServer>,
) -> Result<McpStatus, String> {
    let mut view = store.settings_view();
    view.mcp_authorized_until = 0;
    view.mcp_token_hash = String::new();
    store.save_settings(view).map_err(|e| e.to_string())?;
    Ok(mcp_snapshot(&store, &server))
}

// --- SSH 隧道 (port forwarding) --------------------------------------------

/// Running tunnels, optionally limited to one session.
#[tauri::command]
pub async fn tunnel_list(
    tunnels: State<'_, ssh_link_core::TunnelManager>,
    session_id: Option<String>,
) -> Result<Vec<ssh_link_core::TunnelInfo>, String> {
    Ok(tunnels.list(session_id.as_deref()).await)
}

/// Start a tunnel over an authenticated SSH session.
#[tauri::command]
pub async fn tunnel_start(
    manager: State<'_, SessionManager>,
    tunnels: State<'_, ssh_link_core::TunnelManager>,
    session_id: String,
    spec: ssh_link_core::TunnelSpec,
) -> Result<ssh_link_core::TunnelInfo, String> {
    let handle = manager
        .ssh_handle(&session_id)
        .ok_or_else(|| "会话尚未就绪，请等待连接完成".to_string())?;
    tunnels.start(&session_id, handle, spec).await
}

/// Stop one tunnel.
#[tauri::command]
pub async fn tunnel_stop(
    tunnels: State<'_, ssh_link_core::TunnelManager>,
    id: String,
) -> Result<bool, String> {
    Ok(tunnels.stop(&id).await)
}

// --- PuTTY 式快速连接（外部唤起） -------------------------------------------

/// Pending connection request from a `ssh://` URL or the command line.
///
/// Opening a session this way never touches the hosts file, so nothing about the
/// jump target is stored locally.
#[tauri::command]
pub fn quick_request(
    app: tauri::AppHandle,
    state: State<'_, crate::quick::QuickState>,
) -> Option<crate::quick::QuickConnect> {
    // 1) A URL that arrived before the UI subscribed to events.
    if let Some(req) = state.take() {
        return Some(req);
    }
    // 2) The URL that launched the app (the web page click case). This is the
    //    official way to detect a cold start from a deep link.
    {
        use tauri_plugin_deep_link::DeepLinkExt;
        if let Ok(Some(urls)) = app.deep_link().get_current() {
            for url in urls {
                if let Some(req) = crate::quick::parse_url(url.as_str()) {
                    return Some(req);
                }
            }
        }
    }
    // 3) Plain command-line arguments (PuTTY-style flags or a bare URL).
    let args: Vec<String> = std::env::args().skip(1).collect();
    crate::quick::parse_args(&args)
}

/// Open an ephemeral session from a quick-connect request.
#[tauri::command]
pub fn quick_connect(
    manager: State<'_, SessionManager>,
    req: crate::quick::QuickConnect,
) -> Result<SessionInfo, String> {
    let host = req.to_host_config();
    let (info, task) = manager.spawn(host, 120, 30);
    tauri::async_runtime::spawn(task.run());
    Ok(info)
}

// --- 外部链接 --------------------------------------------------------------

/// Open a URL in the user's default browser.
///
/// Only http(s) links are accepted, so this cannot be used to launch arbitrary
/// local commands through the OS URL handler.
#[tauri::command]
pub fn open_external_url(url: String) -> Result<(), String> {
    let url = url.trim().to_string();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("只允许打开 http/https 链接".to_string());
    }
    spawn_opener(&url).map_err(|e| format!("打开浏览器失败：{e}"))
}

#[cfg(target_os = "windows")]
fn spawn_opener(url: &str) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    // CREATE_NO_WINDOW: the launcher must not flash a console window.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // Not `cmd /C start`: that would hand `&`, `^` … inside the URL to a
    // command interpreter. The shell API takes the URL as one argument.
    std::process::Command::new("rundll32")
        .arg("url.dll,FileProtocolHandler")
        .arg(url)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn spawn_opener(url: &str) -> std::io::Result<()> {
    std::process::Command::new("open").arg(url).spawn()?;
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn spawn_opener(url: &str) -> std::io::Result<()> {
    std::process::Command::new("xdg-open").arg(url).spawn()?;
    Ok(())
}

// --- 命令行工具 ------------------------------------------------------------

/// Absolute path of the executable that should be launched by the CLI shim.
///
/// For an AppImage the real binary lives in a temporary squashfs mount, so the
/// shim must point at the AppImage itself (exposed as `$APPIMAGE`).
fn launcher_path() -> Result<std::path::PathBuf, String> {
    if let Ok(appimage) = std::env::var("APPIMAGE") {
        if !appimage.trim().is_empty() {
            return Ok(std::path::PathBuf::from(appimage));
        }
    }
    std::env::current_exe().map_err(|e| format!("无法定位程序路径：{e}"))
}

/// 安装 `ssh-link` 命令行：
///
/// * Linux / macOS —— 在 `~/.local/bin` 写一个 shim 脚本；
/// * Windows —— 在 `%LOCALAPPDATA%\Microsoft\WindowsApps` 写一个 `.cmd`（该目录
///   默认在用户 PATH 中）。
///
/// 返回值是安装后的命令名称/路径，供界面提示。
#[cfg(unix)]
#[tauri::command]
pub fn cli_install() -> Result<String, String> {
    use std::os::unix::fs::PermissionsExt;

    let exe = launcher_path()?;
    let home = std::env::var("HOME").map_err(|_| "找不到 HOME 目录".to_string())?;
    let bin = std::path::Path::new(&home).join(".local").join("bin");
    std::fs::create_dir_all(&bin).map_err(|e| format!("创建目录失败：{e}"))?;

    let target = bin.join("ssh-link");
    // The install path is the user's; quote it the way a shell expects.
    let quoted = exe.display().to_string().replace('\'', "'\\''");
    let script = format!("#!/bin/sh\nexec '{quoted}' \"$@\"\n");
    std::fs::write(&target, script).map_err(|e| format!("写入脚本失败：{e}"))?;
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("设置权限失败：{e}"))?;

    Ok(target.display().to_string())
}

#[cfg(windows)]
#[tauri::command]
pub fn cli_install() -> Result<String, String> {
    let exe = launcher_path()?;
    let base = std::env::var("LOCALAPPDATA").map_err(|_| "找不到 LOCALAPPDATA".to_string())?;
    // This folder is on the user PATH by default on Windows 10/11.
    let dir = std::path::Path::new(&base)
        .join("Microsoft")
        .join("WindowsApps");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建目录失败：{e}"))?;

    let target = dir.join("ssh-link.cmd");
    let script = format!("@echo off\r\n\"{}\" %*\r\n", exe.display());
    std::fs::write(&target, script).map_err(|e| format!("写入脚本失败：{e}"))?;

    Ok(target.display().to_string())
}
