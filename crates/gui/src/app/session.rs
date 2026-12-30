//! 中栏：当前会话（日志打印 + 日志分析）

use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Color32, CursorIcon, FontId, Layout, Margin, RichText, Sense, Stroke};
use getlog_core::config::ConfigPatch;
use getlog_core::models::{Direction, DisplayMode, LogFrame, TimestampFormat};

use super::{
    format_bytes, stat_card, AnaDock, CachedStatCard, GetLogApp, HEADER_ROW_H, WINDOW_PAD,
};
use crate::theme;

/// 标题栏圆角框内边距与下方间距：内容行 28 + 上下各 2 + 间距 4 = 36
const HEADER_PAD_Y: f32 = 2.0;
const HEADER_GAP: f32 = 4.0;
const HEADER_H: f32 = super::HEADER_ROW_H + HEADER_PAD_Y * 2.0 + HEADER_GAP;
const SPLITTER_H: f32 = 20.0;
const SPLITTER_W: f32 = 20.0;

/// 「当前会话」「日志分析」标题栏外层的圆角矩形框
fn session_header_frame() -> egui::Frame {
    theme::section_frame().inner_margin(Margin::symmetric(8, HEADER_PAD_Y as i8))
}

impl GetLogApp {
    pub fn ui_session(&mut self, ctx: &egui::Context) {
        let pad = WINDOW_PAD as i8;
        let left_margin = if self.left_collapsed || !self.show_left_panel {
            pad
        } else {
            0
        };
        let right_margin = if self.right_collapsed || !self.show_right_panel {
            pad
        } else {
            0
        };
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.inner_margin(Margin {
                left: left_margin,
                right: right_margin,
                top: 0,
                bottom: pad,
            }))
            .show(ctx, |ui| {
                theme::panel_frame()
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        let avail_w = ui.available_width();
                        ui.set_min_height(ui.available_height());
                        ui.set_min_width(avail_w);
                        let total_h = ui.available_height();
                        let w = ui.available_width();

                        if self.ana_collapsed {
                            // 日志分析折叠后完全隐藏，当前会话占满中栏
                            ui.allocate_ui_with_layout(
                                egui::vec2(w, total_h),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    self.print_header(ui);
                                    self.print_body(ui);
                                },
                            );
                            return;
                        }

                        match self.ana_dock {
                            AnaDock::Top | AnaDock::Bottom => {
                                self.session_vertical(ui, w, total_h);
                            }
                            AnaDock::Left | AnaDock::Right => {
                                self.session_horizontal(ui, w, total_h);
                            }
                        }
                    });
            });
    }

    /// 上下停靠：当前会话与日志分析上下分布，中间一条可拖动水平分割线
    fn session_vertical(&mut self, ui: &mut egui::Ui, w: f32, total_h: f32) {
        // 高度已在下方精确分配，清掉纵向默认间距，避免内容溢出把卡片撑高
        ui.spacing_mut().item_spacing.y = 0.0;
        let content_total = (total_h - HEADER_H * 2.0 - SPLITTER_H - 4.0).max(140.0);
        let min_ratio = (80.0 / content_total).min(0.45);
        let max_ratio = 1.0 - min_ratio;
        self.session_split = self.session_split.clamp(min_ratio, max_ratio);
        let print_content = content_total * self.session_split;
        let print_h = HEADER_H + print_content;
        let ana_h = HEADER_H + (content_total - print_content);
        let ana_on_top = self.ana_dock == AnaDock::Top;

        let draw_print = |app: &mut Self, ui: &mut egui::Ui| {
            app.print_header(ui);
            app.print_body(ui);
        };
        let draw_ana = |app: &mut Self, ui: &mut egui::Ui| {
            app.ana_header(ui, false);
            app.ana_body(ui);
        };

        let v_sign = if ana_on_top { -1.0 } else { 1.0 };
        if ana_on_top {
            ui.allocate_ui_with_layout(egui::vec2(w, ana_h), Layout::top_down(Align::Min), |ui| {
                ui.set_min_size(egui::vec2(w, ana_h));
                draw_ana(self, ui);
            });
            ui.add_space(2.0);
            self.v_splitter(
                ui,
                content_total,
                print_content,
                min_ratio,
                max_ratio,
                v_sign,
            );
            ui.add_space(2.0);
            ui.allocate_ui_with_layout(
                egui::vec2(w, print_h),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_size(egui::vec2(w, print_h));
                    draw_print(self, ui);
                },
            );
        } else {
            ui.allocate_ui_with_layout(
                egui::vec2(w, print_h),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_size(egui::vec2(w, print_h));
                    draw_print(self, ui);
                },
            );
            ui.add_space(2.0);
            self.v_splitter(
                ui,
                content_total,
                print_content,
                min_ratio,
                max_ratio,
                v_sign,
            );
            ui.add_space(2.0);
            ui.allocate_ui_with_layout(egui::vec2(w, ana_h), Layout::top_down(Align::Min), |ui| {
                ui.set_min_size(egui::vec2(w, ana_h));
                draw_ana(self, ui);
            });
        }
    }

    /// 左右停靠：当前会话与日志分析左右分布，中间一条可拖动竖直分割线
    fn session_horizontal(&mut self, ui: &mut egui::Ui, w: f32, total_h: f32) {
        const PRINT_MIN_W: f32 = 60.0; // 仅容纳「当前会话」四个字
        const ANA_MIN_W: f32 = 70.0;
        let content_total = (w - SPLITTER_W - 4.0).max(1.0);
        let min_print = PRINT_MIN_W.min(content_total);
        let max_print = if content_total >= min_print + ANA_MIN_W {
            content_total - ANA_MIN_W
        } else {
            content_total
        };
        let min_ratio = (min_print / content_total).min(1.0);
        let max_ratio = (max_print / content_total).clamp(min_ratio, 1.0);
        self.session_split_x = self.session_split_x.clamp(min_ratio, max_ratio);
        let print_content = content_total * self.session_split_x;
        let print_w = print_content;
        let ana_w = content_total - print_content;
        let ana_on_left = self.ana_dock == AnaDock::Left;
        let delta_sign = if ana_on_left { -1.0 } else { 1.0 };

        let draw_print = |app: &mut Self, ui: &mut egui::Ui, width: f32| {
            ui.set_clip_rect(ui.max_rect());
            ui.set_min_size(egui::vec2(width, total_h));
            ui.set_max_width(width);
            app.print_header_compact(ui);
            app.print_body(ui);
        };
        let draw_ana = |app: &mut Self, ui: &mut egui::Ui, width: f32| {
            ui.set_clip_rect(ui.max_rect());
            ui.set_min_size(egui::vec2(width, total_h));
            ui.set_max_width(width);
            app.ana_header(ui, true);
            app.ana_body(ui);
        };

        ui.spacing_mut().item_spacing.x = 0.0;
        ui.horizontal(|ui| {
            if ana_on_left {
                ui.allocate_ui_with_layout(
                    egui::vec2(ana_w, total_h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        draw_ana(self, ui, ana_w);
                    },
                );
                ui.add_space(2.0);
                self.h_splitter(
                    ui,
                    total_h,
                    content_total,
                    print_content,
                    min_ratio,
                    max_ratio,
                    delta_sign,
                );
                ui.add_space(2.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(print_w, total_h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        draw_print(self, ui, print_w);
                    },
                );
            } else {
                ui.allocate_ui_with_layout(
                    egui::vec2(print_w, total_h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        draw_print(self, ui, print_w);
                    },
                );
                ui.add_space(2.0);
                self.h_splitter(
                    ui,
                    total_h,
                    content_total,
                    print_content,
                    min_ratio,
                    max_ratio,
                    delta_sign,
                );
                ui.add_space(2.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(ana_w, total_h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        draw_ana(self, ui, ana_w);
                    },
                );
            }
        });
    }

    /// 水平分割条：不显示抓手按钮，鼠标移到细线上即可上下拖动
    fn v_splitter(
        &mut self,
        ui: &mut egui::Ui,
        content_total: f32,
        print_content: f32,
        min_ratio: f32,
        max_ratio: f32,
        delta_sign: f32,
    ) {
        let w = ui.available_width();
        let (rect, resp) =
            ui.allocate_exact_size(egui::vec2(w, SPLITTER_H), Sense::click_and_drag());
        let resp = resp.on_hover_cursor(CursorIcon::ResizeVertical);
        if resp.dragged() {
            self.session_split = ((print_content + delta_sign * resp.drag_delta().y)
                / content_total)
                .clamp(min_ratio, max_ratio);
        }
        if resp.double_clicked() {
            self.session_split = 0.58;
        }
        let active = resp.hovered() || resp.dragged();
        let y = rect.center().y;
        let p = ui.painter();
        // 细分隔线始终保留，作为鼠标悬停 / 拖动的目标
        p.line_segment(
            [
                egui::pos2(rect.left() + 8.0, y),
                egui::pos2(rect.right() - 8.0, y),
            ],
            Stroke::new(1.0_f32, if active { theme::PRIMARY } else { theme::LINE }),
        );
        resp.on_hover_text("拖动调整「当前会话」与「日志分析」高度，双击恢复默认")
            .clicked();
    }

    /// 竖直分割条：不显示抓手按钮，鼠标移到细线上即可左右拖动
    fn h_splitter(
        &mut self,
        ui: &mut egui::Ui,
        total_h: f32,
        content_total: f32,
        print_content: f32,
        min_ratio: f32,
        max_ratio: f32,
        delta_sign: f32,
    ) {
        let (rect, resp) =
            ui.allocate_exact_size(egui::vec2(SPLITTER_W, total_h), Sense::click_and_drag());
        let resp = resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
        if resp.dragged() {
            self.session_split_x = ((print_content + delta_sign * resp.drag_delta().x)
                / content_total)
                .clamp(min_ratio, max_ratio);
        }
        if resp.double_clicked() {
            self.session_split_x = 0.58;
        }
        let active = resp.hovered() || resp.dragged();
        let x = rect.center().x;
        let p = ui.painter();
        p.line_segment(
            [
                egui::pos2(x, rect.top() + 8.0),
                egui::pos2(x, rect.bottom() - 8.0),
            ],
            Stroke::new(1.0_f32, if active { theme::PRIMARY } else { theme::LINE }),
        );
        resp.on_hover_text("拖动调整「当前会话」与「日志分析」宽度，双击恢复默认")
            .clicked();
    }

    fn print_header(&mut self, ui: &mut egui::Ui) {
        let w = ui.available_width();
        session_header_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(super::HEADER_ROW_H);
            if w < 390.0 {
                // 窄宽度只保留「当前会话」四个字，其余控件隐藏
                ui.horizontal(|ui| {
                    ui.label(RichText::new("当前会话").size(13.5).strong());
                    if self.reloading {
                        ui.label(
                            RichText::new("重新渲染中…")
                                .size(10.5)
                                .color(theme::OUTLINE),
                        );
                    }
                });
                return;
            }
            let show_extras = w >= 640.0;
            // 标题栏：所有控件都占用「满行高」单元格（文本统一按单元格中心绘制），
            // 左右两侧的中心线严格一致，不再受控件自身内容高度影响
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let title_g = ui.painter().layout_no_wrap(
                    "当前会话".to_owned(),
                    FontId::proportional(13.5),
                    theme::TEXT,
                );
                let (title_cell, _) = ui.allocate_exact_size(
                    egui::vec2(title_g.size().x + 1.0, HEADER_ROW_H),
                    Sense::hover(),
                );
                ui.painter().galley(
                    egui::pos2(
                        title_cell.left(),
                        title_cell.center().y - title_g.size().y / 2.0,
                    ),
                    title_g,
                    theme::TEXT,
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if show_extras {
                        self.header_toggles(ui, w >= 780.0);
                        self.header_mode_seg(ui);
                        ui.add_space(4.0);
                    }
                    self.header_stats(ui);
                    if self.reloading {
                        ui.label(
                            RichText::new("重新渲染中…")
                                .size(10.5)
                                .color(theme::OUTLINE),
                        );
                    }
                });
            });
        });
        ui.add_space(HEADER_GAP);
    }

    /// 左右停靠时的两行紧凑标题栏，避免窄宽度下元素互相重叠
    fn print_header_compact(&mut self, ui: &mut egui::Ui) {
        let w = ui.available_width();
        session_header_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("当前会话").size(13.0).strong());
                if self.reloading {
                    ui.label(
                        RichText::new("重新渲染中…")
                            .size(10.0)
                            .color(theme::OUTLINE),
                    );
                }
                if w >= 330.0 {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        self.header_stats(ui);
                    });
                }
            });
            if w >= 190.0 {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    self.header_mode_seg(ui);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        self.header_toggles(ui, false);
                    });
                });
            }
        });
        ui.add_space(HEADER_GAP);
    }

    /// 状态数字变化时才重新格式化并排版文本，其余帧直接复用缓存
    fn refresh_stats_cache(&mut self, ui: &egui::Ui) {
        let rate = self.status.rx_rate_bps;
        let key = (
            self.status.rx_bytes,
            self.status.tx_bytes,
            rate.to_bits(),
            self.status.duration_secs,
        );
        if self.stats_cache.key == Some(key) && self.stats_cache.cards.is_some() {
            return;
        }
        let (rate_txt, rate_unit) = if rate >= 1024.0 * 1024.0 {
            (format!("{:.1}", rate / (1024.0 * 1024.0)), "MB/s")
        } else if rate >= 1024.0 {
            (format!("{:.1}", rate / 1024.0), "KB/s")
        } else {
            (format!("{}", rate.round() as u64), "B/s")
        };
        let sec = self.status.duration_secs;
        let time_txt = format!("{:02}:{:02}", sec / 60, sec % 60);
        let (rx_txt, rx_unit) = format_bytes(self.status.rx_bytes);
        let (tx_txt, tx_unit) = format_bytes(self.status.tx_bytes);
        let make = |label: Option<&str>,
                    value: &str,
                    unit: Option<&str>,
                    color: Color32|
         -> CachedStatCard {
            let painter = ui.painter();
            CachedStatCard {
                label: label.map(|l| {
                    painter.layout_no_wrap(
                        l.to_owned(),
                        egui::FontId::proportional(10.5),
                        theme::MUTED,
                    )
                }),
                value: painter.layout_no_wrap(value.to_owned(), theme::font_mono(11.5), color),
                unit: unit.map(|u| {
                    painter.layout_no_wrap(u.to_owned(), egui::FontId::proportional(10.0), color)
                }),
                color,
            }
        };
        let cards = [
            make(None, &time_txt, None, theme::MUTED),
            make(None, &rate_txt, Some(rate_unit), theme::MUTED),
            make(Some("TX"), &tx_txt, Some(tx_unit), theme::PRIMARY_DARK),
            make(Some("RX"), &rx_txt, Some(rx_unit), theme::PRIMARY_DARK),
        ];
        self.stats_cache.key = Some(key);
        self.stats_cache.cards = Some(cards);
    }

    /// 右侧统计卡片：未连接 / RX / TX / 速率 / 时间（速率与时间只显示数值）
    fn header_stats(&mut self, ui: &mut egui::Ui) {
        self.refresh_stats_cache(ui);
        if let Some(cards) = self.stats_cache.cards.as_ref() {
            for card in cards {
                stat_card(ui, card);
            }
        }
        ui.add_space(2.0);
        self.connection_pill(ui);
    }

    /// 时间戳与自动滚动开关（开关与文字都使用统一行高，保证与左侧统计卡片中心线对齐）
    fn header_toggles(&mut self, ui: &mut egui::Ui, show_zoom: bool) {
        let mut auto_scroll = self.config.display.auto_scroll;
        if header_toggle(ui, &mut auto_scroll) {
            let mut d = self.config.display.clone();
            d.auto_scroll = auto_scroll;
            self.apply_patch(ConfigPatch {
                display: Some(d),
                ..Default::default()
            });
        }
        header_label(ui, "自动滚动");

        let mut show_ts = self.config.display.timestamp_format != TimestampFormat::None;
        if header_toggle(ui, &mut show_ts) {
            let mut d = self.config.display.clone();
            d.timestamp_format = if show_ts {
                TimestampFormat::DateTimeMs
            } else {
                TimestampFormat::None
            };
            self.apply_patch(ConfigPatch {
                display: Some(d),
                ..Default::default()
            });
        }
        header_label(ui, "时间戳");

        if show_zoom {
            ui.add_space(4.0);
            let size = self.config.display.log_font_size;
            // 当前布局为从右往左添加，按反序调用使视觉顺序为：A−  A+  100%
            header_label(ui, &format!("{:.0}%", size / 12.5 * 100.0));
            if ui
                .add(
                    egui::Button::new(RichText::new("A+").size(11.5).color(theme::MUTED))
                        .frame(false)
                        .min_size(egui::vec2(20.0, 22.0)),
                )
                .on_hover_text("放大打印内容字号（也可 Ctrl+滚轮缩放）")
                .clicked()
            {
                self.set_log_font_size(size + 0.5);
            }
            if ui
                .add(
                    egui::Button::new(RichText::new("A−").size(11.5).color(theme::MUTED))
                        .frame(false)
                        .min_size(egui::vec2(20.0, 22.0)),
                )
                .on_hover_text("缩小打印内容字号")
                .clicked()
            {
                self.set_log_font_size(size - 0.5);
            }
        }
    }

    /// 文本 / HEX 显示模式分段按钮（自绘，文字与左侧统计卡片使用同一行高与中心线）
    fn header_mode_seg(&mut self, ui: &mut egui::Ui) {
        let is_hex = self.config.display.mode == DisplayMode::Hex;
        let mut apply: Option<DisplayMode> = None;
        for (text, active, mode) in [
            ("HEX", is_hex, DisplayMode::Hex),
            ("文本", !is_hex, DisplayMode::Text),
        ] {
            let (cell, resp) =
                ui.allocate_exact_size(egui::vec2(38.0, HEADER_ROW_H), Sense::click());
            let btn =
                egui::Rect::from_center_size(cell.center(), egui::vec2(38.0, super::HEADER_BOX_H));
            let hovered = resp.hovered();
            let painter = ui.painter();
            if active {
                painter.rect_filled(btn, 6.0, Color32::WHITE);
                painter.rect_stroke(
                    btn,
                    6.0,
                    Stroke::new(1.0_f32, theme::LINE),
                    egui::StrokeKind::Inside,
                );
            } else if hovered {
                painter.rect_filled(btn, 6.0, theme::SURFACE_HIGH);
            }
            let color = if active {
                theme::PRIMARY_DARK
            } else if hovered {
                theme::TEXT
            } else {
                theme::MUTED
            };
            let galley = painter.layout_no_wrap(text.to_owned(), FontId::proportional(11.5), color);
            painter.galley(
                egui::pos2(
                    btn.center().x - galley.size().x / 2.0,
                    btn.center().y - galley.size().y / 2.0,
                ),
                galley,
                color,
            );
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() && !active {
                apply = Some(mode);
            }
        }
        if let Some(mode) = apply {
            let mut d = self.config.display.clone();
            d.mode = mode;
            self.apply_patch(ConfigPatch {
                display: Some(d),
                ..Default::default()
            });
        }
    }

    fn print_body(&mut self, ui: &mut egui::Ui) {
        let auto_scroll = self.config.display.auto_scroll;
        if self.frames.is_empty() {
            if !self.deferred_frames.is_empty() && !self.log_paused {
                self.merge_deferred();
            }
            ui.vertical_centered(|ui| {
                ui.add_space(26.0);
                ui.label(
                    RichText::new("暂无数据。在左侧打开串口后，接收与发送内容会实时显示在这里。")
                        .size(12.0)
                        .color(theme::OUTLINE),
                );
            });
            return;
        }
        let area_rect = ui.available_rect_before_wrap();
        self.zoom_log_if_needed(ui, area_rect);
        let font_size = self.config.display.log_font_size;
        ui.spacing_mut().item_spacing.y = 2.0;
        // 虚拟滚动必须使用与真实行完全一致的行高（字体行高 + 行间距），
        // 否则拖动分割线改变视口高度时会累积偏移，出现内容跳动、底部留白。
        let row_h = ui.fonts(|f| f.row_height(&theme::font_mono(font_size)));
        let paused = self.log_paused;
        let out = {
            let frames = &self.frames;
            egui::ScrollArea::both()
                .id_salt("log_scroll")
                .auto_shrink([false, false])
                .stick_to_bottom(auto_scroll && !paused)
                .show_rows(ui, row_h, frames.len(), |ui, range| {
                    for i in range {
                        print_row(ui, frames[i].as_ref(), font_size);
                    }
                })
        };
        if auto_scroll {
            let at_bottom =
                out.state.offset.y + out.inner_rect.height() >= out.content_size.y - 2.0;
            if at_bottom {
                if self.log_paused {
                    self.log_paused = false;
                    self.merge_deferred();
                }
            } else {
                self.log_paused = true;
            }
        } else if self.log_paused {
            self.log_paused = false;
            self.merge_deferred();
        }
        if self.log_paused {
            // 在日志区右上角浮出提示，不占用标题栏宽度
            let text = "已暂停刷新 · 滚到底部继续";
            let galley = ui.painter().layout_no_wrap(
                text.to_owned(),
                FontId::proportional(10.5),
                theme::WARN_FG,
            );
            let padding = egui::vec2(9.0, 4.0);
            let size = galley.size() + padding * 2.0;
            let pos = egui::pos2(
                (out.inner_rect.right() - size.x - 8.0).max(out.inner_rect.left() + 4.0),
                out.inner_rect.top() + 4.0,
            );
            let rect = egui::Rect::from_min_size(pos, size);
            let painter = ui.painter();
            painter.rect_filled(rect, 8.0, theme::WARN_BG);
            painter.rect_stroke(
                rect,
                8.0,
                Stroke::new(1.0_f32, theme::WARN_FG.gamma_multiply(0.4)),
                egui::StrokeKind::Inside,
            );
            painter.galley(pos + padding, galley, theme::WARN_FG);
        }
    }

    /// Ctrl + 滚轮缩放打印区字号（8 ~ 28，步进 0.5）
    fn zoom_log_if_needed(&mut self, ui: &egui::Ui, rect: egui::Rect) {
        if !ui.rect_contains_pointer(rect) {
            return;
        }
        let delta = ui.input(|i| {
            if i.modifiers.ctrl || i.modifiers.command {
                i.raw_scroll_delta.y
            } else {
                0.0
            }
        });
        if delta != 0.0 {
            let cur = self.config.display.log_font_size;
            let step = if delta > 0.0 { 0.5 } else { -0.5 };
            self.set_log_font_size(cur + step);
        }
    }

    pub(crate) fn set_log_font_size(&mut self, size: f32) {
        let size = ((size.clamp(8.0, 28.0)) * 2.0).round() / 2.0;
        if (size - self.config.display.log_font_size).abs() < 0.01 {
            return;
        }
        let mut d = self.config.display.clone();
        d.log_font_size = size;
        self.apply_patch(ConfigPatch {
            display: Some(d),
            ..Default::default()
        });
    }

    fn ana_header(&mut self, ui: &mut egui::Ui, compact: bool) {
        let w = ui.available_width();
        session_header_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !compact {
                ui.set_min_height(super::HEADER_ROW_H);
            }
            if w < 220.0 {
                // 窄宽度只保留「日志分析」标题，避免计数与方向按钮互相重叠
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("日志分析")
                            .size(if compact { 12.5 } else { 13.5 })
                            .strong(),
                    );
                });
                return;
            }
            let wide = !compact && w > 460.0;
            let btn_w = if compact { 20.0 } else { 24.0 };
            let btn_h = if compact { 18.0 } else { 20.0 };
            let font = if compact { 10.0 } else { 10.5 };
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("日志分析")
                        .size(if compact { 12.5 } else { 13.5 })
                        .strong(),
                );
                let n = self.ana_frames.len();
                let (bg, fg) = if n > 0 {
                    (theme::PRIMARY_SOFT, theme::PRIMARY_DARK)
                } else {
                    (theme::SURFACE_HIGH, theme::MUTED)
                };
                egui::Frame::new()
                    .fill(bg)
                    .corner_radius(6)
                    .inner_margin(Margin::symmetric(6, 1))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(n.to_string())
                                .size(11.0)
                                .strong()
                                .color(fg)
                                .monospace(),
                        );
                    });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = if compact { 2.0 } else { 3.0 };
                    // 右到左布局中按反序添加，视觉上从左到右为：上 / 下 / 左 / 右
                    for (label, dock, tip) in [
                        ("右", AnaDock::Right, "停靠到当前会话右侧"),
                        ("左", AnaDock::Left, "停靠到当前会话左侧"),
                        ("下", AnaDock::Bottom, "停靠到当前会话下方"),
                        ("上", AnaDock::Top, "停靠到当前会话上方"),
                    ] {
                        let active = self.ana_dock == dock;
                        let btn = egui::Button::new(
                            RichText::new(label).size(font).strong().color(if active {
                                theme::PRIMARY_DARK
                            } else {
                                theme::MUTED
                            }),
                        )
                        .fill(if active {
                            theme::PRIMARY_SOFT
                        } else {
                            Color32::TRANSPARENT
                        })
                        .stroke(if active {
                            Stroke::new(1.0_f32, theme::LINE)
                        } else {
                            Stroke::NONE
                        })
                        .corner_radius(6)
                        .min_size(egui::vec2(btn_w, btn_h));
                        if ui.add(btn).on_hover_text(tip).clicked() {
                            self.ana_dock = dock;
                        }
                    }
                    if wide {
                        ui.label(
                            RichText::new("按过滤器高亮汇总")
                                .size(10.5)
                                .color(theme::OUTLINE),
                        );
                    }
                });
            });
        });
        ui.add_space(HEADER_GAP);
    }

    fn ana_body(&mut self, ui: &mut egui::Ui) {
        let auto_scroll = self.config.display.auto_scroll;
        if self.ana_frames.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(16.0);
                ui.label(
                    RichText::new("暂无命中内容。在右侧「过滤器」里导入 filter.json 或添加规则后，匹配的行会带高亮汇总到这里。")
                        .size(12.0)
                        .color(theme::OUTLINE),
                );
            });
            return;
        }
        let area_rect = ui.available_rect_before_wrap();
        self.zoom_log_if_needed(ui, area_rect);
        let font_size = self.config.display.log_font_size;
        ui.spacing_mut().item_spacing.y = 2.0;
        let row_h = ui.fonts(|f| f.row_height(&theme::font_mono(font_size)));
        let frames = &self.ana_frames;
        egui::ScrollArea::both()
            .id_salt("ana_scroll")
            .auto_shrink([false, false])
            .stick_to_bottom(auto_scroll)
            .show_rows(ui, row_h, frames.len(), |ui, range| {
                for i in range {
                    ana_row(ui, frames[i].as_ref(), font_size);
                }
            });
    }
}

fn push_highlighted(job: &mut LayoutJob, text: &str, frame: &LogFrame, base: TextFormat) {
    if frame.highlights.is_empty() {
        job.append(text, 0.0, base);
        return;
    }
    let mut cursor = 0usize;
    for span in &frame.highlights {
        let start = span.start_byte.min(text.len()).max(cursor);
        let end = span.end_byte.min(text.len());
        if end <= start {
            continue;
        }
        if start > cursor && text.is_char_boundary(start) && text.is_char_boundary(cursor) {
            job.append(&text[cursor..start], 0.0, base.clone());
        }
        let mut fmt = base.clone();
        if let Some([r, g, b]) = span.color_rgb {
            fmt.color = Color32::from_rgb(r, g, b);
        }
        if let Some([r, g, b]) = span.background_rgb {
            fmt.background = Color32::from_rgb(r, g, b);
        }
        if text.is_char_boundary(start) && text.is_char_boundary(end) {
            job.append(&text[start..end], 0.0, fmt);
        }
        cursor = end;
    }
    if cursor < text.len() && text.is_char_boundary(cursor) {
        job.append(&text[cursor..], 0.0, base);
    }
}

fn base_fmt(color: Color32, font_size: f32) -> TextFormat {
    TextFormat {
        font_id: theme::font_mono(font_size),
        color,
        ..Default::default()
    }
}

/// 当前会话与日志分析共用的行布局构建：时间戳 + 高亮正文由各自追加
fn base_row_job(f: &LogFrame, timestamp_color: Color32, font_size: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    if !f.timestamp_text.is_empty() {
        let ts_fmt = TextFormat {
            font_id: theme::font_mono((font_size * 0.88).max(8.0)),
            color: timestamp_color,
            ..Default::default()
        };
        job.append(&f.timestamp_text, 0.0, ts_fmt);
        job.append("  ", 0.0, base_fmt(theme::TEXT, font_size));
    }
    job
}

/// 右键菜单：复制整行 / 仅复制正文；拖选文本后 Ctrl+C 复制选中内容
fn attach_copy_menu(resp: egui::Response, f: &LogFrame) {
    let full = row_plain_text(f);
    let body = f.text.clone();
    resp.context_menu(|ui| {
        ui.set_min_width(168.0);
        if ui.button("复制整行").clicked() {
            ui.ctx().copy_text(full.clone());
            ui.close_menu();
        }
        if ui.button("仅复制正文").clicked() {
            ui.ctx().copy_text(body.clone());
            ui.close_menu();
        }
        ui.separator();
        ui.label(
            RichText::new("拖选文本后按 Ctrl+C 可复制选中部分")
                .size(10.5)
                .color(theme::MUTED),
        );
    });
}

fn row_plain_text(f: &LogFrame) -> String {
    let mut out = String::new();
    if !f.timestamp_text.is_empty() {
        out.push_str(&f.timestamp_text);
        out.push_str("  ");
    }
    match f.direction {
        Direction::Rx => out.push_str(" RX "),
        Direction::Tx => out.push_str(" TX "),
        Direction::System => out.push_str(" SYS "),
    }
    out.push(' ');
    out.push_str(&f.text);
    out
}

fn print_row(ui: &mut egui::Ui, f: &LogFrame, font_size: f32) {
    let mut job = base_row_job(f, theme::OUTLINE, font_size);
    let badge_font = FontId::proportional((font_size * 0.8).max(8.0));
    match f.direction {
        Direction::Rx => {
            let fmt = TextFormat {
                font_id: badge_font,
                color: Color32::from_rgb(0x0B, 0x5C, 0xB0),
                background: theme::PRIMARY_SOFT,
                ..Default::default()
            };
            job.append(" RX ", 0.0, fmt);
            job.append(" ", 0.0, base_fmt(theme::TEXT, font_size));
            push_highlighted(&mut job, &f.text, f, base_fmt(theme::TEXT, font_size));
        }
        Direction::Tx => {
            let fmt = TextFormat {
                font_id: badge_font,
                color: Color32::from_rgb(0x08, 0x7C, 0x78),
                background: theme::TEAL_SOFT,
                ..Default::default()
            };
            job.append(" TX ", 0.0, fmt);
            job.append(" ", 0.0, base_fmt(theme::TEXT, font_size));
            push_highlighted(&mut job, &f.text, f, base_fmt(theme::TEAL_TEXT, font_size));
        }
        Direction::System => {
            let fmt = TextFormat {
                font_id: badge_font,
                color: theme::MUTED,
                background: theme::SURFACE_HIGH,
                ..Default::default()
            };
            job.append(" SYS ", 0.0, fmt);
            job.append(" ", 0.0, base_fmt(theme::MUTED, font_size));
            job.append(&f.text, 0.0, base_fmt(theme::MUTED, font_size));
        }
    }
    let resp = ui.add(
        egui::Label::new(job)
            .selectable(true)
            .sense(Sense::click_and_drag()),
    );
    attach_copy_menu(resp, f);
}

fn ana_row(ui: &mut egui::Ui, f: &LogFrame, font_size: f32) {
    let mut job = base_row_job(f, Color32::from_rgb(0xC2, 0x41, 0x0C), font_size);
    push_highlighted(&mut job, &f.text, f, base_fmt(theme::TEXT, font_size));
    let resp = ui.add(
        egui::Label::new(job)
            .selectable(true)
            .sense(Sense::click_and_drag()),
    );
    attach_copy_menu(resp, f);
}

/// 标题栏小标签：满行高单元格内垂直居中
fn header_label(ui: &mut egui::Ui, text: &str) {
    let g = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(11.5), theme::MUTED);
    let (cell, _) =
        ui.allocate_exact_size(egui::vec2(g.size().x + 1.0, HEADER_ROW_H), Sense::hover());
    ui.painter().galley(
        egui::pos2(cell.left(), cell.center().y - g.size().y / 2.0),
        g,
        theme::MUTED,
    );
}

/// 标题栏开关：点击区域与行同高，32×18 轨道在单元格中心
fn header_toggle(ui: &mut egui::Ui, on: &mut bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(32.0, HEADER_ROW_H), Sense::click());
    if response.clicked() {
        *on = !*on;
    }
    let track = egui::Rect::from_center_size(rect.center(), egui::vec2(32.0, 18.0));
    let painter = ui.painter();
    let bg = if *on {
        theme::PRIMARY
    } else {
        Color32::from_rgb(0xC7, 0xD7, 0xE8)
    };
    painter.rect_filled(track, 9.0, bg);
    let r = 7.0;
    let cx = if *on {
        track.right() - r - 2.0
    } else {
        track.left() + r + 2.0
    };
    painter.circle_filled(egui::pos2(cx, track.center().y), r, Color32::WHITE);
    response.clicked()
}
