//! 左栏：串口参数（可收起）

use egui::{Align, Color32, CursorIcon, Layout, Margin, RichText, Sense, Shape, Stroke};
use getlog_core::config::ConfigPatch;
use getlog_core::models::{DataBits, FlowControl, LineEnding, Parity, SendFormat, StopBits};

use super::{GetLogApp, LEFT_DEFAULT_WIDTH, LEFT_MIN_WIDTH, PANEL_GAP, WINDOW_PAD};
use crate::theme;

/// 左栏串口号 / 波特率输入框的灰底样式（圆角 6、无描边）
const FIELD_BG: Color32 = Color32::from_rgb(0xE6, 0xE6, 0xE6);
const FIELD_BG_HOVER: Color32 = Color32::from_rgb(0xDC, 0xDC, 0xDC);
const FIELD_H: f32 = 28.0;

/// 左栏字段标签占位：先占住左侧宽度，等右侧输入框绘制完成后再按输入框中心线绘制文字
fn label_slot(ui: &mut egui::Ui, width: f32, height: f32) -> egui::Rect {
    ui.allocate_exact_size(egui::vec2(width, height), Sense::hover())
        .0
}

/// 在已占位的标签区域内绘制文字，并按控件文字中心线垂直居中
fn paint_label(ui: &egui::Ui, slot: egui::Rect, text: &str, center_y: f32) {
    let font = egui::FontId::proportional(12.5);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, theme::MUTED);
    ui.painter().galley(
        egui::pos2(slot.left(), center_y - galley.size().y / 2.0),
        galley,
        theme::MUTED,
    );
}

fn style_gray_field(ui: &mut egui::Ui) {
    let w = &mut ui.visuals_mut().widgets;
    w.inactive.weak_bg_fill = FIELD_BG;
    w.inactive.bg_fill = FIELD_BG;
    w.inactive.bg_stroke = Stroke::NONE;
    w.inactive.corner_radius = egui::CornerRadius::same(6);
    w.hovered.weak_bg_fill = FIELD_BG_HOVER;
    w.hovered.bg_fill = FIELD_BG_HOVER;
    w.hovered.bg_stroke = Stroke::NONE;
    w.hovered.corner_radius = egui::CornerRadius::same(6);
    w.active.weak_bg_fill = FIELD_BG_HOVER;
    w.active.bg_fill = FIELD_BG_HOVER;
    w.active.bg_stroke = Stroke::NONE;
    w.active.corner_radius = egui::CornerRadius::same(6);
    w.open.weak_bg_fill = FIELD_BG;
    w.open.bg_fill = FIELD_BG;
    w.open.bg_stroke = Stroke::NONE;
    w.open.corner_radius = egui::CornerRadius::same(6);
}

impl GetLogApp {
    pub fn ui_left(&mut self, ctx: &egui::Context) {
        // 用户收起或窗口过窄自动让位时完全隐藏
        if self.left_collapsed || !self.show_left_panel {
            self.left_handle_rect = None;
            return;
        }
        let screen_w = ctx.screen_rect().width();
        self.left_width = self
            .left_width
            .clamp(LEFT_MIN_WIDTH, self.max_left_width(screen_w));
        let side = egui::SidePanel::left("left_panel")
            .resizable(false)
            .exact_width(self.left_width)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.inner_margin(Margin {
                left: WINDOW_PAD as i8,
                right: 0,
                top: 0,
                bottom: WINDOW_PAD as i8,
            }));
        side.show(ctx, |ui| {
            let card_w = (ui.available_width() - PANEL_GAP).max(0.0);
            let card_h = ui.available_height();
            ui.allocate_ui_with_layout(egui::vec2(card_w, card_h), Layout::top_down(Align::Min), |ui| {
            theme::panel_frame()
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_min_height(ui.available_height());
                    // 标题
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("串口参数").size(13.5).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let btn = egui::Button::new("‹").frame(false).min_size(egui::vec2(24.0, 22.0));
                            if ui.add(btn).on_hover_text("收起串口参数").clicked() {
                                self.left_collapsed = true;
                            }
                        });
                    });
                    ui.add_space(8.0);

                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        // 串口设置：独立圆角矩形框
                        theme::section_frame().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new("串口设置").size(12.0).strong().color(theme::MUTED));
                            ui.add_space(4.0);

                            let full_w = ui.available_width();
                        // 串口号
                        ui.allocate_ui_with_layout(
                            egui::vec2(full_w, FIELD_H),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                            let label_slot = label_slot(ui, 48.0, FIELD_H);
                            let cur_text = if self.status.connected {
                                self.status.port.as_deref().unwrap_or("")
                            } else if !self.selected_port.is_empty() {
                                self.selected_port.as_str()
                            } else {
                                self.config.port.name.as_str()
                            };
                            let selected_text = if cur_text.is_empty() {
                                "暂无串口".to_string()
                            } else {
                                cur_text.to_string()
                            };
                            let combo_resp = ui.scope(|ui| {
                                style_gray_field(ui);
                                // 与下方波特率输入框保持相同的左右内边距与字体，框内文字左侧留白一致
                                ui.spacing_mut().button_padding = egui::vec2(8.0, 5.0);
                                egui::ComboBox::from_id_salt("port_combo")
                                    .width(full_w - 56.0)
                                    .selected_text(
                                        RichText::new(selected_text)
                                            .size(12.5)
                                            .color(theme::TEXT),
                                    )
                                    .show_ui(ui, |ui| {
                                        // 下拉内容仅在展开时构建，避免每帧克隆整份端口列表
                                        let cur = if self.status.connected {
                                            self.status.port.clone().unwrap_or_default()
                                        } else if !self.selected_port.is_empty() {
                                            self.selected_port.clone()
                                        } else {
                                            self.config.port.name.clone()
                                        };
                                        let mut picked: Option<String> = None;
                                        if !cur.is_empty() && !self.ports.iter().any(|p| p.name == cur) {
                                            let label = format!("{} · 当前连接", cur);
                                            if ui.selectable_label(self.selected_port == cur, label).clicked() {
                                                picked = Some(cur.clone());
                                            }
                                        }
                                        for p in &self.ports {
                                            let desc = match (p.friendly_name.as_deref(), p.port_type.as_str()) {
                                                (Some(f), t) if !f.is_empty() && !t.is_empty() => format!("{f} · {t}"),
                                                (Some(f), _) if !f.is_empty() => f.to_string(),
                                                (_, t) => t.to_string(),
                                            };
                                            let text = if desc.is_empty() || desc == "Connected" {
                                                p.name.clone()
                                            } else {
                                                format!("{} · {}", p.name, desc)
                                            };
                                            if ui.selectable_label(self.selected_port == p.name, text).clicked() {
                                                picked = Some(p.name.clone());
                                            }
                                        }
                                        if let Some(name) = picked {
                                            self.selected_port = name.clone();
                                            let mut ps = self.config.port.clone();
                                            ps.name = name;
                                            self.apply_patch(ConfigPatch { port: Some(ps), ..Default::default() });
                                        }
                                    })
                                    .response
                            });
                            paint_label(ui, label_slot, "串口号", combo_resp.inner.rect.center().y);
                        });

                        // 波特率：与上方串口号一致的灰底圆角框，数字可直接编辑，右侧箭头展开预设
                        ui.allocate_ui_with_layout(
                            egui::vec2(full_w, FIELD_H),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                            let label_slot = label_slot(ui, 48.0, FIELD_H);
                            let cur = self.config.port.baud_rate;
                            let box_w = (full_w - 56.0).max(80.0);
                            let frame_resp = egui::Frame::new()
                                .fill(FIELD_BG)
                                .corner_radius(egui::CornerRadius::same(6))
                                .inner_margin(Margin { left: 7, right: 1, top: 0, bottom: 0 })
                                .show(ui, |ui| {
                                    ui.set_width(box_w - 8.0);
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 0.0;
                                        let edit_w = (box_w - 8.0 - 26.0).max(20.0);
                                        let resp = ui.add_sized(
                                            [edit_w, FIELD_H],
                                            egui::TextEdit::singleline(&mut self.baud_text)
                                                .frame(false)
                                                .margin(Margin::symmetric(0, 0))
                                                .vertical_align(Align::Center)
                                                .font(egui::FontId::proportional(12.5)),
                                        );
                                        let edit_id = resp.id;
                                        if resp.double_clicked() {
                                            resp.request_focus();
                                        }
                                        let parsed = self.baud_text.trim().parse::<u32>().ok();
                                        let try_commit = (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                            || (!resp.has_focus() && parsed != Some(cur));
                                        if try_commit {
                                            match parsed {
                                                Some(n) if (300..=4_000_000).contains(&n) => {
                                                    if n != cur {
                                                        let mut ps = self.config.port.clone();
                                                        ps.baud_rate = n;
                                                        self.apply_patch(ConfigPatch { port: Some(ps), ..Default::default() });
                                                    }
                                                    self.baud_text = n.to_string();
                                                }
                                                _ => {
                                                    self.baud_text = cur.to_string();
                                                    self.toast("波特率须在 300 ~ 4000000 之间");
                                                }
                                            }
                                        }
                                        let arrow_btn = egui::Button::new("")
                                            .frame(false)
                                            .min_size(egui::vec2(26.0, FIELD_H));
                                        let arrow_resp = egui::menu::menu_custom_button(ui, arrow_btn, |ui| {
                                            ui.set_min_width(box_w);
                                            let mut rates = self.baud_rates.clone();
                                            if !rates.contains(&cur) {
                                                rates.push(cur);
                                                rates.sort_unstable();
                                            }
                                            for r in rates {
                                                if ui.selectable_label(cur == r, r.to_string()).clicked() {
                                                    let mut ps = self.config.port.clone();
                                                    ps.baud_rate = r;
                                                    self.apply_patch(ConfigPatch { port: Some(ps), ..Default::default() });
                                                    self.baud_text = r.to_string();
                                                }
                                            }
                                            ui.separator();
                                            if ui.selectable_label(false, "自定义…").clicked() {
                                                self.baud_text = cur.to_string();
                                                ui.memory_mut(|m| m.request_focus(edit_id));
                                            }
                                        });
                                        let ar = arrow_resp.response.rect;
                                        if arrow_resp.response.hovered() {
                                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                        }
                                        ui.painter().add(Shape::convex_polygon(
                                            vec![
                                                egui::pos2(ar.center().x - 4.5, ar.center().y - 1.5),
                                                egui::pos2(ar.center().x + 4.5, ar.center().y - 1.5),
                                                egui::pos2(ar.center().x, ar.center().y + 3.5),
                                            ],
                                            theme::TEXT,
                                            Stroke::NONE,
                                        ));
                                    });
                                });
                            paint_label(ui, label_slot, "波特率", frame_resp.response.rect.center().y);
                        });

                        // 打开/关闭串口（自动重连期间点击可停止重连）
                        ui.add_space(2.0);
                        let connected = self.status.connected;
                        let reconnecting = self.status.reconnecting && !connected;
                        let (btn_label, btn_bg, btn_fg) = if connected {
                            ("关闭串口", theme::SURFACE_HIGH, theme::MUTED)
                        } else if reconnecting {
                            ("停止重连", theme::WARN_BG, theme::WARN_FG)
                        } else {
                            ("打开串口", theme::PRIMARY, Color32::WHITE)
                        };
                        // 与右侧「发送」按钮一致的样式：固定宽度不随左栏宽度拉伸，文字在框内居中
                        let mut port_clicked = false;
                        ui.allocate_ui_with_layout(
                            egui::vec2(78.0, 31.0),
                            Layout::top_down(Align::Center),
                            |ui| {
                                let btn = egui::Button::new(
                                    RichText::new(btn_label).size(13.0).strong().color(btn_fg),
                                )
                                .fill(btn_bg)
                                .corner_radius(6)
                                .wrap_mode(egui::TextWrapMode::Extend)
                                .min_size(egui::vec2(78.0, 31.0));
                                if ui.add(btn).on_hover_text("打开或关闭串口连接").clicked() {
                                    port_clicked = true;
                                }
                            },
                        );
                        if port_clicked {
                            self.connect_or_disconnect();
                        }
                        let mut auto_reconnect = self.config.port.auto_reconnect;
                        if ui
                            .checkbox(&mut auto_reconnect, RichText::new("断线自动重连").size(11.5))
                            .on_hover_text("串口意外断开或设备拔出后，按退避间隔自动尝试重新连接")
                            .changed()
                        {
                            let mut ps = self.config.port.clone();
                            ps.auto_reconnect = auto_reconnect;
                            self.apply_patch(ConfigPatch { port: Some(ps), ..Default::default() });
                        }

                        // 数据位 / 停止位 / 校验位 / 流控
                        ui.add_space(2.0);
                        let col_w = (full_w - 8.0) / 2.0;
                        let p = self.config.port.clone();
                        let mut new_p = p.clone();
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), 44.0),
                            Layout::left_to_right(Align::Min),
                            |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.allocate_ui_with_layout(egui::vec2(col_w, 44.0), Layout::top_down(Align::Min), |ui| {
                                ui.label(RichText::new("数据位").size(11.0).color(theme::MUTED));
                                egui::ComboBox::from_id_salt("bits_combo")
                                    .width(col_w - 4.0)
                                    .selected_text(format!("{}", u8::from(new_p.data_bits)))
                                    .show_ui(ui, |ui| {
                                        for (label, v) in [("5", DataBits::Five), ("6", DataBits::Six), ("7", DataBits::Seven), ("8", DataBits::Eight)] {
                                            ui.selectable_value(&mut new_p.data_bits, v, label);
                                        }
                                    });
                            });
                            ui.allocate_ui_with_layout(egui::vec2(col_w, 44.0), Layout::top_down(Align::Min), |ui| {
                                ui.label(RichText::new("停止位").size(11.0).color(theme::MUTED));
                                egui::ComboBox::from_id_salt("stop_combo")
                                    .width(col_w - 4.0)
                                    .selected_text(match new_p.stop_bits {
                                        StopBits::One => "1",
                                        StopBits::OnePointFive => "1.5",
                                        StopBits::Two => "2",
                                    })
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut new_p.stop_bits, StopBits::One, "1");
                                        ui.selectable_value(&mut new_p.stop_bits, StopBits::OnePointFive, "1.5");
                                        ui.selectable_value(&mut new_p.stop_bits, StopBits::Two, "2");
                                    });
                            });
                        });
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), 44.0),
                            Layout::left_to_right(Align::Min),
                            |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.allocate_ui_with_layout(egui::vec2(col_w, 44.0), Layout::top_down(Align::Min), |ui| {
                                ui.label(RichText::new("校验位").size(11.0).color(theme::MUTED));
                                egui::ComboBox::from_id_salt("parity_combo")
                                    .width(col_w - 4.0)
                                    .selected_text(match new_p.parity {
                                        Parity::None => "无",
                                        Parity::Odd => "奇",
                                        Parity::Even => "偶",
                                    })
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut new_p.parity, Parity::None, "无");
                                        ui.selectable_value(&mut new_p.parity, Parity::Odd, "奇");
                                        ui.selectable_value(&mut new_p.parity, Parity::Even, "偶");
                                    });
                            });
                            ui.allocate_ui_with_layout(egui::vec2(col_w, 44.0), Layout::top_down(Align::Min), |ui| {
                                ui.label(RichText::new("流控").size(11.0).color(theme::MUTED));
                                egui::ComboBox::from_id_salt("flow_combo")
                                    .width(col_w - 4.0)
                                    .selected_text(match new_p.flow_control {
                                        FlowControl::None => "无",
                                        FlowControl::Hardware => "RTS/CTS",
                                        FlowControl::Software => "XON/XOFF",
                                    })
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut new_p.flow_control, FlowControl::None, "无");
                                        ui.selectable_value(&mut new_p.flow_control, FlowControl::Hardware, "RTS/CTS");
                                        ui.selectable_value(&mut new_p.flow_control, FlowControl::Software, "XON/XOFF");
                                    });
                            });
                        });
                        if new_p != p {
                            self.apply_patch(ConfigPatch { port: Some(new_p), ..Default::default() });
                        }

                        });
                        ui.add_space(8.0);

                        // 发送设置：独立圆角矩形框
                        theme::section_frame().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new("发送设置").size(12.0).strong().color(theme::MUTED));
                            ui.add_space(4.0);
                            let mut new_send = self.config.send.clone();
                        let mut send_changed = false;
                        let mut crlf = new_send.line_ending != LineEnding::None;
                        if ui.checkbox(&mut crlf, "\\r\\n").changed() {
                            new_send.line_ending = if crlf { LineEnding::CrLf } else { LineEnding::None };
                            send_changed = true;
                        }
                        let mut hex_send = new_send.format == SendFormat::Hex;
                        if ui.checkbox(&mut hex_send, "HEX").changed() {
                            new_send.format = if hex_send { SendFormat::Hex } else { SendFormat::Text };
                            send_changed = true;
                        }
                        if send_changed {
                            self.apply_patch(ConfigPatch { send: Some(new_send), ..Default::default() });
                        }
                        ui.checkbox(&mut self.clear_before_send, "Clear + Send");

                        let mut hide_tx = !self.config.display.show_echo;
                        if ui.checkbox(&mut hide_tx, "Hide Sent").changed() {
                            let mut d = self.config.display.clone();
                            d.show_echo = !hide_tx;
                            self.apply_patch(ConfigPatch { display: Some(d), ..Default::default() });
                        }
                        });
                    });
                });
            });

            // 记录卡片间隙中拖拽调宽手柄的矩形，实际交互放到顶层覆盖层处理，
            // 避免左栏收窄后内容最小宽度把交互矩形挤出裁剪区、导致鼠标拖不动
            let rect = ui.max_rect();
            let handle = egui::Rect::from_min_max(
                egui::pos2(rect.right() - PANEL_GAP - 3.0, rect.top()),
                egui::pos2(rect.right(), rect.bottom()),
            );
            self.left_handle_rect = Some(handle);
        });
    }

    /// 左栏宽度拖拽手柄：以无裁剪的透明覆盖层注册在面板之上，保证窄宽度下依然可拖动
    pub fn ui_left_resize(&mut self, ctx: &egui::Context) {
        if self.left_collapsed || !self.show_left_panel {
            return;
        }
        let Some(handle) = self.left_handle_rect else {
            return;
        };
        let screen_w = ctx.screen_rect().width();
        egui::Area::new(egui::Id::new("left_resize_overlay"))
            .order(egui::Order::Middle)
            .fixed_pos(handle.min)
            .movable(false)
            .interactable(true)
            .constrain(false)
            .show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(handle.size(), Sense::click_and_drag());
                let resp = resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
                if resp.dragged() {
                    let max_w = self.max_left_width(screen_w);
                    self.left_width =
                        (self.left_width + resp.drag_delta().x).clamp(LEFT_MIN_WIDTH, max_w);
                }
                if resp.double_clicked() {
                    self.left_width = LEFT_DEFAULT_WIDTH;
                }
                resp.on_hover_text("拖动调整「串口参数」栏宽度，双击恢复默认")
                    .clicked();
            });
    }
}
