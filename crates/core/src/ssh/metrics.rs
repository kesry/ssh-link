//! Low-overhead remote system metrics.
//!
//! The previous collector ran one large shell script every 2 seconds that
//! forked `grep`, `awk` (twice per process), `ps`, `df`, `lsblk` and a
//! `/proc` scan on every poll. On weak CPUs that fork storm alone was the
//! dominant cost. This collector follows the approach used by lightweight
//! agents such as Nezha:
//!
//! * read `/proc` files directly in one batch (`cat`), never fork per file or
//!   per process;
//! * derive CPU / network / process percentages from the delta against the
//!   previous sample kept in memory, so no remote `sleep` or second sample;
//! * cache static hardware/OS info and `lsblk` for 10 minutes, `df` for 30
//!   seconds and the process scan for 10 seconds;
//! * keep the per-process scan to one `cat /proc/[0-9]*/stat` instead of
//!   running `awk` for every PID.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::models::{DiskInfo, DiskPart, LsblkRow, Metrics, NetIf, PhysicalDisk, ProcInfo};

use super::{exec_capture, SharedHandle};

/// Hardware/OS info and the lsblk topology change rarely.
const STATIC_TTL: Duration = Duration::from_secs(600);
/// Disk usage only needs a few refreshes per minute.
const DF_TTL: Duration = Duration::from_secs(30);
/// The process scan is the heaviest remaining probe, so run it less often.
const PROC_TTL: Duration = Duration::from_secs(10);

/// Locate the interactive shell's cwd without forking per process.
///
/// Every step uses shell builtins; the only external command is `readlink`
/// for the handful of shell processes that own a terminal. The previous
/// version called `readlink`, `cat`, `awk` and `grep` for *every* PID on the
/// host on every poll.
const PWD_PROBE: &str = r#"
self=$$
read -r sline < /proc/$self/stat 2>/dev/null
rest=${sline##*) }
set -- $rest
mypp=$2
mysid=$4
best=
best_score=0
for d in /proc/[0-9]*; do
  pid=${d#/proc/}
  [ "$pid" = "$self" ] && continue
  read -r sline < "$d/stat" 2>/dev/null || continue
  srest=${sline##*) }
  set -- $srest
  # tty_nr is field 7; processes without a controlling terminal cannot be
  # the user's interactive shell.
  [ "$5" = "0" ] && continue
  read -r c < "$d/comm" 2>/dev/null || continue
  shell=0
  case "$c" in
    -*bash|bash|zsh|sh|dash|fish|ash|ksh|mksh|tcsh|csh) shell=1 ;;
  esac
  [ "$shell" = "1" ] || continue
  t=$(readlink "$d/cwd" 2>/dev/null)
  [ -n "$t" ] || continue
  score=0
  [ "$2" = "$mypp" ] && score=$((score + 4))
  [ "$4" = "$mysid" ] && score=$((score + 2))
  score=$((score + 2))
  if [ "$score" -gt "$best_score" ]; then
    best=$t
    best_score=$score
  fi
done
[ -n "$best" ] && echo "$best"
"#;

#[derive(Clone, Default)]
struct StaticInfo {
    hostname: String,
    os: String,
    arch: String,
    kernel: String,
    cpu_count: u32,
    page_size: u64,
    lsblk: String,
    lsblk_tree: String,
}

#[derive(Clone, Default)]
struct DiskCache {
    disks: Vec<DiskInfo>,
    disks_tree: Vec<PhysicalDisk>,
    lsblk: Vec<LsblkRow>,
}

#[derive(Clone, Default)]
struct ProcSample {
    ticks: u64,
    rss_pages: u64,
    name: String,
}

type NetCounters = HashMap<String, (u64, u64)>;
type ProcSamples = HashMap<u32, ProcSample>;

/// Per-session collector state: previous samples and cached static data.
#[derive(Default)]
pub struct MetricsCollector {
    prev_cpu: Option<[u64; 8]>,
    prev_net: Option<(Instant, NetCounters)>,
    prev_proc: Option<(u64, ProcSamples)>,
    prev_sample_at: Option<Instant>,
    static_cache: Option<(Instant, StaticInfo)>,
    disk_cache: DiskCache,
    df_updated: Option<Instant>,
    proc_cache: Vec<ProcInfo>,
    proc_updated: Option<Instant>,
}

impl MetricsCollector {
    /// Collect one snapshot, refreshing only the parts whose cache expired.
    pub async fn collect(&mut self, handle: &SharedHandle) -> Result<Metrics, String> {
        let now = Instant::now();
        let want_proc = self
            .proc_updated
            .map_or(true, |t| now.duration_since(t) >= PROC_TTL);
        let want_static = self
            .static_cache
            .as_ref()
            .map_or(true, |(t, _)| now.duration_since(*t) >= STATIC_TTL);
        // A static refresh also rebuilds the disk tree, so refresh df with it.
        let want_df = want_static
            || self
                .df_updated
                .map_or(true, |t| now.duration_since(t) >= DF_TTL);

        let script = build_script(want_proc, want_df, want_static);
        let out = exec_capture(handle, &script).await?;
        let secs = parse_sections(&out);

        let elapsed = self
            .prev_sample_at
            .map(|t| now.duration_since(t).as_secs_f64().max(0.001))
            .unwrap_or(0.0);
        self.prev_sample_at = Some(now);

        if want_static {
            if let Some(info) = parse_static(&secs) {
                self.static_cache = Some((now, info));
            }
        }
        let static_info = self
            .static_cache
            .as_ref()
            .map(|(_, info)| info.clone())
            .unwrap_or_default();

        if want_df {
            if let Some(df) = secs.get("DF") {
                let disks = parse_df(Some(df));
                let disks_tree = parse_lsblk(Some(&static_info.lsblk), Some(df));
                let lsblk = parse_lsblk_tree(Some(&static_info.lsblk_tree));
                self.disk_cache = DiskCache {
                    disks,
                    disks_tree,
                    lsblk,
                };
                self.df_updated = Some(now);
            }
        }

        let mut m = Metrics {
            hostname: static_info.hostname.clone(),
            os: static_info.os.clone(),
            arch: static_info.arch.clone(),
            kernel: static_info.kernel.clone(),
            cpu_count: static_info.cpu_count,
            ..Metrics::default()
        };

        // --- CPU: delta against the previous /proc/stat sample ---------------
        let cpu_now = secs.get("STAT").and_then(|s| parse_cpu_section(s));
        if let (Some(prev), Some(cur)) = (self.prev_cpu, cpu_now) {
            let delta = |i: usize| cur[i].saturating_sub(prev[i]) as f64;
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
        if cpu_now.is_some() {
            self.prev_cpu = cpu_now;
        }
        let cpu_total_now = cpu_now.map(|c| c.iter().sum()).unwrap_or(0);

        // --- Memory ----------------------------------------------------------
        if let Some(mem) = secs.get("MEM") {
            let info = parse_mem_section(mem);
            m.mem_total = info.total;
            m.mem_used = info.used;
            m.mem_percent = info.percent;
            m.swap_total = info.swap_total;
            m.swap_used = info.swap_used;
            m.swap_percent = info.swap_percent;
        }

        // --- Uptime ----------------------------------------------------------
        if let Some(u) = secs.get("UPTIME") {
            m.uptime = u
                .split_whitespace()
                .next()
                .and_then(|x| x.parse::<f64>().ok())
                .map(|x| x as u64)
                .unwrap_or(0);
        }

        // --- Network: delta bytes / real elapsed time ------------------------
        if let Some(net_text) = secs.get("NET") {
            let net_now = parse_net_map(net_text);
            let mut total_rx = 0.0f64;
            let mut total_tx = 0.0f64;
            let prev = self.prev_net.take();
            for (name, (rx, tx)) in &net_now {
                let (rx_rate, tx_rate) = match &prev {
                    Some((_, map)) if elapsed > 0.0 => {
                        let (prx, ptx) = map.get(name).copied().unwrap_or((*rx, *tx));
                        (
                            rx.saturating_sub(prx) as f64 / elapsed,
                            tx.saturating_sub(ptx) as f64 / elapsed,
                        )
                    }
                    _ => (0.0, 0.0),
                };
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
            self.prev_net = Some((now, net_now));
        }

        // --- Processes: one batched /proc/*/stat read every PROC_TTL --------
        if want_proc {
            if let Some(proc_text) = secs.get("PROC") {
                let cur_proc = parse_proc_samples(proc_text);
                let page_size = static_info.page_size.max(1) as f64;
                let cpu_count = static_info.cpu_count.max(1) as f64;
                let prev_proc = self.prev_proc.take();
                let dt_total = prev_proc
                    .as_ref()
                    .map(|(prev_total, _)| cpu_total_now.saturating_sub(*prev_total) as f64)
                    .unwrap_or(0.0);
                let mut procs: Vec<ProcInfo> = Vec::with_capacity(cur_proc.len());
                for (pid, sample) in &cur_proc {
                    let prev_ticks = prev_proc
                        .as_ref()
                        .and_then(|(_, map)| map.get(pid))
                        .map(|p| p.ticks)
                        .unwrap_or(sample.ticks);
                    let delta = sample.ticks.saturating_sub(prev_ticks) as f64;
                    let cpu = if dt_total > 0.0 {
                        (delta / dt_total * 100.0 * cpu_count) as f32
                    } else {
                        0.0
                    };
                    let mem = if m.mem_total > 0 {
                        (sample.rss_pages as f64 * page_size / m.mem_total as f64 * 100.0) as f32
                    } else {
                        0.0
                    };
                    procs.push(ProcInfo {
                        pid: *pid,
                        name: sample.name.clone(),
                        cpu,
                        mem,
                    });
                }
                procs.sort_by(|a, b| {
                    b.cpu
                        .partial_cmp(&a.cpu)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| {
                            b.mem
                                .partial_cmp(&a.mem)
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                });
                procs.truncate(15);
                self.proc_cache = procs;
                self.prev_proc = Some((cpu_total_now, cur_proc));
                self.proc_updated = Some(now);
            }
        }
        m.processes = self.proc_cache.clone();

        // --- Disks (cached; rebuilt when static info or df refreshes) -------
        m.disks = self.disk_cache.disks.clone();
        m.disks_tree = self.disk_cache.disks_tree.clone();
        m.lsblk = self.disk_cache.lsblk.clone();

        // --- Current working directory --------------------------------------
        // Only accept a single absolute path: a stray line here would send the
        // file browser somewhere bogus.
        m.cwd = secs
            .get("PWD")
            .and_then(|s| {
                s.lines()
                    .map(str::trim)
                    .find(|line| line.starts_with('/'))
                    .map(str::to_string)
            })
            .unwrap_or_default();

        Ok(m)
    }
}

fn build_script(want_proc: bool, want_df: bool, want_static: bool) -> String {
    let mut s = String::with_capacity(4096);
    s.push_str("echo '@@STAT@@'; cat /proc/stat 2>/dev/null\n");
    s.push_str("echo '@@NET@@'; cat /proc/net/dev 2>/dev/null\n");
    s.push_str("echo '@@MEM@@'; cat /proc/meminfo 2>/dev/null\n");
    s.push_str("echo '@@UPTIME@@'; cat /proc/uptime 2>/dev/null\n");
    if want_proc {
        s.push_str("echo '@@PROC@@'; cat /proc/[0-9]*/stat 2>/dev/null\n");
    }
    if want_df {
        s.push_str("echo '@@DF@@'; df -B1 -P 2>/dev/null\n");
    }
    if want_static {
        s.push_str(
            "echo '@@HOST@@'; hostname 2>/dev/null; uname -m; uname -r; nproc 2>/dev/null\n",
        );
        s.push_str("echo '@@OS@@'; grep -E '^(PRETTY_NAME|NAME)=' /etc/os-release 2>/dev/null\n");
        s.push_str("echo '@@PAGESIZE@@'; getconf PAGESIZE 2>/dev/null || echo 4096\n");
        s.push_str(
            "echo '@@LSBLK@@'; lsblk -b -P -o NAME,TYPE,SIZE,MODEL,MOUNTPOINT 2>/dev/null\n",
        );
        s.push_str("echo '@@LSBLKTREE@@'; lsblk -b -o NAME,SIZE,MOUNTPOINT 2>/dev/null\n");
    }
    s.push_str("echo '@@PWD@@'\n");
    s.push_str(PWD_PROBE);
    s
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

fn parse_static(secs: &HashMap<String, String>) -> Option<StaticInfo> {
    let host = secs.get("HOST")?;
    let lines: Vec<&str> = host.lines().filter(|l| !l.trim().is_empty()).collect();
    let mut info = StaticInfo {
        hostname: lines
            .first()
            .map(|s| s.trim().to_string())
            .unwrap_or_default(),
        arch: lines
            .get(1)
            .map(|s| s.trim().to_string())
            .unwrap_or_default(),
        kernel: lines
            .get(2)
            .map(|s| s.trim().to_string())
            .unwrap_or_default(),
        cpu_count: lines
            .get(3)
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0),
        page_size: secs
            .get("PAGESIZE")
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(4096),
        ..StaticInfo::default()
    };
    if let Some(os) = secs.get("OS") {
        for line in os.lines() {
            if let Some(v) = line.strip_prefix("PRETTY_NAME=") {
                info.os = v.trim().trim_matches('"').to_string();
            }
        }
    }
    info.lsblk = secs.get("LSBLK").cloned().unwrap_or_default();
    info.lsblk_tree = secs.get("LSBLKTREE").cloned().unwrap_or_default();
    Some(info)
}

fn parse_cpu_section(text: &str) -> Option<[u64; 8]> {
    text.lines()
        .find(|l| l.starts_with("cpu "))
        .and_then(parse_cpu)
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

struct MemInfo {
    total: u64,
    used: u64,
    percent: f32,
    swap_total: u64,
    swap_used: u64,
    swap_percent: f32,
}

fn parse_mem_section(mem: &str) -> MemInfo {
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
    let used = total.saturating_sub(available);
    let swap_used = swap_total.saturating_sub(swap_free);
    MemInfo {
        total,
        used,
        percent: if total > 0 {
            (used as f64 / total as f64 * 100.0) as f32
        } else {
            0.0
        },
        swap_total,
        swap_used,
        swap_percent: if swap_total > 0 {
            (swap_used as f64 / swap_total as f64 * 100.0) as f32
        } else {
            0.0
        },
    }
}

/// Parse one `/proc/[pid]/stat` line. `comm` may contain spaces and `)`, so
/// split at the *last* `)` and index the remaining fields from there.
fn parse_proc_stat_line(line: &str) -> Option<(u32, ProcSample)> {
    let open = line.find('(')?;
    let close = line.rfind(')')?;
    if close <= open {
        return None;
    }
    let pid: u32 = line[..open].trim().parse().ok()?;
    let name = line[open + 1..close].to_string();
    let rest: Vec<&str> = line[close + 1..].split_whitespace().collect();
    if rest.len() < 22 {
        return None;
    }
    // rest[0] is field 3 (state); utime/stime are fields 14/15, rss field 24.
    let utime: u64 = rest[11].parse().ok()?;
    let stime: u64 = rest[12].parse().ok()?;
    let rss: i64 = rest[21].parse().ok()?;
    Some((
        pid,
        ProcSample {
            ticks: utime.saturating_add(stime),
            rss_pages: rss.max(0) as u64,
            name,
        },
    ))
}

fn parse_proc_samples(text: &str) -> ProcSamples {
    let mut map = HashMap::new();
    for line in text.lines() {
        if let Some((pid, sample)) = parse_proc_stat_line(line) {
            map.insert(pid, sample);
        }
    }
    map
}

/// Parse `df -B1 -P` into the flat mount list.
fn parse_df(text: Option<&String>) -> Vec<DiskInfo> {
    let mut disks = Vec::new();
    let Some(df) = text else {
        return disks;
    };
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
        disks.push(DiskInfo {
            mount,
            used,
            total,
            percent,
        });
    }
    disks.truncate(16);
    disks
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
fn parse_net_map(text: &str) -> NetCounters {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_are_split_by_markers() {
        let out = "@@STAT@@\ncpu  1 2 3 4\n@@MEM@@\nMemTotal: 10 kB\n@@PWD@@\n/home/user\n";
        let secs = parse_sections(out);
        assert!(secs.get("STAT").unwrap().starts_with("cpu "));
        assert_eq!(secs.get("MEM").unwrap().trim(), "MemTotal: 10 kB");
        assert_eq!(secs.get("PWD").unwrap().trim(), "/home/user");
    }

    #[test]
    fn cpu_line_is_parsed_into_eight_fields() {
        let line = "cpu  10 2 3 4 5 6 7 8 9 10";
        let cpu = parse_cpu(line).unwrap();
        assert_eq!(cpu, [10, 2, 3, 4, 5, 6, 7, 8]);
        assert!(parse_cpu("cpu0 1 2 3 4").is_some());
        assert!(parse_cpu("cpu 1 2 3").is_none());
    }

    #[test]
    fn proc_stat_handles_comm_with_spaces_and_parens() {
        // pid (my (weird) proc) state ppid ... utime=100 stime=50 ... rss=2048
        let mut fields = vec!["S"; 22];
        fields[11] = "100"; // utime
        fields[12] = "50"; // stime
        fields[21] = "2048"; // rss
        let line = format!("1234 (my (weird) proc) {}", fields.join(" "));
        let (pid, sample) = parse_proc_stat_line(&line).unwrap();
        assert_eq!(pid, 1234);
        assert_eq!(sample.name, "my (weird) proc");
        assert_eq!(sample.ticks, 150);
        assert_eq!(sample.rss_pages, 2048);
        assert!(parse_proc_stat_line("garbage").is_none());
    }

    #[test]
    fn mem_section_reports_used_and_swap() {
        let mem = "MemTotal: 1000 kB\nMemAvailable: 400 kB\nSwapTotal: 500 kB\nSwapFree: 300 kB\n";
        let info = parse_mem_section(mem);
        assert_eq!(info.total, 1000 * 1024);
        assert_eq!(info.used, 600 * 1024);
        assert!((info.percent - 60.0).abs() < 0.01);
        assert_eq!(info.swap_total, 500 * 1024);
        assert_eq!(info.swap_used, 200 * 1024);
        assert!((info.swap_percent - 40.0).abs() < 0.01);
    }

    #[test]
    fn net_map_skips_loopback_and_parses_counters() {
        let text = "Inter-|   Receive                                                |  Transmit\n face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n    lo: 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16\n  eth0: 100 1 0 0 0 0 0 0 200 2 0 0 0 0 0 0\n";
        let map = parse_net_map(text);
        assert!(!map.contains_key("lo"));
        assert_eq!(map.get("eth0"), Some(&(100, 200)));
    }

    #[test]
    fn df_is_parsed_and_truncated() {
        let df = "Filesystem 1B-blocks Used Available Capacity Mounted on\n/dev/sda1 1000 400 600 40% /\n";
        let disks = parse_df(Some(&df.to_string()));
        assert_eq!(disks.len(), 1);
        assert_eq!(disks[0].mount, "/");
        assert_eq!(disks[0].used, 400);
    }

    /// The generated script must stay POSIX-sh compatible (dash on Debian) and
    /// emit every section the collector expects.
    #[cfg(target_os = "linux")]
    #[test]
    fn generated_script_runs_in_posix_sh() {
        let script = build_script(true, true, true);
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(&script)
            .output()
            .expect("sh should be available on Linux");
        let text = String::from_utf8_lossy(&out.stdout);
        let secs = parse_sections(&text);
        for key in [
            "STAT", "NET", "MEM", "UPTIME", "PROC", "DF", "HOST", "PAGESIZE", "PWD",
        ] {
            assert!(secs.contains_key(key), "missing section {key}");
        }
        assert!(secs["STAT"].lines().any(|l| l.starts_with("cpu ")));
        assert!(secs["MEM"].contains("MemTotal:"));
        assert!(parse_proc_samples(&secs["PROC"]).len() > 1);
    }
}
