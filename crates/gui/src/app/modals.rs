//! 设置、添加自动发送、添加快捷指令、自定义波特率与提示条

use std::path::{Path, PathBuf};
use std::thread;
use std::time::Instant;

use egui::{Align, Align2, Color32, CursorIcon, Layout, Margin, RichText, Sense, Stroke};
use getlog_core::config::{ConfigPatch, DisplayConfig, FilterConfig, HighlightRule, LogConfig};
use getlog_core::models::{FilterMode, LogSplitMode, SendFormat, TextEncoding, TimestampFormat};

use super::{BgMsg, ColorTarget, CustomColor, FilterEdit, GetLogApp};
use crate::theme;

impl GetLogApp {
    pub fn ui_modals(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.show_settings = false;
            self.show_about = false;
            self.auto_edit = None;
            self.preset_edit = None;
            self.filter_edit = None;
            self.show_rename = false;
            self.import_dialog = None;
        }
        self.settings_window(ctx);
        self.about_window(ctx);
        self.import_window(ctx);
        self.auto_edit_window(ctx);
        self.preset_edit_window(ctx);
        self.filter_edit_window(ctx);
        self.rename_window(ctx);
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut open = true;
        let mut do_save = false;
        let mut do_import = false;
        let mut do_export = false;
        let mut do_about = false;
        let mut apply_dir = false;
        let mut result = None;
        egui::Window::new("设置")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(540.0)
            .default_pos(centered_pos(ctx, 540.0, 700.0))
            .show(ctx, |ui| {
                ui.set_width(520.0);
                // 接收编码 / 时间戳格式：各自独立圆角分组框
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    theme::section_frame().show(ui, |ui| {
                        ui.set_width(234.0);
                        ui.vertical(|ui| {
                            ui.label(RichText::new("接收编码").size(11.5).strong().color(theme::MUTED));
                            ui.add_space(4.0);
                            egui::ComboBox::from_id_salt("set_encoding")
                                .width(214.0)
                                .selected_text(encoding_label(self.settings.encoding))
                                .show_ui(ui, |ui| {
                                    for e in [TextEncoding::Utf8, TextEncoding::Gbk, TextEncoding::Latin1] {
                                        ui.selectable_value(&mut self.settings.encoding, e, encoding_label(e));
                                    }
                                });
                        });
                    });
                    theme::section_frame().show(ui, |ui| {
                        ui.set_width(234.0);
                        ui.vertical(|ui| {
                            ui.label(RichText::new("时间戳格式").size(11.5).strong().color(theme::MUTED));
                            ui.add_space(4.0);
                            egui::ComboBox::from_id_salt("set_ts")
                                .width(214.0)
                                .selected_text(ts_label(self.settings.timestamp_format))
                                .show_ui(ui, |ui| {
                                    for t in [
                                        TimestampFormat::DateTimeMs,
                                        TimestampFormat::TimeMs,
                                        TimestampFormat::DeltaMs,
                                        TimestampFormat::DeltaUs,
                                        TimestampFormat::None,
                                    ] {
                                        ui.selectable_value(&mut self.settings.timestamp_format, t, ts_label(t));
                                    }
                                });
                        });
                    });
                });

                ui.add_space(8.0);
                // 日志文件名模板：独立圆角分组框
                theme::section_frame().show(ui, |ui| {
                    ui.set_width(502.0);
                    ui.label(RichText::new("日志文件名模板（默认 %PORT_%Y-%m-%d_%H-%M-%S.log，后缀固定 .log）").size(11.5).strong().color(theme::MUTED));
                    ui.add_space(4.0);
                    styled_field(ui, &mut self.settings.log_pattern, 470.0);
                });

                ui.add_space(8.0);
                // 日志文件保存地址：独立圆角分组框
                theme::section_frame().show(ui, |ui| {
                    ui.set_width(502.0);
                    ui.label(RichText::new("日志文件保存地址（Windows 默认 D:\\LOG，后缀 .log）").size(11.5).strong().color(theme::MUTED));
                    ui.add_space(4.0);
                    let row_w = ui.available_width();
                    exact_cell(
                        ui,
                        row_w,
                        28.0,
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            styled_field(ui, &mut self.settings.log_dir, 252.0);
                            if ui.button("选择文件夹…").clicked() {
                                let start = PathBuf::from(self.settings.log_dir.trim());
                                let dialog = if start.is_dir() {
                                    rfd::FileDialog::new().set_directory(&start)
                                } else {
                                    rfd::FileDialog::new()
                                };
                                if let Some(dir) = dialog.pick_folder() {
                                    self.settings.log_dir = dir.display().to_string();
                                    apply_dir = true;
                                }
                            }
                            if ui.button("应用路径").clicked() {
                                apply_dir = true;
                            }
                        },
                    );
                    let log_status = if self.log.active {
                        format!(
                            "正在写入：{} · {} B",
                            self.log.file_path.clone().unwrap_or_default(),
                            self.log.bytes_written
                        )
                    } else {
                        "日志未开启（显示过滤不影响日志内容）".to_string()
                    };
                    ui.add_space(4.0);
                    ui.label(RichText::new(log_status).size(11.0).color(theme::MUTED));
                });

                ui.add_space(8.0);
                // 文件分包：独立圆角分组框
                theme::section_frame().show(ui, |ui| {
                    ui.set_width(502.0);
                    ui.label(RichText::new("文件分包").size(11.5).strong().color(theme::MUTED));
                    ui.add_space(4.0);
                    let row_w = ui.available_width();
                    exact_cell(
                        ui,
                        row_w,
                        28.0,
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.checkbox(&mut self.settings.log_split_enabled, "启用文件分包");
                            if self.settings.log_split_enabled {
                                combo_cell(ui, 130.0, |ui| {
                                    egui::ComboBox::from_id_salt("set_split_mode")
                                        .width(130.0)
                                        .selected_text(match self.settings.log_split_mode {
                                            LogSplitMode::Size => "按文件大小",
                                            LogSplitMode::Time => "按时间",
                                        })
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(&mut self.settings.log_split_mode, LogSplitMode::Size, "按文件大小");
                                            ui.selectable_value(&mut self.settings.log_split_mode, LogSplitMode::Time, "按时间");
                                        });
                                });
                            }
                        },
                    );
                    if self.settings.log_split_enabled {
                        match self.settings.log_split_mode {
                            LogSplitMode::Size => {
                                let row_w = ui.available_width();
                                exact_cell(
                                    ui,
                                    row_w,
                                    28.0,
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.label(RichText::new("每").size(11.5).color(theme::MUTED));
                                        ui.add(
                                            egui::DragValue::new(&mut self.settings.log_split_size_mb)
                                                .range(1..=4096)
                                                .speed(1.0)
                                                .suffix(" MB"),
                                        );
                                        ui.label(RichText::new("新建一个文件（原名后加 (1)、(2)…）").size(11.0).color(theme::MUTED));
                                    },
                                );
                            }
                            LogSplitMode::Time => {
                                let row_w = ui.available_width();
                                exact_cell(
                                    ui,
                                    row_w,
                                    28.0,
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.label(RichText::new("每").size(11.5).color(theme::MUTED));
                                        ui.add(
                                            egui::DragValue::new(&mut self.settings.log_split_minutes)
                                                .range(1..=10080)
                                                .speed(1.0)
                                                .suffix(" 分钟"),
                                        );
                                        ui.label(RichText::new("新建一个文件").size(11.0).color(theme::MUTED));
                                        for (label, mins) in [("5分", 5), ("15分", 15), ("30分", 30), ("1小时", 60), ("1天", 1440)] {
                                            if ui.small_button(label).clicked() {
                                                self.settings.log_split_minutes = mins;
                                            }
                                        }
                                    },
                                );
                            }
                        }
                    }
                });

                ui.add_space(8.0);
                // 显示过滤：独立圆角分组框
                theme::section_frame().show(ui, |ui| {
                    ui.set_width(502.0);
                    ui.label(RichText::new("显示过滤（逗号或分号分隔多个关键词，只影响屏幕显示）").size(11.5).strong().color(theme::MUTED));
                    ui.add_space(4.0);
                    let row_w = ui.available_width();
                    exact_cell(
                        ui,
                        row_w,
                        28.0,
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.settings.filter_keywords)
                                    .hint_text("例如 DEBUG, heartbeat")
                                    .desired_width(352.0)
                                    .vertical_align(Align::Center),
                            );
                            combo_cell(ui, 108.0, |ui| {
                                egui::ComboBox::from_id_salt("set_filter_mode")
                                    .width(108.0)
                                    .selected_text(match self.settings.filter_mode {
                                        FilterMode::Exclude => "排除命中",
                                        FilterMode::Include => "仅显示命中",
                                    })
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut self.settings.filter_mode, FilterMode::Exclude, "排除命中");
                                        ui.selectable_value(&mut self.settings.filter_mode, FilterMode::Include, "仅显示命中");
                                    });
                            });
                        },
                    );
                    ui.add_space(2.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut self.settings.filter_case, "区分大小写");
                        ui.checkbox(&mut self.settings.filter_regex, "正则");
                    });
                });

                ui.add_space(8.0);
                // 日志内容：独立圆角分组框
                theme::section_frame().show(ui, |ui| {
                    ui.set_width(502.0);
                    ui.label(RichText::new("日志内容").size(11.5).strong().color(theme::MUTED));
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut self.settings.log_timestamp, "日志每行加时间戳");
                        ui.checkbox(&mut self.settings.log_tx, "日志包含发送内容");
                        ui.checkbox(&mut self.settings.log_save_filtered, "同时保存过滤文件");
                    });
                    ui.label(
                        RichText::new("开启「同时保存过滤文件」后，「日志分析」内容另存为 <日志文件名>(filter).log")
                            .size(10.5)
                            .color(theme::MUTED),
                    );
                });

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.scope(|ui| {
                        ui.spacing_mut().button_padding = egui::vec2(7.0, 4.0);
                        if ui
                            .add(egui::Button::new(RichText::new("导入").size(12.0)).min_size(egui::vec2(0.0, 24.0)))
                            .on_hover_text("导入 config.json 设置")
                            .clicked()
                        {
                            do_import = true;
                        }
                        if ui
                            .add(egui::Button::new(RichText::new("导出").size(12.0)).min_size(egui::vec2(0.0, 24.0)))
                            .on_hover_text("导出 config.json 设置")
                            .clicked()
                        {
                            do_export = true;
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("保存设置").size(13.0).strong().color(Color32::WHITE))
                                    .fill(theme::PRIMARY)
                                    .min_size(egui::vec2(88.0, 30.0)),
                            )
                            .clicked()
                        {
                            do_save = true;
                        }
                    });
                });
                ui.add_space(10.0);
                ui.scope(|ui| {
                    ui.spacing_mut().button_padding = egui::vec2(7.0, 4.0);
                    ui.vertical_centered(|ui| {
                        if ui
                            .add(egui::Button::new(RichText::new("关于").size(12.0)).min_size(egui::vec2(0.0, 24.0)))
                            .on_hover_text("查看 GetLog 版本与开源信息")
                            .clicked()
                        {
                            do_about = true;
                        }
                    });
                });

                if do_save {
                    let kw: Vec<String> = self
                        .settings
                        .filter_keywords
                        .split(|c| c == ',' || c == '，' || c == ';' || c == '；')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    let display = DisplayConfig {
                        encoding: self.settings.encoding,
                        timestamp_format: self.settings.timestamp_format,
                        ..self.config.display.clone()
                    };
                    let pattern = self.settings.log_pattern.trim();
                    let log = LogConfig {
                        dir: PathBuf::from(self.settings.log_dir.trim()),
                        filename_pattern: if pattern.is_empty() {
                            self.config.log.filename_pattern.clone()
                        } else {
                            pattern.to_string()
                        },
                        timestamp_each_line: self.settings.log_timestamp,
                        include_tx: self.settings.log_tx,
                        save_filtered: self.settings.log_save_filtered,
                        split_enabled: self.settings.log_split_enabled,
                        split_mode: self.settings.log_split_mode,
                        max_file_size_mb: self.settings.log_split_size_mb.max(1) as u64,
                        split_interval_minutes: self.settings.log_split_minutes.max(1) as u64,
                        ..self.config.log.clone()
                    };
                    let filter = FilterConfig {
                        enabled: !kw.is_empty(),
                        keywords: kw,
                        mode: self.settings.filter_mode,
                        case_sensitive: self.settings.filter_case,
                        regex: self.settings.filter_regex,
                    };
                    result = Some((display, log, filter));
                }

                if apply_dir {
                    let dir = PathBuf::from(self.settings.log_dir.trim());
                    if dir.as_os_str().is_empty() {
                        self.toast("请填写日志目录");
                    } else {
                        match self.engine.start_logging(Some(dir)) {
                            Ok(st) => {
                                self.log = st;
                                self.toast("日志目录已应用");
                            }
                            Err(e) => self.toast(format!("日志开启失败：{}", e)),
                        }
                    }
                }
            });
        self.show_settings = open && !do_save;
        if do_about {
            self.show_settings = false;
            self.show_about = true;
        }
        if do_import {
            self.show_settings = false;
            self.import_settings();
        }
        if do_export {
            self.export_settings();
        }
        if let Some((display, log, filter)) = result {
            if self.apply_patch(ConfigPatch {
                display: Some(display),
                log: Some(log),
                filter: Some(filter),
                ..Default::default()
            }) {
                self.show_settings = false;
                self.toast("已保存设置");
            }
        }
    }

    /// 导入弹窗：先选择「选择文件」还是「粘贴文本」，支持直接粘贴 JSON 文本导入
    fn import_window(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.import_dialog.take() else {
            return;
        };
        let kind = dialog.kind;
        let (filter_label, _) = kind.file_filter();
        let mut open = true;
        let mut do_file = false;
        let mut do_paste = false;
        let mut do_import = false;
        let mut do_cancel = false;
        egui::Window::new(format!("导入{}", kind.title()))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(560.0)
            .default_pos(centered_pos(ctx, 560.0, 400.0))
            .show(ctx, |ui| {
                ui.set_width(540.0);
                ui.label(
                    RichText::new(format!(
                        "请选择要导入的 {} JSON 文件，或直接粘贴 JSON 文本内容（复制后按 Ctrl+V 即可）。",
                        kind.title()
                    ))
                    .size(12.0)
                    .color(theme::MUTED),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("选择文件…").size(12.5).strong().color(Color32::WHITE),
                            )
                            .fill(theme::PRIMARY)
                            .corner_radius(8)
                            .min_size(egui::vec2(96.0, 28.0)),
                        )
                        .on_hover_text(format!("从磁盘选择 {} 文件导入", filter_label))
                        .clicked()
                    {
                        do_file = true;
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new("粘贴文本").size(12.5))
                                .corner_radius(8)
                                .min_size(egui::vec2(96.0, 28.0)),
                        )
                        .on_hover_text("点击后在下方文本框内按 Ctrl+V 粘贴 JSON 文本")
                        .clicked()
                    {
                        do_paste = true;
                    }
                });
                ui.add_space(8.0);
                ui.label(RichText::new("JSON 文本").size(11.5).strong().color(theme::MUTED));
                ui.add_space(3.0);
                let edit = ui.add(
                    egui::TextEdit::multiline(&mut dialog.text)
                        .desired_width(f32::INFINITY)
                        .desired_rows(10)
                        .font(theme::font_mono(11.5))
                        .hint_text("在此粘贴 JSON 文本（Ctrl+V）…"),
                );
                if do_paste || dialog.focus_text {
                    edit.request_focus();
                    dialog.focus_text = false;
                }
                if let Some(err) = &dialog.error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(err).size(11.5).color(theme::ERROR_FG));
                }
                ui.add_space(10.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 30.0),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        let can_import = !dialog.text.trim().is_empty();
                        if ui
                            .add_enabled(
                                can_import,
                                egui::Button::new(
                                    RichText::new("导入").size(12.5).strong().color(Color32::WHITE),
                                )
                                .fill(theme::PRIMARY)
                                .corner_radius(8)
                                .min_size(egui::vec2(82.0, 30.0)),
                            )
                            .on_hover_text("导入上方文本框中的 JSON 内容")
                            .clicked()
                        {
                            do_import = true;
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("取消").size(12.5))
                                    .corner_radius(8)
                                    .min_size(egui::vec2(72.0, 30.0)),
                            )
                            .clicked()
                        {
                            do_cancel = true;
                        }
                    },
                );
            });

        let mut keep_open = dialog.error.is_some() || open;
        if do_cancel || !open {
            self.import_dialog = None;
            return;
        }
        if do_file {
            match rfd::FileDialog::new()
                .add_filter(filter_label, &["json"])
                .pick_file()
            {
                Some(path) => match std::fs::read_to_string(&path) {
                    Ok(text) => match self.apply_import_text(kind, &text) {
                        Ok(msg) => {
                            self.toast(msg);
                            keep_open = false;
                            dialog.error = None;
                        }
                        Err(e) => dialog.error = Some(e),
                    },
                    Err(e) => dialog.error = Some(format!("读取文件失败：{}", e)),
                },
                None => keep_open = true,
            }
        }
        if do_import {
            match self.apply_import_text(kind, &dialog.text) {
                Ok(msg) => {
                    self.toast(msg);
                    keep_open = false;
                    dialog.error = None;
                }
                Err(e) => dialog.error = Some(e),
            }
        }
        if keep_open {
            self.import_dialog = Some(dialog);
        } else if dialog.error.is_some() {
            self.import_dialog = Some(dialog);
        } else {
            self.import_dialog = None;
        }
    }

    /// 关于弹窗：图标、版本、一句话介绍与可点击的开源地址
    fn about_window(&mut self, ctx: &egui::Context) {
        if !self.show_about {
            return;
        }
        let mut open = true;
        let mut close = false;
        egui::Window::new("关于 GetLog")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .default_pos(centered_pos(ctx, 420.0, 380.0))
            .show(ctx, |ui| {
                ui.set_width(400.0);
                ui.vertical_centered(|ui| {
                    ui.add_space(6.0);
                    if let Some(tex) = &self.logo {
                        ui.add(
                            egui::Image::new((tex.id(), egui::vec2(68.0, 68.0))).corner_radius(16),
                        );
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new("GetLog").size(22.0).strong());
                    ui.add_space(6.0);
                    let ver_text = format!("版本 {}", env!("CARGO_PKG_VERSION"));
                    let ver_galley = ui.painter().layout_no_wrap(
                        ver_text,
                        egui::FontId::proportional(11.5),
                        theme::PRIMARY_DARK,
                    );
                    let pill_w = ver_galley.size().x + 24.0;
                    let (pill_area, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 24.0),
                        Sense::hover(),
                    );
                    let pill_rect =
                        egui::Rect::from_center_size(pill_area.center(), egui::vec2(pill_w, 22.0));
                    ui.painter()
                        .rect_filled(pill_rect, 9.0, theme::PRIMARY_SOFT);
                    ui.painter().galley(
                        egui::pos2(
                            pill_rect.center().x - ver_galley.size().x / 2.0,
                            pill_rect.center().y - ver_galley.size().y / 2.0,
                        ),
                        ver_galley,
                        theme::PRIMARY_DARK,
                    );
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("基于 Rust + egui 构建的原生串口调试与日志记录工具。")
                            .size(12.5)
                            .color(theme::MUTED),
                    );
                });
                ui.add_space(12.0);
                theme::section_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let link = "https://github.com/Joeyli08/GetLog";
                    let label_galley = ui.painter().layout_no_wrap(
                        "开源地址".to_string(),
                        egui::FontId::proportional(11.5),
                        theme::MUTED,
                    );
                    let link_galley = ui.painter().layout_no_wrap(
                        link.to_string(),
                        egui::FontId::proportional(12.0),
                        theme::PRIMARY_DARK,
                    );
                    let gap = 6.0;
                    let label_size = label_galley.size();
                    let link_size = link_galley.size();
                    let row_w = label_size.x + gap + link_size.x;
                    let row_h = link_size.y.max(22.0);
                    let (area, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), row_h),
                        Sense::hover(),
                    );
                    let start_x = area.center().x - row_w / 2.0;
                    ui.painter().galley(
                        egui::pos2(start_x, area.center().y - label_size.y / 2.0),
                        label_galley,
                        theme::MUTED,
                    );
                    let link_pos = egui::pos2(
                        start_x + label_size.x + gap,
                        area.center().y - link_size.y / 2.0,
                    );
                    let rect = egui::Rect::from_min_size(link_pos, link_size);
                    let resp =
                        ui.interact(rect, ui.id().with("about_open_source_link"), Sense::click());
                    ui.painter()
                        .galley(link_pos, link_galley, theme::PRIMARY_DARK);
                    ui.painter().line_segment(
                        [
                            egui::pos2(rect.left(), rect.bottom() + 1.5),
                            egui::pos2(rect.right(), rect.bottom() + 1.5),
                        ],
                        Stroke::new(1.0_f32, theme::PRIMARY_DARK),
                    );
                    let resp = resp
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text("点击在浏览器中打开开源仓库");
                    if resp.clicked() {
                        open_external_url(link);
                    }
                });
                ui.add_space(12.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 28.0),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("关闭").size(12.5))
                                    .min_size(egui::vec2(72.0, 28.0)),
                            )
                            .clicked()
                        {
                            close = true;
                        }
                    },
                );
            });
        self.show_about = open && !close;
    }

    fn auto_edit_window(&mut self, ctx: &egui::Context) {
        let Some(mut edit) = self.auto_edit.take() else {
            return;
        };
        if edit.index >= self.auto_draft.len() {
            return;
        }
        let mut open = true;
        let mut save = false;
        let mut cancel = false;
        egui::Window::new("编辑自动发送")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(430.0)
            .default_pos(centered_pos(ctx, 430.0, 330.0))
            .show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(
                    RichText::new("名称（可选）")
                        .size(11.5)
                        .strong()
                        .color(theme::MUTED),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut edit.draft.name)
                        .hint_text("例如 开机指令")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new("发送内容（文本可直接写 \\r\\n 表示回车换行）")
                        .size(11.5)
                        .strong()
                        .color(theme::MUTED),
                );
                ui.add(
                    egui::TextEdit::multiline(&mut edit.draft.content)
                        .hint_text("AT+RST\\r\\n")
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .font(theme::font_mono(12.0)),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        form_label(ui, 180.0, "格式");
                        combo_cell(ui, 180.0, |ui| {
                            egui::ComboBox::from_id_salt("am_format")
                                .width(180.0)
                                .selected_text(send_format_label(edit.draft.format))
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut edit.draft.format,
                                        SendFormat::Text,
                                        "文本",
                                    );
                                    ui.selectable_value(
                                        &mut edit.draft.format,
                                        SendFormat::Hex,
                                        "HEX",
                                    );
                                });
                        });
                    });
                    ui.vertical(|ui| {
                        form_label(ui, 140.0, "发送间隔（ms）");
                        control_cell(ui, 140.0, |ui| {
                            ui.add(
                                egui::DragValue::new(&mut edit.draft.interval)
                                    .range(10..=600_000)
                                    .speed(10.0),
                            );
                        });
                    });
                    ui.vertical(|ui| {
                        form_label(ui, 140.0, "发送次数（0=不限）");
                        control_cell(ui, 140.0, |ui| {
                            ui.add(
                                egui::DragValue::new(&mut edit.draft.repeat)
                                    .range(0..=999_999)
                                    .speed(1.0),
                            );
                        });
                    });
                });
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("保存")
                                    .size(13.0)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(theme::PRIMARY)
                            .min_size(egui::vec2(76.0, 30.0)),
                        )
                        .clicked()
                    {
                        save = true;
                    }
                    if ui
                        .add(egui::Button::new("取消").min_size(egui::vec2(68.0, 30.0)))
                        .clicked()
                    {
                        cancel = true;
                    }
                });
            });
        if save {
            let content = super::unesc_ctrl(&edit.draft.content);
            if content.is_empty() {
                self.toast("请填写发送内容");
                self.auto_edit = Some(edit);
                return;
            }
            if let Some(it) = self.auto_draft.get_mut(edit.index) {
                it.name = edit.draft.name.trim().to_string();
                it.content = super::esc_ctrl(&content);
                it.format = edit.draft.format;
                it.interval_ms = edit.draft.interval.max(10);
                it.repeat = edit.draft.repeat;
            }
            self.auto_dirty_at = Some(Instant::now());
            self.save_auto_draft();
            self.toast("已保存自动发送");
            return;
        }
        if open && !cancel {
            self.auto_edit = Some(edit);
        }
    }

    fn preset_edit_window(&mut self, ctx: &egui::Context) {
        let Some(mut edit) = self.preset_edit.take() else {
            return;
        };
        if edit.index >= self.preset_draft.len() {
            return;
        }
        let mut open = true;
        let mut save = false;
        let mut cancel = false;
        egui::Window::new("编辑固定指令")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .default_pos(centered_pos(ctx, 420.0, 300.0))
            .show(ctx, |ui| {
                ui.set_width(410.0);
                ui.label(
                    RichText::new("名称（可选）")
                        .size(11.5)
                        .strong()
                        .color(theme::MUTED),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut edit.draft.title)
                        .hint_text("例如 AT")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new("发送内容")
                        .size(11.5)
                        .strong()
                        .color(theme::MUTED),
                );
                ui.add(
                    egui::TextEdit::multiline(&mut edit.draft.content)
                        .hint_text("AT")
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .font(theme::font_mono(12.0)),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        form_label(ui, 180.0, "格式");
                        combo_cell(ui, 180.0, |ui| {
                            egui::ComboBox::from_id_salt("pm_format")
                                .width(180.0)
                                .selected_text(send_format_label(edit.draft.format))
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut edit.draft.format,
                                        SendFormat::Text,
                                        "文本",
                                    );
                                    ui.selectable_value(
                                        &mut edit.draft.format,
                                        SendFormat::Hex,
                                        "HEX",
                                    );
                                });
                        });
                    });
                    ui.vertical(|ui| {
                        form_label(ui, 140.0, "发送前延时（ms）");
                        control_cell(ui, 140.0, |ui| {
                            ui.add(
                                egui::DragValue::new(&mut edit.draft.delay_ms)
                                    .range(0..=60_000)
                                    .speed(10.0),
                            );
                        });
                    });
                });
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("保存")
                                    .size(13.0)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(theme::PRIMARY)
                            .min_size(egui::vec2(76.0, 30.0)),
                        )
                        .clicked()
                    {
                        save = true;
                    }
                    if ui
                        .add(egui::Button::new("取消").min_size(egui::vec2(68.0, 30.0)))
                        .clicked()
                    {
                        cancel = true;
                    }
                });
            });
        if save {
            let content = super::esc_ctrl(&super::unesc_ctrl(edit.draft.content.trim()));
            if content.is_empty() {
                self.toast("请填写发送内容");
                self.preset_edit = Some(edit);
                return;
            }
            if let Some(p) = self.preset_draft.get_mut(edit.index) {
                p.title = edit.draft.title.trim().to_string();
                p.content = content;
                p.format = edit.draft.format;
                p.delay_ms = edit.draft.delay_ms;
            }
            self.preset_dirty_at = Some(Instant::now());
            self.save_preset_draft(false);
            self.toast("已保存固定指令");
            return;
        }
        if open && !cancel {
            self.preset_edit = Some(edit);
        }
    }

    /// 过滤关键词弹窗：可设置关键词、字色、填充色；字色与填充色均提供 10 个预设色和自定义取色
    fn filter_edit_window(&mut self, ctx: &egui::Context) {
        let Some(mut edit) = self.filter_edit.clone() else {
            return;
        };
        if let Some(i) = edit.index {
            if i >= self.filter_draft.len() {
                self.filter_edit = None;
                return;
            }
        }
        let mut open = true;
        let mut do_save = false;
        let mut do_cancel = false;
        let mut open_custom: Option<ColorTarget> = None;
        let title = if edit.index.is_some() {
            "编辑过滤关键词"
        } else {
            "添加过滤关键词"
        };
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(510.0)
            .default_pos(centered_pos(ctx, 510.0, 520.0))
            .show(ctx, |ui| {
                ui.set_width(490.0);
                // 关键词
                theme::section_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new("关键词")
                            .size(11.5)
                            .strong()
                            .color(theme::MUTED),
                    );
                    ui.add_space(3.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut edit.draft.keyword)
                            .hint_text("要匹配并高亮的文本")
                            .desired_width(f32::INFINITY)
                            .font(theme::font_mono(12.5)),
                    );
                });
                ui.add_space(8.0);
                // 字色：标题 + 色块 + 其他颜色
                color_picker_section(
                    ui,
                    &mut edit.draft.color,
                    "字色",
                    ColorTarget::Text,
                    &mut open_custom,
                );
                ui.add_space(8.0);
                // 填充色：标题 + 色块 + 其他颜色
                color_picker_section(
                    ui,
                    &mut edit.draft.background,
                    "填充色",
                    ColorTarget::Fill,
                    &mut open_custom,
                );
                ui.add_space(8.0);
                // 匹配方式
                theme::section_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let row_w = ui.available_width();
                    exact_cell(
                        ui,
                        row_w,
                        28.0,
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.label(
                                RichText::new("匹配方式")
                                    .size(11.5)
                                    .strong()
                                    .color(theme::MUTED),
                            );
                            ui.checkbox(&mut edit.draft.regex, "正则");
                            ui.checkbox(&mut edit.draft.case_sensitive, "区分大小写");
                        },
                    );
                });
                ui.add_space(8.0);
                // 预览
                theme::section_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new("预览")
                            .size(11.5)
                            .strong()
                            .color(theme::MUTED),
                    );
                    ui.add_space(4.0);
                    let fg = theme::parse_hex_color(&edit.draft.color).unwrap_or(theme::TEXT);
                    let bg = theme::parse_hex_color(&edit.draft.background)
                        .unwrap_or(Color32::TRANSPARENT);
                    let kw_txt = if edit.draft.keyword.is_empty() {
                        "关键词预览".to_string()
                    } else {
                        edit.draft.keyword.clone()
                    };
                    ui.horizontal(|ui| {
                        egui::Frame::new()
                            .fill(bg)
                            .corner_radius(6)
                            .inner_margin(Margin::symmetric(9, 4))
                            .stroke(Stroke::new(1.0_f32, theme::LINE))
                            .show(ui, |ui| {
                                ui.label(RichText::new(kw_txt).size(12.0).color(fg).monospace());
                            });
                    });
                });
                ui.add_space(10.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(egui::Button::new("取消").min_size(egui::vec2(68.0, 30.0)))
                        .clicked()
                    {
                        do_cancel = true;
                    }
                    let label = if edit.index.is_some() {
                        "保存"
                    } else {
                        "添加"
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(label)
                                    .size(13.0)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(theme::PRIMARY)
                            .min_size(egui::vec2(86.0, 30.0)),
                        )
                        .clicked()
                    {
                        do_save = true;
                    }
                });
            });

        if let Some(target) = open_custom {
            let cur = match target {
                ColorTarget::Text => edit.draft.color.clone(),
                ColorTarget::Fill => edit.draft.background.clone(),
            };
            let fallback = match target {
                ColorTarget::Text => [0, 0, 0],
                ColorTarget::Fill => [0xFF, 0xFF, 0x00],
            };
            let (h, s, v) = theme::rgb_to_hsv(theme::hex_to_rgb(&cur, fallback));
            edit.custom = Some(CustomColor {
                target,
                h,
                s,
                v,
                original: cur,
            });
        }
        custom_color_window(ctx, &mut edit);

        if do_cancel || !open {
            self.filter_edit = None;
            return;
        }
        if do_save {
            let kw = edit.draft.keyword.trim().to_string();
            if kw.is_empty() {
                self.toast("请填写关键词");
                self.filter_edit = Some(edit);
                return;
            }
            if let Some(i) = edit.index {
                if i < self.filter_draft.len() {
                    let r = &mut self.filter_draft[i];
                    r.keyword = kw.clone();
                    r.color = edit.draft.color.clone();
                    r.background = edit.draft.background.clone();
                    r.regex = edit.draft.regex;
                    r.case_sensitive = edit.draft.case_sensitive;
                }
                self.toast("已保存过滤关键词");
            } else {
                let name = edit.draft.name.trim().to_string();
                self.filter_draft.push(HighlightRule {
                    id: getlog_core::preset::new_id(),
                    name,
                    keyword: kw,
                    color: edit.draft.color.clone(),
                    background: edit.draft.background.clone(),
                    enabled: true,
                    regex: edit.draft.regex,
                    case_sensitive: edit.draft.case_sensitive,
                    log_analyze_option: None,
                });
                self.toast("已添加过滤关键词");
            }
            self.save_filter_draft();
            self.filter_edit = None;
            return;
        }
        self.filter_edit = Some(edit);
    }

    fn rename_window(&mut self, ctx: &egui::Context) {
        if !self.show_rename {
            return;
        }
        let mut open = true;
        let mut do_save = false;
        let mut do_cancel = false;
        egui::Window::new("保存录制文件")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(500.0)
            .default_pos(centered_pos(ctx, 500.0, 250.0))
            .show(ctx, |ui| {
                ui.set_width(480.0);
                ui.label(
                    RichText::new("录制已完成，请为文件重命名并选择保存文件夹（后缀自动为 .log）")
                        .size(12.0)
                        .color(theme::MUTED),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new("文件名称")
                        .size(11.5)
                        .strong()
                        .color(theme::MUTED),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.rename_draft.name)
                        .desired_width(f32::INFINITY)
                        .font(theme::font_mono(12.5)),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new("保存文件夹")
                        .size(11.5)
                        .strong()
                        .color(theme::MUTED),
                );
                let row_w = ui.available_width();
                exact_cell(
                    ui,
                    row_w,
                    28.0,
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.rename_draft.dir)
                                .desired_width(360.0)
                                .vertical_align(Align::Center)
                                .font(theme::font_mono(12.0)),
                        );
                        if ui.button("选择文件夹…").clicked() {
                            let typed = PathBuf::from(self.rename_draft.dir.trim());
                            let start = if typed.is_dir() {
                                Some(typed)
                            } else {
                                typed
                                    .parent()
                                    .filter(|p| p.is_dir())
                                    .map(|p| p.to_path_buf())
                            };
                            let mut dialog = rfd::FileDialog::new();
                            if let Some(dir) = start {
                                dialog = dialog.set_directory(&dir);
                            }
                            if let Some(dir) = dialog.pick_folder() {
                                self.rename_draft.dir = dir.display().to_string();
                            }
                        }
                    },
                );
                ui.add_space(10.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(egui::Button::new("取消").min_size(egui::vec2(68.0, 30.0)))
                        .clicked()
                    {
                        do_cancel = true;
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("保存")
                                    .size(13.0)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(theme::PRIMARY)
                            .min_size(egui::vec2(86.0, 30.0)),
                        )
                        .clicked()
                    {
                        do_save = true;
                    }
                });
            });
        if do_cancel || !open {
            self.show_rename = false;
            return;
        }
        if do_save {
            let dir = PathBuf::from(self.rename_draft.dir.trim());
            if dir.as_os_str().is_empty() {
                self.toast("请选择保存文件夹");
                self.show_rename = true;
                return;
            }
            // 录制文件可能跨盘复制大文件，放到后台线程保存，避免卡住界面
            let from = self.rename_from.clone();
            let name = self.rename_draft.name.clone();
            let dir_text = self.rename_draft.dir.trim().to_string();
            let engine = self.engine.clone();
            let tx = self.bg_tx.clone();
            let repaint = self.repaint_handle();
            self.show_rename = false;
            self.toast("正在保存录制文件…");
            let spawned = thread::Builder::new()
                .name("getlog-record-save".into())
                .spawn(move || {
                    let msg = match engine.save_recorded_file(&from, &name, Path::new(&dir_text)) {
                        Ok(path) => BgMsg::Toast(format!("录制已保存：{}", path.display())),
                        Err(e) => BgMsg::RecordSaveFailed {
                            from,
                            name,
                            dir: dir_text,
                            error: e.to_string(),
                        },
                    };
                    let _ = tx.send(msg);
                    if let Some(c) = repaint {
                        c.request_repaint();
                    }
                });
            if let Err(e) = spawned {
                self.show_rename = true;
                self.toast(format!("启动保存线程失败：{}", e));
            }
        }
    }

    pub fn ui_toast(&mut self, ctx: &egui::Context) {
        let Some((msg, at)) = &self.toast else {
            return;
        };
        if at.elapsed().as_secs_f32() > 2.8 {
            self.toast = None;
            return;
        }
        let msg = msg.clone();
        // 提示条按内容自适应宽度：窗口够宽时单行显示，超过窗口可用宽度时再换行
        let font = egui::FontId::proportional(12.5);
        let max_text_w = (ctx.screen_rect().width() - 28.0 * 2.0 - 16.0).max(80.0);
        egui::Area::new(egui::Id::new("toast"))
            .order(egui::Order::Tooltip)
            .anchor(Align2::CENTER_BOTTOM, [0.0, -20.0])
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(0x14, 0x1C, 0x26, 0xE2))
                    .corner_radius(11)
                    .inner_margin(Margin::symmetric(14, 8))
                    .show(ui, |ui| {
                        let galley = ui.painter().layout(
                            msg.clone(),
                            font.clone(),
                            Color32::WHITE,
                            max_text_w,
                        );
                        let (rect, _) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
                        ui.painter().galley(rect.min, galley, Color32::WHITE);
                    });
            });
    }
}

/// 单个颜色选择区：当前色 + 12 个标准色预设 + 其他颜色（自定义取色）
fn color_picker_section(
    ui: &mut egui::Ui,
    value: &mut String,
    label: &str,
    target: ColorTarget,
    open_custom: &mut Option<ColorTarget>,
) {
    let current = theme::parse_hex_color(value).unwrap_or(Color32::TRANSPARENT);
    theme::section_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        // 标题 + 当前色块
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).size(12.0).strong().color(theme::TEXT));
            let (rect, _) = ui.allocate_exact_size(egui::vec2(30.0, 18.0), Sense::hover());
            let p = ui.painter();
            p.rect_filled(rect, 4.0, current);
            p.rect_stroke(
                rect,
                4.0,
                Stroke::new(1.0_f32, theme::LINE),
                egui::StrokeKind::Inside,
            );
            let hex_txt = if value.trim().is_empty() {
                "无".to_string()
            } else {
                value.trim().to_uppercase()
            };
            ui.label(
                RichText::new(hex_txt)
                    .size(11.0)
                    .monospace()
                    .color(theme::MUTED),
            );
        });
        ui.add_space(4.0);
        // 标准色色块
        ui.label(RichText::new("标准色").size(10.5).color(theme::MUTED));
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            for c in theme::PRESET_COLORS {
                let rgb = theme::hex_to_rgb(c, [0, 0, 0]);
                let fill = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                let selected = value.trim().eq_ignore_ascii_case(c);
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(30.0, 22.0), Sense::click());
                let p = ui.painter();
                p.rect_filled(rect, 3.0, fill);
                if selected {
                    p.rect_stroke(
                        rect.expand(1.5),
                        4.0,
                        Stroke::new(2.0_f32, theme::PRIMARY),
                        egui::StrokeKind::Outside,
                    );
                } else {
                    p.rect_stroke(
                        rect,
                        3.0,
                        Stroke::new(1.0_f32, Color32::from_rgb(0xB9, 0xC6, 0xD6)),
                        egui::StrokeKind::Inside,
                    );
                }
                let resp = resp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(c.to_uppercase());
                if resp.clicked() {
                    *value = c.to_string();
                }
            }
        });
        ui.add_space(5.0);
        // 其他颜色（自定义取色）
        if ui
            .add(
                egui::Button::new(RichText::new("其他颜色(M)…").size(11.5))
                    .min_size(egui::vec2(0.0, 24.0)),
            )
            .on_hover_text("打开自定义取色面板")
            .clicked()
        {
            *open_custom = Some(target);
        }
    });
}

/// 自定义颜色面板：饱和度/明度方块 + 色相条 + 对比预览 + 确定/取消
fn custom_color_window(ctx: &egui::Context, edit: &mut FilterEdit) {
    let Some(cc0) = edit.custom.clone() else {
        return;
    };
    let mut cc = cc0;
    let mut open = true;
    let mut confirm = false;
    let mut cancel = false;
    egui::Window::new("自定义颜色")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(320.0)
        .order(egui::Order::Foreground)
        .default_pos(centered_pos(ctx, 320.0, 360.0))
        .show(ctx, |ui| {
            ui.set_width(296.0);
            let rgb = theme::hsv_to_rgb(cc.h, cc.s, cc.v);
            let new_col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
            let old_col = theme::parse_hex_color(&cc.original).unwrap_or(Color32::TRANSPARENT);
            ui.horizontal(|ui| {
                ui.label(RichText::new("当前").size(11.0).color(theme::MUTED));
                let (r1, _) = ui.allocate_exact_size(egui::vec2(30.0, 24.0), Sense::hover());
                let p = ui.painter();
                p.rect_filled(r1, 4.0, old_col);
                p.rect_stroke(
                    r1,
                    4.0,
                    Stroke::new(1.0_f32, theme::LINE),
                    egui::StrokeKind::Inside,
                );
                ui.label(RichText::new("新增").size(11.0).color(theme::MUTED));
                let (r2, _) = ui.allocate_exact_size(egui::vec2(30.0, 24.0), Sense::hover());
                let p = ui.painter();
                p.rect_filled(r2, 4.0, new_col);
                p.rect_stroke(
                    r2,
                    4.0,
                    Stroke::new(1.0_f32, theme::LINE),
                    egui::StrokeKind::Inside,
                );
                ui.label(
                    RichText::new(theme::rgb_to_hex(rgb))
                        .size(11.5)
                        .monospace()
                        .color(theme::TEXT),
                );
            });
            ui.add_space(8.0);

            // 饱和度 / 明度方块
            let (rect, resp) =
                ui.allocate_exact_size(egui::vec2(292.0, 152.0), Sense::click_and_drag());
            let hue_rgb = theme::hsv_to_rgb(cc.h, 1.0, 1.0);
            let hue_col = Color32::from_rgb(hue_rgb[0], hue_rgb[1], hue_rgb[2]);
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(rect.left_top(), Color32::WHITE);
            mesh.colored_vertex(rect.right_top(), hue_col);
            mesh.colored_vertex(rect.right_bottom(), Color32::BLACK);
            mesh.colored_vertex(rect.left_bottom(), Color32::BLACK);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            ui.painter().add(mesh);
            ui.painter().rect_stroke(
                rect,
                0.0,
                Stroke::new(1.0_f32, theme::LINE),
                egui::StrokeKind::Inside,
            );
            if resp.clicked() || resp.dragged() {
                if let Some(pos) = ctx.pointer_interact_pos() {
                    cc.s = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
                    cc.v = (1.0 - (pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
                }
            }
            let marker = egui::pos2(
                rect.left() + cc.s * rect.width(),
                rect.top() + (1.0 - cc.v) * rect.height(),
            );
            ui.painter()
                .circle_stroke(marker, 7.0, Stroke::new(2.0_f32, Color32::WHITE));
            ui.painter().circle_stroke(
                marker,
                8.5,
                Stroke::new(1.0_f32, Color32::from_black_alpha(130)),
            );
            ui.add_space(8.0);

            // 色相条
            let (hrect, hresp) =
                ui.allocate_exact_size(egui::vec2(292.0, 16.0), Sense::click_and_drag());
            let segs = 72usize;
            let mut hmesh = egui::Mesh::default();
            for i in 0..segs {
                let h0 = i as f32 / segs as f32 * 360.0;
                let h1 = (i + 1) as f32 / segs as f32 * 360.0;
                let c0 = theme::hsv_to_rgb(h0, 1.0, 1.0);
                let c1 = theme::hsv_to_rgb(h1, 1.0, 1.0);
                let x0 = hrect.left() + hrect.width() * (i as f32 / segs as f32);
                let x1 = hrect.left() + hrect.width() * ((i + 1) as f32 / segs as f32);
                let base = hmesh.vertices.len() as u32;
                hmesh.colored_vertex(
                    egui::pos2(x0, hrect.top()),
                    Color32::from_rgb(c0[0], c0[1], c0[2]),
                );
                hmesh.colored_vertex(
                    egui::pos2(x1, hrect.top()),
                    Color32::from_rgb(c1[0], c1[1], c1[2]),
                );
                hmesh.colored_vertex(
                    egui::pos2(x1, hrect.bottom()),
                    Color32::from_rgb(c1[0], c1[1], c1[2]),
                );
                hmesh.colored_vertex(
                    egui::pos2(x0, hrect.bottom()),
                    Color32::from_rgb(c0[0], c0[1], c0[2]),
                );
                hmesh.add_triangle(base, base + 1, base + 2);
                hmesh.add_triangle(base, base + 2, base + 3);
            }
            ui.painter().add(hmesh);
            ui.painter().rect_stroke(
                hrect,
                2.0,
                Stroke::new(1.0_f32, theme::LINE),
                egui::StrokeKind::Inside,
            );
            if hresp.clicked() || hresp.dragged() {
                if let Some(pos) = ctx.pointer_interact_pos() {
                    let t = ((pos.x - hrect.left()) / hrect.width()).clamp(0.0, 1.0);
                    cc.h = (t * 360.0).min(359.9);
                }
            }
            let hx = hrect.left() + hrect.width() * cc.h / 360.0;
            ui.painter().line_segment(
                [
                    egui::pos2(hx, hrect.top() - 2.0),
                    egui::pos2(hx, hrect.bottom() + 2.0),
                ],
                Stroke::new(2.5_f32, Color32::WHITE),
            );
            ui.painter().line_segment(
                [
                    egui::pos2(hx, hrect.top() - 2.0),
                    egui::pos2(hx, hrect.bottom() + 2.0),
                ],
                Stroke::new(1.0_f32, Color32::BLACK),
            );
            ui.add_space(10.0);
            ui.allocate_ui_with_layout(
                egui::vec2(292.0, 30.0),
                Layout::right_to_left(Align::Center),
                |ui| {
                    if ui
                        .add(egui::Button::new("取消").min_size(egui::vec2(68.0, 28.0)))
                        .clicked()
                    {
                        cancel = true;
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("确定")
                                    .size(12.5)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(theme::PRIMARY)
                            .min_size(egui::vec2(80.0, 28.0)),
                        )
                        .clicked()
                    {
                        confirm = true;
                    }
                },
            );
        });
    if confirm {
        let rgb = theme::hsv_to_rgb(cc.h, cc.s, cc.v);
        let hex = theme::rgb_to_hex(rgb);
        match cc.target {
            ColorTarget::Text => edit.draft.color = hex,
            ColorTarget::Fill => edit.draft.background = hex,
        }
        edit.custom = None;
    } else if cancel || !open {
        edit.custom = None;
    } else {
        edit.custom = Some(cc);
    }
}

fn encoding_label(e: TextEncoding) -> &'static str {
    match e {
        TextEncoding::Utf8 => "UTF-8",
        TextEncoding::Gbk => "GBK",
        TextEncoding::Latin1 => "Latin1",
    }
}

fn ts_label(t: TimestampFormat) -> &'static str {
    match t {
        TimestampFormat::None => "不显示",
        TimestampFormat::DateTimeMs => "[YYYY-MM-DD HH:MM:SS.mmm]",
        TimestampFormat::TimeMs => "HH:MM:SS.mmm",
        TimestampFormat::DeltaMs => "时间差 ms",
        TimestampFormat::DeltaUs => "时间差 us",
    }
}

fn send_format_label(f: SendFormat) -> &'static str {
    match f {
        SendFormat::Text => "文本",
        SendFormat::Hex => "HEX",
    }
}

/// 固定尺寸槽：先精确占位，再把内容放进槽内按指定布局排布，避免不同文字行高导致列错位
fn exact_cell<R>(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    layout: Layout,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect).layout(layout), add)
        .inner
}

/// 弹窗内两列并排时的标签槽：固定高度并垂直居中，保证左右标签及下方控件起始位置一致
fn form_label(ui: &mut egui::Ui, width: f32, text: &str) {
    exact_cell(
        ui,
        width,
        20.0,
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.label(RichText::new(text).size(11.5).strong().color(theme::MUTED));
        },
    );
}

/// 弹窗内的控件槽：固定高度并垂直居中，保证同一行的下拉框与数值框文字落在同一水平线
fn control_cell<R>(ui: &mut egui::Ui, width: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    exact_cell(ui, width, 28.0, Layout::left_to_right(Align::Center), add)
}

/// 下拉框槽：ComboBox 在固定槽内会额外下移一个按钮内边距，这里上移等量距离，
/// 使其与同一行的数值框（DragValue）文字中心线对齐
fn combo_cell<R>(ui: &mut egui::Ui, width: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let pad_y = ui.spacing().button_padding.y;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 28.0), Sense::hover());
    let rect = rect.translate(egui::vec2(0.0, -pad_y));
    ui.allocate_new_ui(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
        add,
    )
    .inner
}

/// 设置页统一输入框：与编码 / 时间戳下拉框相同的白底细边框圆角风格
fn styled_field(ui: &mut egui::Ui, value: &mut String, inner_width: f32) -> egui::Response {
    let outer_w = inner_width + 16.0;
    ui.allocate_ui_with_layout(
        egui::vec2(outer_w, 28.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            theme::field_frame()
                .show(ui, |ui| {
                    ui.add_sized(
                        [inner_width, 18.0],
                        egui::TextEdit::singleline(value)
                            .frame(false)
                            .margin(Margin::symmetric(0, 0))
                            .vertical_align(Align::Center)
                            .font(theme::font_mono(12.0)),
                    )
                })
                .inner
        },
    )
    .inner
}

/// 弹窗首次打开的居中位置；窗口不锁定位置，可自由拖动
fn centered_pos(ctx: &egui::Context, w: f32, h: f32) -> egui::Pos2 {
    let screen = ctx.screen_rect();
    let x = (screen.center().x - w * 0.5)
        .max(screen.left() + 8.0)
        .min((screen.right() - w - 8.0).max(screen.left() + 8.0));
    let y = (screen.center().y - h * 0.5)
        .max(screen.top() + 8.0)
        .min((screen.bottom() - h - 8.0).max(screen.top() + 8.0));
    egui::pos2(x, y)
}

fn open_external_url(url: &str) {
    #[cfg(target_os = "windows")]
    let cmd = ("cmd", vec!["/C", "start", "", url]);
    #[cfg(target_os = "macos")]
    let cmd = ("open", vec![url]);
    #[cfg(all(unix, not(target_os = "macos")))]
    let cmd = ("xdg-open", vec![url]);
    let _ = std::process::Command::new(cmd.0).args(&cmd.1).spawn();
}
