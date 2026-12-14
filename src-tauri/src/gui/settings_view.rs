use crate::commands::agent::{candidate_paths, save_provider_config};
use crate::gui::theme::*;
use crate::llm::{
    GpuOffloadPolicy, HardwareAccelerationMode, ProviderConfig, ProviderKind, SecurityReviewMode,
};
use crate::security::{CommandPolicy, WorkspaceSandbox};
use crate::AppState;
use eframe::egui::{
    self, Color32, ComboBox, DragValue, Frame, Margin, Pos2, Rect, Rounding, ScrollArea, Sense,
    Stroke, Ui, Vec2,
};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Models,
    Hardware,
    Governor,
    Skills,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudProviderKind {
    Anthropic,
    OpenAi,
    Gemini,
    DeepSeek,
    CustomOpenAi,
}

pub struct SettingsViewState {
    pub draft_config: ProviderConfig,
    pub active_tab: SettingsTab,
    pub cloud_provider_subtab: CloudProviderKind,
    pub reveal_keys: HashMap<String, bool>,
    pub available_gguf_models: Vec<String>,
    pub save_status: Option<(String, bool)>,
    pub search_query: String,
    pub allowlist_input: String,
    pub allowlist_error: Option<String>,
}

impl SettingsViewState {
    pub fn new(initial_config: &ProviderConfig) -> Self {
        let mut s = Self {
            draft_config: initial_config.clone(),
            active_tab: SettingsTab::General,
            cloud_provider_subtab: match initial_config.active_provider {
                ProviderKind::Anthropic => CloudProviderKind::Anthropic,
                ProviderKind::OpenAi => CloudProviderKind::OpenAi,
                ProviderKind::Gemini => CloudProviderKind::Gemini,
                ProviderKind::Deepseek => CloudProviderKind::DeepSeek,
                ProviderKind::CustomOpenai => CloudProviderKind::CustomOpenAi,
                _ => CloudProviderKind::Anthropic,
            },
            reveal_keys: HashMap::new(),
            available_gguf_models: Vec::new(),
            save_status: None,
            search_query: String::new(),
            allowlist_input: String::new(),
            allowlist_error: None,
        };
        s.refresh_available_models();
        s
    }

    pub fn refresh_available_models(&mut self) {
        let mut list = Vec::new();
        for dir in candidate_paths("models") {
            if let Ok(rd) = std::fs::read_dir(dir) {
                for entry in rd.flatten() {
                    let path = entry.path();
                    if path.is_file() {
                        if let Some(ext) = path.extension() {
                            if ext.to_string_lossy().eq_ignore_ascii_case("gguf") {
                                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                                    if !list.contains(&name.to_string()) {
                                        list.push(name.to_string());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        list.sort();
        self.available_gguf_models = list;
    }

    pub fn is_revealed(&self, key_id: &str) -> bool {
        self.reveal_keys.get(key_id).copied().unwrap_or(false)
    }

    pub fn toggle_reveal(&mut self, key_id: &str) {
        let cur = self.is_revealed(key_id);
        self.reveal_keys.insert(key_id.to_string(), !cur);
    }

    pub fn save_changes(&mut self, state: Arc<AppState>, tokio_handle: &tokio::runtime::Handle) {
        let config_to_save = self.draft_config.clone();

        if let Some(ref k) = config_to_save.anthropic_api_key {
            if !k.trim().is_empty() {
                std::env::set_var("ANTHROPIC_API_KEY", k.trim());
            }
        }
        if let Some(ref k) = config_to_save.openai_api_key {
            if !k.trim().is_empty() {
                std::env::set_var("OPENAI_API_KEY", k.trim());
            }
        }
        if let Some(ref k) = config_to_save.gemini_api_key {
            if !k.trim().is_empty() {
                std::env::set_var("GEMINI_API_KEY", k.trim());
            }
        }
        if let Some(ref k) = config_to_save.deepseek_api_key {
            if !k.trim().is_empty() {
                std::env::set_var("DEEPSEEK_API_KEY", k.trim());
            }
        }

        let state_clone = state.clone();
        let cfg_clone = config_to_save.clone();
        tokio_handle.spawn(async move {
            *state_clone.provider_config.write().await = cfg_clone.clone();
            let current_root = {
                state_clone
                    .sandbox
                    .read()
                    .await
                    .as_ref()
                    .map(|s| s.canonical_root().to_path_buf())
            };
            if let Some(root) = current_root {
                let policy = CommandPolicy::from_provider_config(&cfg_clone);
                if let Ok(updated_sb) = WorkspaceSandbox::new(root, policy) {
                    *state_clone.sandbox.write().await = Some(updated_sb);
                }
            }
        });

        match save_provider_config(&config_to_save) {
            Ok(_) => {
                self.save_status = Some(("Settings saved successfully.".to_string(), false));
            }
            Err(e) => {
                self.save_status = Some((format!("Failed to save settings: {}", e), true));
            }
        }
    }

    pub fn render_settings(
        &mut self,
        ui: &mut Ui,
        state: Arc<AppState>,
        tokio_handle: &tokio::runtime::Handle,
    ) {
        self.render_content(ui, state, tokio_handle);
    }

    /// Renders the responsive Master-Detail settings layout with sticky footer.
    pub fn render_content(
        &mut self,
        ui: &mut Ui,
        state: Arc<AppState>,
        tokio_handle: &tokio::runtime::Handle,
    ) {
        let total_w = ui.available_width();
        let total_h = ui.available_height();
        let footer_h = 46.0_f32;
        let body_h = (total_h - footer_h - 12.0_f32).max(160.0_f32);

        let tabs = [
            (SettingsTab::General, "General"),
            (SettingsTab::Models, "Models"),
            (SettingsTab::Hardware, "Hardware"),
            (SettingsTab::Governor, "Governor"),
            (SettingsTab::Skills, "Skills"),
        ];

        if total_w >= 640.0_f32 {
            let nav_w = 192.0_f32;
            let gap_w = 16.0_f32;
            let content_w = (total_w - nav_w - gap_w).max(260.0_f32);

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0_f32;

                // Left Navigation Rail (192px fixed)
                ui.allocate_ui_with_layout(
                    Vec2::new(nav_w, body_h),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.set_width(nav_w);
                        ui.set_min_height(body_h);
                        Frame::none()
                            .fill(BG_PANEL)
                            .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                            .rounding(Rounding::same(10.0_f32))
                            .inner_margin(Margin::same(10.0_f32))
                            .show(ui, |ui| {
                                let inner_nav_w = nav_w - 20.0_f32;
                                ui.set_width(inner_nav_w);
                                ui.set_min_height((body_h - 20.0_f32).max(140.0_f32));

                                self.render_search_box(ui, inner_nav_w);
                                ui.add_space(12.0_f32);

                                for (tab, label) in tabs {
                                    let is_active = self.search_query.trim().is_empty()
                                        && self.active_tab == tab;
                                    if Self::nav_item_button(ui, inner_nav_w, tab, label, is_active)
                                    {
                                        self.active_tab = tab;
                                        self.search_query.clear();
                                    }
                                    ui.add_space(4.0_f32);
                                }
                            });
                    },
                );

                ui.add_space(gap_w);

                // Right Scrollable Content Area (100% of content_w)
                ui.allocate_ui_with_layout(
                    Vec2::new(content_w, body_h),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.set_width(content_w);
                        ui.set_min_height(body_h);
                        ScrollArea::vertical()
                            .id_salt("settings_content_scroll")
                            .max_height(body_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let inner_w = (content_w - 14.0_f32).max(200.0_f32);
                                ui.set_width(inner_w);
                                self.render_active_tab_or_search(ui, inner_w);
                                ui.add_space(10.0_f32);
                            });
                    },
                );
            });
        } else {
            // Narrow layout: stacked search + horizontal scrollable tab strip above full-width scroll area
            let nav_strip_h = 76.0_f32;
            let scroll_h = (body_h - nav_strip_h - 8.0_f32).max(100.0_f32);

            ui.allocate_ui_with_layout(
                Vec2::new(total_w, nav_strip_h),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_width(total_w);
                    Frame::none()
                        .fill(BG_PANEL)
                        .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                        .rounding(Rounding::same(10.0_f32))
                        .inner_margin(Margin::symmetric(8.0_f32, 6.0_f32))
                        .show(ui, |ui| {
                            let inner_w = (total_w - 16.0_f32).max(140.0_f32);
                            ui.set_width(inner_w);
                            self.render_search_box(ui, inner_w);
                            ui.add_space(6.0_f32);
                            ScrollArea::horizontal()
                                .id_salt("settings_narrow_tabs_scroll")
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0_f32;
                                        for (tab, label) in tabs {
                                            let is_active = self.search_query.trim().is_empty()
                                                && self.active_tab == tab;
                                            if Self::nav_tab_pill(ui, tab, label, is_active) {
                                                self.active_tab = tab;
                                                self.search_query.clear();
                                            }
                                        }
                                    });
                                });
                        });
                },
            );

            ui.add_space(8.0_f32);

            ui.allocate_ui_with_layout(
                Vec2::new(total_w, scroll_h),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_width(total_w);
                    ui.set_min_height(scroll_h);
                    ScrollArea::vertical()
                        .id_salt("settings_content_scroll")
                        .max_height(scroll_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let inner_w = (total_w - 14.0_f32).max(140.0_f32);
                            ui.set_width(inner_w);
                            self.render_active_tab_or_search(ui, inner_w);
                            ui.add_space(10.0_f32);
                        });
                },
            );
        }

        ui.add_space(8.0_f32);

        // Sticky bottom footer outside the scroll area
        ui.allocate_ui_with_layout(
            Vec2::new(total_w, footer_h),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_width(total_w);
                Frame::none()
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::symmetric(2.0_f32, 4.0_f32))
                    .show(ui, |ui| {
                        let avail_w = (total_w - 4.0_f32).max(120.0_f32);
                        ui.set_width(avail_w);
                        ui.horizontal(|ui| {
                            let btn_w = 128.0_f32;
                            let status_w = (avail_w - btn_w - 12.0_f32).max(40.0_f32);
                            ui.allocate_ui_with_layout(
                                Vec2::new(status_w, 0.0_f32),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    ui.set_width(status_w);
                                    if let Some((ref msg, is_err)) = self.save_status {
                                        let color =
                                            if is_err { ACCENT_RED } else { ACCENT_GREEN };
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(msg)
                                                    .size(12.5_f32)
                                                    .color(color),
                                            )
                                            .wrap(),
                                        );
                                    } else if total_w >= 420.0_f32 {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(
                                                    "Changes are applied immediately on save.",
                                                )
                                                .color(TEXT_MUTED)
                                                .size(12.5_f32),
                                            )
                                            .wrap(),
                                        );
                                    }
                                },
                            );

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let save_btn = egui::Button::new(
                                        egui::RichText::new("Save Settings")
                                            .size(13.5_f32)
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(ACCENT_BLUE)
                                    .stroke(Stroke::new(1.0_f32, ACCENT_BLUE))
                                    .rounding(Rounding::same(8.0_f32))
                                    .min_size(Vec2::new(btn_w, 34.0_f32));

                                    if ui.add(save_btn).clicked() {
                                        self.save_changes(state.clone(), tokio_handle);
                                    }
                                },
                            );
                        });
                    });
            },
        );
    }

    fn render_search_box(&mut self, ui: &mut Ui, width: f32) {
        Frame::none()
            .fill(BG_DARK)
            .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
            .rounding(Rounding::same(8.0_f32))
            .inner_margin(Margin::symmetric(8.0_f32, 4.0_f32))
            .show(ui, |ui| {
                ui.set_width((width - 16.0_f32).max(80.0_f32));
                ui.horizontal(|ui| {
                    let (icon_r, _) =
                        ui.allocate_exact_size(Vec2::splat(14.0_f32), Sense::hover());
                    draw_icon_search(ui.painter(), icon_r, TEXT_MUTED);
                    ui.add_space(4.0_f32);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.search_query)
                            .frame(false)
                            .hint_text(
                                egui::RichText::new("Search settings")
                                    .size(13.0_f32)
                                    .color(TEXT_DIM),
                            )
                            .desired_width((width - 42.0_f32).max(60.0_f32)),
                    );
                });
            });
    }

    fn render_active_tab_or_search(&mut self, ui: &mut Ui, inner_w: f32) {
        let query = self.search_query.trim().to_lowercase();
        if query.is_empty() {
            match self.active_tab {
                SettingsTab::General => self.render_general_section(ui, inner_w),
                SettingsTab::Models => self.render_models_section(ui, inner_w),
                SettingsTab::Hardware => self.render_hardware_section(ui, inner_w),
                SettingsTab::Governor => self.render_governor_section(ui, inner_w),
                SettingsTab::Skills => self.render_skills_section(ui, inner_w),
            }
        } else {
            self.render_filtered_results(ui, inner_w, &query);
        }
    }

    fn nav_tab_pill(ui: &mut Ui, tab: SettingsTab, label: &str, is_active: bool) -> bool {
        let pill_w = 96.0_f32;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(pill_w, 26.0_f32), Sense::click());
        let hovered = resp.hovered();
        let bg = if is_active {
            BG_CARD_HOVER
        } else if hovered {
            BG_CARD
        } else {
            Color32::TRANSPARENT
        };
        let stroke = if is_active {
            Stroke::new(1.0_f32, ACCENT_BLUE)
        } else {
            Stroke::new(1.0_f32, BORDER_COLOR)
        };
        let painter = ui.painter();
        painter.rect(rect, Rounding::same(6.0_f32), bg, stroke);
        let icon_color = if is_active { ACCENT_BLUE } else { TEXT_MUTED };
        let icon_rect = Rect::from_center_size(
            Pos2::new(rect.left() + 14.0_f32, rect.center().y),
            Vec2::splat(13.0_f32),
        );
        match tab {
            SettingsTab::General => draw_icon_gear(painter, icon_rect, icon_color),
            SettingsTab::Models => draw_icon_sparkles(painter, icon_rect, icon_color),
            SettingsTab::Hardware => draw_icon_wrench(painter, icon_rect, icon_color),
            SettingsTab::Governor => draw_icon_compass(painter, icon_rect, icon_color),
            SettingsTab::Skills => draw_icon_terminal(painter, icon_rect, icon_color),
        }
        let text_color = if is_active {
            TEXT_PRIMARY
        } else {
            TEXT_SECONDARY
        };
        painter.text(
            Pos2::new(rect.left() + 26.0_f32, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(12.5_f32),
            text_color,
        );
        resp.clicked()
    }

    fn nav_item_button(
        ui: &mut Ui,
        width: f32,
        tab: SettingsTab,
        label: &str,
        is_active: bool,
    ) -> bool {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 36.0_f32), Sense::click());
        let hovered = resp.hovered();
        let hover_t = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("nav_h"), hovered, 0.14_f32);

        let bg = if is_active {
            BG_CARD_HOVER
        } else {
            lerp_color(Color32::TRANSPARENT, BG_CARD, hover_t)
        };
        let stroke = if is_active {
            Stroke::new(1.0_f32, BORDER_LIGHT)
        } else {
            Stroke::NONE
        };

        let painter = ui.painter();
        painter.rect(rect, Rounding::same(8.0_f32), bg, stroke);

        if is_active {
            let bar = Rect::from_min_size(
                Pos2::new(rect.left() + 2.0_f32, rect.top() + 7.0_f32),
                Vec2::new(3.0_f32, rect.height() - 14.0_f32),
            );
            painter.rect_filled(bar, Rounding::same(2.0_f32), ACCENT_BLUE);
        }

        let icon_color = if is_active {
            ACCENT_BLUE
        } else {
            lerp_color(TEXT_MUTED, TEXT_PRIMARY, hover_t)
        };
        let icon_rect = Rect::from_center_size(
            Pos2::new(rect.left() + 20.0_f32, rect.center().y),
            Vec2::splat(15.0_f32),
        );
        match tab {
            SettingsTab::General => draw_icon_gear(painter, icon_rect, icon_color),
            SettingsTab::Models => draw_icon_sparkles(painter, icon_rect, icon_color),
            SettingsTab::Hardware => draw_icon_wrench(painter, icon_rect, icon_color),
            SettingsTab::Governor => draw_icon_compass(painter, icon_rect, icon_color),
            SettingsTab::Skills => draw_icon_terminal(painter, icon_rect, icon_color),
        }

        let text_color = if is_active {
            TEXT_PRIMARY
        } else {
            lerp_color(TEXT_MUTED, TEXT_PRIMARY, hover_t)
        };
        painter.text(
            Pos2::new(rect.left() + 36.0_f32, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(14.0_f32),
            text_color,
        );

        resp.clicked()
    }

    fn render_section_header(ui: &mut Ui, title: &str, subtitle: &str) {
        ui.label(
            egui::RichText::new(title)
                .size(19.0_f32)
                .strong()
                .color(TEXT_PRIMARY),
        );
        ui.add_space(2.0_f32);
        ui.label(
            egui::RichText::new(subtitle)
                .size(13.0_f32)
                .color(TEXT_MUTED),
        );
        ui.add_space(12.0_f32);
    }

    fn section_card(ui: &mut Ui, width: f32, add_contents: impl FnOnce(&mut Ui, f32)) {
        Frame::none()
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
            .rounding(Rounding::same(10.0_f32))
            .inner_margin(Margin::same(14.0_f32))
            .show(ui, |ui| {
                let inner_w = (width - 28.0_f32).max(120.0_f32);
                ui.set_width(inner_w);
                add_contents(ui, inner_w);
            });
    }

    fn effective_input_width(row_w: f32, control_w: f32, reserved: f32) -> f32 {
        if row_w < 460.0_f32 {
            (row_w - reserved).max(100.0_f32)
        } else {
            let eff_ctrl_w = control_w.min(row_w * 0.48_f32);
            (eff_ctrl_w - reserved).max(100.0_f32)
        }
    }

    fn render_setting_row_w(
        ui: &mut Ui,
        row_w: f32,
        control_w: f32,
        title: &str,
        subtitle: &str,
        add_control: impl FnOnce(&mut Ui),
    ) {
        if row_w < 460.0_f32 {
            ui.vertical(|ui| {
                ui.set_width(row_w);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(title)
                            .size(13.5_f32)
                            .color(TEXT_PRIMARY),
                    )
                    .wrap(),
                );
                if !subtitle.is_empty() {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(subtitle)
                                .size(12.0_f32)
                                .color(TEXT_MUTED),
                        )
                        .wrap(),
                    );
                }
                ui.add_space(6.0_f32);
                ui.horizontal(|ui| {
                    ui.set_width(row_w);
                    add_control(ui);
                });
            });
        } else {
            let eff_ctrl_w = control_w.min(row_w * 0.48_f32);
            let text_w = (row_w - eff_ctrl_w - 14.0_f32).max(120.0_f32);
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(text_w, 0.0_f32),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.set_width(text_w);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(title)
                                    .size(13.5_f32)
                                    .color(TEXT_PRIMARY),
                            )
                            .wrap(),
                        );
                        if !subtitle.is_empty() {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(subtitle)
                                        .size(12.0_f32)
                                        .color(TEXT_MUTED),
                                )
                                .wrap(),
                            );
                        }
                    },
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.set_min_width(eff_ctrl_w);
                    add_control(ui);
                });
            });
        }
    }

    /// Custom high-contrast range slider with visible track bar, active fill, thumb, and value badge.
    fn render_styled_slider_u32(
        ui: &mut Ui,
        id_salt: &str,
        value: &mut u32,
        min: u32,
        max: u32,
        step: u32,
        unit: &str,
        track_w: f32,
    ) {
        ui.horizontal(|ui| {
            // Value badge on right (since we may be inside right_to_left or left_to_right)
            let eff_track_w = ui.available_width().min(track_w);
            let slider_w = (eff_track_w - 86.0_f32).max(70.0_f32);
            let total_h = 26.0_f32;
            let (rect, resp) = ui.allocate_exact_size(
                Vec2::new(slider_w, total_h),
                Sense::click_and_drag(),
            );

            let span = (max.saturating_sub(min)).max(1) as f32;
            if resp.clicked() || resp.dragged() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let pad = 7.0_f32;
                    let usable = (rect.width() - pad * 2.0_f32).max(1.0_f32);
                    let ratio = ((pos.x - (rect.left() + pad)) / usable).clamp(0.0_f32, 1.0_f32);
                    let raw = min as f32 + ratio * span;
                    let snapped = ((raw - min as f32) / step.max(1) as f32).round()
                        * step.max(1) as f32
                        + min as f32;
                    *value = (snapped.round() as u32).clamp(min, max);
                }
            }

            let ratio = ((*value).saturating_sub(min) as f32 / span).clamp(0.0_f32, 1.0_f32);
            let pad = 7.0_f32;
            let track_left = rect.left() + pad;
            let track_right = rect.right() - pad;
            let track_y = rect.center().y;
            let track_rect = Rect::from_min_max(
                Pos2::new(track_left, track_y - 3.0_f32),
                Pos2::new(track_right, track_y + 3.0_f32),
            );

            let painter = ui.painter();
            painter.rect(
                track_rect,
                Rounding::same(3.0_f32),
                Color32::from_rgb(42, 48, 64),
                Stroke::new(1.0_f32, BORDER_LIGHT),
            );

            let thumb_x = track_left + (track_right - track_left) * ratio;
            if thumb_x > track_left + 1.0_f32 {
                let fill_rect = Rect::from_min_max(
                    Pos2::new(track_left, track_y - 3.0_f32),
                    Pos2::new(thumb_x, track_y + 3.0_f32),
                );
                painter.rect_filled(fill_rect, Rounding::same(3.0_f32), ACCENT_BLUE);
            }

            let active = resp.hovered() || resp.dragged();
            let thumb_r = if active { 7.5_f32 } else { 6.5_f32 };
            if active {
                painter.circle_filled(
                    Pos2::new(thumb_x, track_y),
                    11.0_f32,
                    Color32::from_rgba_premultiplied(59, 130, 246, 55),
                );
            }
            painter.circle(
                Pos2::new(thumb_x, track_y),
                thumb_r,
                TEXT_PRIMARY,
                Stroke::new(2.0_f32, ACCENT_BLUE),
            );

            ui.add_space(6.0_f32);
            Frame::none()
                .fill(BG_DARK)
                .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                .rounding(Rounding::same(6.0_f32))
                .inner_margin(Margin::symmetric(8.0_f32, 3.0_f32))
                .show(ui, |ui| {
                    let mut tmp = *value;
                    if ui
                        .add(
                            DragValue::new(&mut tmp)
                                .range(min..=max)
                                .speed(step as f64)
                                .suffix(format!(" {}", unit)),
                        )
                        .changed()
                    {
                        *value = tmp.clamp(min, max);
                    }
                });

            let _ = id_salt;
        });
    }

    /// Custom high-contrast float range slider with visible track bar, active fill, thumb, and numeric badge.
    fn render_styled_slider_f32(
        ui: &mut Ui,
        value: &mut f32,
        min: f32,
        max: f32,
        step: f32,
        track_w: f32,
    ) {
        ui.horizontal(|ui| {
            let eff_track_w = ui.available_width().min(track_w);
            let slider_w = (eff_track_w - 72.0_f32).max(70.0_f32);
            let total_h = 26.0_f32;
            let (rect, resp) = ui.allocate_exact_size(
                Vec2::new(slider_w, total_h),
                Sense::click_and_drag(),
            );

            let span = (max - min).max(0.001_f32);
            if resp.clicked() || resp.dragged() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let pad = 7.0_f32;
                    let usable = (rect.width() - pad * 2.0_f32).max(1.0_f32);
                    let ratio = ((pos.x - (rect.left() + pad)) / usable).clamp(0.0_f32, 1.0_f32);
                    let raw = min + ratio * span;
                    let snapped = ((raw - min) / step).round() * step + min;
                    *value = snapped.clamp(min, max);
                }
            }

            let ratio = ((*value - min) / span).clamp(0.0_f32, 1.0_f32);
            let pad = 7.0_f32;
            let track_left = rect.left() + pad;
            let track_right = rect.right() - pad;
            let track_y = rect.center().y;
            let track_rect = Rect::from_min_max(
                Pos2::new(track_left, track_y - 3.0_f32),
                Pos2::new(track_right, track_y + 3.0_f32),
            );

            let painter = ui.painter();
            painter.rect(
                track_rect,
                Rounding::same(3.0_f32),
                Color32::from_rgb(42, 48, 64),
                Stroke::new(1.0_f32, BORDER_LIGHT),
            );

            let thumb_x = track_left + (track_right - track_left) * ratio;
            if thumb_x > track_left + 1.0_f32 {
                let fill_rect = Rect::from_min_max(
                    Pos2::new(track_left, track_y - 3.0_f32),
                    Pos2::new(thumb_x, track_y + 3.0_f32),
                );
                painter.rect_filled(fill_rect, Rounding::same(3.0_f32), ACCENT_BLUE);
            }

            let active = resp.hovered() || resp.dragged();
            let thumb_r = if active { 7.5_f32 } else { 6.5_f32 };
            if active {
                painter.circle_filled(
                    Pos2::new(thumb_x, track_y),
                    11.0_f32,
                    Color32::from_rgba_premultiplied(59, 130, 246, 55),
                );
            }
            painter.circle(
                Pos2::new(thumb_x, track_y),
                thumb_r,
                TEXT_PRIMARY,
                Stroke::new(2.0_f32, ACCENT_BLUE),
            );

            ui.add_space(6.0_f32);
            Frame::none()
                .fill(BG_DARK)
                .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                .rounding(Rounding::same(6.0_f32))
                .inner_margin(Margin::symmetric(8.0_f32, 3.0_f32))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(format!("{:.2}", *value))
                            .size(12.5_f32)
                            .monospace()
                            .color(TEXT_PRIMARY),
                    );
                });
        });
    }

    fn render_selectable_card(
        ui: &mut Ui,
        width: f32,
        selected: bool,
        title: &str,
        subtitle: &str,
    ) -> bool {
        let stroke = if selected {
            Stroke::new(1.5_f32, ACCENT_BLUE)
        } else {
            Stroke::new(1.0_f32, BORDER_COLOR)
        };
        let fill = if selected {
            Color32::from_rgb(27, 33, 46)
        } else {
            BG_SURFACE
        };

        let resp = Frame::none()
            .fill(fill)
            .stroke(stroke)
            .rounding(Rounding::same(8.0_f32))
            .inner_margin(Margin::same(10.0_f32))
            .show(ui, |ui| {
                ui.set_width((width - 20.0_f32).max(80.0_f32));
                ui.label(
                    egui::RichText::new(title)
                        .size(13.5_f32)
                        .strong()
                        .color(if selected { TEXT_PRIMARY } else { TEXT_SECONDARY }),
                );
                ui.add_space(2.0_f32);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(subtitle)
                            .size(11.5_f32)
                            .color(TEXT_MUTED),
                    )
                    .wrap(),
                );
            })
            .response;

        resp.interact(Sense::click()).clicked()
    }

    fn render_filtered_results(&mut self, ui: &mut Ui, width: f32, query: &str) {
        Self::render_section_header(
            ui,
            "Search Results",
            "Showing settings matching your filter.",
        );

        let mut any_match = false;

        if "general provider oxide native ollama cloud api fallback port gguf".contains(query) {
            any_match = true;
            self.render_general_cards(ui, width);
            ui.add_space(10.0_f32);
        }

        if "models orchestrator architect coder research tester api key anthropic openai gemini deepseek temperature context limit"
            .contains(query)
        {
            any_match = true;
            self.render_models_cards(ui, width);
            ui.add_space(10.0_f32);
        }

        if "hardware acceleration cuda rocm vulkan intel directml cpu gpu offload layers"
            .contains(query)
        {
            any_match = true;
            self.render_hardware_cards(ui, width);
            ui.add_space(10.0_f32);
        }

        if "governor concurrency subagents auto throttle security review sandbox internet"
            .contains(query)
        {
            any_match = true;
            self.render_governor_cards(ui, width);
        }

        if !any_match {
            Self::section_card(ui, width, |ui, _| {
                ui.label(
                    egui::RichText::new("No settings match your search.")
                        .size(13.5_f32)
                        .color(TEXT_MUTED),
                );
            });
        }
    }

    fn render_general_section(&mut self, ui: &mut Ui, width: f32) {
        Self::render_section_header(
            ui,
            "General",
            "Configure your active inference provider and local runtime defaults.",
        );
        self.render_general_cards(ui, width);
    }

    fn render_general_cards(&mut self, ui: &mut Ui, width: f32) {
        Self::section_card(ui, width, |ui, inner_w| {
            ui.label(
                egui::RichText::new("Inference Provider")
                    .size(14.0_f32)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.label(
                egui::RichText::new("Select where Oxide Studio routes reasoning requests.")
                    .size(12.0_f32)
                    .color(TEXT_MUTED),
            );
            ui.add_space(10.0_f32);

            let p = self.draft_config.active_provider;
            let is_native = p == ProviderKind::OxideNative;
            let is_ollama = p == ProviderKind::Ollama;
            let is_cloud = !is_native && !is_ollama;

            let cols = if inner_w >= 440.0_f32 {
                3
            } else if inner_w >= 280.0_f32 {
                2
            } else {
                1
            };
            let spacing = 8.0_f32;
            let col_w = ((inner_w - spacing * (cols as f32 - 1.0_f32)) / cols as f32).max(100.0_f32);
            let provider_cards = [
                (is_native, "Oxide Native", "Embedded local GGUF", 0_usize),
                (is_ollama, "Ollama", "Local Ollama server", 1_usize),
                (is_cloud, "Cloud API", "External model API", 2_usize),
            ];
            for chunk in provider_cards.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = spacing;
                    for (selected, title, sub, idx) in chunk {
                        if Self::render_selectable_card(ui, col_w, *selected, title, sub) {
                            self.draft_config.active_provider = match *idx {
                                0 => ProviderKind::OxideNative,
                                1 => ProviderKind::Ollama,
                                _ => match self.cloud_provider_subtab {
                                    CloudProviderKind::Anthropic => ProviderKind::Anthropic,
                                    CloudProviderKind::OpenAi => ProviderKind::OpenAi,
                                    CloudProviderKind::Gemini => ProviderKind::Gemini,
                                    CloudProviderKind::DeepSeek => ProviderKind::Deepseek,
                                    CloudProviderKind::CustomOpenAi => ProviderKind::CustomOpenai,
                                },
                            };
                        }
                    }
                });
                ui.add_space(6.0_f32);
            }
        });

        ui.add_space(12.0_f32);

        let p = self.draft_config.active_provider;
        if p == ProviderKind::OxideNative {
            Self::section_card(ui, width, |ui, inner_w| {
                ui.label(
                    egui::RichText::new("Oxide Native Runtime")
                        .size(14.0_f32)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(10.0_f32);

                let current_model = self
                    .draft_config
                    .oxide_native_model
                    .clone()
                    .unwrap_or_default();
                let mut selected = current_model.clone();
                let models = self.available_gguf_models.clone();
                let mut do_rescan = false;

                let combo_w = Self::effective_input_width(inner_w, 270.0_f32, 85.0_f32);
                Self::render_setting_row_w(
                    ui,
                    inner_w,
                    270.0_f32,
                    "Installed GGUF Model",
                    "Model weights loaded by the embedded runtime",
                    |ui| {
                        if ui.button("Rescan").clicked() {
                            do_rescan = true;
                        }
                        let display_text = if selected.is_empty() {
                            "Select a model...".to_string()
                        } else if selected.len() > 24 {
                            format!("{}...", &selected[..21])
                        } else {
                            selected.clone()
                        };
                        ComboBox::from_id_salt("native_model_combo")
                            .width(combo_w)
                            .selected_text(display_text)
                            .show_ui(ui, |ui| {
                                for m in &models {
                                    ui.selectable_value(&mut selected, m.clone(), m);
                                }
                            })
                            .response
                            .on_hover_text(&selected);
                    },
                );

                if do_rescan {
                    self.refresh_available_models();
                }
                if selected != current_model && !selected.is_empty() {
                    self.draft_config.oxide_native_model = Some(selected.clone());
                    self.draft_config.task_routing.architect_model = selected;
                }

                ui.add_space(8.0_f32);
                ui.separator();
                ui.add_space(8.0_f32);

                let mut port = self.draft_config.oxide_native_port.unwrap_or(11435);
                Self::render_setting_row_w(
                    ui,
                    inner_w,
                    120.0_f32,
                    "Local Server Port",
                    "TCP port for the embedded inference endpoint",
                    |ui| {
                        if ui
                            .add(DragValue::new(&mut port).range(1024..=65535))
                            .changed()
                        {
                            self.draft_config.oxide_native_port = Some(port);
                        }
                    },
                );
            });
        } else if p == ProviderKind::Ollama {
            Self::section_card(ui, width, |ui, inner_w| {
                ui.label(
                    egui::RichText::new("Ollama Server")
                        .size(14.0_f32)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(10.0_f32);

                let ollama_input_w = Self::effective_input_width(inner_w, 240.0_f32, 10.0_f32);
                Self::render_setting_row_w(
                    ui,
                    inner_w,
                    240.0_f32,
                    "Base URL",
                    "Endpoint of your local Ollama daemon",
                    |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.draft_config.ollama_base_url)
                                .desired_width(ollama_input_w),
                        );
                    },
                );

                ui.add_space(8.0_f32);
                ui.separator();
                ui.add_space(8.0_f32);

                Self::render_setting_row_w(
                    ui,
                    inner_w,
                    240.0_f32,
                    "Model Tag",
                    "Installed Ollama model identifier",
                    |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.draft_config.ollama_model)
                                .desired_width(ollama_input_w),
                        );
                    },
                );
            });
        } else {
            Self::section_card(ui, width, |ui, _| {
                ui.label(
                    egui::RichText::new("Active Cloud Provider")
                        .size(14.0_f32)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(8.0_f32);

                ui.horizontal_wrapped(|ui| {
                    let sub = self.cloud_provider_subtab;
                    let providers = [
                        (CloudProviderKind::Anthropic, "Anthropic", ProviderKind::Anthropic),
                        (CloudProviderKind::OpenAi, "OpenAI", ProviderKind::OpenAi),
                        (CloudProviderKind::Gemini, "Gemini", ProviderKind::Gemini),
                        (CloudProviderKind::DeepSeek, "DeepSeek", ProviderKind::Deepseek),
                        (
                            CloudProviderKind::CustomOpenAi,
                            "Custom",
                            ProviderKind::CustomOpenai,
                        ),
                    ];
                    for (kind, label, pk) in providers {
                        if ui.selectable_label(sub == kind, label).clicked() {
                            self.cloud_provider_subtab = kind;
                            self.draft_config.active_provider = pk;
                        }
                    }
                });

                ui.add_space(6.0_f32);
                ui.label(
                    egui::RichText::new("Configure API keys and model names in the Models tab.")
                        .size(12.0_f32)
                        .color(TEXT_MUTED),
                );
            });
        }

        ui.add_space(12.0_f32);

        Self::section_card(ui, width, |ui, inner_w| {
            let fallback = &mut self.draft_config.enable_cloud_fallback;
            Self::render_setting_row_w(
                ui,
                inner_w,
                70.0_f32,
                "Cloud Fallback",
                "Auto-retry on cloud if local native engine hits OOM or errors",
                |ui| {
                    toggle_switch(ui, fallback);
                },
            );
        });
    }

    fn render_models_section(&mut self, ui: &mut Ui, width: f32) {
        Self::render_section_header(
            ui,
            "Models",
            "Manage agent role routing, cloud API credentials, and sampling limits.",
        );
        self.render_models_cards(ui, width);
    }

    fn build_role_model_choices(&self) -> Vec<String> {
        let mut list = self.available_gguf_models.clone();
        if !self.draft_config.ollama_model.trim().is_empty()
            && !list.contains(&self.draft_config.ollama_model)
        {
            list.push(self.draft_config.ollama_model.clone());
        }
        for preset in [
            "claude-3-7-sonnet-latest",
            "claude-3-5-sonnet-latest",
            "claude-3-5-haiku-latest",
            "gpt-4o",
            "gpt-4o-mini",
            "o3-mini",
            "gemini-2.5-pro",
            "gemini-2.5-flash",
            "deepseek-chat",
            "deepseek-reasoner",
        ] {
            let s = preset.to_string();
            if !list.contains(&s) {
                list.push(s);
            }
        }
        list
    }

    fn render_model_dropdown_row(
        ui: &mut Ui,
        row_w: f32,
        id_salt: &str,
        title: &str,
        subtitle: &str,
        value: &mut String,
        choices: &[String],
    ) {
        let ctrl_w = 270.0_f32;
        let eff_w = Self::effective_input_width(row_w, ctrl_w, 10.0_f32);
        let mut options = choices.to_vec();
        if !value.trim().is_empty() && !options.contains(value) {
            options.insert(0, value.clone());
        }

        Self::render_setting_row_w(ui, row_w, ctrl_w, title, subtitle, |ui| {
            let display = if value.is_empty() {
                "Select a model...".to_string()
            } else if value.len() > 30 {
                format!("{}...", &value[..27])
            } else {
                value.clone()
            };
            let hover_txt = value.clone();
            ComboBox::from_id_salt(id_salt)
                .width(eff_w)
                .selected_text(display)
                .show_ui(ui, |ui| {
                    for m in &options {
                        ui.selectable_value(value, m.clone(), m);
                    }
                })
                .response
                .on_hover_text(hover_txt);
        });
    }

    fn render_opt_model_dropdown_row(
        ui: &mut Ui,
        row_w: f32,
        id_salt: &str,
        title: &str,
        subtitle: &str,
        target: &mut Option<String>,
        presets: &[&str],
    ) {
        let mut s = target.clone().unwrap_or_default();
        let mut options: Vec<String> = presets.iter().map(|p| (*p).to_string()).collect();
        if !s.trim().is_empty() && !options.contains(&s) {
            options.insert(0, s.clone());
        }

        let ctrl_w = 270.0_f32;
        let eff_w = Self::effective_input_width(row_w, ctrl_w, 10.0_f32);
        Self::render_setting_row_w(ui, row_w, ctrl_w, title, subtitle, |ui| {
            let display = if s.is_empty() {
                "Select a model...".to_string()
            } else if s.len() > 30 {
                format!("{}...", &s[..27])
            } else {
                s.clone()
            };
            let hover_txt = s.clone();
            let prev = s.clone();
            ComboBox::from_id_salt(id_salt)
                .width(eff_w)
                .selected_text(display)
                .show_ui(ui, |ui| {
                    for m in &options {
                        ui.selectable_value(&mut s, m.clone(), m);
                    }
                })
                .response
                .on_hover_text(hover_txt);
            if s != prev {
                *target = if s.trim().is_empty() { None } else { Some(s) };
            }
        });
    }

    fn render_models_cards(&mut self, ui: &mut Ui, width: f32) {
        let role_choices = self.build_role_model_choices();
        let mut do_rescan = false;

        Self::section_card(ui, width, |ui, inner_w| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new("Orchestrator Settings")
                            .size(14.0_f32)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        egui::RichText::new("Select installed local or cloud models for each agent role.")
                            .size(12.0_f32)
                            .color(TEXT_MUTED),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Rescan Models").clicked() {
                        do_rescan = true;
                    }
                });
            });
            ui.add_space(10.0_f32);

            Self::render_model_dropdown_row(
                ui,
                inner_w,
                "role_architect_combo",
                "Architect Model",
                "Lead orchestrator and planner",
                &mut self.draft_config.task_routing.architect_model,
                &role_choices,
            );
            ui.add_space(8.0_f32);
            ui.separator();
            ui.add_space(8.0_f32);

            Self::render_model_dropdown_row(
                ui,
                inner_w,
                "role_coder_combo",
                "Coder Subagent Model",
                "Code generation and file edits",
                &mut self.draft_config.task_routing.coder_subagent_model,
                &role_choices,
            );
            ui.add_space(8.0_f32);
            ui.separator();
            ui.add_space(8.0_f32);

            Self::render_model_dropdown_row(
                ui,
                inner_w,
                "role_research_combo",
                "Research Subagent Model",
                "Codebase search and analysis",
                &mut self.draft_config.task_routing.research_subagent_model,
                &role_choices,
            );
            ui.add_space(8.0_f32);
            ui.separator();
            ui.add_space(8.0_f32);

            Self::render_model_dropdown_row(
                ui,
                inner_w,
                "role_tester_combo",
                "Tester Subagent Model",
                "Verification and test execution",
                &mut self.draft_config.task_routing.tester_subagent_model,
                &role_choices,
            );
        });

        if do_rescan {
            self.refresh_available_models();
        }

        ui.add_space(12.0_f32);

        Self::section_card(ui, width, |ui, inner_w| {
            ui.label(
                egui::RichText::new("API Keys")
                    .size(14.0_f32)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.label(
                egui::RichText::new("Credentials and model presets for cloud inference providers.")
                    .size(12.0_f32)
                    .color(TEXT_MUTED),
            );
            ui.add_space(10.0_f32);

            Self::render_masked_key_input(
                ui,
                inner_w,
                "Anthropic API Key",
                &mut self.draft_config.anthropic_api_key,
                self.reveal_keys.entry("anthropic".to_string()).or_insert(false),
            );
            ui.add_space(6.0_f32);
            let anthropic_presets = vec![
                "claude-3-7-sonnet-latest".to_string(),
                "claude-3-5-sonnet-latest".to_string(),
                "claude-3-5-haiku-latest".to_string(),
                "claude-3-opus-latest".to_string(),
            ];
            Self::render_model_dropdown_row(
                ui,
                inner_w,
                "cloud_anthropic_combo",
                "Anthropic Model",
                "Default Claude model",
                &mut self.draft_config.anthropic_model,
                &anthropic_presets,
            );

            ui.add_space(8.0_f32);
            ui.separator();
            ui.add_space(8.0_f32);

            Self::render_masked_key_input(
                ui,
                inner_w,
                "OpenAI API Key",
                &mut self.draft_config.openai_api_key,
                self.reveal_keys.entry("openai".to_string()).or_insert(false),
            );
            ui.add_space(6.0_f32);
            let openai_presets = vec![
                "gpt-4o".to_string(),
                "gpt-4o-mini".to_string(),
                "o3-mini".to_string(),
                "o1".to_string(),
            ];
            Self::render_model_dropdown_row(
                ui,
                inner_w,
                "cloud_openai_combo",
                "OpenAI Model",
                "Default GPT model",
                &mut self.draft_config.openai_model,
                &openai_presets,
            );

            ui.add_space(8.0_f32);
            ui.separator();
            ui.add_space(8.0_f32);

            Self::render_masked_key_input(
                ui,
                inner_w,
                "Gemini API Key",
                &mut self.draft_config.gemini_api_key,
                self.reveal_keys.entry("gemini".to_string()).or_insert(false),
            );
            ui.add_space(6.0_f32);
            Self::render_opt_model_dropdown_row(
                ui,
                inner_w,
                "cloud_gemini_combo",
                "Gemini Model",
                "Default Gemini model",
                &mut self.draft_config.gemini_model,
                &["gemini-2.5-pro", "gemini-2.5-flash", "gemini-2.0-flash"],
            );

            ui.add_space(8.0_f32);
            ui.separator();
            ui.add_space(8.0_f32);

            Self::render_masked_key_input(
                ui,
                inner_w,
                "DeepSeek API Key",
                &mut self.draft_config.deepseek_api_key,
                self.reveal_keys.entry("deepseek".to_string()).or_insert(false),
            );
            ui.add_space(6.0_f32);
            Self::render_opt_model_dropdown_row(
                ui,
                inner_w,
                "cloud_deepseek_combo",
                "DeepSeek Model",
                "Default DeepSeek model",
                &mut self.draft_config.deepseek_model,
                &["deepseek-chat", "deepseek-reasoner"],
            );

            ui.add_space(8.0_f32);
            ui.separator();
            ui.add_space(8.0_f32);

            Self::render_opt_row(
                ui,
                inner_w,
                "Custom OpenAI Base URL",
                "OpenAI-compatible endpoint URL",
                &mut self.draft_config.custom_openai_url,
            );
            ui.add_space(6.0_f32);
            Self::render_opt_row(
                ui,
                inner_w,
                "Custom OpenAI Model",
                "Model name on custom endpoint",
                &mut self.draft_config.custom_openai_model,
            );
        });

        ui.add_space(12.0_f32);

        Self::section_card(ui, width, |ui, inner_w| {
            ui.label(
                egui::RichText::new("Sampling & Context")
                    .size(14.0_f32)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(10.0_f32);

            let temp = &mut self.draft_config.temperature;
            Self::render_setting_row_w(
                ui,
                inner_w,
                250.0_f32,
                "Temperature",
                "Lower values produce more deterministic code",
                |ui| {
                    Self::render_styled_slider_f32(ui, temp, 0.0_f32, 1.0_f32, 0.05_f32, 240.0_f32);
                },
            );

            ui.add_space(8.0_f32);
            ui.separator();
            ui.add_space(8.0_f32);

            let ctx_limit = &mut self.draft_config.context_limit;
            Self::render_setting_row_w(
                ui,
                inner_w,
                260.0_f32,
                "Context Limit",
                "Maximum token context window per request",
                |ui| {
                    Self::render_styled_slider_u32(
                        ui,
                        "ctx_limit",
                        ctx_limit,
                        4096,
                        131072,
                        1024,
                        "tok",
                        250.0_f32,
                    );
                },
            );

            ui.add_space(8.0_f32);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Presets:").size(12.0_f32).color(TEXT_MUTED));
                for preset in [4096, 8192, 16384, 32768, 65536, 131072] {
                    if ui
                        .selectable_label(
                            self.draft_config.context_limit == preset,
                            preset.to_string(),
                        )
                        .clicked()
                    {
                        self.draft_config.context_limit = preset;
                    }
                }
            });
        });
    }

    fn render_model_row(
        ui: &mut Ui,
        row_w: f32,
        title: &str,
        subtitle: &str,
        value: &mut String,
    ) {
        let ctrl_w = 270.0_f32;
        let eff_w = Self::effective_input_width(row_w, ctrl_w, 10.0_f32);
        Self::render_setting_row_w(ui, row_w, ctrl_w, title, subtitle, |ui| {
            let hover_txt = value.clone();
            ui.add(egui::TextEdit::singleline(value).desired_width(eff_w))
                .on_hover_text(hover_txt);
        });
    }

    fn render_opt_row(
        ui: &mut Ui,
        row_w: f32,
        title: &str,
        subtitle: &str,
        target: &mut Option<String>,
    ) {
        let mut s = target.clone().unwrap_or_default();
        let ctrl_w = 270.0_f32;
        let eff_w = Self::effective_input_width(row_w, ctrl_w, 10.0_f32);
        Self::render_setting_row_w(ui, row_w, ctrl_w, title, subtitle, |ui| {
            let hover_txt = s.clone();
            if ui
                .add(egui::TextEdit::singleline(&mut s).desired_width(eff_w))
                .on_hover_text(hover_txt)
                .changed()
            {
                *target = if s.trim().is_empty() { None } else { Some(s) };
            }
        });
    }

    fn render_masked_key_input(
        ui: &mut Ui,
        row_w: f32,
        label: &str,
        target_opt: &mut Option<String>,
        revealed: &mut bool,
    ) {
        let ctrl_w = 270.0_f32;
        let eff_w = Self::effective_input_width(row_w, ctrl_w, 64.0_f32);
        Self::render_setting_row_w(ui, row_w, ctrl_w, label, "", |ui| {
            let toggle_label = if *revealed { "Hide" } else { "Show" };
            if ui.button(toggle_label).clicked() {
                *revealed = !*revealed;
            }

            let mut val = target_opt.clone().unwrap_or_default();
            let text_edit = egui::TextEdit::singleline(&mut val)
                .password(!*revealed)
                .desired_width(eff_w);
            if ui.add(text_edit).changed() {
                *target_opt = if val.trim().is_empty() {
                    None
                } else {
                    Some(val)
                };
            }
        });
    }

    fn render_hardware_section(&mut self, ui: &mut Ui, width: f32) {
        Self::render_section_header(
            ui,
            "Hardware",
            "Configure compute acceleration backend and GPU VRAM layer offloading.",
        );
        self.render_hardware_cards(ui, width);
    }

    fn render_hardware_cards(&mut self, ui: &mut Ui, width: f32) {
        Self::section_card(ui, width, |ui, inner_w| {
            ui.label(
                egui::RichText::new("Acceleration Mode")
                    .size(14.0_f32)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.label(
                egui::RichText::new("Select the compute backend for local transformer inference.")
                    .size(12.0_f32)
                    .color(TEXT_MUTED),
            );
            ui.add_space(10.0_f32);

            let cur = self.draft_config.hardware_acceleration;
            let modes = [
                (HardwareAccelerationMode::Auto, "Auto", "Best detected GPU"),
                (
                    HardwareAccelerationMode::NvidiaCuda,
                    "CUDA",
                    "NVIDIA GPU",
                ),
                (
                    HardwareAccelerationMode::AmdRocm,
                    "Vulkan / ROCm",
                    "AMD Radeon GPU",
                ),
                (
                    HardwareAccelerationMode::IntelGpu,
                    "Intel oneAPI",
                    "Intel Arc / iGPU",
                ),
                (
                    HardwareAccelerationMode::DirectMl,
                    "DirectML",
                    "Windows GPU",
                ),
                (HardwareAccelerationMode::Cpu, "CPU", "System RAM only"),
            ];

            let cols = if inner_w >= 440.0_f32 {
                3
            } else if inner_w >= 280.0_f32 {
                2
            } else {
                1
            };
            let spacing = 8.0_f32;
            let col_w = ((inner_w - spacing * (cols as f32 - 1.0_f32)) / cols as f32).max(100.0_f32);
            for chunk in modes.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = spacing;
                    for (mode, title, sub) in chunk {
                        if Self::render_selectable_card(ui, col_w, cur == *mode, title, sub) {
                            self.draft_config.hardware_acceleration = *mode;
                        }
                    }
                });
                ui.add_space(6.0_f32);
            }
        });

        ui.add_space(12.0_f32);

        Self::section_card(ui, width, |ui, inner_w| {
            ui.label(
                egui::RichText::new("Hybrid GPU Layer Offload")
                    .size(14.0_f32)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.label(
                egui::RichText::new("Balance transformer layers between GPU VRAM and system RAM.")
                    .size(12.0_f32)
                    .color(TEXT_MUTED),
            );
            ui.add_space(10.0_f32);

            let mut policy = self.draft_config.gpu_offload_policy;
            let policy_label = match policy {
                GpuOffloadPolicy::FullGpu => "Full GPU (All layers)",
                GpuOffloadPolicy::HybridSplit => "Dynamic Hybrid Split",
                GpuOffloadPolicy::CustomLayers => "Custom Layer Count",
                GpuOffloadPolicy::CpuOnly => "CPU Only (0 layers)",
            };

            let combo_w = Self::effective_input_width(inner_w, 240.0_f32, 16.0_f32);
            Self::render_setting_row_w(
                ui,
                inner_w,
                240.0_f32,
                "Offload Policy",
                "How model layers are distributed across memory",
                |ui| {
                    ComboBox::from_id_salt("gpu_policy_combo")
                        .width(combo_w)
                        .selected_text(policy_label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut policy,
                                GpuOffloadPolicy::FullGpu,
                                "Full GPU (All layers)",
                            );
                            ui.selectable_value(
                                &mut policy,
                                GpuOffloadPolicy::HybridSplit,
                                "Dynamic Hybrid Split",
                            );
                            ui.selectable_value(
                                &mut policy,
                                GpuOffloadPolicy::CustomLayers,
                                "Custom Layer Count",
                            );
                            ui.selectable_value(
                                &mut policy,
                                GpuOffloadPolicy::CpuOnly,
                                "CPU Only (0 layers)",
                            );
                        });
                },
            );
            self.draft_config.gpu_offload_policy = policy;

            ui.add_space(8.0_f32);
            ui.separator();
            ui.add_space(8.0_f32);

            let can_edit_layers = policy == GpuOffloadPolicy::CustomLayers
                || policy == GpuOffloadPolicy::HybridSplit;
            let layers = &mut self.draft_config.gpu_offload_layers;
            let mut layers_u32 = (*layers).clamp(0, 128) as u32;
            ui.add_enabled_ui(can_edit_layers, |ui| {
                Self::render_setting_row_w(
                    ui,
                    inner_w,
                    260.0_f32,
                    "GPU Offload Layers",
                    "Number of transformer layers pinned to VRAM",
                    |ui| {
                        Self::render_styled_slider_u32(
                            ui,
                            "gpu_layers",
                            &mut layers_u32,
                            0,
                            128,
                            1,
                            "layers",
                            250.0_f32,
                        );
                    },
                );
            });
            *layers = layers_u32 as i32;
        });
    }

    fn render_governor_section(&mut self, ui: &mut Ui, width: f32) {
        Self::render_section_header(
            ui,
            "Governor",
            "Control subagent concurrency limits, throttling, and workspace sandboxing.",
        );
        self.render_governor_cards(ui, width);
    }

    fn render_governor_cards(&mut self, ui: &mut Ui, width: f32) {
        Self::section_card(ui, width, |ui, inner_w| {
            ui.label(
                egui::RichText::new("Concurrency Governor")
                    .size(14.0_f32)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(10.0_f32);

            let enable_sub = &mut self.draft_config.enable_subagents;
            Self::render_setting_row_w(
                ui,
                inner_w,
                70.0_f32,
                "Autonomous Subagents",
                "Allow the orchestrator to delegate subtasks to worker agents",
                |ui| {
                    toggle_switch(ui, enable_sub);
                },
            );

            ui.add_space(8.0_f32);
            ui.separator();
            ui.add_space(8.0_f32);

            let enabled = self.draft_config.enable_subagents;
            let max_sub = &mut self.draft_config.max_concurrent_subagents;
            let mut max_sub_u32 = (*max_sub).clamp(1, 16) as u32;
            ui.add_enabled_ui(enabled, |ui| {
                Self::render_setting_row_w(
                    ui,
                    inner_w,
                    260.0_f32,
                    "Max Concurrent Subagents",
                    "Upper bound on parallel worker threads (1 to 16)",
                    |ui| {
                        Self::render_styled_slider_u32(
                            ui,
                            "max_subagents",
                            &mut max_sub_u32,
                            1,
                            16,
                            1,
                            "workers",
                            250.0_f32,
                        );
                    },
                );
            });
            *max_sub = max_sub_u32 as usize;

            ui.add_space(8.0_f32);
            ui.separator();
            ui.add_space(8.0_f32);

            let throttle = &mut self.draft_config.auto_throttle_on_high_load;
            Self::render_setting_row_w(
                ui,
                inner_w,
                70.0_f32,
                "Auto-Throttle on High Load",
                "Reduce concurrency when RAM > 85% or CPU > 88%",
                |ui| {
                    toggle_switch(ui, throttle);
                },
            );
        });

        ui.add_space(12.0_f32);

        Self::section_card(ui, width, |ui, inner_w| {
            ui.label(
                egui::RichText::new("Security & Sandbox")
                    .size(14.0_f32)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(10.0_f32);

            let mut sec_mode = self.draft_config.security_mode;
            let mode_label = match sec_mode {
                SecurityReviewMode::Turbo => "Turbo (Autonomous)",
                SecurityReviewMode::Auto => "Auto (Heuristic)",
                SecurityReviewMode::Default => "Default (Prompt on sensitive)",
                SecurityReviewMode::RequestReview => "Request Review (Confirm all)",
            };

            let combo_w = Self::effective_input_width(inner_w, 250.0_f32, 16.0_f32);
            Self::render_setting_row_w(
                ui,
                inner_w,
                250.0_f32,
                "Security Review Mode",
                "Approval policy for commands and file mutations",
                |ui| {
                    ComboBox::from_id_salt("sec_mode_combo")
                        .width(combo_w)
                        .selected_text(mode_label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut sec_mode,
                                SecurityReviewMode::Turbo,
                                "Turbo (Autonomous)",
                            );
                            ui.selectable_value(
                                &mut sec_mode,
                                SecurityReviewMode::Auto,
                                "Auto (Heuristic)",
                            );
                            ui.selectable_value(
                                &mut sec_mode,
                                SecurityReviewMode::Default,
                                "Default (Prompt on sensitive)",
                            );
                            ui.selectable_value(
                                &mut sec_mode,
                                SecurityReviewMode::RequestReview,
                                "Request Review (Confirm all)",
                            );
                        });
                },
            );
            self.draft_config.security_mode = sec_mode;

            ui.add_space(8.0_f32);
            ui.separator();
            ui.add_space(8.0_f32);

            let sandbox = &mut self.draft_config.enforce_workspace_sandbox;
            Self::render_setting_row_w(
                ui,
                inner_w,
                70.0_f32,
                "Enforce Workspace Sandbox",
                "Restrict file and command I/O to the active project directory",
                |ui| {
                    toggle_switch(ui, sandbox);
                },
            );

            ui.add_space(8.0_f32);
            ui.separator();
            ui.add_space(8.0_f32);

            let net = &mut self.draft_config.allow_internet_access;
            Self::render_setting_row_w(
                ui,
                inner_w,
                70.0_f32,
                "Allow Internet Access",
                "Permit subagents to search and download packages",
                |ui| {
                    toggle_switch(ui, net);
                },
            );

            ui.add_space(8.0_f32);
            ui.separator();
            ui.add_space(8.0_f32);

            let local_scripts = &mut self.draft_config.allow_local_project_scripts;
            Self::render_setting_row_w(
                ui,
                inner_w,
                70.0_f32,
                "Allow Local Project Scripts",
                "Permit relative .bat, .cmd, and .ps1 scripts inside the active project root",
                |ui| {
                    toggle_switch(ui, local_scripts);
                },
            );
        });

        ui.add_space(12.0_f32);

        Self::section_card(ui, width, |ui, inner_w| {
            ui.label(
                egui::RichText::new("Command Allowlist")
                    .size(14.0_f32)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(10.0_f32);

            let mut current_bins: Vec<String> = self
                .draft_config
                .permitted_terminal_binaries
                .clone()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(CommandPolicy::default_binary_list);

            let mut add_triggered = false;
            Self::render_setting_row_w(
                ui,
                inner_w,
                260.0_f32,
                "Add Allowed Binary",
                "Permit a CLI binary inside the workspace sandbox without Administrator privileges",
                |ui| {
                    let add_w = 64.0_f32;
                    let edit_w = (ui.available_width() - add_w - 8.0_f32).max(100.0_f32);
                    ui.horizontal(|ui| {
                        let edit_resp = ui.add_sized(
                            Vec2::new(edit_w, 28.0_f32),
                            egui::TextEdit::singleline(&mut self.allowlist_input)
                                .hint_text("e.g. ninja, dotnet, javac"),
                        );
                        if edit_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            add_triggered = true;
                        }
                        if ui
                            .add_sized(
                                Vec2::new(add_w, 28.0_f32),
                                egui::Button::new(
                                    egui::RichText::new("Add")
                                        .size(12.5_f32)
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(ACCENT_BLUE)
                                .rounding(Rounding::same(6.0_f32)),
                            )
                            .clicked()
                        {
                            add_triggered = true;
                        }
                    });
                },
            );

            if add_triggered {
                let candidate = self.allowlist_input.trim().to_lowercase();
                let norm = std::path::Path::new(&candidate)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&candidate)
                    .to_string();
                if norm.is_empty() {
                    self.allowlist_error = Some("Enter a binary name to add.".to_string());
                } else if CommandPolicy::is_blocked_binary(&norm) {
                    self.allowlist_error = Some(format!(
                        "'{}' is prohibited by Oxide security policy and cannot be allowlisted.",
                        norm
                    ));
                } else {
                    if !current_bins.iter().any(|b| b.eq_ignore_ascii_case(&norm)) {
                        current_bins.push(norm);
                        current_bins.sort();
                        self.draft_config.permitted_terminal_binaries = Some(current_bins.clone());
                    }
                    self.allowlist_input.clear();
                    self.allowlist_error = None;
                }
            }

            if let Some(ref err) = self.allowlist_error {
                ui.add_space(4.0_f32);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(err)
                            .size(11.5_f32)
                            .color(ACCENT_RED),
                    )
                    .wrap(),
                );
            }

            ui.add_space(8.0_f32);
            ui.separator();
            ui.add_space(8.0_f32);

            Self::render_setting_row_w(
                ui,
                inner_w,
                140.0_f32,
                "Reset Command Allowlist",
                &format!("Currently {} permitted binaries in sandbox", current_bins.len()),
                |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Reset Defaults")
                                    .size(12.0_f32)
                                    .color(TEXT_SECONDARY),
                            )
                            .fill(BG_CARD_HOVER)
                            .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                            .rounding(Rounding::same(6.0_f32))
                            .min_size(Vec2::new(116.0_f32, 28.0_f32)),
                        )
                        .clicked()
                    {
                        self.draft_config.permitted_terminal_binaries = None;
                        self.allowlist_error = None;
                    }
                },
            );

            ui.add_space(8.0_f32);
            let mut to_remove: Option<String> = None;
            let cols = ((inner_w / 108.0_f32).floor() as usize).clamp(2, 6);
            let gap = 6.0_f32;
            let cell_w = ((inner_w - gap * (cols.saturating_sub(1) as f32)) / cols as f32)
                .max(72.0_f32);
            for row in current_bins.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for bin in row {
                        ui.allocate_ui_with_layout(
                            Vec2::new(cell_w, 26.0_f32),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                Frame::none()
                                    .fill(BG_CARD_HOVER)
                                    .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                                    .rounding(Rounding::same(6.0_f32))
                                    .inner_margin(Margin::symmetric(8.0_f32, 3.0_f32))
                                    .show(ui, |ui| {
                                        let inner_cell = (cell_w - 16.0_f32).max(40.0_f32);
                                        ui.set_width(inner_cell);
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(bin)
                                                        .size(11.5_f32)
                                                        .monospace()
                                                        .color(TEXT_PRIMARY),
                                                )
                                                .truncate(),
                                            );
                                            if current_bins.len() > 1 {
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        let x_btn = ui.add(
                                                            egui::Button::new(
                                                                egui::RichText::new("x")
                                                                    .size(11.0_f32)
                                                                    .color(TEXT_MUTED),
                                                            )
                                                            .frame(false),
                                                        );
                                                        if x_btn
                                                            .on_hover_text(format!("Remove {}", bin))
                                                            .clicked()
                                                        {
                                                            to_remove = Some(bin.clone());
                                                        }
                                                    },
                                                );
                                            }
                                        });
                                    });
                            },
                        );
                    }
                });
                ui.add_space(5.0_f32);
            }

            if let Some(rem) = to_remove {
                current_bins.retain(|b| b != &rem);
                self.draft_config.permitted_terminal_binaries = Some(current_bins);
            }
        });
    }

    fn render_skills_section(&mut self, ui: &mut Ui, width: f32) {
        Self::render_section_header(
            ui,
            "Skills & Toolchains",
            "Global skills, detected system compilers/CLIs, and slash commands available to all agents.",
        );

        let toolchains = crate::security::discover_system_toolchains();

        Self::section_card(ui, width, |ui, _inner_w| {
            ui.label(
                egui::RichText::new(format!(
                    "Detected System Toolchains ({})",
                    toolchains.tools.len()
                ))
                .size(14.0_f32)
                .strong()
                .color(TEXT_PRIMARY),
            );
            ui.add_space(4.0_f32);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(
                        "Automatically discovered at startup and injected into PATH, INCLUDE, and LIB for all agent commands.",
                    )
                    .size(12.0_f32)
                    .color(TEXT_MUTED),
                )
                .wrap(),
            );
            ui.add_space(10.0_f32);

            if toolchains.tools.is_empty() {
                ui.label(
                    egui::RichText::new("No standard toolchains detected.")
                        .size(12.5_f32)
                        .color(TEXT_DIM),
                );
            } else {
                for entry in &toolchains.tools {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0_f32, 3.0_f32);
                        ui.label(
                            egui::RichText::new(format!("{}:", entry.name))
                                .size(12.5_f32)
                                .strong()
                                .color(ACCENT_BLUE),
                        );
                        ui.label(
                            egui::RichText::new(entry.binary_path.display().to_string())
                                .size(11.5_f32)
                                .monospace()
                                .color(TEXT_SECONDARY),
                        );
                        if let Some(ref ver) = entry.version {
                            ui.label(
                                egui::RichText::new(format!("({})", ver))
                                    .size(11.5_f32)
                                    .color(TEXT_MUTED),
                            );
                        }
                    });
                    ui.add_space(4.0_f32);
                }
            }
        });

        ui.add_space(12.0_f32);

        Self::section_card(ui, width, |ui, _inner_w| {
            ui.label(
                egui::RichText::new("Global Toolchain Skills Prompt")
                    .size(14.0_f32)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(4.0_f32);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(
                        "Injected into the Lead Architect and every Subagent so all models know how to invoke local compilers and tools.",
                    )
                    .size(12.0_f32)
                    .color(TEXT_MUTED),
                )
                .wrap(),
            );
            ui.add_space(8.0_f32);
            Frame::none()
                .fill(BG_DARK)
                .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                .rounding(Rounding::same(8.0_f32))
                .inner_margin(Margin::same(10.0_f32))
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(crate::orchestrator::GLOBAL_TOOLCHAIN_SKILLS)
                                .size(11.5_f32)
                                .monospace()
                                .color(TEXT_SECONDARY),
                        )
                        .wrap(),
                    );
                });
        });

        ui.add_space(12.0_f32);

        Self::section_card(ui, width, |ui, _inner_w| {
            ui.label(
                egui::RichText::new("Built-in Slash Commands")
                    .size(14.0_f32)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(8.0_f32);
            let cmds = [
                ("/plan", "Generate architectural blueprint without editing"),
                ("/fix", "Debug and fix a build or runtime error"),
                ("/btw", "Ask a quick side question without running tools"),
                ("/build", "Compile and verify the project build"),
                ("/test", "Run project test suite and report results"),
                ("/clear", "Start a new conversation"),
                ("/search", "Search workspace symbols and files"),
            ];
            for (cmd, desc) in cmds {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(10.0_f32, 3.0_f32);
                    ui.label(
                        egui::RichText::new(cmd)
                            .size(12.5_f32)
                            .monospace()
                            .strong()
                            .color(ACCENT_CYAN),
                    );
                    ui.label(
                        egui::RichText::new(desc)
                            .size(12.0_f32)
                            .color(TEXT_SECONDARY),
                    );
                });
                ui.add_space(4.0_f32);
            }
        });
    }

    /// Renders Settings as a centered, viewport-clamped 2-column modal overlay.
    pub fn render_modal(
        &mut self,
        ctx: &egui::Context,
        is_open: &mut bool,
        state: Arc<AppState>,
        tokio_handle: &tokio::runtime::Handle,
    ) {
        if !*is_open {
            return;
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            *is_open = false;
            return;
        }

        let screen = ctx.screen_rect();
        // Translucent dark backdrop
        egui::Area::new(egui::Id::new("settings_modal_backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (bg_rect, bg_resp) =
                    ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter()
                    .rect_filled(bg_rect, Rounding::ZERO, Color32::from_black_alpha(170));
                if bg_resp.clicked() {
                    *is_open = false;
                }
            });

        let modal_w = (screen.width() * 0.90_f32)
            .min(960.0_f32)
            .min((screen.width() - 32.0_f32).max(280.0_f32));
        let modal_h = (screen.height() * 0.84_f32)
            .min(760.0_f32)
            .min((screen.height() - 32.0_f32).max(280.0_f32));
        let modal_pos = Pos2::new(
            (screen.center().x - modal_w * 0.5_f32).max(16.0_f32),
            (screen.center().y - modal_h * 0.5_f32).max(16.0_f32),
        );
        let modal_rect = Rect::from_min_size(modal_pos, Vec2::new(modal_w, modal_h));
        let content_rect = modal_rect.shrink(16.0_f32);

        egui::Area::new(egui::Id::new("settings_modal_card_fixed"))
            .order(egui::Order::Foreground)
            .fixed_pos(modal_pos)
            .show(ctx, |ui| {
                ui.set_clip_rect(modal_rect);
                ui.painter().rect(
                    modal_rect,
                    Rounding::same(14.0_f32),
                    BG_SURFACE,
                    Stroke::new(1.0_f32, BORDER_LIGHT),
                );

                ui.allocate_ui_at_rect(content_rect, |ui| {
                    let inner_w = content_rect.width().max(200.0_f32);
                    ui.set_clip_rect(modal_rect);

                    // Sticky top header outside the scroll area
                    ui.horizontal(|ui| {
                        let title_w = (inner_w - 36.0_f32).max(120.0_f32);
                        ui.allocate_ui_with_layout(
                            Vec2::new(title_w, 0.0_f32),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                                ui.set_width(title_w);
                                ui.label(
                                    egui::RichText::new("Settings")
                                        .size(19.0_f32)
                                        .strong()
                                        .color(TEXT_PRIMARY),
                                );
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(
                                            "Configure Oxide Studio providers, models, hardware, and policies.",
                                        )
                                        .size(12.5_f32)
                                        .color(TEXT_MUTED),
                                    )
                                    .wrap(),
                                );
                            },
                        );

                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                let (x_rect, x_resp) = ui.allocate_exact_size(
                                    Vec2::splat(28.0_f32),
                                    Sense::click(),
                                );
                                if x_resp.hovered() {
                                    ui.painter().rect_filled(
                                        x_rect,
                                        Rounding::same(6.0_f32),
                                        BG_CARD_HOVER,
                                    );
                                }
                                let inner_x = Rect::from_center_size(
                                    x_rect.center(),
                                    Vec2::splat(12.0_f32),
                                );
                                draw_icon_close(
                                    ui.painter(),
                                    inner_x,
                                    if x_resp.hovered() {
                                        TEXT_PRIMARY
                                    } else {
                                        TEXT_MUTED
                                    },
                                );
                                if x_resp.on_hover_text("Close Settings (Esc)").clicked() {
                                    *is_open = false;
                                }
                            },
                        );
                    });

                    ui.add_space(10.0_f32);
                    ui.separator();
                    ui.add_space(10.0_f32);

                    self.render_content(ui, state, tokio_handle);
                });
            });
    }
}

/// Renders the centered two-pane Settings modal.
pub fn render_settings_modal(
    ctx: &egui::Context,
    state_view: &mut SettingsViewState,
    app_state: Arc<AppState>,
    tokio_handle: &tokio::runtime::Handle,
    is_open: &mut bool,
) {
    state_view.render_modal(ctx, is_open, app_state, tokio_handle);
}
