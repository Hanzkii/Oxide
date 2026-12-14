use crate::commands::workspace::WorkspaceFileEntry;
use crate::gui::state::*;
use crate::gui::theme::*;
use crate::hardware::HardwareSpecs;
use crate::orchestrator::SubagentRunState;
use eframe::egui::{
    self, Align, Color32, Frame, Layout, Margin, Pos2, Rounding, ScrollArea, Stroke, Ui, Vec2,
};
use std::path::Path;

pub const MAX_PREVIEW_BYTES: u64 = 512 * 1024; // 512 KB

/// Actions emitted by the left sidebar for `mod.rs` to handle
#[derive(Debug, Clone, Default)]
pub struct LeftSidebarActions {
    pub new_conversation: bool,
    pub open_model_hub: bool,
    pub toggle_terminal: bool,
    pub open_settings: bool,
    pub project_changed: bool,
    pub open_folder_clicked: bool,
    pub refresh_files_clicked: bool,
    pub open_files_tab: bool,
}

/// Reads a file for GUI preview bounded to 512 KB to avoid excessive memory allocation
pub fn read_file_preview(path: &Path) -> Option<String> {
    use std::io::Read;
    let metadata = std::fs::metadata(path).ok()?;
    let file_size = metadata.len();
    let mut file = std::fs::File::open(path).ok()?;
    let read_limit = file_size.min(MAX_PREVIEW_BYTES) as usize;
    let mut buffer = vec![0u8; read_limit];
    file.read_exact(&mut buffer).ok()?;

    let mut content = String::from_utf8_lossy(&buffer).to_string();
    if file_size > MAX_PREVIEW_BYTES {
        content.push_str(&format!(
            "\n\n[... Truncated: showing first 512 KB of {:.1} MB ...]",
            file_size as f64 / (1024.0 * 1024.0)
        ));
    }
    Some(content)
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0_f32, 1.0_f32);
    Color32::from_rgba_premultiplied(
        egui::lerp((a.r() as f32)..=(b.r() as f32), t).round() as u8,
        egui::lerp((a.g() as f32)..=(b.g() as f32), t).round() as u8,
        egui::lerp((a.b() as f32)..=(b.b() as f32), t).round() as u8,
        egui::lerp((a.a() as f32)..=(b.a() as f32), t).round() as u8,
    )
}

pub struct SidebarsView;

impl SidebarsView {
    /// Renders the Left Sidebar (+ New Conversation, Projects, Conversations, Files, Settings)
    pub fn render_left_sidebar(
        ui: &mut Ui,
        sidebar_state: &mut SidebarState,
        current_view: MainView,
        workspace_path: &mut String,
        files: &[WorkspaceFileEntry],
        selected_file_path: &mut Option<String>,
        selected_file_content: &mut Option<String>,
        sessions_file: &mut StudioSessionsFile,
        conversation_history: &mut Vec<ConversationTurn>,
        active_conv_id: &mut Option<String>,
        actions: &mut LeftSidebarActions,
    ) {
        Frame::none()
            .fill(BG_PANEL)
            .inner_margin(Margin::symmetric(8.0_f32, 8.0_f32))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    // Top row: Brand + Collapse toggle
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Oxide Studio")
                                .strong()
                                .color(TEXT_PRIMARY)
                                .size(14.0_f32),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let collapse_btn = egui::Button::new(
                                egui::RichText::new("<<").color(TEXT_MUTED).size(12.0_f32),
                            )
                            .frame(false);
                            if ui
                                .add(collapse_btn)
                                .on_hover_text("Collapse Sidebar")
                                .clicked()
                            {
                                sidebar_state.left_collapsed = true;
                            }
                        });
                    });

                    ui.add_space(10.0_f32);

                    // Top primary action: + New Conversation
                    let new_conv_btn = egui::Button::new(
                        egui::RichText::new("+ New Conversation")
                            .color(TEXT_PRIMARY)
                            .size(14.0_f32),
                    )
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0_f32, BORDER_LIGHT))
                    .rounding(Rounding::same(8.0_f32))
                    .min_size(Vec2::new(ui.available_width(), 34.0_f32));

                    if ui.add(new_conv_btn).clicked() {
                        Self::start_new_conversation(
                            sessions_file,
                            conversation_history,
                            active_conv_id,
                        );
                        actions.new_conversation = true;
                    }

                    ui.add_space(12.0_f32);

                    // Reserve space at bottom for Settings footer
                    let footer_height = 44.0_f32;
                    let scroll_height = (ui.available_height() - footer_height).max(120.0_f32);

                    ScrollArea::vertical()
                        .id_salt("left_sidebar_scroll")
                        .max_height(scroll_height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            // Projects section
                            Self::render_projects_section(
                                ui,
                                sidebar_state,
                                workspace_path,
                                sessions_file,
                                actions,
                            );

                            ui.add_space(14.0_f32);

                            // Conversations section
                            Self::render_conversations_section(
                                ui,
                                sessions_file,
                                conversation_history,
                                active_conv_id,
                                actions,
                            );

                            ui.add_space(14.0_f32);

                            // Collapsible Files section
                            Self::render_collapsible_files_section(
                                ui,
                                workspace_path,
                                files,
                                selected_file_path,
                                selected_file_content,
                                actions,
                            );
                        });

                    // Bottom-pinned footer: Settings
                    ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                        ui.add_space(2.0_f32);
                        if Self::settings_nav_row(ui, current_view == MainView::Settings) {
                            actions.open_settings = true;
                        }
                        ui.add_space(4.0_f32);
                        Self::hairline_divider(ui);
                    });
                });
            });

        Self::render_delete_confirmation_modal(
            ui.ctx(),
            workspace_path,
            sessions_file,
            conversation_history,
            active_conv_id,
            actions,
        );
    }

    fn settings_nav_row(ui: &mut Ui, is_active: bool) -> bool {
        let width = ui.available_width();
        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new(width, 32.0_f32), egui::Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        let painter = ui.painter();
        if is_active {
            painter.rect(
                rect,
                Rounding::same(6.0_f32),
                BG_CARD_HOVER,
                Stroke::new(1.0_f32, BORDER_LIGHT),
            );
        } else if resp.hovered() {
            painter.rect_filled(rect, Rounding::same(6.0_f32), BG_CARD_HOVER);
        }

        let icon_color = if is_active || resp.hovered() {
            TEXT_PRIMARY
        } else {
            TEXT_MUTED
        };
        let icon_rect = egui::Rect::from_center_size(
            Pos2::new(rect.left() + 14.0_f32, rect.center().y),
            Vec2::splat(15.0_f32),
        );
        draw_icon_gear(painter, icon_rect, icon_color);

        let text_color = if is_active || resp.hovered() {
            TEXT_PRIMARY
        } else {
            TEXT_SECONDARY
        };
        painter.text(
            Pos2::new(rect.left() + 28.0_f32, rect.center().y),
            egui::Align2::LEFT_CENTER,
            "Settings",
            egui::FontId::proportional(14.0_f32),
            text_color,
        );

        resp.clicked()
    }

    fn header_add_button(ui: &mut Ui, tooltip: &str) -> bool {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0_f32), egui::Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            ui.painter()
                .rect_filled(rect, Rounding::same(6.0_f32), BG_CARD_HOVER);
        }
        let icon_color = if resp.hovered() {
            TEXT_PRIMARY
        } else {
            TEXT_MUTED
        };
        draw_icon_plus(ui.painter(), rect.shrink(4.0_f32), icon_color);
        resp.on_hover_text(tooltip).clicked()
    }

    fn row_delete_button(ui: &mut Ui, visibility_t: f32, tooltip: &str) -> bool {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0_f32), egui::Sense::click());
        if visibility_t <= 0.02_f32 {
            return false;
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            ui.painter().rect_filled(
                rect,
                Rounding::same(5.0_f32),
                Color32::from_rgba_premultiplied(ACCENT_RED.r(), ACCENT_RED.g(), ACCENT_RED.b(), 40)
                    .gamma_multiply(visibility_t),
            );
        }
        let base_color = if resp.hovered() {
            ACCENT_RED
        } else {
            TEXT_MUTED
        };
        let color = base_color.gamma_multiply(visibility_t);
        let c = rect.center();
        let d = 4.0_f32;
        let stroke = Stroke::new(1.5_f32, color);
        ui.painter()
            .line_segment([Pos2::new(c.x - d, c.y - d), Pos2::new(c.x + d, c.y + d)], stroke);
        ui.painter()
            .line_segment([Pos2::new(c.x + d, c.y - d), Pos2::new(c.x - d, c.y + d)], stroke);
        resp.on_hover_text(tooltip).clicked()
    }

    fn draw_icon_message_bubble(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
        let s = rect.width().min(rect.height());
        let r = egui::Rect::from_center_size(rect.center(), Vec2::new(s * 0.84_f32, s * 0.70_f32));
        let stroke = Stroke::new((s * 0.11_f32).max(1.2_f32), color);
        painter.rect_stroke(r, Rounding::same(3.0_f32), stroke);
        let tail_start = Pos2::new(r.left() + r.width() * 0.25_f32, r.bottom());
        let tail_tip = Pos2::new(r.left() + r.width() * 0.15_f32, r.bottom() + s * 0.16_f32);
        let tail_end = Pos2::new(r.left() + r.width() * 0.45_f32, r.bottom());
        painter.line_segment([tail_start, tail_tip], stroke);
        painter.line_segment([tail_tip, tail_end], stroke);
    }

    fn format_conv_meta(updated_at: &str, turn_count: usize) -> String {
        let time_label = if updated_at.trim().is_empty() {
            "Just now".to_string()
        } else if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(updated_at) {
            dt.format("%m-%d %H:%M").to_string()
        } else if updated_at.len() > 16 {
            updated_at[..16].to_string()
        } else {
            updated_at.to_string()
        };

        if turn_count == 0 {
            format!("{} - Empty", time_label)
        } else if turn_count == 1 {
            format!("{} - 1 msg", time_label)
        } else {
            format!("{} - {} msgs", time_label, turn_count)
        }
    }

    fn render_projects_section(
        ui: &mut Ui,
        sidebar_state: &mut SidebarState,
        workspace_path: &mut String,
        sessions_file: &mut StudioSessionsFile,
        actions: &mut LeftSidebarActions,
    ) {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Projects")
                    .color(TEXT_MUTED)
                    .size(12.5_f32)
                    .strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if Self::header_add_button(ui, "Open Project Folder") {
                    actions.open_folder_clicked = true;
                }
            });
        });
        ui.add_space(4.0_f32);

        if sessions_file.projects.is_empty() {
            ui.label(
                egui::RichText::new("No projects yet")
                    .color(TEXT_DIM)
                    .size(12.0_f32),
            );
            return;
        }

        let mut proj_to_remove = None;
        for (idx, proj) in sessions_file.projects.iter().enumerate() {
            let enter_id = egui::Id::new("proj_enter").with(&proj.id);
            let seen = ui.ctx().data(|d| d.get_temp::<bool>(enter_id)).unwrap_or(false);
            if !seen {
                ui.ctx().animate_bool_with_time(enter_id, false, 0.0_f32);
                ui.ctx().data_mut(|d| d.insert_temp(enter_id, true));
            }
            let enter_t = ui.ctx().animate_bool_with_time(enter_id, true, 0.16_f32);

            let is_active = workspace_path == &proj.path;
            let row_w = ui.available_width();
            let row_h = 30.0_f32;
            let row_rect = egui::Rect::from_min_size(
                ui.cursor().min,
                Vec2::new(row_w, row_h),
            );
            let row_hovered = ui.rect_contains_pointer(row_rect);
            let hover_t = ui.ctx().animate_bool_with_time(
                enter_id.with("hov"),
                row_hovered,
                0.12_f32,
            );

            let bg_fill = if is_active {
                BG_CARD_HOVER.gamma_multiply(enter_t)
            } else {
                lerp_color(Color32::TRANSPARENT, BG_CARD, hover_t).gamma_multiply(enter_t)
            };
            let bg_stroke = if is_active {
                Stroke::new(1.0_f32, BORDER_LIGHT.gamma_multiply(enter_t))
            } else {
                Stroke::NONE
            };

            ui.painter()
                .rect(row_rect, Rounding::same(6.0_f32), bg_fill, bg_stroke);

            if is_active {
                let bar_rect = egui::Rect::from_min_size(
                    Pos2::new(row_rect.left(), row_rect.top() + 4.0_f32),
                    Vec2::new(3.0_f32, row_h - 8.0_f32),
                );
                ui.painter().rect_filled(
                    bar_rect,
                    Rounding::same(1.5_f32),
                    ACCENT_BLUE.gamma_multiply(enter_t),
                );
            }

            ui.allocate_ui_with_layout(
                Vec2::new(row_w, row_h),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add_space(10.0_f32);

                    let icon_color = if is_active {
                        ACCENT_BLUE.gamma_multiply(enter_t)
                    } else {
                        lerp_color(TEXT_MUTED, TEXT_PRIMARY, hover_t).gamma_multiply(enter_t)
                    };
                    let (icon_rect, _) =
                        ui.allocate_exact_size(Vec2::splat(15.0_f32), egui::Sense::hover());
                    draw_icon_folder(ui.painter(), icon_rect, icon_color);

                    let name_color = if is_active {
                        TEXT_PRIMARY.gamma_multiply(enter_t)
                    } else {
                        lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t).gamma_multiply(enter_t)
                    };
                    let name_text = egui::RichText::new(&proj.name)
                        .color(name_color)
                        .size(14.0_f32);
                    let name_text = if is_active {
                        name_text.strong()
                    } else {
                        name_text
                    };
                    if ui
                        .add(
                            egui::Label::new(name_text)
                                .truncate()
                                .sense(egui::Sense::click()),
                        )
                        .clicked()
                    {
                        *workspace_path = proj.path.clone();
                        sessions_file.active_project_id = Some(proj.id.clone());
                        actions.project_changed = true;
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(4.0_f32);
                        if Self::row_delete_button(ui, hover_t * enter_t, "Remove project") {
                            proj_to_remove = Some(idx);
                        }

                        if is_active {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("Files")
                                            .color(TEXT_MUTED.gamma_multiply(enter_t))
                                            .size(12.0_f32),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text("Open project files in right sidebar")
                                .clicked()
                            {
                                sidebar_state.right_collapsed = false;
                                actions.open_files_tab = true;
                            }
                        }
                    });
                },
            );
            ui.add_space(2.0_f32);
        }

        if let Some(idx) = proj_to_remove {
            let proj = &sessions_file.projects[idx];
            let target = PendingDeleteTarget::Project {
                id: proj.id.clone(),
                name: proj.name.clone(),
                path: proj.path.clone(),
                delete_from_disk: false,
            };
            ui.ctx().data_mut(|d| {
                d.insert_temp(egui::Id::new("oxide_pending_delete_modal"), Some(target));
            });
        }
    }

    fn render_conversations_section(
        ui: &mut Ui,
        sessions_file: &mut StudioSessionsFile,
        conversation_history: &mut Vec<ConversationTurn>,
        active_conv_id: &mut Option<String>,
        actions: &mut LeftSidebarActions,
    ) {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Conversations")
                    .color(TEXT_MUTED)
                    .size(12.5_f32)
                    .strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if Self::header_add_button(ui, "New Conversation") {
                    Self::start_new_conversation(
                        sessions_file,
                        conversation_history,
                        active_conv_id,
                    );
                    actions.new_conversation = true;
                }
            });
        });
        ui.add_space(4.0_f32);

        let active_proj_id = sessions_file.active_project_id.clone();
        let matching_indices: Vec<usize> = sessions_file
            .conversations
            .iter()
            .enumerate()
            .filter(|(_, c)| match &active_proj_id {
                Some(pid) if !pid.is_empty() => c.project_id.is_empty() || &c.project_id == pid,
                _ => true,
            })
            .map(|(i, _)| i)
            .collect();

        if matching_indices.is_empty() {
            ui.label(
                egui::RichText::new("No saved conversations")
                    .color(TEXT_DIM)
                    .size(12.0_f32),
            );
            return;
        }

        let mut conv_to_activate = None;
        let mut conv_to_delete = None;

        for idx in matching_indices {
            let conv = &sessions_file.conversations[idx];
            let enter_id = egui::Id::new("conv_enter").with(&conv.id);
            let seen = ui.ctx().data(|d| d.get_temp::<bool>(enter_id)).unwrap_or(false);
            if !seen {
                ui.ctx().animate_bool_with_time(enter_id, false, 0.0_f32);
                ui.ctx().data_mut(|d| d.insert_temp(enter_id, true));
            }
            let enter_t = ui.ctx().animate_bool_with_time(enter_id, true, 0.16_f32);

            let is_active = active_conv_id.as_deref() == Some(&conv.id);
            let row_w = ui.available_width();
            let row_h = 46.0_f32;
            let row_rect = egui::Rect::from_min_size(
                ui.cursor().min,
                Vec2::new(row_w, row_h),
            );
            let row_hovered = ui.rect_contains_pointer(row_rect);
            let hover_t = ui.ctx().animate_bool_with_time(
                enter_id.with("hov"),
                row_hovered,
                0.12_f32,
            );

            let bg_fill = if is_active {
                BG_CARD_HOVER.gamma_multiply(enter_t)
            } else {
                lerp_color(Color32::TRANSPARENT, BG_CARD, hover_t).gamma_multiply(enter_t)
            };
            let bg_stroke = if is_active {
                Stroke::new(1.0_f32, BORDER_LIGHT.gamma_multiply(enter_t))
            } else {
                Stroke::NONE
            };

            ui.painter()
                .rect(row_rect, Rounding::same(6.0_f32), bg_fill, bg_stroke);

            if is_active {
                let bar_rect = egui::Rect::from_min_size(
                    Pos2::new(row_rect.left(), row_rect.top() + 5.0_f32),
                    Vec2::new(3.0_f32, row_h - 10.0_f32),
                );
                ui.painter().rect_filled(
                    bar_rect,
                    Rounding::same(1.5_f32),
                    ACCENT_BLUE.gamma_multiply(enter_t),
                );
            }

            let meta_text = Self::format_conv_meta(&conv.updated_at, conv.turns.len());

            ui.allocate_ui_with_layout(
                Vec2::new(row_w, row_h),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add_space(10.0_f32);

                    let icon_color = if is_active {
                        ACCENT_BLUE.gamma_multiply(enter_t)
                    } else {
                        lerp_color(TEXT_MUTED, TEXT_PRIMARY, hover_t).gamma_multiply(enter_t)
                    };
                    let (icon_rect, _) =
                        ui.allocate_exact_size(Vec2::splat(15.0_f32), egui::Sense::hover());
                    Self::draw_icon_message_bubble(ui.painter(), icon_rect, icon_color);

                    let text_area_w = (row_w - 60.0_f32).max(60.0_f32);
                    ui.allocate_ui_with_layout(
                        Vec2::new(text_area_w, row_h),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            ui.add_space(5.0_f32);
                            let title_color = if is_active {
                                TEXT_PRIMARY.gamma_multiply(enter_t)
                            } else {
                                lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t)
                                    .gamma_multiply(enter_t)
                            };
                            let title_rich = egui::RichText::new(&conv.title)
                                .color(title_color)
                                .size(14.0_f32);
                            let title_rich = if is_active {
                                title_rich.strong()
                            } else {
                                title_rich
                            };
                            let label_resp = ui.add(
                                egui::Label::new(title_rich)
                                    .truncate()
                                    .sense(egui::Sense::click()),
                            );
                            if label_resp.clicked() {
                                conv_to_activate = Some(idx);
                            }

                            let meta_resp = ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&meta_text)
                                        .color(TEXT_MUTED.gamma_multiply(enter_t))
                                        .size(11.5_f32),
                                )
                                .truncate()
                                .sense(egui::Sense::click()),
                            );
                            if meta_resp.clicked() {
                                conv_to_activate = Some(idx);
                            }
                        },
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(4.0_f32);
                        if Self::row_delete_button(ui, hover_t * enter_t, "Delete conversation") {
                            conv_to_delete = Some(idx);
                        }
                    });
                },
            );
            ui.add_space(3.0_f32);
        }

        if let Some(idx) = conv_to_activate {
            let conv = &sessions_file.conversations[idx];
            *active_conv_id = Some(conv.id.clone());
            sessions_file.active_conv_id = Some(conv.id.clone());
            *conversation_history = conv
                .turns
                .iter()
                .map(ConversationTurn::from_dto)
                .collect();
            sessions_file.save_to_disk();
        }

        if let Some(idx) = conv_to_delete {
            let conv = &sessions_file.conversations[idx];
            let target = PendingDeleteTarget::Conversation {
                id: conv.id.clone(),
                title: if conv.title.trim().is_empty() {
                    "New Conversation".to_string()
                } else {
                    conv.title.clone()
                },
            };
            ui.ctx().data_mut(|d| {
                d.insert_temp(egui::Id::new("oxide_pending_delete_modal"), Some(target));
            });
        }
    }

    fn render_collapsible_files_section(
        ui: &mut Ui,
        workspace_path: &str,
        files: &[WorkspaceFileEntry],
        selected_file_path: &mut Option<String>,
        selected_file_content: &mut Option<String>,
        actions: &mut LeftSidebarActions,
    ) {
        let open_state_id = egui::Id::new("files_acc_open");
        let mut files_open = ui
            .ctx()
            .data(|d| d.get_temp::<bool>(open_state_id))
            .unwrap_or(false);

        let header_w = ui.available_width();
        let (header_rect, header_resp) =
            ui.allocate_exact_size(Vec2::new(header_w, 24.0_f32), egui::Sense::click());
        if header_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if header_resp.clicked() {
            files_open = !files_open;
            ui.ctx()
                .data_mut(|d| d.insert_temp(open_state_id, files_open));
        }

        let open_t = ui.ctx().animate_bool_with_time(
            egui::Id::new("files_acc_anim"),
            files_open,
            0.16_f32,
        );
        let hov_t = ui.ctx().animate_bool_with_time(
            header_resp.id.with("hov"),
            header_resp.hovered(),
            0.12_f32,
        );

        let painter = ui.painter();
        let color = lerp_color(TEXT_MUTED, TEXT_PRIMARY, hov_t);
        let stroke = Stroke::new(1.5_f32, color);
        let c = Pos2::new(header_rect.left() + 8.0_f32, header_rect.center().y);
        let d = 3.5_f32;
        let angle = open_t * std::f32::consts::FRAC_PI_2;
        let cos_a = angle.cos();
        let sin_a = angle.sin();
        let rot = |x: f32, y: f32| -> Pos2 {
            Pos2::new(c.x + x * cos_a - y * sin_a, c.y + x * sin_a + y * cos_a)
        };
        let p1 = rot(-d * 0.45_f32, -d);
        let p2 = rot(d * 0.55_f32, 0.0_f32);
        let p3 = rot(-d * 0.45_f32, d);
        painter.line_segment([p1, p2], stroke);
        painter.line_segment([p2, p3], stroke);

        painter.text(
            Pos2::new(header_rect.left() + 20.0_f32, header_rect.center().y),
            egui::Align2::LEFT_CENTER,
            "Files",
            egui::FontId::proportional(12.5_f32),
            color,
        );

        if open_t > 0.02_f32 {
            let target_h = ((files.len() as f32) * 20.0_f32 + 34.0_f32).clamp(48.0_f32, 260.0_f32);
            let max_h = (target_h * open_t).max(1.0_f32);
            ScrollArea::vertical()
                .id_salt("left_files_acc_scroll")
                .max_height(max_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add_space(4.0_f32);
                    ui.horizontal(|ui| {
                        let folder_name = Path::new(workspace_path)
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "Workspace".to_string());
                        ui.label(
                            egui::RichText::new(folder_name)
                                .color(TEXT_SECONDARY.gamma_multiply(open_t))
                                .size(12.0_f32)
                                .strong(),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("Reload")
                                            .color(TEXT_MUTED.gamma_multiply(open_t))
                                            .size(12.0_f32),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                actions.refresh_files_clicked = true;
                            }
                        });
                    });

                    Self::render_file_list(
                        ui,
                        workspace_path,
                        files,
                        selected_file_path,
                        selected_file_content,
                    );
                });
        }
    }

    fn start_new_conversation(
        sessions_file: &mut StudioSessionsFile,
        conversation_history: &mut Vec<ConversationTurn>,
        active_conv_id: &mut Option<String>,
    ) {
        if !conversation_history.is_empty() {
            let conv_id = active_conv_id
                .clone()
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            let title = conversation_history
                .first()
                .map(|t| {
                    let prompt = t.user_prompt.trim();
                    if prompt.len() > 32 {
                        format!("{}...", &prompt[..32])
                    } else {
                        prompt.to_string()
                    }
                })
                .unwrap_or_else(|| "Session".to_string());

            let updated_at = chrono::Utc::now().to_rfc3339();
            let turns_dto = conversation_history.iter().map(|t| t.to_dto()).collect();

            if let Some(existing) = sessions_file
                .conversations
                .iter_mut()
                .find(|c| c.id == conv_id)
            {
                existing.title = title;
                existing.updated_at = updated_at;
                existing.turns = turns_dto;
            } else {
                sessions_file.conversations.insert(
                    0,
                    SavedConversation {
                        id: conv_id,
                        project_id: sessions_file
                            .active_project_id
                            .clone()
                            .unwrap_or_default(),
                        title,
                        updated_at,
                        turns: turns_dto,
                    },
                );
            }
            sessions_file.save_to_disk();
        }

        conversation_history.clear();
        let new_id = uuid::Uuid::new_v4().to_string();
        *active_conv_id = Some(new_id.clone());
        sessions_file.active_conv_id = Some(new_id);
        sessions_file.save_to_disk();
    }

    /// Renders the Right Sidebar with clean tabs: Files | Subagents | System
    pub fn render_right_sidebar(
        ui: &mut Ui,
        sidebar_state: &mut SidebarState,
        workspace_path: &str,
        files: &[WorkspaceFileEntry],
        selected_file_path: &mut Option<String>,
        selected_file_content: &mut Option<String>,
        subagents: &[SubagentItem],
        hardware: &Option<HardwareSpecs>,
        on_refresh_files_clicked: &mut bool,
    ) {
        let files_tab_id = egui::Id::new("oxide_right_sidebar_files_tab");
        let mut show_files_tab = ui
            .ctx()
            .data(|d| d.get_temp::<bool>(files_tab_id))
            .unwrap_or(false);

        Frame::none()
            .fill(BG_PANEL)
            .inner_margin(Margin::symmetric(8.0, 8.0))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(show_files_tab, "Files")
                            .clicked()
                        {
                            show_files_tab = true;
                        }
                        let active_sub_count = subagents
                            .iter()
                            .filter(|s| matches!(s.state, SubagentRunState::Running))
                            .count();
                        let sub_tab_label = if active_sub_count > 0 {
                            format!("Subagents * {}", active_sub_count)
                        } else {
                            "Subagents".to_string()
                        };
                        if ui
                            .selectable_label(
                                !show_files_tab
                                    && sidebar_state.right_tab == RightSidebarTab::Subagents,
                                sub_tab_label,
                            )
                            .clicked()
                        {
                            show_files_tab = false;
                            sidebar_state.right_tab = RightSidebarTab::Subagents;
                        }
                        if ui
                            .selectable_label(
                                !show_files_tab
                                    && sidebar_state.right_tab == RightSidebarTab::Telemetry,
                                "System",
                            )
                            .clicked()
                        {
                            show_files_tab = false;
                            sidebar_state.right_tab = RightSidebarTab::Telemetry;
                        }

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(">>").color(TEXT_MUTED).small(),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text("Collapse Sidebar")
                                .clicked()
                            {
                                sidebar_state.right_collapsed = true;
                            }
                        });
                    });

                    ui.ctx()
                        .data_mut(|d| d.insert_temp(files_tab_id, show_files_tab));

                    ui.add_space(6.0);
                    Self::hairline_divider(ui);
                    ui.add_space(8.0);

                    if show_files_tab {
                        Self::render_right_files_tab(
                            ui,
                            workspace_path,
                            files,
                            selected_file_path,
                            selected_file_content,
                            on_refresh_files_clicked,
                        );
                    } else {
                        match sidebar_state.right_tab {
                            RightSidebarTab::Subagents => {
                                Self::render_subagents_tab(ui, subagents, hardware);
                            }
                            RightSidebarTab::Telemetry => {
                                Self::render_telemetry_tab(ui, hardware);
                            }
                        }
                    }
                });
            });
    }

    fn render_right_files_tab(
        ui: &mut Ui,
        workspace_path: &str,
        files: &[WorkspaceFileEntry],
        selected_file_path: &mut Option<String>,
        selected_file_content: &mut Option<String>,
        on_refresh_files_clicked: &mut bool,
    ) {
        ui.horizontal(|ui| {
            let folder_name = Path::new(workspace_path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "Workspace".to_string());
            ui.label(
                egui::RichText::new(folder_name)
                    .strong()
                    .color(TEXT_PRIMARY)
                    .small(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new("Reload").color(TEXT_MUTED).small(),
                        )
                        .frame(false),
                    )
                    .clicked()
                {
                    *on_refresh_files_clicked = true;
                }
            });
        });

        ui.add_space(6.0);

        ScrollArea::vertical()
            .id_salt("right_files_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                Self::render_file_list(
                    ui,
                    workspace_path,
                    files,
                    selected_file_path,
                    selected_file_content,
                );
            });
    }

    fn render_file_list(
        ui: &mut Ui,
        workspace_path: &str,
        files: &[WorkspaceFileEntry],
        selected_file_path: &mut Option<String>,
        selected_file_content: &mut Option<String>,
    ) {
        if files.is_empty() {
            ui.label(
                egui::RichText::new("No files in workspace")
                    .color(TEXT_DIM)
                    .small(),
            );
            return;
        }

        for f in files {
            let is_selected = selected_file_path.as_deref() == Some(&f.relative_path);
            let prefix = if f.is_dir { "/ " } else { "  " };
            let label = format!("{}{}", prefix, f.name);
            let color = if f.is_dir {
                ACCENT_CYAN
            } else if is_selected {
                TEXT_PRIMARY
            } else {
                TEXT_SECONDARY
            };

            let resp = ui.selectable_label(
                is_selected,
                egui::RichText::new(label).color(color).monospace().small(),
            );

            if resp.clicked() {
                *selected_file_path = Some(f.relative_path.clone());
                let full = Path::new(workspace_path).join(&f.relative_path);
                if full.is_file() {
                    *selected_file_content = read_file_preview(&full);
                } else {
                    *selected_file_content = None;
                }
            }
        }
    }

    fn render_subagents_tab(
        ui: &mut Ui,
        subagents: &[SubagentItem],
        hardware: &Option<HardwareSpecs>,
    ) {
        let hard_limit = hardware
            .as_ref()
            .map(|h| h.hard_limit_subagents)
            .unwrap_or(8);
        let active_count = subagents
            .iter()
            .filter(|s| matches!(s.state, SubagentRunState::Running))
            .count();

        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Workers")
                    .strong()
                    .color(TEXT_PRIMARY)
                    .small(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(format!("{}/{} active", active_count, hard_limit))
                        .color(TEXT_MUTED)
                        .small(),
                );
            });
        });

        ui.add_space(6.0);

        ScrollArea::vertical()
            .id_salt("right_subagents_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if subagents.is_empty() {
                    ui.label(
                        egui::RichText::new("No active subagents.")
                            .color(TEXT_DIM)
                            .small(),
                    );
                    return;
                }

                for sub in subagents {
                    let (status_text, status_color) = match sub.state {
                        SubagentRunState::Running => ("Running", ACCENT_BLUE),
                        SubagentRunState::Completed => ("Done", ACCENT_GREEN),
                        SubagentRunState::Failed => ("Failed", ACCENT_RED),
                        SubagentRunState::Queued | SubagentRunState::ThrottledWaitingForHardware => {
                            ("Queued", ACCENT_AMBER)
                        }
                    };

                    Frame::none()
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                        .rounding(Rounding::same(8.0_f32))
                        .inner_margin(Margin::same(10.0_f32))
                        .show(ui, |ui| {
                            let row_w = ui.available_width();
                            let badge_w = 56.0_f32;
                            let title_w = (row_w - badge_w - 8.0_f32).max(60.0_f32);

                            ui.horizontal(|ui| {
                                ui.allocate_ui_with_layout(
                                    Vec2::new(title_w, 0.0_f32),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.set_max_width(title_w);
                                        if matches!(sub.state, SubagentRunState::Running) {
                                            ui.add(egui::Spinner::new().size(12.0_f32));
                                        } else {
                                            Self::status_dot(ui, status_color, 3.2_f32);
                                        }
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&sub.title)
                                                    .strong()
                                                    .color(TEXT_PRIMARY)
                                                    .small(),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(&sub.title);
                                    },
                                );

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.add_space(4.0_f32);
                                    ui.label(
                                        egui::RichText::new(status_text)
                                            .color(status_color)
                                            .strong()
                                            .small(),
                                    );
                                });
                            });

                            ui.add_space(2.0_f32);
                            ui.label(
                                egui::RichText::new(format!("{:?} | {}", sub.role, sub.model))
                                    .color(TEXT_MUTED)
                                    .small(),
                            );

                            let clean_thought = clean_subagent_preview(&sub.thought);
                            if !clean_thought.is_empty() {
                                let normalized = clean_thought
                                    .split_whitespace()
                                    .collect::<Vec<_>>()
                                    .join(" ");
                                let summary = if normalized.chars().count() > 120 {
                                    let truncated: String = normalized.chars().take(120).collect();
                                    format!("{}...", truncated.trim_end())
                                } else {
                                    normalized
                                };
                                ui.add_space(4.0_f32);
                                ui.label(
                                    egui::RichText::new(summary)
                                        .color(TEXT_SECONDARY)
                                        .small(),
                                );
                            }

                            let clean_output = clean_subagent_preview(&sub.output_preview);
                            if !clean_output.is_empty() {
                                ui.add_space(4.0_f32);
                                egui::CollapsingHeader::new(
                                    egui::RichText::new("Details")
                                        .color(TEXT_MUTED)
                                        .small(),
                                )
                                .id_salt(format!("subagent_details_{}", sub.id))
                                .default_open(false)
                                .show(ui, |ui| {
                                    Frame::none()
                                        .fill(BG_DARK)
                                        .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                                        .rounding(Rounding::same(6.0_f32))
                                        .inner_margin(Margin::same(6.0_f32))
                                        .show(ui, |ui| {
                                            ui.label(
                                                egui::RichText::new(&clean_output)
                                                    .color(TEXT_MUTED)
                                                    .monospace()
                                                    .small(),
                                            );
                                        });
                                });
                            }
                        });

                    ui.add_space(6.0_f32);
                }
            });
    }

    fn render_telemetry_tab(ui: &mut Ui, hardware: &Option<HardwareSpecs>) {
        ScrollArea::vertical()
            .id_salt("right_telemetry_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let avail_w = ui.available_width().max(120.0_f32);
                ui.set_width(avail_w);

                if let Some(hw) = hardware {
                    let used_ram = (hw.total_ram_gb - hw.available_ram_gb).max(0.0_f32);
                    let combined_mem = hw.total_ram_gb + hw.gpu_vram_gb;
                    let card_inner_w = (avail_w - 22.0_f32).max(100.0_f32);

                    Frame::none()
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                        .rounding(Rounding::same(8.0_f32))
                        .inner_margin(Margin::same(10.0_f32))
                        .show(ui, |ui| {
                            ui.set_width(card_inner_w);
                            ui.label(
                                egui::RichText::new("Memory")
                                    .strong()
                                    .color(TEXT_PRIMARY)
                                    .small(),
                            );
                            ui.add_space(4.0_f32);
                            Self::metric_row(
                                ui,
                                "RAM",
                                &format!("{:.1} / {:.1} GB", used_ram, hw.total_ram_gb),
                            );
                            Self::metric_row(ui, "VRAM", &format!("{:.1} GB", hw.gpu_vram_gb));
                            Self::metric_row(
                                ui,
                                "Combined Memory",
                                &format!("{:.1} GB", combined_mem),
                            );
                        });

                    ui.add_space(6.0_f32);

                    Frame::none()
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                        .rounding(Rounding::same(8.0_f32))
                        .inner_margin(Margin::same(10.0_f32))
                        .show(ui, |ui| {
                            ui.set_width(card_inner_w);
                            ui.label(
                                egui::RichText::new("Compute")
                                    .strong()
                                    .color(TEXT_PRIMARY)
                                    .small(),
                            );
                            ui.add_space(4.0_f32);
                            Self::metric_row(
                                ui,
                                "CPU",
                                &format!(
                                    "{} ({} cores, {:.1}%)",
                                    hw.cpu_brand, hw.cpu_cores, hw.cpu_usage_percent
                                ),
                            );
                            Self::metric_row(ui, "GPU", &hw.gpu_name);
                            Self::metric_row(
                                ui,
                                "Execution Tier",
                                &format!(
                                    "{} ({} workers max)",
                                    hw.governor_tier, hw.hard_limit_subagents
                                ),
                            );

                            ui.add_space(4.0_f32);
                            ui.horizontal(|ui| {
                                let (dot_color, status_text) = if hw.throttled_by_load {
                                    (ACCENT_AMBER, "Throttled under high load")
                                } else {
                                    (ACCENT_GREEN, "Optimal headroom")
                                };
                                Self::status_dot(ui, dot_color, 3.0_f32);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(status_text).color(TEXT_MUTED).small(),
                                    )
                                    .wrap(),
                                );
                            });
                        });

                    if !hw.governor_advice.is_empty() {
                        ui.add_space(6.0_f32);
                        ui.allocate_ui_with_layout(
                            Vec2::new(avail_w, 0.0_f32),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.set_width(avail_w);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&hw.governor_advice)
                                            .color(TEXT_MUTED)
                                            .small(),
                                    )
                                    .wrap(),
                                );
                            },
                        );
                    }
                } else {
                    ui.label(
                        egui::RichText::new("Inspecting system telemetry...")
                            .color(TEXT_DIM)
                            .small(),
                    );
                }
            });
    }

    fn metric_row(ui: &mut Ui, label: &str, value: &str) {
        let avail_w = ui.available_width();
        let font = egui::FontId::proportional(12.5_f32);
        let label_w = ui.fonts(|f| {
            f.layout_no_wrap(label.to_string(), font.clone(), TEXT_MUTED)
                .size()
                .x
        });
        let value_w = ui.fonts(|f| {
            f.layout_no_wrap(value.to_string(), font, TEXT_SECONDARY)
                .size()
                .x
        });

        if label_w + value_w + 16.0_f32 <= avail_w {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(label).color(TEXT_MUTED).small());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(egui::RichText::new(value).color(TEXT_SECONDARY).small());
                });
            });
        } else {
            ui.vertical(|ui| {
                ui.set_width(avail_w);
                ui.label(egui::RichText::new(label).color(TEXT_MUTED).small());
                ui.add(
                    egui::Label::new(egui::RichText::new(value).color(TEXT_SECONDARY).small())
                        .wrap(),
                );
            });
            ui.add_space(2.0_f32);
        }
    }

    fn hairline_divider(ui: &mut Ui) {
        let rect = ui.available_rect_before_wrap();
        let y = rect.top();
        ui.painter().line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            Stroke::new(1.0_f32, BORDER_COLOR),
        );
    }

    fn status_dot(ui: &mut Ui, color: Color32, radius: f32) {
        let (rect, _) =
            ui.allocate_exact_size(Vec2::splat(radius * 2.0_f32 + 4.0_f32), egui::Sense::hover());
        ui.painter().circle_filled(rect.center(), radius, color);
    }

    fn render_delete_confirmation_modal(
        ctx: &egui::Context,
        workspace_path: &mut String,
        sessions_file: &mut StudioSessionsFile,
        conversation_history: &mut Vec<ConversationTurn>,
        active_conv_id: &mut Option<String>,
        actions: &mut LeftSidebarActions,
    ) {
        let modal_id = egui::Id::new("oxide_pending_delete_modal");
        let Some(mut pending) = ctx
            .data(|d| d.get_temp::<Option<PendingDeleteTarget>>(modal_id))
            .flatten()
        else {
            return;
        };

        let screen = ctx.screen_rect();
        let mut cancel_clicked = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut confirm_clicked = false;

        egui::Area::new(egui::Id::new("delete_confirm_backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (bg_rect, bg_resp) =
                    ui.allocate_exact_size(screen.size(), egui::Sense::click());
                ui.painter()
                    .rect_filled(bg_rect, Rounding::ZERO, Color32::from_black_alpha(170));
                if bg_resp.clicked() {
                    cancel_clicked = true;
                }
            });

        let modal_w = (screen.width() * 0.88_f32).min(460.0_f32).max(280.0_f32);
        let modal_h = match &pending {
            PendingDeleteTarget::Conversation { .. } => 176.0_f32,
            PendingDeleteTarget::Project { delete_from_disk, .. } => {
                if *delete_from_disk {
                    272.0_f32
                } else {
                    220.0_f32
                }
            }
        };
        let modal_pos = Pos2::new(
            (screen.center().x - modal_w * 0.5_f32).max(8.0_f32),
            (screen.center().y - modal_h * 0.5_f32).max(8.0_f32),
        );

        egui::Area::new(egui::Id::new("delete_confirm_modal"))
            .order(egui::Order::Foreground)
            .fixed_pos(modal_pos)
            .show(ctx, |ui| {
                Frame::none()
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(1.0_f32, BORDER_LIGHT))
                    .rounding(Rounding::same(12.0_f32))
                    .inner_margin(Margin::same(18.0_f32))
                    .show(ui, |ui| {
                        let inner_w = (modal_w - 36.0_f32).max(220.0_f32);
                        ui.set_width(inner_w);

                        ui.label(
                            egui::RichText::new("Are you sure?")
                                .size(17.5_f32)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(8.0_f32);

                        match &mut pending {
                            PendingDeleteTarget::Conversation { title, .. } => {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(
                                            "Delete this conversation? This action cannot be undone.",
                                        )
                                        .size(13.5_f32)
                                        .color(TEXT_SECONDARY),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(4.0_f32);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(format!("\"{}\"", title))
                                            .size(12.5_f32)
                                            .color(TEXT_MUTED),
                                    )
                                    .truncate(),
                                );
                            }
                            PendingDeleteTarget::Project {
                                name,
                                path,
                                delete_from_disk,
                                ..
                            } => {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(format!(
                                            "Remove project '{}' from Oxide Studio?",
                                            name
                                        ))
                                        .size(13.5_f32)
                                        .color(TEXT_SECONDARY),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(10.0_f32);

                                ui.checkbox(
                                    delete_from_disk,
                                    egui::RichText::new(format!(
                                        "Also permanently delete project files from disk ({})",
                                        path
                                    ))
                                    .size(12.5_f32)
                                    .color(if *delete_from_disk {
                                        ACCENT_RED
                                    } else {
                                        TEXT_MUTED
                                    }),
                                );

                                if *delete_from_disk {
                                    ui.add_space(8.0_f32);
                                    Frame::none()
                                        .fill(Color32::from_rgba_premultiplied(
                                            ACCENT_RED.r(),
                                            ACCENT_RED.g(),
                                            ACCENT_RED.b(),
                                            26,
                                        ))
                                        .stroke(Stroke::new(1.0_f32, ACCENT_RED))
                                        .rounding(Rounding::same(6.0_f32))
                                        .inner_margin(Margin::same(8.0_f32))
                                        .show(ui, |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(
                                                        "Warning: All files inside this folder will be permanently deleted.",
                                                    )
                                                    .size(12.0_f32)
                                                    .color(ACCENT_RED),
                                                )
                                                .wrap(),
                                            );
                                        });
                                }
                            }
                        }

                        ui.add_space(16.0_f32);

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let confirm_label = match &pending {
                                PendingDeleteTarget::Conversation { .. } => "Delete",
                                PendingDeleteTarget::Project {
                                    delete_from_disk: true,
                                    ..
                                } => "Delete Permanently",
                                PendingDeleteTarget::Project {
                                    delete_from_disk: false,
                                    ..
                                } => "Remove",
                            };
                            let del_btn = egui::Button::new(
                                egui::RichText::new(confirm_label)
                                    .size(13.5_f32)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(ACCENT_RED)
                            .stroke(Stroke::new(1.0_f32, ACCENT_RED))
                            .rounding(Rounding::same(8.0_f32))
                            .min_size(Vec2::new(88.0_f32, 32.0_f32));

                            if ui.add(del_btn).clicked() {
                                confirm_clicked = true;
                            }

                            ui.add_space(8.0_f32);

                            let cancel_btn = egui::Button::new(
                                egui::RichText::new("Cancel")
                                    .size(13.5_f32)
                                    .color(TEXT_PRIMARY),
                            )
                            .fill(BG_CARD)
                            .stroke(Stroke::new(1.0_f32, BORDER_LIGHT))
                            .rounding(Rounding::same(8.0_f32))
                            .min_size(Vec2::new(84.0_f32, 32.0_f32));

                            if ui.add(cancel_btn).clicked() {
                                cancel_clicked = true;
                            }
                        });
                    });
            });

        if confirm_clicked {
            match pending {
                PendingDeleteTarget::Conversation { id, .. } => {
                    if active_conv_id.as_deref() == Some(id.as_str()) {
                        *active_conv_id = None;
                        conversation_history.clear();
                    }
                    sessions_file.conversations.retain(|c| c.id != id);
                    sessions_file.save_to_disk();
                }
                PendingDeleteTarget::Project {
                    id,
                    path,
                    delete_from_disk,
                    ..
                } => {
                    if delete_from_disk {
                        let p = Path::new(&path);
                        if p.is_dir() && p.parent().is_some() {
                            let _ = std::fs::remove_dir_all(p);
                        }
                    }
                    let was_active = sessions_file.active_project_id.as_deref() == Some(id.as_str())
                        || workspace_path == &path;
                    sessions_file.projects.retain(|p| p.id != id);
                    if was_active {
                        if let Some(next_proj) = sessions_file.projects.first() {
                            sessions_file.active_project_id = Some(next_proj.id.clone());
                            *workspace_path = next_proj.path.clone();
                        } else {
                            sessions_file.active_project_id = None;
                            *workspace_path =
                                crate::commands::workspace::default_projects_workspace_dir()
                                    .to_string_lossy()
                                    .to_string();
                        }
                        actions.project_changed = true;
                    }
                    sessions_file.save_to_disk();
                }
            }
            ctx.data_mut(|d| d.insert_temp(modal_id, None::<PendingDeleteTarget>));
        } else if cancel_clicked {
            ctx.data_mut(|d| d.insert_temp(modal_id, None::<PendingDeleteTarget>));
        } else {
            ctx.data_mut(|d| d.insert_temp(modal_id, Some(pending)));
        }
    }
}

#[derive(Clone, Debug)]
enum PendingDeleteTarget {
    Conversation {
        id: String,
        title: String,
    },
    Project {
        id: String,
        name: String,
        path: String,
        delete_from_disk: bool,
    },
}

/// Strips `<think>...</think>` blocks (including unclosed tails) and markdown code fences.
fn clean_subagent_preview(raw: &str) -> String {
    let mut s = raw.to_string();

    while let Some(start) = s.find("<think>") {
        if let Some(rel_end) = s[start + 7..].find("</think>") {
            s.replace_range(start..start + 7 + rel_end + 8, "");
        } else {
            s.truncate(start);
            break;
        }
    }
    s = s.replace("</think>", "");

    while let Some(start) = s.find("```") {
        if let Some(rel_end) = s[start + 3..].find("```") {
            s.replace_range(start..start + 3 + rel_end + 3, "");
        } else {
            s.truncate(start);
            break;
        }
    }

    s.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_read_file_preview_small_file() {
        let temp_dir = std::env::temp_dir();
        let test_file = temp_dir.join("test_preview_small.txt");
        let content = "Hello Oxide Studio preview!";
        std::fs::write(&test_file, content).unwrap();

        let preview = read_file_preview(&test_file);
        let _ = std::fs::remove_file(&test_file);

        assert_eq!(preview, Some(content.to_string()));
    }

    #[test]
    fn test_read_file_preview_large_file_bounded() {
        let temp_dir = std::env::temp_dir();
        let test_file = temp_dir.join("test_preview_large.bin");
        // Create 600 KB file (exceeds 512 KB limit)
        let data = vec![b'A'; 600 * 1024];
        std::fs::write(&test_file, &data).unwrap();

        let preview = read_file_preview(&test_file);
        let _ = std::fs::remove_file(&test_file);

        assert!(preview.is_some());
        let res = preview.unwrap();
        assert!(res.contains("[... Truncated: showing first 512 KB"));
        assert!(res.starts_with("AAAA"));
    }

    #[test]
    fn test_clean_subagent_preview_strips_think_and_fences() {
        let raw = "<think>secret</think>Summary text\n```rust\nfn main() {}\n```\nMore<think>tail";
        assert_eq!(clean_subagent_preview(raw), "Summary text\n\nMore");
    }
}
