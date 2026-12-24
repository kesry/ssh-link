//! PuTTY-style "quick connect".
//!
//! Lets an external page (e.g. a bastion host's web console) launch a terminal:
//!
//! * `ssh-link://connect?host=10.0.0.5&port=22&user=root&password=…`
//! * `ssh://root@10.0.0.5:2222`
//! * `ssh-link -ssh root@10.0.0.5 -P 2222 -pw secret -title "prod"` (PuTTY flags)
//!
//! Sessions opened this way are **ephemeral**: the profile is never written to
//! the hosts file, so nothing about the jump target is persisted locally.

use serde::{Deserialize, Serialize};

/// Where a quick-connect request came from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QuickSource {
    /// A `ssh://` / `ssh-link://` link: any web page can produce one, so the
    /// user is asked before connecting and nothing from the link is trusted as
    /// a label.
    Url,
    /// Command-line arguments typed by the user who started the app.
    #[default]
    Args,
}

/// A connection request coming from outside the app.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickConnect {
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub username: String,
    /// Only kept in memory for the lifetime of the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// Private key file passed with `-i` (public-key authentication).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default)]
    pub terminal: String,
    #[serde(default)]
    pub source: QuickSource,
}

fn default_port() -> u16 {
    22
}

impl QuickConnect {
    /// Normalise and validate. Returns `None` for unusable requests.
    fn finish(mut self) -> Option<Self> {
        self.host = self.host.trim().to_string();
        if self.host.is_empty() {
            return None;
        }
        self.host = split_host_port(&mut self.port, &self.host);
        if self.port == 0 {
            self.port = default_port();
        }
        self.username = self.username.trim().to_string();
        if self.username.is_empty() {
            self.username = "root".to_string();
        }
        if self.terminal.trim().is_empty() {
            self.terminal = "xterm-256color".to_string();
        }
        let title = self
            .title
            .as_ref()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        self.title = title;
        Some(self)
    }

    /// Name shown on the tab: always the real `user@host`, so a label passed
    /// in a link can never make a connection look like it goes somewhere else.
    pub fn display_name(&self) -> String {
        match &self.title {
            Some(title) => format!("{}@{} · {}", self.username, self.host, title),
            None => format!("{}@{}", self.username, self.host),
        }
    }
}

/// Take the port out of a `host:port` value, returning the bare host.
///
/// Understands `host:port`, `[ipv6]:port`, `[ipv6]` and a bare IPv6 literal
/// (which has no port to split off).
fn split_host_port(port: &mut u16, value: &str) -> String {
    if let Some(inner) = value.strip_prefix('[') {
        if let Some((host, rest)) = inner.split_once(']') {
            if *port == default_port() {
                if let Some(p) = rest.strip_prefix(':').and_then(|p| p.parse().ok()) {
                    *port = p;
                }
            }
            return host.to_string();
        }
    }
    if !value.contains('[') && value.matches(':').count() > 1 {
        return value.to_string(); // bare IPv6 literal
    }
    match value.rsplit_once(':') {
        Some((h, p)) => match p.parse::<u16>() {
            Ok(parsed) if !h.is_empty() && parsed != 0 => {
                if *port == default_port() {
                    *port = parsed;
                }
                h.to_string()
            }
            _ => value.to_string(),
        },
        None => value.to_string(),
    }
}

/// Decode one `percent`-encoded component (`%20`, `%40`, …).
fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(b) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Parse a `ssh://` / `ssh-link://` URL.
pub fn parse_url(raw: &str) -> Option<QuickConnect> {
    let raw = raw.trim();
    let (scheme, rest) = raw.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "ssh" && scheme != "ssh-link" && scheme != "sshlink" {
        return None;
    }

    // Split off the query string.
    let (authority, query) = match rest.split_once('?') {
        Some((a, q)) => (a, Some(q)),
        None => (rest, None),
    };

    let mut req = QuickConnect {
        host: String::new(),
        port: default_port(),
        username: String::new(),
        password: None,
        key_path: None,
        title: None,
        terminal: String::new(),
        source: QuickSource::Url,
    };

    // ssh-link://connect?host=…  → authority is the action, host comes from query.
    let authority_is_action = scheme != "ssh";

    if !authority.is_empty() && !authority_is_action {
        // [user[:password]@]host[:port]
        let (userinfo, hostport) = match authority.rsplit_once('@') {
            Some((u, h)) => (Some(u), h),
            None => (None, authority),
        };
        if let Some(u) = userinfo {
            let (user, pass) = match u.split_once(':') {
                Some((a, b)) => (a, Some(b)),
                None => (u, None),
            };
            req.username = decode(user);
            if let Some(p) = pass {
                if !p.is_empty() {
                    req.password = Some(decode(p));
                }
            }
        }
        req.host = split_host_port(&mut req.port, &decode(hostport));
    }

    if let Some(query) = query {
        for pair in query.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (key, value) = match pair.split_once('=') {
                Some((k, v)) => (k, v),
                None => (pair, ""),
            };
            let value = decode(value);
            match key.to_ascii_lowercase().as_str() {
                "host" | "hostname" => req.host = value,
                "port" => {
                    if let Ok(p) = value.parse::<u16>() {
                        req.port = p;
                    }
                }
                "user" | "username" | "login" => req.username = value,
                "password" | "pass" | "pw" => {
                    if !value.is_empty() {
                        req.password = Some(value);
                    }
                }
                "title" | "name" => req.title = Some(value),
                "terminal" | "term" => req.terminal = value,
                _ => {}
            }
        }
    }

    req.finish()
}

/// Parse command-line arguments (PuTTY-compatible flags are supported).
pub fn parse_args(args: &[String]) -> Option<QuickConnect> {
    // A bare URL argument wins. It can only have been put there by the system's
    // URL handler (or typed by the user), and is treated like a link: the user
    // is asked before connecting.
    for arg in args {
        if let Some(req) = parse_url(arg) {
            return Some(req);
        }
    }

    let mut req = QuickConnect {
        host: String::new(),
        port: default_port(),
        username: String::new(),
        password: None,
        key_path: None,
        title: None,
        terminal: String::new(),
        source: QuickSource::Args,
    };
    let mut seen_any = false;
    let mut positional_only = false;

    /// Value following a flag, advancing the cursor.
    fn value_at(args: &[String], i: &mut usize) -> Option<String> {
        *i += 1;
        args.get(*i).cloned()
    }

    /// Take `[user@]host` into the request.
    fn take_target(req: &mut QuickConnect, value: &str) {
        match value.rsplit_once('@') {
            Some((u, h)) => {
                req.username = u.to_string();
                req.host = h.to_string();
            }
            None => req.host = value.to_string(),
        }
    }

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].clone();

        // Everything after `--` is positional.
        if positional_only {
            if req.host.is_empty() {
                take_target(&mut req, &arg);
                seen_any = true;
            }
            i += 1;
            continue;
        }

        match arg.as_str() {
            "--" => positional_only = true,
            // PuTTY-style entry points.
            "-ssh" | "--ssh" | "-host" => {
                if let Some(v) = value_at(args, &mut i) {
                    take_target(&mut req, &v);
                    seen_any = true;
                }
            }
            // ssh uses -p for the port; PuTTY uses -P. Accept both.
            "-P" | "-p" | "--port" => {
                if let Some(v) = value_at(args, &mut i) {
                    if let Ok(p) = v.parse::<u16>() {
                        req.port = p;
                    }
                }
            }
            "-l" | "--user" | "--username" => {
                if let Some(v) = value_at(args, &mut i) {
                    req.username = v;
                    seen_any = true;
                }
            }
            // ssh identity file.
            "-i" | "--identity" | "--identity-file" => {
                if let Some(v) = value_at(args, &mut i) {
                    if !v.trim().is_empty() {
                        req.key_path = Some(v);
                        seen_any = true;
                    }
                }
            }
            "-pw" | "--password" => {
                if let Some(v) = value_at(args, &mut i) {
                    req.password = Some(v);
                    seen_any = true;
                }
            }
            "-title" | "--title" => {
                if let Some(v) = value_at(args, &mut i) {
                    req.title = Some(v);
                }
            }
            // Options we accept but ignore, together with their value.
            "-o" | "--option" | "-F" | "-J" | "-E" | "-b" | "-c" | "-D" | "-L" | "-R" | "-W"
            | "-e" | "-m" | "-O" | "-Q" | "-S" | "-w" => {
                let _ = value_at(args, &mut i);
            }
            // Boolean ssh flags we accept but ignore.
            "-v" | "-vv" | "-vvv" | "-q" | "-N" | "-T" | "-t" | "-A" | "-a" | "-X" | "-x"
            | "-Y" | "-y" | "-C" | "-4" | "-6" | "-K" | "-f" | "-n" | "-G" | "-k" | "-s" => {}
            _ => {
                // First bare argument is [user@]host; later ones are a remote
                // command, which we ignore.
                if !arg.starts_with('-') && req.host.is_empty() {
                    take_target(&mut req, &arg);
                    seen_any = true;
                }
            }
        }
        i += 1;
    }

    if !seen_any {
        return None;
    }
    req.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ssh_url() {
        let req = parse_url("ssh://root@10.0.0.5:2222").unwrap();
        assert_eq!(req.host, "10.0.0.5");
        assert_eq!(req.port, 2222);
        assert_eq!(req.username, "root");
    }

    #[test]
    fn parses_app_url_with_query() {
        let req = parse_url(
            "ssh-link://connect?host=bastion.internal&port=22&user=admin&password=p%40ss",
        )
        .unwrap();
        assert_eq!(req.host, "bastion.internal");
        assert_eq!(req.username, "admin");
        assert_eq!(req.password.as_deref(), Some("p@ss"));
    }

    #[test]
    fn parses_putty_flags() {
        let args: Vec<String> = [
            "-ssh",
            "root@host1",
            "-P",
            "2200",
            "-pw",
            "x",
            "-title",
            "prod",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let req = parse_args(&args).unwrap();
        assert_eq!(req.host, "host1");
        assert_eq!(req.port, 2200);
        assert_eq!(req.username, "root");
        // The real target is always part of the tab name.
        assert_eq!(req.display_name(), "root@host1 · prod");
    }

    #[test]
    fn parses_ssh_style_cli() {
        let args: Vec<String> = [
            "admin@10.1.2.3",
            "-p",
            "2200",
            "-i",
            "/home/me/.ssh/id_ed25519",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let req = parse_args(&args).unwrap();
        assert_eq!(req.host, "10.1.2.3");
        assert_eq!(req.port, 2200);
        assert_eq!(req.username, "admin");
        assert_eq!(req.key_path.as_deref(), Some("/home/me/.ssh/id_ed25519"));
    }

    #[test]
    fn ignores_unknown_ssh_flags_and_remote_command() {
        let args: Vec<String> = ["-o", "StrictHostKeyChecking=no", "-4", "root@h", "uptime"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let req = parse_args(&args).unwrap();
        assert_eq!(req.host, "h");
        assert_eq!(req.username, "root");
    }

    #[test]
    fn url_requests_are_tagged_so_the_ui_can_ask_first() {
        assert_eq!(parse_url("ssh://root@h").unwrap().source, QuickSource::Url);
        let flags: Vec<String> = ["-ssh", "root@h"].iter().map(|s| s.to_string()).collect();
        assert_eq!(parse_args(&flags).unwrap().source, QuickSource::Args);
        let url: Vec<String> = ["ssh://root@h"].iter().map(|s| s.to_string()).collect();
        assert_eq!(parse_args(&url).unwrap().source, QuickSource::Url);
    }

    #[test]
    fn ipv6_literals_keep_their_address() {
        let bracketed = parse_url("ssh://root@[2001:db8::1]:2222").unwrap();
        assert_eq!(bracketed.host, "2001:db8::1");
        assert_eq!(bracketed.port, 2222);
        let bare = parse_url("ssh://root@2001:db8::1").unwrap();
        assert_eq!(bare.host, "2001:db8::1");
        assert_eq!(bare.port, 22);
    }

    #[test]
    fn rejects_non_ssh_urls() {
        assert!(parse_url("https://example.com").is_none());
        assert!(parse_url("not a url").is_none());
    }

    #[test]
    fn defaults_are_applied() {
        let req = parse_url("ssh://10.0.0.9").unwrap();
        assert_eq!(req.port, 22);
        assert_eq!(req.username, "root");
        assert_eq!(req.terminal, "xterm-256color");
    }
}

/// Holds the most recent deep-link request.
///
/// A `ssh://` URL can arrive before the webview has subscribed to events, so we
/// stash it here and let the frontend pull it once during startup.
#[derive(Default, Clone)]
pub struct QuickState(pub std::sync::Arc<std::sync::Mutex<Option<QuickConnect>>>);

impl QuickState {
    pub fn store(&self, req: QuickConnect) {
        if let Ok(mut guard) = self.0.lock() {
            *guard = Some(req);
        }
    }

    /// Take the pending request (clearing it so it only opens once).
    pub fn take(&self) -> Option<QuickConnect> {
        self.0.lock().ok().and_then(|mut guard| guard.take())
    }
}

impl QuickConnect {
    /// Build an in-memory host profile for this request.
    ///
    /// The returned profile is only used to spawn the session; it is never handed
    /// to the store, so quick connections leave no trace on disk.
    pub fn to_host_config(&self) -> ssh_link_core::HostConfig {
        use ssh_link_core::{AuthMethod, ConnectionKind, HostConfig};
        // `-i` wins over a password: that is what the user asked for.
        let auth = match (&self.key_path, &self.password) {
            (Some(key_path), _) => AuthMethod::PrivateKey {
                key_path: key_path.clone(),
                passphrase: None,
            },
            (None, Some(password)) => AuthMethod::Password {
                password: password.clone(),
            },
            (None, None) => AuthMethod::Agent,
        };
        HostConfig {
            id: format!("quick-{}", uuid::Uuid::new_v4()),
            name: self.display_name(),
            kind: ConnectionKind::Ssh,
            host: self.host.clone(),
            port: self.port,
            username: self.username.clone(),
            auth,
            terminal: self.terminal.clone(),
            keepalive_interval: 30,
            ..Default::default()
        }
    }
}
