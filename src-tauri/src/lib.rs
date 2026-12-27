//! ssh-link desktop shell (Tauri 2).

mod commands;
mod mcp;
mod quick;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use ssh_link_core::{SessionEvent, SessionManager, Store};
use tauri::{Emitter, Manager};
use tokio::sync::mpsc;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_deep_link::init())
        .setup(|app| {
            let config_dir = app.path().app_config_dir()?;
            std::fs::create_dir_all(&config_dir)?;

            let store = Store::new(config_dir);

            // One-time migration of hosts saved by the older plaintext release.
            for legacy in [app.path().app_data_dir(), app.path().app_config_dir()]
                .into_iter()
                .flatten()
            {
                let path = legacy.join("hosts.json");
                let _ = store.migrate_legacy_json(&path);
                // Earlier releases left the plaintext original behind as
                // `hosts.json.migrated`; drop it once the encrypted copy is good.
                store.remove_migrated_plaintext_leftovers(&legacy);
            }

            // Also try the configured data folder (imports plaintext hosts.json
            // or a decryptable hosts.enc left there by an older release).
            if let Some(dir) = store.data_dir() {
                let _ = store.import_previous_dir(std::path::Path::new(&dir));
            }

            let (events_tx, mut events_rx) = mpsc::unbounded_channel::<SessionEvent>();
            let manager = SessionManager::new(events_tx);

            // 诊断日志：目录 + 开关/等级（设置里可改，保存时即时生效）。
            {
                let view = store.settings_view();
                ssh_link_core::adb::set_log_config(view.log_enabled, &view.log_level);
            }
            // ADB 诊断日志写到数据目录（adb.log），便于排查连接问题。
            if let Some(dir) = store.data_dir() {
                ssh_link_core::adb::set_log_dir(dir);
            } else {
                ssh_link_core::adb::set_log_dir(app.path().app_config_dir().unwrap_or_default());
            }

            app.manage(store);
            app.manage(manager);
            app.manage(mcp::McpServer::default());
            app.manage(ssh_link_core::TunnelManager::default());
            app.manage(quick::QuickState::default());

            // Bridge core session events to the webview.
            let handle = app.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                while let Some(event) = events_rx.recv().await {
                    match event {
                        SessionEvent::Data { id, data } => {
                            let b64 = BASE64.encode(&data);
                            let _ =
                                handle.emit("session:data", serde_json::json!({ "id": id, "data": b64 }));
                        }
                        SessionEvent::Exit { id, code } => {
                            let _ = handle.emit("session:exit", serde_json::json!({ "id": id, "code": code }));
                        }
                        SessionEvent::Status { id, status, message } => {
                            let _ = handle.emit(
                                "session:status",
                                serde_json::json!({ "id": id, "status": status.as_str(), "message": message }),
                            );
                        }
                        SessionEvent::Cwd { id, cwd } => {
                            let _ = handle.emit("session:cwd", serde_json::json!({ "id": id, "cwd": cwd }));
                        }
                        SessionEvent::Notice { text } => {
                            let _ = handle.emit("session:notice", serde_json::json!({ "text": text }));
                        }
                    }
                }
            });

            // Restore the MCP service switch from the previous session.
            if app.state::<Store>().settings_view().mcp_enabled {
                let port = app.state::<Store>().settings_view().mcp_port;
                let handle = app.app_handle().clone();
                // Binding the port is asynchronous; do it off the setup thread.
                tauri::async_runtime::spawn(async move {
                    let server = handle.state::<mcp::McpServer>();
                    if let Err(e) = server.start(handle.clone(), port).await {
                        eprintln!("[mcp] autostart failed: {e}");
                    }
                });
            }

            // USB hot-plug bridge: fires when a serial adapter or Android device
            // is attached/removed so the UI can rescan immediately.
            let usb_handle = app.app_handle().clone();
            let mut usb_rx = ssh_link_core::usbwatch::watch_usb();
            tauri::async_runtime::spawn(async move {
                while usb_rx.recv().await.is_some() {
                    let _ = usb_handle.emit("usb:changed", ());
                }
            });

            // PuTTY-style external launch: a ssh:// or ssh-link:// URL opens an
            // ephemeral terminal (nothing is written to the hosts file).
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                let dl_handle = app.app_handle().clone();
                // Linux has no install-time registration, so claim the schemes
                // now; Windows/macOS are handled by the installer.
                #[cfg(target_os = "linux")]
                {
                    for scheme in ["ssh-link", "ssh"] {
                        let _ = app.deep_link().register(scheme);
                    }
                }

                app.deep_link().on_open_url(move |event| {
                    for url in event.urls() {
                        if let Some(req) = quick::parse_url(url.as_str()) {
                            let _ = dl_handle.emit("quick:connect", &req);
                            if let Some(state) = dl_handle.try_state::<quick::QuickState>() {
                                state.store(req);
                            }
                        }
                    }
                });
            }

            // ADB device bridge: the core watches the adb server socket and only
            // pushes when the device table changes (no polling, no console).
            let adb_handle = app.app_handle().clone();
            let mut adb_rx = ssh_link_core::adb::watch_devices();
            tauri::async_runtime::spawn(async move {
                while let Some(devices) = adb_rx.recv().await {
                    let _ = adb_handle.emit("adb:devices", &devices);
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
            commands::test_connection,
            commands::clear_known_host,
            commands::list_hosts,
            commands::save_host,
            commands::delete_host,
            commands::import_hosts,
            commands::export_hosts,
            commands::session_start,
            commands::session_start_raw,
            commands::session_write,
            commands::session_resize,
            commands::session_close,
            commands::list_sessions,
            commands::session_host,
            commands::sftp_list,
            commands::sftp_read,
            commands::sftp_write,
            commands::sftp_download,
            commands::sftp_upload_begin,
            commands::sftp_upload_chunk,
            commands::sftp_upload_finish,
            commands::sftp_upload_abort,
            commands::sftp_delete,
            commands::sftp_rename,
            commands::sftp_mkdir,
            commands::session_metrics,
            commands::list_serial_ports,
            commands::list_adb_devices,
            commands::adb_reboot,
            commands::app_version,
            commands::save_recording,
            commands::list_recordings,
            commands::read_recording,
            commands::delete_recording,
            commands::clipboard_write,
            commands::clipboard_read,
            commands::mcp_status,
            commands::mcp_start,
            commands::mcp_stop,
            commands::mcp_revoke,
            commands::tunnel_list,
            commands::tunnel_start,
            commands::tunnel_stop,
            commands::open_external_url,
            commands::cli_install,
            commands::quick_request,
            commands::quick_connect,
            commands::mcp_authorize,
            commands::password_state,
            commands::set_password,
            commands::unlock_hosts,
            commands::lock_hosts,
            commands::get_local_data,
            commands::save_local_data,
            commands::get_ai_config,
            commands::save_ai_config,
            commands::mcp_answer,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
