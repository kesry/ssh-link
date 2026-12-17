//! ssh-link 原生桌面端。
//!
//! 完全基于 `egui`（立即模式 GUI）与 `ssh_link_core`，不经过 webview，与原有的
//! Tauri/Web 版共用同一套连接、加密与存储实现（同一份 hosts.enc 与设置）。
//!
//! 当前覆盖日常主流程：解锁 → 主机列表 → 连接 → 终端交互 → 断开 → 设置。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui;
use ssh_link_core::{HostConfig, SessionEvent, SessionManager, SessionStatus, Store};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

/// 一个终端会话。
struct Term {
    id: String,
    name: String,
    status: SessionStatus,
    message: String,
    parser: vt100::Parser,
    /// 最近一次的网格尺寸，避免每帧重复 resize。
    grid: (u16, u16),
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
        }
    }
}

struct App {
    store: Arc<Store>,
    rt: Runtime,
    manager: SessionManager,
    events: mpsc::UnboundedReceiver<SessionEvent>,

    hosts: Vec<HostConfig>,
    hosts_error: String,

    // 主密码状态
    locked: bool,
    password: String,
    unlock_error: String,

    active: Option<Term>,
    terminal_focused: bool,

    font_size: f32,
    data_dir_input: String,
    show_settings: bool,
    status_line: String,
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

        let view = store.settings_view();
        let font_size = view.font_size.max(9) as f32;
        let data_dir_input = view.data_dir.clone().unwrap_or_default();
        let locked = store.is_locked();

        let mut app = Self {
            store,
            rt,
            manager,
            events: rx,
            hosts: Vec::new(),
            hosts_error: String::new(),
            locked,
            password: String::new(),
            unlock_error: String::new(),
            active: None,
            terminal_focused: false,
            font_size,
            data_dir_input,
            show_settings: false,
            status_line: String::new(),
        };
        if !app.locked {
            app.reload_hosts();
        }
        app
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

    fn connect(&mut self, host: HostConfig, cols: u16, rows: u16) {
        if let Some(old) = self.active.take() {
            self.manager.close(&old.id);
        }
        let name = if host.name.trim().is_empty() {
            format!("{}@{}", host.username, host.host)
        } else {
            host.name.clone()
        };
        let host_id = host.id.clone();
        let (info, task) = self.manager.spawn(host, cols as u32, rows as u32);
        self.rt.spawn(task.run());
        let mut term = Term::new(info.id.clone(), name, cols, rows);
        term.status = info.status;
        self.active = Some(term);
        self.terminal_focused = true;
        self.status_line = format!("正在连接 {host_id}…");
    }

    fn disconnect(&mut self) {
        let mut closed: Option<String> = None;
        if let Some(term) = self.active.as_mut() {
            term.status = SessionStatus::Closed;
            term.message = "已断开".to_string();
            closed = Some(term.id.clone());
        }
        if let Some(id) = closed {
            self.manager.close(&id);
            self.status_line = "已断开".to_string();
        }
    }

    /// 把后端事件灌进终端解析器。
    fn pump_events(&mut self) {
        loop {
            let event = match self.events.try_recv() {
                Ok(ev) => ev,
                Err(_) => break,
            };
            // 先取出当前会话 id，避免同时借用 self.active 与其它字段。
            let Some(active_id) = self.active.as_ref().map(|t| t.id.clone()) else {
                continue;
            };
            match event {
                SessionEvent::Data { id, data } => {
                    if id == active_id {
                        if let Some(term) = self.active.as_mut() {
                            term.parser.process(&data);
                        }
                    }
                }
                SessionEvent::Status {
                    id,
                    status,
                    message,
                } => {
                    if id == active_id {
                        if let Some(term) = self.active.as_mut() {
                            term.status = status;
                            term.message = message.clone();
                        }
                        self.status_line = message;
                    }
                }
                SessionEvent::Exit { id, code } => {
                    if id == active_id {
                        let text = match code {
                            Some(c) => format!("会话已结束（退出码 {c}）"),
                            None => "会话已结束".to_string(),
                        };
                        if let Some(term) = self.active.as_mut() {
                            term.status = SessionStatus::Closed;
                            term.message = text.clone();
                        }
                        self.status_line = text;
                    }
                }
                SessionEvent::Cwd { .. } => {}
            }
        }
    }

    fn send_bytes(&mut self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        let Some(term) = self.active.as_ref() else {
            return;
        };
        if term.status != SessionStatus::Connected {
            return;
        }
        let id = term.id.clone();
        self.manager.write(&id, bytes);
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let can_disconnect = self
            .active
            .as_ref()
            .map(|t| t.status != SessionStatus::Closed)
            .unwrap_or(false);
        ui.horizontal(|ui| {
            ui.heading("SSH LINK");
            ui.separator();
            if ui.button("重新加载主机").clicked() {
                self.reload_hosts();
            }
            if ui.button("设置").clicked() {
                self.show_settings = !self.show_settings;
            }
            if ui
                .add_enabled(can_disconnect, egui::Button::new("断开"))
                .clicked()
            {
                self.disconnect();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(env!("CARGO_PKG_VERSION")).weak());
            });
        });
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut open = true;
        egui::Window::new("设置")
            .open(&mut open)
            .resizable(false)
            .default_width(460.0)
            .show(ctx, |ui| {
                ui.label("数据保存位置（hosts.enc 所在目录）");
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut self.data_dir_input);
                    if ui.button("保存").clicked() {
                        let mut view = self.store.settings_view();
                        let dir = self.data_dir_input.trim().to_string();
                        view.data_dir = if dir.is_empty() { None } else { Some(dir) };
                        match self.store.save_settings(view) {
                            Ok(_) => {
                                self.status_line = "设置已保存".to_string();
                                self.reload_hosts();
                            }
                            Err(e) => self.status_line = format!("保存失败：{e}"),
                        }
                    }
                });
                ui.add_space(8.0);
                ui.label("终端字号");
                ui.add(egui::Slider::new(&mut self.font_size, 9.0..=28.0).step_by(1.0));
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("SFTP、系统监控、隧道等功能仍在 Web 版中。").weak(),
                );
            });
        self.show_settings = open;
    }

    fn unlock_screen(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(80.0);
                ui.heading("SSH LINK");
                ui.add_space(8.0);
                ui.label("请输入主密码解锁主机列表");
                ui.add_space(12.0);
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.password)
                        .password(true)
                        .hint_text("主密码")
                        .desired_width(240.0),
                );
                let entered = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.add_space(8.0);
                let clicked = ui.button("解锁").clicked();
                if entered || clicked {
                    self.try_unlock();
                }
                if !self.unlock_error.is_empty() {
                    ui.add_space(6.0);
                    ui.colored_label(
                        egui::Color32::from_rgb(220, 90, 80),
                        self.unlock_error.clone(),
                    );
                }
            });
        });
    }

    fn host_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("主机");
        ui.separator();
        if !self.hosts_error.is_empty() {
            ui.colored_label(
                egui::Color32::from_rgb(220, 90, 80),
                self.hosts_error.clone(),
            );
        }

        // 按分组归类，空字符串归入「未分组」。
        let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
        for (idx, host) in self.hosts.iter().enumerate() {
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
        let mut connect_index: Option<usize> = None;
        let empty = hosts.is_empty();
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (name, list) in &groups {
                egui::CollapsingHeader::new(format!("{name} ({})", list.len()))
                    .default_open(true)
                    .show(ui, |ui| {
                        for idx in list {
                            let host = &hosts[*idx];
                            let label = if host.name.trim().is_empty() {
                                format!("{}@{}", host.username, host.host)
                            } else {
                                host.name.clone()
                            };
                            let text = format!("{label}\n{}:{}", host.host, host.port);
                            if ui.selectable_label(false, text).clicked() {
                                connect_index = Some(*idx);
                            }
                        }
                    });
            }
            if empty {
                ui.label("还没有主机。请先在 Web 版中创建主机，或在此设置数据目录。");
            }
        });

        if let Some(idx) = connect_index {
            if let Some(host) = self.hosts.get(idx).cloned() {
                self.connect(host, 100, 30);
            }
        }
    }

    fn terminal_panel(&mut self, ui: &mut egui::Ui) {
        let Some(term) = self.active.as_ref() else {
            ui.centered_and_justified(|ui| {
                ui.label("选择左侧主机开始连接");
            });
            return;
        };

        let name = term.name.clone();
        let status = term.status;
        let message = term.message.clone();
        ui.horizontal(|ui| {
            ui.label(name);
            ui.label(egui::RichText::new(status_text(status)).weak());
            if !message.is_empty() {
                ui.label(egui::RichText::new(message).weak());
            }
        });
        ui.separator();

        let font = egui::FontId::monospace(self.font_size);
        let (char_w, row_h) = ui.ctx().fonts(|f| {
            (
                f.glyph_width(&font, 'M').max(1.0),
                f.row_height(&font).max(1.0),
            )
        });

        let available = ui.available_size();
        let cols = ((available.x / char_w).floor() as u16).max(20);
        let rows = ((available.y / row_h).floor() as u16).max(5);

        // 网格变化时同步给远端 PTY（先结束借用，再调用 manager）。
        let (term_id, need_resize) = {
            let term = self.active.as_mut().expect("checked above");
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

        let (response, painter) =
            ui.allocate_painter(available, egui::Sense::click());
        let origin = response.rect.min;
        painter.rect_filled(response.rect, 0.0, egui::Color32::from_rgb(13, 17, 23));
        if response.clicked() {
            self.terminal_focused = true;
        }

        let Some(term) = self.active.as_ref() else {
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
                    let pos =
                        origin + egui::vec2(run_start as f32 * char_w, row as f32 * row_h);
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
    }

    /// 读取键盘输入并转发给远端。
    fn handle_input(&mut self, ctx: &egui::Context) {
        if !self.terminal_focused {
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        if events.is_empty() {
            return;
        }
        let mut out = Vec::new();
        for event in events {
            match event {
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

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.pump_events();
        ctx.request_repaint_after(Duration::from_millis(50));

        if self.locked {
            self.unlock_screen(ctx);
            return;
        }

        egui::TopBottomPanel::top("top").show(ctx, |ui| self.top_bar(ui));
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            let text = if self.status_line.is_empty() {
                "就绪".to_string()
            } else {
                self.status_line.clone()
            };
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(text).weak());
            });
        });
        egui::SidePanel::left("hosts")
            .resizable(true)
            .default_width(260.0)
            .show(ctx, |ui| self.host_panel(ui));
        egui::CentralPanel::default().show(ctx, |ui| self.terminal_panel(ui));

        self.settings_window(ctx);
        self.handle_input(ctx);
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

/// vt100 颜色 → egui 颜色。
fn vt_color(color: vt100::Color, default: egui::Color32) -> egui::Color32 {
    match color {
        vt100::Color::Default => default,
        vt100::Color::Rgb(r, g, b) => egui::Color32::from_rgb(r, g, b),
        vt100::Color::Idx(idx) => ansi_color(idx),
    }
}

/// 256 色 ANSI 调色板。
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

/// 特殊键 → 终端字节序列。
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

/// 配置文件目录（与 Web 版保持一致，共用同一份数据）。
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

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1200.0, 760.0]),
        ..Default::default()
    };
    eframe::run_native(
        "SSH LINK",
        options,
        Box::new(|_cc| Ok(Box::new(App::new()))),
    )
}
