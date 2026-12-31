//! 右栏：发送接收（发送输入 + 固定指令 / 自动发送 / 过滤器 三个独立圆角区块）

use std::collections::HashMap;
use std::time::Instant;

use egui::{Align, Color32, CursorIcon, Layout, Margin, RichText, Sense, Shape, Stroke};
use getlog_core::autosend::AutoSendItem;

use super::{
    AutoAddDraft, AutoEdit, FilterDraft, FilterEdit, GetLogApp, PresetAddDraft, PresetEdit,
    CARD_WEIGHTS_DEFAULT, MIN_NAME_COL_W, PANEL_GAP, RIGHT_DEFAULT_WIDTH, RIGHT_MIN_WIDTH,
    WINDOW_PAD,
};
use crate::theme;

const HEADER_H: f32 = 28.0;
const CARD_GAP: f32 = 6.0;
const CARD_PAD: f32 = 16.0;
/// 列表条目超过该数量时改用虚拟滚动，避免全部条目每帧绘制
const VIRTUAL_LIST_THRESHOLD: usize = 60;
/// 单行条目内容区固定高度，保证行内文本框、按钮、文字中心线一致
const ROW_CONTENT_H: f32 = 28.0;
/// 单行条目总高度（圆角卡片 + 卡片间距，用于虚拟滚动布局）
const ROW_H: f32 = 40.0;
const PRESET_ROW_H: f32 = ROW_H;
const AUTO_ROW_H: f32 = ROW_H;
const FILTER_ROW_H: f32 = ROW_H;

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
    open_edit: bool,
}

/// 判断本帧是否在指定行区域内发生左键双击
fn row_double_clicked(ui: &egui::Ui, rect: egui::Rect) -> bool {
    let hit = ui.input(|i| {
        i.pointer
            .button_double_clicked(egui::PointerButton::Primary)
            && i.pointer
                .interact_pos()
                .is_some_and(|pos| rect.contains(pos))
    });
    if hit {
        // 双击打开编辑弹窗时释放行内文本框焦点，避免弹窗关闭后残留输入框边框
        ui.memory_mut(|m| m.stop_text_input());
    }
    hit
}

/// 在固定高度行内按指定宽度放置控件：宽度撑满单元格，垂直方向始终以行中心线居中。
/// 用于 DragValue 等自然高度大于文本框的控件，避免行内控件上下参差不齐。
fn centered_cell<R>(ui: &mut egui::Ui, width: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.allocate_ui_with_layout(
        egui::vec2(width, ROW_CONTENT_H),
        Layout::left_to_right(Align::Center).with_main_justify(true),
        add,
    )
    .inner
}

/// 行内文本编辑：未聚焦时不画输入框边框（空值仅显示灰色占位文字），
/// 聚焦编辑时才显示输入框边框。
fn inline_field(
    ui: &mut egui::Ui,
    id: egui::Id,
    text: &mut String,
    hint: &str,
    width: f32,
    font: egui::FontId,
    tooltip: &str,
) -> bool {
    let focused = ui.memory(|m| m.has_focus(id));
    let hint_text = RichText::new(hint).color(theme::OUTLINE).font(font.clone());
    let side_margin = if width < 16.0 { 1 } else { 4 };
    ui.allocate_ui_with_layout(
        egui::vec2(width, 24.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.add(
                egui::TextEdit::singleline(text)
                    .id(id)
                    .hint_text(hint_text)
                    .frame(focused)
                    .desired_width((width - (side_margin * 2) as f32).max(0.0))
                    .clip_text(true)
                    .font(font)
                    .vertical_align(Align::Center)
                    .margin(Margin::symmetric(side_margin, 3)),
            )
        },
    )
    .inner
    .on_hover_text(tooltip)
    .changed()
}

/// 名称列与内容列之间的可拖动分隔条宽度
const SPLIT_HANDLE_W: f32 = 7.0;

/// 名称与内容之间的拖动分隔条：整列所有条目共享同一宽度，双击恢复默认
fn split_handle(
    ui: &mut egui::Ui,
    id: egui::Id,
    preferred: &mut f32,
    min: f32,
    max: f32,
    default: f32,
    shift: f32,
) -> egui::Response {
    let sp = ui.spacing().item_spacing.x;
    ui.spacing_mut().item_spacing.x = 0.0;
    let mut rect =
        egui::Rect::from_min_size(ui.cursor().min, egui::vec2(SPLIT_HANDLE_W, ROW_CONTENT_H));
    if shift != 0.0 {
        // 负偏移让分隔线贴近方框勾，同时内容输入框仍紧随分隔线
        rect = rect.translate(egui::vec2(shift, 0.0));
    }
    ui.allocate_rect(rect, Sense::hover());
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    ui.spacing_mut().item_spacing.x = sp;
    if resp.dragged() {
        let hi = max.max(min);
        *preferred = (*preferred + resp.drag_delta().x).clamp(min, hi);
    }
    if resp.double_clicked() {
        *preferred = default;
    }
    let active = resp.hovered() || resp.dragged();
    let color = if active {
        theme::PRIMARY
    } else {
        Color32::from_rgb(0xD4, 0xDF, 0xEC)
    };
    ui.painter()
        .vline(rect.center().x, rect.y_range(), Stroke::new(1.0_f32, color));
    resp.on_hover_cursor(CursorIcon::ResizeHorizontal)
        .on_hover_text("拖动调整名称列宽度（整列同步），双击恢复默认")
}

/// 间隔数值框宽度：按当前数字位数自动加宽，保证大数值完整显示
fn interval_cell_width(ui: &egui::Ui, ms: u64) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        ms.to_string(),
        egui::FontId::proportional(12.0),
        theme::TEXT,
    );
    (galley.size().x + 18.0).max(44.0)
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
                                            .vertical_align(Align::Center)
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
                                let weights = self.card_weights;
                                let card_open = [self.acc_preset, self.acc_auto, self.acc_filter];
                                let open_w = [
                                    if card_open[0] { weights[0] } else { 0.0 },
                                    if card_open[1] { weights[1] } else { 0.0 },
                                    if card_open[2] { weights[2] } else { 0.0 },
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
                                let mut card_rects = [egui::Rect::NOTHING; 3];
                                let body_extra =
                                    |h: f32| (h - CARD_PAD - (HEADER_H - 4.0) - 12.0).max(20.0);

                                card_rects[0] = ui
                                    .allocate_ui_with_layout(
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
                                    )
                                    .response
                                    .rect;
                                ui.add_space(CARD_GAP);
                                card_rects[1] = ui
                                    .allocate_ui_with_layout(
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
                                    )
                                    .response
                                    .rect;
                                ui.add_space(CARD_GAP);
                                // 过滤器展开时吃掉右栏底部剩余空间，
                                // 规则较多（列表需要滚动）时贴到窗口底部，而不是在下方留一大片空白
                                if self.acc_filter {
                                    hs[2] = ui.available_height();
                                }
                                card_rects[2] = ui
                                    .allocate_ui_with_layout(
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
                                    )
                                    .response
                                    .rect;

                                // 三个区块之间留白处可上下拖动：相邻只要有一个展开即可拖动
                                let open_indices: Vec<usize> =
                                    (0..3).filter(|&k| card_open[k]).collect();
                                for i in 0..2 {
                                    // 两侧都折叠时不需要拖动；只有 1 个展开时已占满剩余空间
                                    if !(card_open[i] || card_open[i + 1]) || open_indices.len() < 2
                                    {
                                        continue;
                                    }
                                    let (a, b) = (card_rects[i], card_rects[i + 1]);
                                    if a == egui::Rect::NOTHING || b == egui::Rect::NOTHING {
                                        continue;
                                    }
                                    let gap = egui::Rect::from_min_max(
                                        egui::pos2(a.left(), a.bottom()),
                                        egui::pos2(a.right(), b.top()),
                                    );
                                    if gap.height() <= 0.0 {
                                        continue;
                                    }
                                    let resp = ui
                                        .interact(
                                            gap,
                                            ui.id().with(("card_split", i)),
                                            Sense::click_and_drag(),
                                        )
                                        .on_hover_cursor(CursorIcon::ResizeVertical);
                                    if resp.dragged() {
                                        // 找到本次拖动实际要改变高度的两个展开区块：
                                        // 与手柄相邻的展开区块，以及另一个展开区块（折叠区块保持标题高度不变）
                                        let (adjust, other) = if card_open[i] && card_open[i + 1] {
                                            (i, i + 1)
                                        } else if card_open[i] {
                                            (
                                                i,
                                                open_indices
                                                    .iter()
                                                    .copied()
                                                    .find(|&k| k != i && k != i + 1)
                                                    .unwrap(),
                                            )
                                        } else {
                                            (
                                                i + 1,
                                                open_indices
                                                    .iter()
                                                    .copied()
                                                    .find(|&k| k != i && k != i + 1)
                                                    .unwrap(),
                                            )
                                        };
                                        let h_adjust = card_rects[adjust].height();
                                        let h_other = card_rects[other].height();
                                        let sign = if adjust == i { 1.0 } else { -1.0 };
                                        let delta = (resp.drag_delta().y * sign).clamp(
                                            min_card - h_adjust,
                                            (h_other - min_card).max(min_card - h_adjust),
                                        );
                                        if total_w > 0.0 && extra > 0.0 {
                                            let d = delta * total_w / extra;
                                            let mut w = self.card_weights;
                                            w[adjust] = (w[adjust] + d).max(0.0);
                                            w[other] = (w[other] - d).max(0.0);
                                            self.card_weights = w;
                                        }
                                    }
                                    if resp.double_clicked() {
                                        self.card_weights = CARD_WEIGHTS_DEFAULT;
                                    }
                                    resp.on_hover_text("上下拖动调整三个区块的高度，双击恢复默认");
                                }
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
        let footer_h = footer_height(ui, &["添加", "导入", "导出"]);
        let list_h = (height - footer_h).max(20.0);
        let mut send_id: Option<String> = None;
        let mut delete_idx: Option<usize> = None;
        let mut edit_idx: Option<usize> = None;
        let mut edited = false;
        let focus_id = self.preset_focus.take();
        let mut focus_used = false;
        {
            let name_w = &mut self.preset_name_w;
            let draft = &mut self.preset_draft;
            let make_scroll = || {
                egui::ScrollArea::vertical()
                    .id_salt("preset_scroll")
                    .max_height((list_h - 4.0).max(20.0))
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
            } else if draft.len() > VIRTUAL_LIST_THRESHOLD {
                // 条目很多时使用虚拟滚动，只绘制视口内的条目
                make_scroll().show_rows(ui, PRESET_ROW_H, draft.len(), |ui, range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for i in range {
                        let p = &mut draft[i];
                        let focus = focus_id.as_deref() == Some(p.id.as_str());
                        if focus {
                            focus_used = true;
                        }
                        let act = preset_row_ui(ui, p, focus, name_w);
                        if act.edited {
                            edited = true;
                        }
                        if act.send {
                            send_id = Some(p.id.clone());
                        }
                        if act.delete {
                            delete_idx = Some(i);
                        }
                        if act.open_edit {
                            edit_idx = Some(i);
                        }
                    }
                });
            } else {
                make_scroll().show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for (i, p) in draft.iter_mut().enumerate() {
                        let focus = focus_id.as_deref() == Some(p.id.as_str());
                        if focus {
                            focus_used = true;
                        }
                        let act = preset_row_ui(ui, p, focus, name_w);
                        if act.edited {
                            edited = true;
                        }
                        if act.send {
                            send_id = Some(p.id.clone());
                        }
                        if act.delete {
                            delete_idx = Some(i);
                        }
                        if act.open_edit {
                            edit_idx = Some(i);
                        }
                    }
                });
            }
        }
        if focus_id.is_some() && !focus_used {
            self.preset_focus = focus_id;
        }
        if let Some(i) = edit_idx {
            if let Some(p) = self.preset_draft.get(i) {
                self.preset_edit = Some(PresetEdit {
                    index: i,
                    draft: PresetAddDraft {
                        title: p.title.clone(),
                        content: p.content.clone(),
                        format: p.format,
                    },
                });
            }
        }
        if let Some(i) = delete_idx {
            if i < self.preset_draft.len() {
                self.preset_draft.remove(i);
            }
            self.preset_dirty_at = Some(Instant::now());
            self.save_preset_draft(false);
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
                let mut p = getlog_core::preset::PresetCommand::new(String::new(), String::new());
                p.order = self.preset_draft.len() as i32;
                let id = p.id.clone();
                self.preset_draft.push(p);
                self.preset_dirty_at = Some(Instant::now());
                self.save_preset_draft(false);
                self.preset_focus = Some(id);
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
        let mut edit_idx: Option<usize> = None;
        let focus_id = self.auto_focus.take();
        let mut focus_used = false;
        {
            let name_w = &mut self.auto_name_w;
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
                    .max_height((list_h - 4.0).max(20.0))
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
                make_scroll().show_rows(ui, AUTO_ROW_H, draft.len(), |ui, range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for i in range {
                        let it = &mut draft[i];
                        let st = status_map.get(it.id.as_str()).copied();
                        let focus = focus_id.as_deref() == Some(it.id.as_str());
                        if focus {
                            focus_used = true;
                        }
                        let act = auto_row_ui(ui, it, st, running, focus, name_w);
                        if act.edited {
                            edited = true;
                        }
                        if act.send {
                            send_id = Some(it.id.clone());
                        }
                        if act.delete {
                            delete_idx = Some(i);
                        }
                        if act.open_edit {
                            edit_idx = Some(i);
                        }
                    }
                });
            } else {
                make_scroll().show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for (i, it) in draft.iter_mut().enumerate() {
                        let st = status_map.get(it.id.as_str()).copied();
                        let focus = focus_id.as_deref() == Some(it.id.as_str());
                        if focus {
                            focus_used = true;
                        }
                        let act = auto_row_ui(ui, it, st, running, focus, name_w);
                        if act.edited {
                            edited = true;
                        }
                        if act.send {
                            send_id = Some(it.id.clone());
                        }
                        if act.delete {
                            delete_idx = Some(i);
                        }
                        if act.open_edit {
                            edit_idx = Some(i);
                        }
                    }
                });
            }
        }

        if focus_id.is_some() && !focus_used {
            self.auto_focus = focus_id;
        }
        if let Some(i) = edit_idx {
            if let Some(it) = self.auto_draft.get(i) {
                self.auto_edit = Some(AutoEdit {
                    index: i,
                    draft: AutoAddDraft {
                        name: it.name.clone(),
                        content: it.content.clone(),
                        format: it.format,
                        interval: it.interval_ms,
                        repeat: it.repeat,
                    },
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
                let mut it = AutoSendItem::new(String::new(), String::new());
                it.order = self.auto_draft.len() as i32;
                let id = it.id.clone();
                self.auto_draft.push(it);
                self.auto_dirty_at = Some(Instant::now());
                self.save_auto_draft();
                self.auto_focus = Some(id);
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
        let footer_h = footer_height(ui, &["添加", "导入", "导出", "清空"]);
        let list_h = (height - footer_h).max(20.0);
        let mut edited = false;
        let mut delete_idx: Option<usize> = None;
        let mut open_style: Option<usize> = None;
        {
            let name_w = &mut self.filter_name_w;
            let draft = &mut self.filter_draft;
            let make_scroll = || {
                egui::ScrollArea::vertical()
                    .id_salt("filter_scroll")
                    .max_height((list_h - 4.0).max(20.0))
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
                make_scroll().show_rows(ui, FILTER_ROW_H, draft.len(), |ui, range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for i in range {
                        let r = &mut draft[i];
                        let act = filter_row_ui(ui, r, name_w);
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
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for (i, r) in draft.iter_mut().enumerate() {
                        let act = filter_row_ui(ui, r, name_w);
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
            if ui
                .add(
                    egui::Button::new(RichText::new("清空").size(12.0))
                        .min_size(egui::vec2(0.0, 24.0)),
                )
                .clicked()
            {
                self.filter_draft.clear();
                self.filter_dirty_at = None;
                self.save_filter_draft();
                self.toast("已清空过滤器");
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
        let items: Vec<AutoSendItem> = self
            .auto_draft
            .iter()
            .map(|it| {
                let mut raw = it.clone();
                raw.content = super::unesc_ctrl(&it.content);
                raw
            })
            .collect();
        let text = getlog_core::transfer::render_auto_send_preserving(
            &items,
            self.config.auto_raw.as_ref(),
        );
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
        let text =
            getlog_core::transfer::render_preset_preserving(&list, self.config.preset_raw.as_ref());
        match std::fs::write(&path, text) {
            Ok(_) => self.toast(format!("已导出：{}", path.display())),
            Err(e) => self.toast(format!("导出失败：{}", e)),
        }
    }
}

/// 固定指令单条：每条一个独立圆角卡片，空名称/空内容只显示灰色占位文字
fn preset_row_ui(
    ui: &mut egui::Ui,
    p: &mut getlog_core::preset::PresetCommand,
    focus: bool,
    name_pref: &mut f32,
) -> RowAction {
    let mut act = RowAction::default();
    let mut handle_resp: Option<egui::Response> = None;
    let frame = theme::item_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), ROW_CONTENT_H),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                // 固定指令使用项目符号圆点作为列表标记
                let (dot_rect, _) =
                    ui.allocate_exact_size(egui::vec2(6.0, ROW_CONTENT_H), Sense::hover());
                ui.painter()
                    .circle_filled(dot_rect.center(), 2.5, theme::MUTED);
                let row_w = ui.available_width();
                let fmt_w = 24.0;
                let rest = fmt_w + 38.0 + 18.0 + 22.0;
                let max_name = (row_w - 32.0 - SPLIT_HANDLE_W - rest).max(MIN_NAME_COL_W);
                let name_w = (*name_pref).clamp(MIN_NAME_COL_W, max_name);
                let content_w = (row_w - name_w - SPLIT_HANDLE_W - rest).max(32.0);
                let name_id = ui.make_persistent_id(("preset_name", p.id.as_str()));
                let content_id = ui.make_persistent_id(("preset_content", p.id.as_str()));
                if focus {
                    ui.memory_mut(|m| m.request_focus(content_id));
                }
                if inline_field(
                    ui,
                    name_id,
                    &mut p.title,
                    "",
                    name_w,
                    egui::FontId::proportional(12.0),
                    "名称（可选）",
                ) {
                    act.edited = true;
                }
                handle_resp = Some(split_handle(
                    ui,
                    ui.make_persistent_id(("preset_split", p.id.as_str())),
                    name_pref,
                    MIN_NAME_COL_W,
                    max_name,
                    70.0,
                    -2.0 * (1.0 - (*name_pref / 20.0).clamp(0.0, 1.0)),
                ));
                if inline_field(
                    ui,
                    content_id,
                    &mut p.content,
                    "发送内容",
                    content_w,
                    theme::font_mono(11.5),
                    "发送内容",
                ) {
                    act.edited = true;
                }
                let fmt_tag = if p.format == getlog_core::models::SendFormat::Hex {
                    "HEX"
                } else {
                    "文本"
                };
                ui.add(egui::Label::new(
                    RichText::new(fmt_tag).size(9.5).color(theme::MUTED),
                ));
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("发送")
                                .size(11.0)
                                .strong()
                                .color(theme::PRIMARY_DARK),
                        )
                        .fill(theme::PRIMARY_SOFT)
                        .corner_radius(6)
                        .min_size(egui::vec2(36.0, 22.0)),
                    )
                    .on_hover_text("发送该指令")
                    .clicked()
                {
                    act.send = true;
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("×").size(13.0))
                            .frame(false)
                            .min_size(egui::vec2(16.0, 22.0)),
                    )
                    .on_hover_text("删除")
                    .clicked()
                {
                    act.delete = true;
                }
            },
        );
    });
    if focus {
        ui.scroll_to_rect(frame.response.rect, Some(Align::Center));
    }
    let over_handle = handle_resp
        .as_ref()
        .is_some_and(|r| r.hovered() || r.dragged() || r.double_clicked());
    if !over_handle && row_double_clicked(ui, frame.response.rect) && !act.send && !act.delete {
        act.open_edit = true;
    }
    act
}

/// 自动发送单条：每条一个独立圆角卡片
fn auto_row_ui(
    ui: &mut egui::Ui,
    it: &mut AutoSendItem,
    st: Option<(u32, bool)>,
    running: bool,
    focus: bool,
    name_pref: &mut f32,
) -> RowAction {
    let mut act = RowAction::default();
    let mut handle_resp: Option<egui::Response> = None;
    let frame = theme::item_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), ROW_CONTENT_H),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let txt = match st {
                    Some((sent, done)) => {
                        if !it.enabled {
                            "已停用".to_string()
                        } else if done {
                            format!("已完成 {} 次", sent)
                        } else if running {
                            format!("运行中 · 已发 {}", sent)
                        } else if sent > 0 {
                            format!("已发 {} 次", sent)
                        } else {
                            "待机".to_string()
                        }
                    }
                    None => "待机".to_string(),
                };
                // 与过滤器一致的方框勾选，不再显示圆点项目符号
                let cb = ui
                    .checkbox(&mut it.enabled, "")
                    .on_hover_text(format!("状态：{}\n勾选启用，取消停用", txt));
                if cb.changed() {
                    act.edited = true;
                }
                let row_w = ui.available_width();
                let interval_w = interval_cell_width(ui, it.interval_ms);
                let rest = 148.0 + interval_w;
                let max_name = (row_w - 32.0 - SPLIT_HANDLE_W - rest).max(MIN_NAME_COL_W);
                let name_w = (*name_pref).clamp(MIN_NAME_COL_W, max_name);
                // 名称列收窄时同步压缩与方框勾的间距并左移分隔线，
                // 使最窄状态下分隔线到方框勾左边缘的距离 = 方框勾左边缘到区块左边线的距离
                let t = (name_w / 20.0).clamp(0.0, 1.0);
                let gap = 5.0 * t;
                let shift = -9.0 * (1.0 - t);
                ui.spacing_mut().item_spacing.x = gap;
                let content_w = (row_w - name_w - SPLIT_HANDLE_W - rest).max(32.0);
                let name_id = ui.make_persistent_id(("auto_name", it.id.as_str()));
                let content_id = ui.make_persistent_id(("auto_content", it.id.as_str()));
                if focus {
                    ui.memory_mut(|m| m.request_focus(content_id));
                }
                if inline_field(
                    ui,
                    name_id,
                    &mut it.name,
                    "",
                    name_w,
                    egui::FontId::proportional(12.0),
                    "名称（可选）",
                ) {
                    act.edited = true;
                }
                handle_resp = Some(split_handle(
                    ui,
                    ui.make_persistent_id(("auto_split", it.id.as_str())),
                    name_pref,
                    MIN_NAME_COL_W,
                    max_name,
                    60.0,
                    shift,
                ));
                if inline_field(
                    ui,
                    content_id,
                    &mut it.content,
                    "发送内容",
                    content_w,
                    theme::font_mono(11.5),
                    "发送内容",
                ) {
                    act.edited = true;
                }
                if centered_cell(ui, interval_w, |ui| {
                    ui.add(
                        egui::DragValue::new(&mut it.interval_ms)
                            .range(10..=getlog_core::autosend::MAX_INTERVAL_MS)
                            .speed(10.0),
                    )
                })
                .on_hover_text("发送间隔（ms）")
                .changed()
                {
                    act.edited = true;
                }
                if centered_cell(ui, 30.0, |ui| {
                    ui.add(
                        egui::DragValue::new(&mut it.repeat)
                            .range(0..=999_999)
                            .speed(1.0),
                    )
                })
                .on_hover_text("发送次数（0 表示不限次数）")
                .changed()
                {
                    act.edited = true;
                }
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("发送")
                                .size(11.0)
                                .strong()
                                .color(theme::PRIMARY_DARK),
                        )
                        .fill(theme::PRIMARY_SOFT)
                        .corner_radius(6)
                        .min_size(egui::vec2(34.0, 24.0)),
                    )
                    .on_hover_text("立即发送该指令")
                    .clicked()
                {
                    act.send = true;
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("×").size(13.0))
                            .frame(false)
                            .min_size(egui::vec2(16.0, 22.0)),
                    )
                    .on_hover_text("删除")
                    .clicked()
                {
                    act.delete = true;
                }
            },
        );
    });
    if focus {
        ui.scroll_to_rect(frame.response.rect, Some(Align::Center));
    }
    let over_handle = handle_resp
        .as_ref()
        .is_some_and(|r| r.hovered() || r.dragged() || r.double_clicked());
    if !over_handle && row_double_clicked(ui, frame.response.rect) && !act.send && !act.delete {
        act.open_edit = true;
    }
    act
}

/// 过滤器单条：每条一个独立圆角卡片，关键词按字色/填充色展示
fn filter_row_ui(
    ui: &mut egui::Ui,
    r: &mut getlog_core::config::HighlightRule,
    name_pref: &mut f32,
) -> RowAction {
    let mut act = RowAction::default();
    let mut handle_resp: Option<egui::Response> = None;
    let frame = theme::item_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), ROW_CONTENT_H),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                if ui.checkbox(&mut r.enabled, "").changed() {
                    act.edited = true;
                }
                // 行内固定留给勾选框、删除按钮与间距的宽度，避免窄栏时把卡片撑出边界
                let row_w = ui.available_width();
                let max_name =
                    (row_w - 18.0 - SPLIT_HANDLE_W - 40.0 - 18.0 - 15.0).max(MIN_NAME_COL_W);
                let name_w = (*name_pref).clamp(MIN_NAME_COL_W, max_name);
                let t = (name_w / 20.0).clamp(0.0, 1.0);
                let gap = 5.0 * t;
                let shift = -9.0 * (1.0 - t);
                ui.spacing_mut().item_spacing.x = gap;
                let name_id = ui.make_persistent_id(("filter_name", r.id.as_str()));
                if inline_field(
                    ui,
                    name_id,
                    &mut r.name,
                    "",
                    name_w,
                    egui::FontId::proportional(12.0),
                    "名称（可选）",
                ) {
                    act.edited = true;
                }
                handle_resp = Some(split_handle(
                    ui,
                    ui.make_persistent_id(("filter_split", r.id.as_str())),
                    name_pref,
                    MIN_NAME_COL_W,
                    max_name,
                    78.0,
                    shift,
                ));
                // 关键词色块：直接按设置的字色与填充色展示，点击可编辑
                let kw = if r.keyword.is_empty() {
                    "关键词"
                } else {
                    &r.keyword
                };
                let fg = theme::parse_hex_color(&r.color).unwrap_or(theme::TEXT);
                let bg = theme::parse_hex_color(&r.background).unwrap_or(theme::SURFACE_HIGH);
                let galley =
                    ui.painter()
                        .layout_no_wrap(kw.to_string(), theme::font_mono(11.5), fg);
                let max_kw_w = (row_w - 18.0 - name_w - SPLIT_HANDLE_W - 18.0 - 15.0).max(40.0);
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
            },
        );
    });
    let over_handle = handle_resp
        .as_ref()
        .is_some_and(|r| r.hovered() || r.dragged() || r.double_clicked());
    if !over_handle && row_double_clicked(ui, frame.response.rect) && !act.delete {
        act.open = true;
    }
    act
}

/// 让编译器知道 AutoSendItem 在本模块导入（避免未使用警告时可直接移除）
#[allow(dead_code)]
fn _auto_item_type_hint(_: &AutoSendItem) {}
