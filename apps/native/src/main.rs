#![cfg_attr(windows, windows_subsystem = "windows")]

//! ssh-link 原生桌面端（egui，不依赖 webview）。
//!
//! 与 Web 版共用 `ssh_link_core`：同一份 hosts.enc、主密码、设置。
//! 覆盖功能：主机增删改、终端、SFTP 文件、系统监控、SSH 隧道、录屏、ADB、MCP。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod theme;
use base64::Engine;
use eframe::egui;
use ssh_link_core::adb::AdbDevice;
use ssh_link_core::{
    AuthMethod, ConnectionKind, FileEntry, HostConfig, McpServer, Metrics, SessionEvent,
    SessionManager, SessionStatus, Store, TunnelInfo, TunnelKind, TunnelManager, TunnelSpec,
};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

// ---------------------------------------------------------------------------
// 会话与录屏
// ---------------------------------------------------------------------------

struct Recording {
    started: Instant,
    events: Vec<(f64, String)>,
}

struct Term {
    id: String,
    name: String,
    status: SessionStatus,
    message: String,
    parser: vt100::Parser,
    grid: (u16, u16),
    recording: Option<Recording>,
}

impl Term {
    fn new(id: String, name: String, cols: u16, rows: u16) -> Self {
        let cols = cols.max(1);
        let rows = rows.max(1);
        Self {
            id,
            name,
            status: SessionStatus::Connecting,
            message: String::new(),
            parser: vt100::Parser::new(rows, cols, 2000),
            grid: (cols, rows),
            recording: None,
        }
    }
}

// ---------------------------------------------------------------------------
// 后台任务 → UI 的消息
// ---------------------------------------------------------------------------

enum Msg {
    Metrics(String, Result<Box<Metrics>, String>),
    Files(String, Result<Vec<FileEntry>, String>),
    FileOp(Result<(), String>),
    Tunnels(Vec<TunnelInfo>),
    TunnelOp(Result<String, String>),
    Adb(Vec<AdbDevice>),
}

// ---------------------------------------------------------------------------
// 对话框状态
// ---------------------------------------------------------------------------

#[derive(PartialEq, Clone, Copy)]
enum KindForm {
    Ssh,
    Serial,
    Adb,
}

#[derive(PartialEq, Clone, Copy)]
enum AuthForm {
    Agent,
    Password,
    Key,
}

struct HostEditor {
    /// 空表示新建。
    id: String,
    name: String,
    group: String,
    kind: KindForm,
    host: String,
    port: String,
    username: String,
    auth: AuthForm,
    password: String,
    key_path: String,
    serial_port: String,
    baud: String,
    adb_serial: String,
    error: String,
    keepalive: String,
}

impl HostEditor {
    fn from_host(host: &HostConfig) -> Self {
        let kind = match host.kind {
            ConnectionKind::Ssh => KindForm::Ssh,
            ConnectionKind::Serial => KindForm::Serial,
            ConnectionKind::Adb => KindForm::Adb,
        };
        let (auth, password, key_path) = match &host.auth {
            AuthMethod::Password { password } => {
                (AuthForm::Password, password.clone(), String::new())
            }
            AuthMethod::PrivateKey { key_path, .. } => {
                (AuthForm::Key, String::new(), key_path.clone())
            }
            AuthMethod::Agent => (AuthForm::Agent, String::new(), String::new()),
        };
        Self {
            id: host.id.clone(),
            name: host.name.clone(),
            group: host.group.clone(),
            kind,
            host: host.host.clone(),
            port: host.port.to_string(),
            username: host.username.clone(),
            auth,
            password,
            key_path,
            serial_port: host.serial_port.clone(),
            baud: host.baud_rate.to_string(),
            adb_serial: host.adb_serial.clone(),
            error: String::new(),
            keepalive: host.keepalive_interval.to_string(),
        }
    }

    fn blank() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            group: String::new(),
            kind: KindForm::Ssh,
            host: String::new(),
            port: "22".to_string(),
            username: "root".to_string(),
            auth: AuthForm::Agent,
            password: String::new(),
            key_path: String::new(),
            serial_port: String::new(),
            baud: "115200".to_string(),
            adb_serial: String::new(),
            error: String::new(),
            keepalive: "30".to_string(),
        }
    }

    fn to_host(&self) -> Result<HostConfig, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("请填写名称".to_string());
        }
        let kind = match self.kind {
            KindForm::Ssh => ConnectionKind::Ssh,
            KindForm::Serial => ConnectionKind::Serial,
            KindForm::Adb => ConnectionKind::Adb,
        };
        let auth = match self.kind {
            KindForm::Ssh => match self.auth {
                AuthForm::Agent => AuthMethod::Agent,
                AuthForm::Password => AuthMethod::Password {
                    password: self.password.clone(),
                },
                AuthForm::Key => AuthMethod::PrivateKey {
                    key_path: self.key_path.trim().to_string(),
                    passphrase: None,
                },
            },
            _ => AuthMethod::Agent,
        };
        let mut host = HostConfig {
            id: self.id.clone(),
            name: name.to_string(),
            group: self.group.trim().to_string(),
            kind,
            auth,
            serial_port: self.serial_port.trim().to_string(),
            baud_rate: self.baud.trim().parse().unwrap_or(115200),
            adb_serial: self.adb_serial.trim().to_string(),
            keepalive_interval: self.keepalive.trim().parse().unwrap_or(30),
            ..Default::default()
        };
        match self.kind {
            KindForm::Ssh => {
                if self.host.trim().is_empty() {
                    return Err("请填写主机地址".to_string());
                }
                if self.username.trim().is_empty() {
                    return Err("请填写用户名".to_string());
                }
                host.host = self.host.trim().to_string();
                host.port = self.port.trim().parse().unwrap_or(22);
                host.username = self.username.trim().to_string();
            }
            KindForm::Serial => {
                if host.serial_port.is_empty() {
                    return Err("请选择串口设备".to_string());
                }
            }
            KindForm::Adb => {
                if host.adb_serial.is_empty() {
                    return Err("请选择 ADB 设备".to_string());
                }
                host.serial_port = host.adb_serial.clone();
            }
        }
        Ok(host)
    }
}

struct FilesUi {
    path: String,
    entries: Vec<FileEntry>,
    loading: bool,
    error: String,
    /// 上传/下载用的本地路径输入。
    local_path: String,
    busy: bool,
}

impl Default for FilesUi {
    fn default() -> Self {
        Self {
            path: "/".to_string(),
            entries: Vec::new(),
            loading: false,
            error: String::new(),
            local_path: String::new(),
            busy: false,
        }
    }
}

struct TunnelsUi {
    open: bool,
    kind: TunnelKind,
    listen_host: String,
    listen_port: String,
    target_host: String,
    target_port: String,
    list: Vec<TunnelInfo>,
    error: String,
}

impl Default for TunnelsUi {
    fn default() -> Self {
        Self {
            open: false,
            kind: TunnelKind::Local,
            listen_host: "127.0.0.1".to_string(),
            listen_port: "8080".to_string(),
            target_host: "127.0.0.1".to_string(),
            target_port: "80".to_string(),
            list: Vec::new(),
            error: String::new(),
        }
    }
}

struct McpUi {
    open: bool,
    enabled: bool,
    running: bool,
    port: String,
    has_token: bool,
    until: i64,
    /// 刚签发、仅显示一次的令牌明文。
    fresh_token: Option<String>,
    error: String,
}

impl Default for McpUi {
    fn default() -> Self {
        Self {
            open: false,
            enabled: false,
            running: false,
            port: "8642".to_string(),
            has_token: false,
            until: 0,
            fresh_token: None,
            error: String::new(),
        }
    }
}

/// 「浏览…」选中的目标字段。
#[derive(PartialEq, Clone, Copy)]
enum DirTarget {
    Setup,
    Settings,
}

/// 内置目录选择器（不依赖系统原生对话框）。
struct DirPicker {
    target: DirTarget,
    path: PathBuf,
    dirs: Vec<PathBuf>,
    error: String,
}

impl DirPicker {
    fn new(target: DirTarget, start: PathBuf) -> Self {
        // 目标目录可能还不存在（新建数据目录），从最近的已存在祖先开始浏览。
        let mut path = start;
        while !path.exists() {
            match path.parent() {
                Some(parent) if parent != path => path = parent.to_path_buf(),
                _ => break,
            }
        }
        let mut picker = Self {
            target,
            path,
            dirs: Vec::new(),
            error: String::new(),
        };
        picker.reload();
        picker
    }

    fn reload(&mut self) {
        self.dirs.clear();
        self.error.clear();
        if !self.path.exists() {
            self.error = "该目录还不存在，确认后将自动创建".to_string();
            return;
        }
        match std::fs::read_dir(&self.path) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        self.dirs.push(path);
                    }
                }
                self.dirs.sort();
            }
            Err(e) => self.error = format!("无法读取目录：{e}"),
        }
    }

    fn navigate(&mut self, path: PathBuf) {
        self.path = path;
        self.reload();
    }
}

/// Windows 下的盘符列表（其它平台为空）。
fn drive_roots() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        let mut roots = Vec::new();
        for letter in b'A'..=b'Z' {
            let root = PathBuf::from(format!("{}:\\", letter as char));
            if root.exists() {
                roots.push(root);
            }
        }
        return roots;
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// 底部批量发送面板。
/// 录屏回放状态。
struct Playback {
    name: String,
    /// (相对时间秒, base64 数据)
    events: Vec<(f64, String)>,
    /// 已消费到的事件下标。
    cursor: usize,
    parser: vt100::Parser,
    /// 已推进的虚拟时间（秒）。
    elapsed: f64,
    duration: f64,
    playing: bool,
}

impl Playback {
    fn new(name: String, events: Vec<(f64, String)>) -> Self {
        let duration = events.last().map(|(t, _)| *t).unwrap_or(0.0);
        let mut pb = Self {
            name,
            events,
            cursor: 0,
            parser: vt100::Parser::new(30, 100, 0),
            elapsed: 0.0,
            duration,
            playing: true,
        };
        pb.rebuild();
        pb
    }

    /// 从 0 重建到当前时间点。
    fn rebuild(&mut self) {
        self.parser = vt100::Parser::new(30, 100, 0);
        self.cursor = 0;
        let target = self.elapsed;
        while self.cursor < self.events.len() && self.events[self.cursor].0 <= target {
            let data = &self.events[self.cursor].1;
            if let Ok(bytes) = B64.decode(data) {
                self.parser.process(&bytes);
            }
            self.cursor += 1;
        }
    }

    /// 推进虚拟时间。
    fn advance(&mut self, dt: f64) {
        if !self.playing {
            return;
        }
        self.elapsed = (self.elapsed + dt).min(self.duration);
        while self.cursor < self.events.len() && self.events[self.cursor].0 <= self.elapsed {
            let data = &self.events[self.cursor].1;
            if let Ok(bytes) = B64.decode(data) {
                self.parser.process(&bytes);
            }
            self.cursor += 1;
        }
        if self.elapsed >= self.duration {
            self.playing = false;
        }
    }

    /// 当前画面文本。
    fn screen_text(&self) -> String {
        let screen = self.parser.screen();
        let (rows, cols) = screen.size();
        let mut out = String::new();
        for row in 0..rows {
            let mut line = String::new();
            for col in 0..cols {
                if let Some(cell) = screen.cell(row, col) {
                    line.push_str(&cell.contents());
                } else {
                    line.push(' ');
                }
            }
            out.push_str(line.trim_end());
            out.push('\n');
        }
        out
    }
}

/// 发送面板的一页。
#[derive(Default)]
struct SendPage {
    content: String,
    /// 每条命令的进度：0 未发送 / 1 发送中 / 2 已完成。
    dots: Vec<u8>,
}

struct SendUi {
    pages: Vec<SendPage>,
    /// 当前页序号。
    active: usize,
    auto: bool,
    interval: String,
    hex: bool,
    /// 待发送队列与下一次发送时间。
    queue: Vec<usize>,
    next_at: Option<Instant>,
    error: String,
}

impl SendUi {
    /// 当前页。
    fn page(&self) -> &SendPage {
        &self.pages[self.active.min(self.pages.len().saturating_sub(1))]
    }

    /// 当前页（可变）。
    fn page_mut(&mut self) -> &mut SendPage {
        let idx = self.active.min(self.pages.len().saturating_sub(1));
        &mut self.pages[idx]
    }
}

impl Default for SendUi {
    fn default() -> Self {
        Self {
            pages: vec![SendPage::default()],
            active: 0,
            auto: false,
            interval: "1".to_string(),
            hex: false,
            queue: Vec::new(),
            next_at: None,
            error: String::new(),
        }
    }
}

/// 设置窗口的左侧分组（对齐 webview 版）。
/// 命令栏弹层：历史 / 快捷命令。
#[derive(PartialEq, Clone, Copy)]
enum CmdPopup {
    None,
    History,
    Quick,
}

#[derive(PartialEq, Clone, Copy)]
enum SettingsTab {
    Storage,
    General,
    Host,
    Ai,
    About,
}

// ---------------------------------------------------------------------------
// 应用
// ---------------------------------------------------------------------------

struct App {
    store: Arc<Store>,
    rt: Runtime,
    manager: SessionManager,
    tunnels: TunnelManager,
    mcp: McpServer,
    events: mpsc::UnboundedReceiver<SessionEvent>,
    ui_tx: mpsc::UnboundedSender<Msg>,
    ui_rx: mpsc::UnboundedReceiver<Msg>,

    hosts: Vec<HostConfig>,
    hosts_error: String,
    selected_host: Option<usize>,
    editor: Option<HostEditor>,

    locked: bool,
    /// 首次运行：还没有主密码，需要先设置（原生端可以独立完成初始化）。
    needs_setup: bool,
    data_dir_new: String,
    password: String,
    password2: String,
    unlock_error: String,

    /// 全部会话（多标签）。
    terms: Vec<Term>,
    /// 当前激活会话的 id（空串表示没有会话）。
    active_id: String,
    terminal_focused: bool,
    font_size: f32,
    /// 行高倍数（x100，100 = 1.0）。
    line_height: u32,
    /// 字间距（像素）。
    letter_spacing: f32,
    /// 终端字体族：true = 界面字体，false = 等宽。
    term_ui_font: bool,

    metrics: Option<Metrics>,
    metrics_pending: bool,

    files: FilesUi,
    tunnels_ui: TunnelsUi,
    mcp_ui: McpUi,
    adb_open: bool,
    adb_devices: Vec<AdbDevice>,

    show_settings: bool,
    data_dir_input: String,
    /// 非空时显示目录选择器窗口。
    dir_picker: Option<DirPicker>,
    status_line: String,
    /// 底部命令栏的输入。
    cmd_input: String,
    /// 主机面板搜索关键字。
    host_filter: String,
    /// 主题策略（跟随系统 / 深色 / 浅色）。
    theme_mode: theme::ThemeMode,
    /// 设置窗口当前分组。
    settings_tab: SettingsTab,
    /// 保活间隔输入。
    keepalive_input: String,
    /// 命令历史（最近 N 条）。
    cmd_history: Vec<String>,
    /// 命令栏当前打开的弹层。
    cmd_popup: CmdPopup,
    /// 当前强调色（#RRGGBB，空 = 默认）。
    accent_hex: String,
    /// 导入主机时的文件路径。
    import_path: String,
    /// 正在拖拽的主机 id（用于拖到分组）。
    drag_host: Option<String>,
    /// 快速连接弹窗是否打开。
    quick_open: bool,
    quick_host: String,
    quick_port: String,
    quick_user: String,
    quick_password: String,
    quick_error: String,
    /// 录屏列表窗口。
    show_recordings: bool,
    recordings: Vec<(String, String)>,
    /// 当前回放状态。
    playback: Option<Playback>,
    /// 终端选区起点（行, 列）。
    sel_start: Option<(u16, u16)>,
    /// 终端选区终点。
    sel_end: Option<(u16, u16)>,
    /// 目录面板的新建目录输入（None = 未开启）。
    new_dir_name: Option<String>,
    /// 目录面板的上传本地路径输入（None = 未开启）。
    upload_path: Option<String>,
    send: SendUi,
}

impl App {
    fn new() -> Self {
        let store = Arc::new(Store::new(config_dir()));
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("无法创建异步运行时");
        let (tx, rx) = mpsc::unbounded_channel::<SessionEvent>();
        let manager = SessionManager::new(tx);
        let (ui_tx, ui_rx) = mpsc::unbounded_channel::<Msg>();

        let view = store.settings_view();
        let font_size = view.font_size.max(9) as f32;
        let line_height = view.line_height.clamp(80, 200);
        let letter_spacing = view.letter_spacing.min(8) as f32;
        let term_ui_font = view.font_family.trim().eq_ignore_ascii_case("ui");
        // 应用自定义强调色
        theme::set_accent(theme::parse_hex(&view.accent));
        // 初始按设置里的策略决定；跟随系统时会在首帧由 ensure 与系统对齐。
        let mode = theme::ThemeMode::from_str(&view.theme_mode);
        theme::set_light(match mode {
            theme::ThemeMode::Light => true,
            theme::ThemeMode::Dark => false,
            theme::ThemeMode::System => false,
        });
        let locked = store.is_locked();
        // 未设置过主密码 → 先进「初始化」页，设置数据目录与主密码。
        let needs_setup = !store.has_password();
        let data_dir_new = view
            .data_dir
            .clone()
            .unwrap_or_else(|| config_dir().display().to_string());

        let mut app = Self {
            store,
            rt,
            manager,
            tunnels: TunnelManager::default(),
            mcp: McpServer::default(),
            events: rx,
            ui_tx,
            ui_rx,
            hosts: Vec::new(),
            hosts_error: String::new(),
            selected_host: None,
            editor: None,
            locked,
            needs_setup,
            data_dir_new,
            password: String::new(),
            password2: String::new(),
            unlock_error: String::new(),
            terms: Vec::new(),
            active_id: String::new(),
            terminal_focused: false,
            font_size,
            line_height,
            letter_spacing,
            term_ui_font,
            metrics: None,
            metrics_pending: false,
            files: FilesUi::default(),
            tunnels_ui: TunnelsUi::default(),
            mcp_ui: McpUi {
                enabled: view.mcp_enabled,
                port: view.mcp_port.to_string(),
                has_token: !view.mcp_token_hash.is_empty() && view.mcp_authorized_until > now_ms(),
                until: view.mcp_authorized_until,
                ..Default::default()
            },
            adb_open: false,
            adb_devices: Vec::new(),
            show_settings: false,
            data_dir_input: view.data_dir.clone().unwrap_or_default(),
            dir_picker: None,
            status_line: String::new(),
            cmd_input: String::new(),
            host_filter: String::new(),
            theme_mode: theme::ThemeMode::from_str(&view.theme_mode),
            settings_tab: SettingsTab::Storage,
            keepalive_input: view.keepalive_interval.to_string(),
            cmd_history: Vec::new(),
            cmd_popup: CmdPopup::None,
            accent_hex: view.accent.clone(),
            import_path: String::new(),
            drag_host: None,
            quick_open: false,
            quick_host: String::new(),
            quick_port: "22".to_string(),
            quick_user: "root".to_string(),
            quick_password: String::new(),
            quick_error: String::new(),
            show_recordings: false,
            recordings: Vec::new(),
            playback: None,
            sel_start: None,
            sel_end: None,
            new_dir_name: None,
            upload_path: None,
            send: SendUi::default(),
        };
        if !app.locked && !app.needs_setup {
            app.reload_hosts();
        }
        app
    }

    // --- 数据 ---------------------------------------------------------------

    /// 当前激活会话。
    fn active(&self) -> Option<&Term> {
        self.terms.iter().find(|t| t.id == self.active_id)
    }

    /// 当前激活会话（可变）。
    fn active_mut(&mut self) -> Option<&mut Term> {
        let id = self.active_id.clone();
        self.terms.iter_mut().find(|t| t.id == id)
    }

    /// 关闭指定会话并从列表移除。
    fn close_term(&mut self, id: &str) {
        self.manager.close(id);
        self.terms.retain(|t| t.id != id);
        if self.active_id == id {
            self.active_id = self.terms.last().map(|t| t.id.clone()).unwrap_or_default();
        }
    }

    /// 扫描数据目录 session/ 下的 .cast 文件。
    fn refresh_recordings(&mut self) {
        self.recordings.clear();
        let Some(dir) = self.store.data_dir() else {
            return;
        };
        let session_dir = std::path::Path::new(&dir).join("session");
        let Ok(entries) = std::fs::read_dir(&session_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("cast") {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                self.recordings.push((name, path.display().to_string()));
            }
        }
        self.recordings.sort_by(|a, b| b.0.cmp(&a.0));
    }

    /// 把当前主机导出成 JSON（写到数据目录）。
    fn export_hosts(&self) -> Result<String, String> {
        let dir = self
            .store
            .data_dir()
            .ok_or_else(|| "尚未设置数据目录".to_string())?;
        let hosts = self.store.load_hosts().map_err(|e| e.to_string())?;
        let json = serde_json::to_string_pretty(&hosts).map_err(|e| e.to_string())?;
        let path = std::path::Path::new(&dir).join(format!("hosts-export-{}.json", now_ms()));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, json).map_err(|e| e.to_string())?;
        Ok(path.display().to_string())
    }

    /// 从 JSON 文件导入主机（按 id 覆盖或新增），返回导入条数。
    fn import_hosts(&mut self) -> Result<usize, String> {
        let path = self.import_path.trim().to_string();
        if path.is_empty() {
            return Err("请填写导入文件路径".to_string());
        }
        let raw = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let hosts: Vec<HostConfig> = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let count = hosts.len();
        let mut errors = Vec::new();
        for mut host in hosts {
            // 没有 id 的条目补一个，避免覆盖已有条目
            if host.id.trim().is_empty() {
                host.id = format!("imported-{}", now_ms());
            }
            if let Err(e) = self.store.upsert(host) {
                errors.push(e.to_string());
            }
        }
        if !errors.is_empty() {
            return Err(errors.join("; "));
        }
        Ok(count)
    }

    /// 切换主题策略并持久化（同时写 theme，保证 Web 端一致）。
    fn set_theme_mode(&mut self, ctx: &egui::Context, mode: theme::ThemeMode) {
        self.theme_mode = mode;
        let mut view = self.store.settings_view();
        view.theme_mode = mode.as_str().to_string();
        view.theme = match mode {
            theme::ThemeMode::Light => "light".to_string(),
            theme::ThemeMode::Dark => "dark".to_string(),
            // 跟随系统时保留当前实际效果，Web 端仍按明暗两端处理
            theme::ThemeMode::System => {
                if theme::is_light() {
                    "light".to_string()
                } else {
                    "dark".to_string()
                }
            }
        };
        let _ = self.store.save_settings(view);
        // 立即见效
        let want_light = match mode {
            theme::ThemeMode::Light => true,
            theme::ThemeMode::Dark => false,
            theme::ThemeMode::System => !ctx.style().visuals.dark_mode,
        };
        theme::set_light(want_light);
        theme::apply(ctx);
    }

    fn reload_hosts(&mut self) {
        match self.store.load_hosts() {
            Ok(hosts) => {
                self.hosts = hosts;
                self.hosts_error.clear();
            }
            Err(e) => {
                self.hosts = Vec::new();
                self.hosts_error = format!("读取主机失败：{e}");
            }
        }
    }

    /// 首次运行：保存数据目录并设置主密码。
    fn try_setup(&mut self) {
        let password = self.password.trim().to_string();
        let confirm = self.password2.trim().to_string();
        if password.chars().count() < 4 {
            self.unlock_error = "密码至少需要 4 个字符".to_string();
            return;
        }
        if password != confirm {
            self.unlock_error = "两次输入的密码不一致".to_string();
            return;
        }
        // 先落数据目录，否则 hosts.enc 无处存放。
        let mut view = self.store.settings_view();
        let dir = self.data_dir_new.trim().to_string();
        if dir.is_empty() {
            self.unlock_error = "请选择数据保存位置".to_string();
            return;
        }
        std::fs::create_dir_all(&dir).ok();
        view.data_dir = Some(dir);
        if let Err(e) = self.store.save_settings(view) {
            self.unlock_error = format!("保存设置失败：{e}");
            return;
        }
        if let Err(e) = self.store.set_password(&password) {
            self.unlock_error = format!("设置密码失败：{e}");
            return;
        }
        self.needs_setup = false;
        self.password.clear();
        self.password2.clear();
        self.unlock_error.clear();
        self.data_dir_input = self.data_dir_new.clone();
        self.reload_hosts();
    }

    fn try_unlock(&mut self) {
        let password = self.password.clone();
        match self.store.unlock(&password) {
            Ok(true) => {
                self.locked = false;
                self.password.clear();
                self.unlock_error.clear();
                self.reload_hosts();
            }
            Ok(false) => self.unlock_error = "密码错误".to_string(),
            Err(e) => self.unlock_error = format!("解锁失败：{e}"),
        }
    }

    fn save_host(&mut self, host: HostConfig) {
        match self.store.upsert(host) {
            Ok(_) => {
                self.reload_hosts();
                self.editor = None;
                self.status_line = "主机已保存".to_string();
            }
            Err(e) => {
                if let Some(editor) = self.editor.as_mut() {
                    editor.error = format!("保存失败：{e}");
                }
            }
        }
    }

    fn delete_host(&mut self, id: &str) {
        match self.store.delete(id) {
            Ok(_) => {
                self.reload_hosts();
                self.selected_host = None;
                self.status_line = "主机已删除".to_string();
            }
            Err(e) => self.status_line = format!("删除失败：{e}"),
        }
    }

    // --- 会话 ---------------------------------------------------------------

    fn connect(&mut self, host: HostConfig, cols: u16, rows: u16) {
        let name = if host.name.trim().is_empty() {
            format!("{}@{}", host.username, host.host)
        } else {
            host.name.clone()
        };
        let (info, task) = self.manager.spawn(host, cols as u32, rows as u32);
        self.rt.spawn(task.run());
        let mut term = Term::new(info.id.clone(), name, cols, rows);
        term.status = info.status;
        self.active_id = info.id.clone();
        self.terms.push(term);
        self.terminal_focused = true;
        self.metrics = None;
        self.metrics_pending = false;
        self.files = FilesUi::default();
        self.status_line = "正在连接…".to_string();
    }

    fn disconnect(&mut self) {
        if self.active_id.is_empty() {
            return;
        }
        let id = self.active_id.clone();
        if let Some(term) = self.terms.iter_mut().find(|t| t.id == id) {
            term.status = SessionStatus::Closed;
            term.message = "已断开".to_string();
        }
        self.close_term(&id);
        self.metrics = None;
        self.status_line = "已断开".to_string();
    }

    fn pump_session_events(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                SessionEvent::Data { id, data } => {
                    if let Some(term) = self.terms.iter_mut().find(|t| t.id == id) {
                        if let Some(rec) = term.recording.as_mut() {
                            let t = rec.started.elapsed().as_secs_f64();
                            rec.events.push((t, B64.encode(&data)));
                        }
                        term.parser.process(&data);
                    }
                }
                SessionEvent::Status {
                    id,
                    status,
                    message,
                } => {
                    let is_active = id == self.active_id;
                    if let Some(term) = self.terms.iter_mut().find(|t| t.id == id) {
                        term.status = status;
                        term.message = message.clone();
                    }
                    if is_active {
                        self.status_line = message;
                    }
                }
                SessionEvent::Exit { id, code } => {
                    let text = match code {
                        Some(c) => format!("会话已结束（退出码 {c}）"),
                        None => "会话已结束".to_string(),
                    };
                    let is_active = id == self.active_id;
                    if let Some(term) = self.terms.iter_mut().find(|t| t.id == id) {
                        term.status = SessionStatus::Closed;
                        term.message = text.clone();
                    }
                    if is_active {
                        self.status_line = text;
                        self.metrics = None;
                    }
                }
                SessionEvent::Cwd { .. } => {}
            }
        }
    }

    fn pump_ui_msgs(&mut self) {
        while let Ok(msg) = self.ui_rx.try_recv() {
            match msg {
                Msg::Metrics(id, res) => {
                    self.metrics_pending = false;
                    let same = self.active().map(|t| t.id == id).unwrap_or(false);
                    if same {
                        match res {
                            Ok(m) => self.metrics = Some(*m),
                            Err(_) => self.metrics = None,
                        }
                    }
                }
                Msg::Files(path, res) => {
                    self.files.loading = false;
                    match res {
                        Ok(list) => {
                            self.files.path = path;
                            self.files.entries = list;
                            self.files.error.clear();
                        }
                        Err(e) => self.files.error = e,
                    }
                }
                Msg::FileOp(res) => {
                    self.files.busy = false;
                    if let Err(e) = res {
                        self.files.error = e;
                    } else {
                        self.refresh_files();
                    }
                }
                Msg::Tunnels(list) => self.tunnels_ui.list = list,
                Msg::TunnelOp(res) => match res {
                    Ok(msg) => {
                        self.tunnels_ui.error.clear();
                        self.status_line = msg;
                        self.refresh_tunnels();
                    }
                    Err(e) => self.tunnels_ui.error = e,
                },
                Msg::Adb(devices) => self.adb_devices = devices,
            }
        }
    }

    /// 连接状态下每 2 秒刷新一次系统信息。
    fn refresh_metrics_if_needed(&mut self) {
        let Some(term) = self.active() else {
            return;
        };
        if term.status != SessionStatus::Connected || self.metrics_pending {
            return;
        }
        let id = term.id.clone();
        let mgr = self.manager.clone();
        let tx = self.ui_tx.clone();
        self.metrics_pending = true;
        self.rt.spawn(async move {
            let res = mgr.metrics(&id).await.map(Box::new);
            let _ = tx.send(Msg::Metrics(id, res));
        });
    }

    // --- SFTP ---------------------------------------------------------------

    fn refresh_files(&mut self) {
        let Some(term) = self.active() else {
            return;
        };
        if term.status != SessionStatus::Connected {
            return;
        }
        let id = term.id.clone();
        let path = if self.files.path.is_empty() {
            "/".to_string()
        } else {
            self.files.path.clone()
        };
        let mgr = self.manager.clone();
        let tx = self.ui_tx.clone();
        self.files.loading = true;
        self.rt.spawn(async move {
            let res = mgr.sftp_list(&id, &path).await;
            let _ = tx.send(Msg::Files(path, res));
        });
    }

    fn open_dir(&mut self, path: String) {
        self.files.path = path;
        self.files.entries.clear();
        self.refresh_files();
    }

    fn go_parent(&mut self) {
        let path = self.files.path.trim_end_matches('/').to_string();
        if path.is_empty() {
            return;
        }
        let parent = match path.rfind('/') {
            Some(0) => "/".to_string(),
            Some(i) => path[..i].to_string(),
            None => "/".to_string(),
        };
        self.open_dir(parent);
    }

    fn sftp_delete(&mut self, entry: FileEntry) {
        let Some(term) = self.active() else {
            return;
        };
        let id = term.id.clone();
        let mgr = self.manager.clone();
        let tx = self.ui_tx.clone();
        self.files.busy = true;
        self.rt.spawn(async move {
            let res = mgr.sftp_delete(&id, &entry.path, entry.is_dir).await;
            let _ = tx.send(Msg::FileOp(res));
        });
    }

    fn sftp_mkdir(&mut self) {
        let Some(term) = self.active() else {
            return;
        };
        let name = self.files.local_path.trim().to_string();
        if name.is_empty() {
            self.files.error = "请在下方输入目录名".to_string();
            return;
        }
        let id = term.id.clone();
        let path = format!("{}/{}", self.files.path.trim_end_matches('/'), name);
        let mgr = self.manager.clone();
        let tx = self.ui_tx.clone();
        self.files.busy = true;
        self.rt.spawn(async move {
            let res = mgr.sftp_mkdir(&id, &path).await;
            let _ = tx.send(Msg::FileOp(res));
        });
    }

    fn sftp_download(&mut self, entry: FileEntry) {
        let Some(term) = self.active() else {
            return;
        };
        let target = self.files.local_path.trim().to_string();
        if target.is_empty() {
            self.files.error = "请先在下方填写本地保存路径".to_string();
            return;
        }
        let id = term.id.clone();
        let mgr = self.manager.clone();
        let tx = self.ui_tx.clone();
        self.files.busy = true;
        self.rt.spawn(async move {
            let res = mgr.sftp_read(&id, &entry.path).await.and_then(|data| {
                std::fs::write(&target, data).map_err(|e| format!("写入本地文件失败：{e}"))
            });
            let _ = tx.send(Msg::FileOp(res));
        });
    }

    fn sftp_upload(&mut self) {
        let Some(term) = self.active() else {
            return;
        };
        let local = self.files.local_path.trim().to_string();
        if local.is_empty() {
            self.files.error = "请先在下方填写本地文件路径".to_string();
            return;
        }
        let name = std::path::Path::new(&local)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "upload.bin".to_string());
        let remote = format!("{}/{}", self.files.path.trim_end_matches('/'), name);
        let id = term.id.clone();
        let mgr = self.manager.clone();
        let tx = self.ui_tx.clone();
        self.files.busy = true;
        self.rt.spawn(async move {
            let res = match std::fs::read(&local) {
                Ok(data) => mgr.sftp_write(&id, &remote, data).await,
                Err(e) => Err(format!("读取本地文件失败：{e}")),
            };
            let _ = tx.send(Msg::FileOp(res));
        });
    }

    // --- 隧道 ---------------------------------------------------------------

    fn refresh_tunnels(&mut self) {
        let Some(term) = self.active() else {
            return;
        };
        let id = term.id.clone();
        let tunnels = self.tunnels.clone();
        let tx = self.ui_tx.clone();
        self.rt.spawn(async move {
            let list = tunnels.list(Some(&id)).await;
            let _ = tx.send(Msg::Tunnels(list));
        });
    }

    fn start_tunnel(&mut self) {
        let Some(term) = self.active() else {
            self.tunnels_ui.error = "请先连接一个会话".to_string();
            return;
        };
        if term.status != SessionStatus::Connected {
            self.tunnels_ui.error = "会话尚未连接".to_string();
            return;
        }
        let Some(handle) = self.manager.ssh_handle(&term.id) else {
            self.tunnels_ui.error = "SSH 会话尚未就绪".to_string();
            return;
        };
        let spec = TunnelSpec {
            kind: self.tunnels_ui.kind,
            listen_host: self.tunnels_ui.listen_host.trim().to_string(),
            listen_port: self.tunnels_ui.listen_port.trim().parse().unwrap_or(0),
            target_host: self.tunnels_ui.target_host.trim().to_string(),
            target_port: self.tunnels_ui.target_port.trim().parse().unwrap_or(0),
        };
        let session_id = term.id.clone();
        let tunnels = self.tunnels.clone();
        let tx = self.ui_tx.clone();
        self.tunnels_ui.error.clear();
        self.rt.spawn(async move {
            let res = tunnels
                .start(&session_id, handle, spec)
                .await
                .map(|info| format!("隧道已启动：{}:{}", info.listen_host, info.listen_port));
            let _ = tx.send(Msg::TunnelOp(res));
        });
    }

    fn stop_tunnel(&mut self, id: String) {
        let tunnels = self.tunnels.clone();
        let tx = self.ui_tx.clone();
        self.rt.spawn(async move {
            tunnels.stop(&id).await;
            let _ = tx.send(Msg::TunnelOp(Ok("隧道已停止".to_string())));
        });
    }

    // --- ADB / MCP ----------------------------------------------------------

    fn refresh_adb(&mut self) {
        let tx = self.ui_tx.clone();
        self.rt.spawn(async move {
            let devices = tokio::task::spawn_blocking(ssh_link_core::adb::list_devices)
                .await
                .unwrap_or_default();
            let _ = tx.send(Msg::Adb(devices));
        });
    }

    fn mcp_toggle(&mut self, on: bool) {
        let mut view = self.store.settings_view();
        view.mcp_enabled = on;
        if let Ok(p) = self.mcp_ui.port.trim().parse::<u16>() {
            view.mcp_port = p;
        }
        let port = view.mcp_port;
        if let Err(e) = self.store.save_settings(view) {
            self.mcp_ui.error = format!("保存失败：{e}");
            return;
        }
        if on {
            if let Err(e) = self.mcp.start(self.store.clone(), port) {
                self.mcp_ui.error = format!("启动失败：{e}");
                return;
            }
        } else {
            self.mcp.stop();
        }
        self.mcp_ui.enabled = on;
        self.mcp_ui.running = self.mcp.is_running();
        self.mcp_ui.error.clear();
    }

    fn mcp_issue_token(&mut self, minutes: i64) {
        let Ok(token) = ssh_link_core::crypto::generate_token() else {
            self.mcp_ui.error = "生成令牌失败".to_string();
            return;
        };
        let mut view = self.store.settings_view();
        view.mcp_authorized_until = now_ms() + minutes * 60_000;
        view.mcp_token_hash = ssh_link_core::crypto::token_hash(&token);
        if let Err(e) = self.store.save_settings(view) {
            self.mcp_ui.error = format!("保存失败：{e}");
            return;
        }
        self.mcp_ui.until = now_ms() + minutes * 60_000;
        self.mcp_ui.has_token = true;
        self.mcp_ui.fresh_token = Some(token);
        self.mcp_ui.error.clear();
    }

    fn mcp_revoke(&mut self) {
        let mut view = self.store.settings_view();
        view.mcp_authorized_until = 0;
        view.mcp_token_hash = String::new();
        if let Err(e) = self.store.save_settings(view) {
            self.mcp_ui.error = format!("保存失败：{e}");
            return;
        }
        self.mcp_ui.until = 0;
        self.mcp_ui.has_token = false;
        self.mcp_ui.fresh_token = None;
    }

    // --- 录屏 ---------------------------------------------------------------

    fn toggle_recording(&mut self) {
        let store = self.store.clone();
        let Some(term) = self.active_mut() else {
            return;
        };
        if term.recording.is_some() {
            let Some(rec) = term.recording.take() else {
                return;
            };
            match save_recording(&store, &term.name, term.grid, &rec) {
                Ok(path) => self.status_line = format!("录屏已保存：{path}"),
                Err(e) => self.status_line = format!("保存录屏失败：{e}"),
            }
        } else {
            term.recording = Some(Recording {
                started: Instant::now(),
                events: Vec::new(),
            });
            self.status_line = "开始录屏".to_string();
        }
    }

    // --- 输入 ---------------------------------------------------------------

    fn send_bytes(&mut self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        let Some(term) = self.active() else {
            return;
        };
        if term.status != SessionStatus::Connected {
            return;
        }
        let id = term.id.clone();
        self.manager.write(&id, bytes);
    }

    fn handle_input(&mut self, ctx: &egui::Context) {
        if !self.terminal_focused {
            return;
        }
        // 有选区时 Ctrl+C 走「复制」
        let ctrl_c = ctx.input(|i| {
            i.modifiers.command
                && i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key {
                            key: egui::Key::C,
                            pressed: true,
                            ..
                        }
                    )
                })
        });
        if ctrl_c && self.sel_start.is_some() {
            if let Some(text) = selected_text(self.active(), self.sel_start, self.sel_end) {
                ctx.output_mut(|o| o.copied_text = text);
            }
            self.sel_start = None;
            self.sel_end = None;
            return;
        }

        let events = ctx.input(|i| i.events.clone());
        if events.is_empty() {
            return;
        }
        let mut out = Vec::new();
        for event in events {
            match event {
                egui::Event::Paste(text) => out.extend_from_slice(text.as_bytes()),
                egui::Event::Text(t) => out.extend_from_slice(t.as_bytes()),
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => out.extend_from_slice(&key_bytes(key, modifiers)),
                _ => {}
            }
        }
        self.send_bytes(out);
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn save_recording(
    store: &Store,
    name: &str,
    grid: (u16, u16),
    rec: &Recording,
) -> Result<String, String> {
    let dir = store
        .data_dir()
        .ok_or_else(|| "未设置数据目录".to_string())?;
    let dir = PathBuf::from(dir).join("session");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建目录失败：{e}"))?;

    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let path = dir.join(format!("{safe}-{}.cast", now_ms()));

    let mut lines = vec![format!(
        "{{\"version\":2,\"width\":{},\"height\":{},\"title\":\"{}\"}}",
        grid.0,
        grid.1,
        name.replace('"', "'")
    )];
    for (t, data) in &rec.events {
        lines.push(format!("[{t:.3},\"o\",\"{data}\"]"));
    }
    std::fs::write(&path, lines.join("\n")).map_err(|e| format!("写入失败：{e}"))?;
    Ok(path.display().to_string())
}

// ---------------------------------------------------------------------------
// 界面
// ---------------------------------------------------------------------------

impl App {
    fn setup_screen(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(56.0);
                ui.vertical_centered(|ui| {
                    egui::Frame::none()
                        .fill(theme::bg_panel())
                        .stroke(egui::Stroke::new(1.0_f32, theme::border_subtle()))
                        .rounding(egui::Rounding::same(14.0))
                        .inner_margin(egui::Margin::same(30.0))
                        .show(ui, |ui| {
                            ui.set_width(520.0);

                            // 品牌行：闪电 + 名称
                            ui.horizontal(|ui| {
                                let (icon, _) = ui.allocate_exact_size(
                                    egui::vec2(16.0, 16.0),
                                    egui::Sense::hover(),
                                );
                                draw_bolt(ui.painter(), icon, theme::accent());
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new("SSH LINK")
                                        .size(15.0)
                                        .strong()
                                        .color(theme::accent()),
                                );
                            });
                            ui.add_space(20.0);

                            ui.label(egui::RichText::new("设置主密码").size(18.0).strong());
                            ui.add_space(10.0);
                            ui.label(
                                egui::RichText::new(
                                    "主机信息（地址、用户名、密码）将用该密码派生的密钥加密保存。",
                                )
                                .size(12.0)
                                .color(theme::text_dim()),
                            );
                            ui.label(
                                egui::RichText::new(
                                    "密码不会被保存，请务必牢记；忘记密码将无法恢复已保存的主机。",
                                )
                                .size(12.0)
                                .color(theme::text_dim()),
                            );

                            ui.add_space(18.0);
                            field_caption(ui, "数据目录");
                            ui.horizontal(|ui| {
                                let w = (ui.available_width() - 84.0).max(160.0);
                                text_field(ui, &mut self.data_dir_new, "", w, 32.0, false);
                                ui.add_space(6.0);
                                if secondary_button(ui, "浏览…", 72.0).clicked() {
                                    let start = PathBuf::from(self.data_dir_new.trim());
                                    self.dir_picker = Some(DirPicker::new(DirTarget::Setup, start));
                                }
                            });
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(
                                    "hosts.enc 会保存在此目录；首次使用会自动创建。",
                                )
                                .size(11.0)
                                .color(theme::text_dim()),
                            );

                            ui.add_space(14.0);
                            field_caption(ui, "主密码");
                            let full = ui.available_width();
                            text_field(ui, &mut self.password, "至少 4 个字符", full, 32.0, true);

                            ui.add_space(14.0);
                            field_caption(ui, "确认密码");
                            let full2 = ui.available_width();
                            text_field(ui, &mut self.password2, "再次输入", full2, 32.0, true);

                            if !self.unlock_error.is_empty() {
                                ui.add_space(10.0);
                                ui.label(
                                    egui::RichText::new(self.unlock_error.as_str())
                                        .size(12.0)
                                        .color(theme::danger()),
                                );
                            }

                            ui.add_space(20.0);
                            let width = ui.available_width();
                            let btn = egui::Button::new(
                                egui::RichText::new("设置并继续")
                                    .size(13.0)
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(theme::accent())
                            .rounding(egui::Rounding::same(6.0));
                            if ui.add_sized([width, 36.0], btn).clicked() {
                                self.try_setup();
                            }
                        });
                });
            });
        });
    }

    fn unlock_screen(&mut self, ctx: &egui::Context) {
        if self.needs_setup {
            self.setup_screen(ctx);
            return;
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(72.0);
            ui.vertical_centered(|ui| {
                egui::Frame::none()
                    .fill(theme::bg_panel())
                    .stroke(egui::Stroke::new(1.0_f32, theme::border_subtle()))
                    .rounding(egui::Rounding::same(14.0))
                    .inner_margin(egui::Margin::same(30.0))
                    .show(ui, |ui| {
                        ui.set_width(420.0);
                        ui.horizontal(|ui| {
                            let (icon, _) = ui
                                .allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                            draw_bolt(ui.painter(), icon, theme::accent());
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new("SSH LINK")
                                    .size(15.0)
                                    .strong()
                                    .color(theme::accent()),
                            );
                        });
                        ui.add_space(20.0);
                        ui.label(egui::RichText::new("输入主密码").size(18.0).strong());
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new("解锁后即可读取加密保存的主机列表。")
                                .size(12.0)
                                .color(theme::text_dim()),
                        );
                        ui.add_space(18.0);
                        field_caption(ui, "主密码");
                        let unlock_w = ui.available_width();
                        let resp =
                            text_field(ui, &mut self.password, "主密码", unlock_w, 32.0, true);
                        let entered =
                            resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

                        if !self.unlock_error.is_empty() {
                            ui.add_space(10.0);
                            ui.label(
                                egui::RichText::new(self.unlock_error.as_str())
                                    .size(12.0)
                                    .color(theme::danger()),
                            );
                        }

                        ui.add_space(20.0);
                        let width = ui.available_width();
                        let btn = egui::Button::new(
                            egui::RichText::new("解锁")
                                .size(13.0)
                                .color(egui::Color32::WHITE),
                        )
                        .fill(theme::accent())
                        .rounding(egui::Rounding::same(6.0));
                        let clicked = ui.add_sized([width, 36.0], btn).clicked();
                        if entered || clicked {
                            self.try_unlock();
                        }
                    });
            });
        });
    }

    /// 顶栏（.topbar，44px）：三色窗点 + 品牌 + 副标题，右侧功能图标。
    fn chrome(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, theme::bg_elev());
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            egui::Stroke::new(1.0_f32, theme::border()),
        );

        let drag = ui.interact(
            rect,
            egui::Id::new("chrome_drag"),
            egui::Sense::click_and_drag(),
        );
        if drag.drag_started() || drag.dragged() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        }

        ui.horizontal_centered(|ui| {
            ui.add_space(14.0);
            let close = window_dot(ui, egui::Color32::from_rgb(0xff, 0x5f, 0x57), "关闭");
            let min = window_dot(ui, egui::Color32::from_rgb(0xfe, 0xbc, 0x2e), "最小化");
            let max = window_dot(ui, egui::Color32::from_rgb(0x28, 0xc8, 0x40), "全屏");
            if close.clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            if min.clicked() {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
            if max.clicked() {
                let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            }

            ui.add_space(12.0);
            let (icon, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            draw_bolt(ui.painter(), icon, theme::accent());
            ui.add_space(6.0);
            ui.label(egui::RichText::new("SSH LINK").size(13.5).strong());
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new("VPS 远程终端 · 串口")
                    .size(11.5)
                    .color(theme::text_dim()),
            );

            if !(self.needs_setup || self.locked) {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(12.0);
                    if head_icon(ui, "⚙", "设置").clicked() {
                        self.show_settings = !self.show_settings;
                    }
                    let bell = head_icon(ui, "🔔", "通知");
                    if bell.clicked() {
                        self.status_line = "暂无通知".to_string();
                    }
                    let light = theme::is_light();
                    let (icon_rect, icon_resp) =
                        ui.allocate_exact_size(egui::vec2(22.0, 20.0), egui::Sense::click());
                    if icon_resp.hovered() {
                        ui.painter().rect_filled(
                            icon_rect,
                            egui::Rounding::same(5.0),
                            theme::bg_elev_2(),
                        );
                    }
                    draw_theme_icon(
                        ui.painter(),
                        icon_rect,
                        light,
                        if icon_resp.hovered() {
                            theme::text()
                        } else {
                            theme::text_dim()
                        },
                    );
                    if icon_resp.on_hover_text("切换主题").clicked() {
                        let next = if light {
                            theme::ThemeMode::Dark
                        } else {
                            theme::ThemeMode::Light
                        };
                        self.set_theme_mode(ui.ctx(), next);
                    }
                    if head_icon(ui, "▶", "快速连接").clicked() {
                        self.quick_open = true;
                    }
                });
            }
        });
    }

    /// 会话标签栏：多标签可切换 / 关闭，右侧工具条。
    fn tab_bar(&mut self, ui: &mut egui::Ui) {
        let connected = self
            .active()
            .map(|t| t.status == SessionStatus::Connected)
            .unwrap_or(false);
        let recording = self
            .active()
            .map(|t| t.recording.is_some())
            .unwrap_or(false);

        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, theme::bg_elev());
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            egui::Stroke::new(1.0_f32, theme::border()),
        );

        let mut switch_to: Option<String> = None;
        let mut close_id: Option<String> = None;

        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            egui::ScrollArea::horizontal()
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        if self.terms.is_empty() {
                            ui.add_space(12.0);
                            ui.label(
                                egui::RichText::new("未连接")
                                    .size(12.0)
                                    .color(theme::text_dim()),
                            );
                        }
                        let active_id = self.active_id.clone();
                        for term in &self.terms {
                            let is_active = term.id == active_id;
                            let name = term.name.clone();
                            let id = term.id.clone();
                            let dot = status_color(term.status);
                            let tab = egui::Frame::none()
                                .fill(if is_active {
                                    theme::bg()
                                } else {
                                    egui::Color32::TRANSPARENT
                                })
                                .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 7.0;
                                        ui.label(egui::RichText::new("●").size(8.0).color(dot));
                                        ui.label(egui::RichText::new(name).size(12.5).color(
                                            if is_active {
                                                theme::text()
                                            } else {
                                                theme::text_dim()
                                            },
                                        ));
                                    });
                                });
                            let tab_rect = tab.response.rect;
                            let resp = ui.interact(
                                tab_rect,
                                egui::Id::new(("tab", id.clone())),
                                egui::Sense::click(),
                            );
                            if resp.clicked() {
                                switch_to = Some(id.clone());
                            }
                            if is_active {
                                ui.painter().hline(
                                    tab_rect.x_range(),
                                    tab_rect.top() + 1.0,
                                    egui::Stroke::new(2.0_f32, theme::accent()),
                                );
                            }
                            ui.painter().vline(
                                tab_rect.right(),
                                tab_rect.y_range(),
                                egui::Stroke::new(1.0_f32, theme::border_subtle()),
                            );
                            // 关闭按钮
                            let close_rect = egui::Rect::from_center_size(
                                egui::pos2(tab_rect.right() - 12.0, tab_rect.center().y),
                                egui::vec2(14.0, 14.0),
                            );
                            let close_resp = ui.interact(
                                close_rect,
                                egui::Id::new(("tab-close", id.clone())),
                                egui::Sense::click(),
                            );
                            ui.painter().text(
                                close_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "×",
                                egui::FontId::proportional(12.0),
                                if close_resp.hovered() {
                                    theme::danger()
                                } else {
                                    theme::text_dim()
                                },
                            );
                            if close_resp.clicked() {
                                close_id = Some(id.clone());
                            }
                        }
                    });
                });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add_space(8.0);
                if tool_button(ui, "断开", connected).clicked() {
                    self.disconnect();
                }
                if tool_button(ui, if recording { "停止" } else { "录屏" }, connected).clicked()
                {
                    self.toggle_recording();
                }
                if tool_button(ui, "MCP", true).clicked() {
                    self.show_settings = true;
                    self.settings_tab = SettingsTab::Ai;
                }
                if tool_button(ui, "ADB", true).clicked() {
                    self.adb_open = !self.adb_open;
                    self.refresh_adb();
                }
                if tool_button(ui, "隧道", connected).clicked() {
                    self.tunnels_ui.open = !self.tunnels_ui.open;
                    self.refresh_tunnels();
                }
                if tool_button(ui, "目录", connected).clicked() {
                    self.refresh_files();
                }
            });
        });

        if let Some(id) = switch_to {
            self.active_id = id;
            self.files = FilesUi::default();
            self.metrics = None;
            self.metrics_pending = false;
            self.refresh_files();
        }
        if let Some(id) = close_id {
            self.close_term(&id);
        }
    }

    /// 当前页的待发送命令（忽略空行）。
    fn send_commands(&self) -> Vec<String> {
        self.send
            .page()
            .content
            .split('\n')
            .map(|l| l.replace('\r', ""))
            .filter(|l| !l.trim().is_empty())
            .collect()
    }

    /// 点击「发送」：把当前页未发送的命令排进队列。
    fn start_send(&mut self) {
        let connected = self
            .active()
            .map(|t| t.status == SessionStatus::Connected)
            .unwrap_or(false);
        if !connected {
            self.send.error = "请先连接一个会话".to_string();
            return;
        }
        self.send.error.clear();

        if self.send.hex {
            let raw = self.send.page().content.clone();
            let cleaned: String = raw.chars().filter(|c| c.is_ascii_hexdigit()).collect();
            match hex_to_bytes(&cleaned) {
                Ok(bytes) => {
                    self.send_bytes(bytes);
                    let n = self.send_commands().len().max(1);
                    self.send.page_mut().dots = vec![2; n];
                }
                Err(e) => self.send.error = e,
            }
            return;
        }

        let commands = self.send_commands();
        if commands.is_empty() {
            self.send.error = "没有可发送的命令".to_string();
            return;
        }
        if self.send.page().dots.len() != commands.len() {
            self.send.page_mut().dots = vec![0; commands.len()];
        }
        let mut queue = Vec::new();
        for (i, _) in commands.iter().enumerate() {
            if self.send.page().dots.get(i).copied().unwrap_or(0) != 2 {
                queue.push(i);
            }
        }
        if queue.is_empty() {
            // 全部发过一轮：重置后重发
            self.send.page_mut().dots = vec![0; commands.len()];
            queue = (0..commands.len()).collect();
        }
        self.send.queue = queue;
        self.send.next_at = Some(Instant::now());
    }

    /// 按间隔把队列里的命令逐条发出。
    fn pump_send_queue(&mut self) {
        let Some(next_at) = self.send.next_at else {
            return;
        };
        if Instant::now() < next_at {
            return;
        }
        let Some(index) = self.send.queue.first().copied() else {
            self.send.next_at = None;
            return;
        };
        let commands = self.send_commands();
        let Some(cmd) = commands.get(index).cloned() else {
            self.send.queue.clear();
            self.send.next_at = None;
            return;
        };
        self.send.queue.remove(0);
        if let Some(slot) = self.send.page_mut().dots.get_mut(index) {
            *slot = 2;
        }
        self.send_bytes(format!("{cmd}\r").into_bytes());
        if self.send.queue.is_empty() {
            self.send.next_at = None;
        } else {
            let secs = self
                .send
                .interval
                .trim()
                .parse::<f32>()
                .unwrap_or(1.0)
                .max(0.1);
            self.send.next_at = Some(Instant::now() + Duration::from_secs_f32(secs));
        }
    }

    /// 发送面板（.send-panel）：控制行 + 页签 + 编辑区。
    fn send_panel(&mut self, ui: &mut egui::Ui) {
        let connected = self
            .active()
            .map(|t| t.status == SessionStatus::Connected)
            .unwrap_or(false);
        ui.painter()
            .rect_filled(ui.max_rect(), 0.0, theme::bg_elev());
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.max_rect().top() + 0.5,
            egui::Stroke::new(1.0_f32, theme::border()),
        );

        // ---- 控制行 ----
        let mut add_page = false;
        let mut clear_page = false;
        let mut switch_page: Option<usize> = None;
        let mut close_page: Option<usize> = None;

        egui::Frame::none()
            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if segment(ui, !self.send.auto, "手动").clicked() {
                        self.send.auto = false;
                    }
                    if segment(ui, self.send.auto, "自动").clicked() {
                        self.send.auto = true;
                    }
                    ui.add_space(10.0);
                    if segment(ui, !self.send.hex, "文本").clicked() {
                        self.send.hex = false;
                    }
                    if segment(ui, self.send.hex, "Hex").clicked() {
                        self.send.hex = true;
                    }
                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new("间隔")
                            .size(11.5)
                            .color(theme::text_dim()),
                    );
                    text_field(ui, &mut self.send.interval, "1", 46.0, 24.0, false);
                    ui.label(egui::RichText::new("s").size(11.5).color(theme::text_dim()));
                    ui.add_space(8.0);
                    let send = egui::Button::new(
                        egui::RichText::new("发送")
                            .size(12.0)
                            .color(egui::Color32::WHITE),
                    )
                    .fill(theme::accent())
                    .rounding(egui::Rounding::same(6.0));
                    if ui.add_enabled(connected, send).clicked() {
                        self.start_send();
                    }
                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new(format!("目标: 第{}页", self.send.active + 1))
                            .size(11.5)
                            .color(theme::text_dim()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(4.0);
                        let commands = self.send_commands().len();
                        let done = self.send.page().dots.iter().filter(|d| **d == 2).count();
                        ui.label(
                            egui::RichText::new(format!("{done}/{commands} 行"))
                                .size(11.0)
                                .color(theme::text_dim()),
                        );
                        if !self.send.error.is_empty() {
                            ui.colored_label(theme::danger(), self.send.error.as_str());
                        }
                    });
                });
            });

        // ---- 页签行 ----
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            for i in 0..self.send.pages.len() {
                let is_active = i == self.send.active;
                let tab = egui::Frame::none()
                    .fill(if is_active {
                        theme::bg()
                    } else {
                        theme::bg_elev_2()
                    })
                    .stroke(egui::Stroke::new(1.0_f32, theme::border_subtle()))
                    .rounding(egui::Rounding {
                        nw: 7.0,
                        ne: 7.0,
                        sw: 0.0,
                        se: 0.0,
                    })
                    .inner_margin(egui::Margin::symmetric(10.0, 4.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            ui.label(
                                egui::RichText::new(format!("第{}页", i + 1))
                                    .size(12.0)
                                    .color(if is_active {
                                        theme::text()
                                    } else {
                                        theme::text_dim()
                                    }),
                            );
                            if self.send.pages.len() > 1 {
                                ui.label(
                                    egui::RichText::new("×").size(11.0).color(theme::text_dim()),
                                );
                            }
                        });
                    })
                    .response
                    .interact(egui::Sense::click());
                if tab.clicked() {
                    switch_page = Some(i);
                }
                if tab.secondary_clicked() && self.send.pages.len() > 1 {
                    close_page = Some(i);
                }
            }
            if ui
                .add(egui::Button::new(egui::RichText::new("+").size(12.0)).frame(false))
                .on_hover_text("新建页")
                .clicked()
            {
                add_page = true;
            }
            if ui
                .add(egui::Button::new(egui::RichText::new("清空").size(11.5)).frame(false))
                .clicked()
            {
                clear_page = true;
            }
        });

        if add_page {
            self.send.pages.push(SendPage::default());
            self.send.active = self.send.pages.len() - 1;
            self.send.queue.clear();
            self.send.next_at = None;
        }
        if clear_page {
            self.send.page_mut().content.clear();
            self.send.page_mut().dots.clear();
            self.send.queue.clear();
            self.send.next_at = None;
        }
        if let Some(i) = switch_page {
            self.send.active = i;
            self.send.queue.clear();
            self.send.next_at = None;
        }
        if let Some(i) = close_page {
            self.send.pages.remove(i);
            if self.send.active >= self.send.pages.len() {
                self.send.active = self.send.pages.len().saturating_sub(1);
            }
            self.send.queue.clear();
            self.send.next_at = None;
        }

        // ---- 编辑区（行首进度点） ----
        let commands_len = self.send_commands().len();
        if self.send.page().dots.len() != commands_len {
            self.send.page_mut().dots = vec![0; commands_len];
        }
        let content_snapshot = self.send.page().content.clone();
        let rows: Vec<Option<usize>> = {
            let mut out = Vec::new();
            let mut command = 0usize;
            for raw in content_snapshot.split('\n') {
                if raw.replace('\r', "").trim().is_empty() {
                    out.push(None);
                } else {
                    out.push(Some(command));
                    command += 1;
                }
            }
            out
        };
        let dot_colors: Vec<egui::Color32> = rows
            .iter()
            .map(
                |command| match command.and_then(|c| self.send.page().dots.get(c)).copied() {
                    Some(2) => theme::green(),
                    Some(1) => theme::yellow(),
                    _ => theme::text_dim(),
                },
            )
            .collect();

        egui::Frame::none()
            .inner_margin(egui::Margin {
                left: 8.0,
                right: 8.0,
                top: 0.0,
                bottom: 6.0,
            })
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for color in &dot_colors {
                            let (rect, _) = ui
                                .allocate_exact_size(egui::vec2(10.0, 18.0), egui::Sense::hover());
                            ui.painter().circle_filled(rect.center(), 2.5, *color);
                        }
                    });
                    let mut content = content_snapshot;
                    if ui
                        .add(
                            egui::TextEdit::multiline(&mut content)
                                .desired_rows(6)
                                .desired_width(f32::INFINITY)
                                .margin(egui::Margin::symmetric(6.0, 4.0))
                                .hint_text("每行一条命令，发送时自动补回车。"),
                        )
                        .changed()
                    {
                        self.send.page_mut().content = content;
                    }
                });
            });
    }

    fn command_bar(&mut self, ui: &mut egui::Ui) {
        let connected = self
            .active()
            .map(|t| t.status == SessionStatus::Connected)
            .unwrap_or(false);
        ui.painter()
            .rect_filled(ui.max_rect(), 0.0, theme::bg_elev());
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.max_rect().top() + 0.5,
            egui::Stroke::new(1.0_f32, theme::border()),
        );
        ui.horizontal_centered(|ui| {
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new("$")
                    .monospace()
                    .size(13.0)
                    .strong()
                    .color(theme::green()),
            );
            let hint = if connected {
                "输入命令，Enter 执行（↑↓ 浏览历史）"
            } else {
                "连接后可在此输入命令"
            };
            let resp = ui.add_enabled(
                connected,
                egui::TextEdit::singleline(&mut self.cmd_input)
                    .hint_text(hint)
                    .margin(egui::Margin::symmetric(10.0, 6.0))
                    .desired_width(f32::INFINITY),
            );
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if enter {
                let cmd = self.cmd_input.trim().to_string();
                self.cmd_input.clear();
                if !cmd.is_empty() {
                    self.send_bytes(format!("{cmd}\r").into_bytes());
                    if self.cmd_history.last() != Some(&cmd) {
                        self.cmd_history.push(cmd);
                        if self.cmd_history.len() > 100 {
                            self.cmd_history.remove(0);
                        }
                    }
                }
                resp.request_focus();
            }
            ui.add_space(4.0);
            if tool_button(ui, "历史", true).clicked() {
                self.cmd_popup = if self.cmd_popup == CmdPopup::History {
                    CmdPopup::None
                } else {
                    CmdPopup::History
                };
            }
            if tool_button(ui, "快捷", true).clicked() {
                self.cmd_popup = if self.cmd_popup == CmdPopup::Quick {
                    CmdPopup::None
                } else {
                    CmdPopup::Quick
                };
            }
            ui.add_space(8.0);
        });
    }

    /// 快速连接弹窗：填完直接连，不落主机列表。
    fn quick_connect_window(&mut self, ctx: &egui::Context) {
        if !self.quick_open {
            return;
        }
        let mut open = true;
        let mut connect = false;
        dim_background(ctx, "quick");
        egui::Window::new("快速连接")
            .open(&mut open)
            .order(egui::Order::Foreground)
            .resizable(false)
            .default_width(420.0)
            .frame(
                egui::Frame::none()
                    .fill(theme::bg_panel())
                    .stroke(egui::Stroke::new(1.0_f32, theme::border()))
                    .rounding(egui::Rounding::same(theme::radius()))
                    .inner_margin(egui::Margin::same(16.0)),
            )
            .show(ctx, |ui| {
                field_caption(ui, "主机");
                let w = ui.available_width();
                text_field(ui, &mut self.quick_host, "IP 或域名", w, 28.0, false);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        field_caption(ui, "端口");
                        text_field(ui, &mut self.quick_port, "22", 80.0, 28.0, false);
                    });
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        field_caption(ui, "用户名");
                        text_field(ui, &mut self.quick_user, "root", 150.0, 28.0, false);
                    });
                });
                ui.add_space(8.0);
                field_caption(ui, "密码（留空走 ssh-agent）");
                let w2 = ui.available_width();
                text_field(ui, &mut self.quick_password, "密码", w2, 28.0, true);

                if !self.quick_error.is_empty() {
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(self.quick_error.as_str())
                            .size(12.0)
                            .color(theme::danger()),
                    );
                }
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_button(ui, "连接", 84.0, 28.0).clicked() {
                            connect = true;
                        }
                        ui.add_space(8.0);
                        if secondary_button(ui, "取消", 72.0).clicked() {
                            self.quick_open = false;
                        }
                    });
                });
            });

        if connect {
            let host = self.quick_host.trim().to_string();
            if host.is_empty() {
                self.quick_error = "请填写主机地址".to_string();
            } else {
                let auth = if self.quick_password.trim().is_empty() {
                    AuthMethod::Agent
                } else {
                    AuthMethod::Password {
                        password: self.quick_password.clone(),
                    }
                };
                let cfg = HostConfig {
                    name: format!("{}@{}", self.quick_user.trim(), host),
                    host,
                    port: self.quick_port.trim().parse().unwrap_or(22),
                    username: self.quick_user.trim().to_string(),
                    auth,
                    ..Default::default()
                };
                self.quick_open = false;
                self.quick_password.clear();
                self.connect(cfg, 100, 30);
            }
        }
        if !open {
            self.quick_open = false;
        }
    }

    /// 录屏文件列表。
    fn recordings_window(&mut self, ctx: &egui::Context) {
        if !self.show_recordings {
            return;
        }
        let mut open = true;
        let mut play: Option<(String, String)> = None;
        let mut refresh = false;
        dim_background(ctx, "recordings");
        egui::Window::new("录屏回放")
            .open(&mut open)
            .order(egui::Order::Foreground)
            .resizable(false)
            .default_width(480.0)
            .frame(
                egui::Frame::none()
                    .fill(theme::bg_panel())
                    .stroke(egui::Stroke::new(1.0_f32, theme::border()))
                    .rounding(egui::Rounding::same(theme::radius()))
                    .inner_margin(egui::Margin::same(16.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("数据目录 session/ 下的 .cast 文件")
                            .size(11.5)
                            .color(theme::text_dim()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if toolbar_text(ui, "刷新").clicked() {
                            refresh = true;
                        }
                    });
                });
                ui.separator();
                if self.recordings.is_empty() {
                    ui.add_space(10.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new("暂无录屏文件")
                                .size(12.0)
                                .color(theme::text_dim()),
                        );
                    });
                    ui.add_space(10.0);
                }
                egui::ScrollArea::vertical()
                    .max_height(240.0)
                    .show(ui, |ui| {
                        for (name, path) in &self.recordings {
                            let row = egui::Frame::none()
                                .rounding(egui::Rounding::same(5.0))
                                .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(name.as_str())
                                                .size(12.0)
                                                .color(theme::text()),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            egui::RichText::new("播放").size(11.5),
                                                        )
                                                        .frame(false),
                                                    )
                                                    .clicked()
                                                {
                                                    play = Some((name.clone(), path.clone()));
                                                }
                                            },
                                        );
                                    });
                                })
                                .response
                                .interact(egui::Sense::click());
                            if row.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if row.double_clicked() {
                                play = Some((name.clone(), path.clone()));
                            }
                        }
                    });
            });

        if refresh {
            self.refresh_recordings();
        }
        if let Some((name, path)) = play {
            match load_cast(&path) {
                Ok(events) => {
                    self.playback = Some(Playback::new(name, events));
                    self.show_recordings = false;
                }
                Err(e) => self.status_line = format!("读取录屏失败：{e}"),
            }
        }
        if !open {
            self.show_recordings = false;
        }
    }

    /// 回放窗口：进度条 + 播放/暂停 + 画面。
    fn playback_window(&mut self, ctx: &egui::Context) {
        let Some(pb) = self.playback.as_mut() else {
            return;
        };
        let mut open = true;
        let mut seek: Option<f64> = None;
        let mut toggle = false;
        let duration = pb.duration;
        dim_background(ctx, "playback");
        egui::Window::new(format!("回放 · {}", pb.name))
            .open(&mut open)
            .order(egui::Order::Foreground)
            .resizable(true)
            .default_width(720.0)
            .frame(
                egui::Frame::none()
                    .fill(theme::bg_panel())
                    .stroke(egui::Stroke::new(1.0_f32, theme::border()))
                    .rounding(egui::Rounding::same(theme::radius()))
                    .inner_margin(egui::Margin::same(14.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let label = if pb.playing { "暂停" } else { "播放" };
                    if secondary_button(ui, label, 72.0).clicked() {
                        toggle = true;
                    }
                    let mut pos = pb.elapsed;
                    let resp = ui.add(
                        egui::Slider::new(&mut pos, 0.0..=duration.max(0.1))
                            .show_value(false)
                            .text("进度"),
                    );
                    if resp.changed() {
                        seek = Some(pos);
                    }
                    ui.label(
                        egui::RichText::new(format!("{:.1}s / {:.1}s", pb.elapsed, duration))
                            .size(11.0)
                            .color(theme::text_dim()),
                    );
                });
                ui.separator();
                let text = pb.screen_text();
                egui::ScrollArea::vertical()
                    .max_height(420.0)
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(text)
                                .monospace()
                                .size(11.5)
                                .color(theme::text()),
                        );
                    });
            });

        if toggle {
            pb.playing = !pb.playing;
        }
        if let Some(pos) = seek {
            pb.elapsed = pos;
            pb.rebuild();
        }
        if !open {
            self.playback = None;
        }
    }

    /// 命令栏的历史 / 快捷弹层（.cmd-pop）。
    fn cmd_popup_window(&mut self, ctx: &egui::Context) {
        if self.cmd_popup == CmdPopup::None {
            return;
        }
        let title = if self.cmd_popup == CmdPopup::History {
            "命令历史"
        } else {
            "快捷命令"
        };
        let mut open = true;
        let mut picked: Option<String> = None;
        let mut clear = false;

        egui::Window::new(title)
            .open(&mut open)
            .resizable(false)
            .default_width(420.0)
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -70.0))
            .frame(
                egui::Frame::none()
                    .fill(theme::bg_elev())
                    .stroke(egui::Stroke::new(1.0_f32, theme::border()))
                    .rounding(egui::Rounding::same(theme::radius()))
                    .inner_margin(egui::Margin::same(10.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(title)
                            .size(12.0)
                            .color(theme::text_dim()),
                    );
                    if self.cmd_popup == CmdPopup::History {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("清空")
                                            .size(11.0)
                                            .color(theme::accent()),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                clear = true;
                            }
                        });
                    }
                });
                ui.separator();

                let items: Vec<String> = if self.cmd_popup == CmdPopup::History {
                    self.cmd_history.iter().rev().cloned().collect()
                } else {
                    [
                        "df -h",
                        "free -m",
                        "top -b -n 1 | head -20",
                        "ip addr",
                        "ls -l /dev | grep tty",
                        "cat /proc/cpuinfo | grep 'model name' | head -1",
                        "uptime",
                        "dmesg | tail -30",
                    ]
                    .iter()
                    .map(|s| s.to_string())
                    .collect()
                };

                egui::ScrollArea::vertical()
                    .max_height(240.0)
                    .show(ui, |ui| {
                        if items.is_empty() {
                            ui.add_space(10.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    egui::RichText::new("暂无记录")
                                        .size(12.0)
                                        .color(theme::text_dim()),
                                );
                            });
                            ui.add_space(10.0);
                        }
                        for item in &items {
                            let row = egui::Frame::none()
                                .rounding(egui::Rounding::same(5.0))
                                .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(item.as_str())
                                            .monospace()
                                            .size(12.0)
                                            .color(theme::text()),
                                    );
                                })
                                .response
                                .interact(egui::Sense::click());
                            if row.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if row.clicked() {
                                picked = Some(item.clone());
                            }
                        }
                    });
            });

        if let Some(cmd) = picked {
            self.cmd_input = cmd;
            self.cmd_popup = CmdPopup::None;
        }
        if clear {
            self.cmd_history.clear();
        }
        if !open {
            self.cmd_popup = CmdPopup::None;
        }
    }

    /// 状态栏（.status-bar）：左侧状态，右侧统计。
    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.painter()
            .rect_filled(ui.max_rect(), 0.0, theme::bg_elev());
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.max_rect().top() + 0.5,
            egui::Stroke::new(1.0_f32, theme::border()),
        );
        ui.horizontal_centered(|ui| {
            ui.add_space(12.0);
            let (dot, label) = match self.active() {
                Some(term) => (status_color(term.status), status_text(term.status)),
                None => (theme::text_dim(), "就绪"),
            };
            ui.label(egui::RichText::new("●").size(8.0).color(dot));
            ui.label(
                egui::RichText::new(label)
                    .size(11.5)
                    .color(theme::text_dim()),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(12.0);
                ui.label(
                    egui::RichText::new(clock_text())
                        .size(11.0)
                        .monospace()
                        .color(theme::text_dim()),
                );
                ui.label(egui::RichText::new("·").size(11.0).color(theme::text_dim()));
                let (rx, tx) = self
                    .metrics
                    .as_ref()
                    .map(|m| (m.rx_rate, m.tx_rate))
                    .unwrap_or((0.0, 0.0));
                ui.label(
                    egui::RichText::new(format!(
                        "接收 {} · 发送 {}",
                        human_bytes(rx as u64),
                        human_bytes(tx as u64)
                    ))
                    .size(11.0)
                    .color(theme::text_dim()),
                );
                ui.label(egui::RichText::new("·").size(11.0).color(theme::text_dim()));
                ui.label(
                    egui::RichText::new(format!("{} 主机", self.hosts.len()))
                        .size(11.0)
                        .color(theme::text_dim()),
                );
            });
        });
    }

    fn host_panel(&mut self, ui: &mut egui::Ui) {
        let mut new_host = false;
        let mut reload = false;
        let mut connect_host: Option<HostConfig> = None;
        let mut edit_host: Option<HostConfig> = None;
        let mut delete_host: Option<HostConfig> = None;

        panel_frame().show(ui, |ui| {
            panel_head(ui, "主机", |ui| {
                if head_icon(ui, "+", "新建主机").clicked() {
                    new_host = true;
                }
                if head_icon(ui, "↻", "重新加载").clicked() {
                    reload = true;
                }
            });

            egui::Frame::none()
                .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                .show(ui, |ui| {
                    let w = ui.available_width();
                    text_field(ui, &mut self.host_filter, "搜索主机…", w, 26.0, false);
                });

            if !self.hosts_error.is_empty() {
                ui.colored_label(theme::danger(), self.hosts_error.as_str());
            }

            if self.hosts.is_empty() {
                ui.add_space(12.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new("暂无保存的主机")
                            .size(12.0)
                            .color(theme::text_dim()),
                    );
                });
                ui.add_space(12.0);
            }

            let filter = self.host_filter.trim().to_lowercase();
            let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
            for (idx, host) in self.hosts.iter().enumerate() {
                if !filter.is_empty() {
                    let hay = format!(
                        "{} {} {} {}",
                        host.name, host.group, host.host, host.username
                    )
                    .to_lowercase();
                    if !hay.contains(&filter) {
                        continue;
                    }
                }
                let key = if host.group.trim().is_empty() {
                    "未分组".to_string()
                } else {
                    host.group.clone()
                };
                match groups.iter_mut().find(|(name, _)| *name == key) {
                    Some((_, list)) => list.push(idx),
                    None => groups.push((key, vec![idx])),
                }
            }

            let hosts = &self.hosts;
            let selected = self.selected_host;
            let drag_host_active = self.drag_host.is_some();
            let mut select_index: Option<usize> = None;
            let mut connect_index: Option<usize> = None;
            let mut edit_index: Option<usize> = None;
            let mut delete_index: Option<usize> = None;
            let mut drag_started: Option<String> = None;
            let mut drop_group: Option<String> = None;
            let mut moved = false;

            egui::ScrollArea::vertical().show(ui, |ui| {
                for (name, list) in &groups {
                    let header = ui
                        .horizontal(|ui| {
                            ui.add_space(8.0);
                            ui.label(egui::RichText::new("▾").size(10.0).color(theme::text_dim()));
                            ui.label(
                                egui::RichText::new(name.as_str())
                                    .size(12.0)
                                    .strong()
                                    .color(theme::text_dim()),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.add_space(10.0);
                                    ui.label(
                                        egui::RichText::new(list.len().to_string())
                                            .size(11.0)
                                            .color(theme::text_dim()),
                                    );
                                },
                            );
                        })
                        .response
                        .interact(egui::Sense::click());
                    if drag_host_active && header.hovered() {
                        ui.painter().rect_stroke(
                            header.rect,
                            egui::Rounding::same(6.0),
                            egui::Stroke::new(1.0_f32, theme::accent()),
                        );
                        if ui.ctx().input(|i| i.pointer.any_released()) {
                            drop_group = Some(name.clone());
                        }
                    }

                    for idx in list {
                        let host = &hosts[*idx];
                        let title = if host.name.trim().is_empty() {
                            format!("{}@{}", host.username, host.host)
                        } else {
                            host.name.clone()
                        };
                        let sub = format!("{}:{}", host.host, host.port);
                        let is_sel = selected == Some(*idx);
                        let row = egui::Frame::none()
                            .fill(if is_sel {
                                theme::accent_soft()
                            } else {
                                egui::Color32::TRANSPARENT
                            })
                            .rounding(egui::Rounding::same(6.0))
                            .inner_margin(egui::Margin::symmetric(10.0, 4.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new("●")
                                            .size(7.0)
                                            .color(status_color(SessionStatus::Closed)),
                                    );
                                    ui.vertical(|ui| {
                                        ui.label(
                                            egui::RichText::new(title)
                                                .size(12.5)
                                                .color(theme::text()),
                                        );
                                        ui.label(
                                            egui::RichText::new(sub)
                                                .size(11.0)
                                                .color(theme::text_dim()),
                                        );
                                    });
                                });
                            })
                            .response
                            .interact(egui::Sense::click_and_drag());
                        if row.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if row.drag_started() {
                            drag_started = Some(host.id.clone());
                        }
                        if row.dragged() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                        }
                        if row.clicked() {
                            select_index = Some(*idx);
                        }
                        if row.double_clicked() {
                            connect_index = Some(*idx);
                        }
                        row.context_menu(|ui| {
                            if ui.button("连接").clicked() {
                                connect_index = Some(*idx);
                                ui.close_menu();
                            }
                            if ui.button("编辑").clicked() {
                                edit_index = Some(*idx);
                                ui.close_menu();
                            }
                            if ui.button("删除").clicked() {
                                delete_index = Some(*idx);
                                ui.close_menu();
                            }
                        });
                    }
                }
            });

            if let Some(id) = drag_started {
                self.drag_host = Some(id);
            }
            if let Some(group) = drop_group {
                if let Some(id) = self.drag_host.clone() {
                    if let Some(host) = self.hosts.iter_mut().find(|h| h.id == id) {
                        host.group = if group == "未分组" {
                            String::new()
                        } else {
                            group
                        };
                        let updated = host.clone();
                        let _ = self.store.upsert(updated);
                        self.drag_host = None;
                        moved = true;
                    }
                }
            }
            if moved {
                self.reload_hosts();
            }
            if let Some(idx) = select_index {
                self.selected_host = Some(idx);
            }
            if let Some(idx) = connect_index {
                connect_host = self.hosts.get(idx).cloned();
            }
            if let Some(idx) = edit_index {
                edit_host = self.hosts.get(idx).cloned();
            }
            if let Some(idx) = delete_index {
                delete_host = self.hosts.get(idx).cloned();
            }
        });

        if new_host {
            self.editor = Some(HostEditor::blank());
        }
        if reload {
            self.reload_hosts();
        }
        if let Some(host) = connect_host {
            self.connect(host, 100, 30);
        }
        if let Some(host) = edit_host {
            self.editor = Some(HostEditor::from_host(&host));
        }
        if let Some(host) = delete_host {
            self.delete_host(&host.id);
        }
    }

    fn terminal_panel(&mut self, ui: &mut egui::Ui) {
        // 滚轮：上下翻阅 scrollback
        let wheel = ui.ctx().input(|i| i.raw_scroll_delta.y);
        if wheel.abs() > 0.1 {
            if let Some(term) = self.active_mut() {
                let cur = term.parser.screen().scrollback();
                let target = if wheel > 0.0 {
                    cur.saturating_add(3)
                } else {
                    cur.saturating_sub(3)
                };
                term.parser.set_scrollback(target);
            }
        }

        let Some(term) = self.active() else {
            // 空状态：居中闪电 + 品牌 + 提示（对齐 webview）
            let rect = ui.available_rect_before_wrap();
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect), |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space((rect.height() * 0.32).max(40.0));
                    let (icon, _) =
                        ui.allocate_exact_size(egui::vec2(34.0, 34.0), egui::Sense::hover());
                    draw_bolt(ui.painter(), icon, theme::accent());
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new("SSH LINK").size(22.0).strong());
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new("请从左侧选择主机开始连接，或点击「连接」新建会话。")
                            .size(12.0)
                            .color(theme::text_dim()),
                    );
                });
            });
            return;
        };

        let status = term.status;
        let hint = term.message.clone();
        let font = if self.term_ui_font {
            egui::FontId::proportional(self.font_size)
        } else {
            egui::FontId::monospace(self.font_size)
        };
        let (base_w, base_h) = ui.ctx().fonts(|f| {
            (
                f.glyph_width(&font, 'M').max(1.0),
                f.row_height(&font).max(1.0),
            )
        });
        // 字间距 / 行高按设置在界面里生效
        let char_w = base_w + self.letter_spacing;
        let row_h = base_h * (self.line_height as f32 / 100.0);

        let available = ui.available_size();
        let cols = ((available.x / char_w).floor() as u16).max(20);
        let rows = ((available.y / row_h).floor() as u16).max(5);

        let (term_id, need_resize) = {
            let term = self.active_mut().expect("checked above");
            let need = term.grid != (cols, rows);
            if need {
                term.grid = (cols, rows);
                term.parser.set_size(rows, cols);
            }
            (term.id.clone(), need)
        };
        if need_resize {
            self.manager.resize(&term_id, cols as u32, rows as u32);
        }

        let (response, painter) = ui.allocate_painter(available, egui::Sense::click_and_drag());
        let origin = response.rect.min;
        painter.rect_filled(response.rect, 0.0, egui::Color32::from_rgb(13, 17, 23));

        // 指针 → 单元格
        let cell_at = |pos: egui::Pos2| -> Option<(u16, u16)> {
            let rel = pos - origin;
            if rel.x < 0.0 || rel.y < 0.0 {
                return None;
            }
            let col = (rel.x / char_w).floor() as u16;
            let row = (rel.y / row_h).floor() as u16;
            if row < rows && col < cols {
                Some((row, col))
            } else {
                None
            }
        };

        if response.clicked() {
            self.terminal_focused = true;
        }
        if response.drag_started() {
            if let Some(pos) = response.interact_pointer_pos() {
                if let Some(cell) = cell_at(pos) {
                    self.sel_start = Some(cell);
                    self.sel_end = Some(cell);
                }
            }
        }
        if response.dragged() {
            if let Some(pos) = response.interact_pointer_pos() {
                if let Some(cell) = cell_at(pos) {
                    if self.sel_start.is_some() {
                        self.sel_end = Some(cell);
                    }
                }
            }
        }

        let Some(term) = self.active() else {
            return;
        };
        let fg = egui::Color32::from_rgb(230, 237, 243);
        let screen = term.parser.screen();
        for row in 0..rows {
            let mut run = String::new();
            let mut run_color = fg;
            let mut run_start = 0u16;
            for col in 0..cols {
                let (text, color) = match screen.cell(row, col) {
                    Some(cell) => (cell.contents(), vt_color(cell.fgcolor(), fg)),
                    None => (" ".to_string(), fg),
                };
                if color != run_color && !run.is_empty() {
                    let pos = origin + egui::vec2(run_start as f32 * char_w, row as f32 * row_h);
                    painter.text(pos, egui::Align2::LEFT_TOP, &run, font.clone(), run_color);
                    run.clear();
                }
                if run.is_empty() {
                    run_start = col;
                    run_color = color;
                }
                run.push_str(&text);
            }
            if !run.is_empty() {
                let pos = origin + egui::vec2(run_start as f32 * char_w, row as f32 * row_h);
                painter.text(pos, egui::Align2::LEFT_TOP, &run, font.clone(), run_color);
            }
        }

        // 选区高亮
        if let (Some(a), Some(b)) = (self.sel_start, self.sel_end) {
            let (start, end) = if a <= b { (a, b) } else { (b, a) };
            for row in start.0..=end.0 {
                let from = if row == start.0 { start.1 } else { 0 };
                let to = if row == end.0 {
                    end.1
                } else {
                    cols.saturating_sub(1)
                };
                let rect = egui::Rect::from_min_size(
                    origin + egui::vec2(from as f32 * char_w, row as f32 * row_h),
                    egui::vec2((to + 1 - from) as f32 * char_w, row_h),
                );
                painter.rect_filled(rect, 0.0, theme::accent_soft());
            }
        }

        // 右键菜单：只记录动作，稍后统一执行（避免与 term 的借用冲突）
        let mut want_copy = false;
        let mut want_paste = false;
        let mut want_clear = false;
        let mut want_all = false;
        let sel_start = self.sel_start;
        let sel_end = self.sel_end;
        let term_id = self.active_id.clone();
        response.context_menu(|ui| {
            if ui.button("复制").clicked() {
                want_copy = true;
                ui.close_menu();
            }
            if ui.button("粘贴").clicked() {
                want_paste = true;
                ui.close_menu();
            }
            if ui.button("清屏").clicked() {
                want_clear = true;
                ui.close_menu();
            }
            if ui.button("全选").clicked() {
                want_all = true;
                ui.close_menu();
            }
        });
        let _ = term_id;

        if status != SessionStatus::Connected {
            let text = if hint.is_empty() {
                status_text(status).to_string()
            } else {
                hint
            };
            painter.text(
                response.rect.center(),
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(13.0),
                theme::text_dim(),
            );
        }

        if self.terminal_focused {
            let (crow, ccol) = screen.cursor_position();
            if crow < rows && ccol < cols {
                let pos = origin + egui::vec2(ccol as f32 * char_w, crow as f32 * row_h);
                painter.rect_filled(
                    egui::Rect::from_min_size(pos, egui::vec2(char_w, row_h)),
                    0.0,
                    egui::Color32::from_rgba_unmultiplied(88, 166, 255, 90),
                );
            }
        }
        if want_copy {
            if let Some(text) = selected_text(
                self.terms.iter().find(|t| t.id == self.active_id),
                sel_start,
                sel_end,
            ) {
                ui.ctx().output_mut(|o| o.copied_text = text);
            }
        }
        if want_paste {
            if let Some(text) = ui.ctx().input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Paste(t) => Some(t.clone()),
                    _ => None,
                })
            }) {
                self.send_bytes(text.into_bytes());
            }
        }
        if want_clear {
            self.send_bytes(b"clear\r".to_vec());
        }
        if want_all {
            self.sel_start = Some((0, 0));
            self.sel_end = Some((rows.saturating_sub(1), cols.saturating_sub(1)));
        }
    }

    fn system_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("系统").strong().size(13.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if toolbar_text(ui, "刷新").clicked() {
                    self.metrics_pending = false;
                    self.refresh_metrics_if_needed();
                }
            });
        });
        ui.add_space(2.0);
        let Some(m) = self.metrics.as_ref() else {
            ui.label(
                egui::RichText::new("等待连接…")
                    .size(12.0)
                    .color(theme::text_dim()),
            );
            return;
        };
        egui::ScrollArea::vertical().show(ui, |ui| {
            card(ui, |ui| {
                ui.label(
                    egui::RichText::new(format!("{} · {}", m.hostname, m.arch))
                        .strong()
                        .size(12.5),
                );
                ui.label(
                    egui::RichText::new(format!("{} · 内核 {}", m.os, m.kernel))
                        .size(10.5)
                        .color(theme::text_dim()),
                );
                ui.add_space(8.0);
                meter(
                    ui,
                    &format!("CPU · {} 核", m.cpu_count),
                    m.cpu_percent,
                    &format!(
                        "用户 {:.0}% · 内核 {:.0}% · 等待 {:.0}%",
                        m.user_percent, m.sys_percent, m.iowait_percent
                    ),
                );
                ui.add_space(6.0);
                meter(
                    ui,
                    "内存",
                    m.mem_percent,
                    &format!("{} / {}", human_bytes(m.mem_used), human_bytes(m.mem_total)),
                );
                ui.add_space(6.0);
                meter(
                    ui,
                    "交换",
                    m.swap_percent,
                    &format!(
                        "{} / {}",
                        human_bytes(m.swap_used),
                        human_bytes(m.swap_total)
                    ),
                );
            });
            ui.add_space(6.0);
            card(ui, |ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "网络  ↑ {}/s   ↓ {}/s",
                        human_bytes(m.tx_rate as u64),
                        human_bytes(m.rx_rate as u64)
                    ))
                    .size(11.5),
                );
                ui.add_space(4.0);
                for iface in m.net.iter().take(6) {
                    ui.label(
                        egui::RichText::new(format!(
                            "  {}  ↑ {}/s  ↓ {}/s",
                            iface.name,
                            human_bytes(iface.tx_rate as u64),
                            human_bytes(iface.rx_rate as u64)
                        ))
                        .weak(),
                    );
                }
            });
            ui.separator();
            ui.label(format!("进程 {} 个", m.processes.len()));
            egui::Grid::new("procs").striped(true).show(ui, |ui| {
                ui.label("PID");
                ui.label("名称");
                ui.label("CPU");
                ui.label("内存");
                ui.end_row();
                for p in m.processes.iter().take(12) {
                    ui.label(p.pid.to_string());
                    ui.label(p.name.as_str());
                    ui.label(format!("{:.1}%", p.cpu));
                    ui.label(format!("{:.1}%", p.mem));
                    ui.end_row();
                }
            });
            if !m.disks.is_empty() {
                ui.separator();
                ui.label("磁盘");
                for d in m.disks.iter().take(8) {
                    ui.label(format!(
                        "{}  {:.0}%  {} / {}",
                        d.mount,
                        d.percent,
                        human_bytes(d.used),
                        human_bytes(d.total)
                    ));
                }
            }
        });
    }

    /// 目录面板（.dir-panel）：面板头 + 列表 + 底部统计。
    fn files_panel(&mut self, ui: &mut egui::Ui) {
        let connected = self
            .active()
            .map(|t| t.status == SessionStatus::Connected)
            .unwrap_or(false);
        let mut do_parent = false;
        let mut do_refresh = false;
        let mut do_mkdir = false;
        let mut do_upload = false;
        let mut mkdir_action: Option<String> = None;
        let mut upload_action: Option<String> = None;
        let mut cancel_inline = false;
        let mut open_dir: Option<String> = None;
        let mut delete_entry: Option<FileEntry> = None;
        let mut download_entry: Option<FileEntry> = None;

        panel_frame().show(ui, |ui| {
            panel_head(ui, self.files.path.as_str(), |ui| {
                if head_icon(ui, "＋", "新建目录").clicked() {
                    do_mkdir = true;
                }
                if head_icon(ui, "⤒", "上传到当前目录").clicked() {
                    do_upload = true;
                }
                if head_icon(ui, "↑", "上级目录").clicked() {
                    do_parent = true;
                }
                if head_icon(ui, "↻", "刷新").clicked() {
                    do_refresh = true;
                }
            });

            // 新建目录 / 上传 的内联输入行
            if let Some(name) = self.new_dir_name.as_mut() {
                egui::Frame::none()
                    .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let w = (ui.available_width() - 108.0).max(90.0);
                            text_field(ui, name, "新目录名", w, 24.0, false);
                            ui.add_space(6.0);
                            if secondary_button(ui, "创建", 50.0).clicked() {
                                mkdir_action = Some(name.clone());
                            }
                            if secondary_button(ui, "取消", 50.0).clicked() {
                                cancel_inline = true;
                            }
                        });
                    });
            }
            if let Some(path) = self.upload_path.as_mut() {
                egui::Frame::none()
                    .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let w = (ui.available_width() - 108.0).max(90.0);
                            text_field(ui, path, "本地上传路径", w, 24.0, false);
                            ui.add_space(6.0);
                            if secondary_button(ui, "上传", 50.0).clicked() {
                                upload_action = Some(path.clone());
                            }
                            if secondary_button(ui, "取消", 50.0).clicked() {
                                cancel_inline = true;
                            }
                        });
                    });
            }

            if !connected {
                ui.add_space(16.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new("等待连接…")
                            .size(12.0)
                            .color(theme::text_dim()),
                    );
                });
                ui.add_space(16.0);
            } else if self.files.loading {
                ui.add_space(16.0);
                ui.vertical_centered(|ui| {
                    ui.spinner();
                });
            } else {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for entry in &self.files.entries {
                        let row = egui::Frame::none()
                            .rounding(egui::Rounding::same(4.0))
                            .inner_margin(egui::Margin::symmetric(10.0, 4.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (icon_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(9.0, 9.0),
                                        egui::Sense::hover(),
                                    );
                                    if entry.is_dir {
                                        draw_triangle(ui.painter(), icon_rect, theme::accent());
                                    } else {
                                        ui.painter().circle_filled(
                                            icon_rect.center(),
                                            1.5,
                                            theme::text_dim(),
                                        );
                                    }
                                    ui.label(
                                        egui::RichText::new(entry.name.as_str())
                                            .size(12.5)
                                            .color(theme::text()),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(if entry.is_dir {
                                                    String::new()
                                                } else {
                                                    human_bytes(entry.size)
                                                })
                                                .size(11.0)
                                                .monospace()
                                                .color(theme::text_dim()),
                                            );
                                        },
                                    );
                                });
                            })
                            .response
                            .interact(egui::Sense::click());
                        if row.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        row.context_menu(|ui| {
                            if ui.button("打开").clicked() {
                                if entry.is_dir {
                                    open_dir = Some(entry.path.clone());
                                } else {
                                    download_entry = Some(entry.clone());
                                }
                                ui.close_menu();
                            }
                            if ui.button("删除").clicked() {
                                delete_entry = Some(entry.clone());
                                ui.close_menu();
                            }
                        });
                        if row.clicked() {
                            if entry.is_dir {
                                open_dir = Some(entry.path.clone());
                            } else {
                                download_entry = Some(entry.clone());
                            }
                        }
                    }
                    if self.files.entries.is_empty() {
                        ui.add_space(10.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new("空目录")
                                    .size(12.0)
                                    .color(theme::text_dim()),
                            );
                        });
                    }
                });
            }

            if !self.files.error.is_empty() {
                ui.colored_label(theme::danger(), self.files.error.as_str());
            }

            // 底部：0 项 · 0 目录 · 0 文件
            ui.separator();
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                let dirs = self.files.entries.iter().filter(|e| e.is_dir).count();
                let files = self.files.entries.len() - dirs;
                ui.label(
                    egui::RichText::new(format!(
                        "{} 项 · {} 目录 · {} 文件",
                        self.files.entries.len(),
                        dirs,
                        files
                    ))
                    .size(11.0)
                    .color(theme::text_dim()),
                );
            });
            ui.add_space(2.0);
        });

        if let Some(name) = mkdir_action {
            self.files.local_path = name.clone();
            self.sftp_mkdir();
            self.new_dir_name = None;
        }
        if let Some(path) = upload_action {
            self.files.local_path = path;
            self.sftp_upload();
            self.upload_path = None;
        }
        if cancel_inline {
            self.new_dir_name = None;
            self.upload_path = None;
        }
        if do_mkdir {
            self.new_dir_name = Some(String::new());
        }
        if do_upload {
            self.upload_path = Some(String::new());
        }
        if do_parent {
            self.go_parent();
        }
        if do_refresh {
            self.refresh_files();
        }
        if let Some(path) = open_dir {
            self.open_dir(path);
        }
        if let Some(entry) = delete_entry {
            self.sftp_delete(entry);
        }
        if let Some(entry) = download_entry {
            self.sftp_download(entry);
        }
    }

    fn host_editor_window(&mut self, ctx: &egui::Context) {
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let mut open = true;
        let mut save: Option<HostConfig> = None;
        let mut cancel = false;
        dim_background(ctx, "host-editor");
        egui::Window::new(if editor.id.is_empty() {
            "新建主机"
        } else {
            "编辑主机"
        })
        .open(&mut open)
        .order(egui::Order::Foreground)
        .resizable(false)
        .default_width(440.0)
        .frame(
            egui::Frame::none()
                .fill(theme::bg_panel())
                .stroke(egui::Stroke::new(1.0_f32, theme::border()))
                .rounding(egui::Rounding::same(theme::radius()))
                .inner_margin(egui::Margin::same(16.0)),
        )
        .show(ctx, |ui| {
            ui.label("名称");
            ui.text_edit_singleline(&mut editor.name);
            ui.label("分组（留空为未分组）");
            ui.text_edit_singleline(&mut editor.group);

            ui.label("连接类型");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut editor.kind, KindForm::Ssh, "SSH");
                ui.selectable_value(&mut editor.kind, KindForm::Serial, "串口");
                ui.selectable_value(&mut editor.kind, KindForm::Adb, "ADB");
            });

            match editor.kind {
                KindForm::Ssh => {
                    ui.label("主机地址");
                    ui.text_edit_singleline(&mut editor.host);
                    ui.label("端口");
                    ui.text_edit_singleline(&mut editor.port);
                    ui.label("用户名");
                    ui.text_edit_singleline(&mut editor.username);
                    ui.label("认证方式");
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut editor.auth, AuthForm::Agent, "SSH Agent");
                        ui.selectable_value(&mut editor.auth, AuthForm::Password, "密码");
                        ui.selectable_value(&mut editor.auth, AuthForm::Key, "私钥");
                    });
                    match editor.auth {
                        AuthForm::Password => {
                            ui.add(egui::TextEdit::singleline(&mut editor.password).password(true));
                        }
                        AuthForm::Key => {
                            ui.label("私钥路径");
                            ui.text_edit_singleline(&mut editor.key_path);
                        }
                        AuthForm::Agent => {}
                    }
                }
                KindForm::Serial => {
                    ui.label("串口设备");
                    ui.text_edit_singleline(&mut editor.serial_port);
                    let ports = ssh_link_core::serial::list_ports();
                    if !ports.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for p in ports.iter().take(6) {
                                if ui.small_button(p).clicked() {
                                    editor.serial_port = p.clone();
                                }
                            }
                        });
                    }
                    ui.label("波特率");
                    ui.text_edit_singleline(&mut editor.baud);
                }
                KindForm::Adb => {
                    ui.label("ADB 设备序列号");
                    ui.text_edit_singleline(&mut editor.adb_serial);
                }
            }

            ui.label("保活间隔（秒，0 表示关闭）");
            ui.text_edit_singleline(&mut editor.keepalive);

            if !editor.error.is_empty() {
                ui.colored_label(egui::Color32::from_rgb(220, 90, 80), editor.error.as_str());
            }

            ui.separator();
            ui.horizontal(|ui| {
                let ok =
                    egui::Button::new(egui::RichText::new("保存").size(12.0).color(theme::text()))
                        .fill(theme::accent());
                if ui.add(ok).clicked() {
                    match editor.to_host() {
                        Ok(host) => save = Some(host),
                        Err(e) => editor.error = e,
                    }
                }
                if ui.button("取消").clicked() {
                    cancel = true;
                }
            });
        });
        if let Some(host) = save {
            self.save_host(host);
            return;
        }
        if cancel || !open {
            self.editor = None;
        }
    }

    fn tunnels_window(&mut self, ctx: &egui::Context) {
        if !self.tunnels_ui.open {
            return;
        }
        let mut open = true;
        let mut start = false;
        let mut stop_id: Option<String> = None;
        {
            let t = &mut self.tunnels_ui;
            dim_background(ctx, "tunnels");
            egui::Window::new("SSH 隧道")
                .open(&mut open)
                .order(egui::Order::Foreground)
                .resizable(false)
                .default_width(500.0)
                .frame(
                    egui::Frame::none()
                        .fill(theme::bg_panel())
                        .stroke(egui::Stroke::new(1.0_f32, theme::border()))
                        .rounding(egui::Rounding::same(theme::radius()))
                        .inner_margin(egui::Margin::same(16.0)),
                )
                .show(ctx, |ui| {
                    ui.label("转发类型");
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut t.kind, TunnelKind::Local, "本地转发");
                        ui.selectable_value(&mut t.kind, TunnelKind::Dynamic, "动态 SOCKS5");
                    });
                    ui.horizontal(|ui| {
                        ui.label("本地地址");
                        ui.text_edit_singleline(&mut t.listen_host);
                        ui.label("端口");
                        ui.text_edit_singleline(&mut t.listen_port);
                    });
                    if t.kind == TunnelKind::Local {
                        ui.horizontal(|ui| {
                            ui.label("目标地址");
                            ui.text_edit_singleline(&mut t.target_host);
                            ui.label("端口");
                            ui.text_edit_singleline(&mut t.target_port);
                        });
                    }
                    if !t.error.is_empty() {
                        ui.colored_label(egui::Color32::from_rgb(220, 90, 80), t.error.as_str());
                    }
                    if ui.button("启动隧道").clicked() {
                        start = true;
                    }
                    ui.separator();
                    ui.label("已建立的隧道");
                    if t.list.is_empty() {
                        ui.label(egui::RichText::new("暂无").weak());
                    }
                    for info in &t.list {
                        ui.horizontal(|ui| {
                            let kind = if info.kind == TunnelKind::Local {
                                "本地"
                            } else {
                                "动态"
                            };
                            let target = if info.kind == TunnelKind::Local {
                                format!("{}:{}", info.target_host, info.target_port)
                            } else {
                                "SOCKS5".to_string()
                            };
                            ui.label(format!(
                                "[{kind}] {}:{} → {target}  连接 {}",
                                info.listen_host, info.listen_port, info.active_connections
                            ));
                            if ui.small_button("停止").clicked() {
                                stop_id = Some(info.id.clone());
                            }
                        });
                    }
                });
        }
        if start {
            self.start_tunnel();
        }
        if let Some(id) = stop_id {
            self.stop_tunnel(id);
        }
        if !open {
            self.tunnels_ui.open = false;
        }
    }

    fn adb_window(&mut self, ctx: &egui::Context) {
        if !self.adb_open {
            return;
        }
        let mut open = true;
        let mut connect_serial: Option<String> = None;
        let mut refresh = false;
        {
            let devices = &self.adb_devices;
            dim_background(ctx, "adb");
            egui::Window::new("ADB 设备")
                .open(&mut open)
                .order(egui::Order::Foreground)
                .resizable(false)
                .default_width(440.0)
                .frame(
                    egui::Frame::none()
                        .fill(theme::bg_panel())
                        .stroke(egui::Stroke::new(1.0_f32, theme::border()))
                        .rounding(egui::Rounding::same(theme::radius()))
                        .inner_margin(egui::Margin::same(16.0)),
                )
                .show(ctx, |ui| {
                    if ui.button("重新扫描").clicked() {
                        refresh = true;
                    }
                    if devices.is_empty() {
                        ui.label("未检测到 ADB 设备（请确认已安装 adb 并开启 USB 调试）");
                    }
                    for d in devices {
                        ui.horizontal(|ui| {
                            let label = if d.model.is_empty() {
                                d.serial.clone()
                            } else {
                                format!("{} ({})", d.model, d.serial)
                            };
                            ui.label(format!("{label}  [{}]", d.state));
                            if d.state == "device" && ui.small_button("连接").clicked() {
                                connect_serial = Some(d.serial.clone());
                            }
                        });
                    }
                });
        }
        if refresh {
            self.refresh_adb();
        }
        if let Some(serial) = connect_serial {
            let host = HostConfig {
                name: format!("ADB {serial}"),
                kind: ConnectionKind::Adb,
                adb_serial: serial.clone(),
                serial_port: serial,
                auth: AuthMethod::Agent,
                ..Default::default()
            };
            self.connect(host, 100, 30);
            self.adb_open = false;
        }
        if !open {
            self.adb_open = false;
        }
    }

    fn mcp_window(&mut self, ctx: &egui::Context) {
        if !self.mcp_ui.open {
            return;
        }
        let mut open = true;
        let mut toggle: Option<bool> = None;
        let mut issue: Option<i64> = None;
        let mut revoke = false;
        {
            let ui_state = &mut self.mcp_ui;
            dim_background(ctx, "mcp");
            egui::Window::new("MCP 服务")
                .open(&mut open)
                .order(egui::Order::Foreground)
                .resizable(false)
                .default_width(480.0)
                .frame(
                    egui::Frame::none()
                        .fill(theme::bg_panel())
                        .stroke(egui::Stroke::new(1.0_f32, theme::border()))
                        .rounding(egui::Rounding::same(theme::radius()))
                        .inner_margin(egui::Margin::same(16.0)),
                )
                .show(ctx, |ui| {
                    ui.label("供本机 AI 客户端调用，授权有有效期。");
                    ui.horizontal(|ui| {
                        ui.label("端口");
                        ui.text_edit_singleline(&mut ui_state.port);
                    });
                    let mut enabled = ui_state.enabled;
                    if ui.checkbox(&mut enabled, "启用 MCP 服务").changed() {
                        toggle = Some(enabled);
                    }
                    ui.label(format!(
                        "状态：{}",
                        if ui_state.running {
                            "运行中"
                        } else {
                            "未运行"
                        }
                    ));
                    ui.separator();
                    ui.label("访问令牌");
                    ui.label(if ui_state.has_token {
                        format!(
                            "有效，剩余 {} 分钟",
                            ((ui_state.until - now_ms()) / 60000).max(0)
                        )
                    } else {
                        "暂无有效令牌".to_string()
                    });
                    ui.horizontal(|ui| {
                        if ui.button("申请 1 小时").clicked() {
                            issue = Some(60);
                        }
                        if ui.button("申请 8 小时").clicked() {
                            issue = Some(480);
                        }
                        if ui.button("立即失效").clicked() {
                            revoke = true;
                        }
                    });
                    if let Some(token) = ui_state.fresh_token.clone() {
                        ui.separator();
                        ui.label("请立即复制，关闭后无法再次查看：");
                        let mut shown = token;
                        ui.add(egui::TextEdit::singleline(&mut shown));
                    }
                    if !ui_state.error.is_empty() {
                        ui.colored_label(
                            egui::Color32::from_rgb(220, 90, 80),
                            ui_state.error.as_str(),
                        );
                    }
                });
        }
        if let Some(on) = toggle {
            self.mcp_toggle(on);
        }
        if let Some(minutes) = issue {
            self.mcp_issue_token(minutes);
        }
        if revoke {
            self.mcp_revoke();
        }
        if !open {
            self.mcp_ui.open = false;
        }
    }

    /// macOS 打开面板风格的目录选择器。
    fn dir_picker_window(&mut self, ctx: &egui::Context) {
        let Some(mut picker) = self.dir_picker.take() else {
            return;
        };
        let mut navigate: Option<PathBuf> = None;
        let mut chosen: Option<PathBuf> = None;
        let mut close = false;
        let roots = drive_roots();

        dim_background(ctx, "dirpicker");
        egui::Window::new("dirpicker")
            .title_bar(false)
            .order(egui::Order::Foreground)
            .resizable(true)
            .collapsible(false)
            .default_width(560.0)
            .default_height(380.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .frame(
                egui::Frame::none()
                    .fill(theme::bg_panel())
                    .stroke(egui::Stroke::new(1.0_f32, theme::border_subtle()))
                    .rounding(egui::Rounding::same(theme::radius()))
                    .inner_margin(egui::Margin::same(18.0)),
            )
            .show(ctx, |ui| {
                ui.set_width(524.0);
                // 顶部：居中小标题
                ui.vertical_centered(|ui| {
                    ui.label(egui::RichText::new("选择数据保存位置").size(13.0).strong());
                });
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);

                // 路径行：上级 + 当前路径
                ui.horizontal(|ui| {
                    if secondary_button(ui, "↑", 30.0)
                        .on_hover_text("上级文件夹")
                        .clicked()
                    {
                        if let Some(parent) = picker.path.parent() {
                            navigate = Some(parent.to_path_buf());
                        }
                    }
                    ui.label(
                        egui::RichText::new(picker.path.display().to_string())
                            .size(12.0)
                            .color(theme::text()),
                    );
                });

                if !roots.is_empty() {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for root in &roots {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(root.display().to_string()).size(11.0),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                navigate = Some(root.clone());
                            }
                        }
                    });
                }

                ui.add_space(6.0);
                // 文件列表
                egui::Frame::none()
                    .fill(theme::bg_elev_2())
                    .stroke(egui::Stroke::new(1.0_f32, theme::border()))
                    .rounding(egui::Rounding::same(6.0))
                    .inner_margin(egui::Margin::same(4.0))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(200.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if picker.dirs.is_empty() && picker.error.is_empty() {
                                    ui.label(
                                        egui::RichText::new("（没有子文件夹）")
                                            .size(12.0)
                                            .color(theme::text_dim()),
                                    );
                                }
                                for dir in &picker.dirs {
                                    let name = dir
                                        .file_name()
                                        .map(|n| n.to_string_lossy().to_string())
                                        .unwrap_or_else(|| dir.display().to_string());
                                    let row = egui::Frame::none()
                                        .rounding(egui::Rounding::same(4.0))
                                        .inner_margin(egui::Margin::symmetric(6.0, 3.0))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                let (icon_rect, _) = ui.allocate_exact_size(
                                                    egui::vec2(9.0, 9.0),
                                                    egui::Sense::hover(),
                                                );
                                                draw_triangle(
                                                    ui.painter(),
                                                    icon_rect,
                                                    theme::accent(),
                                                );
                                                ui.label(egui::RichText::new(name).size(12.5));
                                            });
                                        })
                                        .response
                                        .interact(egui::Sense::click());
                                    if row.hovered() {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                    if row.clicked() {
                                        navigate = Some(dir.clone());
                                    }
                                }
                                if !picker.error.is_empty() {
                                    ui.label(
                                        egui::RichText::new(picker.error.as_str())
                                            .size(11.5)
                                            .color(theme::text_dim()),
                                    );
                                }
                            });
                    });

                ui.add_space(12.0);
                // 底部：取消 / 选择
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(picker.path.display().to_string())
                            .size(11.0)
                            .color(theme::text_dim()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_button(ui, "选择", 76.0, 26.0).clicked() {
                            chosen = Some(picker.path.clone());
                            close = true;
                        }
                        ui.add_space(8.0);
                        if secondary_button(ui, "取消", 68.0).clicked() {
                            close = true;
                        }
                    });
                });
            });

        if let Some(path) = navigate {
            picker.navigate(path);
        }
        if let Some(path) = chosen {
            let text = path.display().to_string();
            match picker.target {
                DirTarget::Setup => self.data_dir_new = text,
                DirTarget::Settings => self.data_dir_input = text,
            }
        }
        if !close {
            self.dir_picker = Some(picker);
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut open = true;
        let mut save = false;
        let mut browse = false;
        let mut accent_pick: Option<Option<egui::Color32>> = None;
        let mut do_export = false;
        let mut do_import = false;
        let mut check_update = false;
        let mut open_recordings = false;

        dim_background(ctx, "settings");
        let mut close_req = false;
        modal_window(ctx, "modal-settings", 780.0, Some(580.0)).show(ctx, |ui| {
                ui.set_width(780.0);
                if modal_header(ui, "设置") {
                    close_req = true;
                }
                let total_h = ui.available_height() - 56.0;
                ui.horizontal_top(|ui| {
                    // 左侧分组
                    egui::Frame::none()
                        .fill(theme::bg_elev())
                        .inner_margin(egui::Margin::symmetric(10.0, 12.0))
                        .show(ui, |ui| {
                            ui.set_width(150.0);
                            ui.set_height(total_h);
                            for (tab, label) in [
                                (SettingsTab::Storage, "存储"),
                                (SettingsTab::General, "通用"),
                                (SettingsTab::Host, "主机"),
                                (SettingsTab::Ai, "AI 助手"),
                                (SettingsTab::About, "关于"),
                            ] {
                                let selected = self.settings_tab == tab;
                                let resp = ui.add_sized(
                                    [134.0, 28.0],
                                    egui::Button::new(
                                        egui::RichText::new(label).size(12.5).color(if selected {
                                            theme::accent()
                                        } else {
                                            theme::text()
                                        }),
                                    )
                                    .fill(if selected {
                                        theme::accent_soft()
                                    } else {
                                        egui::Color32::TRANSPARENT
                                    })
                                    .frame(false)
                                    .rounding(egui::Rounding::same(6.0)),
                                );
                                if resp.clicked() {
                                    self.settings_tab = tab;
                                }
                                ui.add_space(2.0);
                            }
                        });

                    // 右侧内容
                    egui::Frame::none()
                        .inner_margin(egui::Margin::symmetric(18.0, 14.0))
                        .show(ui, |ui| {
                            ui.set_width(552.0);
                            ui.set_height(total_h);
                            egui::ScrollArea::vertical().show(ui, |ui| match self.settings_tab {
                                SettingsTab::Storage => {
                                    field_caption(ui, "数据保存位置");
                                    ui.horizontal(|ui| {
                                        let w = (ui.available_width() - 84.0).max(160.0);
                                        text_field(
                                            ui,
                                            &mut self.data_dir_input,
                                            "",
                                            w,
                                            30.0,
                                            false,
                                        );
                                        ui.add_space(6.0);
                                        if secondary_button(ui, "浏览…", 72.0).clicked() {
                                            browse = true;
                                        }
                                    });
                                    ui.add_space(6.0);
                                    ui.label(
                                        egui::RichText::new(
                                            "主机、用户名与密码会以 AES-256-GCM 加密后保存在此目录下的 hosts.enc，不会明文落盘。",
                                        )
                                        .size(11.0)
                                        .color(theme::text_dim()),
                                    );

                                    ui.add_space(14.0);
                                    field_caption(ui, "导入 / 导出（JSON）");
                                    ui.horizontal(|ui| {
                                        if secondary_button(ui, "导出", 72.0).clicked() {
                                            do_export = true;
                                        }
                                        if secondary_button(ui, "导入", 72.0).clicked() {
                                            do_import = true;
                                        }
                                        if secondary_button(ui, "录屏回放", 92.0).clicked() {
                                            open_recordings = true;
                                        }
                                    });
                                    ui.add_space(4.0);
                                    ui.label(
                                        egui::RichText::new(
                                            "导出写入数据目录下的 hosts-export-<时间戳>.json；导入读取 heredoc 文件路径（下方输入框）。",
                                        )
                                        .size(11.0)
                                        .color(theme::text_dim()),
                                    );
                                    text_field(
                                        ui,
                                        &mut self.import_path,
                                        "导入文件路径",
                                        ui.available_width(),
                                        28.0,
                                        false,
                                    );
                                }
                                SettingsTab::General => {
                                    field_caption(ui, "主题");
                                    ui.horizontal(|ui| {
                                        for mode in [
                                            theme::ThemeMode::System,
                                            theme::ThemeMode::Dark,
                                            theme::ThemeMode::Light,
                                        ] {
                                            let selected = self.theme_mode == mode;
                                            let resp = ui.add_sized(
                                                [76.0, 26.0],
                                                egui::Button::new(
                                                    egui::RichText::new(mode.label()).size(12.0),
                                                )
                                                .fill(if selected {
                                                    theme::accent()
                                                } else {
                                                    theme::bg_elev_2()
                                                })
                                                .rounding(egui::Rounding::same(6.0)),
                                            );
                                            if resp.clicked() {
                                                self.set_theme_mode(ui.ctx(), mode);
                                            }
                                        }
                                    });
                                    ui.add_space(14.0);
                                    field_caption(ui, "主题强调色");
                                    ui.horizontal(|ui| {
                                        const SWATCHES: [(&str, u32); 7] = [
                                            ("默认", 0x2f81f7),
                                            ("蓝", 0x2f81f7),
                                            ("紫", 0xa371f7),
                                            ("绿", 0x3fb950),
                                            ("橙", 0xff8c42),
                                            ("粉", 0xff7ab6),
                                            ("红", 0xf85149),
                                        ];
                                        for (idx, (label, hex)) in SWATCHES.iter().enumerate() {
                                            let color = egui::Color32::from_rgb(
                                                ((hex >> 16) & 0xff) as u8,
                                                ((hex >> 8) & 0xff) as u8,
                                                (hex & 0xff) as u8,
                                            );
                                            let (rect, resp) = ui.allocate_exact_size(
                                                egui::vec2(22.0, 22.0),
                                                egui::Sense::click(),
                                            );
                                            ui.painter().circle_filled(rect.center(), 9.0, color);
                                            if theme::accent() == color {
                                                ui.painter().circle_stroke(
                                                    rect.center(),
                                                    10.5,
                                                    egui::Stroke::new(2.0_f32, theme::text()),
                                                );
                                            }
                                            if resp.on_hover_text(*label).clicked() {
                                                accent_pick = Some(if idx == 0 {
                                                    None
                                                } else {
                                                    Some(color)
                                                });
                                            }
                                        }
                                    });

                                    ui.add_space(14.0);
                                    field_caption(ui, "终端字体");
                                    ui.horizontal(|ui| {
                                        let mono = if self.term_ui_font {
                                            theme::bg_elev_2()
                                        } else {
                                            theme::accent()
                                        };
                                        let mono_fg = if self.term_ui_font {
                                            theme::text_dim()
                                        } else {
                                            egui::Color32::WHITE
                                        };
                                        if ui
                                            .add_sized(
                                                [84.0, 26.0],
                                                egui::Button::new(
                                                    egui::RichText::new("等宽")
                                                        .size(12.0)
                                                        .color(mono_fg),
                                                )
                                                .fill(mono)
                                                .rounding(egui::Rounding::same(6.0)),
                                            )
                                            .clicked()
                                        {
                                            self.term_ui_font = false;
                                        }
                                        ui.add_space(6.0);
                                        let ui_fill = if self.term_ui_font {
                                            theme::accent()
                                        } else {
                                            theme::bg_elev_2()
                                        };
                                        let ui_fg = if self.term_ui_font {
                                            egui::Color32::WHITE
                                        } else {
                                            theme::text_dim()
                                        };
                                        if ui
                                            .add_sized(
                                                [84.0, 26.0],
                                                egui::Button::new(
                                                    egui::RichText::new("界面字体")
                                                        .size(12.0)
                                                        .color(ui_fg),
                                                )
                                                .fill(ui_fill)
                                                .rounding(egui::Rounding::same(6.0)),
                                            )
                                            .clicked()
                                        {
                                            self.term_ui_font = true;
                                        }
                                    });

                                    ui.add_space(14.0);
                                    field_caption(ui, "终端字号");
                                    ui.add(
                                        egui::Slider::new(&mut self.font_size, 9.0..=28.0)
                                            .step_by(1.0),
                                    );
                                    ui.add_space(8.0);
                                    field_caption(ui, "行高（100 = 1.0 倍）");
                                    ui.add(egui::Slider::new(&mut self.line_height, 80..=200));
                                    ui.add_space(8.0);
                                    field_caption(ui, "字间距（像素）");
                                    ui.add(
                                        egui::Slider::new(&mut self.letter_spacing, 0.0..=8.0)
                                            .step_by(0.5),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        egui::RichText::new(
                                            "终端内可用 Ctrl + 滚轮缩放字号；行高/字距即时生效。",
                                        )
                                        .size(11.0)
                                        .color(theme::text_dim()),
                                    );
                                }
                                SettingsTab::Host => {
                                    field_caption(ui, "保活间隔（秒，0 表示关闭）");
                                    text_field(
                                        ui,
                                        &mut self.keepalive_input,
                                        "",
                                        120.0,
                                        30.0,
                                        false,
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        egui::RichText::new(
                                            "连接空闲时按该间隔发送 keepalive，避免被服务端断开。",
                                        )
                                        .size(11.0)
                                        .color(theme::text_dim()),
                                    );
                                }
                                SettingsTab::Ai => {
                                    ui.label(
                                        egui::RichText::new("MCP 服务器（供 AI 客户端调用）")
                                            .size(13.0)
                                            .strong(),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        egui::RichText::new(
                                            "AI 客户端调用时需要在请求头携带访问令牌（Authorization: Bearer），命令会经过危险命令拦截与敏感信息脱敏。",
                                        )
                                        .size(11.0)
                                        .color(theme::text_dim()),
                                    );
                                    ui.add_space(10.0);
                                    let mut enabled = self.mcp_ui.enabled;
                                    if ui.checkbox(&mut enabled, "启用 MCP 服务").changed() {
                                        self.mcp_toggle(enabled);
                                    }
                                    ui.add_space(8.0);
                                    field_caption(ui, "监听端口");
                                    let mut port = self.mcp_ui.port.clone();
                                    if text_field(ui, &mut port, "", 120.0, 30.0, false).changed()
                                    {
                                        self.mcp_ui.port = port;
                                    }
                                    ui.add_space(8.0);
                                    field_caption(ui, "服务地址");
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "http://127.0.0.1:{}/mcp",
                                            self.mcp_ui.port.trim()
                                        ))
                                        .size(12.0)
                                        .color(theme::text_dim()),
                                    );
                                    ui.add_space(12.0);
                                    field_caption(ui, "申请访问令牌");
                                    ui.horizontal(|ui| {
                                        for (label, minutes) in [
                                            ("15 分钟", 15i64),
                                            ("1 小时", 60),
                                            ("8 小时", 480),
                                            ("24 小时", 1440),
                                        ] {
                                            if secondary_button(ui, label, 74.0).clicked() {
                                                self.mcp_issue_token(minutes);
                                            }
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("立即失效").size(12.0),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            self.mcp_revoke();
                                        }
                                    });
                                    ui.add_space(8.0);
                                    let token_text = if self.mcp_ui.has_token {
                                        format!(
                                            "当前令牌有效，剩余 {} 分钟",
                                            ((self.mcp_ui.until - now_ms()) / 60_000).max(0)
                                        )
                                    } else {
                                        "暂无有效令牌".to_string()
                                    };
                                    ui.label(
                                        egui::RichText::new(token_text)
                                            .size(11.5)
                                            .color(theme::text_dim()),
                                    );
                                    if let Some(token) = self.mcp_ui.fresh_token.clone() {
                                        ui.add_space(6.0);
                                        ui.label(
                                            egui::RichText::new("请立即复制（只显示一次）：")
                                                .size(11.0)
                                                .color(theme::yellow()),
                                        );
                                        let mut shown = token;
                                        ui.add_sized(
                                            [ui.available_width(), 30.0],
                                            egui::TextEdit::singleline(&mut shown),
                                        );
                                    }
                                    if !self.mcp_ui.error.is_empty() {
                                        ui.add_space(6.0);
                                        ui.label(
                                            egui::RichText::new(self.mcp_ui.error.as_str())
                                                .size(11.5)
                                                .color(theme::danger()),
                                        );
                                    }
                                }
                                SettingsTab::About => {
                                    ui.horizontal(|ui| {
                                        let (icon, _) = ui.allocate_exact_size(
                                            egui::vec2(18.0, 18.0),
                                            egui::Sense::hover(),
                                        );
                                        draw_bolt(ui.painter(), icon, theme::accent());
                                        ui.add_space(4.0);
                                        ui.label(egui::RichText::new("SSH LINK").size(16.0).strong());
                                    });
                                    ui.add_space(12.0);
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "当前版本  v{}",
                                            env!("CARGO_PKG_VERSION")
                                        ))
                                        .size(12.0),
                                    );
                                    ui.add_space(4.0);
                                    ui.label(
                                        egui::RichText::new("https://github.com/kesry/ssh-link")
                                            .size(12.0)
                                            .color(theme::accent()),
                                    );
                                    ui.add_space(4.0);
                                    ui.label(
                                        egui::RichText::new("作者 kesry · 2011939212@qq.com")
                                            .size(12.0)
                                            .color(theme::text_dim()),
                                    );
                                    ui.add_space(14.0);
                                    ui.horizontal(|ui| {
                                        if secondary_button(ui, "检查更新", 92.0).clicked() {
                                            check_update = true;
                                        }
                                        if secondary_button(ui, "下载页面", 92.0).clicked() {
                                            open_url(
                                                "https://github.com/kesry/ssh-link/releases/latest",
                                            );
                                        }
                                    });
                                }
                            });
                        });
                });

                // 底部按钮
                ui.separator();
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(12.0);
                        if primary_button(ui, "保存", 76.0, 28.0).clicked() {
                            save = true;
                        }
                        ui.add_space(8.0);
                        if secondary_button(ui, "关闭", 76.0).clicked() {
                            self.show_settings = false;
                        }
                    });
                });
                ui.add_space(8.0);
            });
        if close_req {
            open = false;
        }

        if open_recordings {
            self.refresh_recordings();
            self.show_recordings = true;
        }
        if check_update {
            self.status_line = format!(
                "当前 v{}，最新版本请见 GitHub Releases",
                env!("CARGO_PKG_VERSION")
            );
            open_url("https://github.com/kesry/ssh-link/releases/latest");
        }
        if do_export {
            match self.export_hosts() {
                Ok(path) => self.status_line = format!("已导出：{path}"),
                Err(e) => self.status_line = format!("导出失败：{e}"),
            }
        }
        if do_import {
            match self.import_hosts() {
                Ok(n) => {
                    self.reload_hosts();
                    self.status_line = format!("已导入 {n} 台主机");
                }
                Err(e) => self.status_line = format!("导入失败：{e}"),
            }
        }
        if let Some(choice) = accent_pick {
            theme::set_accent(choice);
            let hex = choice
                .map(|c| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()))
                .unwrap_or_default();
            self.accent_hex = hex;
            theme::apply(ctx);
        }
        if browse {
            let start = PathBuf::from(self.data_dir_input.trim());
            self.dir_picker = Some(DirPicker::new(DirTarget::Settings, start));
        }
        if save {
            let mut view = self.store.settings_view();
            let dir = self.data_dir_input.trim().to_string();
            view.data_dir = if dir.is_empty() { None } else { Some(dir) };
            view.font_size = self.font_size.round() as u32;
            view.line_height = self.line_height;
            view.letter_spacing = self.letter_spacing.round() as u32;
            view.font_family = if self.term_ui_font {
                "ui".to_string()
            } else {
                "mono".to_string()
            };
            view.accent = self.accent_hex.clone();
            view.keepalive_interval = self.keepalive_input.trim().parse().unwrap_or(30);
            if let Ok(p) = self.mcp_ui.port.trim().parse::<u16>() {
                view.mcp_port = p;
            }
            match self.store.save_settings(view) {
                Ok(_) => {
                    self.status_line = "设置已保存".to_string();
                    self.reload_hosts();
                }
                Err(e) => self.status_line = format!("保存失败：{e}"),
            }
        }
        if !open {
            self.show_settings = false;
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 跟随系统 / 固定主题：与当前 visuals 不一致时重新应用样式。
        theme::ensure(ctx, self.theme_mode);
        // 回放推进
        if let Some(pb) = self.playback.as_mut() {
            pb.advance(1.0 / 60.0);
        }
        self.pump_session_events();
        self.pump_send_queue();
        self.pump_ui_msgs();
        self.refresh_metrics_if_needed();
        ctx.request_repaint_after(Duration::from_millis(50));

        // 标题栏在锁定态也要画：否则窗口没有可拖动区域，无法移动。
        egui::TopBottomPanel::top("chrome")
            .exact_height(theme::CHROME_H)
            .frame(egui::Frame::none().fill(theme::bg_elev()))
            .show(ctx, |ui| self.chrome(ui));

        if self.needs_setup || self.locked {
            self.unlock_screen(ctx);
            // 初始化页里点「浏览…」同样需要把选择器画出来
            self.dir_picker_window(ctx);
            handle_edge_resize(ctx);
            return;
        }

        egui::TopBottomPanel::top("tabs")
            .exact_height(theme::TABBAR_H)
            .frame(egui::Frame::none().fill(theme::bg_elev()))
            .show(ctx, |ui| self.tab_bar(ui));

        egui::TopBottomPanel::bottom("status")
            .exact_height(theme::STATUSBAR_H)
            .frame(egui::Frame::none().fill(theme::bg_elev()))
            .show(ctx, |ui| self.status_bar(ui));

        // 左列：主机 + 目录（8px 间距，卡片式）
        egui::SidePanel::left("left_column")
            .resizable(true)
            .min_width(240.0)
            .default_width(300.0)
            .frame(
                egui::Frame::none()
                    .fill(theme::bg())
                    .inner_margin(egui::Margin {
                        left: 8.0,
                        right: 4.0,
                        top: 8.0,
                        bottom: 8.0,
                    }),
            )
            .show(ctx, |ui| {
                // 主机 / 目录：中间可拖拽调整高度
                egui::TopBottomPanel::top("hosts_box")
                    .resizable(true)
                    .default_height(280.0)
                    .height_range(egui::Rangef::new(120.0, 2400.0))
                    .frame(egui::Frame::none())
                    .show_inside(ui, |ui| self.host_panel(ui));
                // 目录面板填满剩余空间
                self.files_panel(ui);
            });

        // 右列：状态 / 系统
        egui::SidePanel::right("right_column")
            .resizable(true)
            .min_width(260.0)
            .default_width(300.0)
            .frame(
                egui::Frame::none()
                    .fill(theme::bg())
                    .inner_margin(egui::Margin {
                        left: 4.0,
                        right: 8.0,
                        top: 8.0,
                        bottom: 8.0,
                    }),
            )
            .show(ctx, |ui| self.system_panel(ui));

        // 中间：终端 + 命令栏 + 发送面板，同属一张卡片
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(theme::bg())
                    .inner_margin(egui::Margin {
                        left: 4.0,
                        right: 4.0,
                        top: 8.0,
                        bottom: 8.0,
                    }),
            )
            .show(ctx, |ui| {
                panel_frame().show(ui, |ui| {
                    egui::TopBottomPanel::bottom("sendpanel")
                        .resizable(true)
                        .default_height(170.0)
                        .height_range(egui::Rangef::new(120.0, 520.0))
                        .frame(egui::Frame::none().fill(theme::bg_elev()))
                        .show_inside(ui, |ui| self.send_panel(ui));
                    egui::TopBottomPanel::bottom("cmdbar")
                        .exact_height(theme::COMMAND_H)
                        .frame(egui::Frame::none().fill(theme::bg_elev()))
                        .show_inside(ui, |ui| self.command_bar(ui));
                    egui::Frame::none()
                        .fill(theme::bg())
                        .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                        .show(ui, |ui| self.terminal_panel(ui));
                });
            });

        self.host_editor_window(ctx);
        self.tunnels_window(ctx);
        self.adb_window(ctx);
        self.mcp_window(ctx);
        self.settings_window(ctx);
        self.dir_picker_window(ctx);
        self.cmd_popup_window(ctx);
        self.quick_connect_window(ctx);
        self.recordings_window(ctx);
        self.playback_window(ctx);
        self.handle_input(ctx);
        handle_edge_resize(ctx);
    }
}

// ---------------------------------------------------------------------------
// 小工具
// ---------------------------------------------------------------------------

/// 把十六进制字符串解析成字节（忽略空白）。
fn hex_to_bytes(input: &str) -> Result<Vec<u8>, String> {
    if input.len() % 2 != 0 {
        return Err("十六进制字符个数必须为偶数".to_string());
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i + 1 < bytes.len() {
        let hi = (bytes[i] as char)
            .to_digit(16)
            .ok_or_else(|| "包含非十六进制字符".to_string())?;
        let lo = (bytes[i + 1] as char)
            .to_digit(16)
            .ok_or_else(|| "包含非十六进制字符".to_string())?;
        out.push((hi * 16 + lo) as u8);
        i += 2;
    }
    Ok(out)
}

/// 标题栏左上角的三色窗口按钮。
fn window_dot(ui: &mut egui::Ui, color: egui::Color32, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::click());
    let fill = if resp.hovered() {
        color.gamma_multiply(1.15)
    } else {
        color
    };
    ui.painter().circle_filled(rect.center(), 6.0, fill);
    resp.on_hover_text(tip)
}

/// 闪电（应用标识）。
fn draw_bolt(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let (w, h) = (rect.width(), rect.height());
    let at = |x: f32, y: f32| egui::pos2(rect.min.x + x * w, rect.min.y + y * h);
    painter.add(egui::Shape::convex_polygon(
        vec![at(0.56, 0.08), at(0.20, 0.56), at(0.50, 0.56)],
        color,
        egui::Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![at(0.78, 0.40), at(0.48, 0.40), at(0.42, 0.94)],
        color,
        egui::Stroke::NONE,
    ));
}

/// 小三角（目录 / 播放）。
fn draw_triangle(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let (w, h) = (rect.width(), rect.height());
    painter.add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(rect.min.x + 0.28 * w, rect.min.y + 0.18 * h),
            egui::pos2(rect.min.x + 0.28 * w, rect.min.y + 0.82 * h),
            egui::pos2(rect.min.x + 0.78 * w, rect.min.y + 0.50 * h),
        ],
        color,
        egui::Stroke::NONE,
    ));
}

/// 月亮 / 太阳（主题切换）。
fn draw_theme_icon(painter: &egui::Painter, rect: egui::Rect, light: bool, color: egui::Color32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.30;
    if light {
        painter.circle_filled(c, r, color);
        for i in 0..8 {
            let a = std::f32::consts::TAU * (i as f32) / 8.0;
            let dir = egui::vec2(a.cos(), a.sin());
            painter.line_segment(
                [c + dir * (r + 1.5), c + dir * (r + 3.5)],
                egui::Stroke::new(1.2_f32, color),
            );
        }
    } else {
        painter.circle_filled(c, r, color);
        painter.circle_filled(
            c + egui::vec2(r * 0.55, -r * 0.35),
            r * 0.92,
            theme::bg_elev(),
        );
    }
}

/// 顶栏里的纯文字按钮（避免字体缺字）。
fn toolbar_text(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).size(12.5).color(theme::text())).frame(false),
    )
}

/// 统一的卡片容器。
fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::none()
        .fill(theme::bg_panel())
        .stroke(egui::Stroke::new(1.0_f32, theme::border_subtle()))
        .rounding(egui::Rounding::same(theme::radius()))
        .inner_margin(egui::Margin::same(12.0))
        .show(ui, add)
        .inner
}

/// 细条形占用指示（CPU / 内存 / 交换）。
fn meter(ui: &mut egui::Ui, label: &str, value: f32, detail: &str) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(label)
                .size(11.5)
                .color(theme::text_dim()),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(format!("{value:.0}%"))
                    .size(11.5)
                    .color(theme::text()),
            );
        });
    });
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 6.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, egui::Rounding::same(3.0), theme::bg_elev_2());
    let ratio = (value / 100.0).clamp(0.0, 1.0);
    if ratio > 0.0 {
        let filled =
            egui::Rect::from_min_size(rect.min, egui::vec2(rect.width() * ratio, rect.height()));
        let color = if value >= 90.0 {
            theme::danger()
        } else if value >= 70.0 {
            theme::yellow()
        } else {
            theme::accent()
        };
        ui.painter()
            .rect_filled(filled, egui::Rounding::same(3.0), color);
    }
    if !detail.is_empty() {
        ui.label(
            egui::RichText::new(detail)
                .size(10.5)
                .color(theme::text_dim()),
        );
    }
}

/// `.panel`：卡片容器（--bg-elev + 1px --border + radius 10）。
fn panel_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(theme::bg_elev())
        .stroke(egui::Stroke::new(1.0_f32, theme::border()))
        .rounding(egui::Rounding::same(theme::radius()))
}

/// `.panel-head`：7px/10px 内距，标题 12px 600 次级色，右侧动作区。
fn panel_head(ui: &mut egui::Ui, title: &str, actions: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .inner_margin(egui::Margin::symmetric(10.0, 7.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(title)
                        .size(12.0)
                        .strong()
                        .color(theme::text_dim()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    actions(ui);
                });
            });
        });
    let rect = ui.max_rect();
    let _ = rect;
}

/// 分段按钮（.seg）：选中为主色实心，未选中为浅底细边。
fn segment(ui: &mut egui::Ui, selected: bool, text: &str) -> egui::Response {
    let (fill, color) = if selected {
        (theme::accent(), egui::Color32::WHITE)
    } else {
        (theme::bg_elev_2(), theme::text_dim())
    };
    ui.add_sized(
        [46.0, 24.0],
        egui::Button::new(egui::RichText::new(text).size(11.5).color(color))
            .fill(fill)
            .rounding(egui::Rounding::same(6.0)),
    )
}

/// 面板头里的小图标按钮（22x20）。
fn head_icon(ui: &mut egui::Ui, glyph: &str, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(22.0, 20.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, egui::Rounding::same(5.0), theme::bg_elev_2());
    }
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        glyph,
        egui::FontId::proportional(12.0),
        if resp.hovered() {
            theme::text()
        } else {
            theme::text_dim()
        },
    );
    resp.on_hover_text(tip)
}

/// 单行输入框：固定高度 + 居中文字（egui 默认贴顶，观感很差）。
fn text_field(
    ui: &mut egui::Ui,
    value: &mut String,
    hint: &str,
    width: f32,
    height: f32,
    password: bool,
) -> egui::Response {
    // 13px 文字在 height 高度里垂直居中所需的上下留白
    let pad = ((height - 18.0) * 0.5).max(2.0);
    let mut edit = egui::TextEdit::singleline(value)
        .hint_text(hint)
        .margin(egui::Margin::symmetric(8.0, pad));
    if password {
        edit = edit.password(true);
    }
    ui.add_sized([width, height], edit)
}

/// 表单字段标题（截图同款：小号、弱色、左对齐，紧贴输入框）。
fn field_caption(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .size(12.0)
            .color(theme::text_dim()),
    );
    ui.add_space(6.0);
}

/// 主按钮（系统蓝、白字，支持固定宽度）。
fn primary_button(ui: &mut egui::Ui, text: &str, width: f32, height: f32) -> egui::Response {
    ui.add_sized(
        [width, height],
        egui::Button::new(
            egui::RichText::new(text)
                .size(13.0)
                .color(egui::Color32::WHITE),
        )
        .fill(theme::accent())
        .rounding(egui::Rounding::same(6.0)),
    )
}

/// 次级按钮（macOS：白底细边）。
fn secondary_button(ui: &mut egui::Ui, text: &str, width: f32) -> egui::Response {
    ui.add_sized(
        [width, 26.0],
        egui::Button::new(egui::RichText::new(text).size(13.0))
            .fill(theme::bg_elev_2())
            .rounding(egui::Rounding::same(6.0)),
    )
}

/// 表单行宽度（macOS：标签右对齐 + 右侧控件固定宽度）。
const FORM_LABEL_W: f32 = 92.0;
const FORM_FIELD_W: f32 = 232.0;

/// 一行 macOS 表单：左侧标签右对齐，右侧控件固定宽度。
#[allow(dead_code)]
fn form_row(ui: &mut egui::Ui, label: &str, field: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.add_space(2.0);
        ui.allocate_ui_with_layout(
            egui::vec2(FORM_LABEL_W, theme::CONTROL_H),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.label(egui::RichText::new(label).size(13.0).color(theme::text()));
            },
        );
        ui.add_space(10.0);
        ui.allocate_ui_with_layout(
            egui::vec2(FORM_FIELD_W, theme::CONTROL_H),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_width(FORM_FIELD_W);
                field(ui);
            },
        );
    });
}

/// sheet 底部的按钮行（macOS：右下角，次要在左、主按钮在右）。
#[allow(dead_code)]
fn sheet_buttons(ui: &mut egui::Ui, primary: &str) -> (bool, bool) {
    let mut cancel = false;
    let mut ok = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if primary_button(ui, primary, 84.0, 26.0).clicked() {
                ok = true;
            }
            ui.add_space(8.0);
            if secondary_button(ui, "取消", 68.0).clicked() {
                cancel = true;
            }
        });
    });
    (cancel, ok)
}

/// macOS 风格 sheet 卡片：居中、白底、圆角 12、内部留白 22。
#[allow(dead_code)]
fn sheet_card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space((ui.available_height() * 0.16).max(36.0));
    ui.vertical_centered(|ui| {
        egui::Frame::none()
            .fill(theme::bg_panel())
            .stroke(egui::Stroke::new(1.0_f32, theme::border_subtle()))
            .rounding(egui::Rounding::same(theme::radius()))
            .inner_margin(egui::Margin::same(22.0))
            .show(ui, |ui| {
                ui.set_width(380.0);
                add(ui);
            });
    });
}

/// sheet 顶部的图标 + 标题 + 副标题（macOS 统一排版）。
#[allow(dead_code)]
fn sheet_header(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    ui.vertical_centered(|ui| {
        // 应用图标：圆角方块 + 闪电
        let (rect, _) = ui.allocate_exact_size(egui::vec2(56.0, 56.0), egui::Sense::hover());
        ui.painter()
            .rect_filled(rect, egui::Rounding::same(14.0), theme::accent());
        let bolt = egui::Rect::from_center_size(rect.center(), egui::vec2(26.0, 26.0));
        draw_bolt(ui.painter(), bolt, egui::Color32::WHITE);
        ui.add_space(10.0);
        ui.label(egui::RichText::new(title).size(17.0).strong());
        ui.add_space(3.0);
        ui.label(
            egui::RichText::new(subtitle)
                .size(12.0)
                .color(theme::text_dim()),
        );
    });
}

/// 模态遮罩：全屏半透明层，吞掉点击，让下面的界面不可交互。
fn dim_background(ctx: &egui::Context, id: &str) {
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new(("modal-dim", id)))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click_and_drag());
            ui.painter()
                .rect_filled(rect, 0.0, egui::Color32::from_black_alpha(120));
        });
}

/// 模态卡片的标题栏：左标题、右关闭按钮；返回 true 表示请求关闭。
fn modal_header(ui: &mut egui::Ui, title: &str) -> bool {
    let mut close = false;
    egui::Frame::none()
        .inner_margin(egui::Margin::symmetric(16.0, 11.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(title).size(13.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(22.0, 20.0), egui::Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            egui::Rounding::same(5.0),
                            theme::bg_elev_2(),
                        );
                    }
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "×",
                        egui::FontId::proportional(14.0),
                        if resp.hovered() {
                            theme::danger()
                        } else {
                            theme::text_dim()
                        },
                    );
                    if resp.clicked() {
                        close = true;
                    }
                });
            });
        });
    ui.painter().hline(
        ui.max_rect().x_range(),
        ui.cursor().top(),
        egui::Stroke::new(1.0_f32, theme::border_subtle()),
    );
    close
}

/// 模态卡片容器：无系统标题栏 + 卡片外观 + 居中。
fn modal_window<'a>(
    _ctx: &egui::Context,
    id: &str,
    width: f32,
    height: Option<f32>,
) -> egui::Window<'a> {
    let mut win = egui::Window::new(id)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .order(egui::Order::Foreground)
        .frame(
            egui::Frame::none()
                .fill(theme::bg_panel())
                .stroke(egui::Stroke::new(1.0_f32, theme::border()))
                .rounding(egui::Rounding::same(theme::radius()))
                .inner_margin(egui::Margin::same(0.0)),
        );
    win = if let Some(h) = height {
        win.fixed_size(egui::vec2(width, h))
    } else {
        win.default_width(width).min_width(width).max_width(width)
    };
    win
}

/// 用系统默认程序打开链接（不引入额外依赖）。
fn open_url(url: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("rundll32")
            .arg("url.dll,FileProtocolHandler")
            .arg(url)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

/// 取出终端选区文本（按行拼接，行尾去空格）。
fn selected_text(
    term: Option<&Term>,
    start: Option<(u16, u16)>,
    end: Option<(u16, u16)>,
) -> Option<String> {
    let term = term?;
    let (a, b) = (start?, end?);
    let (start, end) = if a <= b { (a, b) } else { (b, a) };
    let screen = term.parser.screen();
    let mut lines: Vec<String> = Vec::new();
    for row in start.0..=end.0 {
        let from = if row == start.0 { start.1 } else { 0 };
        let to = if row == end.0 { end.1 } else { 400 };
        let mut line = String::new();
        for col in from..=to {
            if let Some(cell) = screen.cell(row, col) {
                line.push_str(&cell.contents());
            }
        }
        lines.push(line.trim_end().to_string());
    }
    let text = lines.join("\n");
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

/// 读取 asciicast v2 录屏文件，返回 (事件列表, 时长)。
fn load_cast(path: &str) -> Result<Vec<(f64, String)>, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut events = Vec::new();
    for line in raw.lines().skip(1) {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let value: serde_json::Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let arr = value.as_array().ok_or("格式错误")?;
        if arr.len() < 3 {
            continue;
        }
        let t = arr[0].as_f64().unwrap_or(0.0);
        let data = arr[2].as_str().unwrap_or("").to_string();
        events.push((t, data));
    }
    Ok(events)
}

/// 本地时间（HH:MM:SS）。用系统时间 + 本地时区偏移近似换算。
fn clock_text() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // 时区偏移（秒）：优先 TZ_OFFSET_HOURS，其次按中国时区 +8 处理
    let offset_hours: i64 = std::env::var("TZ_OFFSET_HOURS")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(8);
    let local = secs as i64 + offset_hours * 3600;
    let (h, m, sec) = ((local / 3600) % 24, (local / 60) % 60, local % 60);
    format!("{h:02}:{m:02}:{sec:02}")
}

/// 会话状态对应的指示灯颜色。
fn status_color(status: SessionStatus) -> egui::Color32 {
    match status {
        SessionStatus::Connecting => theme::yellow(),
        SessionStatus::Connected => theme::green(),
        SessionStatus::Error => theme::danger(),
        SessionStatus::Closed => theme::text_dim(),
    }
}

/// 标签栏右侧的轻量工具按钮。
fn tool_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(egui::RichText::new(label).size(12.0)).frame(false),
    )
}

/// 无边框窗口的四边/四角缩放。
fn handle_edge_resize(ctx: &egui::Context) {
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let rect = ctx.screen_rect();
    const M: f32 = 6.0;
    let left = pos.x <= rect.left() + M;
    let right = pos.x >= rect.right() - M;
    let top = pos.y <= rect.top() + M;
    let bottom = pos.y >= rect.bottom() - M;

    use egui::viewport::ResizeDirection as Dir;
    let (dir, cursor) = match (left, right, top, bottom) {
        (true, _, true, _) => (Dir::NorthWest, egui::CursorIcon::ResizeNwSe),
        (true, _, _, true) => (Dir::SouthWest, egui::CursorIcon::ResizeNeSw),
        (_, true, true, _) => (Dir::NorthEast, egui::CursorIcon::ResizeNeSw),
        (_, true, _, true) => (Dir::SouthEast, egui::CursorIcon::ResizeNwSe),
        (true, _, _, _) => (Dir::West, egui::CursorIcon::ResizeHorizontal),
        (_, true, _, _) => (Dir::East, egui::CursorIcon::ResizeHorizontal),
        (_, _, true, _) => (Dir::North, egui::CursorIcon::ResizeVertical),
        (_, _, _, true) => (Dir::South, egui::CursorIcon::ResizeVertical),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
    }
}

fn status_text(status: SessionStatus) -> &'static str {
    match status {
        SessionStatus::Connecting => "连接中…",
        SessionStatus::Connected => "已连接",
        SessionStatus::Error => "连接失败",
        SessionStatus::Closed => "已断开",
    }
}

fn human_bytes(v: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = v as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{v} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn vt_color(color: vt100::Color, default: egui::Color32) -> egui::Color32 {
    match color {
        vt100::Color::Default => default,
        vt100::Color::Rgb(r, g, b) => egui::Color32::from_rgb(r, g, b),
        vt100::Color::Idx(idx) => ansi_color(idx),
    }
}

fn ansi_color(idx: u8) -> egui::Color32 {
    const BASE: [(u8, u8, u8); 16] = [
        (0, 0, 0),
        (205, 49, 49),
        (13, 188, 121),
        (229, 229, 16),
        (36, 114, 200),
        (188, 63, 188),
        (17, 168, 205),
        (229, 229, 229),
        (102, 102, 102),
        (241, 76, 76),
        (35, 209, 139),
        (245, 245, 67),
        (59, 142, 234),
        (214, 112, 214),
        (41, 184, 219),
        (255, 255, 255),
    ];
    if idx < 16 {
        let (r, g, b) = BASE[idx as usize];
        return egui::Color32::from_rgb(r, g, b);
    }
    if idx < 232 {
        let i = idx - 16;
        let scale = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
        return egui::Color32::from_rgb(scale(i / 36 % 6), scale(i / 6 % 6), scale(i % 6));
    }
    let level = 8 + (idx - 232) * 10;
    egui::Color32::from_rgb(level, level, level)
}

fn key_bytes(key: egui::Key, modifiers: egui::Modifiers) -> Vec<u8> {
    use egui::Key;
    if modifiers.ctrl {
        if let Some(ch) = key.name().chars().next() {
            if ch.is_ascii_alphabetic() {
                return vec![ch.to_ascii_uppercase() as u8 - b'A' + 1];
            }
        }
    }
    match key {
        Key::Enter => vec![b'\r'],
        Key::Backspace => vec![0x7f],
        Key::Tab => vec![b'\t'],
        Key::Escape => vec![0x1b],
        Key::ArrowUp => b"\x1b[A".to_vec(),
        Key::ArrowDown => b"\x1b[B".to_vec(),
        Key::ArrowRight => b"\x1b[C".to_vec(),
        Key::ArrowLeft => b"\x1b[D".to_vec(),
        Key::Home => b"\x1b[H".to_vec(),
        Key::End => b"\x1b[F".to_vec(),
        Key::PageUp => b"\x1b[5~".to_vec(),
        Key::PageDown => b"\x1b[6~".to_vec(),
        Key::Delete => b"\x1b[3~".to_vec(),
        _ => Vec::new(),
    }
}

fn config_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("ssh-link");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".config").join("ssh-link");
    }
    PathBuf::from(".ssh-link")
}

/// 常见系统中文字体位置（按优先级）。
fn cjk_font_candidates() -> Vec<PathBuf> {
    let mut list: Vec<PathBuf> = Vec::new();
    // 允许用户显式指定。
    if let Ok(p) = std::env::var("SSH_LINK_FONT") {
        if !p.trim().is_empty() {
            list.push(PathBuf::from(p));
        }
    }
    #[cfg(windows)]
    {
        for name in [
            "msyh.ttc",
            "msyh.ttf",
            "msyhl.ttc",
            "simhei.ttf",
            "simsun.ttc",
            "Deng.ttf",
        ] {
            list.push(PathBuf::from(format!("C:\\Windows\\Fonts\\{name}")));
        }
        if let Ok(windir) = std::env::var("WINDIR") {
            for name in ["msyh.ttc", "simhei.ttf", "simsun.ttc"] {
                list.push(PathBuf::from(&windir).join("Fonts").join(name));
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        for p in [
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/STHeiti Light.ttc",
            "/Library/Fonts/Arial Unicode.ttf",
        ] {
            list.push(PathBuf::from(p));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for p in [
            "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJKsc-Regular.otf",
            "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
            "/usr/share/fonts/truetype/arphic/uming.ttc",
            "/usr/share/fonts/truetype/fonts-japanese-gothic.ttf",
        ] {
            list.push(PathBuf::from(p));
        }
    }
    list
}

/// egui 自带字体没有中日韩字形，这里补一个系统字体作为回退，否则中文显示为方块。
/// 系统界面字体位置（macOS 上是 SF Pro，Windows 上是 Segoe UI）。
fn ui_font_candidates() -> Vec<PathBuf> {
    let mut list: Vec<PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("SSH_LINK_UI_FONT") {
        if !p.trim().is_empty() {
            list.push(PathBuf::from(p));
        }
    }
    #[cfg(target_os = "macos")]
    {
        for p in [
            "/System/Library/Fonts/SFNS.ttf",
            "/System/Library/Fonts/SFNSDisplay.ttf",
            "/System/Library/Fonts/Helvetica.ttc",
            "/Library/Fonts/Arial.ttf",
        ] {
            list.push(PathBuf::from(p));
        }
    }
    #[cfg(windows)]
    {
        for name in ["segoeui.ttf", "segoeuib.ttf", "tahoma.ttf"] {
            list.push(PathBuf::from(format!("C:\\Windows\\Fonts\\{name}")));
        }
        if let Ok(windir) = std::env::var("WINDIR") {
            for name in ["segoeui.ttf", "tahoma.ttf"] {
                list.push(PathBuf::from(&windir).join("Fonts").join(name));
            }
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for p in [
            "/usr/share/fonts/truetype/inter/Inter-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        ] {
            list.push(PathBuf::from(p));
        }
    }
    list
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    // 系统 UI 字体作为首选比例字体（macOS 观感的关键：SF Pro / Segoe UI）
    if let Some(bytes) = ui_font_candidates()
        .into_iter()
        .find(|p| p.exists())
        .and_then(|p| std::fs::read(p).ok())
    {
        fonts
            .font_data
            .insert("ui".to_owned(), egui::FontData::from_owned(bytes));
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "ui".to_owned());
    }

    // 中文字形回退
    if let Some(bytes) = cjk_font_candidates()
        .into_iter()
        .find(|p| p.exists())
        .and_then(|p| std::fs::read(p).ok())
    {
        fonts
            .font_data
            .insert("cjk".to_owned(), egui::FontData::from_owned(bytes));
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push("cjk".to_owned());
        }
    }

    ctx.set_fonts(fonts);
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([960.0, 600.0])
            // Web 版是自绘标题栏，这里同样不要系统边框。
            .with_decorations(false),
        ..Default::default()
    };
    eframe::run_native(
        "SSH LINK",
        options,
        Box::new(|cc| {
            install_fonts(&cc.egui_ctx);
            let app = App::new();
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )
}
