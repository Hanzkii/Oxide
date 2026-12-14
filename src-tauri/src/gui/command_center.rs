use crate::commands::workspace::WorkspaceFileEntry;
use crate::gui::state::*;
use crate::gui::theme::*;
use crate::orchestrator::git::GitStatusSummary;
use crate::orchestrator::WorkflowStepStatus;
use eframe::egui::{
    self, Align, Color32, Frame, Key, Layout, Margin, Pos2, Rounding, ScrollArea, Stroke, Ui, Vec2,
};
use std::path::Path;

const MAX_CONTENT_WIDTH: f32 = 780.0_f32;

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0_f32, 1.0_f32);
    Color32::from_rgba_premultiplied(
        egui::lerp((a.r() as f32)..=(b.r() as f32), t).round() as u8,
        egui::lerp((a.g() as f32)..=(b.g() as f32), t).round() as u8,
        egui::lerp((a.b() as f32)..=(b.b() as f32), t).round() as u8,
        egui::lerp((a.a() as f32)..=(b.a() as f32), t).round() as u8,
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilePreviewAction {
    None,
    Close,
    Accept(String),
    Revert(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelPreset {
    Fast7B,
    Balanced14B7B,
    CloudMax,
}

impl ModelPreset {
    pub fn key(self) -> &'static str {
        match self {
            Self::Fast7B => "fast_7b",
            Self::Balanced14B7B => "balanced_14b_7b",
            Self::CloudMax => "cloud_max",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Fast7B => "Fast 7B",
            Self::Balanced14B7B => "Balanced 14B+7B",
            Self::CloudMax => "Cloud / Max",
        }
    }

    pub fn from_key(k: &str) -> Self {
        match k {
            "fast_7b" => Self::Fast7B,
            "cloud_max" => Self::CloudMax,
            _ => Self::Balanced14B7B,
        }
    }
}

pub struct CommandCenterView;

impl CommandCenterView {
    /// Renders the central conversation stream, welcome screen, and file preview
    pub fn render_central_area(
        ui: &mut Ui,
        is_running: bool,
        current_running_prompt: &str,
        current_thought: &str,
        thinking_metrics: &Option<(f32, f32, usize, String, i32)>,
        streaming_token_buffer: &str,
        plan_items: &[String],
        workflow_cards: &[WorkflowCardItem],
        conversation_history: &[ConversationTurn],
        selected_file_path: &Option<String>,
        selected_file_content: &Option<String>,
        file_snapshots: &std::collections::HashMap<String, String>,
        on_quick_action: &mut Option<String>,
        on_open_file: &mut Option<String>,
        on_file_preview_action: &mut FilePreviewAction,
        on_run_in_terminal: &mut Option<String>,
    ) {
        let avail_height = ui.available_height();
        let panel_w = ui.available_width().max(200.0_f32);

        ScrollArea::vertical()
            .max_width(panel_w)
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                // Welcome screen when idle and no conversation history
                if conversation_history.is_empty() && !is_running && selected_file_content.is_none()
                {
                    Self::render_welcome_screen(ui, avail_height, on_quick_action);
                    return;
                } else {
                    ui.ctx().data_mut(|d| {
                        d.remove::<f64>(egui::Id::new("oxide_welcome_start"));
                    });
                }

                Self::centered_column_w(ui, panel_w, |ui| {
                    ui.add_space(16.0_f32);

                    // Render previous conversation turns
                    for (idx, turn) in conversation_history.iter().enumerate() {
                        let enter_id = egui::Id::new("turn_enter").with(idx);
                        let seen = ui.ctx().data(|d| d.get_temp::<bool>(enter_id)).unwrap_or(false);
                        if !seen {
                            ui.ctx().animate_bool_with_time(enter_id, false, 0.0_f32);
                            ui.ctx().data_mut(|d| d.insert_temp(enter_id, true));
                        }
                        let t = ui.ctx().animate_bool_with_time(enter_id, true, 0.18_f32);
                        let y_offset = (1.0_f32 - t) * 4.0_f32;
                        if y_offset > 0.01_f32 {
                            ui.add_space(y_offset);
                        }

                        Self::render_user_pill_with_alpha(ui, &turn.user_prompt, t);
                        ui.add_space(10.0_f32);

                        if !turn.thought.is_empty() || turn.thinking_metrics.is_some() {
                            let header_label = if let Some((el, _, _, _, _)) = turn.thinking_metrics
                            {
                                format!("Thought for {:.1}s", el)
                            } else {
                                "Thought process".to_string()
                            };

                            egui::CollapsingHeader::new(
                                egui::RichText::new(header_label)
                                    .color(TEXT_MUTED.gamma_multiply(t))
                                    .small(),
                            )
                            .default_open(false)
                            .show(ui, |ui| {
                                Frame::none()
                                    .fill(BG_PANEL.gamma_multiply(t))
                                    .stroke(Stroke::new(1.0_f32, BORDER_COLOR.gamma_multiply(t)))
                                    .rounding(Rounding::same(8.0_f32))
                                    .inner_margin(Margin::same(10.0_f32))
                                    .show(ui, |ui| {
                                        if let Some((el, tok_s, count, ref ph, layers)) =
                                            turn.thinking_metrics
                                        {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{:.1}s | {:.1} tok/s | {} tokens | {} | {} GPU layers",
                                                    el, tok_s, count, ph, layers
                                                ))
                                                .color(TEXT_DIM.gamma_multiply(t))
                                                .small(),
                                            );
                                            ui.add_space(4.0_f32);
                                        }

                                        if !turn.thought.is_empty() {
                                            ui.label(
                                                egui::RichText::new(&turn.thought)
                                                    .color(TEXT_SECONDARY.gamma_multiply(t))
                                                    .small(),
                                            );
                                        }
                                    });
                            });
                            ui.add_space(6.0_f32);
                        }

                        if !turn.plan.is_empty() {
                            ui.label(
                                egui::RichText::new("Plan")
                                    .color(TEXT_MUTED.gamma_multiply(t))
                                    .small()
                                    .strong(),
                            );
                            for item in &turn.plan {
                                ui.label(
                                    egui::RichText::new(format!("  - {}", item))
                                        .color(TEXT_SECONDARY.gamma_multiply(t))
                                        .small(),
                                );
                            }
                            ui.add_space(6.0_f32);
                        }

                        if !turn.assistant_reply.is_empty() {
                            Self::hairline_divider_with_alpha(ui, t);
                            ui.add_space(8.0_f32);
                            Self::render_rich_markdown(
                                ui,
                                &turn.assistant_reply,
                                on_open_file,
                                on_run_in_terminal,
                            );
                        }

                        ui.add_space(22.0_f32);
                    }

                    // Active execution streaming turn
                    if is_running {
                        let time = ui.ctx().input(|i| i.time);
                        ui.ctx().request_repaint();

                        Self::render_user_pill(ui, current_running_prompt);
                        ui.add_space(10.0_f32);

                        ui.horizontal(|ui| {
                            Self::paint_thinking_ring(ui, time);
                            ui.add_space(4.0_f32);
                            Self::paint_shimmer_thinking_badge(ui, time);
                            if let Some((el, tok_s, count, ref ph, _)) = thinking_metrics {
                                ui.add_space(6.0_f32);
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{:.1}s | {:.1} tok/s | {} tokens | {}",
                                        el, tok_s, count, ph
                                    ))
                                    .color(TEXT_MUTED)
                                    .small(),
                                );
                            }
                        });

                        if !current_thought.is_empty() {
                            ui.add_space(6.0_f32);
                            egui::CollapsingHeader::new(
                                egui::RichText::new("Live reasoning")
                                    .color(TEXT_MUTED)
                                    .small(),
                            )
                            .default_open(true)
                            .show(ui, |ui| {
                                Frame::none()
                                    .fill(BG_PANEL)
                                    .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                                    .rounding(Rounding::same(8.0_f32))
                                    .inner_margin(Margin::same(10.0_f32))
                                    .show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(current_thought)
                                                .color(TEXT_SECONDARY)
                                                .small(),
                                        );
                                    });
                            });
                        }

                        if !plan_items.is_empty() {
                            ui.add_space(6.0_f32);
                            ui.label(
                                egui::RichText::new("Plan")
                                    .color(TEXT_MUTED)
                                    .small()
                                    .strong(),
                            );
                            for p in plan_items {
                                ui.label(
                                    egui::RichText::new(format!("  - {}", p))
                                        .color(TEXT_SECONDARY)
                                        .small(),
                                );
                            }
                        }

                        if !workflow_cards.is_empty() {
                            ui.add_space(6.0_f32);
                            for step in workflow_cards {
                                let dot_color = match step.status {
                                    WorkflowStepStatus::Running => ACCENT_BLUE,
                                    WorkflowStepStatus::Succeeded => ACCENT_GREEN,
                                    WorkflowStepStatus::Failed => ACCENT_RED,
                                    WorkflowStepStatus::SelfCorrecting => ACCENT_AMBER,
                                };
                                let step_w = ui.available_width();
                                ui.horizontal_top(|ui| {
                                    Self::status_dot(ui, dot_color, 3.5_f32);
                                    let lbl_w = (step_w - 20.0_f32).max(80.0_f32);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(lbl_w, 0.0_f32),
                                        Layout::top_down(Align::LEFT),
                                        |ui| {
                                            ui.set_max_width(lbl_w);
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(format!(
                                                        "Step {}: {}",
                                                        step.step, step.title
                                                    ))
                                                    .color(TEXT_SECONDARY)
                                                    .small(),
                                                )
                                                .wrap(),
                                            );
                                        },
                                    );
                                });
                            }
                        }

                        let sanitized_stream = sanitize_prose(streaming_token_buffer);
                        if !sanitized_stream.is_empty() {
                            ui.add_space(8.0_f32);
                            let glow_pulse = ((time * 4.0).sin() * 0.5 + 0.5) as f32;
                            let border_col = ACCENT_BLUE.gamma_multiply(0.45_f32 + 0.35_f32 * glow_pulse);
                            let stream_resp = Frame::none()
                                .fill(BG_PANEL)
                                .stroke(Stroke::new(1.2_f32, border_col))
                                .rounding(Rounding::same(10.0_f32))
                                .inner_margin(Margin::same(12.0_f32))
                                .show(ui, |ui| {
                                    let cursor_alpha = ((time * 6.0).sin() * 0.5 + 0.5) as f32;
                                    let mut job = egui::text::LayoutJob::default();
                                    job.append(
                                        &sanitized_stream,
                                        0.0_f32,
                                        egui::TextFormat {
                                            font_id: egui::FontId::proportional(14.0_f32),
                                            color: TEXT_PRIMARY,
                                            ..Default::default()
                                        },
                                    );
                                    job.append(
                                        "|",
                                        1.0_f32,
                                        egui::TextFormat {
                                            font_id: egui::FontId::monospace(14.0_f32),
                                            color: ACCENT_BLUE.gamma_multiply(cursor_alpha),
                                            ..Default::default()
                                        },
                                    );
                                    ui.label(job);
                                });
                            ui.painter().rect_stroke(
                                stream_resp.response.rect.expand(2.0_f32),
                                Rounding::same(12.0_f32),
                                Stroke::new(
                                    2.5_f32,
                                    ACCENT_BLUE.gamma_multiply(0.12_f32 + 0.14_f32 * glow_pulse),
                                ),
                            );
                        }

                        ui.add_space(20.0_f32);
                    }

                    // Syntax-highlighted File Preview / Diff Review Drawer
                    if let Some(ref content) = selected_file_content {
                        let file_name = selected_file_path.as_deref().unwrap_or("File Preview");
                        Self::render_file_preview_drawer(
                            ui,
                            file_name,
                            content,
                            file_snapshots.get(file_name).map(String::as_str),
                            on_file_preview_action,
                        );
                        ui.add_space(16.0);
                    }
                });
            });
    }

    fn render_welcome_screen(
        ui: &mut Ui,
        avail_height: f32,
        on_quick_action: &mut Option<String>,
    ) {
        let time = ui.ctx().input(|i| i.time);
        ui.ctx().request_repaint();

        let start_id = egui::Id::new("oxide_welcome_start");
        let start_time = ui
            .ctx()
            .data(|d| d.get_temp::<f64>(start_id))
            .unwrap_or_else(|| {
                ui.ctx().data_mut(|d| d.insert_temp(start_id, time));
                time
            });
        let elapsed = (time - start_time).max(0.0);

        let content_height = 280.0_f32;
        let top_pad = ((avail_height - content_height) * 0.42_f32).max(28.0_f32);
        ui.add_space(top_pad);

        ui.vertical_centered(|ui| {
            // Subtle geometric Oxide mark with ambient radial glow
            Self::paint_oxide_mark(ui, 34.0_f32);
            ui.add_space(16.0_f32);

            ui.label(
                egui::RichText::new("What should we build today?")
                    .size(22.0_f32)
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(22.0_f32);

            let actions: [(&str, Color32, StarterIcon, &str); 3] = [
                (
                    "Inspect & map workspace",
                    ACCENT_BLUE,
                    StarterIcon::Search,
                    "Inspect workspace structure, analyze dependencies, and summarize architecture.",
                ),
                (
                    "Build & test project",
                    ACCENT_GREEN,
                    StarterIcon::Wrench,
                    "Inspect available compilers, build the project, run tests, and report any errors.",
                ),
                (
                    "Plan a new feature",
                    ACCENT_PURPLE,
                    StarterIcon::Sparkles,
                    "/plan ",
                ),
            ];

            for (idx, (label, accent_color, icon, prompt)) in actions.into_iter().enumerate() {
                let delay = (idx as f64) * 0.06;
                let raw_t = ((elapsed - delay) / 0.22).clamp(0.0, 1.0) as f32;
                let enter_t = 1.0_f32 - (1.0_f32 - raw_t).powi(3);
                if Self::quick_action_card(ui, label, accent_color, icon, enter_t) {
                    *on_quick_action = Some(prompt.to_string());
                }
                ui.add_space(8.0_f32);
            }
        });
    }

    fn quick_action_card(
        ui: &mut Ui,
        label: &str,
        accent_color: Color32,
        icon: StarterIcon,
        enter_t: f32,
    ) -> bool {
        let card_w = ui.available_width().min(360.0_f32).max(1.0_f32);
        let card_size = Vec2::new(card_w, 42.0_f32);
        let (rect, resp) = ui.allocate_exact_size(card_size, egui::Sense::click());

        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        let hover_t = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("hov"), resp.hovered(), 0.15_f32);
        let scale = if resp.is_pointer_button_down_on() {
            0.98_f32
        } else {
            1.0_f32
        };
        let y_offset = 6.0_f32 * (1.0_f32 - enter_t);
        let draw_rect = egui::Rect::from_center_size(
            rect.center() + Vec2::new(0.0_f32, y_offset),
            rect.size() * scale,
        );

        let painter = ui.painter();
        let fill = lerp_color(BG_SURFACE, BG_CARD_HOVER, hover_t).gamma_multiply(enter_t);
        let border_col = lerp_color(BORDER_LIGHT, ACCENT_BLUE, hover_t).gamma_multiply(enter_t);
        painter.rect(
            draw_rect,
            Rounding::same(10.0_f32),
            fill,
            Stroke::new(1.0_f32, border_col),
        );

        let icon_rect = egui::Rect::from_center_size(
            Pos2::new(draw_rect.left() + 24.0_f32, draw_rect.center().y),
            Vec2::splat(16.0_f32 * scale),
        );
        let icon_color = lerp_color(TEXT_MUTED, accent_color, hover_t).gamma_multiply(enter_t);
        match icon {
            StarterIcon::Search => Self::draw_icon_search(painter, icon_rect, icon_color),
            StarterIcon::Wrench => Self::draw_icon_wrench(painter, icon_rect, icon_color),
            StarterIcon::Sparkles => draw_icon_sparkles(painter, icon_rect, icon_color),
        }

        let text_color = lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t).gamma_multiply(enter_t);
        painter.with_clip_rect(draw_rect).text(
            Pos2::new(draw_rect.left() + 44.0_f32, draw_rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(14.0_f32),
            text_color,
        );

        resp.clicked()
    }

    fn draw_icon_search(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
        let s = rect.width().min(rect.height());
        let stroke = Stroke::new((s * 0.11_f32).max(1.3_f32), color);
        let center = Pos2::new(rect.left() + s * 0.42_f32, rect.top() + s * 0.42_f32);
        let radius = s * 0.28_f32;
        painter.circle_stroke(center, radius, stroke);
        let handle_start = Pos2::new(
            center.x + radius * 0.72_f32,
            center.y + radius * 0.72_f32,
        );
        let handle_end = Pos2::new(rect.right() - s * 0.10_f32, rect.bottom() - s * 0.10_f32);
        painter.line_segment([handle_start, handle_end], stroke);
    }

    fn draw_icon_wrench(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
        let s = rect.width().min(rect.height());
        let stroke = Stroke::new((s * 0.12_f32).max(1.4_f32), color);
        let shaft_start = Pos2::new(rect.left() + s * 0.16_f32, rect.bottom() - s * 0.16_f32);
        let shaft_end = Pos2::new(rect.right() - s * 0.28_f32, rect.top() + s * 0.28_f32);
        painter.line_segment([shaft_start, shaft_end], stroke);

        let head_c = Pos2::new(rect.right() - s * 0.26_f32, rect.top() + s * 0.26_f32);
        let r = s * 0.20_f32;
        painter.line_segment(
            [
                Pos2::new(head_c.x - r, head_c.y - r * 0.4_f32),
                Pos2::new(head_c.x - r * 0.2_f32, head_c.y - r),
            ],
            stroke,
        );
        painter.line_segment(
            [
                Pos2::new(head_c.x + r * 0.4_f32, head_c.y + r),
                Pos2::new(head_c.x + r, head_c.y + r * 0.2_f32),
            ],
            stroke,
        );
    }

    fn paint_oxide_mark(ui: &mut Ui, size: f32) {
        let time = ui.ctx().input(|i| i.time);
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
        let painter = ui.painter();
        let c = rect.center();
        let r = size * 0.42_f32;

        // Subtle pulsing radial ambient glow behind the mark
        let glow_pulse = ((time * 1.8).sin() * 0.5 + 0.5) as f32;
        let base_r = size * 0.55_f32;
        for step in (1..=4).rev() {
            let factor = step as f32;
            let glow_r = base_r * (0.8_f32 + factor * 0.45_f32 + glow_pulse * 0.12_f32);
            let alpha = (0.045_f32 / factor) * (0.65_f32 + 0.35_f32 * glow_pulse);
            painter.circle_filled(c, glow_r, ACCENT_BLUE.gamma_multiply(alpha));
        }

        // Outer subtle hexagon
        let mut pts = Vec::with_capacity(6);
        for i in 0..6 {
            let angle = (i as f32) * std::f32::consts::FRAC_PI_3 - std::f32::consts::FRAC_PI_6;
            pts.push(Pos2::new(c.x + r * angle.cos(), c.y + r * angle.sin()));
        }
        painter.add(egui::Shape::closed_line(
            pts,
            Stroke::new(1.5_f32, BORDER_LIGHT),
        ));

        // Inner accent diamond
        let ir = r * 0.48_f32;
        let inner = vec![
            Pos2::new(c.x, c.y - ir),
            Pos2::new(c.x + ir, c.y),
            Pos2::new(c.x, c.y + ir),
            Pos2::new(c.x - ir, c.y),
        ];
        painter.add(egui::Shape::closed_line(
            inner,
            Stroke::new(1.4_f32, ACCENT_BLUE),
        ));
        painter.circle_filled(c, 2.2_f32, ACCENT_BLUE);
    }

    fn paint_thinking_ring(ui: &mut Ui, time: f64) {
        let size = 18.0_f32;
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
        let painter = ui.painter();
        let c = rect.center();
        let orbit_r = 6.5_f32;

        painter.circle_stroke(
            c,
            orbit_r,
            Stroke::new(1.1_f32, ACCENT_BLUE.gamma_multiply(0.30_f32)),
        );

        let base_angle = (time * 3.2) as f32;
        for i in 0..3 {
            let angle = base_angle + (i as f32) * (std::f32::consts::TAU / 3.0_f32);
            let node_pos = Pos2::new(c.x + orbit_r * angle.cos(), c.y + orbit_r * angle.sin());
            let node_alpha = 0.55_f32 + 0.45_f32 * ((i as f32) * 0.35_f32);
            painter.circle_filled(node_pos, 1.8_f32, ACCENT_BLUE.gamma_multiply(node_alpha));
        }

        let core_pulse = ((time * 4.5).sin() * 0.5 + 0.5) as f32;
        painter.circle_filled(
            c,
            3.2_f32 + core_pulse * 1.1_f32,
            ACCENT_BLUE.gamma_multiply(0.22_f32 * core_pulse),
        );
        painter.circle_filled(c, 1.9_f32 + core_pulse * 0.7_f32, ACCENT_BLUE);
    }

    fn paint_shimmer_thinking_badge(ui: &mut Ui, time: f64) {
        let text = "Thinking...";
        let font = egui::FontId::proportional(12.0_f32);
        let galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font.clone(), TEXT_PRIMARY));
        let pad_x = 10.0_f32;
        let pad_y = 3.0_f32;
        let pill_size = Vec2::new(galley.size().x + pad_x * 2.0_f32, galley.size().y + pad_y * 2.0_f32);
        let (pill_rect, _) = ui.allocate_exact_size(pill_size, egui::Sense::hover());

        let painter = ui.painter();
        painter.rect(
            pill_rect,
            Rounding::same(10.0_f32),
            BG_CARD,
            Stroke::new(1.0_f32, ACCENT_BLUE.gamma_multiply(0.45_f32)),
        );

        let phase = (time * 1.4).fract() as f32;
        let sweep_w = 24.0_f32;
        let sweep_x = pill_rect.left() - sweep_w + phase * (pill_rect.width() + sweep_w * 2.0_f32);
        let skew = 8.0_f32;
        let clipped = painter.with_clip_rect(pill_rect);
        clipped.add(egui::Shape::convex_polygon(
            vec![
                Pos2::new(sweep_x, pill_rect.top()),
                Pos2::new(sweep_x + sweep_w, pill_rect.top()),
                Pos2::new(sweep_x + sweep_w - skew, pill_rect.bottom()),
                Pos2::new(sweep_x - skew, pill_rect.bottom()),
            ],
            ACCENT_BLUE.gamma_multiply(0.22_f32),
            Stroke::NONE,
        ));

        painter.text(
            pill_rect.center(),
            egui::Align2::CENTER_CENTER,
            text,
            font,
            TEXT_PRIMARY,
        );
    }

    fn render_user_pill(ui: &mut Ui, prompt: &str) {
        Self::render_user_pill_with_alpha(ui, prompt, 1.0_f32);
    }

    fn render_user_pill_with_alpha(ui: &mut Ui, prompt: &str, alpha: f32) {
        let col_w = ui.available_width();
        let max_w = col_w.min(MAX_CONTENT_WIDTH);
        let user_bubble = (max_w * 0.85_f32).max(160.0_f32).min(max_w);
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(user_bubble, 0.0_f32),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_max_width(user_bubble);
                    Frame::none()
                        .fill(BG_CARD.gamma_multiply(alpha))
                        .stroke(Stroke::new(1.0_f32, BORDER_COLOR.gamma_multiply(alpha)))
                        .rounding(Rounding::same(8.0_f32))
                        .inner_margin(Margin::symmetric(14.0_f32, 10.0_f32))
                        .show(ui, |ui| {
                            let inner_w = (user_bubble - 28.0_f32).max(60.0_f32);
                            ui.set_max_width(inner_w);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(prompt)
                                        .color(TEXT_PRIMARY.gamma_multiply(alpha))
                                        .size(14.0_f32),
                                )
                                .wrap(),
                            );
                        });
                },
            );
        });
    }

    fn centered_column(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
        let avail = ui.available_width();
        Self::centered_column_w(ui, avail, add_contents);
    }

    fn centered_column_w(ui: &mut Ui, panel_w: f32, add_contents: impl FnOnce(&mut Ui)) {
        let side_pad_min = if panel_w < 420.0_f32 { 8.0_f32 } else { 16.0_f32 };
        let usable = (panel_w - side_pad_min * 2.0_f32).max(180.0_f32);
        let content_width = usable.min(860.0_f32).min(panel_w);
        let side_pad = ((panel_w - content_width) * 0.5_f32).max(0.0_f32);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0_f32;
            if side_pad > 0.0_f32 {
                ui.add_space(side_pad);
            }
            ui.allocate_ui_with_layout(
                Vec2::new(content_width, 0.0_f32),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_width(content_width);
                    ui.set_max_width(content_width);
                    add_contents(ui);
                },
            );
        });
    }

    fn hairline_divider_with_alpha(ui: &mut Ui, alpha: f32) {
        let rect = ui.available_rect_before_wrap();
        let y = rect.top();
        ui.painter().line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            Stroke::new(1.0_f32, BORDER_COLOR.gamma_multiply(alpha)),
        );
    }

    fn status_dot(ui: &mut Ui, color: Color32, radius: f32) {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(radius * 2.0 + 4.0), egui::Sense::hover());
        ui.painter().circle_filled(rect.center(), radius, color);
    }

    /// Renders the floating rounded bottom composer
    pub fn render_composer(
        ui: &mut Ui,
        user_input: &mut String,
        is_running: bool,
        active_model_name: &str,
        active_preset: ModelPreset,
        workspace_path: &str,
        files: &[WorkspaceFileEntry],
        git_status: &Option<GitStatusSummary>,
        status_banner: &Option<(String, bool)>,
        on_run_clicked: &mut bool,
        on_cancel_clicked: &mut bool,
        on_model_clicked: &mut bool,
        on_preset_selected: &mut Option<ModelPreset>,
    ) {
        let avail = ui.available_width();
        let max_w = avail.min(800.0_f32);
        let side_pad = ((avail - max_w) * 0.5_f32).max(0.0_f32);

        ui.horizontal(|ui| {
            if side_pad > 0.0_f32 {
                ui.add_space(side_pad);
            }

            ui.allocate_ui(Vec2::new(max_w, 0.0_f32), |ui| {
                ui.vertical(|ui| {
                    // Subtle status or error line above composer
                    if let Some((ref msg, is_err)) = status_banner {
                        let color = if *is_err { ACCENT_RED } else { ACCENT_GREEN };
                        ui.horizontal(|ui| {
                            ui.add_space(6.0_f32);
                            Self::status_dot(ui, color, 3.0_f32);
                            ui.label(egui::RichText::new(msg).color(color).small());
                        });
                        ui.add_space(4.0_f32);
                    }

                    let frame_resp = Frame::none()
                        .fill(BG_SURFACE)
                        .stroke(Stroke::new(1.2_f32, BORDER_LIGHT))
                        .rounding(Rounding::same(16.0_f32))
                        .inner_margin(Margin::symmetric(16.0_f32, 14.0_f32))
                        .show(ui, |ui| {
                            // Top micro-row: This Computer | project folder (path tooltip) | git branch
                            ui.horizontal(|ui| {
                                let is_default_ws = workspace_path
                                    .to_lowercase()
                                    .ends_with("oxide\\workspace")
                                    || workspace_path.to_lowercase().ends_with("oxide/workspace");
                                let folder_name = if is_default_ws {
                                    "Default Workspace".to_string()
                                } else {
                                    Path::new(workspace_path)
                                        .file_name()
                                        .map(|n| n.to_string_lossy().to_string())
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or_else(|| "Default Workspace".to_string())
                                };

                                ui.label(
                                    egui::RichText::new("This Computer")
                                        .color(TEXT_MUTED)
                                        .size(12.0_f32),
                                );
                                ui.label(
                                    egui::RichText::new("|")
                                        .color(BORDER_LIGHT)
                                        .size(12.0_f32),
                                );
                                ui.label(
                                    egui::RichText::new(&folder_name)
                                        .color(TEXT_SECONDARY)
                                        .size(12.0_f32),
                                )
                                .on_hover_text(format!("{} ({})", folder_name, workspace_path));

                                if max_w >= 460.0_f32 && !workspace_path.is_empty() {
                                    let short_path = if workspace_path.len() > 38 {
                                        format!("...{}", &workspace_path[workspace_path.len() - 35..])
                                    } else {
                                        workspace_path.to_string()
                                    };
                                    ui.label(
                                        egui::RichText::new(format!("({})", short_path))
                                            .color(TEXT_DIM)
                                            .size(11.5_f32),
                                    )
                                    .on_hover_text(workspace_path);
                                }

                                if let Some(ref git) = git_status {
                                    if git.initialized && !git.branch.is_empty() {
                                        ui.label(
                                            egui::RichText::new("|")
                                                .color(BORDER_LIGHT)
                                                .size(12.0_f32),
                                        );
                                        ui.label(
                                            egui::RichText::new(&git.branch)
                                                .color(TEXT_SECONDARY)
                                                .size(12.0_f32),
                                        );
                                    }
                                }
                            });

                            ui.add_space(8.0_f32);

                            // Middle: Clean borderless multiline input
                            let text_edit = egui::TextEdit::multiline(user_input)
                                .id(egui::Id::new("composer_text_input"))
                                .frame(false)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                .hint_text(
                                    egui::RichText::new(
                                        "Ask anything, @ to mention, / for actions",
                                    )
                                    .color(TEXT_MUTED),
                                );

                            let text_resp = ui.add(text_edit);
                            let has_focus = text_resp.has_focus();
                            let slash_popup_active = Self::has_slash_trigger(user_input);
                            let at_popup_active = !slash_popup_active && Self::has_at_trigger(user_input);
                            let enter_pressed = has_focus
                                && !slash_popup_active
                                && !at_popup_active
                                && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift);

                            if enter_pressed && !is_running && !user_input.trim().is_empty() {
                                *on_run_clicked = true;
                            }

                            ui.add_space(10.0_f32);

                            // Bottom toolbar inside composer
                            ui.horizontal(|ui| {
                                // Left: + Add Context menu + active model pill
                                let (plus_rect, plus_resp) = ui.allocate_exact_size(
                                    Vec2::new(32.0_f32, 32.0_f32),
                                    egui::Sense::click(),
                                );
                                if plus_resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                let plus_hov = ui.ctx().animate_bool_with_time(
                                    plus_resp.id.with("hov"),
                                    plus_resp.hovered(),
                                    0.15_f32,
                                );
                                let plus_scale = if plus_resp.is_pointer_button_down_on() {
                                    0.98_f32
                                } else {
                                    1.0_f32
                                };
                                let plus_draw_rect = egui::Rect::from_center_size(
                                    plus_rect.center(),
                                    plus_rect.size() * plus_scale,
                                );
                                ui.painter().rect(
                                    plus_draw_rect,
                                    Rounding::same(8.0_f32),
                                    lerp_color(BG_CARD, BG_CARD_HOVER, plus_hov),
                                    Stroke::new(1.0_f32, lerp_color(BORDER_LIGHT, ACCENT_BLUE, plus_hov)),
                                );
                                ui.painter().text(
                                    plus_draw_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "+",
                                    egui::FontId::proportional(16.0_f32),
                                    lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, plus_hov),
                                );

                                let add_ctx_open_id = egui::Id::new("composer_add_context_open");
                                let add_ctx_sub_id = egui::Id::new("composer_add_context_sub");
                                let mut add_ctx_open = ui
                                    .ctx()
                                    .data(|d| d.get_temp::<bool>(add_ctx_open_id))
                                    .unwrap_or(false);
                                if plus_resp.clicked() {
                                    add_ctx_open = !add_ctx_open;
                                    ui.ctx().data_mut(|d| {
                                        d.insert_temp(add_ctx_open_id, add_ctx_open);
                                        d.insert_temp(add_ctx_sub_id, 0_u8);
                                    });
                                }

                                if add_ctx_open {
                                    Self::render_add_context_popup(
                                        ui.ctx(),
                                        plus_rect,
                                        user_input,
                                        files,
                                        &mut add_ctx_open,
                                    );
                                    ui.ctx().data_mut(|d| d.insert_temp(add_ctx_open_id, add_ctx_open));
                                }

                                ui.add_space(6.0_f32);

                                let raw_model_label = if active_model_name.trim().is_empty() {
                                    "Select Model"
                                } else {
                                    active_model_name.trim()
                                };
                                let pill_max_w = (max_w - 150.0_f32).max(90.0_f32);
                                let max_text_w = (pill_max_w - 24.0_f32).max(40.0_f32);
                                let model_font = egui::FontId::proportional(13.5_f32);
                                let mut display_label = raw_model_label.to_string();
                                let mut model_galley = ui.fonts(|f| {
                                    f.layout_no_wrap(
                                        display_label.clone(),
                                        model_font.clone(),
                                        TEXT_SECONDARY,
                                    )
                                });
                                if model_galley.size().x > max_text_w {
                                    let ratio = (max_text_w / model_galley.size().x.max(1.0_f32))
                                        .clamp(0.0_f32, 1.0_f32);
                                    let total_chars = raw_model_label.chars().count();
                                    let keep_chars = ((total_chars as f32) * ratio).floor() as usize;
                                    let mut char_count =
                                        keep_chars.saturating_sub(3).max(4).min(total_chars);
                                    loop {
                                        let truncated: String =
                                            raw_model_label.chars().take(char_count).collect();
                                        let candidate = if char_count < total_chars {
                                            format!("{}...", truncated)
                                        } else {
                                            truncated
                                        };
                                        let g = ui.fonts(|f| {
                                            f.layout_no_wrap(
                                                candidate.clone(),
                                                model_font.clone(),
                                                TEXT_SECONDARY,
                                            )
                                        });
                                        if g.size().x <= max_text_w || char_count <= 2 {
                                            display_label = candidate;
                                            model_galley = g;
                                            break;
                                        }
                                        char_count -= 1;
                                    }
                                }
                                let pill_w =
                                    (model_galley.size().x + 24.0_f32).clamp(80.0_f32, pill_max_w);
                                let (model_rect, model_resp) = ui.allocate_exact_size(
                                    Vec2::new(pill_w, 32.0_f32),
                                    egui::Sense::click(),
                                );
                                if model_resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                let model_hov = ui.ctx().animate_bool_with_time(
                                    model_resp.id.with("hov"),
                                    model_resp.hovered(),
                                    0.15_f32,
                                );
                                let model_scale = if model_resp.is_pointer_button_down_on() {
                                    0.98_f32
                                } else {
                                    1.0_f32
                                };
                                let model_draw_rect = egui::Rect::from_center_size(
                                    model_rect.center(),
                                    model_rect.size() * model_scale,
                                );
                                ui.painter().rect(
                                    model_draw_rect,
                                    Rounding::same(8.0_f32),
                                    lerp_color(BG_CARD, BG_CARD_HOVER, model_hov),
                                    Stroke::new(
                                        1.0_f32,
                                        lerp_color(BORDER_LIGHT, ACCENT_BLUE, model_hov),
                                    ),
                                );
                                ui.painter().text(
                                    model_draw_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    &display_label,
                                    model_font,
                                    lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, model_hov),
                                );

                                if model_resp.on_hover_text("Open Model Hub").clicked() {
                                    *on_model_clicked = true;
                                }

                                // 1-Click Model Preset selector pill
                                if max_w >= 420.0_f32 {
                                    ui.add_space(6.0_f32);
                                    let preset_btn = egui::Button::new(
                                        egui::RichText::new(active_preset.label())
                                            .size(12.0_f32)
                                            .color(ACCENT_BLUE),
                                    )
                                    .fill(BG_CARD)
                                    .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                                    .rounding(Rounding::same(8.0_f32))
                                    .min_size(Vec2::new(0.0_f32, 32.0_f32));
                                    let preset_resp = ui
                                        .add(preset_btn)
                                        .on_hover_text("Switch 1-click Agent Model Profile");
                                    let popup_id = egui::Id::new("composer_preset_popup");
                                    if preset_resp.clicked() {
                                        ui.memory_mut(|m| m.toggle_popup(popup_id));
                                    }
                                    egui::popup_below_widget(
                                        ui,
                                        popup_id,
                                        &preset_resp,
                                        egui::PopupCloseBehavior::CloseOnClick,
                                        |ui| {
                                            ui.set_min_width(160.0_f32);
                                            for p in [
                                                ModelPreset::Fast7B,
                                                ModelPreset::Balanced14B7B,
                                                ModelPreset::CloudMax,
                                            ] {
                                                let selected = p == active_preset;
                                                if ui
                                                    .selectable_label(selected, p.label())
                                                    .clicked()
                                                {
                                                    *on_preset_selected = Some(p);
                                                }
                                            }
                                        },
                                    );
                                }

                                // Right: status indicator + circular Send / Stop button
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if is_running {
                                        if Self::circular_stop_button(ui) {
                                            *on_cancel_clicked = true;
                                        }
                                        if max_w >= 380.0_f32 {
                                            ui.add_space(10.0_f32);
                                            ui.label(
                                                egui::RichText::new("Running")
                                                    .color(TEXT_SECONDARY)
                                                    .size(12.5_f32),
                                            );
                                            Self::status_dot(ui, ACCENT_GREEN, 3.0_f32);
                                        }
                                    } else {
                                        let can_send = !user_input.trim().is_empty();
                                        if Self::circular_send_button(ui, can_send) && can_send {
                                            *on_run_clicked = true;
                                        }
                                        if max_w >= 380.0_f32 {
                                            ui.add_space(10.0_f32);
                                            ui.label(
                                                egui::RichText::new("Autonomous")
                                                    .color(TEXT_MUTED)
                                                    .size(12.5_f32),
                                            );
                                        }
                                    }
                                });
                            });
                            has_focus
                        });

                    let focus_t = ui.ctx().animate_bool_with_time(
                        egui::Id::new("composer_focus"),
                        frame_resp.inner,
                        0.15_f32,
                    );
                    if focus_t > 0.01_f32 {
                        let card_rect = frame_resp.response.rect;
                        let painter = ui.painter();
                        painter.rect_stroke(
                            card_rect.expand(2.5_f32),
                            Rounding::same(18.5_f32),
                            Stroke::new(3.0_f32, ACCENT_BLUE.gamma_multiply(0.18_f32 * focus_t)),
                        );
                        painter.rect_stroke(
                            card_rect,
                            Rounding::same(16.0_f32),
                            Stroke::new(
                                1.3_f32,
                                lerp_color(BORDER_LIGHT, ACCENT_BLUE, focus_t * 0.85_f32),
                            ),
                        );
                    }

                    // Render / slash-command or @ mention autocomplete popup above the composer
                    if Self::has_slash_trigger(user_input) {
                        Self::render_slash_autocomplete(
                            ui.ctx(),
                            frame_resp.response.rect,
                            user_input,
                        );
                    } else if Self::has_at_trigger(user_input) {
                        Self::render_at_autocomplete(
                            ui.ctx(),
                            frame_resp.response.rect,
                            user_input,
                            files,
                        );
                    }
                });
            });
        });

        ui.add_space(8.0_f32);
    }

    fn circular_send_button(ui: &mut Ui, enabled: bool) -> bool {
        let size = Vec2::splat(34.0_f32);
        let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
        if resp.hovered() && enabled {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        let hover_t = ui.ctx().animate_bool_with_time(
            resp.id.with("hov"),
            resp.hovered() && enabled,
            0.15_f32,
        );
        let is_pressed = enabled && resp.is_pointer_button_down_on();
        let scale = if is_pressed { 0.96_f32 } else { 1.0_f32 };

        let fill = if !enabled {
            Color32::from_rgb(71, 85, 105)
        } else {
            lerp_color(Color32::from_rgb(241, 245, 249), Color32::WHITE, hover_t)
        };

        let painter = ui.painter();
        let center = rect.center();
        let radius = rect.width() * 0.5_f32 * scale;
        painter.circle_filled(center, radius, fill);

        // Dark up-arrow nudged upward smoothly on hover
        let arrow_c = Pos2::new(center.x, center.y - 1.5_f32 * hover_t);
        let stroke = Stroke::new(2.0_f32, BG_DARK);
        painter.line_segment(
            [
                Pos2::new(arrow_c.x, arrow_c.y + 6.0_f32),
                Pos2::new(arrow_c.x, arrow_c.y - 6.0_f32),
            ],
            stroke,
        );
        painter.line_segment(
            [
                Pos2::new(arrow_c.x - 4.5_f32, arrow_c.y - 1.5_f32),
                Pos2::new(arrow_c.x, arrow_c.y - 6.0_f32),
            ],
            stroke,
        );
        painter.line_segment(
            [
                Pos2::new(arrow_c.x + 4.5_f32, arrow_c.y - 1.5_f32),
                Pos2::new(arrow_c.x, arrow_c.y - 6.0_f32),
            ],
            stroke,
        );

        resp.clicked()
    }

    fn circular_stop_button(ui: &mut Ui) -> bool {
        let size = Vec2::splat(34.0_f32);
        let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        let hover_t = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("hov"), resp.hovered(), 0.15_f32);
        let scale = if resp.is_pointer_button_down_on() {
            0.96_f32
        } else {
            1.0_f32
        };
        let fill = lerp_color(ACCENT_RED, Color32::from_rgb(248, 113, 113), hover_t);

        let painter = ui.painter();
        let center = rect.center();
        painter.circle_filled(center, rect.width() * 0.5_f32 * scale, fill);

        // White stop square
        let sq = egui::Rect::from_center_size(center, Vec2::splat(11.0_f32 * scale));
        painter.rect_filled(sq, Rounding::same(2.5_f32), Color32::WHITE);

        resp.clicked()
    }

    fn current_slash_token(input: &str) -> Option<&str> {
        let trimmed = input.trim_start();
        if trimmed.starts_with('/') && !trimmed.contains(char::is_whitespace) {
            return Some(trimmed);
        }
        if let Some(last_ws) = input.rfind(char::is_whitespace) {
            let tail = &input[last_ws + 1..];
            if tail.starts_with('/') {
                return Some(tail);
            }
        }
        None
    }

    fn has_slash_trigger(input: &str) -> bool {
        Self::current_slash_token(input).is_some()
    }

    fn current_at_token(input: &str) -> Option<&str> {
        let last_token = input
            .rsplit(char::is_whitespace)
            .next()
            .unwrap_or("");
        if last_token.starts_with('@') {
            Some(&last_token[1..])
        } else {
            None
        }
    }

    fn has_at_trigger(input: &str) -> bool {
        Self::current_at_token(input).is_some()
    }

    fn render_slash_autocomplete(
        ctx: &egui::Context,
        composer_rect: egui::Rect,
        user_input: &mut String,
    ) {
        let Some(token) = Self::current_slash_token(user_input).map(|s| s.to_lowercase()) else {
            return;
        };

        let all_cmds = [
            ("/plan", "Generate architectural blueprint without editing"),
            ("/fix", "Debug and fix a build or runtime error"),
            ("/btw", "Ask a quick side question without running tools"),
            ("/build", "Compile and verify the project build"),
            ("/test", "Run project test suite and report results"),
            ("/clear", "Start a new conversation"),
            ("/search", "Search workspace symbols and files"),
            ("/review", "Review recent changes and git diff"),
        ];

        let filtered: Vec<(&str, &str)> = all_cmds
            .into_iter()
            .filter(|(cmd, _)| cmd.starts_with(&token))
            .collect();

        if filtered.is_empty() {
            return;
        }

        let sel_id = egui::Id::new("slash_ac_idx");
        let mut sel_idx = ctx.data(|d| d.get_temp::<usize>(sel_id)).unwrap_or(0);
        if sel_idx >= filtered.len() {
            sel_idx = 0;
        }

        if ctx.input(|i| i.key_pressed(Key::ArrowDown)) {
            sel_idx = (sel_idx + 1) % filtered.len();
        }
        if ctx.input(|i| i.key_pressed(Key::ArrowUp)) {
            sel_idx = if sel_idx == 0 {
                filtered.len() - 1
            } else {
                sel_idx - 1
            };
        }
        ctx.data_mut(|d| d.insert_temp(sel_id, sel_idx));

        let accept_key = ctx.input(|i| i.key_pressed(Key::Tab) || (i.key_pressed(Key::Enter) && !i.modifiers.shift));
        let mut chosen: Option<&str> = if accept_key {
            Some(filtered[sel_idx].0)
        } else {
            None
        };

        let popup_w = 340.0_f32.min(composer_rect.width());
        let row_h = 34.0_f32;
        let popup_h = (filtered.len() as f32) * row_h + 36.0_f32;
        let pos = Pos2::new(
            composer_rect.left() + 8.0_f32,
            (composer_rect.top() - popup_h - 6.0_f32).max(8.0_f32),
        );

        egui::Area::new(egui::Id::new("slash_autocomplete_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                Frame::none()
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(1.0_f32, BORDER_LIGHT))
                    .rounding(Rounding::same(10.0_f32))
                    .inner_margin(Margin::same(8.0_f32))
                    .show(ui, |ui| {
                        ui.set_width(popup_w);
                        ui.label(
                            egui::RichText::new("Actions")
                                .size(11.5_f32)
                                .color(TEXT_MUTED),
                        );
                        ui.add_space(4.0_f32);
                        for (idx, (cmd, desc)) in filtered.iter().enumerate() {
                            let is_sel = idx == sel_idx;
                            let (r, resp) = ui.allocate_exact_size(
                                Vec2::new(popup_w, 30.0_f32),
                                egui::Sense::click(),
                            );
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            let bg = if is_sel || resp.hovered() {
                                BG_CARD_HOVER
                            } else {
                                Color32::TRANSPARENT
                            };
                            ui.painter().rect_filled(r, Rounding::same(6.0_f32), bg);
                            ui.painter().text(
                                Pos2::new(r.left() + 8.0_f32, r.center().y),
                                egui::Align2::LEFT_CENTER,
                                cmd,
                                egui::FontId::proportional(13.5_f32),
                                ACCENT_BLUE,
                            );
                            ui.painter().text(
                                Pos2::new(r.left() + 78.0_f32, r.center().y),
                                egui::Align2::LEFT_CENTER,
                                desc,
                                egui::FontId::proportional(12.0_f32),
                                TEXT_MUTED,
                            );
                            if resp.clicked() {
                                chosen = Some(cmd);
                            }
                        }
                    });
            });

        if let Some(cmd) = chosen {
            let replace_start = user_input
                .rfind(char::is_whitespace)
                .map(|i| i + 1)
                .unwrap_or(0);
            user_input.replace_range(replace_start.., &format!("{} ", cmd));
            ctx.memory_mut(|m| m.request_focus(egui::Id::new("composer_text_input")));
        }
    }

    fn render_at_autocomplete(
        ctx: &egui::Context,
        composer_rect: egui::Rect,
        user_input: &mut String,
        files: &[WorkspaceFileEntry],
    ) {
        let Some(query) = Self::current_at_token(user_input).map(|s| s.to_lowercase()) else {
            return;
        };

        let filtered: Vec<&WorkspaceFileEntry> = files
            .iter()
            .filter(|f| query.is_empty() || f.name.to_lowercase().contains(&query))
            .take(8)
            .collect();

        if filtered.is_empty() {
            return;
        }

        let mut chosen: Option<String> = None;
        let popup_w = 300.0_f32.min(composer_rect.width());
        let popup_h = (filtered.len() as f32) * 30.0_f32 + 36.0_f32;
        let pos = Pos2::new(
            composer_rect.left() + 8.0_f32,
            (composer_rect.top() - popup_h - 6.0_f32).max(8.0_f32),
        );

        egui::Area::new(egui::Id::new("at_autocomplete_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                Frame::none()
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(1.0_f32, BORDER_LIGHT))
                    .rounding(Rounding::same(10.0_f32))
                    .inner_margin(Margin::same(8.0_f32))
                    .show(ui, |ui| {
                        ui.set_width(popup_w);
                        ui.label(
                            egui::RichText::new("Mention File or Folder")
                                .size(11.5_f32)
                                .color(TEXT_MUTED),
                        );
                        ui.add_space(4.0_f32);
                        for entry in &filtered {
                            let (r, resp) = ui.allocate_exact_size(
                                Vec2::new(popup_w, 28.0_f32),
                                egui::Sense::click(),
                            );
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if resp.hovered() {
                                ui.painter().rect_filled(r, Rounding::same(6.0_f32), BG_CARD_HOVER);
                            }
                            let icon_r = egui::Rect::from_center_size(
                                Pos2::new(r.left() + 14.0_f32, r.center().y),
                                Vec2::splat(13.0_f32),
                            );
                            if entry.is_dir {
                                draw_icon_folder(ui.painter(), icon_r, ACCENT_BLUE);
                            } else {
                                draw_icon_file(ui.painter(), icon_r, TEXT_MUTED);
                            }
                            ui.painter().text(
                                Pos2::new(r.left() + 28.0_f32, r.center().y),
                                egui::Align2::LEFT_CENTER,
                                &entry.relative_path,
                                egui::FontId::proportional(13.0_f32),
                                TEXT_PRIMARY,
                            );
                            if resp.clicked() {
                                chosen = Some(entry.relative_path.clone());
                            }
                        }
                    });
            });

        if let Some(rel) = chosen {
            let replace_start = user_input
                .rfind('@')
                .unwrap_or(user_input.len());
            user_input.replace_range(replace_start.., &format!("@{} ", rel));
            ctx.memory_mut(|m| m.request_focus(egui::Id::new("composer_text_input")));
        }
    }

    fn render_add_context_popup(
        ctx: &egui::Context,
        plus_rect: egui::Rect,
        user_input: &mut String,
        files: &[WorkspaceFileEntry],
        is_open: &mut bool,
    ) {
        let sub_id = egui::Id::new("composer_add_context_sub");
        let mut sub_mode = ctx.data(|d| d.get_temp::<u8>(sub_id)).unwrap_or(0);

        let popup_w = 210.0_f32;
        let est_h = if sub_mode == 0 { 195.0_f32 } else { 220.0_f32 };
        let pos = Pos2::new(
            plus_rect.left().max(8.0_f32),
            (plus_rect.top() - est_h - 8.0_f32).max(8.0_f32),
        );

        let mut close_now = false;
        let area_resp = egui::Area::new(egui::Id::new("composer_add_context_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                Frame::none()
                    .fill(BG_SURFACE)
                    .stroke(Stroke::new(1.0_f32, BORDER_LIGHT))
                    .rounding(Rounding::same(12.0_f32))
                    .inner_margin(Margin::same(8.0_f32))
                    .show(ui, |ui| {
                        ui.set_width(popup_w);

                        if sub_mode == 0 {
                            ui.label(
                                egui::RichText::new("Add Context")
                                    .size(12.0_f32)
                                    .color(TEXT_MUTED),
                            );
                            ui.add_space(4.0_f32);

                            if Self::context_menu_row(ui, popup_w, "Files", |p, r, c| draw_icon_file(p, r, c)) {
                                sub_mode = 1;
                            }
                            if Self::context_menu_row(ui, popup_w, "Folder", |p, r, c| draw_icon_folder(p, r, c)) {
                                sub_mode = 2;
                            }
                            if Self::context_menu_row(ui, popup_w, "Mentions (@)", |p, r, c| draw_icon_search(p, r, c)) {
                                if !user_input.is_empty() && !user_input.ends_with(' ') {
                                    user_input.push(' ');
                                }
                                user_input.push('@');
                                ctx.memory_mut(|m| m.request_focus(egui::Id::new("composer_text_input")));
                                close_now = true;
                            }
                            if Self::context_menu_row(ui, popup_w, "Actions (/)", |p, r, c| draw_icon_sparkles(p, r, c)) {
                                if !user_input.is_empty() && !user_input.ends_with(' ') {
                                    user_input.push(' ');
                                }
                                user_input.push('/');
                                ctx.memory_mut(|m| m.request_focus(egui::Id::new("composer_text_input")));
                                close_now = true;
                            }
                            if Self::context_menu_row(ui, popup_w, "Clear Input", |p, r, c| draw_icon_close(p, r, c)) {
                                user_input.clear();
                                close_now = true;
                            }
                        } else {
                            let is_dir_mode = sub_mode == 2;
                            ui.horizontal(|ui| {
                                if ui.small_button("< Back").clicked() {
                                    sub_mode = 0;
                                }
                                ui.label(
                                    egui::RichText::new(if is_dir_mode { "Select Folder" } else { "Select File" })
                                        .size(12.0_f32)
                                        .color(TEXT_MUTED),
                                );
                            });
                            ui.add_space(4.0_f32);

                            let matching: Vec<&WorkspaceFileEntry> = files
                                .iter()
                                .filter(|f| f.is_dir == is_dir_mode)
                                .take(24)
                                .collect();
                            if matching.is_empty() {
                                ui.label(
                                    egui::RichText::new("No items in workspace")
                                        .size(12.0_f32)
                                        .color(TEXT_DIM),
                                );
                            } else {
                                ScrollArea::vertical().max_height(165.0_f32).show(ui, |ui| {
                                    for entry in matching {
                                        if Self::context_menu_row(
                                            ui,
                                            popup_w - 8.0_f32,
                                            &entry.name,
                                            |p, r, c| {
                                                if is_dir_mode {
                                                    draw_icon_folder(p, r, c);
                                                } else {
                                                    draw_icon_file(p, r, c);
                                                }
                                            },
                                        ) {
                                            if !user_input.is_empty() && !user_input.ends_with(' ') {
                                                user_input.push(' ');
                                            }
                                            user_input.push_str(&format!("@{} ", entry.relative_path));
                                            ctx.memory_mut(|m| m.request_focus(egui::Id::new("composer_text_input")));
                                            close_now = true;
                                        }
                                    }
                                });
                            }
                        }
                    });
            });

        ctx.data_mut(|d| d.insert_temp(sub_id, sub_mode));

        if close_now || ctx.input(|i| i.key_pressed(Key::Escape)) {
            *is_open = false;
        } else if ctx.input(|i| i.pointer.any_pressed()) {
            if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                if !area_resp.response.rect.contains(pos) && !plus_rect.contains(pos) {
                    *is_open = false;
                }
            }
        }
    }

    fn context_menu_row(
        ui: &mut Ui,
        width: f32,
        label: &str,
        draw_icon: impl FnOnce(&egui::Painter, egui::Rect, Color32),
    ) -> bool {
        let (r, resp) = ui.allocate_exact_size(Vec2::new(width, 30.0_f32), egui::Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            ui.painter().rect_filled(r, Rounding::same(6.0_f32), BG_CARD_HOVER);
        }
        let icon_r = egui::Rect::from_center_size(
            Pos2::new(r.left() + 14.0_f32, r.center().y),
            Vec2::splat(14.0_f32),
        );
        draw_icon(
            ui.painter(),
            icon_r,
            if resp.hovered() { TEXT_PRIMARY } else { TEXT_MUTED },
        );
        ui.painter().text(
            Pos2::new(r.left() + 30.0_f32, r.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(13.5_f32),
            if resp.hovered() { TEXT_PRIMARY } else { TEXT_SECONDARY },
        );
        resp.clicked()
    }

    /// Renders assistant markdown replies with fenced code blocks, headings, bullets,
    /// inline code pills, and clickable workspace file chips.
    fn render_rich_markdown(
        ui: &mut Ui,
        text: &str,
        on_open_file: &mut Option<String>,
        on_run_in_terminal: &mut Option<String>,
    ) {
        let lines: Vec<&str> = text.lines().collect();
        let mut i = 0;
        let mut block_idx = 0usize;

        while i < lines.len() {
            let line = lines[i];
            let trimmed = line.trim();

            if let Some(after_fence) = trimmed.strip_prefix("```") {
                let lang = after_fence.trim();
                let mut code_lines = Vec::new();
                i += 1;
                while i < lines.len() {
                    if lines[i].trim().starts_with("```") {
                        i += 1;
                        break;
                    }
                    code_lines.push(lines[i]);
                    i += 1;
                }
                let code_text = code_lines.join("\n");
                let cur_block = block_idx;
                block_idx += 1;
                let copy_id = egui::Id::new("code_block_copied").with(cur_block).with(code_text.len());
                let now = ui.ctx().input(|inp| inp.time);
                let copied_at = ui.ctx().data(|d| d.get_temp::<f64>(copy_id));
                let just_copied = copied_at.map(|t| (now - t) < 1.8).unwrap_or(false);

                Frame::none()
                    .fill(BG_DARK)
                    .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                    .rounding(Rounding::same(8.0_f32))
                    .inner_margin(Margin::same(10.0_f32))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        // Header bar with language badge + Copy + Run in Terminal
                        ui.horizontal(|ui| {
                            let badge_txt = if lang.is_empty() { "code" } else { lang };
                            Frame::none()
                                .fill(BG_SURFACE)
                                .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                                .rounding(Rounding::same(4.0_f32))
                                .inner_margin(Margin::symmetric(6.0_f32, 2.0_f32))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(badge_txt)
                                            .color(TEXT_MUTED)
                                            .small()
                                            .monospace(),
                                    );
                                });

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("Run in Terminal")
                                                .size(11.0_f32)
                                                .color(ACCENT_BLUE),
                                        )
                                        .fill(BG_SURFACE)
                                        .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                                        .rounding(Rounding::same(4.0_f32)),
                                    )
                                    .clicked()
                                {
                                    *on_run_in_terminal = Some(code_text.clone());
                                }

                                let copy_label = if just_copied { "Copied!" } else { "Copy" };
                                let copy_col = if just_copied { ACCENT_GREEN } else { TEXT_SECONDARY };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new(copy_label)
                                                .size(11.0_f32)
                                                .color(copy_col),
                                        )
                                        .fill(BG_SURFACE)
                                        .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                                        .rounding(Rounding::same(4.0_f32)),
                                    )
                                    .clicked()
                                {
                                    ui.ctx().copy_text(code_text.clone());
                                    ui.ctx().data_mut(|d| d.insert_temp(copy_id, now));
                                }
                            });
                        });
                        ui.add_space(6.0_f32);
                        ui.separator();
                        ui.add_space(6.0_f32);
                        ScrollArea::horizontal()
                            .id_salt(("chat_code_scroll", cur_block, code_text.len()))
                            .show(ui, |ui| {
                                for cl in &code_lines {
                                    let job = Self::highlight_code_line(cl, lang);
                                    ui.label(job);
                                }
                            });
                    });
                ui.add_space(6.0_f32);
                continue;
            }

            if let Some(heading) = trimmed
                .strip_prefix("### ")
                .or_else(|| trimmed.strip_prefix("## "))
                .or_else(|| trimmed.strip_prefix("# "))
            {
                ui.add_space(8.0_f32);
                ui.label(
                    egui::RichText::new(heading)
                        .strong()
                        .color(TEXT_PRIMARY)
                        .size(15.5_f32),
                );
                ui.add_space(4.0_f32);
                i += 1;
                continue;
            }

            let leading_spaces = line.len() - line.trim_start_matches(' ').len();
            let after_indent = &line[leading_spaces..];
            if let Some(bullet_text) = after_indent
                .strip_prefix("- ")
                .or_else(|| after_indent.strip_prefix("* "))
            {
                let level = (leading_spaces / 2) as f32;
                let row_w = ui.available_width();
                let indent_px = 14.0_f32 * level;
                let span_w = (row_w - indent_px - 16.0_f32).max(80.0_f32);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0_f32;
                    if indent_px > 0.0_f32 {
                        ui.add_space(indent_px);
                    }
                    let (dot_rect, _) = ui.allocate_exact_size(
                        Vec2::new(10.0_f32, 18.0_f32),
                        egui::Sense::hover(),
                    );
                    ui.painter()
                        .circle_filled(dot_rect.center(), 2.2_f32, TEXT_MUTED);
                    ui.allocate_ui_with_layout(
                        Vec2::new(span_w, 0.0_f32),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            ui.set_width(span_w);
                            ui.set_max_width(span_w);
                            Self::render_inline_spans(ui, bullet_text, on_open_file);
                        },
                    );
                });
                i += 1;
                continue;
            }

            if trimmed.is_empty() {
                ui.add_space(4.0_f32);
            } else {
                Self::render_inline_spans(ui, line, on_open_file);
            }
            i += 1;
        }
    }

    /// Parses and renders inline `**bold**` and `` `code` `` spans inside a wrapped row.
    fn render_inline_spans(ui: &mut Ui, line: &str, on_open_file: &mut Option<String>) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0_f32, 3.0_f32);
            let mut rest = line;

            while !rest.is_empty() {
                let next_bold = rest.find("**");
                let next_code = rest.find('`');
                let next_idx = match (next_bold, next_code) {
                    (Some(b), Some(c)) => Some(b.min(c)),
                    (Some(b), None) => Some(b),
                    (None, Some(c)) => Some(c),
                    (None, None) => None,
                };

                let Some(idx) = next_idx else {
                    Self::render_plain_segment(ui, rest);
                    break;
                };

                if idx > 0 {
                    Self::render_plain_segment(ui, &rest[..idx]);
                    rest = &rest[idx..];
                }

                if let Some(after_open) = rest.strip_prefix("**") {
                    if let Some(end) = after_open.find("**") {
                        let bold_seg = &after_open[..end];
                        ui.label(
                            egui::RichText::new(bold_seg)
                                .strong()
                                .color(TEXT_PRIMARY)
                                .size(14.0_f32),
                        );
                        rest = &after_open[end + 2..];
                    } else {
                        Self::render_plain_segment(ui, "**");
                        rest = after_open;
                    }
                } else if let Some(after_open) = rest.strip_prefix('`') {
                    if let Some(end) = after_open.find('`') {
                        let code = &after_open[..end];
                        if Self::is_workspace_file_path(code) {
                            Self::render_file_chip(ui, code, on_open_file);
                        } else {
                            Frame::none()
                                .fill(BG_CARD)
                                .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                                .rounding(Rounding::same(4.0_f32))
                                .inner_margin(Margin::symmetric(5.0_f32, 1.0_f32))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(code)
                                            .monospace()
                                            .color(TEXT_PRIMARY)
                                            .size(13.0_f32),
                                    );
                                });
                        }
                        rest = &after_open[end + 1..];
                    } else {
                        Self::render_plain_segment(ui, "`");
                        rest = after_open;
                    }
                }
            }
        });
    }

    fn render_plain_segment(ui: &mut Ui, seg: &str) {
        if seg.is_empty() {
            return;
        }
        let color = if seg.contains("Passed (exit code 0)") {
            ACCENT_GREEN
        } else if seg.contains("Failed (exit code") {
            ACCENT_RED
        } else if seg.contains("Skipped") {
            ACCENT_AMBER
        } else {
            TEXT_SECONDARY
        };
        ui.label(egui::RichText::new(seg).color(color).size(14.0_f32));
    }

    fn render_file_chip(ui: &mut Ui, path: &str, on_open_file: &mut Option<String>) {
        let font_id = egui::FontId::monospace(13.0_f32);
        let galley = ui
            .painter()
            .layout_no_wrap(path.to_string(), font_id, TEXT_PRIMARY);
        let icon_size = 12.0_f32;
        let pad_x = 6.0_f32;
        let pad_y = 2.0_f32;
        let gap = 4.0_f32;
        let total_size = Vec2::new(
            pad_x * 2.0_f32 + icon_size + gap + galley.size().x,
            (galley.size().y + pad_y * 2.0_f32).max(18.0_f32),
        );
        let (rect, resp) = ui.allocate_exact_size(total_size, egui::Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let fill = if resp.hovered() {
            BG_CARD_HOVER
        } else {
            BG_SURFACE
        };
        let stroke_color = if resp.hovered() {
            ACCENT_BLUE
        } else {
            BORDER_LIGHT
        };
        ui.painter().rect(
            rect,
            Rounding::same(5.0_f32),
            fill,
            Stroke::new(1.0_f32, stroke_color),
        );
        let icon_rect = egui::Rect::from_center_size(
            Pos2::new(rect.left() + pad_x + icon_size * 0.5_f32, rect.center().y),
            Vec2::splat(icon_size),
        );
        draw_icon_file(ui.painter(), icon_rect, ACCENT_CYAN);
        let text_pos = Pos2::new(
            rect.left() + pad_x + icon_size + gap,
            rect.center().y - galley.size().y * 0.5_f32,
        );
        ui.painter().galley(text_pos, galley, TEXT_PRIMARY);
        if resp.clicked() {
            *on_open_file = Some(path.to_string());
        }
    }

    fn is_workspace_file_path(s: &str) -> bool {
        if s.is_empty() || s.contains(' ') {
            return false;
        }
        const EXTS: &[&str] = &[
            ".py", ".cpp", ".c", ".h", ".hpp", ".rs", ".ts", ".tsx", ".js", ".jsx", ".json",
            ".md", ".toml", ".yaml", ".yml", ".txt", ".bat", ".ps1", ".sh", ".html", ".css",
        ];
        EXTS.iter().any(|ext| s.ends_with(ext))
    }

    /// Syntax-highlighted Code Preview & Diff Review Drawer with line numbers and Accept/Revert.
    fn render_file_preview_drawer(
        ui: &mut Ui,
        file_name: &str,
        content: &str,
        before_snapshot: Option<&str>,
        on_action: &mut FilePreviewAction,
    ) {
        let ext = std::path::Path::new(file_name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("txt");
        let diff_toggle_id = egui::Id::new("file_preview_diff_mode").with(file_name);
        let mut show_diff = before_snapshot.is_some()
            && ui
                .ctx()
                .data(|d| d.get_temp::<bool>(diff_toggle_id))
                .unwrap_or(true);

        ui.add_space(8.0_f32);
        Frame::none()
            .fill(BG_PANEL)
            .stroke(Stroke::new(1.0_f32, BORDER_LIGHT))
            .rounding(Rounding::same(10.0_f32))
            .inner_margin(Margin::same(12.0_f32))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(file_name)
                            .strong()
                            .monospace()
                            .size(12.5_f32)
                            .color(TEXT_PRIMARY),
                    );
                    Frame::none()
                        .fill(BG_SURFACE)
                        .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                        .rounding(Rounding::same(4.0_f32))
                        .inner_margin(Margin::symmetric(6.0_f32, 2.0_f32))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(ext)
                                    .size(11.0_f32)
                                    .monospace()
                                    .color(TEXT_MUTED),
                            );
                        });

                    if before_snapshot.is_some() {
                        if ui
                            .selectable_label(show_diff, egui::RichText::new("Diff").size(11.5_f32))
                            .clicked()
                        {
                            show_diff = true;
                            ui.ctx().data_mut(|d| d.insert_temp(diff_toggle_id, true));
                        }
                        if ui
                            .selectable_label(!show_diff, egui::RichText::new("Source").size(11.5_f32))
                            .clicked()
                        {
                            show_diff = false;
                            ui.ctx().data_mut(|d| d.insert_temp(diff_toggle_id, false));
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("Accept")
                                        .size(11.5_f32)
                                        .color(ACCENT_GREEN),
                                )
                                .fill(BG_SURFACE)
                                .stroke(Stroke::new(1.0_f32, ACCENT_GREEN))
                                .rounding(Rounding::same(5.0_f32)),
                            )
                            .clicked()
                        {
                            *on_action = FilePreviewAction::Accept(file_name.to_string());
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("Revert")
                                        .size(11.5_f32)
                                        .color(ACCENT_RED),
                                )
                                .fill(BG_SURFACE)
                                .stroke(Stroke::new(1.0_f32, ACCENT_RED))
                                .rounding(Rounding::same(5.0_f32)),
                            )
                            .clicked()
                        {
                            *on_action = FilePreviewAction::Revert(file_name.to_string());
                        }
                    }

                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Close")
                                    .size(11.5_f32)
                                    .color(TEXT_MUTED),
                            )
                            .fill(BG_SURFACE)
                            .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                            .rounding(Rounding::same(5.0_f32)),
                        )
                        .clicked()
                    {
                        *on_action = FilePreviewAction::Close;
                    }
                });

                ui.add_space(6.0_f32);
                ui.separator();
                ui.add_space(6.0_f32);

                ScrollArea::both()
                    .id_salt(("file_preview_scroll", file_name))
                    .max_height(340.0_f32)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if show_diff {
                            if let Some(before) = before_snapshot {
                                let old_lines: Vec<&str> = before.lines().collect();
                                let new_lines: Vec<&str> = content.lines().collect();
                                let max_len = old_lines.len().max(new_lines.len());
                                for idx in 0..max_len {
                                    let o = old_lines.get(idx).copied();
                                    let n = new_lines.get(idx).copied();
                                    match (o, n) {
                                        (Some(ol), Some(nl)) if ol == nl => {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    egui::RichText::new(format!("{:>4}  ", idx + 1))
                                                        .monospace()
                                                        .size(12.0_f32)
                                                        .color(TEXT_DIM),
                                                );
                                                ui.label(Self::highlight_code_line(nl, ext));
                                            });
                                        }
                                        (old_opt, new_opt) => {
                                            if let Some(ol) = old_opt {
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(format!("{:>4} -", idx + 1))
                                                            .monospace()
                                                            .size(12.0_f32)
                                                            .color(ACCENT_RED),
                                                    );
                                                    ui.label(
                                                        egui::RichText::new(ol)
                                                            .monospace()
                                                            .size(12.5_f32)
                                                            .color(ACCENT_RED),
                                                    );
                                                });
                                            }
                                            if let Some(nl) = new_opt {
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(format!("{:>4} +", idx + 1))
                                                            .monospace()
                                                            .size(12.0_f32)
                                                            .color(ACCENT_GREEN),
                                                    );
                                                    ui.label(
                                                        egui::RichText::new(nl)
                                                            .monospace()
                                                            .size(12.5_f32)
                                                            .color(ACCENT_GREEN),
                                                    );
                                                });
                                            }
                                        }
                                    }
                                }
                                return;
                            }
                        }

                        for (idx, line) in content.lines().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!("{:>4} ", idx + 1))
                                        .monospace()
                                        .size(12.0_f32)
                                        .color(TEXT_DIM),
                                );
                                ui.label(Self::highlight_code_line(line, ext));
                            });
                        }
                    });
            });
    }

    /// Lightweight token-level syntax highlighter producing an `egui::text::LayoutJob`.
    fn highlight_code_line(line: &str, lang: &str) -> egui::text::LayoutJob {
        let mut job = egui::text::LayoutJob::default();
        let font = egui::FontId::monospace(12.5_f32);
        let col_text = TEXT_PRIMARY;
        let col_kw = Color32::from_rgb(197, 134, 192);
        let col_str = Color32::from_rgb(206, 145, 120);
        let col_comment = Color32::from_rgb(106, 153, 85);
        let col_num = Color32::from_rgb(181, 206, 168);

        let trimmed = line.trim_start();
        let lower_lang = lang.to_ascii_lowercase();
        let is_comment = trimmed.starts_with("//")
            || trimmed.starts_with("/*")
            || (trimmed.starts_with('#')
                && !matches!(lower_lang.as_str(), "c" | "cpp" | "c++" | "h" | "hpp"));
        if is_comment {
            job.append(
                line,
                0.0_f32,
                egui::TextFormat {
                    font_id: font,
                    color: col_comment,
                    ..Default::default()
                },
            );
            return job;
        }

        const KEYWORDS: &[&str] = &[
            "fn", "let", "mut", "pub", "struct", "enum", "impl", "trait", "for", "while", "loop",
            "if", "else", "match", "return", "use", "mod", "crate", "self", "Self", "async",
            "await", "def", "class", "import", "from", "as", "try", "except", "with", "yield",
            "int", "void", "char", "bool", "float", "double", "auto", "const", "static", "include",
            "namespace", "template", "typename", "using", "true", "false", "None", "Some", "Ok",
            "Err", "const", "function", "export", "interface", "type",
        ];

        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let ch = chars[i];
            if ch == '"' || ch == '\'' {
                let quote = ch;
                let mut end = i + 1;
                while end < chars.len() {
                    if chars[end] == '\\' && end + 1 < chars.len() {
                        end += 2;
                        continue;
                    }
                    if chars[end] == quote {
                        end += 1;
                        break;
                    }
                    end += 1;
                }
                let seg: String = chars[i..end].iter().collect();
                job.append(
                    &seg,
                    0.0_f32,
                    egui::TextFormat {
                        font_id: font.clone(),
                        color: col_str,
                        ..Default::default()
                    },
                );
                i = end;
            } else if ch.is_ascii_alphabetic() || ch == '_' {
                let mut end = i + 1;
                while end < chars.len() && (chars[end].is_ascii_alphanumeric() || chars[end] == '_') {
                    end += 1;
                }
                let word: String = chars[i..end].iter().collect();
                let color = if KEYWORDS.contains(&word.as_str()) {
                    col_kw
                } else {
                    col_text
                };
                job.append(
                    &word,
                    0.0_f32,
                    egui::TextFormat {
                        font_id: font.clone(),
                        color,
                        ..Default::default()
                    },
                );
                i = end;
            } else if ch.is_ascii_digit() {
                let mut end = i + 1;
                while end < chars.len()
                    && (chars[end].is_ascii_hexdigit() || chars[end] == '.' || chars[end] == 'x')
                {
                    end += 1;
                }
                let num: String = chars[i..end].iter().collect();
                job.append(
                    &num,
                    0.0_f32,
                    egui::TextFormat {
                        font_id: font.clone(),
                        color: col_num,
                        ..Default::default()
                    },
                );
                i = end;
            } else {
                let mut end = i + 1;
                while end < chars.len()
                    && !chars[end].is_ascii_alphabetic()
                    && !chars[end].is_ascii_digit()
                    && chars[end] != '_'
                    && chars[end] != '"'
                    && chars[end] != '\''
                {
                    end += 1;
                }
                let punct: String = chars[i..end].iter().collect();
                job.append(
                    &punct,
                    0.0_f32,
                    egui::TextFormat {
                        font_id: font.clone(),
                        color: col_text,
                        ..Default::default()
                    },
                );
                i = end;
            }
        }
        job
    }
}

#[derive(Clone, Copy)]
enum StarterIcon {
    Search,
    Wrench,
    Sparkles,
}

/// Strips `<think>...</think>` blocks (including unclosed tails) and ` ```json ... ``` ` blocks.
fn sanitize_prose(raw: &str) -> String {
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

    loop {
        let lower = s.to_ascii_lowercase();
        let Some(start) = lower.find("```json") else {
            break;
        };
        if let Some(rel_end) = s[start + 7..].find("```") {
            s.replace_range(start..start + 7 + rel_end + 3, "");
        } else {
            s.truncate(start);
            break;
        }
    }

    s.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::sanitize_prose;

    #[test]
    fn test_sanitize_prose_strips_think_and_json() {
        let raw = "<think>internal reasoning</think>Hello!\n```json\n{\"action\":\"done\"}\n```\nWorld<think>unclosed tail";
        assert_eq!(sanitize_prose(raw), "Hello!\n\nWorld");
    }

    #[test]
    fn test_sanitize_prose_strips_unclosed_json_fence() {
        let raw = "Working on it.\n```json\n{\"partial\": true";
        assert_eq!(sanitize_prose(raw), "Working on it.");
    }
}
