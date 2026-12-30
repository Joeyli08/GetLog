//! 左栏：串口参数（可收起）

use egui::{Align, Color32, CursorIcon, Layout, Margin, RichText, Sense, Shape, Stroke};
use getlog_core::config::ConfigPatch;
use getlog_core::models::{DataBits, FlowControl, LineEnding, Parity, SendFormat, StopBits};

use super::{GetLogApp, LEFT_DEFAULT_WIDTH, LEFT_MIN_WIDTH};
use crate::theme;

impl GetLogApp {
    pub fn ui_left(&mut self, ctx: &egui::Context) {
        // 收起后完全隐藏（展开请用顶部「串口」按钮）
        if self.left_collapsed {
            return;
        }
        let screen_w = ctx.screen_rect().width();
        self.left_width = self.left_width.clamp(LEFT_MIN_WIDTH, self.max_left_width(screen_w));
        let side = egui::SidePanel::left("left_panel")
            .resizable(false)
            .exact_width(self.left_width)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.inner_margin(Margin {
                left: 10,
                right: 0,
                top: 0,
                bottom: 10,
            }));
        side.show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::CARD)
                .corner_radius(egui::CornerRadius { nw: 0, ne: 0, sw: 15, se: 0 })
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
                        ui.horizontal(|ui| {
                            ui.add_sized([48.0, 22.0], egui::Label::new(RichText::new("串口号").size(12.0).color(theme::MUTED)));
                            let cur = if self.status.connected {
                                self.status.port.clone().unwrap_or_default()
                            } else if !self.selected_port.is_empty() {
                                self.selected_port.clone()
                            } else {
                                self.config.port.name.clone()
                            };
                            let mut ports = self.ports.clone();
                            if !cur.is_empty() && !ports.iter().any(|p| p.name == cur) {
                                ports.insert(0, getlog_core::models::PortInfo {
                                    name: cur.clone(),
                                    friendly_name: Some("当前连接".into()),
                                    manufacturer: None,
                                    serial_number: None,
                                    vid_pid: None,
                                    port_type: "Connected".into(),
                                });
                            }
                            let selected_text = if cur.is_empty() { "暂无串口".to_string() } else { cur.clone() };
                            egui::ComboBox::from_id_salt("port_combo")
                                .width(full_w - 56.0)
                                .selected_text(selected_text)
                                .show_ui(ui, |ui| {
                                    for p in &ports {
                                        let desc = [p.friendly_name.clone(), Some(p.port_type.clone())]
                                            .into_iter()
                                            .flatten()
                                            .filter(|s| !s.is_empty())
                                            .collect::<Vec<_>>()
                                            .join(" · ");
                                        let text = if desc.is_empty() || desc == "Connected" {
                                            p.name.clone()
                                        } else {
                                            format!("{} · {}", p.name, desc)
                                        };
                                        if ui.selectable_label(self.selected_port == p.name, text).clicked() {
                                            self.selected_port = p.name.clone();
                                            let mut ps = self.config.port.clone();
                                            ps.name = p.name.clone();
                                            self.apply_patch(ConfigPatch { port: Some(ps), ..Default::default() });
                                        }
                                    }
                                });
                        });

                        // 波特率：双击数字或点「自定义…」都直接在右侧数字框内输入，不再弹出独立窗口
                        ui.horizontal(|ui| {
                            ui.add_sized([48.0, 22.0], egui::Label::new(RichText::new("波特率").size(12.0).color(theme::MUTED)));
                            let cur = self.config.port.baud_rate;
                            let combo_w = full_w - 56.0;
                            let edit_w = combo_w - 24.0;
                            let resp = ui.add_sized(
                                [edit_w, 22.0],
                                egui::TextEdit::singleline(&mut self.baud_text)
                                    .font(theme::font_mono(12.5))
                                    .margin(Margin::symmetric(5, 3)),
                            );
                            let edit_id = resp.id;
                            if resp.double_clicked() {
                                resp.request_focus();
                            }
                            let try_commit = (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                || (!resp.has_focus() && self.baud_text.trim() != cur.to_string());
                            if try_commit {
                                match self.baud_text.trim().parse::<u32>() {
                                    Ok(n) if (300..=4_000_000).contains(&n) => {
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
                            let arrow = egui::Button::new("")
                                .frame(false)
                                .min_size(egui::vec2(24.0, 22.0));
                            let arrow_resp = egui::menu::menu_custom_button(ui, arrow, |ui| {
                                ui.set_min_width(combo_w);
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
                            ui.painter().add(Shape::convex_polygon(
                                vec![
                                    egui::pos2(ar.center().x - 4.0, ar.center().y - 1.0),
                                    egui::pos2(ar.center().x + 4.0, ar.center().y - 1.0),
                                    egui::pos2(ar.center().x, ar.center().y + 3.0),
                                ],
                                theme::MUTED,
                                Stroke::NONE,
                            ));
                        });

                        // 打开/关闭串口
                        ui.add_space(2.0);
                        let connected = self.status.connected;
                        let btn = egui::Button::new(
                            RichText::new(if connected { "关闭串口" } else { "打开串口" })
                                .size(13.0)
                                .strong()
                                .color(if connected { theme::MUTED } else { Color32::WHITE }),
                        )
                        .fill(if connected { theme::SURFACE_HIGH } else { theme::PRIMARY })
                        .min_size(egui::vec2(full_w, 32.0));
                        if ui.add(btn).clicked() {
                            self.connect_or_disconnect();
                        }

                        // 数据位 / 停止位 / 校验位 / 流控
                        ui.add_space(2.0);
                        let col_w = (full_w - 8.0) / 2.0;
                        let p = self.config.port.clone();
                        let mut new_p = p.clone();
                        ui.horizontal(|ui| {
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
                        ui.horizontal(|ui| {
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

            // 右侧细分隔线：不显示任何按钮，鼠标移到线上即可拖动调整宽度，双击复位
            let rect = ui.max_rect();
            let handle = egui::Rect::from_min_max(
                egui::pos2(rect.right() - 6.0, rect.top()),
                egui::pos2(rect.right(), rect.bottom()),
            );
            let resp = ui
                .interact(handle, ui.id().with("left_resize"), Sense::click_and_drag())
                .on_hover_cursor(CursorIcon::ResizeHorizontal);
            if resp.dragged() {
                let max_w = self.max_left_width(screen_w);
                self.left_width = (self.left_width + resp.drag_delta().x).clamp(LEFT_MIN_WIDTH, max_w);
            }
            if resp.double_clicked() {
                self.left_width = LEFT_DEFAULT_WIDTH;
            }
            let active = resp.hovered() || resp.dragged();
            let x = rect.right() - 0.5;
            ui.painter().line_segment(
                [egui::pos2(x, rect.top() + 8.0), egui::pos2(x, rect.bottom() - 8.0)],
                Stroke::new(1.0_f32, if active { theme::PRIMARY } else { theme::LINE }),
            );
            resp.on_hover_text("拖动调整「串口参数」栏宽度，双击恢复默认").clicked();
        });
    }
}
