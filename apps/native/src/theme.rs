//! macOS 风格设计令牌与全局样式。
//!
//! 深/浅两套配色对齐 macOS（系统蓝 #007AFF / #0A84FF、窗口灰、卡片白、
//! 圆角 10–12、控件圆角 8），并提供跟随系统 / 固定深色 / 固定浅色三种策略。

// 令牌访问器按需使用，未引用的暂时允许存在。
#![allow(dead_code)]

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui;

#[derive(Clone, Copy)]
pub struct Tokens {
    /// 窗口底色（内容区）
    pub bg: egui::Color32,
    /// 侧栏 / 标题栏底色
    pub bg_elev: egui::Color32,
    /// 输入框、次级按钮底色
    pub bg_elev_2: egui::Color32,
    /// 卡片 / 弹窗底色
    pub bg_panel: egui::Color32,
    pub border: egui::Color32,
    pub border_subtle: egui::Color32,
    pub text: egui::Color32,
    pub text_dim: egui::Color32,
    pub accent: egui::Color32,
    pub accent_hover: egui::Color32,
    pub accent_soft: egui::Color32,
    pub danger: egui::Color32,
    pub green: egui::Color32,
    pub yellow: egui::Color32,
    pub radius: f32,
    pub radius_ctrl: f32,
    pub shadow: egui::Color32,
}

/// macOS 浅色。
const LIGHT_T: Tokens = Tokens {
    bg: egui::Color32::from_rgb(0xec, 0xec, 0xee),
    bg_elev: egui::Color32::from_rgb(0xf5, 0xf5, 0xf7),
    bg_elev_2: egui::Color32::from_rgb(0xff, 0xff, 0xff),
    bg_panel: egui::Color32::from_rgb(0xff, 0xff, 0xff),
    border: egui::Color32::from_rgb(0xd0, 0xd0, 0xd5),
    border_subtle: egui::Color32::from_rgb(0xe5, 0xe5, 0xe9),
    text: egui::Color32::from_rgb(0x1d, 0x1d, 0x1f),
    text_dim: egui::Color32::from_rgb(0x6e, 0x6e, 0x73),
    accent: egui::Color32::from_rgb(0x00, 0x7a, 0xff),
    accent_hover: egui::Color32::from_rgb(0x33, 0x95, 0xff),
    accent_soft: egui::Color32::from_rgb(0xe4, 0xf0, 0xff),
    danger: egui::Color32::from_rgb(0xff, 0x3b, 0x30),
    green: egui::Color32::from_rgb(0x34, 0xc7, 0x59),
    yellow: egui::Color32::from_rgb(0xff, 0x9f, 0x0a),
    radius: 12.0,
    radius_ctrl: 8.0,
    shadow: egui::Color32::from_rgba_premultiplied(0, 0, 0, 26),
};

/// macOS 深色。
const DARK_T: Tokens = Tokens {
    bg: egui::Color32::from_rgb(0x0b, 0x0e, 0x13),
    bg_elev: egui::Color32::from_rgb(0x12, 0x16, 0x1c),
    bg_elev_2: egui::Color32::from_rgb(0x1a, 0x1f, 0x26),
    bg_panel: egui::Color32::from_rgb(0x16, 0x18, 0x1d),
    border: egui::Color32::from_rgb(0x2a, 0x30, 0x38),
    border_subtle: egui::Color32::from_rgb(0x22, 0x27, 0x2e),
    text: egui::Color32::from_rgb(0xe6, 0xed, 0xf3),
    text_dim: egui::Color32::from_rgb(0x8b, 0x94, 0x9e),
    accent: egui::Color32::from_rgb(0x2f, 0x81, 0xf7),
    accent_hover: egui::Color32::from_rgb(0x4b, 0x93, 0xff),
    accent_soft: egui::Color32::from_rgb(0x18, 0x20, 0x2d),
    danger: egui::Color32::from_rgb(0xf8, 0x51, 0x49),
    green: egui::Color32::from_rgb(0x3f, 0xb9, 0x50),
    yellow: egui::Color32::from_rgb(0xd2, 0x99, 0x22),
    radius: 12.0,
    radius_ctrl: 6.0,
    shadow: egui::Color32::from_rgba_premultiplied(0, 0, 0, 90),
};

/// 主题策略：跟随系统 / 固定深色 / 固定浅色。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    System,
    Dark,
    Light,
}

impl ThemeMode {
    pub fn from_str(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "dark" => Self::Dark,
            "light" => Self::Light,
            _ => Self::System,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "跟随系统",
            Self::Dark => "深色",
            Self::Light => "浅色",
        }
    }
}

static LIGHT_MODE: AtomicBool = AtomicBool::new(false);

/// 用户自定义强调色（None = 用主题默认）。
static ACCENT_OVERRIDE: std::sync::Mutex<Option<egui::Color32>> = std::sync::Mutex::new(None);

/// 设置自定义强调色；传 None 恢复默认。
pub fn set_accent(color: Option<egui::Color32>) {
    if let Ok(mut guard) = ACCENT_OVERRIDE.lock() {
        *guard = color;
    }
}

/// 解析 #RRGGBB。
pub fn parse_hex(value: &str) -> Option<egui::Color32> {
    let v = value.trim().trim_start_matches('#');
    if v.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&v[0..2], 16).ok()?;
    let g = u8::from_str_radix(&v[2..4], 16).ok()?;
    let b = u8::from_str_radix(&v[4..6], 16).ok()?;
    Some(egui::Color32::from_rgb(r, g, b))
}

pub fn is_light() -> bool {
    LIGHT_MODE.load(Ordering::Relaxed)
}

pub fn set_light(light: bool) {
    LIGHT_MODE.store(light, Ordering::Relaxed);
}

pub fn tokens() -> Tokens {
    if is_light() {
        LIGHT_T
    } else {
        DARK_T
    }
}

pub fn bg() -> egui::Color32 {
    tokens().bg
}
pub fn bg_elev() -> egui::Color32 {
    tokens().bg_elev
}
pub fn bg_elev_2() -> egui::Color32 {
    tokens().bg_elev_2
}
pub fn bg_panel() -> egui::Color32 {
    tokens().bg_panel
}
pub fn border() -> egui::Color32 {
    tokens().border
}
pub fn border_subtle() -> egui::Color32 {
    tokens().border_subtle
}
pub fn text() -> egui::Color32 {
    tokens().text
}
pub fn text_dim() -> egui::Color32 {
    tokens().text_dim
}
pub fn accent() -> egui::Color32 {
    if let Ok(guard) = ACCENT_OVERRIDE.lock() {
        if let Some(color) = *guard {
            return color;
        }
    }
    tokens().accent
}
pub fn accent_hover() -> egui::Color32 {
    tokens().accent_hover
}
pub fn accent_soft() -> egui::Color32 {
    tokens().accent_soft
}
pub fn danger() -> egui::Color32 {
    tokens().danger
}
pub fn green() -> egui::Color32 {
    tokens().green
}
pub fn yellow() -> egui::Color32 {
    tokens().yellow
}
pub fn radius() -> f32 {
    tokens().radius
}
pub fn radius_ctrl() -> f32 {
    tokens().radius_ctrl
}
pub fn shadow() -> egui::Color32 {
    tokens().shadow
}

/// 跟随系统 / 按策略对齐样式；返回是否重新应用。
pub fn ensure(ctx: &egui::Context, mode: ThemeMode) -> bool {
    let visual_light = !ctx.style().visuals.dark_mode;
    let want_light = match mode {
        ThemeMode::System => visual_light,
        ThemeMode::Dark => false,
        ThemeMode::Light => true,
    };
    if want_light != is_light() || visual_light != is_light() {
        set_light(want_light);
        apply(ctx);
        return true;
    }
    false
}

/// 把令牌应用到 egui 全局样式（macOS 观感）。
pub fn apply(ctx: &egui::Context) {
    let t = tokens();
    let mut style = (*ctx.style()).clone();
    style.visuals = if is_light() {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };

    let v = &mut style.visuals;
    v.dark_mode = !is_light();
    v.panel_fill = t.bg;
    v.window_fill = t.bg_panel;
    v.extreme_bg_color = t.bg_elev_2;
    v.faint_bg_color = t.bg_elev;
    v.override_text_color = Some(t.text);
    v.window_stroke = egui::Stroke::new(1.0_f32, t.border_subtle);
    v.window_rounding = egui::Rounding::same(t.radius);
    v.menu_rounding = egui::Rounding::same(10.0);

    v.widgets.noninteractive.bg_fill = t.bg_elev;
    v.widgets.noninteractive.weak_bg_fill = t.bg_elev;
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, t.border_subtle);
    v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, t.text);

    // macOS：控件默认是「白底 + 细边」，不是填充色块
    v.widgets.inactive.bg_fill = t.bg_elev_2;
    v.widgets.inactive.weak_bg_fill = t.bg_elev_2;
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, t.border);
    v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, t.text);

    v.widgets.hovered.bg_fill = t.bg_elev;
    v.widgets.hovered.weak_bg_fill = t.bg_elev;
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, t.border);
    v.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, t.text);

    v.widgets.active.bg_fill = t.accent;
    v.widgets.active.weak_bg_fill = t.accent;
    v.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, t.accent);
    v.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::WHITE);

    v.widgets.open.bg_fill = t.bg_elev_2;
    v.widgets.open.weak_bg_fill = t.bg_elev_2;
    v.widgets.open.bg_stroke = egui::Stroke::new(1.0_f32, t.border);

    for rounding in [
        &mut v.widgets.noninteractive.rounding,
        &mut v.widgets.inactive.rounding,
        &mut v.widgets.hovered.rounding,
        &mut v.widgets.active.rounding,
        &mut v.widgets.open.rounding,
    ] {
        *rounding = egui::Rounding::same(t.radius_ctrl);
    }

    v.selection.bg_fill = t.accent_soft;
    v.selection.stroke = egui::Stroke::new(1.0_f32, t.accent);
    v.hyperlink_color = t.accent;

    // macOS 排版：13px 正文、紧凑间距
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 4.0);
    style.spacing.window_margin = egui::Margin::same(14.0);
    style.spacing.menu_margin = egui::Margin::same(6.0);
    style.spacing.indent = 14.0;
    style.spacing.interact_size.y = 26.0;

    style
        .text_styles
        .insert(egui::TextStyle::Body, egui::FontId::proportional(13.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, egui::FontId::proportional(13.0));
    style
        .text_styles
        .insert(egui::TextStyle::Heading, egui::FontId::proportional(15.0));
    style
        .text_styles
        .insert(egui::TextStyle::Small, egui::FontId::proportional(11.0));
    style
        .text_styles
        .insert(egui::TextStyle::Monospace, egui::FontId::monospace(12.5));

    ctx.set_style(style);
}

/// 常用尺寸（macOS 观感）。
pub const CHROME_H: f32 = 38.0;
pub const TABBAR_H: f32 = 34.0;
pub const STATUSBAR_H: f32 = 26.0;
pub const COMMAND_H: f32 = 36.0;
/// 控件（输入框 / 按钮）标准高度。
pub const CONTROL_H: f32 = 28.0;
