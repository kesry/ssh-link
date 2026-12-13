//! USB hot-plug detection.
//!
//! The app must react when a serial adapter or an Android device is plugged in.
//! Polling `/sys/bus/usb/devices` (Linux) plus the in-process serial-port list
//! and the adb server socket is cheap, spawns no processes and therefore never
//! flashes a console window — unlike running `adb devices` on a timer.

use std::time::Duration;

use tokio::sync::mpsc;

/// Names of the currently available serial ports (in-process query).
fn serial_names() -> Vec<String> {
    serialport::available_ports()
        .map(|ports| ports.into_iter().map(|p| p.port_name).collect())
        .unwrap_or_default()
}

/// USB vendor/product ids currently attached (Linux sysfs).
#[cfg(target_os = "linux")]
fn linux_usb_ids() -> Vec<String> {
    let Ok(dir) = std::fs::read_dir("/sys/bus/usb/devices") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in dir.flatten() {
        let path = entry.path();
        let vendor = std::fs::read_to_string(path.join("idVendor")).ok();
        let product = std::fs::read_to_string(path.join("idProduct")).ok();
        if let (Some(v), Some(p)) = (vendor, product) {
            out.push(format!("usb:{}:{}", v.trim(), p.trim()));
        }
    }
    out
}

/// Stable fingerprint of everything that matters for device discovery.
fn fingerprint() -> String {
    let mut parts: Vec<String> = Vec::new();

    #[cfg(target_os = "linux")]
    {
        parts.extend(linux_usb_ids());
    }

    parts.extend(serial_names().into_iter().map(|n| format!("serial:{n}")));
    // Side-effect free: never starts the adb server.
    parts.extend(
        crate::adb::list_devices_quiet()
            .into_iter()
            .map(|d| format!("adb:{}:{}", d.serial, d.state)),
    );

    parts.sort();
    parts.join("|")
}

/// Watch for USB / device changes.
///
/// Emits `()` (debounced) whenever the attached-device fingerprint changes, so
/// the UI can rescan serial ports and ADB devices right away.
pub fn watch_usb() -> mpsc::UnboundedReceiver<()> {
    let (tx, rx) = mpsc::unbounded_channel();
    std::thread::spawn(move || {
        let mut last = fingerprint();
        loop {
            std::thread::sleep(Duration::from_millis(1500));
            let now = fingerprint();
            if now == last {
                continue;
            }
            // Debounce: give the device a moment to finish enumerating.
            std::thread::sleep(Duration::from_millis(700));
            last = fingerprint();
            if tx.send(()).is_err() {
                break;
            }
        }
    });
    rx
}
