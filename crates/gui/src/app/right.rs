//! 右栏：发送接收（发送输入 + 固定指令 / 自动发送 / 过滤器 三个独立圆角区块）

use std::time::Instant;

use egui::{Align, Color32, CursorIcon, Layout, Margin, RichText, Sense, Shape, Stroke};
use getlog_core::autosend::AutoSendItem;
use getlog_core::config::ConfigPatch;

use super::{FilterDraft, FilterEdit, GetLogApp, RIGHT_DEFAULT_WIDTH, RIGHT_MIN_WIDTH};
use crate::theme;

const HEADER_H: f32 = 28.0;
const CARD_GAP: f32 = 6.0;
const CARD_PAD: f32 = 16.0;

fn section_frame() -> egui::Frame {
    theme::section_frame()
}

impl GetLogApp {
    pub fn ui_right(&mut self, ctx: &egui::Context) {
        // 收起后完全隐藏（展开请用顶部「收发」按钮）
        if self.right_collapsed {
            return;
        }
        let screen_w = ctx.screen_rect().width();
        self.right_width = self.right_width.clamp(RIGHT_MIN_WIDTH, self.max_right_width(screen_w));
        let panel = egui::SidePanel::right("right_panel")
            .resizable(false)
            .exact_width(self.right_width)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.inner_margin(Margin {
                left: 0,
                right: 10,
                top: 0,
                bottom: 10,
            }));
        panel.show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::CARD)
                .corner_radius(egui::CornerRadius { nw: 0, ne: 0, sw: 0, se: 15 })
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_min_height(ui.available_height());
                    // 标题
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("发送接收").size(13.5).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let btn = egui::Button::new("›").frame(false).min_size(egui::vec2(24.0, 22.0));
                            if ui.add(btn).on_hover_text("收起发送接收").clicked() {
                                self.right_collapsed = true;
                            }
                        });
                    });
                    ui.add_space(6.0);

                    // 发送输入框
                    let full_w = ui.available_width();
                    let send_w = 62.0;
                    let hint = if self.config.send.format == getlog_core::models::SendFormat::Hex {
                        "输入 HEX，例如 01 03 00 00 00 02"
                    } else {
                        "输入要发送的内容，回车发送"
                    };
                    ui.horizontal(|ui| {
                        let resp = ui.add_sized(
                            [full_w - send_w - 6.0, 31.0],
                            egui::TextEdit::singleline(&mut self.send_text)
                                .hint_text(hint)
                                .font(theme::font_mono(12.5))
                                .margin(Margin::symmetric(8, 6)),
                        );
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            self.send_input();
                            resp.request_focus();
                        }
                        let btn = egui::Button::new(RichText::new("发送").size(13.0).strong().color(Color32::WHITE))
                            .fill(theme::PRIMARY)
                            .min_size(egui::vec2(send_w, 31.0));
                        if ui.add(btn).clicked() {
                            self.send_input();
                        }
                    });
                    ui.add_space(8.0);

                    // 三个独立圆角框的高度分配（折叠后同样是一个圆角矩形）
                    let rem = (ui.available_height() - 12.0).max(180.0);
                    let open_w = [
                        if self.acc_preset { 1.35_f32 } else { 0.0 },
                        if self.acc_auto { 2.0 } else { 0.0 },
                        if self.acc_filter { 2.0 } else { 0.0 },
                    ];
                    let total_w: f32 = open_w.iter().sum();
                    let min_card = CARD_PAD + (HEADER_H - 4.0) + 20.0 + 30.0;
                    let extra = (rem - CARD_GAP * 2.0 - min_card * 3.0).max(0.0);
                    let mut hs = [min_card; 3];
                    if total_w > 0.0 {
                        for i in 0..3 {
                            if open_w[i] > 0.0 {
                                hs[i] = min_card + extra * open_w[i] / total_w;
                            }
                        }
                    }
                    let body_extra = |h: f32| (h - CARD_PAD - (HEADER_H - 4.0) - 12.0).max(20.0);

                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), hs[0]),
                        Layout::top_down(Align::Min),
                        |ui| {
                            section_frame().show(ui, |ui| {
                                self.acc_header(ui, 0, "固定指令", self.preset_draft.len().to_string(), "");
                                if self.acc_preset {
                                    let bh = body_extra(hs[0]);
                                    self.preset_body(ui, bh);
                                }
                            });
                        },
                    );
                    ui.add_space(CARD_GAP);
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), hs[1]),
                        Layout::top_down(Align::Min),
                        |ui| {
                            section_frame().show(ui, |ui| {
                                self.acc_header(ui, 1, "自动发送", format!("{} 条", self.auto_draft.len()), "");
                                if self.acc_auto {
                                    let bh = body_extra(hs[1]);
                                    self.auto_body(ui, bh);
                                }
                            });
                        },
                    );
                    ui.add_space(CARD_GAP);
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), hs[2]),
                        Layout::top_down(Align::Min),
                        |ui| {
                            section_frame().show(ui, |ui| {
                                self.acc_header(ui, 2, "过滤器", self.filter_draft.len().to_string(), "");
                                if self.acc_filter {
                                    let bh = body_extra(hs[2]);
                                    self.filter_body(ui, bh);
                                }
                            });
                        },
                    );
                });

            // 左侧细分隔线：不显示任何按钮，鼠标移到线上即可拖动调整宽度，双击复位
            let rect = ui.max_rect();
            let handle = egui::Rect::from_min_max(
                egui::pos2(rect.left(), rect.top()),
                egui::pos2(rect.left() + 6.0, rect.bottom()),
            );
            let resp = ui
                .interact(handle, ui.id().with("right_resize"), Sense::click_and_drag())
                .on_hover_cursor(CursorIcon::ResizeHorizontal);
            if resp.dragged() {
                let max_w = self.max_right_width(screen_w);
                self.right_width = (self.right_width - resp.drag_delta().x).clamp(RIGHT_MIN_WIDTH, max_w);
            }
            if resp.double_clicked() {
                self.right_width = RIGHT_DEFAULT_WIDTH;
            }
            let active = resp.hovered() || resp.dragged();
            let x = rect.left() + 0.5;
            ui.painter().line_segment(
                [egui::pos2(x, rect.top() + 8.0), egui::pos2(x, rect.bottom() - 8.0)],
                Stroke::new(1.0_f32, if active { theme::PRIMARY } else { theme::LINE }),
            );
            resp.on_hover_text("拖动调整「发送接收」栏宽度，双击恢复默认").clicked();
        });
    }

    fn acc_header(&mut self, ui: &mut egui::Ui, idx: usize, title: &str, badge: String, sub: &str) {
        let open = match idx {
            0 => self.acc_preset,
            1 => self.acc_auto,
            _ => self.acc_filter,
        };
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, HEADER_H - 4.0), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        let painter = ui.painter();
        let center_y = rect.center().y;
        // 折叠箭头（三角）
        let cx = rect.left() + 7.0;
        let tri = if open {
            vec![
                egui::pos2(cx - 4.0, center_y - 2.0),
                egui::pos2(cx + 4.0, center_y - 2.0),
                egui::pos2(cx, center_y + 3.0),
            ]
        } else {
            vec![
                egui::pos2(cx - 2.0, center_y - 4.0),
                egui::pos2(cx - 2.0, center_y + 4.0),
                egui::pos2(cx + 3.0, center_y),
            ]
        };
        painter.add(Shape::convex_polygon(tri, theme::MUTED, Stroke::NONE));
        // 标题
        let title_pos = egui::pos2(rect.left() + 18.0, center_y);
        let title_galley = ui.painter().layout_no_wrap(title.to_string(), egui::FontId::proportional(12.5), theme::TEXT);
        let title_w = title_galley.size().x;
        ui.painter().galley(egui::pos2(title_pos.x, center_y - title_galley.size().y / 2.0), title_galley, theme::TEXT);
        // 徽标
        let badge_galley = ui.painter().layout_no_wrap(badge.clone(), theme::font_mono(10.5), theme::MUTED);
        let bw = badge_galley.size().x + 10.0;
        let bx = rect.left() + 18.0 + title_w + 7.0;
        let brect = egui::Rect::from_min_size(egui::pos2(bx, center_y - 9.0), egui::vec2(bw, 18.0));
        ui.painter().rect_filled(brect, 6.0, theme::SURFACE_HIGH);
        ui.painter().galley(egui::pos2(bx + 5.0, center_y - badge_galley.size().y / 2.0), badge_galley, theme::MUTED);
        // 右侧说明
        let sub_galley = ui.painter().layout_no_wrap(sub.to_string(), egui::FontId::proportional(10.5), theme::OUTLINE);
        let sw = sub_galley.size().x;
        if bx + bw + 10.0 + sw < rect.right() {
            ui.painter().galley(
                egui::pos2(rect.right() - sw - 2.0, center_y - sub_galley.size().y / 2.0),
                sub_galley,
                theme::OUTLINE,
            );
        }
        if resp.clicked() {
            match idx {
                0 => self.acc_preset = !self.acc_preset,
                1 => self.acc_auto = !self.acc_auto,
                _ => self.acc_filter = !self.acc_filter,
            }
        }
    }

    // ---------- 固定指令 ----------
    fn preset_body(&mut self, ui: &mut egui::Ui, height: f32) {
        let footer_h = 30.0;
        let list_h = (height - footer_h).max(20.0);
        let mut send_id: Option<String> = None;
        let mut del_id: Option<String> = None;
        let mut edited = false;

        egui::ScrollArea::vertical()
            .id_salt("preset_scroll")
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.preset_draft.is_empty() {
                    ui.add_space(14.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("暂无固定指令。点击下方「添加」创建常用命令。").size(12.0).color(theme::OUTLINE));
                    });
                }
                let mut to_delete: Option<usize> = None;
                for (i, p) in self.preset_draft.iter_mut().enumerate() {
                    theme::item_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let name_w = (ui.available_width() - 96.0).max(60.0);
                            if ui
                                .add_sized(
                                    [name_w, 24.0],
                                    egui::TextEdit::singleline(&mut p.title)
                                        .font(egui::FontId::proportional(12.5))
                                        .margin(Margin::symmetric(5, 4)),
                                )
                                .changed()
                            {
                                edited = true;
                            }
                            let fmt_tag = if p.format == getlog_core::models::SendFormat::Hex { "HEX" } else { "文本" };
                            ui.add(egui::Label::new(RichText::new(fmt_tag).size(10.0).color(theme::MUTED)));
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("发送").size(11.5).strong().color(theme::PRIMARY_DARK))
                                        .fill(theme::PRIMARY_SOFT)
                                        .corner_radius(6)
                                        .min_size(egui::vec2(38.0, 22.0)),
                                )
                                .clicked()
                            {
                                send_id = Some(p.id.clone());
                            }
                            if ui
                                .add(egui::Button::new(RichText::new("×").size(13.0)).frame(false).min_size(egui::vec2(18.0, 22.0)))
                                .on_hover_text("删除")
                                .clicked()
                            {
                                to_delete = Some(i);
                            }
                        });
                        if ui
                            .add_sized(
                                [ui.available_width(), 24.0],
                                egui::TextEdit::singleline(&mut p.content)
                                    .font(theme::font_mono(12.0))
                                    .margin(Margin::symmetric(5, 4)),
                            )
                            .changed()
                        {
                            edited = true;
                        }
                    });
                    ui.add_space(2.0);
                }
                if let Some(i) = to_delete {
                    let id = self.preset_draft.get(i).map(|p| p.id.clone());
                    self.preset_draft.remove(i);
                    self.preset_dirty_at = Some(Instant::now());
                    self.save_preset_draft(false);
                    del_id = id;
                }
            });
        let _ = del_id;

        ui.horizontal(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(7.0, 4.0);
            if ui.add(egui::Button::new(RichText::new("添加").size(12.0)).min_size(egui::vec2(0.0, 24.0))).clicked() {
                self.preset_add = super::PresetAddDraft::default();
                self.show_preset_add = true;
            }
            if ui.add(egui::Button::new(RichText::new("导入").size(12.0)).min_size(egui::vec2(0.0, 24.0)))
                .on_hover_text("导入 preset.json 固定指令")
                .clicked()
            {
                self.import_preset_file();
            }
            if ui.add(egui::Button::new(RichText::new("导出").size(12.0)).min_size(egui::vec2(0.0, 24.0)))
                .on_hover_text("导出 preset.json 固定指令")
                .clicked()
            {
                self.export_preset_file();
            }
        });

        if let Some(id) = send_id {
            match self.engine.send_preset(&id) {
                Ok(_) => {}
                Err(e) => self.toast(format!("发送失败：{}", e)),
            }
        }
        if edited {
            self.preset_dirty_at = Some(Instant::now());
        }
    }

    // ---------- 自动发送 ----------
    fn auto_body(&mut self, ui: &mut egui::Ui, height: f32) {
        let footer_h = 30.0;
        let list_h = (height - footer_h).max(20.0);
        let mut send_id: Option<String> = None;
        let mut edited = false;
        let mut delete_idx: Option<usize> = None;
        let status_items: Vec<(String, u32, bool)> = self
            .auto_status
            .items
            .iter()
            .map(|x| (x.item.id.clone(), x.sent, x.done))
            .collect();
        let running = self.auto_status.running;

        egui::ScrollArea::vertical()
            .id_salt("auto_scroll")
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.auto_draft.is_empty() {
                    ui.add_space(14.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("暂无自动发送条目。点「导入」选择 send_list.json，或点「添加」新建。").size(12.0).color(theme::OUTLINE));
                    });
                }
                for (i, it) in self.auto_draft.iter_mut().enumerate() {
                    theme::item_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut it.enabled, "").changed() {
                                edited = true;
                            }
                            let name_w = (ui.available_width() - 74.0).max(60.0);
                            if ui
                                .add_sized(
                                    [name_w, 24.0],
                                    egui::TextEdit::singleline(&mut it.name)
                                        .font(egui::FontId::proportional(12.5))
                                        .margin(Margin::symmetric(5, 4)),
                                )
                                .changed()
                            {
                                edited = true;
                            }
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("发送").size(11.5).strong().color(theme::PRIMARY_DARK))
                                        .fill(theme::PRIMARY_SOFT)
                                        .corner_radius(6)
                                        .min_size(egui::vec2(38.0, 22.0)),
                                )
                                .clicked()
                            {
                                send_id = Some(it.id.clone());
                            }
                            if ui
                                .add(egui::Button::new(RichText::new("×").size(13.0)).frame(false).min_size(egui::vec2(18.0, 22.0)))
                                .on_hover_text("删除")
                                .clicked()
                            {
                                delete_idx = Some(i);
                            }
                        });
                        if ui
                            .add_sized(
                                [ui.available_width(), 24.0],
                                egui::TextEdit::singleline(&mut it.content)
                                    .font(theme::font_mono(12.0))
                                    .margin(Margin::symmetric(5, 4)),
                            )
                            .changed()
                        {
                            edited = true;
                        }
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("间隔").size(11.0).color(theme::MUTED));
                            if ui
                                .add(
                                    egui::DragValue::new(&mut it.interval_ms)
                                        .range(10..=600_000)
                                        .speed(10.0)
                                        .suffix(" ms"),
                                )
                                .changed()
                            {
                                edited = true;
                            }
                            ui.label(RichText::new("次数").size(11.0).color(theme::MUTED));
                            if ui
                                .add(egui::DragValue::new(&mut it.repeat).range(0..=999_999).speed(1.0))
                                .on_hover_text("0 表示不限次数")
                                .changed()
                            {
                                edited = true;
                            }
                            let st = status_items.iter().find(|(id, _, _)| id == &it.id);
                            let (txt, color) = match st {
                                Some((_, sent, done)) => {
                                    if !it.enabled {
                                        ("已停用".to_string(), theme::MUTED)
                                    } else if *done {
                                        (format!("已完成 {} 次", sent), theme::MUTED)
                                    } else if running {
                                        (format!("运行中 · 已发 {}", sent), theme::TEAL_TEXT)
                                    } else if *sent > 0 {
                                        (format!("已发 {} 次", sent), theme::MUTED)
                                    } else {
                                        ("待机".to_string(), theme::MUTED)
                                    }
                                }
                                None => ("待机".to_string(), theme::MUTED),
                            };
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(txt).size(10.5).color(color).strong());
                            });
                        });
                    });
                    ui.add_space(2.0);
                }
            });

        if edited {
            self.auto_dirty_at = Some(Instant::now());
        }
        if let Some(i) = delete_idx {
            if i < self.auto_draft.len() {
                self.auto_draft.remove(i);
            }
            self.auto_dirty_at = Some(Instant::now());
            self.save_auto_draft();
        }
        if let Some(id) = send_id {
            if let Err(e) = self.engine.send_auto_item(&id) {
                self.toast(format!("发送失败：{}", e));
            }
        }

        // 底部按钮行：添加 / 导入 / 导出 + 开始或停止 + 清空
        ui.horizontal(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(7.0, 4.0);
            if ui.add(egui::Button::new(RichText::new("添加").size(12.0)).min_size(egui::vec2(0.0, 24.0))).clicked() {
                self.auto_add = super::AutoAddDraft::default();
                self.show_auto_add = true;
            }
            if ui.add(egui::Button::new(RichText::new("导入").size(12.0)).min_size(egui::vec2(0.0, 24.0)))
                .on_hover_text("导入 send_list.json")
                .clicked()
            {
                self.import_send_list();
            }
            if ui.add(egui::Button::new(RichText::new("导出").size(12.0)).min_size(egui::vec2(0.0, 24.0)))
                .on_hover_text("导出 send_list.json")
                .clicked()
            {
                self.export_send_list();
            }
            let running = self.auto_status.running;
            let toggle_txt = if running { "停止" } else { "开始" };
            let btn = if running {
                egui::Button::new(RichText::new(toggle_txt).size(12.0).color(theme::ERROR_FG)).fill(theme::ERROR_BG)
            } else {
                egui::Button::new(RichText::new(toggle_txt).size(12.0).strong().color(Color32::WHITE)).fill(theme::PRIMARY)
            };
            if ui.add(btn.min_size(egui::vec2(0.0, 24.0)))
                .on_hover_text(if running { "停止自动发送" } else { "开始自动发送" })
                .clicked()
            {
                if running {
                    self.auto_status = self.engine.stop_auto_send();
                    self.toast("已停止自动发送");
                } else {
                    match self.engine.start_auto_send() {
                        Ok(st) => {
                            self.auto_status = st;
                            self.toast("开始自动发送");
                        }
                        Err(e) => self.toast(format!("无法开始：{}", e)),
                    }
                }
            }
            if ui.add(egui::Button::new(RichText::new("清空").size(12.0)).min_size(egui::vec2(0.0, 24.0))).clicked() {
                self.auto_draft.clear();
                self.auto_dirty_at = Some(Instant::now());
                self.save_auto_draft();
                self.toast("已清空自动发送列表");
            }
        });
    }

    // ---------- 过滤器：每条仅占一行，整体用圆角矩形框分隔，关键词按字色 / 填充色展示 ----------
    fn filter_body(&mut self, ui: &mut egui::Ui, height: f32) {
        let footer_h = 30.0;
        let list_h = (height - footer_h).max(20.0);
        let mut edited = false;
        let mut delete_idx: Option<usize> = None;
        let mut open_style: Option<usize> = None;
        {
            egui::ScrollArea::vertical()
                .id_salt("filter_scroll")
                .max_height(list_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if self.filter_draft.is_empty() {
                        ui.add_space(14.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new("暂无过滤条件。点下方「添加」新建关键词，或「导入」filter.json。").size(12.0).color(theme::OUTLINE));
                        });
                    }
                    for (i, r) in self.filter_draft.iter_mut().enumerate() {
                        // 每条关键词单独一个圆角矩形框，便于与其他关键词区分
                        egui::Frame::new()
                            .fill(Color32::from_rgba_premultiplied(0xFF, 0xFF, 0xFF, 0xC8))
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgba_premultiplied(0xB7, 0xCC, 0xE4, 0xE0)))
                            .corner_radius(9)
                            .inner_margin(Margin::symmetric(6, 4))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    if ui.checkbox(&mut r.enabled, "").changed() {
                                        edited = true;
                                    }
                                    let name_w = 78.0_f32.min((ui.available_width() - 130.0).max(46.0));
                                    if ui
                                        .add_sized(
                                            [name_w, 24.0],
                                            egui::TextEdit::singleline(&mut r.name)
                                                .hint_text("名称")
                                                .font(egui::FontId::proportional(12.0))
                                                .margin(Margin::symmetric(5, 4)),
                                        )
                                        .changed()
                                    {
                                        edited = true;
                                    }
                                    // 关键词色块：直接按设置的字色与填充色展示，点击可编辑
                                    let kw = if r.keyword.is_empty() { "关键词" } else { &r.keyword };
                                    let fg = theme::parse_hex_color(&r.color).unwrap_or(theme::TEXT);
                                    let bg = theme::parse_hex_color(&r.background).unwrap_or(theme::SURFACE_HIGH);
                                    let galley = ui.painter().layout_no_wrap(kw.to_string(), theme::font_mono(11.5), fg);
                                    let max_kw_w = (ui.available_width() - 24.0).max(40.0);
                                    let kw_w = (galley.size().x + 14.0).clamp(48.0, max_kw_w);
                                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(kw_w, 24.0), Sense::click());
                                    let p = ui.painter().with_clip_rect(rect);
                                    p.rect_filled(rect, 6.0, bg);
                                    p.galley(
                                        egui::pos2(rect.left() + 7.0, rect.center().y - galley.size().y / 2.0),
                                        galley,
                                        fg,
                                    );
                                    let resp = resp
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .on_hover_text("点击编辑关键词、字色、填充色与匹配方式");
                                    if resp.clicked() || resp.secondary_clicked() {
                                        open_style = Some(i);
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui
                                            .add(egui::Button::new(RichText::new("×").size(13.0)).frame(false).min_size(egui::vec2(18.0, 22.0)))
                                            .on_hover_text("删除")
                                            .clicked()
                                        {
                                            delete_idx = Some(i);
                                        }
                                    });
                                });
                            });
                        ui.add_space(5.0);
                    }
                });
        }
        if let Some(i) = open_style {
            if let Some(r) = self.filter_draft.get(i) {
                self.filter_edit = Some(FilterEdit {
                    index: Some(i),
                    draft: FilterDraft::from_rule(r),
                    custom: None,
                });
            }
        }
        if let Some(i) = delete_idx {
            if i < self.filter_draft.len() {
                self.filter_draft.remove(i);
            }
            self.filter_dirty_at = None;
            self.save_filter_draft();
            self.toast("已删除规则");
        }
        if edited {
            self.filter_dirty_at = Some(Instant::now());
        }

        ui.horizontal(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(7.0, 4.0);
            if ui.add(egui::Button::new(RichText::new("添加").size(12.0)).min_size(egui::vec2(0.0, 24.0))).clicked() {
                self.filter_edit = Some(FilterEdit {
                    index: None,
                    draft: FilterDraft::default(),
                    custom: None,
                });
            }
            if ui.add(egui::Button::new(RichText::new("导入").size(12.0)).min_size(egui::vec2(0.0, 24.0)))
                .on_hover_text("导入 filter.json")
                .clicked()
            {
                self.import_filter_file();
            }
            if ui.add(egui::Button::new(RichText::new("导出").size(12.0)).min_size(egui::vec2(0.0, 24.0)))
                .on_hover_text("导出 filter.json")
                .clicked()
            {
                self.export_filter_file();
            }
        });
    }

    pub fn import_filter_file(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("过滤文件", &["json"]).pick_file() else {
            return;
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => match getlog_core::rulefile::parse_filter_file(&text) {
                Ok(rules) => {
                    let count = rules.len();
                    if self.apply_patch(ConfigPatch { highlights: Some(rules), ..Default::default() }) {
                        self.toast(format!("已导入 {} 条过滤条件", count));
                    }
                }
                Err(e) => self.toast(format!("导入失败：{}", e)),
            },
            Err(e) => self.toast(format!("读取文件失败：{}", e)),
        }
    }

    pub fn export_filter_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("filter.json")
            .add_filter("过滤文件", &["json"])
            .save_file()
        else {
            return;
        };
        let text = getlog_core::rulefile::render_filter_file(&self.filter_draft);
        match std::fs::write(&path, text) {
            Ok(_) => self.toast(format!("已导出：{}", path.display())),
            Err(e) => self.toast(format!("导出失败：{}", e)),
        }
    }

    pub fn import_send_list(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("发送列表", &["json"]).pick_file() else {
            return;
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => match self.engine.import_auto_send(&text) {
                Ok((count, st)) => {
                    self.auto_status = st;
                    self.auto_draft = self
                        .auto_status
                        .items
                        .iter()
                        .map(|x| super::escaped_auto_item(&x.item))
                        .collect();
                    self.config.auto_send.items =
                        self.auto_status.items.iter().map(|x| x.item.clone()).collect();
                    self.auto_dirty_at = None;
                    self.toast(format!("已导入 {} 条自动发送指令", count));
                }
                Err(e) => self.toast(format!("导入失败：{}", e)),
            },
            Err(e) => self.toast(format!("读取文件失败：{}", e)),
        }
    }

    pub fn export_send_list(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("send_list.json")
            .add_filter("发送列表", &["json"])
            .save_file()
        else {
            return;
        };
        let text = self.engine.export_auto_send();
        match std::fs::write(&path, text) {
            Ok(_) => self.toast(format!("已导出：{}", path.display())),
            Err(e) => self.toast(format!("导出失败：{}", e)),
        }
    }

    pub fn import_preset_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("固定指令", &["json"])
            .pick_file()
        else {
            return;
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let parsed = match serde_json::from_str::<Vec<getlog_core::preset::PresetCommand>>(&text) {
                    Ok(list) => Ok(list),
                    Err(_) => match serde_json::from_str::<serde_json::Value>(&text) {
                        Ok(v) => match v.get("presets") {
                            Some(arr) => serde_json::from_value::<Vec<getlog_core::preset::PresetCommand>>(arr.clone())
                                .map_err(|e| e.to_string()),
                            None => Err("JSON 中缺少 presets 数组".to_string()),
                        },
                        Err(e) => Err(e.to_string()),
                    },
                };
                match parsed {
                    Ok(list) => {
                        let count = list.len();
                        self.preset_draft = list
                            .into_iter()
                            .map(|mut p| {
                                if p.id.is_empty() {
                                    p.id = getlog_core::preset::new_id();
                                }
                                super::escaped_preset(&p)
                            })
                            .collect();
                        self.save_preset_draft(false);
                        self.toast(format!("已导入 {} 条固定指令", count));
                    }
                    Err(e) => self.toast(format!("固定指令格式无效：{}", e)),
                }
            }
            Err(e) => self.toast(format!("读取文件失败：{}", e)),
        }
    }

    pub fn export_preset_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("preset.json")
            .add_filter("固定指令", &["json"])
            .save_file()
        else {
            return;
        };
        let list: Vec<_> = self
            .preset_draft
            .iter()
            .map(|p| {
                let mut raw = p.clone();
                raw.content = super::unesc_ctrl(&p.content);
                raw
            })
            .collect();
        match serde_json::to_string_pretty(&list) {
            Ok(text) => match std::fs::write(&path, text) {
                Ok(_) => self.toast(format!("已导出：{}", path.display())),
                Err(e) => self.toast(format!("导出失败：{}", e)),
            },
            Err(e) => self.toast(format!("序列化失败：{}", e)),
        }
    }
}

/// 让编译器知道 AutoSendItem 在本模块导入（避免未使用警告时可直接移除）
#[allow(dead_code)]
fn _auto_item_type_hint(_: &AutoSendItem) {}
