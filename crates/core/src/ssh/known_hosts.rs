//! Server host-key verification against an OpenSSH `known_hosts` file.
//!
//! * First time a host is seen: trust on first use (TOFU) — append the key to
//!   `~/.ssh/known_hosts` and allow the connection.
//! * Later connections: the presented key must match a recorded key for that
//!   `host` / `[host]:port`, otherwise the connection is rejected with both
//!   fingerprints so the user can tell whether the server was reinstalled or
//!   the connection is being intercepted.
//!
//! The file uses the standard OpenSSH format, so entries can be inspected or
//! removed with the usual tools (`ssh-keygen -F host`, `ssh-keygen -R host`).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use russh::keys::known_hosts::{known_host_keys_path, learn_known_hosts_path};
use russh::keys::{HashAlg, PublicKey};

/// Serialise check-and-learn so two simultaneous first connections cannot
/// append duplicate or conflicting entries.
static KNOWN_HOSTS_LOCK: Mutex<()> = Mutex::new(());

/// Result of checking a server key against `known_hosts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostKeyStatus {
    /// The presented key matches an existing entry.
    Known,
    /// The host was unknown and the key was just added (TOFU).
    Learned { fingerprint: String },
}

/// Default path: `~/.ssh/known_hosts` (OpenSSH compatible, including Windows
/// `%USERPROFILE%`).
pub fn default_known_hosts_path() -> Result<PathBuf, String> {
    let home = home_dir().ok_or_else(|| "无法定位用户主目录，不能校验主机密钥".to_string())?;
    Ok(home.join(".ssh").join("known_hosts"))
}

fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

/// Check `key` for `host:port` against `path`.
///
/// Unknown hosts are learned; changed keys are rejected. Any failure to read
/// or write the file is reported instead of silently accepting the key.
pub fn verify_host_key(
    host: &str,
    port: u16,
    key: &PublicKey,
    path: &Path,
) -> Result<HostKeyStatus, String> {
    let _guard = KNOWN_HOSTS_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();

    let recorded = known_host_keys_path(host, port, path)
        .map_err(|e| format!("读取 known_hosts 失败（{}）：{e}", path.display()))?;

    if recorded.is_empty() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建 known_hosts 目录失败（{}）：{e}", parent.display()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
            }
        }
        learn_known_hosts_path(host, port, key, path)
            .map_err(|e| format!("写入 known_hosts 失败（{}）：{e}", path.display()))?;
        return Ok(HostKeyStatus::Learned { fingerprint });
    }

    if recorded
        .iter()
        .any(|(_, stored)| stored.key_data() == key.key_data())
    {
        return Ok(HostKeyStatus::Known);
    }

    let stored: Vec<String> = recorded
        .iter()
        .map(|(_, stored)| stored.fingerprint(HashAlg::Sha256).to_string())
        .collect();
    let host_port = if port == 22 {
        host.to_string()
    } else {
        format!("[{host}]:{port}")
    };
    Err(format!(
        "主机密钥校验失败：{host_port} 的密钥与 known_hosts 记录不一致，已拒绝连接。\n\
         服务器指纹：{fingerprint}\n\
         已记录指纹：{}\n\
         若确认服务器已重装或更换密钥，请先从 {} 中删除对应条目再重试。",
        stored.join("、"),
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh::keys::parse_public_key_base64;

    fn key(b64: &str) -> PublicKey {
        parse_public_key_base64(b64).unwrap()
    }

    fn temp_path() -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("ssh-link-kh-{}", uuid::Uuid::new_v4()));
        let path = dir.join("known_hosts");
        (dir, path)
    }

    const KEY_A: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIJdD7y3aLq454yWBdwLWbieU1ebz9/cu7/QEXn9OIeZJ";
    const KEY_B: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIA6rWI3G2sz07DnfFlrouTcysQlj2P+jpNSOEWD9OJ3X";

    #[test]
    fn first_connection_is_learned_and_pinned() {
        let (dir, path) = temp_path();
        let k = key(KEY_A);
        let first = verify_host_key("example.com", 2222, &k, &path).unwrap();
        assert!(matches!(first, HostKeyStatus::Learned { .. }));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[example.com]:2222 "));
        assert_eq!(
            verify_host_key("example.com", 2222, &k, &path).unwrap(),
            HostKeyStatus::Known
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn changed_key_is_rejected_with_both_fingerprints() {
        let (dir, path) = temp_path();
        verify_host_key("example.com", 22, &key(KEY_A), &path).unwrap();
        let err = verify_host_key("example.com", 22, &key(KEY_B), &path).unwrap_err();
        assert!(err.contains("主机密钥校验失败"), "{err}");
        assert!(err.contains(&key(KEY_A).fingerprint(HashAlg::Sha256).to_string()));
        assert!(err.contains(&key(KEY_B).fingerprint(HashAlg::Sha256).to_string()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn port_is_part_of_the_host_identity() {
        let (dir, path) = temp_path();
        let k = key(KEY_A);
        verify_host_key("example.com", 22, &k, &path).unwrap();
        // Same hostname on another port is a different known_hosts entry.
        let status = verify_host_key("example.com", 2200, &k, &path).unwrap();
        assert!(matches!(status, HostKeyStatus::Learned { .. }));
        let _ = std::fs::remove_dir_all(dir);
    }
}
