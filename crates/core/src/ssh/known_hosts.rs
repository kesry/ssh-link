//! Server host-key verification against an OpenSSH `known_hosts` file.
//!
//! * First time a host is seen: trust on first use (TOFU) — append the key to
//!   `~/.ssh/known_hosts` and allow the connection.
//! * Later connections: the presented key must match a recorded key for that
//!   `host` / `[host]:port`, otherwise the connection is rejected with both
//!   fingerprints so the user can tell whether the server was reinstalled or
//!   the connection is being intercepted.
//! * A key listed under `@revoked` for that host is always rejected.
//!
//! The file uses the standard OpenSSH format, so entries can be inspected or
//! removed with the usual tools (`ssh-keygen -F host`, `ssh-keygen -R host`).
//! Host patterns may contain `*` / `?` wildcards or be hashed (`|1|…`).
//! `@cert-authority` lines are ignored: this client does not validate host
//! certificates, so a CA entry never makes a connection succeed or fail here.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use base64::{engine::general_purpose::STANDARD, Engine};
use russh::keys::{parse_public_key_base64, HashAlg, PublicKey};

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

/// One `known_hosts` line that applies to the host being checked.
struct Entry {
    /// Listed under `@revoked`: this key must never be accepted.
    revoked: bool,
    key: PublicKey,
}

/// How a line names its hosts.
enum HostPattern {
    /// Plain name, optionally with `*` / `?` wildcards.
    Name(String),
    /// Hashed form `|1|salt|hash` (HMAC-SHA1 of the host name).
    Hashed { salt: Vec<u8>, hash: Vec<u8> },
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

/// `host` or `[host]:port`, the form OpenSSH writes for non-standard ports.
fn host_port(host: &str, port: u16) -> String {
    if port == 22 {
        host.to_string()
    } else {
        format!("[{host}]:{port}")
    }
}

/// OpenSSH `match_pattern`: `?` matches one character, `*` any run
/// (including none). Comparison is case-insensitive.
fn wildcard_match(text: &str, pattern: &str) -> bool {
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
    let (mut t, mut p) = (0usize, 0usize);
    // Position of the last `*` and of the text character it currently stands for.
    let (mut star, mut mark): (Option<usize>, usize) = (None, 0);
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            t += 1;
            p += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            p += 1;
            mark = t;
        } else if let Some(s) = star {
            p = s + 1;
            mark += 1;
            t = mark;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

fn parse_pattern(pattern: &str) -> HostPattern {
    if let Some(rest) = pattern.strip_prefix("|1|") {
        if let Some((salt, hash)) = rest.split_once('|') {
            if let (Ok(salt), Ok(hash)) = (STANDARD.decode(salt), STANDARD.decode(hash)) {
                return HostPattern::Hashed { salt, hash };
            }
        }
        // A malformed hash never matches anything.
        return HostPattern::Name(String::new());
    }
    HostPattern::Name(pattern.to_string())
}

fn pattern_matches(pattern: &HostPattern, host_port: &str) -> bool {
    match pattern {
        HostPattern::Name(name) => !name.is_empty() && wildcard_match(host_port, name),
        HostPattern::Hashed { salt, hash } => {
            use ring::hmac::{verify, Key, HMAC_SHA1_FOR_LEGACY_USE_ONLY};
            let key = Key::new(HMAC_SHA1_FOR_LEGACY_USE_ONLY, salt);
            verify(&key, host_port.as_bytes(), hash).is_ok()
        }
    }
}

/// Every `known_hosts` line that names `host:port` and carries a key this
/// client can read. Unreadable or unrelated lines are skipped, as OpenSSH does.
fn matching_entries(host: &str, port: u16, path: &Path) -> Result<Vec<Entry>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("读取 known_hosts 失败（{}）：{e}", path.display())),
    };
    let host_port = host_port(host, port);
    let mut entries = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut words = line.split_whitespace();
        let mut revoked = false;
        // Markers come first; a line with any other marker is not a plain pin.
        let mut patterns = None;
        for word in words.by_ref() {
            match word.strip_prefix('@') {
                Some("revoked") => revoked = true,
                Some(_) => break,
                None => {
                    patterns = Some(word);
                    break;
                }
            }
        }
        let Some(patterns) = patterns else {
            continue;
        };
        let (Some(key_type), Some(key_b64)) = (words.next(), words.next()) else {
            continue;
        };
        if key_type.contains("@cert-authority") {
            continue;
        }
        let Ok(key) = parse_public_key_base64(key_b64) else {
            continue;
        };
        let named = patterns
            .split(',')
            .any(|pattern| pattern_matches(&parse_pattern(pattern), &host_port));
        if named {
            entries.push(Entry { revoked, key });
        }
    }
    Ok(entries)
}

/// Check `key` for `host:port` against `path`.
///
/// Unknown hosts are learned; changed or revoked keys are rejected. Any
/// failure to read or write the file is reported instead of silently
/// accepting the key.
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
    let host_port = host_port(host, port);

    let entries = matching_entries(host, port, path)?;
    if entries
        .iter()
        .any(|e| e.revoked && e.key.key_data() == key.key_data())
    {
        return Err(format!(
            "主机密钥校验失败：{host_port} 提供的密钥已在 known_hosts 中被标记为吊销（@revoked），已拒绝连接。\n\
             服务器指纹：{fingerprint}\n\
             文件：{}",
            path.display()
        ));
    }

    let pinned: Vec<&PublicKey> = entries
        .iter()
        .filter(|e| !e.revoked)
        .map(|e| &e.key)
        .collect();
    if pinned.is_empty() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建 known_hosts 目录失败（{}）：{e}", parent.display()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
            }
        }
        russh::keys::known_hosts::learn_known_hosts_path(host, port, key, path)
            .map_err(|e| format!("写入 known_hosts 失败（{}）：{e}", path.display()))?;
        return Ok(HostKeyStatus::Learned { fingerprint });
    }

    if pinned
        .iter()
        .any(|stored| stored.key_data() == key.key_data())
    {
        return Ok(HostKeyStatus::Known);
    }

    let recorded: Vec<String> = pinned
        .iter()
        .map(|stored| stored.fingerprint(HashAlg::Sha256).to_string())
        .collect();
    Err(format!(
        "主机密钥校验失败：{host_port} 的密钥与 known_hosts 记录不一致，已拒绝连接。\n\
         服务器指纹：{fingerprint}\n\
         已记录指纹：{}\n\
         若确认服务器已重装或更换密钥，请先从 {} 中删除对应条目再重试。",
        recorded.join("、"),
        path.display()
    ))
}

/// Remove every pinned-key entry that names `host` / `[host]:port` from `path`.
///
/// Used after the user confirmed that a server key change is legitimate. Plain,
/// wildcard and hashed pins for the host go; `@revoked` / `@cert-authority`
/// lines are kept because they express policy, not a key that changed. The
/// next connection records the presented key again (TOFU). Returns how many
/// lines were removed.
pub fn remove_host_entries(host: &str, port: u16, path: &Path) -> Result<usize, String> {
    let _guard = KNOWN_HOSTS_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(format!("读取 known_hosts 失败（{}）：{e}", path.display())),
    };
    let host_port = host_port(host, port);
    let mut kept = String::with_capacity(text.len());
    let mut removed = 0usize;
    for line in text.lines() {
        let trimmed = line.trim();
        let mut matches = false;
        if !trimmed.is_empty() && !trimmed.starts_with('#') {
            let mut words = trimmed.split_whitespace();
            let first = words.next().unwrap_or("");
            // Marked lines (`@revoked`, `@cert-authority`) are policy entries,
            // not pins: keep them when forgetting an old host key.
            if !first.starts_with('@') {
                matches = !first.is_empty()
                    && first
                        .split(',')
                        .any(|p| pattern_matches(&parse_pattern(p), &host_port));
            }
        }
        if matches {
            removed += 1;
        } else {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    if removed > 0 {
        crate::fsio::write_atomic(path, kept.as_bytes()).map_err(|e| {
            format!("写入 known_hosts 失败（{}）：{e}", path.display())
        })?;
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::hmac::{Key, HMAC_SHA1_FOR_LEGACY_USE_ONLY};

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

    #[test]
    fn wildcard_entries_pin_every_matching_host() {
        let (dir, path) = temp_path();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, format!("*.example.com ssh-ed25519 {KEY_A}\n")).unwrap();
        // The pinned key is accepted…
        assert_eq!(
            verify_host_key("db1.example.com", 22, &key(KEY_A), &path).unwrap(),
            HostKeyStatus::Known
        );
        // …a different key for a covered host is rejected instead of learned.
        let err = verify_host_key("db2.example.com", 22, &key(KEY_B), &path).unwrap_err();
        assert!(err.contains("主机密钥校验失败"), "{err}");
        // A host outside the pattern is unknown and gets learned.
        assert!(matches!(
            verify_host_key("other.test", 22, &key(KEY_B), &path).unwrap(),
            HostKeyStatus::Learned { .. }
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn revoked_keys_are_rejected_even_when_nothing_else_is_pinned() {
        let (dir, path) = temp_path();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, format!("@revoked example.com ssh-ed25519 {KEY_A}\n")).unwrap();
        let err = verify_host_key("example.com", 22, &key(KEY_A), &path).unwrap_err();
        assert!(err.contains("吊销"), "{err}");
        // A different key is not affected by the revocation.
        assert!(matches!(
            verify_host_key("example.com", 22, &key(KEY_B), &path).unwrap(),
            HostKeyStatus::Learned { .. }
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn hashed_entries_are_honoured() {
        let (dir, path) = temp_path();
        std::fs::create_dir_all(&dir).unwrap();
        let salt = b"0123456789abcdef";
        let name = b"[example.com]:2222";
        let tag = ring::hmac::sign(&Key::new(HMAC_SHA1_FOR_LEGACY_USE_ONLY, salt), name);
        let line = format!(
            "|1|{}|{} ssh-ed25519 {}\n",
            STANDARD.encode(salt),
            STANDARD.encode(tag.as_ref()),
            KEY_A
        );
        std::fs::write(&path, line).unwrap();
        assert_eq!(
            verify_host_key("example.com", 2222, &key(KEY_A), &path).unwrap(),
            HostKeyStatus::Known
        );
        assert!(verify_host_key("example.com", 2222, &key(KEY_B), &path).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn certificate_authority_lines_are_ignored() {
        let (dir, path) = temp_path();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            &path,
            format!("@cert-authority *.example.com ssh-ed25519 {KEY_A}\n"),
        )
        .unwrap();
        // Nothing is pinned by a CA line, so the host is simply learned.
        assert!(matches!(
            verify_host_key("db.example.com", 22, &key(KEY_B), &path).unwrap(),
            HostKeyStatus::Learned { .. }
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn wildcard_matching_follows_openssh_rules() {
        assert!(wildcard_match("db1.example.com", "*.example.com"));
        assert!(wildcard_match(".example.com", "*.example.com"));
        assert!(wildcard_match("db1.example.com", "db?.example.com"));
        assert!(!wildcard_match("db.example.com", "db?.example.com"));
        assert!(!wildcard_match("db12.example.com", "db?.example.com"));
        assert!(!wildcard_match("example.org", "*.example.com"));
        assert!(wildcard_match("10.0.0.5", "10.0.0.*"));
        assert!(wildcard_match("[10.0.0.5]:2222", "[10.0.0.*]:2222"));
        assert!(wildcard_match("Host.Example.COM", "host.example.com"));
    }

    #[test]
    fn removing_a_host_drops_only_its_entries() {
        let (dir, path) = temp_path();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            &path,
            format!(
                "# comment\n\
                 example.com ssh-ed25519 {KEY_A}\n\
                 [example.com]:2222 ssh-ed25519 {KEY_A}\n\
                 other.test ssh-ed25519 {KEY_A}\n\
                 @revoked example.com ssh-ed25519 {KEY_A}\n"
            ),
        )
        .unwrap();
        // Port 22 only: the [example.com]:2222 entry stays, and so does the
        // @revoked policy line.
        assert_eq!(remove_host_entries("example.com", 22, &path).unwrap(), 1);
        let left = std::fs::read_to_string(&path).unwrap();
        assert!(left.contains("# comment"));
        assert!(left.contains("[example.com]:2222"));
        assert!(left.contains("other.test"));
        assert!(left.contains("@revoked example.com"));
        assert!(!left.contains("\nexample.com "));
        // The next check learns the new key instead of rejecting it.
        assert!(matches!(
            verify_host_key("example.com", 22, &key(KEY_B), &path).unwrap(),
            HostKeyStatus::Learned { .. }
        ));
        let _ = std::fs::remove_dir_all(dir);
    }
}
