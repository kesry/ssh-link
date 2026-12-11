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

#[tauri::command]
pub fn save_settings(
    store: State<'_, Store>,
    settings: SettingsView,
) -> Result<SettingsView, String> {
    store.save_settings(settings).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn test_connection(host: HostConfig) -> Result<String, String> {
    ssh_link_core::ssh::test_connection(&host).await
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

#[tauri::command]
pub fn import_hosts(store: State<'_, Store>, json: String) -> Result<usize, String> {
    let mut hosts: Vec<HostConfig> = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    Store::normalize(&mut hosts);
    let count = hosts.len();
    store.replace_all(hosts).map_err(|e| e.to_string())?;
    Ok(count)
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
pub fn session_close(manager: State<'_, SessionManager>, id: String) {
    manager.close(&id);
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

/// Save a recorded asciicast (.cast) file via a native save dialog.
#[tauri::command]
pub async fn save_recording(app: tauri::AppHandle, content: String) -> Result<String, String> {
    use tauri_plugin_dialog::DialogExt;
    let picked = app
        .dialog()
        .file()
        .set_file_name("ssh-link_session.cast")
        .add_filter("asciicast", &["cast"])
        .blocking_save_file();
    let Some(picked) = picked else {
        return Err("cancelled".into());
    };
    // A URL (e.g. some remote-mounted save locations) can't be written directly.
    let Some(path) = picked.as_path() else {
        return Err("无效的保存路径".into());
    };
    std::fs::write(path, content).map_err(|e| format!("写入失败：{e}"))?;
    Ok(path.to_string_lossy().into_owned())
}
