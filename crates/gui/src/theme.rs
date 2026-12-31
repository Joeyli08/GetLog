//! 原生窗口的配色、字体与样式

use std::sync::Arc;

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, TextStyle,
};

pub const BG: Color32 = Color32::from_rgb(0xF1, 0xF7, 0xFD);
pub const CARD: Color32 = Color32::from_rgb(0xF6, 0xF9, 0xFE);
pub const PRIMARY: Color32 = Color32::from_rgb(0x0E, 0x86, 0xFE);
pub const PRIMARY_DARK: Color32 = Color32::from_rgb(0x0B, 0x5C, 0xB0);
pub const PRIMARY_SOFT: Color32 = Color32::from_rgb(0xD7, 0xEA, 0xFF);
pub const TEAL_SOFT: Color32 = Color32::from_rgb(0xD4, 0xF7, 0xF3);
pub const TEAL_TEXT: Color32 = Color32::from_rgb(0x08, 0x7C, 0x78);
pub const TEXT: Color32 = Color32::from_rgb(0x14, 0x1C, 0x26);
pub const MUTED: Color32 = Color32::from_rgb(0x4B, 0x59, 0x6B);
pub const OUTLINE: Color32 = Color32::from_rgb(0x7D, 0x8B, 0x9C);
pub const LINE: Color32 = Color32::from_rgb(0xC7, 0xD7, 0xE8);
pub const LINE_SOFT: Color32 = Color32::from_rgba_premultiplied(0xC7, 0xD7, 0xE8, 0x99);
pub const SURFACE_HIGH: Color32 = Color32::from_rgb(0xE7, 0xEF, 0xF8);
pub const WARN_BG: Color32 = Color32::from_rgb(0xFF, 0xE9, 0xC7);
pub const WARN_FG: Color32 = Color32::from_rgb(0x8A, 0x51, 0x00);
pub const ERROR_BG: Color32 = Color32::from_rgb(0xFF, 0xDA, 0xD6);
pub const ERROR_FG: Color32 = Color32::from_rgb(0xBA, 0x1A, 0x1A);

pub fn font_mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    if let Some((bytes, index)) = load_cjk_font() {
        let mut data = FontData::from_owned(bytes);
        data.index = index;
        fonts.font_data.insert("cjk".to_owned(), Arc::new(data));
        if let Some(f) = fonts.families.get_mut(&FontFamily::Proportional) {
            f.insert(0, "cjk".to_owned());
        }
        if let Some(f) = fonts.families.get_mut(&FontFamily::Monospace) {
            f.push("cjk".to_owned());
        }
    }
    ctx.set_fonts(fonts);
}

fn load_cjk_font() -> Option<(Vec<u8>, u32)> {
    if let Ok(path) = std::env::var("GETLOG_GUI_FONT") {
        if let Ok(bytes) = std::fs::read(&path) {
            return Some((bytes, 0));
        }
    }
    let candidates: &[(&str, u32)] = if cfg!(target_os = "windows") {
        &[
            (r"C:\Windows\Fonts\msyh.ttc", 0),
            (r"C:\Windows\Fonts\msyhbd.ttc", 0),
            (r"C:\Windows\Fonts\simhei.ttf", 0),
            (r"C:\Windows\Fonts\simsun.ttc", 0),
            (r"C:\Windows\Fonts\Deng.ttf", 0),
        ]
    } else if cfg!(target_os = "macos") {
        &[
            ("/System/Library/Fonts/PingFang.ttc", 0),
            ("/System/Library/Fonts/STHeiti Medium.ttc", 0),
            ("/Library/Fonts/Arial Unicode.ttf", 0),
        ]
    } else {
        &[
            ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 2),
            ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 0),
            ("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc", 0),
            ("/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc", 0),
            (
                "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
                0,
            ),
        ]
    };
    for (path, index) in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            if !bytes.is_empty() {
                return Some((bytes, *index));
            }
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // 兜底：通过 fontconfig 找系统里的中文字体（带 ttc 内部索引）
        if let Ok(out) = std::process::Command::new("fc-match")
            .args(["-f", "%{file}|%{index}", "sans-serif:lang=zh-cn"])
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                let mut parts = text.trim().split('|');
                if let (Some(path), Some(idx)) = (parts.next(), parts.next()) {
                    if let Ok(bytes) = std::fs::read(path) {
                        if !bytes.is_empty() {
                            return Some((bytes, idx.parse().unwrap_or(0)));
                        }
                    }
                }
            }
        }
    }
    None
}

pub fn install_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.text_styles = [
        (TextStyle::Small, FontId::proportional(11.5)),
        (TextStyle::Body, FontId::proportional(13.5)),
        (TextStyle::Button, FontId::proportional(13.0)),
        (TextStyle::Heading, FontId::proportional(18.0)),
        (TextStyle::Monospace, FontId::monospace(12.5)),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(7.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.scroll = egui::style::ScrollStyle::solid();
    style.spacing.scroll.bar_width = 8.0;
    style.spacing.scroll.floating = false;

    let v = &mut style.visuals;
    *v = egui::Visuals::light();
    v.override_text_color = Some(TEXT);
    v.panel_fill = BG;
    v.window_fill = Color32::from_rgb(0xFB, 0xFD, 0xFF);
    v.window_stroke = Stroke::new(1.0_f32, LINE);
    v.window_corner_radius = CornerRadius::same(14);
    v.menu_corner_radius = CornerRadius::same(10);
    v.extreme_bg_color = Color32::from_rgb(0xF7, 0xFA, 0xFE);
    v.faint_bg_color = Color32::from_rgb(0xEC, 0xF3, 0xFB);
    v.selection.bg_fill = Color32::from_rgb(0xCB, 0xE1, 0xFF);
    v.selection.stroke = Stroke::new(1.0_f32, PRIMARY);

    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE_SOFT);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, MUTED);
    w.inactive.bg_fill = Color32::from_rgb(0xF4, 0xF9, 0xFF);
    w.inactive.weak_bg_fill = Color32::from_rgba_premultiplied(0xFF, 0xFF, 0xFF, 0xD0);
    w.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0xAD, 0xC2, 0xDA));
    w.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.inactive.corner_radius = CornerRadius::same(4);
    w.hovered.bg_fill = Color32::from_rgb(0xFF, 0xFF, 0xFF);
    w.hovered.weak_bg_fill = Color32::from_rgb(0xFF, 0xFF, 0xFF);
    w.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.hovered.bg_stroke = Stroke::new(1.0_f32, PRIMARY);
    w.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.hovered.corner_radius = CornerRadius::same(4);
    w.active.bg_fill = PRIMARY_SOFT;
    w.active.weak_bg_fill = PRIMARY_SOFT;
    w.active.bg_stroke = Stroke::new(1.0_f32, PRIMARY);
    w.active.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.active.corner_radius = CornerRadius::same(4);
    w.open.bg_fill = Color32::from_rgb(0xFF, 0xFF, 0xFF);
    w.open.weak_bg_fill = Color32::from_rgb(0xFF, 0xFF, 0xFF);
    w.open.corner_radius = CornerRadius::same(4);

    ctx.set_style(style);
}

/// 列表容器（固定指令 / 自动发送 / 过滤器共用一个圆角矩形，内部各行以分割线分隔）
pub fn item_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(Color32::from_rgba_premultiplied(0xFF, 0xFF, 0xFF, 0xE6))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(0xA9, 0xBF, 0xD6)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(6, 4))
}

/// 列表内行与行之间的分割线
pub const LIST_DIVIDER: Color32 = Color32::from_rgb(0xA9, 0xBF, 0xD6);

/// 设置页输入框样式（与编码、时间戳下拉框保持一致的白底细边框圆角风格）
pub fn field_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(Color32::from_rgb(0xF4, 0xF9, 0xFF))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(0xAD, 0xC2, 0xDA)))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(8, 5))
}

/// 顶层独立圆角卡片框（顶部工具栏 / 串口参数 / 当前会话+日志分析 / 发送接收）
pub fn panel_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(0xD2, 0xE0, 0xF0)))
        .corner_radius(CornerRadius::same(14))
}

/// 各功能区（串口设置 / 发送设置 / 固定指令 / 自动发送 / 过滤器）的独立矩形框
pub fn section_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(Color32::from_rgba_premultiplied(0xFF, 0xFF, 0xFF, 0xB8))
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_premultiplied(0xB7, 0xCC, 0xE4, 0xE6),
        ))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(9, 8))
}

/// 过滤器预设颜色（类似 Excel「标准色」的 12 个常用色，含黑、白）
pub const PRESET_COLORS: [&str; 12] = [
    "#c00000", // 深红
    "#ff0000", // 红
    "#ffc000", // 橙
    "#ffff00", // 黄
    "#92d050", // 浅绿
    "#00b050", // 绿
    "#00b0f0", // 浅蓝
    "#0070c0", // 蓝
    "#002060", // 深蓝
    "#7030a0", // 紫
    "#ffffff", // 白
    "#000000", // 黑
];

/// HSV(0..360, 0..1, 0..1) 转 RGB
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [u8; 3] {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [
        ((r + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

/// RGB 转 HSV(0..360, 0..1, 0..1)
pub fn rgb_to_hsv(rgb: [u8; 3]) -> (f32, f32, f32) {
    let r = rgb[0] as f32 / 255.0;
    let g = rgb[1] as f32 / 255.0;
    let b = rgb[2] as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= 1e-6 {
        0.0
    } else if max == r {
        60.0 * (((g - b) / d) % 6.0)
    } else if max == g {
        60.0 * (((b - r) / d) + 2.0)
    } else {
        60.0 * (((r - g) / d) + 4.0)
    };
    let s = if max <= 1e-6 { 0.0 } else { d / max };
    (h.rem_euclid(360.0), s, max)
}

pub fn parse_hex_color(s: &str) -> Option<Color32> {
    let t = s.trim();
    let hex = t.strip_prefix('#')?;
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(Color32::from_rgb(r, g, b))
        }
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            Some(Color32::from_rgb(r, g, b))
        }
        _ => None,
    }
}

pub fn hex_to_rgb(s: &str, fallback: [u8; 3]) -> [u8; 3] {
    match parse_hex_color(s) {
        Some(c) => [c.r(), c.g(), c.b()],
        None => fallback,
    }
}

pub fn rgb_to_hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}
