//! 设计令牌与全局样式。
//!
//! 数值完全对应 Web 版 `src/styles.css` 里的 CSS 变量，深/浅两套主题都可切换。
//! 之所以用「全局当前主题 + 访问函数」而不是传参，是为了避免把 tokens 传遍
//! 每个绘制函数（egui 里调用点非常多）。

#![allow(dead_code)]

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui;

/// 一套主题的全部颜色与尺寸。
#[derive(Clone, Copy)]
pub struct Tokens {
    pub bg: egui::Color32,
    pub bg_elev: egui::Color32,
    pub bg_elev_2: egui::Color32,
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
}

const DARK: Tokens = Tokens {
    bg: egui::Color32::from_rgb(0x0b, 0x0e, 0x13),
    bg_elev: egui::Color32::from_rgb(0x12, 0x16, 0x1c),
    bg_elev_2: egui::Color32::from_rgb(0x1a, 0x1f, 0x26),
    bg_panel: egui::Color32::from_rgb(0x0f, 0x13, 0x19),
    border: egui::Color32::from_rgb(0x2a, 0x30, 0x38),
    border_subtle: egui::Color32::from_rgb(0x1e, 0x24, 0x2b),
    text: egui::Color32::from_rgb(0xe6, 0xed, 0xf3),
    text_dim: egui::Color32::from_rgb(0x8b, 0x94, 0x9e),
    accent: egui::Color32::from_rgb(0x2f, 0x81, 0xf7),
    accent_hover: egui::Color32::from_rgb(0x4b, 0x93, 0xff),
    accent_soft: egui::Color32::from_rgb(0x18, 0x20, 0x2d),
    danger: egui::Color32::from_rgb(0xf8, 0x51, 0x49),
    green: egui::Color32::from_rgb(0x3f, 0xb9, 0x50),
    yellow: egui::Color32::from_rgb(0xd2, 0x99, 0x22),
    radius: 10.0,
    radius_ctrl: 8.0,
};

const LIGHT: Tokens = Tokens {
    bg: egui::Color32::from_rgb(0xe9, 0xed, 0xf2),
    bg_elev: egui::Color32::from_rgb(0xff, 0xff, 0xff),
    bg_elev_2: egui::Color32::from_rgb(0xf2, 0xf5, 0xf8),
    bg_panel: egui::Color32::from_rgb(0xff, 0xff, 0xff),
    border: egui::Color32::from_rgb(0xd0, 0xd7, 0xde),
    border_subtle: egui::Color32::from_rgb(0xe6, 0xea, 0xef),
    text: egui::Color32::from_rgb(0x1f, 0x23, 0x28),
    text_dim: egui::Color32::from_rgb(0x63, 0x6c, 0x76),
    accent: egui::Color32::from_rgb(0x09, 0x69, 0xda),
    accent_hover: egui::Color32::from_rgb(0x21, 0x8b, 0xff),
    accent_soft: egui::Color32::from_rgb(0xdd, 0xe9, 0xf9),
    danger: egui::Color32::from_rgb(0xcf, 0x22, 0x2e),
    green: egui::Color32::from_rgb(0x1a, 0x7f, 0x37),
    yellow: egui::Color32::from_rgb(0x9a, 0x67, 0x00),
    radius: 10.0,
    radius_ctrl: 8.0,
};

static LIGHT_MODE: AtomicBool = AtomicBool::new(false);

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

/// 让实际样式与期望主题对齐（返回是否重新应用过样式）。
///
/// 默认跟随系统：eframe 会在系统主题变化时重置 visuals，这里检测到不一致就按
/// 当前令牌重新应用；用户显式选深/浅色时同样以用户选择为准。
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

/// 当前是否为浅色主题。
pub fn is_light() -> bool {
    LIGHT_MODE.load(Ordering::Relaxed)
}

/// 设置主题（true = 浅色）。
pub fn set_light(light: bool) {
    LIGHT_MODE.store(light, Ordering::Relaxed);
}

/// 当前生效的令牌。
pub fn tokens() -> Tokens {
    if is_light() {
        LIGHT
    } else {
        DARK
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

/// 把令牌应用到 egui 全局样式。
pub fn apply(ctx: &egui::Context) {
    let t = tokens();
    let mut style = (*ctx.style()).clone();
    style.visuals = if is_light() {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };

    let v = &mut style.visuals;
    v.panel_fill = t.bg;
    v.window_fill = t.bg_elev;
    v.extreme_bg_color = t.bg_elev_2;
    v.faint_bg_color = t.bg_elev_2;
    v.override_text_color = Some(t.text);
    v.window_stroke = egui::Stroke::new(1.0_f32, t.border);
    v.window_rounding = egui::Rounding::same(t.radius);

    v.widgets.noninteractive.bg_fill = t.bg_elev;
    v.widgets.noninteractive.weak_bg_fill = t.bg_elev;
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, t.border_subtle);
    v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, t.text);

    v.widgets.inactive.bg_fill = t.bg_elev_2;
    v.widgets.inactive.weak_bg_fill = t.bg_elev_2;
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, t.border);
    v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, t.text);

    v.widgets.hovered.bg_fill = t.bg_elev_2;
    v.widgets.hovered.weak_bg_fill = t.bg_elev_2;
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, t.accent);
    v.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, t.text);

    v.widgets.active.bg_fill = t.accent;
    v.widgets.active.weak_bg_fill = t.accent;
    v.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, t.accent);
    v.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, t.text);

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

    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(9.0, 4.0);
    style.spacing.window_margin = egui::Margin::same(12.0);
    style.spacing.menu_margin = egui::Margin::same(6.0);
    style.spacing.indent = 14.0;

    style
        .text_styles
        .insert(egui::TextStyle::Body, egui::FontId::proportional(13.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, egui::FontId::proportional(12.5));
    style
        .text_styles
        .insert(egui::TextStyle::Heading, egui::FontId::proportional(14.0));
    style
        .text_styles
        .insert(egui::TextStyle::Small, egui::FontId::proportional(11.5));
    style
        .text_styles
        .insert(egui::TextStyle::Monospace, egui::FontId::monospace(12.5));

    ctx.set_style(style);
}

/// 常用尺寸。
pub const TOPBAR_H: f32 = 40.0;
pub const TABBAR_H: f32 = 36.0;
pub const STATUSBAR_H: f32 = 26.0;
pub const COMMAND_H: f32 = 38.0;
