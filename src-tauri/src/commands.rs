//! Tauri command layer: bridges the frontend to the core library.

use ssh_link_core::{HostConfig, SessionInfo, SessionManager, Store};
use tauri::State;

#[tauri::command]
pub fn list_hosts(store: State<'_, Store>) -> Result<Vec<HostConfig>, String> {
    store.load().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_host(store: State<'_, Store>, host: HostConfig) -> Result<HostConfig, String> {
    store.upsert(host).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_host(store: State<'_, Store>, id: String) -> Result<bool, String> {
    store.delete(&id).map_err(|e| e.to_string())
}

/// Replace the entire host list with the parsed contents of `json`.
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
    let hosts = store.load().map_err(|e| e.to_string())?;
    serde_json::to_string_pretty(&hosts).map_err(|e| e.to_string())
}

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
