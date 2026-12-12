//! SSH client built on top of [`russh`].
//!
//! One [`ClientHandler`] per connection; the interactive shell is driven by
//! draining its [`russh::Channel`] read half, while SFTP and metric commands
//! open their own short-lived channels from the shared connection handle.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, Mutex};

use russh::client::{self, AuthResult, Config, Handler};
use russh::keys::{self, agent, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{ChannelMsg, Disconnect};
use russh_sftp::client::SftpSession;

use crate::models::{
    AuthMethod, DiskInfo, DiskPart, FileEntry, HostConfig, LsblkRow, Metrics, NetIf, PhysicalDisk,
    ProcInfo, SessionStatus,
};
use crate::session::SessionEvent;

/// Shared, lazily-populated connection handle. `Handle` is `Send` but not
/// `Sync`, so it lives behind an async mutex.
pub type SharedHandle = Arc<Mutex<client::Handle<ClientHandler>>>;

/// A client [`Handler`]. Only the server-key check is customised; channel data
/// is consumed through each channel's own read half.
pub struct ClientHandler;

impl Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        _server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        // TODO(security): known_hosts verification. Accept after the KEX
        // signature check for the first release.
        Ok(true)
    }
}

/// Connect, authenticate, open a PTY shell and return the shared handle plus
/// the shell channel. Emits `Connected` on success.
pub async fn connect_and_shell(
    host: &HostConfig,
    cols: u32,
    rows: u32,
    session_id: &str,
    events: &mpsc::UnboundedSender<SessionEvent>,
) -> Result<(SharedHandle, russh::Channel<client::Msg>), String> {
    let config = Config {
        inactivity_timeout: Some(Duration::from_secs(30)),
        keepalive_interval: if host.keepalive_interval > 0 {
            Some(Duration::from_secs(host.keepalive_interval))
        } else {
            None
        },
        ..Config::default()
    };

    let addr = (host.host.as_str(), host.port);
    let mut handle = client::connect(Arc::new(config), addr, ClientHandler)
        .await
        .map_err(|e| format!("connect failed: {e}"))?;

    authenticate(&mut handle, host).await?;

    let channel = handle
        .channel_open_session()
        .await
        .map_err(|e| format!("failed to open channel: {e}"))?;
    channel
        .request_pty(true, &host.terminal, cols, rows, 0, 0, &[])
        .await
        .map_err(|e| format!("failed to request PTY: {e}"))?;
    channel
        .request_shell(true)
        .await
        .map_err(|e| format!("failed to request shell: {e}"))?;

    // NOTE: we deliberately do NOT inject a PROMPT_COMMAND / OSC-7 sequence
    // here. That approach echoed the command into the terminal, polluted the
    // prompt, and produced garbled paths on shells whose prompt escapes differ.
    // Directory sync is instead driven by the metrics collector's `pwd` probe.

    let _ = events.send(SessionEvent::Status {
        id: session_id.to_string(),
        status: SessionStatus::Connected,
        message: "connected".to_string(),
    });

    Ok((Arc::new(Mutex::new(handle)), channel))
}

async fn authenticate(
    handle: &mut client::Handle<ClientHandler>,
    host: &HostConfig,
) -> Result<(), String> {
    let user = host.username.clone();
    match &host.auth {
        AuthMethod::Agent => authenticate_agent(handle, &user).await,
        AuthMethod::Password { password } => {
            let result = handle
                .authenticate_password(user, password.clone())
                .await
                .map_err(|e| format!("password authentication error: {e}"))?;
            if result.success() {
                Ok(())
            } else {
                Err("password authentication failed".to_string())
            }
        }
        AuthMethod::PrivateKey {
            key_path,
            passphrase,
        } => {
            let key = keys::load_secret_key(key_path, passphrase.as_deref())
                .map_err(|e| format!("failed to load private key {key_path}: {e}"))?;
            let hash_alg = match handle.best_supported_rsa_hash().await {
                Ok(Some(alg)) => alg,
                _ => None,
            };
            let with_alg = PrivateKeyWithHashAlg::new(Arc::new(key), hash_alg);
            let result = handle
                .authenticate_publickey(user, with_alg)
                .await
                .map_err(|e| format!("public key authentication error: {e}"))?;
            if result.success() {
                Ok(())
            } else {
                Err("public key authentication failed".to_string())
            }
        }
    }
}

async fn authenticate_agent(
    handle: &mut client::Handle<ClientHandler>,
    user: &str,
) -> Result<(), String> {
    #[cfg(windows)]
    let mut agent = agent::client::AgentClient::connect_pageant()
        .await
        .map_err(|e| format!("failed to connect to Pageant: {e}"))?;
    #[cfg(not(windows))]
    let mut agent = agent::client::AgentClient::connect_env()
        .await
        .map_err(|e| format!("failed to connect to ssh-agent (SSH_AUTH_SOCK): {e}"))?;

    let identities = agent
        .request_identities()
        .await
        .map_err(|e| format!("failed to list agent identities: {e}"))?;
    if identities.is_empty() {
        return Err("ssh-agent has no identities".to_string());
    }
    for identity in identities {
        let public_key = identity.public_key().into_owned();
        let result = handle
            .authenticate_publickey_with(user.to_string(), public_key, None, &mut agent)
            .await
            .map_err(|e| format!("agent authentication error: {e:?}"))?;
        if matches!(result, AuthResult::Success) {
            return Ok(());
        }
    }
    Err("ssh-agent authentication failed".to_string())
}

// ---------------------------------------------------------------------------
// Shell driving
// ---------------------------------------------------------------------------

/// Drive one shell session to completion. Returns the remote exit code.
pub async fn drive_shell(
    handle: SharedHandle,
    channel: russh::Channel<client::Msg>,
    stdin_rx: mpsc::Receiver<Vec<u8>>,
    resize_rx: mpsc::Receiver<(u32, u32)>,
    session_id: String,
    events: mpsc::UnboundedSender<SessionEvent>,
) -> Option<u32> {
    let (mut read_half, write_half) = channel.split();
    let mut stdin_rx = stdin_rx;
    let mut resize_rx = resize_rx;
    let mut exit_code: Option<u32> = None;

    loop {
        tokio::select! {
            msg = read_half.wait() => match msg {
                Some(ChannelMsg::Data { data }) => {
                    let _ = events.send(SessionEvent::Data { id: session_id.clone(), data: data.to_vec() });
                }
                Some(ChannelMsg::ExtendedData { data, .. }) => {
                    let _ = events.send(SessionEvent::Data { id: session_id.clone(), data: data.to_vec() });
                }
                Some(ChannelMsg::ExitStatus { exit_status }) => exit_code = Some(exit_status),
                Some(ChannelMsg::Eof) => {}
                Some(ChannelMsg::Close) => break,
                None => break,
                _ => {}
            },
            incoming = stdin_rx.recv() => match incoming {
                Some(bytes) => { let _ = write_half.data_bytes(bytes).await; }
                None => break,
            },
            dims = resize_rx.recv() => match dims {
                Some((c, r)) => { let _ = write_half.window_change(c, r, 0, 0).await; }
                None => break,
            },
        }
    }

    let _ = write_half.close().await;
    let _ = handle
        .lock()
        .await
        .disconnect(Disconnect::ByApplication, "session closed", "")
        .await;
    exit_code
}

// ---------------------------------------------------------------------------
// Auxiliary channels: SFTP + exec
// ---------------------------------------------------------------------------

async fn open_channel(handle: &SharedHandle) -> Result<russh::Channel<client::Msg>, String> {
    let channel = handle
        .lock()
        .await
        .channel_open_session()
        .await
        .map_err(|e| format!("failed to open channel: {e}"))?;
    Ok(channel)
}

pub async fn exec_capture(handle: &SharedHandle, command: &str) -> Result<String, String> {
    let mut channel = open_channel(handle).await?;
    channel
        .exec(true, command.as_bytes().to_vec())
        .await
        .map_err(|e| format!("exec failed: {e}"))?;
    let mut out = Vec::new();
    loop {
        match channel.wait().await {
            Some(ChannelMsg::Data { data }) => out.extend_from_slice(&data),
            Some(ChannelMsg::ExtendedData { data, .. }) => out.extend_from_slice(&data),
            Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => break,
            _ => {}
        }
    }
    let _ = channel.close().await;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

async fn open_sftp(handle: &SharedHandle) -> Result<SftpSession, String> {
    let channel = open_channel(handle).await?;
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|e| format!("failed to start sftp subsystem: {e}"))?;
    SftpSession::new(channel.into_stream())
        .await
        .map_err(|e| format!("sftp handshake failed: {e}"))
}

/// List a remote directory over SFTP.
pub async fn sftp_list(handle: &SharedHandle, path: &str) -> Result<Vec<FileEntry>, String> {
    let sftp = open_sftp(handle).await?;
    let mut entries = Vec::new();
    for entry in sftp
        .read_dir(path)
        .await
        .map_err(|e| format!("read_dir({path}) failed: {e}"))?
    {
        let meta = entry.metadata();
        entries.push(FileEntry {
            name: entry.file_name().to_string(),
            path: entry.path().to_string(),
            is_dir: meta.is_dir(),
            size: meta.size.unwrap_or(0),
            modified: meta.mtime.unwrap_or(0) as u64,
            permissions: format_mode(meta.permissions.unwrap_or(0)),
        });
    }
    let _ = sftp.close().await;
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
    Ok(entries)
}

/// Download a remote file over SFTP.
pub async fn sftp_read(handle: &SharedHandle, path: &str) -> Result<Vec<u8>, String> {
    let sftp = open_sftp(handle).await?;
    let data = sftp
        .read(path)
        .await
        .map_err(|e| format!("read({path}) failed: {e}"))?;
    let _ = sftp.close().await;
    Ok(data)
}

/// Upload a file to the remote host over SFTP.
pub async fn sftp_write(handle: &SharedHandle, path: &str, data: &[u8]) -> Result<(), String> {
    let sftp = open_sftp(handle).await?;
    sftp.write(path, data)
        .await
        .map_err(|e| format!("write({path}) failed: {e}"))?;
    let _ = sftp.close().await;
    Ok(())
}

/// Delete a remote file or directory.
pub async fn sftp_delete(handle: &SharedHandle, path: &str, is_dir: bool) -> Result<(), String> {
    let sftp = open_sftp(handle).await?;
    let result = if is_dir {
        sftp.remove_dir(path).await
    } else {
        sftp.remove_file(path).await
    };
    result.map_err(|e| format!("delete({path}) failed: {e}"))?;
    let _ = sftp.close().await;
    Ok(())
}

/// Rename / move a remote path.
pub async fn sftp_rename(handle: &SharedHandle, from: &str, to: &str) -> Result<(), String> {
    let sftp = open_sftp(handle).await?;
    sftp.rename(from, to)
        .await
        .map_err(|e| format!("rename({from} -> {to}) failed: {e}"))?;
    let _ = sftp.close().await;
    Ok(())
}

/// Create a remote directory.
pub async fn sftp_mkdir(handle: &SharedHandle, path: &str) -> Result<(), String> {
    let sftp = open_sftp(handle).await?;
    sftp.create_dir(path)
        .await
        .map_err(|e| format!("mkdir({path}) failed: {e}"))?;
    let _ = sftp.close().await;
    Ok(())
}

fn format_mode(mode: u32) -> String {
    let mut s = String::with_capacity(10);
    s.push(match mode & 0o170000 {
        0o040000 => 'd',
        0o120000 => 'l',
        0o010000 => 'p',
        0o060000 => 'b',
        0o020000 => 'c',
        0o140000 => 's',
        _ => '-',
    });
    for (bit, ch) in [
        (0o400, 'r'),
        (0o200, 'w'),
        (0o100, 'x'),
        (0o040, 'r'),
        (0o020, 'w'),
        (0o010, 'x'),
        (0o004, 'r'),
        (0o002, 'w'),
        (0o001, 'x'),
    ] {
        s.push(if mode & bit != 0 { ch } else { '-' });
    }
    s
}

// ---------------------------------------------------------------------------
// System metrics
// ---------------------------------------------------------------------------

const METRICS_SCRIPT: &str = r#"
echo '@@CPU1@@'; grep '^cpu ' /proc/stat
echo '@@NET1@@'; cat /proc/net/dev
echo '@@PROC1@@'; for d in /proc/[0-9]*/stat; do
  [ -r "$d" ] && awk '{print $1, $14+$15}' "$d"
done
sleep 0.3
echo '@@CPU2@@'; grep '^cpu ' /proc/stat
echo '@@NET2@@'; cat /proc/net/dev
echo '@@PROC2@@'; for d in /proc/[0-9]*/stat; do
  [ -r "$d" ] && awk '{print $1, $14+$15}' "$d"
done
echo '@@PSMEM@@'; ps -eo pid,rss,comm --no-headers 2>/dev/null
echo '@@MEM@@'; cat /proc/meminfo
echo '@@DF@@'; df -B1 -P 2>/dev/null
echo '@@LSBLK@@'; lsblk -b -P -o NAME,TYPE,SIZE,MODEL,MOUNTPOINT 2>/dev/null
echo '@@LSBLKTREE@@'; lsblk -b -o NAME,SIZE,MOUNTPOINT 2>/dev/null
echo '@@UPTIME@@'; cat /proc/uptime
echo '@@HOST@@'; hostname 2>/dev/null; uname -m; uname -r; nproc 2>/dev/null
echo '@@OS@@'; grep -E '^(PRETTY_NAME|NAME)=' /etc/os-release 2>/dev/null
echo '@@PWD@@'; (
  # Report the *interactive shell's* cwd. NEVER fall back to `pwd`: this script
  # runs in its own exec channel whose cwd is $HOME, which used to yank the file
  # browser back to /root. Unknown cwd stays empty instead.
  self=$$
  mypp=$(awk '/^PPid:/{print $2}' /proc/$self/status 2>/dev/null)
  mysid=$(awk '{print $6}' /proc/$self/stat 2>/dev/null)
  best=
  best_score=0
  for d in /proc/[0-9]*; do
    pid=${d#/proc/}
    [ "$pid" = "$self" ] && continue
    # Only processes that own a terminal can be the interactive shell.
    case "$(readlink "$d/fd/0" 2>/dev/null)" in
      /dev/pts/*|/dev/tty*) ;;
      *) continue ;;
    esac
    t=$(readlink "$d/cwd" 2>/dev/null)
    [ -n "$t" ] || continue
    c=$(cat "$d/comm" 2>/dev/null)
    shell=0
    case "$c" in
      -*bash|bash|zsh|sh|dash|fish|ash|ksh|mksh|tcsh|csh) shell=1 ;;
    esac
    ppid=$(awk '/^PPid:/{print $2}' "$d/status" 2>/dev/null)
    sid=$(awk '{print $6}' "$d/stat" 2>/dev/null)
    score=0
    [ "$ppid" = "$mypp" ] && score=$((score + 4))
    [ "$sid" = "$mysid" ] && score=$((score + 2))
    [ "$shell" = "1" ] && score=$((score + 2))
    if [ "$score" -gt "$best_score" ]; then
      best=$t
      best_score=$score
    fi
  done
  [ -n "$best" ] && echo "$best"
)
"#;

/// Collect a system metrics snapshot from the remote host.
pub async fn collect_metrics(handle: &SharedHandle) -> Result<Metrics, String> {
    let out = exec_capture(handle, METRICS_SCRIPT).await?;
    let sections = parse_sections(&out);
    Ok(parse_metrics(&sections))
}

fn parse_sections(output: &str) -> HashMap<String, String> {
    let mut sections = HashMap::new();
    let mut current: Option<String> = None;
    let mut buf = String::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(name) = trimmed
            .strip_prefix("@@")
            .and_then(|s| s.strip_suffix("@@"))
        {
            if let Some(name) = current.take() {
                sections.insert(name, std::mem::take(&mut buf));
            }
            current = Some(name.to_string());
        } else if current.is_some() {
            buf.push_str(line);
            buf.push('\n');
        }
    }
    if let Some(name) = current {
        sections.insert(name, buf);
    }
    sections
}

fn parse_cpu(line: &str) -> Option<[u64; 8]> {
    let parts: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|x| x.parse().ok())
        .collect();
    if parts.len() < 4 {
        return None;
    }
    let mut arr = [0u64; 8];
    for (i, v) in parts.iter().take(8).enumerate() {
        arr[i] = *v;
    }
    Some(arr)
}

fn parse_metrics(secs: &HashMap<String, String>) -> Metrics {
    let mut m = Metrics::default();

    if let Some(host) = secs.get("HOST") {
        let lines: Vec<&str> = host.lines().filter(|l| !l.trim().is_empty()).collect();
        m.hostname = lines
            .first()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        m.arch = lines
            .get(1)
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        m.kernel = lines
            .get(2)
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        m.cpu_count = lines
            .get(3)
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);
    }
    if let Some(os) = secs.get("OS") {
        for line in os.lines() {
            if let Some(v) = line.strip_prefix("PRETTY_NAME=") {
                m.os = v.trim().trim_matches('"').to_string();
            }
        }
    }
    if let Some(u) = secs.get("UPTIME") {
        m.uptime = u
            .split_whitespace()
            .next()
            .and_then(|x| x.parse::<f64>().ok())
            .map(|x| x as u64)
            .unwrap_or(0);
    }

    // CPU delta
    let cpu1 = secs.get("CPU1").and_then(|s| parse_cpu(s));
    let cpu2 = secs.get("CPU2").and_then(|s| parse_cpu(s));
    if let (Some(a), Some(b)) = (cpu1, cpu2) {
        let delta = |i: usize| b[i].saturating_sub(a[i]) as f64;
        let user = delta(0);
        let sys = delta(2);
        let iowait = delta(4);
        let idle = delta(3) + iowait;
        let total = (0..8).map(delta).sum::<f64>();
        if total > 0.0 {
            m.cpu_percent = ((total - idle) / total * 100.0) as f32;
            m.user_percent = (user / total * 100.0) as f32;
            m.sys_percent = (sys / total * 100.0) as f32;
            m.iowait_percent = (iowait / total * 100.0) as f32;
        }
    }

    // Memory
    if let Some(mem) = secs.get("MEM") {
        let mut total = 0u64;
        let mut available = 0u64;
        let mut swap_total = 0u64;
        let mut swap_free = 0u64;
        for line in mem.lines() {
            let mut it = line.split_whitespace();
            let key = it.next().unwrap_or("");
            let val: u64 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
            match key {
                "MemTotal:" => total = val * 1024,
                "MemAvailable:" => available = val * 1024,
                "SwapTotal:" => swap_total = val * 1024,
                "SwapFree:" => swap_free = val * 1024,
                _ => {}
            }
        }
        m.mem_total = total;
        m.mem_used = total.saturating_sub(available);
        m.mem_percent = if total > 0 {
            (m.mem_used as f64 / total as f64 * 100.0) as f32
        } else {
            0.0
        };
        m.swap_total = swap_total;
        m.swap_used = swap_total.saturating_sub(swap_free);
        m.swap_percent = if swap_total > 0 {
            (m.swap_used as f64 / swap_total as f64 * 100.0) as f32
        } else {
            0.0
        };
    }

    // Network delta (per interface + aggregate)
    let net1 = secs
        .get("NET1")
        .map(|s| parse_net_map(s))
        .unwrap_or_default();
    let net2 = secs
        .get("NET2")
        .map(|s| parse_net_map(s))
        .unwrap_or_default();
    let mut total_rx = 0.0f64;
    let mut total_tx = 0.0f64;
    for (name, (rx2, tx2)) in &net2 {
        let (rx1, tx1) = net1.get(name).copied().unwrap_or((*rx2, *tx2));
        let rx_rate = rx2.saturating_sub(rx1) as f64 / 0.3;
        let tx_rate = tx2.saturating_sub(tx1) as f64 / 0.3;
        total_rx += rx_rate;
        total_tx += tx_rate;
        m.net.push(NetIf {
            name: name.clone(),
            rx_rate,
            tx_rate,
        });
    }
    m.net.sort_by(|a, b| {
        (b.rx_rate + b.tx_rate)
            .partial_cmp(&(a.rx_rate + a.tx_rate))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    m.rx_rate = total_rx;
    m.tx_rate = total_tx;

    // Processes (CPU from /proc/stat ticks across two samples)
    let proc1 = parse_proc_ticks(secs.get("PROC1"));
    let proc2 = parse_proc_ticks(secs.get("PROC2"));
    let cpu1_total: u64 = secs
        .get("CPU1")
        .and_then(|s| parse_cpu(s))
        .map(|a| a.iter().sum())
        .unwrap_or(0);
    let cpu2_total: u64 = secs
        .get("CPU2")
        .and_then(|s| parse_cpu(s))
        .map(|a| a.iter().sum())
        .unwrap_or(0);
    let dt_total = cpu2_total.saturating_sub(cpu1_total) as f64;

    let names = parse_proc_names(secs.get("PSMEM"));
    let mut procs: Vec<ProcInfo> = Vec::new();
    for (pid, t2) in &proc2 {
        let t1 = proc1.get(pid).copied().unwrap_or(*t2);
        let delta = t2.saturating_sub(t1) as f64;
        let cpu = if dt_total > 0.0 {
            (delta / dt_total * 100.0 * m.cpu_count as f64) as f32
        } else {
            0.0
        };
        procs.push(ProcInfo {
            pid: *pid,
            name: names.get(pid).cloned().unwrap_or_default(),
            cpu,
            mem: 0.0,
        });
    }
    procs.sort_by(|a, b| {
        b.cpu
            .partial_cmp(&a.cpu)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    procs.truncate(15);
    m.processes = procs;

    // Disks (flat df list kept for legacy fallback)
    if let Some(df) = secs.get("DF") {
        for line in df.lines().skip(1) {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 6 {
                continue;
            }
            let total: u64 = fields[1].parse().unwrap_or(0);
            let used: u64 = fields[2].parse().unwrap_or(0);
            let mount = fields[5].to_string();
            let percent = fields[4]
                .trim_end_matches('%')
                .parse::<f32>()
                .unwrap_or(0.0);
            if total == 0 {
                continue;
            }
            m.disks.push(DiskInfo {
                mount,
                used,
                total,
                percent,
            });
        }
        m.disks.truncate(16);
    }

    // Physical disk tree from lsblk, with df usage merged into partitions.
    m.disks_tree = parse_lsblk(secs.get("LSBLK"), secs.get("DF"));

    // Raw lsblk tree rows for the disk card (tree order + nesting depth).
    m.lsblk = parse_lsblk_tree(secs.get("LSBLKTREE"));

    // Current working directory reported by the shell. Only accept a single
    // absolute path: a stray line here would send the file browser somewhere
    // bogus (this is what made it jump back to $HOME).
    m.cwd = secs
        .get("PWD")
        .map(|s| {
            s.lines()
                .map(str::trim)
                .find(|line| line.starts_with('/'))
                .unwrap_or_default()
                .to_string()
        })
        .unwrap_or_default();

    m
}

/// Parse `/proc/[pid]/stat` samples into `pid -> (utime+stime)`.
fn parse_proc_ticks(text: Option<&String>) -> HashMap<u32, u64> {
    let mut map = HashMap::new();
    let Some(text) = text else {
        return map;
    };
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 2 {
            continue;
        }
        if let (Ok(pid), Ok(ticks)) = (f[0].parse::<u32>(), f[1].parse::<u64>()) {
            map.insert(pid, ticks);
        }
    }
    map
}

/// Parse `ps -eo pid,rss,comm` into `pid -> (name, rss_kb)`.
fn parse_proc_names(text: Option<&String>) -> HashMap<u32, String> {
    let mut map = HashMap::new();
    let Some(text) = text else {
        return map;
    };
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 3 {
            continue;
        }
        if let Ok(pid) = f[0].parse::<u32>() {
            // comm is field 3 onward (no spaces in comm)
            map.insert(pid, f[2..].join(" "));
        }
    }
    map
}

/// Parse `lsblk -b -P` into physical disks (type=disk) with their partitions.
fn parse_lsblk(text: Option<&String>, df_text: Option<&String>) -> Vec<PhysicalDisk> {
    let mut disks: Vec<PhysicalDisk> = Vec::new();
    let mut parts: Vec<DiskPart> = Vec::new();
    let Some(text) = text else {
        return disks;
    };

    fn field(line: &str, key: &str) -> String {
        for tok in line.split_whitespace() {
            if let Some(v) = tok.strip_prefix(&format!("{key}=\"")) {
                return v.trim_end_matches('"').to_string();
            }
        }
        String::new()
    }

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let name = field(line, "NAME");
        let typ = field(line, "TYPE");
        let size: u64 = field(line, "SIZE").parse().unwrap_or(0);
        let model = field(line, "MODEL");
        let mountpoint = field(line, "MOUNTPOINT");
        if typ == "disk" {
            disks.push(PhysicalDisk {
                name: name.clone(),
                model,
                size,
                parts: Vec::new(),
            });
        } else if typ == "part" || typ == "rom" {
            parts.push(DiskPart {
                name,
                mountpoint: if mountpoint.is_empty() {
                    None
                } else {
                    Some(mountpoint)
                },
                used: 0,
                total: size,
                percent: 0.0,
            });
        }
    }

    // Merge df usage into partitions by mountpoint (and by device name fallback).
    let df_by_mount: HashMap<String, DiskInfo> = df_text
        .map(|df| {
            df.lines()
                .skip(1)
                .filter_map(|line| {
                    let f: Vec<&str> = line.split_whitespace().collect();
                    if f.len() < 6 {
                        return None;
                    }
                    let total: u64 = f[1].parse().ok()?;
                    let used: u64 = f[2].parse().ok()?;
                    let mount = f[5].to_string();
                    let percent = f[4].trim_end_matches('%').parse().unwrap_or(0.0);
                    Some((
                        mount.clone(),
                        DiskInfo {
                            mount,
                            used,
                            total,
                            percent,
                        },
                    ))
                })
                .collect()
        })
        .unwrap_or_default();

    for part in parts.iter_mut() {
        if let Some(mount) = &part.mountpoint {
            if let Some(d) = df_by_mount.get(mount) {
                part.used = d.used;
                part.total = d.total;
                part.percent = d.percent;
            }
        }
    }

    // Attach partitions to disks by name prefix (e.g. mmcblk0p1 -> mmcblk0).
    let mut attached = std::collections::HashSet::new();
    for part in parts {
        for disk in disks.iter_mut() {
            if part.name != disk.name && part.name.starts_with(&disk.name) {
                attached.insert(part.name.clone());
                disk.parts.push(part.clone());
                break;
            }
        }
    }

    // Physical disks are ordered so the one hosting "/" (current system) comes
    // first, then others. A partition whose filesystem isn't a child by name
    // (e.g. /dev/root on Alpine) gets attached to the disk that holds "/".
    let root_part = disks
        .iter()
        .flat_map(|d| d.parts.iter())
        .find(|p| p.mountpoint.as_deref() == Some("/"));
    if root_part.is_none() {
        // /dev/root is not a NAME= child of any disk: attach it to the first
        // disk so the current-system disk still surfaces on top.
        if let (Some(df_root), Some(first)) = (df_by_mount.get("/"), disks.first_mut()) {
            first.parts.insert(
                0,
                DiskPart {
                    name: "root".to_string(),
                    mountpoint: Some("/".to_string()),
                    used: df_root.used,
                    total: df_root.total,
                    percent: df_root.percent,
                },
            );
        }
    }

    // Sort: disk containing "/" first.
    disks.sort_by_key(|d| {
        let has_root = d.parts.iter().any(|p| p.mountpoint.as_deref() == Some("/"));
        (!has_root) as u8
    });

    let _ = attached;
    disks
}

/// Parse `/proc/net/dev` into `iface -> (rx_bytes, tx_bytes)`, skipping loopback.
fn parse_net_map(text: &str) -> HashMap<String, (u64, u64)> {
    let mut map = HashMap::new();
    for line in text.lines() {
        let Some((iface, rest)) = line.split_once(':') else {
            continue;
        };
        let iface = iface.trim();
        if iface.is_empty() || iface == "lo" {
            continue;
        }
        let nums: Vec<u64> = rest
            .split_whitespace()
            .filter_map(|x| x.parse().ok())
            .collect();
        if nums.len() < 16 {
            continue;
        }
        map.insert(iface.to_string(), (nums[0], nums[8]));
    }
    map
}

/// Parse `lsblk -b -o NAME,SIZE,MOUNTPOINT` tree output, keeping nesting depth.
fn parse_lsblk_tree(text: Option<&String>) -> Vec<LsblkRow> {
    let mut rows = Vec::new();
    let Some(text) = text else {
        return rows;
    };
    for line in text.lines().skip(1) {
        let line = line.trim_end();
        if line.trim().is_empty() {
            continue;
        }
        // Find where the device name starts: after leading tree glyphs/spaces.
        let start = line
            .char_indices()
            .find(|(_, c)| !matches!(c, ' ' | '│' | '├' | '└' | '─'))
            .map(|(i, _)| i)
            .unwrap_or(0);
        let prefix = &line[..start];
        let depth = prefix.chars().filter(|c| *c == '├' || *c == '└').count();

        let mut fields = line[start..].split_whitespace();
        let name = fields.next().unwrap_or("").to_string();
        let size: u64 = fields.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let mountpoint = fields.next().map(|s| s.to_string());
        if name.is_empty() {
            continue;
        }
        rows.push(LsblkRow {
            name,
            size,
            mountpoint: mountpoint.filter(|m| !m.is_empty()),
            depth,
        });
    }
    rows
}

/// Test TCP reachability of an SSH host and read its banner (no auth).
/// Run a single command on a host without opening an interactive session.
/// Used by the MCP server so an AI client can execute commands.
pub async fn exec_once(host: &HostConfig, command: &str) -> Result<String, String> {
    let (tx, mut rx) = mpsc::unbounded_channel();
    // Drain events so the sender never blocks; the shell is dropped right away.
    tokio::spawn(async move { while rx.recv().await.is_some() {} });

    let (handle, channel) = connect_and_shell(host, 120, 30, "mcp-exec", &tx).await?;
    drop(channel);

    let output = exec_capture(&handle, command).await;
    let _ = handle
        .lock()
        .await
        .disconnect(Disconnect::ByApplication, "", "en")
        .await;
    output
}

pub async fn test_connection(host: &HostConfig) -> Result<String, String> {
    use tokio::io::AsyncReadExt;

    let addr = format!("{}:{}", host.host, host.port);
    let mut socket = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::TcpStream::connect(&addr),
    )
    .await
    .map_err(|_| format!("连接 {addr} 超时"))?
    .map_err(|e| format!("连接 {addr} 失败: {e}"))?;

    let mut buf = [0u8; 256];
    let n = tokio::time::timeout(Duration::from_secs(3), socket.read(&mut buf))
        .await
        .map_err(|_| "读取 SSH 标识超时".to_string())?
        .map_err(|e| format!("读取失败: {e}"))?;

    let banner = String::from_utf8_lossy(&buf[..n]).trim().to_string();
    if banner.starts_with("SSH-") {
        Ok(format!("连接成功: {banner}"))
    } else if banner.is_empty() {
        Ok("TCP 连接成功（未收到 SSH 标识）".to_string())
    } else {
        Ok(format!("TCP 连接成功（非 SSH 服务: {banner}）"))
    }
}
