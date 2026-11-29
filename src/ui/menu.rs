use crate::theme::{GREEN, RADIUS_CONTROL, RED, accent_color, lerp_color, pal};
use crate::types::NavIcon;
use crate::ui::icons::{Icon, paint};
use eframe::egui::{self, CornerRadius, Sense};

fn painter_icon(icon: NavIcon) -> Icon {
    match icon {
        NavIcon::Home => Icon::Home,
        NavIcon::Charts => Icon::Charts,
        NavIcon::Profile => Icon::Profile,
        NavIcon::Avatar => Icon::Avatar,
        NavIcon::Notifications => Icon::Notifications,
        NavIcon::Settings => Icon::Settings,
    }
}

pub fn nav_item(ui: &mut egui::Ui, icon: NavIcon, label: &str, selected: bool) -> bool {
    nav_item_badged(ui, icon, label, selected, 0, false)
}

/// The largest label size that draws `label` inside `width` points.
///
/// The rail used to switch a long label to a smaller fixed size and still clip it ("Notificat")
/// and "Profil", because the size was guessed from the character count rather than measured.
fn fitted_label_font(ui: &egui::Ui, label: &str, width: f32) -> egui::FontId {
    let mut size = 11.0f32;
    loop {
        let font = egui::FontId::proportional(size);
        let measured = ui
            .ctx()
            .fonts_mut(|f| f.layout_no_wrap(label.to_owned(), font.clone(), egui::Color32::WHITE))
            .size()
            .x;
        if measured <= width || size <= 8.5 {
            return font;
        }
        size -= 0.5;
    }
}

pub fn nav_item_badged(
    ui: &mut egui::Ui,
    icon: NavIcon,
    label: &str,
    selected: bool,
    unread: usize,
    silent: bool,
) -> bool {
    let p = pal(ui);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(84.0, 58.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let id = ui.scope_id().with(("nav_item", label));
    let hover_t = ui.ctx().animate_bool(id.with("hover"), resp.hovered());
    let sel_t = ui.ctx().animate_bool(id.with("sel"), selected);
    let bg_t = hover_t.max(sel_t);
    if bg_t > 0.01 {
        let base_fill = lerp_color(p.hover_bg, p.selected_bg, sel_t);
        ui.painter().rect_filled(
            rect.shrink(3.0),
            CornerRadius::same(RADIUS_CONTROL),
            base_fill.gamma_multiply(bg_t),
        );
    }
    if selected {
        let bar_y = ui.ctx().animate_value_with_time(
            egui::Id::NULL.with("nav_active_bar_y"),
            rect.center().y,
            ui.style().animation_time,
        );
        let bar = egui::Rect::from_min_max(
            egui::pos2(rect.left() + 2.0, bar_y - 11.0),
            egui::pos2(rect.left() + 5.0, bar_y + 11.0),
        );
        ui.painter().rect_filled(bar, CornerRadius::same(2), GREEN);
    }
    let color = lerp_color(p.muted, p.text, sel_t.max(hover_t * 0.75));
    let lift = hover_t * 1.5;
    let icon_center = rect.center() - egui::vec2(0.0, 8.0 + lift);
    let icon_rect = egui::Rect::from_center_size(icon_center, egui::vec2(20.0, 20.0));
    paint(ui.painter(), icon_rect, painter_icon(icon), color);
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(2.0),
            CornerRadius::same(RADIUS_CONTROL),
            egui::Stroke::new(1.5, accent_color(ui)),
            egui::StrokeKind::Inside,
        );
    }
    if silent {
        ui.painter().line_segment(
            [
                egui::pos2(icon_rect.left() + 2.0, icon_rect.bottom() - 2.0),
                egui::pos2(icon_rect.right() - 2.0, icon_rect.top() + 2.0),
            ],
            egui::Stroke::new(1.8, RED),
        );
    }
    if unread > 0 {
        let dot_pos = egui::pos2(icon_rect.right() + 2.0, icon_rect.top() + 1.0);
        let badge_c = if silent { p.muted } else { GREEN };
        ui.painter().circle_filled(dot_pos, 4.0, badge_c);
    }
    let font = fitted_label_font(ui, label, rect.width() - 6.0);
    ui.painter().text(
        rect.center() + egui::vec2(0.0, 15.0 - lift * 0.35),
        egui::Align2::CENTER_CENTER,
        label,
        font,
        color,
    );
    resp.clicked()
}
