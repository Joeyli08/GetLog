//! GetLog 原生桌面窗口（纯 Rust / egui，不依赖浏览器或 WebView）

mod app;
mod theme;

use std::path::PathBuf;

use getlog_core::engine::SerialEngine;

/// 启动原生桌面应用窗口（阻塞直到窗口关闭）
pub fn run(config_path: Option<PathBuf>) -> Result<(), String> {
    run_window(config_path, "GetLog".to_string())
}

/// 启动使用指定标题与独立配置文件的窗口（多窗口实例）
pub fn run_window(config_path: Option<PathBuf>, title: String) -> Result<(), String> {
    let engine = SerialEngine::new(config_path).map_err(|e| e.to_string())?;
    let ui = engine.config().ui.clone();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(title.clone())
        .with_inner_size([
            ui.window_width.clamp(260.0, 10000.0),
            ui.window_height.clamp(240.0, 10000.0),
        ])
        // 允许拖到很窄，窄窗口时左右栏自动让位，中栏至少保留「当前会话」标题
        .with_min_inner_size([260.0, 240.0])
        .with_app_id("GetLog");
    if let Some(icon) = app::app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let engine_for_app = engine.clone();
    let result = eframe::run_native(
        &title,
        options,
        Box::new(move |cc| Ok(Box::new(app::GetLogApp::new(cc, engine_for_app)))),
    );
    engine.shutdown();
    result.map_err(|e| e.to_string())
}
