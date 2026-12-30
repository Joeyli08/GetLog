//! 右栏：发送接收（发送输入 + 固定指令 / 自动发送 / 过滤器 三个独立圆角区块）

use std::collections::HashMap;
use std::time::Instant;

use egui::{Align, Color32, CursorIcon, Layout, Margin, RichText, Sense, Shape, Stroke};
use getlog_core::autosend::AutoSendItem;

use super::{
    FilterDraft, FilterEdit, GetLogApp, PANEL_GAP, RIGHT_DEFAULT_WIDTH, RIGHT_MIN_WIDTH, WINDOW_PAD,
};
use crate::theme;

const HEADER_H: f32 = 28.0;
const CARD_GAP: f32 = 6.0;
const CARD_PAD: f32 = 16.0;
/// 列表条目超过该数量时改用虚拟滚动，避免全部条目每帧绘制
const VIRTUAL_LIST_THRESHOLD: usize = 60;
const PRESET_ROW_H: f32 = 88.0;
const AUTO_ROW_H: f32 = 94.0;
const FILTER_ROW_H: f32 = 40.0;

fn section_frame() -> egui::Frame {
    theme::section_frame()
}

/// 底部按钮行高度：按实际文字宽度模拟换行，避免硬编码估算失配
fn footer_height(ui: &egui::Ui, labels: &[&str]) -> f32 {
    let avail = ui.available_width();
    let font = egui::FontId::proportional(12.0);
    let mut lines = 1usize;
    let mut x = 0.0f32;
    for label in labels {
        let galley = ui
            .painter()
            .layout_no_wrap((*label).to_owned(), font.clone(), theme::TEXT);
        let w = galley.size().x + 14.0; // 按钮左右内边距 7×2
        if x > 0.0 && x + 8.0 + w > avail {
            lines += 1;
            x = w;
        } else {
            if x > 0.0 {
                x += 8.0;
            }
            x += w;
        }
    }
    30.0 + (lines.saturating_sub(1)) as f32 * 28.0
}

/// 单行列表条目的操作结果
#[derive(Default)]
struct RowAction {
    edited: bool,
    send: bool,
    delete: bool,
    open: bool,
    shortcut_focused: bool,
}

impl GetLogApp {
    pub fn ui_right(&mut self, ctx: &egui::Context) {
        // 用户收起或窗口过窄自动让位时完全隐藏
        if self.right_collapsed || !self.show_right_panel {
            return;
        }
        let screen_w = ctx.screen_rect().width();
        self.right_width = self
            .right_width
            .clamp(RIGHT_MIN_WIDTH, self.max_right_width(screen_w));
        let panel = egui::SidePanel::right("right_panel")
            .resizable(false)
            .exact_width(self.right_width)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.inner_margin(Margin {
                left: 0,
                right: WINDOW_PAD as i8,
                top: 0,
                bottom: WINDOW_PAD as i8,
            }));
        panel.show(ctx, |ui| {
            let card_w = (ui.available_width() - PANEL_GAP).max(0.0);
            let card_h = ui.available_height();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(PANEL_GAP);
                ui.allocate_ui_with_layout(
                    egui::vec2(card_w, card_h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        theme::panel_frame()
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_min_height(ui.available_height());
                                // 标题
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("发送接收").size(13.5).strong());
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let btn = egui::Button::new("›")
                                            .frame(false)
                                            .min_size(egui::vec2(24.0, 22.0));
                                        if ui.add(btn).on_hover_text("收起发送接收").clicked()
                                        {
                                            self.right_collapsed = true;
                                        }
                                    });
                                });
                                ui.add_space(6.0);

                                // 发送输入框 + 发送历史下拉（最近 20 条，支持 ↑/↓ 浏览）
                                let full_w = ui.available_width();
                                let send_w = 62.0;
                                let history_w = 22.0;
                                let input_w = (full_w - send_w - 6.0 - history_w - 4.0).max(80.0);
                                let hint = if self.config.send.format
                                    == getlog_core::models::SendFormat::Hex
                                {
                                    "输入 HEX，例如 01 03 00 00 00 02"
                                } else {
                                    "输入要发送的内容，回车发送"
                                };
                                let mut picked_history: Option<usize> = None;
                                let mut input_id: Option<egui::Id> = None;
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    let resp = ui.add_sized(
                                        [input_w, 31.0],
                                        egui::TextEdit::singleline(&mut self.send_text)
                                            .hint_text(hint)
                                            .font(theme::font_mono(12.5))
                                            .margin(Margin::symmetric(8, 6)),
                                    );
                                    input_id = Some(resp.id);
                                    if resp.has_focus() {
                                        let (up, down) = ui.input(|i| {
                                            (
                                                i.key_pressed(egui::Key::ArrowUp),
                                                i.key_pressed(egui::Key::ArrowDown),
                                            )
                                        });
                                        if up && !down {
                                            self.history_step(true);
                                        } else if down && !up {
                                            self.history_step(false);
                                        }
                                    }
                                    if resp.lost_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                    {
                                        self.send_input();
                                        resp.request_focus();
                                    }
                                    let hist_btn = egui::Button::new(
                                        RichText::new("▼").size(9.0).color(theme::MUTED),
                                    )
                                    .frame(false)
                                    .min_size(egui::vec2(history_w, 31.0));
                                    egui::menu::menu_custom_button(ui, hist_btn, |ui| {
                                        ui.set_min_width(260.0);
                                        if self.send_history.is_empty() {
                                            ui.label(
                                                RichText::new("暂无发送历史")
                                                    .size(11.5)
                                                    .color(theme::OUTLINE),
                                            );
                                        } else {
                                            let items: Vec<(usize, String)> = self
                                                .send_history
                                                .iter()
                                                .take(20)
                                                .enumerate()
                                                .map(|(i, s)| (i, s.clone()))
                                                .collect();
                                            for (i, raw) in items {
                                                let preview =
                                                    raw.replace('\n', "\\n").replace('\r', "\\r");
                                                let mut chars = preview.chars();
                                                let short: String =
                                                    chars.by_ref().take(36).collect();
                                                let text = if chars.next().is_some() {
                                                    format!("{:02}  {}…", i + 1, short)
                                                } else {
                                                    format!("{:02}  {}", i + 1, short)
                                                };
                                                if ui.selectable_label(false, text).clicked() {
                                                    picked_history = Some(i);
                                                    ui.close_menu();
                                                }
                                            }
                                        }
                                    })
                                    .response
                                    .on_hover_text("最近发送历史（也可在输入框按 ↑/↓ 键）");
                                    let btn = egui::Button::new(
                                        RichText::new("发送")
                                            .size(13.0)
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(theme::PRIMARY)
                                    .min_size(egui::vec2(send_w, 31.0));
                                    if ui.add(btn).clicked() {
                                        self.send_input();
                                    }
                                });
                                if let Some(i) = picked_history {
                                    if let Some(text) = self.send_history.get(i).cloned() {
                                        self.send_text = text;
                                        self.history_cursor = Some(i);
                                        if let Some(id) = input_id {
                                            ui.ctx().memory_mut(|m| m.request_focus(id));
                                        }
                                    }
                                }
                                ui.add_space(8.0);

                                // 三个独立圆角框的高度分配（折叠后同样是一个圆角矩形）
                                let rem = (ui.available_height() - 12.0).max(180.0);
                                let open_w = [
                                    if self.acc_preset { 2.75_f32 } else { 0.0 },
                                    if self.acc_auto { 1.5 } else { 0.0 },
                                    if self.acc_filter { 1.5 } else { 0.0 },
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
                                let body_extra =
                                    |h: f32| (h - CARD_PAD - (HEADER_H - 4.0) - 12.0).max(20.0);

                                ui.allocate_ui_with_layout(
                                    egui::vec2(ui.available_width(), hs[0]),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        section_frame().show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            self.acc_header(
                                                ui,
                                                0,
                                                "固定指令",
                                                self.preset_draft.len(),
                                                "",
                                            );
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
                                            ui.set_width(ui.available_width());
                                            self.acc_header(
                                                ui,
                                                1,
                                                "自动发送",
                                                self.auto_draft.len(),
                                                "",
                                            );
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
                                            ui.set_width(ui.available_width());
                                            self.acc_header(
                                                ui,
                                                2,
                                                "过滤器",
                                                self.filter_draft.len(),
                                                "",
                                            );
                                            if self.acc_filter {
                                                let bh = body_extra(hs[2]);
                                                self.filter_body(ui, bh);
                                            }
                                        });
                                    },
                                );
                            });
                    },
                );
            });

            // 卡片间隙中的竖直细分隔线：不显示任何按钮，鼠标移到线上即可拖动调整宽度，双击复位
            let rect = ui.max_rect();
            let handle = egui::Rect::from_min_max(
                egui::pos2(rect.left(), rect.top()),
                egui::pos2(rect.left() + PANEL_GAP, rect.bottom()),
            );
            let resp = ui
                .interact(
                    handle,
                    ui.id().with("right_resize"),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::ResizeHorizontal);
            if resp.dragged() {
                let max_w = self.max_right_width(screen_w);
                self.right_width =
                    (self.right_width - resp.drag_delta().x).clamp(RIGHT_MIN_WIDTH, max_w);
            }
            if resp.double_clicked() {
                self.right_width = RIGHT_DEFAULT_WIDTH;
            }
            // 卡片之间保持纯留白，不绘制任何分割线；间隙区域仍可悬停拖动调整宽度
            resp.on_hover_text("拖动调整「发送接收」栏宽度，双击恢复默认")
                .clicked();
        });
    }

    fn acc_header(
        &mut self,
        ui: &mut egui::Ui,
        idx: usize,
        title: &str,
        badge_num: usize,
        sub: &str,
    ) {
        let open = match idx {
            0 => self.acc_preset,
            1 => self.acc_auto,
            _ => self.acc_filter,
        };
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, HEADER_H - 4.0), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        let painter = ui.painter().clone();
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
        // 标题：按标题文本缓存布局结果，避免每帧重新排版
        let cache = &mut self.acc_cache[idx];
        let title_galley = match &cache.title {
            Some((t, g)) if t == title => g.clone(),
            _ => {
                let g = painter.layout_no_wrap(
                    title.to_owned(),
                    egui::FontId::proportional(12.5),
                    theme::TEXT,
                );
                cache.title = Some((title.to_owned(), g.clone()));
                g
            }
        };
        let title_w = title_galley.size().x;
        painter.galley(
            egui::pos2(rect.left() + 18.0, center_y - title_galley.size().y / 2.0),
            title_galley,
            theme::TEXT,
        );
        // 徽标：数量未变化时复用布局
        let (badge_galley, bw) = match &cache.badge {
            Some((n, g, bw)) if *n == badge_num => (g.clone(), *bw),
            _ => {
                let g = painter.layout_no_wrap(
                    badge_num.to_string(),
                    theme::font_mono(10.5),
                    theme::MUTED,
                );
                let bw = g.size().x + 10.0;
                cache.badge = Some((badge_num, g.clone(), bw));
                (g, bw)
            }
        };
        let bx = rect.left() + 18.0 + title_w + 7.0;
        let brect = egui::Rect::from_min_size(egui::pos2(bx, center_y - 9.0), egui::vec2(bw, 18.0));
        painter.rect_filled(brect, 6.0, theme::SURFACE_HIGH);
        painter.galley(
            egui::pos2(bx + 5.0, center_y - badge_galley.size().y / 2.0),
            badge_galley,
            theme::MUTED,
        );
        // 右侧说明（空字符串直接跳过排版）
        if !sub.is_empty() {
            let sub_galley = match &cache.sub {
                Some((s, g)) if s == sub => g.clone(),
                _ => {
                    let g = painter.layout_no_wrap(
                        sub.to_owned(),
                        egui::FontId::proportional(10.5),
                        theme::OUTLINE,
                    );
                    cache.sub = Some((sub.to_owned(), g.clone()));
                    g
                }
            };
            let sw = sub_galley.size().x;
            if bx + bw + 10.0 + sw < rect.right() {
                painter.galley(
                    egui::pos2(
                        rect.right() - sw - 2.0,
                        center_y - sub_galley.size().y / 2.0,
                    ),
                    sub_galley,
                    theme::OUTLINE,
                );
            }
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
        // 收集已有分组（保持出现顺序），用于分组筛选下拉
        let mut groups: Vec<String> = Vec::new();
        for p in &self.preset_draft {
            let g = p.group.trim();
            if !g.is_empty() && !groups.iter().any(|x| x == g) {
                groups.push(g.to_string());
            }
        }
        groups.sort();
        if !self.preset_group_filter.is_empty()
            && !groups.iter().any(|g| g == &self.preset_group_filter)
        {
            self.preset_group_filter.clear();
        }

        let footer_h = footer_height(ui, &["添加", "导入", "导出"]);
        let group_bar_h = 28.0;
        let list_h = (height - footer_h - group_bar_h).max(20.0);

        // 分组筛选条
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(RichText::new("分组").size(11.0).color(theme::MUTED));
            let selected = if self.preset_group_filter.is_empty() {
                format!("全部（{}）", self.preset_draft.len())
            } else {
                let n = self
                    .preset_draft
                    .iter()
                    .filter(|p| p.group.trim() == self.preset_group_filter)
                    .count();
                format!("{}（{}）", self.preset_group_filter, n)
            };
            egui::ComboBox::from_id_salt("preset_group_filter")
                .width((ui.available_width() - 4.0).max(80.0))
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut self.preset_group_filter,
                        String::new(),
                        format!("全部（{}）", self.preset_draft.len()),
                    );
                    for g in &groups {
                        let n = self
                            .preset_draft
                            .iter()
                            .filter(|p| p.group.trim() == g)
                            .count();
                        ui.selectable_value(
                            &mut self.preset_group_filter,
                            g.clone(),
                            format!("{}（{}）", g, n),
                        );
                    }
                    if groups.is_empty() {
                        ui.label(
                            RichText::new("暂无分组，可在指令的「分组」栏填写新分组名")
                                .size(10.5)
                                .color(theme::OUTLINE),
                        );
                    }
                });
        });
        ui.add_space(4.0);

        let visible: Vec<usize> = self
            .preset_draft
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                self.preset_group_filter.is_empty() || p.group.trim() == self.preset_group_filter
            })
            .map(|(i, _)| i)
            .collect();

        let mut send_id: Option<String> = None;
        let mut delete_idx: Option<usize> = None;
        let mut edited = false;
        let mut shortcut_focused = false;
        let mut reorder: Option<(usize, usize, bool)> = None;
        {
            let draft = &mut self.preset_draft;
            let make_scroll = || {
                egui::ScrollArea::vertical()
                    .id_salt("preset_scroll")
                    .max_height(list_h)
                    .auto_shrink([false, false])
            };
            if draft.is_empty() {
                make_scroll().show(ui, |ui| {
                    ui.add_space(14.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("暂无固定指令。点击下方「添加」创建常用命令。")
                                .size(12.0)
                                .color(theme::OUTLINE),
                        );
                    });
                });
            } else if visible.len() > VIRTUAL_LIST_THRESHOLD {
                // 条目很多时使用虚拟滚动，只绘制视口内的条目
                ui.spacing_mut().item_spacing.y = 5.0;
                make_scroll().show_rows(ui, PRESET_ROW_H, visible.len(), |ui, range| {
                    for vi in range {
                        let i = visible[vi];
                        let p = &mut draft[i];
                        let act = ui
                            .allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), PRESET_ROW_H),
                                Layout::top_down(Align::Min),
                                |ui| preset_row_ui(ui, p, None),
                            )
                            .inner;
                        if act.edited {
                            edited = true;
                        }
                        if act.shortcut_focused {
                            shortcut_focused = true;
                        }
                        if act.send {
                            send_id = Some(p.id.clone());
                        }
                        if act.delete {
                            delete_idx = Some(i);
                        }
                    }
                });
            } else {
                make_scroll().show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    let dragging_idx: Option<usize> =
                        egui::DragAndDrop::payload::<usize>(ui.ctx()).map(|a| *a);
                    let released = ui.input(|i| i.pointer.any_released());
                    let pointer = ui.input(|i| i.pointer.latest_pos());
                    let mut handled_drop = false;
                    for &i in &visible {
                        let p = &mut draft[i];
                        let row = ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), PRESET_ROW_H),
                            Layout::top_down(Align::Min),
                            |ui| preset_row_ui(ui, p, Some(i)),
                        );
                        let act = row.inner;
                        let row_rect = row.response.rect;
                        if let Some(from) = dragging_idx {
                            if !handled_drop {
                                if let Some(pos) = pointer {
                                    if row_rect.contains(pos) {
                                        let after = pos.y > row_rect.center().y;
                                        if released {
                                            handled_drop = true;
                                            egui::DragAndDrop::clear_payload(ui.ctx());
                                            if from != i {
                                                reorder = Some((from, i, after));
                                            }
                                        } else if from != i {
                                            let y = if after {
                                                row_rect.bottom() - 1.5
                                            } else {
                                                row_rect.top() + 1.5
                                            };
                                            let painter =
                                                ui.ctx().layer_painter(egui::LayerId::new(
                                                    egui::Order::Foreground,
                                                    egui::Id::new("preset_drag_line"),
                                                ));
                                            painter.line_segment(
                                                [
                                                    egui::pos2(row_rect.left() + 2.0, y),
                                                    egui::pos2(row_rect.right() - 2.0, y),
                                                ],
                                                Stroke::new(2.5_f32, theme::PRIMARY),
                                            );
                                        }
                                    }
                                }
                            }
                        }
                        if act.edited {
                            edited = true;
                        }
                        if act.shortcut_focused {
                            shortcut_focused = true;
                        }
                        if act.send {
                            send_id = Some(p.id.clone());
                        }
                        if act.delete {
                            delete_idx = Some(i);
                        }
                    }
                });
            }
        }
        self.shortcut_editing = shortcut_focused;

        if let Some((from, target, after)) = reorder {
            let len = self.preset_draft.len();
            if from < len && target < len && from != target {
                let item = self.preset_draft.remove(from);
                let target_pos = if from < target { target - 1 } else { target };
                let insert = if after { target_pos + 1 } else { target_pos };
                let insert = insert.min(self.preset_draft.len());
                self.preset_draft.insert(insert, item);
                for (i, p) in self.preset_draft.iter_mut().enumerate() {
                    p.order = i as i32;
                }
                self.preset_dirty_at = Some(Instant::now());
                self.save_preset_draft(false);
            }
        }
        if let Some(i) = delete_idx {
            if i < self.preset_draft.len() {
                self.preset_draft.remove(i);
                for (n, p) in self.preset_draft.iter_mut().enumerate() {
                    p.order = n as i32;
                }
            }
            self.preset_dirty_at = Some(Instant::now());
            self.save_preset_draft(false);
        }

        let default_group = self.preset_group_filter.clone();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(7.0, 4.0);
            ui.spacing_mut().item_spacing.x = 8.0;
            if ui
                .add(
                    egui::Button::new(RichText::new("添加").size(12.0))
                        .min_size(egui::vec2(0.0, 24.0)),
                )
                .clicked()
            {
                self.preset_add = super::PresetAddDraft {
                    group: default_group.clone(),
                    ..Default::default()
                };
                self.show_preset_add = true;
            }
            if ui
                .add(
                    egui::Button::new(RichText::new("导入").size(12.0))
                        .min_size(egui::vec2(0.0, 24.0)),
                )
                .on_hover_text("导入 preset.json 固定指令")
                .clicked()
            {
                self.import_preset_file();
            }
            if ui
                .add(
                    egui::Button::new(RichText::new("导出").size(12.0))
                        .min_size(egui::vec2(0.0, 24.0)),
                )
                .on_hover_text("导出 preset.json 固定指令")
                .clicked()
            {
                self.export_preset_file();
            }
        });

        if edited {
            self.preset_dirty_at = Some(Instant::now());
        }
        if let Some(id) = send_id {
            self.send_preset_by_id(id);
        }
    }

    // ---------- 自动发送 ----------
    fn auto_body(&mut self, ui: &mut egui::Ui, height: f32) {
        let footer_h = footer_height(ui, &["添加", "导入", "导出", "开始", "清空"]);
        let list_h = (height - footer_h).max(20.0);
        let mut send_id: Option<String> = None;
        let mut edited = false;
        let mut delete_idx: Option<usize> = None;
        {
            let running = self.auto_status.running;
            // 状态查找改为哈希表，避免条目多时每行线性扫描（O(n²)）
            let status_map: HashMap<&str, (u32, bool)> = self
                .auto_status
                .items
                .iter()
                .map(|x| (x.item.id.as_str(), (x.sent, x.done)))
                .collect();
            let draft = &mut self.auto_draft;
            let make_scroll = || {
                egui::ScrollArea::vertical()
                    .id_salt("auto_scroll")
                    .max_height(list_h)
                    .auto_shrink([false, false])
            };
            if draft.is_empty() {
                make_scroll().show(ui, |ui| {
                    ui.add_space(14.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("暂无自动发送条目。点「导入」选择 send_list.json，或点「添加」新建。").size(12.0).color(theme::OUTLINE));
                    });
                });
            } else if draft.len() > VIRTUAL_LIST_THRESHOLD {
                ui.spacing_mut().item_spacing.y = 5.0;
                make_scroll().show_rows(ui, AUTO_ROW_H, draft.len(), |ui, range| {
                    for i in range {
                        let it = &mut draft[i];
                        let st = status_map.get(it.id.as_str()).copied();
                        let act = ui
                            .allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), AUTO_ROW_H),
                                Layout::top_down(Align::Min),
                                |ui| auto_row_ui(ui, it, st, running),
                            )
                            .inner;
                        if act.edited {
                            edited = true;
                        }
                        if act.send {
                            send_id = Some(it.id.clone());
                        }
                        if act.delete {
                            delete_idx = Some(i);
                        }
                    }
                });
            } else {
                make_scroll().show(ui, |ui| {
                    for (i, it) in draft.iter_mut().enumerate() {
                        let st = status_map.get(it.id.as_str()).copied();
                        let act = auto_row_ui(ui, it, st, running);
                        if act.edited {
                            edited = true;
                        }
                        if act.send {
                            send_id = Some(it.id.clone());
                        }
                        if act.delete {
                            delete_idx = Some(i);
                        }
                        ui.add_space(5.0);
                    }
                });
            }
        }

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
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(7.0, 4.0);
            ui.spacing_mut().item_spacing.x = 8.0;
            if ui
                .add(
                    egui::Button::new(RichText::new("添加").size(12.0))
                        .min_size(egui::vec2(0.0, 24.0)),
                )
                .clicked()
            {
                self.auto_add = super::AutoAddDraft::default();
                self.show_auto_add = true;
            }
            if ui
                .add(
                    egui::Button::new(RichText::new("导入").size(12.0))
                        .min_size(egui::vec2(0.0, 24.0)),
                )
                .on_hover_text("导入 send_list.json")
                .clicked()
            {
                self.import_send_list();
            }
            if ui
                .add(
                    egui::Button::new(RichText::new("导出").size(12.0))
                        .min_size(egui::vec2(0.0, 24.0)),
                )
                .on_hover_text("导出 send_list.json")
                .clicked()
            {
                self.export_send_list();
            }
            let running = self.auto_status.running;
            let toggle_txt = if running { "停止" } else { "开始" };
            let btn = if running {
                egui::Button::new(RichText::new(toggle_txt).size(12.0).color(theme::ERROR_FG))
                    .fill(theme::ERROR_BG)
            } else {
                egui::Button::new(
                    RichText::new(toggle_txt)
                        .size(12.0)
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(theme::PRIMARY)
            };
            if ui
                .add(btn.min_size(egui::vec2(0.0, 24.0)))
                .on_hover_text(if running {
                    "停止自动发送"
                } else {
                    "开始自动发送"
                })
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
            if ui
                .add(
                    egui::Button::new(RichText::new("清空").size(12.0))
                        .min_size(egui::vec2(0.0, 24.0)),
                )
                .clicked()
            {
                self.auto_draft.clear();
                self.auto_dirty_at = Some(Instant::now());
                self.save_auto_draft();
                self.toast("已清空自动发送列表");
            }
        });
    }

    // ---------- 过滤器：每条仅占一行，整体用圆角矩形框分隔，关键词按字色 / 填充色展示 ----------
    fn filter_body(&mut self, ui: &mut egui::Ui, height: f32) {
        let footer_h = footer_height(ui, &["添加", "导入", "导出"]);
        let list_h = (height - footer_h).max(20.0);
        let mut edited = false;
        let mut delete_idx: Option<usize> = None;
        let mut open_style: Option<usize> = None;
        {
            let draft = &mut self.filter_draft;
            let make_scroll = || {
                egui::ScrollArea::vertical()
                    .id_salt("filter_scroll")
                    .max_height(list_h)
                    .auto_shrink([false, false])
            };
            if draft.is_empty() {
                make_scroll().show(ui, |ui| {
                    ui.add_space(14.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new(
                                "暂无过滤条件。点下方「添加」新建关键词，或「导入」filter.json。",
                            )
                            .size(12.0)
                            .color(theme::OUTLINE),
                        );
                    });
                });
            } else if draft.len() > VIRTUAL_LIST_THRESHOLD {
                ui.spacing_mut().item_spacing.y = 5.0;
                make_scroll().show_rows(ui, FILTER_ROW_H, draft.len(), |ui, range| {
                    for i in range {
                        let r = &mut draft[i];
                        let act = ui
                            .allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), FILTER_ROW_H),
                                Layout::top_down(Align::Min),
                                |ui| filter_row_ui(ui, r),
                            )
                            .inner;
                        if act.edited {
                            edited = true;
                        }
                        if act.open {
                            open_style = Some(i);
                        }
                        if act.delete {
                            delete_idx = Some(i);
                        }
                    }
                });
            } else {
                make_scroll().show(ui, |ui| {
                    for (i, r) in draft.iter_mut().enumerate() {
                        let act = filter_row_ui(ui, r);
                        if act.edited {
                            edited = true;
                        }
                        if act.open {
                            open_style = Some(i);
                        }
                        if act.delete {
                            delete_idx = Some(i);
                        }
                        ui.add_space(5.0);
                    }
                });
            }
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

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(7.0, 4.0);
            ui.spacing_mut().item_spacing.x = 8.0;
            if ui
                .add(
                    egui::Button::new(RichText::new("添加").size(12.0))
                        .min_size(egui::vec2(0.0, 24.0)),
                )
                .clicked()
            {
                self.filter_edit = Some(FilterEdit {
                    index: None,
                    draft: FilterDraft::default(),
                    custom: None,
                });
            }
            if ui
                .add(
                    egui::Button::new(RichText::new("导入").size(12.0))
                        .min_size(egui::vec2(0.0, 24.0)),
                )
                .on_hover_text("导入 filter.json")
                .clicked()
            {
                self.import_filter_file();
            }
            if ui
                .add(
                    egui::Button::new(RichText::new("导出").size(12.0))
                        .min_size(egui::vec2(0.0, 24.0)),
                )
                .on_hover_text("导出 filter.json")
                .clicked()
            {
                self.export_filter_file();
            }
        });
    }

    pub fn import_filter_file(&mut self) {
        self.open_import(super::ImportKind::Filter);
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
        self.open_import(super::ImportKind::SendList);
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
        self.open_import(super::ImportKind::Preset);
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

/// 固定指令单条：普通列表与虚拟化列表共用同一套绘制
/// drag_idx 为在完整列表中的下标，Some 时左侧拖拽手柄可拖动排序
fn preset_row_ui(
    ui: &mut egui::Ui,
    p: &mut getlog_core::preset::PresetCommand,
    drag_idx: Option<usize>,
) -> RowAction {
    let mut act = RowAction::default();
    theme::item_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 3.0;
        // 第一行：拖拽手柄 + 名称 + 格式 + 发送 + 删除
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (hrect, hresp) = ui.allocate_exact_size(egui::vec2(12.0, 22.0), Sense::drag());
            if let Some(idx) = drag_idx {
                hresp.dnd_set_drag_payload(idx);
            }
            let active = hresp.hovered() || hresp.dragged();
            if hresp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            }
            let pnt = ui.painter();
            let col = if active {
                theme::PRIMARY
            } else {
                theme::OUTLINE
            };
            for row in 0..3 {
                for col_i in 0..2 {
                    pnt.circle_filled(
                        egui::pos2(
                            hrect.center().x - 2.0 + col_i as f32 * 4.0,
                            hrect.center().y - 5.0 + row as f32 * 5.0,
                        ),
                        1.2,
                        col,
                    );
                }
            }
            let name_w = (ui.available_width() - 90.0).max(48.0);
            if ui
                .add_sized(
                    [name_w, 24.0],
                    egui::TextEdit::singleline(&mut p.title)
                        .font(egui::FontId::proportional(12.5))
                        .margin(Margin::symmetric(5, 4)),
                )
                .changed()
            {
                act.edited = true;
            }
            let fmt_tag = if p.format == getlog_core::models::SendFormat::Hex {
                "HEX"
            } else {
                "文本"
            };
            ui.add(egui::Label::new(
                RichText::new(fmt_tag).size(10.0).color(theme::MUTED),
            ));
            if ui
                .add(
                    egui::Button::new(
                        RichText::new("发送")
                            .size(11.5)
                            .strong()
                            .color(theme::PRIMARY_DARK),
                    )
                    .fill(theme::PRIMARY_SOFT)
                    .corner_radius(6)
                    .min_size(egui::vec2(38.0, 22.0)),
                )
                .clicked()
            {
                act.send = true;
            }
            if ui
                .add(
                    egui::Button::new(RichText::new("×").size(13.0))
                        .frame(false)
                        .min_size(egui::vec2(18.0, 22.0)),
                )
                .on_hover_text("删除")
                .clicked()
            {
                act.delete = true;
            }
        });
        // 第二行：发送内容
        if ui
            .add_sized(
                [ui.available_width(), 24.0],
                egui::TextEdit::singleline(&mut p.content)
                    .font(theme::font_mono(12.0))
                    .margin(Margin::symmetric(5, 4)),
            )
            .changed()
        {
            act.edited = true;
        }
        // 第三行：分组 + 快捷键
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new("分组").size(10.5).color(theme::MUTED));
            let group_w = ((ui.available_width() - 112.0).max(56.0)).min(112.0);
            if ui
                .add_sized(
                    [group_w, 21.0],
                    egui::TextEdit::singleline(&mut p.group)
                        .hint_text("默认分组")
                        .font(egui::FontId::proportional(11.0))
                        .margin(Margin::symmetric(4, 2)),
                )
                .on_hover_text("填写分组名可创建多个分组；上方可按分组筛选")
                .changed()
            {
                act.edited = true;
            }
            ui.label(RichText::new("快捷键").size(10.5).color(theme::MUTED));
            let sc_w = (ui.available_width() - 2.0).max(54.0).min(96.0);
            let mut sc = p.shortcut.clone().unwrap_or_default();
            let sc_resp = ui
                .add_sized(
                    [sc_w, 21.0],
                    egui::TextEdit::singleline(&mut sc)
                        .hint_text("如 Alt+1")
                        .font(egui::FontId::proportional(11.0))
                        .margin(Margin::symmetric(4, 2)),
                )
                .on_hover_text(
                    "支持 F1~F12 或 Alt/Ctrl+数字/字母，如 Alt+1、Ctrl+Shift+A；留空不绑定",
                );
            if sc_resp.has_focus() {
                act.shortcut_focused = true;
            }
            if sc_resp.changed() {
                let trimmed = sc.trim();
                p.shortcut = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                };
                act.edited = true;
            }
        });
    });
    act
}

/// 自动发送单条：普通列表与虚拟化列表共用同一套绘制
fn auto_row_ui(
    ui: &mut egui::Ui,
    it: &mut AutoSendItem,
    st: Option<(u32, bool)>,
    running: bool,
) -> RowAction {
    let mut act = RowAction::default();
    theme::item_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            if ui.checkbox(&mut it.enabled, "").changed() {
                act.edited = true;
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
                act.edited = true;
            }
            if ui
                .add(
                    egui::Button::new(
                        RichText::new("发送")
                            .size(11.5)
                            .strong()
                            .color(theme::PRIMARY_DARK),
                    )
                    .fill(theme::PRIMARY_SOFT)
                    .corner_radius(6)
                    .min_size(egui::vec2(38.0, 22.0)),
                )
                .clicked()
            {
                act.send = true;
            }
            if ui
                .add(
                    egui::Button::new(RichText::new("×").size(13.0))
                        .frame(false)
                        .min_size(egui::vec2(18.0, 22.0)),
                )
                .on_hover_text("删除")
                .clicked()
            {
                act.delete = true;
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
            act.edited = true;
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
                act.edited = true;
            }
            ui.label(RichText::new("次数").size(11.0).color(theme::MUTED));
            if ui
                .add(
                    egui::DragValue::new(&mut it.repeat)
                        .range(0..=999_999)
                        .speed(1.0),
                )
                .on_hover_text("0 表示不限次数")
                .changed()
            {
                act.edited = true;
            }
            let (txt, color) = match st {
                Some((sent, done)) => {
                    if !it.enabled {
                        ("已停用".to_string(), theme::MUTED)
                    } else if done {
                        (format!("已完成 {} 次", sent), theme::MUTED)
                    } else if running {
                        (format!("运行中 · 已发 {}", sent), theme::TEAL_TEXT)
                    } else if sent > 0 {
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
    act
}

/// 过滤器单条：普通列表与虚拟化列表共用同一套绘制
fn filter_row_ui(ui: &mut egui::Ui, r: &mut getlog_core::config::HighlightRule) -> RowAction {
    let mut act = RowAction::default();
    // 每条关键词单独一个圆角矩形框，便于与其他关键词区分
    theme::item_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            if ui.checkbox(&mut r.enabled, "").changed() {
                act.edited = true;
            }
            // 行内固定留给勾选框、删除按钮与间距的宽度，避免窄栏时把圆角框撑出边界
            let row_w = ui.available_width();
            let name_w = (row_w * 0.30).clamp(40.0, 78.0);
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
                act.edited = true;
            }
            // 关键词色块：直接按设置的字色与填充色展示，点击可编辑
            let kw = if r.keyword.is_empty() {
                "关键词"
            } else {
                &r.keyword
            };
            let fg = theme::parse_hex_color(&r.color).unwrap_or(theme::TEXT);
            let bg = theme::parse_hex_color(&r.background).unwrap_or(theme::SURFACE_HIGH);
            let galley = ui
                .painter()
                .layout_no_wrap(kw.to_string(), theme::font_mono(11.5), fg);
            let max_kw_w = (row_w - 18.0 - name_w - 18.0 - 15.0).max(40.0);
            let kw_w = (galley.size().x + 14.0).clamp(40.0, max_kw_w);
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
                act.open = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("×").size(13.0))
                            .frame(false)
                            .min_size(egui::vec2(18.0, 22.0)),
                    )
                    .on_hover_text("删除")
                    .clicked()
                {
                    act.delete = true;
                }
            });
        });
    });
    act
}

/// 让编译器知道 AutoSendItem 在本模块导入（避免未使用警告时可直接移除）
#[allow(dead_code)]
fn _auto_item_type_hint(_: &AutoSendItem) {}
