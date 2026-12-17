//! Serial-port sessions (no encryption — raw terminal over a local port).

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serialport::{DataBits, Parity, StopBits};
use tokio::sync::mpsc;

use crate::models::{HostConfig, SessionStatus};
use crate::session::SessionEvent;

pub async fn run_serial_session(
    host: HostConfig,
    mut stdin_rx: mpsc::Receiver<Vec<u8>>,
    session_id: String,
    events: mpsc::UnboundedSender<SessionEvent>,
) {
    let baud = host.baud_rate.max(1);
    let open = serialport::new(&host.serial_port, baud)
        .data_bits(data_bits(host.data_bits))
        .parity(parity(&host.parity))
        .stop_bits(stop_bits(host.stop_bits))
        .timeout(Duration::from_millis(150))
        .open();

    let port = match open {
        Ok(p) => p,
        Err(e) => {
            let _ = events.send(SessionEvent::Status {
                id: session_id.clone(),
                status: SessionStatus::Error,
                message: format!("打开串口失败: {e}"),
            });
            return;
        }
    };

    let mut reader = match port.try_clone() {
        Ok(r) => r,
        Err(e) => {
            let _ = events.send(SessionEvent::Status {
                id: session_id.clone(),
                status: SessionStatus::Error,
                message: format!("复制串口句柄失败: {e}"),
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

    // Blocking reader thread.
    let read_events = events.clone();
    let read_id = session_id.clone();
    let read_stop = stop.clone();
    let reader_thread = std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while !read_stop.load(Ordering::Relaxed) {
            match reader.read(&mut buf) {
                Ok(0) => {}
                Ok(n) => {
                    let _ = read_events.send(SessionEvent::Data {
                        id: read_id.clone(),
                        data: buf[..n].to_vec(),
                    });
                }
                Err(ref e)
                    if e.kind() == std::io::ErrorKind::TimedOut
                        || e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => break,
            }
        }
    });

    // Writer loop driven by stdin.
    let mut writer = port;
    while let Some(bytes) = stdin_rx.recv().await {
        if writer.write_all(&bytes).is_err() {
            break;
        }
        let _ = writer.flush();
    }

    stop.store(true, Ordering::Relaxed);
    let _ = reader_thread.join();
}

fn data_bits(bits: u8) -> DataBits {
    match bits {
        5 => DataBits::Five,
        6 => DataBits::Six,
        7 => DataBits::Seven,
        _ => DataBits::Eight,
    }
}

fn parity(p: &str) -> Parity {
    match p {
        "odd" => Parity::Odd,
        "even" => Parity::Even,
        _ => Parity::None,
    }
}

fn stop_bits(bits: u8) -> StopBits {
    match bits {
        2 => StopBits::Two,
        _ => StopBits::One,
    }
}

/// 枚举本机可用串口（排序后返回，供 UI 使用）。
pub fn list_ports() -> Vec<String> {
    let mut ports: Vec<String> = serialport::available_ports()
        .map(|list| list.into_iter().map(|p| p.port_name).collect())
        .unwrap_or_default();
    ports.sort();
    ports
}
