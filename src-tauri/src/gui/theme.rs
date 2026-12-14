use eframe::egui::{self, Color32, Frame, Margin, Pos2, Rect, Rounding, Stroke, Ui, Vec2};

// Ultra-clean Obsidian Dark Theme Palette
pub const BG_DARK: Color32 = Color32::from_rgb(10, 11, 14); // #0A0B0E
pub const BG_PANEL: Color32 = Color32::from_rgb(15, 16, 21); // #0F1015
pub const BG_SURFACE: Color32 = Color32::from_rgb(20, 22, 29); // #14161D
pub const BG_CARD: Color32 = Color32::from_rgb(24, 27, 35); // #181B23
pub const BG_CARD_HOVER: Color32 = Color32::from_rgb(33, 37, 48); // #212530

pub const BORDER_COLOR: Color32 = Color32::from_rgb(34, 37, 48); // #222530
pub const BORDER_LIGHT: Color32 = Color32::from_rgb(48, 53, 68); // #303544

pub const ACCENT_BLUE: Color32 = Color32::from_rgb(59, 130, 246);
pub const ACCENT_CYAN: Color32 = Color32::from_rgb(14, 165, 233);
pub const ACCENT_GREEN: Color32 = Color32::from_rgb(34, 197, 94);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(245, 158, 11);
pub const ACCENT_RED: Color32 = Color32::from_rgb(239, 68, 68);
pub const ACCENT_PURPLE: Color32 = Color32::from_rgb(168, 85, 247);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(241, 245, 249);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(203, 213, 225);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(162, 172, 190);
pub const TEXT_DIM: Color32 = Color32::from_rgb(130, 140, 158);

/// Configures egui context visuals with the Oxide Studio obsidian dark theme.
pub fn configure_visuals(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();

    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.panel_fill = BG_PANEL;
    visuals.window_fill = BG_SURFACE;
    visuals.faint_bg_color = BG_DARK;
    visuals.extreme_bg_color = BG_DARK;

    visuals.window_rounding = Rounding::same(12.0_f32);
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_COLOR);
    visuals.menu_rounding = Rounding::same(8.0_f32);
    visuals.window_shadow = egui::epaint::Shadow {
        offset: Vec2::new(0.0, 12.0),
        blur: 28.0,
        spread: 0.0,
        color: Color32::from_black_alpha(140),
    };
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: Vec2::new(0.0, 6.0),
        blur: 16.0,
        spread: 0.0,
        color: Color32::from_black_alpha(120),
    };

    visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.weak_bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_COLOR);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_MUTED);
    visuals.widgets.noninteractive.rounding = Rounding::same(8.0_f32);

    visuals.widgets.inactive.bg_fill = BG_CARD;
    visuals.widgets.inactive.weak_bg_fill = BG_CARD;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_COLOR);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_SECONDARY);
    visuals.widgets.inactive.rounding = Rounding::same(8.0_f32);

    visuals.widgets.hovered.bg_fill = BG_CARD_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BG_CARD_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_LIGHT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.rounding = Rounding::same(8.0_f32);

    visuals.widgets.active.bg_fill = ACCENT_BLUE;
    visuals.widgets.active.weak_bg_fill = ACCENT_BLUE;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_BLUE);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.rounding = Rounding::same(8.0_f32);

    visuals.widgets.open.bg_fill = BG_CARD_HOVER;
    visuals.widgets.open.weak_bg_fill = BG_CARD_HOVER;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, ACCENT_BLUE);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.open.rounding = Rounding::same(8.0_f32);

    visuals.selection.bg_fill = Color32::from_rgba_premultiplied(59, 130, 246, 65);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT_BLUE);

    ctx.set_visuals(visuals);

    ctx.style_mut(|style| {
        style.text_styles.insert(
            egui::TextStyle::Small,
            egui::FontId::proportional(12.5),
        );
        style.text_styles.insert(
            egui::TextStyle::Body,
            egui::FontId::proportional(14.5),
        );
        style.text_styles.insert(
            egui::TextStyle::Button,
            egui::FontId::proportional(14.0),
        );
        style.text_styles.insert(
            egui::TextStyle::Monospace,
            egui::FontId::monospace(13.5),
        );
        style.text_styles.insert(
            egui::TextStyle::Heading,
            egui::FontId::proportional(20.0),
        );
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 6.0);
        style.spacing.window_margin = Margin::same(14.0);
        style.animation_time = 0.14;
    });
}

/// Standard surface card frame
pub fn card_frame() -> Frame {
    Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
        .rounding(Rounding::same(8.0_f32))
        .inner_margin(Margin::same(12.0_f32))
}

/// Selected or highlighted card frame
pub fn highlighted_card_frame() -> Frame {
    Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, ACCENT_BLUE))
        .rounding(Rounding::same(8.0_f32))
        .inner_margin(Margin::same(12.0_f32))
}

/// Dark nested panel frame
pub fn nested_panel_frame() -> Frame {
    Frame::none()
        .fill(BG_DARK)
        .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
        .rounding(Rounding::same(8.0_f32))
        .inner_margin(Margin::same(8.0_f32))
}

/// Top header bar frame
pub fn header_frame() -> Frame {
    Frame::none()
        .fill(BG_PANEL)
        .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
        .inner_margin(Margin::symmetric(12.0_f32, 8.0_f32))
}

/// Render a clean ASCII badge
pub fn ascii_badge(ui: &mut Ui, label: &str, color: Color32) {
    ui.scope(|ui| {
        let frame = Frame::none()
            .fill(Color32::from_rgba_premultiplied(color.r(), color.g(), color.b(), 30))
            .stroke(Stroke::new(1.0_f32, color))
            .rounding(Rounding::same(4.0_f32))
            .inner_margin(Margin::symmetric(6.0_f32, 2.0_f32));
        frame.show(ui, |ui| {
            ui.colored_label(color, label);
        });
    });
}

/// Render an ASCII status pill [ONLINE] / [STANDBY]
pub fn ascii_status_pill(ui: &mut Ui, is_online: bool, online_label: &str, offline_label: &str) {
    if is_online {
        ascii_badge(ui, &format!("[{}]", online_label), ACCENT_GREEN);
    } else {
        ascii_badge(ui, &format!("[{}]", offline_label), TEXT_MUTED);
    }
}

/// Smooth animated pill toggle switch
pub fn toggle_switch(ui: &mut Ui, on: &mut bool) -> egui::Response {
    let desired_size = Vec2::new(36.0, 20.0);
    let (rect, mut response) = ui.allocate_exact_size(desired_size, egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *on, "")
    });

    if ui.is_rect_visible(rect) {
        let how_on = ui.ctx().animate_bool(response.id, *on);
        let rounding = rect.height() * 0.5;

        let track_fill = Color32::from_rgb(
            egui::lerp(33.0..=59.0, how_on) as u8,
            egui::lerp(37.0..=130.0, how_on) as u8,
            egui::lerp(48.0..=246.0, how_on) as u8,
        );
        let border_col = if response.hovered() {
            if *on { ACCENT_BLUE } else { BORDER_LIGHT }
        } else if *on {
            ACCENT_BLUE
        } else {
            BORDER_COLOR
        };

        ui.painter()
            .rect(rect, rounding, track_fill, Stroke::new(1.0_f32, border_col));

        let radius = (rect.height() - 6.0) * 0.5;
        let circle_x = egui::lerp((rect.left() + 3.0 + radius)..=(rect.right() - 3.0 - radius), how_on);
        let center = Pos2::new(circle_x, rect.center().y);
        let knob_color = if *on { Color32::WHITE } else { TEXT_SECONDARY };
        ui.painter().circle_filled(center, radius, knob_color);
    }

    response
}

/// Sleek geometric Oxide 'O' / arch mark
pub fn draw_oxide_logo(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let r = size * 0.42;
    let stroke = Stroke::new((size * 0.13).max(1.5), color);
    painter.circle_stroke(center, r, stroke);

    // Inner precision arch / crossbar accent
    let inner_r = r * 0.46;
    painter.circle_filled(center, inner_r * 0.45, color);
    let top = Pos2::new(center.x, center.y - r * 0.92);
    let bot = Pos2::new(center.x, center.y - r * 0.42);
    painter.line_segment([top, bot], Stroke::new((size * 0.1).max(1.2), BG_PANEL));
}

/// Crisp vector gear icon
pub fn draw_icon_gear(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height());
    let stroke_w = (s * 0.11).max(1.2);
    let outer_r = s * 0.36;
    let inner_r = s * 0.16;

    painter.circle_stroke(c, outer_r * 0.78, Stroke::new(stroke_w, color));
    painter.circle_stroke(c, inner_r, Stroke::new(stroke_w, color));

    for i in 0..8 {
        let angle = (i as f32) * std::f32::consts::FRAC_PI_4;
        let dir = Vec2::new(angle.cos(), angle.sin());
        let p1 = c + dir * (outer_r * 0.72);
        let p2 = c + dir * (outer_r * 1.05);
        painter.line_segment([p1, p2], Stroke::new(stroke_w, color));
    }
}

/// Crisp vector folder icon
pub fn draw_icon_folder(painter: &egui::Painter, rect: Rect, color: Color32) {
    let s = rect.width().min(rect.height());
    let stroke = Stroke::new((s * 0.1).max(1.2), color);
    let r = Rect::from_center_size(rect.center(), Vec2::splat(s * 0.8));

    let pts = vec![
        Pos2::new(r.left(), r.bottom() - s * 0.05),
        Pos2::new(r.left(), r.top() + s * 0.08),
        Pos2::new(r.left() + r.width() * 0.36, r.top() + s * 0.08),
        Pos2::new(r.left() + r.width() * 0.48, r.top() + s * 0.22),
        Pos2::new(r.right(), r.top() + s * 0.22),
        Pos2::new(r.right(), r.bottom() - s * 0.05),
    ];
    painter.add(egui::Shape::closed_line(pts, stroke));
}

/// Crisp vector plus icon
pub fn draw_icon_plus(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.34;
    let stroke = Stroke::new((rect.width() * 0.11).max(1.4), color);
    painter.line_segment([Pos2::new(c.x - s, c.y), Pos2::new(c.x + s, c.y)], stroke);
    painter.line_segment([Pos2::new(c.x, c.y - s), Pos2::new(c.x, c.y + s)], stroke);
}

/// Crisp vector send (paper-plane / arrow) icon
pub fn draw_icon_send(painter: &egui::Painter, rect: Rect, color: Color32) {
    let s = rect.width().min(rect.height());
    let r = Rect::from_center_size(rect.center(), Vec2::splat(s * 0.72));
    let stroke = Stroke::new((s * 0.11).max(1.3), color);

    let tip = Pos2::new(r.right(), r.center().y);
    let top_left = Pos2::new(r.left(), r.top());
    let bot_left = Pos2::new(r.left(), r.bottom());
    let mid_left = Pos2::new(r.left() + r.width() * 0.28, r.center().y);

    painter.add(egui::Shape::closed_line(
        vec![tip, top_left, mid_left, bot_left],
        stroke,
    ));
    painter.line_segment([mid_left, tip], stroke);
}

/// Crisp vector stop (rounded square) icon
pub fn draw_icon_stop(painter: &egui::Painter, rect: Rect, color: Color32) {
    let s = rect.width().min(rect.height()) * 0.56;
    let r = Rect::from_center_size(rect.center(), Vec2::splat(s));
    painter.rect_filled(r, Rounding::same(2.0), color);
}

/// Crisp vector sidebar toggle icon
pub fn draw_icon_sidebar(painter: &egui::Painter, rect: Rect, color: Color32) {
    let s = rect.width().min(rect.height());
    let r = Rect::from_center_size(rect.center(), Vec2::new(s * 0.78, s * 0.66));
    let stroke = Stroke::new((s * 0.095).max(1.2), color);
    painter.rect_stroke(r, Rounding::same(2.0), stroke);
    let split_x = r.left() + r.width() * 0.34;
    painter.line_segment(
        [Pos2::new(split_x, r.top()), Pos2::new(split_x, r.bottom())],
        stroke,
    );
}

/// Crisp vector terminal prompt icon (`>_`)
pub fn draw_icon_terminal(painter: &egui::Painter, rect: Rect, color: Color32) {
    let s = rect.width().min(rect.height());
    let r = Rect::from_center_size(rect.center(), Vec2::new(s * 0.76, s * 0.64));
    let stroke = Stroke::new((s * 0.1).max(1.2), color);
    painter.rect_stroke(r, Rounding::same(2.0), stroke);

    let cx = r.left() + r.width() * 0.26;
    let cy = r.center().y;
    let d = s * 0.11;
    painter.line_segment(
        [Pos2::new(cx, cy - d), Pos2::new(cx + d, cy)],
        stroke,
    );
    painter.line_segment(
        [Pos2::new(cx + d, cy), Pos2::new(cx, cy + d)],
        stroke,
    );
    painter.line_segment(
        [
            Pos2::new(r.left() + r.width() * 0.5, cy + d),
            Pos2::new(r.left() + r.width() * 0.74, cy + d),
        ],
        stroke,
    );
}

/// Crisp vector sparkles / AI star icon
pub fn draw_icon_sparkles(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.4;
    let stroke = Stroke::new((rect.width() * 0.095).max(1.2), color);

    // 4-point diamond star
    let pts = vec![
        Pos2::new(c.x, c.y - s),
        Pos2::new(c.x + s * 0.28, c.y - s * 0.28),
        Pos2::new(c.x + s, c.y),
        Pos2::new(c.x + s * 0.28, c.y + s * 0.28),
        Pos2::new(c.x, c.y + s),
        Pos2::new(c.x - s * 0.28, c.y + s * 0.28),
        Pos2::new(c.x - s, c.y),
        Pos2::new(c.x - s * 0.28, c.y - s * 0.28),
    ];
    painter.add(egui::Shape::closed_line(pts, stroke));
}

/// Crisp Lucide-style rounded speech bubble icon
pub fn draw_icon_message(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
    let s = rect.width().min(rect.height());
    let r = Rect::from_center_size(rect.center(), Vec2::splat(s * 0.78));
    let stroke = Stroke::new(1.5_f32, color);

    let pts = vec![
        Pos2::new(r.left(), r.bottom()),
        Pos2::new(r.left(), r.top() + s * 0.12),
        Pos2::new(r.left() + s * 0.12, r.top()),
        Pos2::new(r.right() - s * 0.12, r.top()),
        Pos2::new(r.right(), r.top() + s * 0.12),
        Pos2::new(r.right(), r.bottom() - s * 0.28),
        Pos2::new(r.right() - s * 0.12, r.bottom() - s * 0.16),
        Pos2::new(r.left() + s * 0.22, r.bottom() - s * 0.16),
    ];
    painter.add(egui::Shape::closed_line(pts, stroke));
}

/// Crisp Lucide-style magnifying glass search icon
pub fn draw_icon_search(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
    let s = rect.width().min(rect.height());
    let stroke = Stroke::new(1.5_f32, color);
    let r = s * 0.28;
    let center = Pos2::new(rect.center().x - s * 0.10, rect.center().y - s * 0.10);
    painter.circle_stroke(center, r, stroke);
    let offset = r * std::f32::consts::FRAC_1_SQRT_2;
    let p1 = Pos2::new(center.x + offset, center.y + offset);
    let p2 = Pos2::new(rect.center().x + s * 0.36, rect.center().y + s * 0.36);
    painter.line_segment([p1, p2], stroke);
}

/// Crisp Lucide-style wrench icon for build and test actions
pub fn draw_icon_wrench(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.38;
    let stroke = Stroke::new(1.5_f32, color);

    // Diagonal shaft from bottom-left to jaw base
    painter.line_segment(
        [
            Pos2::new(c.x - s * 0.82, c.y + s * 0.82),
            Pos2::new(c.x + s * 0.12, c.y - s * 0.12),
        ],
        stroke,
    );
    // Open C-shaped jaw at top-right
    let jaw = vec![
        Pos2::new(c.x + s * 0.45, c.y - s * 0.85),
        Pos2::new(c.x + s * 0.05, c.y - s * 0.55),
        Pos2::new(c.x + s * 0.12, c.y - s * 0.12),
        Pos2::new(c.x + s * 0.55, c.y - s * 0.05),
        Pos2::new(c.x + s * 0.85, c.y - s * 0.45),
    ];
    painter.add(egui::Shape::line(jaw, stroke));
    let notch = vec![
        Pos2::new(c.x + s * 0.45, c.y - s * 0.85),
        Pos2::new(c.x + s * 0.38, c.y - s * 0.42),
        Pos2::new(c.x + s * 0.85, c.y - s * 0.45),
    ];
    painter.add(egui::Shape::line(notch, stroke));
}

/// Crisp Lucide-style compass icon for planning actions
pub fn draw_icon_compass(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height());
    let stroke = Stroke::new(1.5_f32, color);
    painter.circle_stroke(c, s * 0.38, stroke);
    let d = s * 0.22;
    let needle = vec![
        Pos2::new(c.x + d, c.y - d),
        Pos2::new(c.x + d * 0.3, c.y + d * 0.3),
        Pos2::new(c.x - d, c.y + d),
        Pos2::new(c.x - d * 0.3, c.y - d * 0.3),
    ];
    painter.add(egui::Shape::closed_line(needle, stroke));
}

/// Crisp Lucide-style close (X) icon
pub fn draw_icon_close(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.28;
    let stroke = Stroke::new(1.5_f32, color);
    painter.line_segment(
        [Pos2::new(c.x - s, c.y - s), Pos2::new(c.x + s, c.y + s)],
        stroke,
    );
    painter.line_segment(
        [Pos2::new(c.x + s, c.y - s), Pos2::new(c.x - s, c.y + s)],
        stroke,
    );
}

/// Crisp Lucide-style document outline icon
pub fn draw_icon_file(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
    let s = rect.width().min(rect.height());
    let r = Rect::from_center_size(rect.center(), Vec2::new(s * 0.64, s * 0.80));
    let stroke = Stroke::new(1.5_f32, color);
    let fold = r.width() * 0.34;
    let pts = vec![
        r.left_top(),
        Pos2::new(r.right() - fold, r.top()),
        Pos2::new(r.right(), r.top() + fold),
        r.right_bottom(),
        r.left_bottom(),
    ];
    painter.add(egui::Shape::closed_line(pts, stroke));
    painter.line_segment(
        [
            Pos2::new(r.right() - fold, r.top()),
            Pos2::new(r.right() - fold, r.top() + fold),
        ],
        stroke,
    );
    painter.line_segment(
        [
            Pos2::new(r.right() - fold, r.top() + fold),
            Pos2::new(r.right(), r.top() + fold),
        ],
        stroke,
    );
}

/// Crisp Lucide-style chevron icon (right or down)
pub fn draw_icon_chevron(
    painter: &egui::Painter,
    rect: egui::Rect,
    color: Color32,
    expanded: bool,
) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.24;
    let stroke = Stroke::new(1.5_f32, color);
    if expanded {
        painter.add(egui::Shape::line(
            vec![
                Pos2::new(c.x - s, c.y - s * 0.5),
                Pos2::new(c.x, c.y + s * 0.5),
                Pos2::new(c.x + s, c.y - s * 0.5),
            ],
            stroke,
        ));
    } else {
        painter.add(egui::Shape::line(
            vec![
                Pos2::new(c.x - s * 0.5, c.y - s),
                Pos2::new(c.x + s * 0.5, c.y),
                Pos2::new(c.x - s * 0.5, c.y + s),
            ],
            stroke,
        ));
    }
}

/// Minimalist square icon button with subtle hover surface
pub fn icon_button(
    ui: &mut Ui,
    size: f32,
    draw_fn: impl FnOnce(&egui::Painter, Rect, Color32),
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let active = response.is_pointer_button_down_on();
        let bg = if active {
            BG_CARD_HOVER
        } else if hovered {
            BG_CARD
        } else {
            Color32::TRANSPARENT
        };
        let border = if hovered {
            Stroke::new(1.0_f32, BORDER_COLOR)
        } else {
            Stroke::NONE
        };
        ui.painter().rect(rect, Rounding::same(6.0), bg, border);
        let icon_color = if hovered || active {
            TEXT_PRIMARY
        } else {
            TEXT_MUTED
        };
        let icon_rect = rect.shrink(size * 0.22);
        draw_fn(ui.painter(), icon_rect, icon_color);
    }
    response
}

/// Smooth cubic ease-out curve for t in 0.0..=1.0
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0_f32, 1.0_f32);
    1.0_f32 - (1.0_f32 - t).powi(3)
}

/// Smooth RGBA linear interpolation between two Color32 values
pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0_f32, 1.0_f32);
    let r = egui::lerp((a.r() as f32)..=(b.r() as f32), t).round() as u8;
    let g = egui::lerp((a.g() as f32)..=(b.g() as f32), t).round() as u8;
    let bl = egui::lerp((a.b() as f32)..=(b.b() as f32), t).round() as u8;
    let al = egui::lerp((a.a() as f32)..=(b.a() as f32), t).round() as u8;
    Color32::from_rgba_premultiplied(r, g, bl, al)
}

/// Sleek orbiting and pulsing geometric Oxide thinking indicator
pub fn draw_thinking_orbit(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    time_sec: f64,
    color: Color32,
) {
    let ring_color = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 65);
    painter.circle_stroke(center, radius, Stroke::new(1.3_f32, ring_color));

    let base_angle = (time_sec * 3.2_f64) as f32;
    let dot_r = (radius * 0.18_f32).max(1.8_f32);
    let trail_stroke = Stroke::new((radius * 0.16_f32).max(1.4_f32), color);

    for i in 0..2 {
        let head_angle = base_angle + (i as f32) * std::f32::consts::PI;
        let steps = 5usize;
        let mut arc_pts = Vec::with_capacity(steps + 1);
        for s in 0..=steps {
            let frac = s as f32 / steps as f32;
            let a = head_angle - (1.0_f32 - frac) * 0.65_f32;
            arc_pts.push(center + Vec2::new(a.cos(), a.sin()) * radius);
        }
        painter.add(egui::Shape::line(arc_pts, trail_stroke));
        let head_pos = center + Vec2::new(head_angle.cos(), head_angle.sin()) * radius;
        painter.circle_filled(head_pos, dot_r, color);
    }

    let pulse = 0.5_f32 + 0.5_f32 * ((time_sec * 4.0_f64).sin() as f32);
    let core_r = radius * (0.22_f32 + 0.10_f32 * pulse);
    painter.circle_filled(center, core_r, color);
}

/// Soft concentric breathing radial glow for ambient emblem backdrop
pub fn draw_radial_glow(
    painter: &egui::Painter,
    center: Pos2,
    max_radius: f32,
    time_sec: f64,
    color: Color32,
) {
    let pulse = 0.88_f32 + 0.12_f32 * ((time_sec * 1.8_f64).sin() as f32);
    let rings: [(f32, u8); 5] = [
        (1.00_f32, 8),
        (0.78_f32, 12),
        (0.58_f32, 18),
        (0.40_f32, 24),
        (0.25_f32, 32),
    ];
    for (r_fac, alpha) in rings {
        let r = max_radius * r_fac * pulse;
        let c = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha);
        painter.circle_filled(center, r, c);
    }
}

/// Smoothly rotated chevron icon from 0.0 (right) to FRAC_PI_2 (down) based on open_t
pub fn draw_icon_chevron_rotated(
    painter: &egui::Painter,
    rect: Rect,
    color: Color32,
    open_t: f32,
) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.24_f32;
    let theta = open_t.clamp(0.0_f32, 1.0_f32) * std::f32::consts::FRAC_PI_2;
    let (sin_t, cos_t) = theta.sin_cos();

    let rotate_pt = |dx: f32, dy: f32| -> Pos2 {
        Pos2::new(c.x + dx * cos_t - dy * sin_t, c.y + dx * sin_t + dy * cos_t)
    };

    let pts = vec![
        rotate_pt(-s * 0.5_f32, -s),
        rotate_pt(s * 0.5_f32, 0.0_f32),
        rotate_pt(-s * 0.5_f32, s),
    ];
    painter.add(egui::Shape::line(pts, Stroke::new(1.5_f32, color)));
}

/// Sleek rounded pill progress bar for top-bar RAM/VRAM indicator
pub fn draw_mini_usage_bar(
    ui: &mut Ui,
    ratio: f32,
    width: f32,
    height: f32,
    fill_color: Color32,
) {
    let ratio = ratio.clamp(0.0_f32, 1.0_f32);
    let (rect, _response) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let rounding = Rounding::same(height * 0.5_f32);
        ui.painter()
            .rect(rect, rounding, BG_CARD, Stroke::new(1.0_f32, BORDER_COLOR));
        if ratio > 0.0_f32 {
            let fill_w = (rect.width() * ratio).min(rect.width());
            if fill_w > 0.5_f32 {
                let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
                ui.painter().rect_filled(fill_rect, rounding, fill_color);
            }
        }
    }
}
