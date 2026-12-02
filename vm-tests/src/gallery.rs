//! The design gallery rendered by `tests/shots.rs`.
//!
//! These fixtures mirror the shipping layout at the level the Linux VM can run: the same
//! palette, type scale, spacing, radii and painter icons, in the same chrome. They are kept
//! deliberately close to the pages in `src/ui/page_*.rs`; a layout change should be reflected
//! here so the PNG report remains useful instead of historical.

use crate::icons::{Icon, paint as paint_icon};
use crate::screens::{light, BLUE, GREEN, ON_ACCENT, ORANGE, RED};
use crate::shots::Probe;
use crate::theme::{Palette, RADIUS_BADGE, RADIUS_CARD, SPACE_2, SPACE_4};
use egui::{self, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};

const SIDEBAR_W: f32 = 92.0;

fn p() -> Palette {
    Palette::of(!light())
}

fn bg() -> Color32 {
    p().bg
}
fn chrome() -> Color32 {
    p().chrome_bg
}
fn card() -> Color32 {
    p().card_bg
}
fn elevated() -> Color32 {
    p().surface_bg
}
fn selected() -> Color32 {
    p().selected_bg
}
fn text() -> Color32 {
    p().text
}
fn muted() -> Color32 {
    p().muted
}
fn border() -> Color32 {
    p().border
}
fn accent() -> Color32 {
    GREEN
}
fn accent_text() -> Color32 {
    crate::theme::ink(GREEN, !light())
}
fn on_accent() -> Color32 {
    ON_ACCENT
}
fn font(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Proportional)
}
fn bold(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("Bold".into()))
}
fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

fn title(ui: &mut egui::Ui, probe: &mut Probe, id: &str, label: &str) {
    probe.label(ui, id, label, bold(20.0), text(), bg());
}

fn section_label(ui: &mut egui::Ui, probe: &mut Probe, id: &str, label: &str) {
    probe.label(ui, id, label, bold(16.0), text(), bg());
}

fn helper(ui: &mut egui::Ui, probe: &mut Probe, id: &str, label: &str, on: Color32) {
    ui.add(
        egui::Label::new(RichText::new(label).font(font(12.0)).color(muted()))
            .wrap()
            .selectable(false),
    );
    probe.contrast(id, muted(), on);
}

fn pill_button(
    ui: &mut egui::Ui,
    probe: &mut Probe,
    id: impl Into<String>,
    label: &str,
    primary: bool,
) -> egui::Response {
    let fill = if primary { accent() } else { elevated() };
    let fg = if primary { on_accent() } else { text() };
    probe.button(ui, id, label, Vec2::new(92.0, 28.0), fill, fg)
}

fn topbar(ui: &mut egui::Ui, probe: &mut Probe) {
    let frame = egui::Frame::new()
        .fill(chrome())
        .inner_margin(egui::Margin::symmetric(18, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                egui::Frame::new()
                    .fill(elevated())
                    .stroke(Stroke::new(1.0, border()))
                    .corner_radius(18)
                    .inner_margin(egui::Margin::symmetric(12, 5))
                    .show(ui, |ui| {
                        ui.set_width(330.0);
                        ui.horizontal_centered(|ui| {
                            ui.spacing_mut().item_spacing.x = 7.0;
                            let (ir, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                            paint_icon(ui.painter(), ir, Icon::Search, muted());
                            probe.label(
                                ui,
                                "topbar.search",
                                "Search games, friends, settings...",
                                font(11.5),
                                muted(),
                                elevated(),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    // The shipping top bar wraps the shortcut in a padded
                                    // keycap; match it so the capture checks the real size.
                                    let keycap = egui::Frame::new()
                                        .fill(card())
                                        .stroke(Stroke::new(1.0, border()))
                                        .corner_radius(6)
                                        .inner_margin(egui::Margin::symmetric(6, 2))
                                        .show(ui, |ui| {
                                            probe.label(
                                                ui,
                                                "topbar.shortcut",
                                                if cfg!(target_os = "macos") {
                                                    "\u{2318}K"
                                                } else {
                                                    "Ctrl K"
                                                },
                                                bold(11.0),
                                                muted(),
                                                card(),
                                            );
                                        });
                                    probe.widget(
                                        "topbar.shortcut.keycap",
                                        keycap.response.rect,
                                        false,
                                    );
                                },
                            );
                        });
                    });
                pill_button(ui, probe, "topbar.url", "+ Game URL", false);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let (avatar_rect, _) =
                        ui.allocate_exact_size(Vec2::new(28.0, 28.0), Sense::hover());
                    ui.painter().circle_filled(avatar_rect.center(), 14.0, selected());
                    ui.painter().text(
                        avatar_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "V",
                        bold(12.0),
                        text(),
                    );
                    let account = probe.label(
                        ui,
                        "topbar.account",
                        "Vexa",
                        font(13.0),
                        text(),
                        chrome(),
                    );
                    chevron_after(ui, account.rect, muted());
                    egui::Frame::new()
                        .fill(elevated())
                        .stroke(Stroke::new(1.0, border()))
                        .corner_radius(255)
                        .inner_margin(egui::Margin::symmetric(9, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                let (dr, _) =
                                    ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                                ui.painter().circle_filled(dr.center(), 6.5, ORANGE);
                                probe.label(
                                    ui,
                                    "topbar.robux",
                                    "12,480",
                                    mono(12.0),
                                    text(),
                                    elevated(),
                                );
                            });
                        });
                });
            });
        });
    let rect = frame.response.rect;
    probe.widget("topbar", rect, false);
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        Stroke::new(1.0, border()),
    );
}

fn rail(ui: &mut egui::Ui, probe: &mut Probe, active: &str, height: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(SIDEBAR_W, height), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, chrome());
    ui.painter().line_segment(
        [rect.right_top(), rect.right_bottom()],
        Stroke::new(1.0, border()),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(10.0, 14.0)))
            .layout(egui::Layout::top_down(egui::Align::Center)),
    );
    probe.label(
        &mut child,
        "rail.logo",
        "CREBLOX",
        bold(11.5),
        accent_text(),
        chrome(),
    );
    child.add_space(14.0);
    let items = [
        ("Home", Icon::Home),
        ("Charts", Icon::Charts),
        ("Profile", Icon::Profile),
        ("Avatar", Icon::Avatar),
        ("Notifications", Icon::Notifications),
        ("Settings", Icon::Settings),
    ];
    for (label, icon) in items {
        let (item, resp) = child.allocate_exact_size(Vec2::new(72.0, 54.0), Sense::click());
        let selected_route = label == active;
        if selected_route {
            child
                .painter()
                .rect_filled(item.shrink(2.0), CornerRadius::same(8), selected());
            child.painter().rect_filled(
                Rect::from_min_max(
                    Pos2::new(item.left() + 2.0, item.center().y - 11.0),
                    Pos2::new(item.left() + 5.0, item.center().y + 11.0),
                ),
                CornerRadius::same(2),
                accent(),
            );
        }
        let color = if selected_route { text() } else { muted() };
        let icon_center = item.center() - Vec2::new(0.0, 8.0);
        paint_icon(
            child.painter(),
            Rect::from_center_size(icon_center, Vec2::splat(19.0)),
            icon,
            color,
        );
        child.painter().text(
            item.center() + Vec2::new(0.0, 14.0),
            egui::Align2::CENTER_CENTER,
            label,
            font(10.5),
            color,
        );
        if label == "Notifications" {
            child.painter().circle_filled(
                Pos2::new(icon_center.x + 12.0, icon_center.y - 8.0),
                3.5,
                accent(),
            );
        }
        probe.widget(format!("rail.{label}"), item, true);
        child.add_space(3.0);
        let _ = resp;
    }
    child.add_space(12.0);
}

fn shell(
    ui: &mut egui::Ui,
    probe: &mut Probe,
    active: &'static str,
    content: impl FnOnce(&mut egui::Ui, &mut Probe),
) {
    let size = ui.available_size();
    egui::Frame::new()
        .fill(bg())
        .inner_margin(egui::Margin::ZERO)
        .show(ui, |ui| {
            ui.set_min_size(size);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                rail(ui, probe, active, size.y);
                // The content column gets an explicit width. Asking a nested vertical
                // for `available_width` is what let the Settings card run off the right
                // edge at 900 px while the other pages looked fine.
                let content_w = (size.x - SIDEBAR_W).max(1.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(content_w, size.y),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(content_w);
                        ui.set_max_width(content_w);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        topbar(ui, probe);
                        egui::Frame::new()
                            .fill(bg())
                            .inner_margin(egui::Margin::symmetric(22, 14))
                            .show(ui, |ui| {
                                ui.set_width(content_w - 44.0);
                                ui.set_min_height(ui.available_height());
                                content(ui, probe);
                            });
                    },
                );
            });
        });
}

fn game_card_fixture(
    ui: &mut egui::Ui,
    probe: &mut Probe,
    id: &str,
    title: &str,
    creator: &str,
    rating: &str,
    players: &str,
    width: f32,
    seed: usize,
) {
    let thumb_h = (width * 9.0 / 16.0).floor();
    let height = thumb_h + 56.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(RADIUS_CARD),
        card(),
        Stroke::new(1.0, border()),
        egui::StrokeKind::Inside,
    );
    let thumb = Rect::from_min_size(
        rect.min + Vec2::splat(7.0),
        Vec2::new(rect.width() - 14.0, thumb_h - 7.0),
    );
    let colors = if light() {
        [
            Color32::from_rgb(205, 228, 218),
            Color32::from_rgb(236, 213, 210),
            Color32::from_rgb(207, 220, 241),
            Color32::from_rgb(237, 226, 205),
            Color32::from_rgb(220, 213, 235),
        ]
    } else {
        [
            Color32::from_rgb(31, 68, 58),
            Color32::from_rgb(70, 39, 39),
            Color32::from_rgb(37, 51, 82),
            Color32::from_rgb(75, 56, 31),
            Color32::from_rgb(48, 40, 69),
        ]
    };
    let base = colors[seed % colors.len()];
    painter.rect_filled(thumb, CornerRadius::same(8), base);
    let glow = if light() {
        Color32::from_white_alpha(105)
    } else {
        Color32::from_white_alpha(22)
    };
    painter.circle_filled(
        Pos2::new(thumb.right() - 22.0, thumb.top() + 14.0),
        thumb.height() * 0.44,
        glow,
    );
    painter.circle_filled(
        Pos2::new(thumb.left() + 18.0, thumb.bottom() + 24.0),
        thumb.height() * 0.52,
        Color32::from_white_alpha(if light() { 52 } else { 14 }),
    );
    painter.text(
        thumb.center(),
        egui::Align2::CENTER_CENTER,
        title.chars().next().unwrap_or('?').to_string(),
        bold((thumb_h * 0.34).clamp(28.0, 58.0)),
        if light() {
            Color32::from_black_alpha(55)
        } else {
            Color32::from_white_alpha(92)
        },
    );
    let text_x = rect.left() + 10.0;
    painter.text(
        Pos2::new(text_x, thumb.bottom() + 12.0),
        egui::Align2::LEFT_CENTER,
        title,
        bold(14.0),
        text(),
    );
    painter.text(
        Pos2::new(text_x, thumb.bottom() + 28.0),
        egui::Align2::LEFT_CENTER,
        creator,
        font(11.0),
        muted(),
    );
    let stat_y = thumb.bottom() + 43.0;
    paint_icon(
        painter,
        Rect::from_center_size(Pos2::new(text_x + 6.0, stat_y), Vec2::splat(11.0)),
        Icon::ThumbsUp,
        muted(),
    );
    painter.text(
        Pos2::new(text_x + 15.0, stat_y),
        egui::Align2::LEFT_CENTER,
        rating,
        mono(10.5),
        text(),
    );
    paint_icon(
        painter,
        Rect::from_center_size(Pos2::new(text_x + 56.0, stat_y), Vec2::splat(11.0)),
        Icon::Users,
        muted(),
    );
    painter.text(
        Pos2::new(text_x + 65.0, stat_y),
        egui::Align2::LEFT_CENTER,
        players,
        mono(10.5),
        text(),
    );
    probe.contrast(format!("{id}.title"), text(), card());
    probe.contrast(format!("{id}.creator"), muted(), card());
    probe.widget(id, rect, false);

    // Never let a long fixture title bleed into its neighbour. The real cards use the same
    // one-line truncation; the gallery titles are short enough to fit.
}

fn stat(ui: &mut egui::Ui, probe: &mut Probe, id: &str, value: &str, label: &str) {
    ui.vertical(|ui| {
        probe.label(ui, id, value, mono(15.0), text(), card());
        probe.label(ui, format!("{id}.label"), label, font(10.5), muted(), card());
    });
}

fn circle_avatar(
    ui: &mut egui::Ui,
    center: Pos2,
    radius: f32,
    initial: &str,
    ring: bool,
) -> Rect {
    let rect = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
    ui.painter().circle_filled(center, radius, elevated());
    if ring {
        ui.painter()
            .circle_stroke(center, radius + 2.0, Stroke::new(1.5, accent()));
    }
    ui.painter().text(
        center,
        egui::Align2::CENTER_CENTER,
        initial,
        bold(radius * 0.42),
        text(),
    );
    rect
}

// ---------------------------------------------------------------------------
// Home
// ---------------------------------------------------------------------------

pub fn home(ui: &mut egui::Ui, probe: &mut Probe) {
    shell(ui, probe, "Home", |ui, probe| {
        title(ui, probe, "home.title", "Home");
        ui.add_space(10.0);
        party_bar(ui, probe);
        ui.add_space(SPACE_4);
        friends_strip(ui, probe);
        ui.add_space(SPACE_4);
        section_row(ui, probe, "home.continue.title", "Continue", "View all");
        ui.add_space(SPACE_2);
        game_row(ui, probe, "home.continue", 5, 0);
        ui.add_space(SPACE_4);
        section_row(
            ui,
            probe,
            "home.trending.title",
            "Top Trending",
            "See charts",
        );
        ui.add_space(SPACE_2);
        game_row(ui, probe, "home.trending", 5, 5);
    });
}

fn section_row(ui: &mut egui::Ui, probe: &mut Probe, id: &str, heading: &str, link: &str) {
    // One horizontal row: a `right_to_left` child directly in the page would claim the
    // rest of the page's height, leaving the cards below a blank screen.
    ui.horizontal(|ui| {
        section_label(ui, probe, id, heading);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            probe.label(
                ui,
                format!("{id}.link"),
                link,
                font(11.5),
                accent_text(),
                bg(),
            );
        });
    });
}

fn party_bar(ui: &mut egui::Ui, probe: &mut Probe) {
    let frame = egui::Frame::new()
        .fill(card())
        .stroke(Stroke::new(1.0, border()))
        .corner_radius(12)
        .inner_margin(egui::Margin::symmetric(14, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 11.0;
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                paint_icon(ui.painter(), ir, Icon::Party, accent_text());
                probe.label(ui, "home.party.title", "Party", bold(13.0), text(), card());
                probe.label(
                    ui,
                    "home.party.code",
                    "CRB-4K7Q",
                    mono(11.0),
                    accent_text(),
                    card(),
                );
                for (i, initial) in ["M", "R", "S"].iter().enumerate() {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                    circle_avatar(ui, r.center(), 11.0, initial, false);
                    let _ = i;
                }
                probe.label(
                    ui,
                    "home.party.count",
                    "3/4",
                    mono(11.0),
                    muted(),
                    card(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    pill_button(ui, probe, "home.party.ready", "Ready", true);
                    pill_button(ui, probe, "home.party.invite", "Invite", false);
                    pill_button(ui, probe, "home.party.leave", "Leave", false);
                });
            });
        });
    probe.widget("home.party", frame.response.rect, false);
}

fn friends_strip(ui: &mut egui::Ui, probe: &mut Probe) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        section_label(ui, probe, "home.friends.title", "Friends");
        probe.label(
            ui,
            "home.friends.count",
            "5",
            mono(11.0),
            muted(),
            bg(),
        );
    });
    ui.add_space(SPACE_2);
    let names = [("Mika", "Blox Fruits"), ("Rin", "Tower of Hell"), ("Sol", "Adopt Me!"), ("Kai", "BedWars")];
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        let (add, _) = ui.allocate_exact_size(Vec2::new(108.0, 132.0), Sense::hover());
        let center = Pos2::new(add.center().x, add.top() + 44.0);
        ui.painter().circle_filled(center, 42.0, elevated());
        ui.painter()
            .circle_stroke(center, 42.0, Stroke::new(1.0, border()));
        paint_icon(
            ui.painter(),
            Rect::from_center_size(center, Vec2::splat(22.0)),
            Icon::Plus,
            muted(),
        );
        ui.painter().text(
            Pos2::new(add.center().x, add.bottom() - 18.0),
            egui::Align2::CENTER_CENTER,
            "Add Friend",
            font(11.5),
            text(),
        );
        probe.widget("home.friends.add", add, false);
        for (i, (name, game)) in names.iter().enumerate() {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(108.0, 132.0), Sense::hover());
            let c = Pos2::new(rect.center().x, rect.top() + 44.0);
            let av = circle_avatar(ui, c, 40.0, &name[..1], false);
            ui.painter()
                .circle_filled(Pos2::new(c.x + 30.0, c.y + 30.0), 6.5, accent());
            ui.painter().circle_stroke(
                Pos2::new(c.x + 30.0, c.y + 30.0),
                6.5,
                Stroke::new(2.0, bg()),
            );
            ui.painter().text(
                Pos2::new(rect.center().x, av.bottom() + 17.0),
                egui::Align2::CENTER_CENTER,
                *name,
                bold(12.0),
                text(),
            );
            ui.painter().text(
                Pos2::new(rect.center().x, av.bottom() + 32.0),
                egui::Align2::CENTER_CENTER,
                *game,
                font(10.5),
                muted(),
            );
            probe.contrast(format!("home.friend.{i}.name"), text(), bg());
            probe.widget(format!("home.friend.{i}"), rect, true);
        }
    });
}

fn game_row(ui: &mut egui::Ui, probe: &mut Probe, id: &str, count: usize, seed: usize) {
    let gap = 14.0;
    let avail = ui.available_width();
    let w = ((avail - gap * (count as f32 - 1.0)) / count as f32)
        .floor()
        .min(340.0);
    let games = [
        ("Adopt Me!", "Uplift Games", "91%", "312K"),
        ("Blox Fruits", "Gamer Robot", "88%", "188K"),
        ("Tower of Hell", "YXCeptional", "95%", "96K"),
        ("BedWars", "Easy.gg", "90%", "74K"),
        ("Doors", "LSPLASH", "94%", "51K"),
        ("Arsenal", "ROlVe", "93%", "38K"),
    ];
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for i in 0..count {
            let game = games[(seed + i) % games.len()];
            game_card_fixture(
                ui,
                probe,
                &format!("{id}.{i}"),
                game.0,
                game.1,
                game.2,
                game.3,
                w,
                seed + i,
            );
        }
    });
}

// ---------------------------------------------------------------------------
// Charts
// ---------------------------------------------------------------------------

pub fn charts(ui: &mut egui::Ui, probe: &mut Probe) {
    shell(ui, probe, "Charts", |ui, probe| {
        ui.horizontal(|ui| {
            title(ui, probe, "charts.title", "Games");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                pill_button(ui, probe, "charts.reshuffle", "Reshuffle", false);
                pill_button(ui, probe, "charts.refresh", "Refresh", false);
            });
        });
        ui.add_space(10.0);
        filter_bar(ui, probe);
        ui.add_space(12.0);
        let gap = 14.0;
        let cols = if ui.available_width() > 1100.0 { 5 } else { 4 };
        let w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        let games = [
            ("Adopt Me!", "Uplift Games", "92%", "312K"),
            ("Blox Fruits", "Gamer Robot", "88%", "188K"),
            ("Tower of Hell", "YXCeptional", "95%", "96K"),
            ("BedWars", "Easy.gg", "90%", "74K"),
            ("Doors", "LSPLASH", "94%", "51K"),
            ("Bloxburg", "Coeptus", "89%", "43K"),
            ("Jailbreak", "Badimo", "86%", "39K"),
            ("Brookhaven", "Wolfpaq", "81%", "35K"),
            ("Piggy", "MiniToon", "91%", "21K"),
            ("Arsenal", "ROlVe", "93%", "18K"),
        ];
        for row in 0..2 {
            if row > 0 {
                ui.add_space(12.0);
            }
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for col in 0..cols {
                    let idx = row * cols + col;
                    if idx >= games.len() {
                        break;
                    }
                    let g = games[idx];
                    game_card_fixture(
                        ui,
                        probe,
                        &format!("charts.card.{idx}"),
                        g.0,
                        g.1,
                        g.2,
                        g.3,
                        w,
                        idx,
                    );
                }
            });
        }
        ui.add_space(12.0);
        probe.label(
            ui,
            "charts.footer",
            "1,250 games loaded — keep scrolling",
            mono(11.0),
            muted(),
            bg(),
        );
    });
}

fn filter_bar(ui: &mut egui::Ui, probe: &mut Probe) {
    let frame = egui::Frame::new()
        .fill(card())
        .stroke(Stroke::new(1.0, border()))
        .corner_radius(12)
        .inner_margin(egui::Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let narrow = ui.available_width() < 1000.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 9.0;
                pill_label(ui, probe, "Players", "charts.filter.players");
                slider_rail(ui, 10, 150.0);
                value_box(ui, "10");
                probe.label(ui, "charts.filter.dash", "–", font(12.0), muted(), card());
                value_box(ui, "500K");
                ui.add_space(8.0);
                pill_label(ui, probe, "Like", "charts.filter.like");
                slider_rail(ui, 45, 92.0);
                value_box(ui, "45");
                ui.add_space(8.0);
                pill_label(ui, probe, "Visits", "charts.filter.visits");
                slider_rail(ui, 0, 92.0);
                value_box(ui, "0");
                if !narrow {
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            sort_and_clear(ui, probe);
                        },
                    );
                }
            });
            if narrow {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            sort_and_clear(ui, probe);
                        },
                    );
                });
            }
        });
    probe.widget("charts.filters", frame.response.rect, false);
}

fn sort_and_clear(ui: &mut egui::Ui, probe: &mut Probe) {
    probe.button(
        ui,
        "charts.clear",
        "Clear",
        Vec2::new(58.0, 26.0),
        elevated(),
        text(),
    );
    let sort = probe.label(
        ui,
        "charts.sort",
        "Sort: Most playing",
        font(11.5),
        text(),
        card(),
    );
    chevron_after(ui, sort.rect, muted());
}

/// The small down chevron the real app paints for account, sort and disclosure controls.
fn chevron_after(ui: &egui::Ui, rect: Rect, color: Color32) {
    let c = Pos2::new(rect.right() + 6.0, rect.center().y);
    ui.painter()
        .line_segment([c + Vec2::new(-3.0, -1.5), c + Vec2::new(0.0, 1.5)], Stroke::new(1.5, color));
    ui.painter()
        .line_segment([c + Vec2::new(0.0, 1.5), c + Vec2::new(3.0, -1.5)], Stroke::new(1.5, color));
}

fn pill_label(ui: &mut egui::Ui, probe: &mut Probe, text: &str, id: &str) {
    probe.label(ui, id, text, font(12.0), muted(), card());
}

fn slider_rail(ui: &mut egui::Ui, value: u64, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 20.0), Sense::hover());
    let rail = Rect::from_center_size(rect.center(), Vec2::new(width, 5.0));
    ui.painter().rect_filled(
        rail,
        CornerRadius::same(255),
        Palette::of(!light()).widget_hovered,
    );
    let t = value as f32 / 100_000.0;
    let x = egui::lerp(rail.left()..=rail.right(), t.clamp(0.0, 1.0));
    ui.painter().rect_filled(
        Rect::from_min_max(rail.left_top(), Pos2::new(x, rail.bottom())),
        CornerRadius::same(255),
        accent().gamma_multiply(0.7),
    );
    ui.painter().circle_filled(Pos2::new(x, rail.center().y), 7.0, accent());
    ui.painter()
        .circle_stroke(Pos2::new(x, rail.center().y), 7.0, Stroke::new(2.0, card()));
}

fn value_box(ui: &mut egui::Ui, value: &str) {
    egui::Frame::new()
        .fill(elevated())
        .stroke(Stroke::new(1.0, border()))
        .corner_radius(RADIUS_BADGE)
        .inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.label(RichText::new(value).font(mono(12.0)).color(text()));
        });
}

// ---------------------------------------------------------------------------
// Profile
// ---------------------------------------------------------------------------

pub fn profile(ui: &mut egui::Ui, probe: &mut Probe) {
    shell(ui, probe, "Profile", |ui, probe| {
        title(ui, probe, "profile.title", "Profile");
        ui.add_space(10.0);
        let frame = egui::Frame::new()
            .fill(card())
            .stroke(Stroke::new(1.0, border()))
            .corner_radius(12)
            .inner_margin(18)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    let (ar, _) = ui.allocate_exact_size(Vec2::new(128.0, 128.0), Sense::hover());
                    circle_avatar(ui, ar.center(), 58.0, "V", true);
                    ui.add_space(18.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            probe.label(
                                ui,
                                "profile.name",
                                "Vexa",
                                bold(26.0),
                                text(),
                                card(),
                            );
                            badge(ui, "VERIFIED", BLUE);
                            badge(ui, "In Game · Adopt Me!", GREEN);
                        });
                        ui.add_space(3.0);
                        probe.label(
                            ui,
                            "profile.handle",
                            "@vexatheshadow  ·  ID 169567434",
                            font(12.0),
                            muted(),
                            card(),
                        );
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 24.0;
                            stat(ui, probe, "profile.friends", "132", "Friends");
                            stat(ui, probe, "profile.followers", "1,248", "Followers");
                            stat(ui, probe, "profile.following", "96", "Following");
                        });
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            pill_button(ui, probe, "profile.inventory", "View Inventory", false);
                            pill_button(ui, probe, "profile.customize", "Customize Avatar", false);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    pill_button(ui, probe, "profile.join", "Join Game", true);
                                },
                            );
                        });
                    });
                });
            });
        probe.widget("profile.hero", frame.response.rect, false);

        ui.add_space(SPACE_4);
        section_row(ui, probe, "profile.wearing.title", "Currently Wearing", "View all");
        ui.add_space(SPACE_2);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            for (i, (name, kind)) in [
                ("Korblox Deathspeaker", "Package"),
                ("Valkyrie Helm", "Hat"),
                ("Sparkle Time Fedora", "Hat"),
                ("Bluesteel Antlers", "Accessory"),
            ]
            .iter()
            .enumerate()
            {
                inventory_item(ui, probe, &format!("profile.item.{i}"), name, kind, i, 150.0, 188.0);
            }
        });
        ui.add_space(SPACE_4);
        section_label(ui, probe, "profile.favs.title", "Favorites");
        ui.add_space(SPACE_2);
        let (rect, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), 58.0),
            Sense::hover(),
        );
        ui.painter().rect(
            rect,
            CornerRadius::same(12),
            card(),
            Stroke::new(1.0, border()),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            Pos2::new(rect.left() + 16.0, rect.center().y - 7.0),
            egui::Align2::LEFT_CENTER,
            "No favorites yet",
            font(12.5),
            text(),
        );
        ui.painter().text(
            Pos2::new(rect.left() + 16.0, rect.center().y + 9.0),
            egui::Align2::LEFT_CENTER,
            "Games you favorite will appear here.",
            font(11.0),
            muted(),
        );
        probe.widget("profile.favs.empty", rect, false);
    });
}

fn badge(ui: &mut egui::Ui, label: &str, color: Color32) {
    egui::Frame::new()
        .fill(color.gamma_multiply(0.12))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.55)))
        .corner_radius(255)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(
                RichText::new(label)
                    .font(font(10.5))
                    .color(crate::theme::ink(color, !light())),
            );
        });
}

// ---------------------------------------------------------------------------
// Inventory
// ---------------------------------------------------------------------------

pub fn inventory(ui: &mut egui::Ui, probe: &mut Probe) {
    shell(ui, probe, "Profile", |ui, probe| {
        ui.horizontal(|ui| {
            title(ui, probe, "inventory.title", "Vexa's Inventory");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                pill_button(ui, probe, "inventory.close", "Close", false);
                probe.label(
                    ui,
                    "inventory.count",
                    "142 items",
                    mono(11.0),
                    muted(),
                    bg(),
                );
            });
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            for (i, tab) in ["Accessories", "Hats", "Faces", "Shirts", "Pants", "Bundles"].iter().enumerate() {
                let active = i == 0;
                probe.button(
                    ui,
                    format!("inventory.tab.{i}"),
                    tab,
                    Vec2::new(92.0, 28.0),
                    if active { accent() } else { elevated() },
                    if active { on_accent() } else { text() },
                );
            }
        });
        ui.add_space(12.0);
        let gap = 10.0;
        let cols = if ui.available_width() > 1100.0 { 8 } else { 7 };
        let w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        let names = [
            ("Valkyrie Helm", "Hat"),
            ("Korblox Leg", "Package"),
            ("Bluesteel Antlers", "Accessory"),
            ("Sparkle Time Fedora", "Hat"),
            ("Clockwork Shades", "Face"),
            ("Red Letter Jacket", "Shirt"),
            ("Black Jeans", "Pants"),
            ("Golden Retriever", "Bundle"),
            ("Dominus Frigidus", "Hat"),
            ("Pal Hair", "Hair"),
            ("Chill Face", "Face"),
            ("Classic Sword", "Gear"),
            ("Mysterious Mask", "Face"),
            ("Blue Bomber Jacket", "Shirt"),
            ("Denim Shorts", "Pants"),
            ("Aesthetic Egg", "Accessory"),
        ];
        for row in 0..2 {
            if row > 0 {
                ui.add_space(gap);
            }
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for col in 0..cols {
                    let idx = row * cols + col;
                    if idx >= names.len() {
                        break;
                    }
                    let (n, k) = names[idx];
                    inventory_item(
                        ui,
                        probe,
                        &format!("inventory.item.{idx}"),
                        n,
                        k,
                        idx,
                        w,
                        178.0,
                    );
                }
            });
        }
    });
}

fn inventory_item(
    ui: &mut egui::Ui,
    probe: &mut Probe,
    id: &str,
    name: &str,
    kind: &str,
    seed: usize,
    width: f32,
    height: f32,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(12),
        card(),
        Stroke::new(1.0, border()),
        egui::StrokeKind::Inside,
    );
    // Thumbnail is square when there is room, but never taller than the card minus its
    // footer. Sizing it only from width pushed the name and category below the card.
    let thumb_height = (rect.width() - 14.0).min(rect.height() - 52.0).max(40.0);
    let thumb = Rect::from_min_size(
        rect.min + Vec2::splat(7.0),
        Vec2::new(rect.width() - 14.0, thumb_height),
    );
    let colors = if light() {
        [
            Color32::from_rgb(222, 230, 238),
            Color32::from_rgb(235, 224, 216),
            Color32::from_rgb(218, 230, 221),
            Color32::from_rgb(231, 220, 232),
        ]
    } else {
        [
            Color32::from_rgb(39, 48, 62),
            Color32::from_rgb(58, 45, 40),
            Color32::from_rgb(40, 58, 48),
            Color32::from_rgb(55, 43, 59),
        ]
    };
    painter.rect_filled(thumb, CornerRadius::same(9), colors[seed % 4]);
    painter.circle_filled(
        thumb.center(),
        thumb.width() * 0.28,
        Color32::from_white_alpha(if light() { 92 } else { 18 }),
    );
    painter.text(
        thumb.center(),
        egui::Align2::CENTER_CENTER,
        name.chars().next().unwrap_or('?').to_string(),
        bold(22.0),
        if light() {
            Color32::from_black_alpha(85)
        } else {
            Color32::from_white_alpha(115)
        },
    );
    painter.text(
        Pos2::new(rect.left() + 9.0, thumb.bottom() + 14.0),
        egui::Align2::LEFT_CENTER,
        name,
        bold(11.5),
        text(),
    );
    painter.text(
        Pos2::new(rect.left() + 9.0, thumb.bottom() + 29.0),
        egui::Align2::LEFT_CENTER,
        kind,
        font(10.0),
        muted(),
    );
    painter.text(
        Pos2::new(rect.right() - 9.0, rect.bottom() - 10.0),
        egui::Align2::RIGHT_CENTER,
        if light() { "Owned" } else { "Owned" },
        font(9.5),
        accent_text(),
    );
    probe.contrast(format!("{id}.name"), text(), card());
    probe.widget(id, rect, true);
}

// ---------------------------------------------------------------------------
// Avatar
// ---------------------------------------------------------------------------

pub fn avatar(ui: &mut egui::Ui, probe: &mut Probe) {
    shell(ui, probe, "Avatar", |ui, probe| {
        ui.horizontal(|ui| {
            title(ui, probe, "avatar.title", "Avatar");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                probe.label(
                    ui,
                    "avatar.saved",
                    "All changes synced",
                    font(11.5),
                    muted(),
                    bg(),
                );
            });
        });
        ui.add_space(10.0);
        let main_h = (ui.available_height() - 64.0).max(500.0);
        ui.horizontal_top(|ui| {
            avatar_viewport(ui, probe, main_h);
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                avatar_catalog(ui, probe);
            });
        });
        ui.add_space(10.0);
        save_outfit_bar(ui, probe);
    });
}

fn avatar_viewport(ui: &mut egui::Ui, probe: &mut Probe, height: f32) {
    let w = 410.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height), Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(12),
        card(),
        Stroke::new(1.0, border()),
        egui::StrokeKind::Inside,
    );
    let sky = Rect::from_min_max(
        rect.min + Vec2::splat(1.0),
        Pos2::new(rect.right() - 1.0, rect.top() + height * 0.56),
    );
    ui.painter().rect_filled(
        sky,
        CornerRadius {
            nw: 11,
            ne: 11,
            sw: 0,
            se: 0,
        },
        if light() {
            Color32::from_rgb(226, 236, 243)
        } else {
            Color32::from_rgb(24, 32, 42)
        },
    );
    let floor_y = sky.bottom();
    ui.painter().rect_filled(
        Rect::from_min_max(
            Pos2::new(rect.left() + 1.0, floor_y),
            Pos2::new(rect.right() - 1.0, rect.bottom() - 1.0),
        ),
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: 11,
            se: 11,
        },
        if light() {
            Color32::from_rgb(235, 238, 242)
        } else {
            Color32::from_rgb(20, 24, 31)
        },
    );
    // Ground shadow, blocky character. No translate/rotate gizmo and no bounding box: those
    // are editor debugging aids, not part of the player-facing avatar view.
    let cx = rect.center().x;
    let foot = floor_y + 40.0;
    ui.painter().add(egui::Shape::ellipse_filled(
        Pos2::new(cx, foot),
        Vec2::new(56.0, 13.0),
        Color32::from_black_alpha(if light() { 28 } else { 90 }),
    ));
    let skin = Color32::from_rgb(224, 179, 128);
    let shirt = Color32::from_rgb(52, 110, 158);
    let pants = Color32::from_rgb(46, 49, 57);
    ui.painter().rect_filled(
        Rect::from_center_size(Pos2::new(cx, foot - 122.0), Vec2::new(70.0, 88.0)),
        8.0,
        shirt,
    );
    ui.painter().rect_filled(
        Rect::from_center_size(Pos2::new(cx, foot - 44.0), Vec2::new(70.0, 55.0)),
        6.0,
        pants,
    );
    ui.painter().rect_filled(
        Rect::from_center_size(Pos2::new(cx - 48.0, foot - 120.0), Vec2::new(21.0, 80.0)),
        5.0,
        shirt,
    );
    ui.painter().rect_filled(
        Rect::from_center_size(Pos2::new(cx + 48.0, foot - 120.0), Vec2::new(21.0, 80.0)),
        5.0,
        shirt,
    );
    ui.painter().rect_filled(
        Rect::from_center_size(Pos2::new(cx - 20.0, foot - 29.0), Vec2::new(25.0, 58.0)),
        4.0,
        pants,
    );
    ui.painter().rect_filled(
        Rect::from_center_size(Pos2::new(cx + 20.0, foot - 29.0), Vec2::new(25.0, 58.0)),
        4.0,
        pants,
    );
    ui.painter().rect_filled(
        Rect::from_center_size(Pos2::new(cx, foot - 185.0), Vec2::new(62.0, 58.0)),
        7.0,
        skin,
    );
    ui.painter().circle_filled(Pos2::new(cx - 13.0, foot - 190.0), 3.0, Color32::from_rgb(35, 35, 35));
    ui.painter().circle_filled(Pos2::new(cx + 13.0, foot - 190.0), 3.0, Color32::from_rgb(35, 35, 35));
    ui.painter().line_segment(
        [Pos2::new(cx - 9.0, foot - 172.0), Pos2::new(cx + 9.0, foot - 172.0)],
        Stroke::new(2.0, Color32::from_rgb(100, 66, 53)),
    );
    // Floating controls: 2D | 3D at the top, rotate/reset/play at the bottom.
    let seg = Rect::from_min_size(
        Pos2::new(rect.left() + 12.0, rect.top() + 12.0),
        Vec2::new(102.0, 28.0),
    );
    ui.painter().rect_filled(seg, CornerRadius::same(255), elevated());
    ui.painter().rect_filled(
        Rect::from_min_size(seg.min + Vec2::splat(2.0), Vec2::new(49.0, 24.0)),
        CornerRadius::same(255),
        accent(),
    );
    ui.painter().text(
        seg.left_top() + Vec2::new(26.0, 14.0),
        egui::Align2::CENTER_CENTER,
        "2D",
        bold(11.0),
        on_accent(),
    );
    ui.painter().text(
        seg.left_top() + Vec2::new(76.0, 14.0),
        egui::Align2::CENTER_CENTER,
        "3D",
        bold(11.0),
        text(),
    );
    let bar = Rect::from_min_size(
        Pos2::new(rect.left() + 12.0, rect.bottom() - 44.0),
        Vec2::new(rect.width() - 24.0, 32.0),
    );
    ui.painter().rect_filled(bar, CornerRadius::same(8), elevated());
    let labels = [("Rotate", Icon::Refresh), ("Reset", Icon::Refresh), ("Play", Icon::Play)];
    for (i, (label, icon)) in labels.iter().enumerate() {
        let x = bar.left() + 16.0 + i as f32 * 120.0;
        paint_icon(
            ui.painter(),
            Rect::from_center_size(Pos2::new(x, bar.center().y), Vec2::splat(13.0)),
            *icon,
            muted(),
        );
        ui.painter().text(
            Pos2::new(x + 10.0, bar.center().y),
            egui::Align2::LEFT_CENTER,
            *label,
            font(11.0),
            text(),
        );
    }
    probe.widget("avatar.viewport", rect, false);
}

fn avatar_catalog(ui: &mut egui::Ui, probe: &mut Probe) {
    let search = egui::Frame::new()
        .fill(elevated())
        .stroke(Stroke::new(1.0, border()))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                paint_icon(ui.painter(), ir, Icon::Search, muted());
                probe.label(
                    ui,
                    "avatar.search",
                    "Search hats, hair, faces, accessories...",
                    font(11.5),
                    muted(),
                    elevated(),
                );
            });
        });
    probe.widget("avatar.searchbox", search.response.rect, false);
    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for (i, tab) in ["Wearing", "Body", "Hats", "Hair", "Faces", "Shirts", "Pants", "Outfits"].iter().enumerate() {
            let active = i == 0;
            probe.button(
                ui,
                format!("avatar.tab.{i}"),
                tab,
                Vec2::new(78.0, 27.0),
                if active { selected() } else { card() },
                if active { text() } else { muted() },
            );
        }
    });
    ui.add_space(12.0);
    probe.label(
        ui,
        "avatar.grid.title",
        "Wearing (12)",
        bold(14.0),
        text(),
        bg(),
    );
    ui.add_space(6.0);
    let gap = 10.0;
    let cols = 3;
    let w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).floor();
    let names = [
        ("Valkyrie Helm", "Hat"),
        ("Korblox Leg", "Package"),
        ("Bluesteel Antlers", "Accessory"),
        ("Clockwork Shades", "Face"),
        ("Red Letter Jacket", "Shirt"),
        ("Black Jeans", "Pants"),
    ];
    for row in 0..2 {
        if row > 0 {
            ui.add_space(gap);
        }
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for col in 0..cols {
                let idx = row * cols + col;
                let (name, kind) = names[idx];
                inventory_item(
                    ui,
                    probe,
                    &format!("avatar.item.{idx}"),
                    name,
                    kind,
                    idx + 1,
                    w,
                    188.0,
                );
            }
        });
    }
}

fn save_outfit_bar(ui: &mut egui::Ui, probe: &mut Probe) {
    let frame = egui::Frame::new()
        .fill(elevated())
        .stroke(Stroke::new(1.0, border()))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                probe.label(
                    ui,
                    "avatar.outfit.label",
                    "Outfit",
                    font(12.0),
                    muted(),
                    elevated(),
                );
                egui::Frame::new()
                    .fill(card())
                    .stroke(Stroke::new(1.0, border()))
                    .corner_radius(RADIUS_BADGE)
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        probe.label(
                            ui,
                            "avatar.outfit.name",
                            "My favorite look",
                            font(12.0),
                            text(),
                            card(),
                        );
                    });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    pill_button(ui, probe, "avatar.outfit.save", "Save Outfit", true);
                });
            });
        });
    probe.widget("avatar.outfit", frame.response.rect, false);
}

// ---------------------------------------------------------------------------
// Notifications
// ---------------------------------------------------------------------------

pub fn notifications(ui: &mut egui::Ui, probe: &mut Probe) {
    shell(ui, probe, "Notifications", |ui, probe| {
        ui.horizontal(|ui| {
            title(ui, probe, "notifications.title", "Notifications");
            badge(ui, "3 NEW", GREEN);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                pill_button(ui, probe, "notifications.mark", "Mark all read", false);
            });
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            for (i, label) in ["All", "Unread", "Friend requests", "Launcher"].iter().enumerate() {
                let active = i == 0;
                probe.button(
                    ui,
                    format!("notifications.tab.{i}"),
                    label,
                    Vec2::new(108.0, 28.0),
                    if active { accent() } else { card() },
                    if active { on_accent() } else { text() },
                );
            }
        });
        ui.add_space(12.0);
        let items = [
            ("Mika sent you a friend request", "Accept to start playing together.", "2 min ago", GREEN, Icon::Profile),
            ("CREBLOX 0.5.80 is ready", "Performance update installed successfully.", "18 min ago", BLUE, Icon::Download),
            ("Rin invited you to a party", "Code CRB-4K7Q · 3 of 4 slots used.", "42 min ago", ORANGE, Icon::Party),
            ("Your avatar outfit was saved", "Synced with Roblox in the background.", "1 h ago", GREEN, Icon::Check),
            ("New chart positions are live", "Top Trending refreshed with 1,250 games.", "3 h ago", BLUE, Icon::Charts),
        ];
        for (i, (heading, body_text, time, color, icon)) in items.iter().enumerate() {
            let frame = egui::Frame::new()
                .fill(card())
                .stroke(Stroke::new(
                    1.0,
                    if i < 3 { color.gamma_multiply(0.65) } else { border() },
                ))
                .corner_radius(10)
                .inner_margin(egui::Margin::symmetric(14, 11))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
                        ui.painter()
                            .circle_filled(ir.center(), 16.0, color.gamma_multiply(0.14));
                        paint_icon(
                            ui.painter(),
                            Rect::from_center_size(ir.center(), Vec2::splat(17.0)),
                            *icon,
                            crate::theme::ink(*color, !light()),
                        );
                        ui.add_space(10.0);
                        ui.vertical(|ui| {
                            probe.label(
                                ui,
                                format!("notifications.item.{i}.title"),
                                *heading,
                                bold(13.0),
                                text(),
                                card(),
                            );
                            probe.label(
                                ui,
                                format!("notifications.item.{i}.body"),
                                *body_text,
                                font(11.5),
                                muted(),
                                card(),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            probe.label(
                                ui,
                                format!("notifications.item.{i}.time"),
                                *time,
                                mono(10.0),
                                muted(),
                                card(),
                            );
                            if i == 0 {
                                pill_button(ui, probe, "notifications.accept", "Accept", true);
                            }
                        });
                    });
                });
            probe.widget(format!("notifications.item.{i}"), frame.response.rect, false);
            ui.add_space(8.0);
        }
    });
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

const SETTINGS_TABS: [(&str, Icon); 11] = [
    ("Accounts", Icon::Users),
    ("Appearance", Icon::Star),
    ("Performance", Icon::Charts),
    ("Overlay", Icon::Play),
    ("FastFlags", Icon::Sliders),
    ("Tray", Icon::Notifications),
    ("Discord", Icon::Party),
    ("Updates", Icon::Download),
    ("Logs", Icon::Terminal),
    ("Extras", Icon::Check),
    ("Assets", Icon::Download),
];

/// Settings -> Assets -> Replacements and strips: the add form, rule list and revert controls.
pub fn settings_assets_rules(ui: &mut egui::Ui, probe: &mut Probe) {
    settings_shell(ui, probe, 10, |ui, probe| {
        settings_card(
            ui,
            probe,
            "settings.rules",
            "Replacements and strips",
            |ui, probe| {
                helper(
                    ui,
                    probe,
                    "settings.rules.about",
                    "Rules answer an asset id from this Mac instead of Roblox. A replacement file must be PNG, JPEG or WebP, at most 8 MB and 4096 px on a side, and is checked before the rule is saved. A strip serves a transparent pixel for a texture or decal, and an empty 204 for a mesh, animation, audio or other asset, which some games will not render.",
                    card(),
                );
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    probe.label(
                        ui,
                        "settings.rules.id.label",
                        "Asset id",
                        font(12.5),
                        text(),
                        card(),
                    );
                    let (id_rect, _) =
                        ui.allocate_exact_size(Vec2::new(120.0, 24.0), Sense::hover());
                    ui.painter().rect(
                        id_rect,
                        CornerRadius::same(6),
                        card(),
                        Stroke::new(1.0, border()),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        id_rect.left_center() + egui::vec2(8.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        "123456789",
                        font(11.5),
                        muted(),
                    );
                    probe.label(
                        ui,
                        "settings.rules.kind",
                        "Replace",
                        font(12.0),
                        text(),
                        card(),
                    );
                    pill_button(ui, probe, "settings.rules.choose", "Choose image...", false);
                    pill_button(ui, probe, "settings.rules.add", "Add rule", true);
                });
                ui.horizontal_wrapped(|ui| {
                    probe.label(
                        ui,
                        "settings.rules.file.label",
                        "File",
                        font(12.5),
                        text(),
                        card(),
                    );
                    let (path_rect, _) =
                        ui.allocate_exact_size(Vec2::new(320.0, 24.0), Sense::hover());
                    ui.painter().rect(
                        path_rect,
                        CornerRadius::same(6),
                        card(),
                        Stroke::new(1.0, border()),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        path_rect.left_center() + egui::vec2(8.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        "/Users/you/Pictures/texture.png",
                        font(11.5),
                        muted(),
                    );
                });
                ui.add_space(8.0);
                helper(ui, probe, "settings.rules.count", "2 rule(s), 2 on. Rules apply while the proxy is on.", card());
                for (id, summary, on) in [
                    (123456789u64, "Replace with texture.png", true),
                    (987654321u64, "Strip as Mesh", true),
                    (555000111u64, "Strip as Audio", false),
                ] {
                    let (width, _) = (ui.available_width(), ());
                    ui.allocate_ui_with_layout(
                        Vec2::new(width, 28.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            toggle_visual(ui, on);
                            ui.add_space(12.0);
                            probe.label(
                                ui,
                                "settings.rules.row.id",
                                id.to_string(),
                                bold(12.5),
                                text(),
                                card(),
                            );
                            ui.add_space(12.0);
                            probe.label(
                                ui,
                                "settings.rules.row.summary",
                                summary,
                                font(12.0),
                                muted(),
                                card(),
                            );
                            ui.add_space(12.0);
                            pill_button(ui, probe, "settings.rules.revert", "Revert", false);
                        },
                    );
                }
                ui.add_space(4.0);
                pill_button(ui, probe, "settings.rules.disable", "Disable all", false);
            },
        );
    });
}

/// Settings -> Assets -> Traffic and capture: telemetry blocking and the capture list at a
/// canvas tall enough for the whole card.
pub fn settings_assets_traffic(ui: &mut egui::Ui, probe: &mut Probe) {
    settings_shell(ui, probe, 10, |ui, probe| {
        settings_card(
            ui,
            probe,
            "settings.traffic",
            "Traffic and capture",
            |ui, probe| {
                helper(
                    ui,
                    probe,
                    "settings.traffic.about",
                    "Optional tools that use the asset proxy. Both are off by default and do nothing while the proxy itself is off.",
                    card(),
                );
                ui.add_space(8.0);
                probe.label(
                    ui,
                    "settings.traffic.telemetry",
                    "Telemetry blocking",
                    bold(13.0),
                    text(),
                    card(),
                );
                setting_row(
                    ui,
                    probe,
                    "settings.traffic.telemetry.toggle",
                    "Block Roblox telemetry",
                    "Applies to the running listener immediately.",
                    |ui, _probe| toggle_visual(ui, true),
                );
                helper(
                    ui,
                    probe,
                    "settings.traffic.telemetry.help",
                    "Requests to these hosts get an empty local answer instead of reaching Roblox. The count is for this session.",
                    card(),
                );
                helper(
                    ui,
                    probe,
                    "settings.traffic.telemetry.hosts",
                    "ecsv2.roblox.com (12)  \u{00b7}  telemetry.roblox.com (4)  \u{00b7}  metrics.roblox.com (2)  \u{00b7}  monitoring.roblox.com (0)  \u{00b7}  tracing.roblox.com (0)  \u{00b7}  events.roblox.com (0)",
                    card(),
                );
                helper(
                    ui,
                    probe,
                    "settings.traffic.telemetry.count",
                    "18 telemetry request(s) blocked in this session.",
                    card(),
                );
                ui.add_space(10.0);
                probe.label(
                    ui,
                    "settings.traffic.capture",
                    "Capture list",
                    bold(13.0),
                    text(),
                    card(),
                );
                setting_row(
                    ui,
                    probe,
                    "settings.traffic.capture.toggle",
                    "Keep captured assets in memory",
                    "Turning it off clears the list.",
                    |ui, _probe| toggle_visual(ui, true),
                );
                helper(
                    ui,
                    probe,
                    "settings.traffic.capture.help",
                    "Stores the newest 300 responses so you can see what the game fetches. Only the host, the path without its query, the type, the size and a PNG preview are kept; previews share a 48 MB budget and are dropped oldest first. Turning this off clears the list.",
                    card(),
                );
                setting_row(
                    ui,
                    probe,
                    "settings.traffic.capture.disk",
                    "Also cache asset files on disk (up to 256 MB)",
                    "",
                    |ui, _probe| toggle_visual(ui, false),
                );
                helper(
                    ui,
                    probe,
                    "settings.traffic.capture.count",
                    "14 entries in memory, 2.6 MB of previews.",
                    card(),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(200.0, 24.0), Sense::hover());
                    ui.painter().rect(
                        rect,
                        CornerRadius::same(6),
                        card(),
                        Stroke::new(1.0, border()),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        rect.left_center() + egui::vec2(8.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        "Search type, host or path",
                        font(11.5),
                        muted(),
                    );
                    probe.label(
                        ui,
                        "settings.traffic.kind",
                        "All types",
                        font(12.0),
                        text(),
                        card(),
                    );
                    pill_button(ui, probe, "settings.traffic.clear", "Clear list", false);
                    pill_button(ui, probe, "settings.traffic.clear.disk", "Clear disk cache", false);
                });
                ui.add_space(6.0);
                let row_width = ui.available_width();
                for (kind, id, host, path, size) in [
                    ("Texture", 123456789u64, "assetdelivery.roblox.com", "/v1/asset", "482 KB"),
                    ("Mesh", 98765432u64, "assetdelivery.roblox.com", "/v1/asset", "1.2 MB"),
                    ("Audio", 5551234u64, "assetdelivery.roblox.com", "/v1/asset", "96 KB"),
                ] {
                    ui.allocate_ui_with_layout(
                        Vec2::new(row_width, 46.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            let (tile, _) =
                                ui.allocate_exact_size(Vec2::new(34.0, 34.0), Sense::hover());
                            ui.painter().rect_filled(tile, CornerRadius::same(4), muted());
                            ui.add_space(8.0);
                            ui.vertical(|ui| {
                                probe.label(
                                    ui,
                                    "settings.traffic.row.kind",
                                    format!("{kind}  \u{00b7}  id {id}"),
                                    bold(12.5),
                                    text(),
                                    card(),
                                );
                                probe.label(
                                    ui,
                                    "settings.traffic.row.path",
                                    format!("{host}  \u{00b7}  {path}  \u{00b7}  {size}"),
                                    font(11.5),
                                    muted(),
                                    card(),
                                );
                            });
                        },
                    );
                    ui.add_space(4.0);
                }
            },
        );
    });
}

fn settings_shell(
    ui: &mut egui::Ui,
    probe: &mut Probe,
    active: usize,
    content: impl FnOnce(&mut egui::Ui, &mut Probe),
) {
    // The real Settings page lives in the launcher shell, so the captures include the
    // sidebar and top chrome rather than floating a settings panel on a blank canvas.
    shell(ui, probe, "Settings", |ui, probe| {
    title(ui, probe, "settings.title", "Settings");
    ui.add_space(10.0);
    // 170 px fixed rail: the longest label ("Performance") plus icon fits without wrapping,
    // and the content column keeps its 360 px minimum at the 900 px window floor.
    let content_width = (ui.available_width() - 170.0 - 16.0).max(300.0);
    ui.horizontal_top(|ui| {
        let (tabs_rect, _) = ui.allocate_exact_size(Vec2::new(170.0, 430.0), Sense::hover());
        ui.painter().rect(
            tabs_rect,
            CornerRadius::same(12),
            card(),
            Stroke::new(1.0, border()),
            egui::StrokeKind::Inside,
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(tabs_rect.shrink2(Vec2::new(8.0, 10.0)))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        for (i, (tab, icon)) in SETTINGS_TABS.iter().enumerate() {
            let active_tab = i == active;
            let (rect, resp) =
                child.allocate_exact_size(Vec2::new(child.available_width(), 31.0), Sense::click());
            if active_tab {
                child
                    .painter()
                    .rect_filled(rect, CornerRadius::same(8), selected());
                child.painter().rect_filled(
                    Rect::from_min_max(
                        Pos2::new(rect.left() + 2.0, rect.center().y - 8.0),
                        Pos2::new(rect.left() + 4.0, rect.center().y + 8.0),
                    ),
                    CornerRadius::same(2),
                    accent(),
                );
            } else if resp.hovered() {
                child
                    .painter()
                    .rect_filled(rect, CornerRadius::same(8), elevated());
            }
            paint_icon(
                child.painter(),
                Rect::from_center_size(
                    Pos2::new(rect.left() + 16.0, rect.center().y),
                    Vec2::splat(15.0),
                ),
                *icon,
                if active_tab { accent() } else { muted() },
            );
            child.painter().text(
                Pos2::new(rect.left() + 35.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                *tab,
                font(12.0),
                if active_tab { text() } else { muted() },
            );
            probe.widget(format!("settings.tab.{i}"), rect, true);
            child.add_space(4.0);
        }
        // Give the content an explicit rectangle that starts at the tab rail's right edge.
        // A plain `vertical` here inherits the whole page's width and pushes cards past the
        // window; `allocate_ui` with a desired width can still inherit the parent's origin.
        let content_rect = Rect::from_min_max(
            Pos2::new(tabs_rect.right() + 16.0, tabs_rect.top()),
            Pos2::new(tabs_rect.right() + 16.0 + content_width, ui.max_rect().bottom()),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(content_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_width(content_rect.width());
        content(&mut child, probe);
        ui.allocate_rect(content_rect, Sense::hover());
    });
    });
}

fn settings_card(
    ui: &mut egui::Ui,
    probe: &mut Probe,
    id: &str,
    heading: &str,
    content: impl FnOnce(&mut egui::Ui, &mut Probe),
) {
    let frame = egui::Frame::new()
        .fill(card())
        .stroke(Stroke::new(1.0, border()))
        .corner_radius(12)
        .inner_margin(16)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            probe.label(ui, format!("{id}.title"), heading, bold(16.0), text(), card());
            ui.add_space(8.0);
            content(ui, probe);
        });
    probe.widget(id, frame.response.rect, false);
}

fn setting_row(
    ui: &mut egui::Ui,
    probe: &mut Probe,
    id: &str,
    label: &str,
    description: &str,
    control: impl FnOnce(&mut egui::Ui, &mut Probe),
) {
    // A row is a fixed rectangle with two children. Layout containers here are traps: a
    // right-to-left child claims the remaining page height, and a full-width label column
    // plus a control overflows the card. Explicit rects keep both dimensions bounded.
    let width = ui.available_width();
    // Wide enough for the 260 px segmented control; otherwise it hangs off the card.
    let text_width = (width - 302.0).max(160.0);
    let description_height = ui
        .ctx()
        .fonts_mut(|f| {
            f.layout(description.to_string(), font(12.0), muted(), text_width)
                .size()
                .y
        });
    let height = (40.0 + description_height).max(48.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let mut text_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(Rect::from_min_max(
                rect.min + Vec2::new(0.0, 5.0),
                Pos2::new(rect.right() - 302.0, rect.bottom() - 4.0),
            ))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    probe.label(
        &mut text_ui,
        format!("{id}.label"),
        label,
        font(13.0),
        text(),
        card(),
    );
    helper(
        &mut text_ui,
        probe,
        &format!("{id}.help"),
        description,
        card(),
    );
    let mut control_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(Rect::from_min_size(
                Pos2::new(rect.right() - 286.0, rect.top()),
                Vec2::new(286.0, rect.height()),
            ))
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    control(&mut control_ui, probe);
    probe.widget(id, rect, false);
}

fn toggle_visual(ui: &mut egui::Ui, on: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(40.0, 22.0), Sense::hover());
    let track = Rect::from_center_size(rect.center(), Vec2::new(40.0, 22.0));
    ui.painter().rect_filled(
        track,
        CornerRadius::same(255),
        if on { accent() } else { Palette::of(!light()).widget_inactive },
    );
    let x = if on { track.right() - 11.0 } else { track.left() + 11.0 };
    ui.painter()
        .circle_filled(Pos2::new(x, track.center().y), 8.0, Color32::WHITE);
}

fn text_field_visual(ui: &mut egui::Ui, hint: &str, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::hover());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(7),
        Palette::of(!light()).extreme_bg,
    );
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(7),
        Stroke::new(1.0, border()),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        Pos2::new(rect.left() + 8.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        hint,
        font(11.0),
        muted(),
    );
}

fn primary_button_visual(ui: &mut egui::Ui, label: &str, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(7), accent());
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font(11.5),
        text(),
    );
}

fn segmented_visual(ui: &mut egui::Ui, options: &[&str], active: usize, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(255), elevated());
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(255),
        Stroke::new(1.0, border()),
        egui::StrokeKind::Inside,
    );
    let seg_w = width / options.len() as f32;
    for (i, option) in options.iter().enumerate() {
        let seg = Rect::from_min_size(
            Pos2::new(rect.left() + seg_w * i as f32, rect.top()),
            Vec2::new(seg_w, 28.0),
        )
        .shrink(2.0);
        if i == active {
            ui.painter()
                .rect_filled(seg, CornerRadius::same(255), accent());
        }
        ui.painter().text(
            seg.center(),
            egui::Align2::CENTER_CENTER,
            *option,
            font(11.0),
            if i == active { on_accent() } else { text() },
        );
    }
}

fn live_bar(ui: &mut egui::Ui, probe: &mut Probe, id: &str, label: &str, value: &str, ratio: f32, color: Color32) {
    ui.vertical(|ui| {
        let width = ui.available_width().min(320.0);
        // Fixed header rects instead of a right-to-left child: that child claims the row's
        // whole width and would widen the launcher-resource card past the window.
        let (head, _) = ui.allocate_exact_size(Vec2::new(width, 14.0), Sense::hover());
        let mut left = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_max(
                    head.min,
                    Pos2::new(head.right() - 84.0, head.bottom()),
                ))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        probe.label(&mut left, format!("{id}.label"), label, font(12.0), text(), card());
        let mut right = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_max(
                    Pos2::new(head.right() - 84.0, head.top()),
                    head.right_bottom(),
                ))
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        probe.label(
            &mut right,
            format!("{id}.value"),
            value,
            mono(11.0),
            text(),
            card(),
        );
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 8.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(255), elevated());
        let fill = Rect::from_min_size(
            rect.min,
            Vec2::new(rect.width() * ratio.clamp(0.0, 1.0), rect.height()),
        );
        ui.painter()
            .rect_filled(fill, CornerRadius::same(255), color);
    });
}

fn collapsible_row(ui: &mut egui::Ui, probe: &mut Probe, id: &str, label: &str, open: bool) {
    let response = ui
        .allocate_ui_with_layout(
            Vec2::new(ui.available_width(), 34.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
            ui.set_width(ui.available_width());
            let c = ui.cursor().min;
            let (arrow, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
            let center = arrow.center();
            ui.painter().line_segment(
                [center + Vec2::new(-2.0, 0.0), center + Vec2::new(2.0, 0.0)],
                Stroke::new(1.5, muted()),
            );
            if !open {
                ui.painter().line_segment(
                    [center + Vec2::new(0.0, -2.0), center + Vec2::new(0.0, 2.0)],
                    Stroke::new(1.5, muted()),
                );
            }
            probe.label(ui, format!("{id}.label"), label, font(13.0), text(), card());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                toggle_visual(ui, open);
            });
            let _ = c;
        })
        .response;
    probe.widget(id, response.rect, true);
}

pub fn settings_accounts(ui: &mut egui::Ui, probe: &mut Probe) {
    settings_shell(ui, probe, 0, |ui, probe| {
        settings_card(ui, probe, "settings.accounts.card", "Accounts", |ui, probe| {
            for (i, (name, handle, active)) in [
                ("Vexa", "@vexatheshadow", true),
                ("Alt Vexa", "@vexa_alt", false),
            ]
            .iter()
            .enumerate()
            {
                let row = egui::Frame::new()
                    .fill(if *active { selected() } else { elevated() })
                    .stroke(Stroke::new(1.0, border()))
                    .corner_radius(10)
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let (ir, _) =
                                ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
                            circle_avatar(ui, ir.center(), 17.0, &name[..1], *active);
                            ui.add_space(8.0);
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    probe.label(
                                        ui,
                                        format!("settings.accounts.{i}.name"),
                                        *name,
                                        bold(13.0),
                                        text(),
                                        if *active { selected() } else { elevated() },
                                    );
                                    if *active {
                                        badge(ui, "ACTIVE", GREEN);
                                    }
                                });
                                probe.label(
                                    ui,
                                    format!("settings.accounts.{i}.handle"),
                                    *handle,
                                    font(11.0),
                                    muted(),
                                    if *active { selected() } else { elevated() },
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    pill_button(
                                        ui,
                                        probe,
                                        format!("settings.accounts.{i}.remove"),
                                        "Remove",
                                        false,
                                    );
                                    if !*active {
                                        pill_button(
                                            ui,
                                            probe,
                                            format!("settings.accounts.{i}.switch"),
                                            "Switch",
                                            true,
                                        );
                                    }
                                },
                            );
                        });
                    });
                probe.widget(format!("settings.accounts.{i}"), row.response.rect, false);
                ui.add_space(7.0);
            }
            helper(
                ui,
                probe,
                "settings.accounts.help",
                "Sessions are encrypted locally. Removing an account only removes it from this launcher.",
                card(),
            );
        });
    });
}

pub fn settings_appearance(ui: &mut egui::Ui, probe: &mut Probe) {
    settings_shell(ui, probe, 1, |ui, probe| {
        settings_card(ui, probe, "settings.appearance.card", "Appearance", |ui, probe| {
            probe.label(
                ui,
                "settings.appearance.style",
                "Style",
                font(12.0),
                muted(),
                card(),
            );
            ui.add_space(5.0);
            let names = ["Dark", "Light", "Mint", "Rose", "Ocean", "Sand"];
            // At 900 px only three 106 px cards fit inside the bounded content
            // column; one long row was what pushed Sand past the window edge.
            let per_row = if ui.available_width() < 680.0 { 3 } else { 6 };
            for (row, chunk) in names.chunks(per_row).enumerate() {
                if row > 0 {
                    ui.add_space(8.0);
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for (i, name) in chunk.iter().enumerate() {
                        theme_swatch(ui, probe, row * per_row + i, name);
                    }
                });
            }
            ui.add_space(12.0);
            setting_row(
                ui,
                probe,
                "settings.appearance.mode",
                "Mode",
                "Dark and Light are the two base themes. Mint, Rose, Ocean and Sand are complete palettes of their own.",
                |ui, _probe| segmented_visual(ui, &["Light", "Dark"], 1, 180.0),
            );
            setting_row(
                ui,
                probe,
                "settings.appearance.background",
                "Background",
                "Theme default, a solid color of your choice, or a wallpaper behind the glass.",
                |ui, _probe| segmented_visual(ui, &["Default", "Solid", "Wallpaper"], 0, 260.0),
            );
            setting_row(
                ui,
                probe,
                "settings.appearance.glass",
                "Liquid Glass",
                "Opt-in translucent cards with a one-pass sheen. Off keeps the fastest, crispest OpenGL path.",
                |ui, _probe| toggle_visual(ui, false),
            );
        });
    });
}

fn relative_luminance(c: Color32) -> f32 {
    fn ch(v: u8) -> f32 {
        let v = v as f32 / 255.0;
        if v <= 0.039_28 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
}

fn theme_swatch(ui: &mut egui::Ui, probe: &mut Probe, i: usize, name: &str) {
    let presets = [
        (Color32::from_rgb(0x0B, 0x0C, 0x10), Color32::from_rgb(0x16, 0x19, 0x22), GREEN),
        (Color32::from_rgb(0xF6, 0xF7, 0xF9), Color32::WHITE, BLUE),
        (Color32::from_rgb(14, 22, 30), Color32::from_rgb(24, 34, 44), Color32::from_rgb(0, 214, 143)),
        (Color32::from_rgb(56, 18, 34), Color32::from_rgb(75, 27, 47), Color32::from_rgb(255, 118, 168)),
        (Color32::from_rgb(14, 28, 48), Color32::from_rgb(27, 44, 68), Color32::from_rgb(76, 194, 255)),
        (Color32::from_rgb(244, 237, 226), Color32::from_rgb(255, 250, 242), Color32::from_rgb(152, 124, 94)),
    ];
    let (canvas, card_fill, dot) = presets[i];
    let selected_theme = i == 0;
    let frame = egui::Frame::new()
        .fill(card_fill)
        .stroke(Stroke::new(
            if selected_theme { 1.5 } else { 1.0 },
            if selected_theme { accent() } else { border() },
        ))
        .corner_radius(9)
        .inner_margin(6)
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                let (preview, _) =
                    ui.allocate_exact_size(Vec2::new(82.0, 46.0), Sense::hover());
                let painter = ui.painter_at(preview);
                painter.rect_filled(preview, 5.0, canvas);
                let chrome = Rect::from_min_size(preview.min, Vec2::new(preview.width(), 11.0));
                painter.rect_filled(
                    chrome,
                    CornerRadius {
                        nw: 5,
                        ne: 5,
                        sw: 0,
                        se: 0,
                    },
                    card_fill,
                );
                painter.circle_filled(
                    Pos2::new(preview.left() + 9.0, preview.top() + 6.0),
                    2.5,
                    dot,
                );
                let inner = Rect::from_min_size(
                    Pos2::new(preview.left() + 6.0, preview.top() + 17.0),
                    Vec2::new(preview.width() - 12.0, 22.0),
                );
                painter.rect(
                    inner,
                    4.0,
                    card_fill,
                    Stroke::new(1.0, dot.gamma_multiply(0.35)),
                    egui::StrokeKind::Inside,
                );
                painter.rect_filled(
                    Rect::from_min_size(
                        Pos2::new(inner.left() + 6.0, inner.top() + 7.0),
                        Vec2::new(34.0, 3.0),
                    ),
                    1.5,
                    dot,
                );
                probe.label(
                    ui,
                    format!("settings.appearance.swatch.{i}"),
                    name.to_string(),
                    font(11.5),
                    if relative_luminance(card_fill) > 0.42 {
                        Color32::from_rgb(24, 27, 34)
                    } else {
                        Color32::WHITE
                    },
                    card_fill,
                );
            });
        });
    probe.widget(
        format!("settings.appearance.theme.{i}"),
        frame.response.rect,
        true,
    );
}

pub fn settings_performance(ui: &mut egui::Ui, probe: &mut Probe) {
    settings_shell(ui, probe, 2, |ui, probe| {
        settings_card(
            ui,
            probe,
            "settings.performance.client",
            "Roblox Client & Performance",
            |ui, probe| {
                setting_row(
                    ui,
                    probe,
                    "settings.performance.fps",
                    "Target FPS limit",
                    "Writes DFIntTaskSchedulerTargetFps to Roblox's ClientAppSettings.json and applies on launch.",
                    |ui, probe| {
                        let fps = probe.label(
                            ui,
                            "settings.performance.fps.value",
                            "144 FPS",
                            mono(11.5),
                            text(),
                            card(),
                        );
                        chevron_after(ui, fps.rect, muted());
                    },
                );
                ui.separator();
                ui.add_space(4.0);
                probe.label(
                    ui,
                    "settings.performance.limits",
                    "Launcher resource limits",
                    bold(14.0),
                    text(),
                    card(),
                );
                helper(
                    ui,
                    probe,
                    "settings.performance.limits.help",
                    "Caps only CREBLOX itself. Roblox games are never throttled by these limits.",
                    card(),
                );
                ui.add_space(8.0);
                let meter_w = ((ui.available_width() - 22.0) / 2.0).min(320.0).max(120.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 22.0;
                    ui.allocate_ui_with_layout(
                        Vec2::new(meter_w, 48.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(meter_w);
                            live_bar(ui, probe, "settings.performance.ram", "RAM", "78 / 192 MB", 78.0 / 192.0, GREEN);
                            ui.add_space(6.0);
                            slider_rail(ui, 41, meter_w);
                        },
                    );
                    ui.allocate_ui_with_layout(
                        Vec2::new(meter_w, 48.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(meter_w);
                            live_bar(ui, probe, "settings.performance.cpu", "CPU", "12%", 0.12, BLUE);
                            ui.add_space(6.0);
                            slider_rail(ui, 12, meter_w);
                        },
                    );
                });
                ui.add_space(10.0);
                setting_row(
                    ui,
                    probe,
                    "settings.performance.tray",
                    "Tuck into the menu bar",
                    "When tucked, queued images are released and CREBLOX draws zero frames, keeping RAM under 40 MB.",
                    |ui, _probe| toggle_visual(ui, true),
                );
                setting_row(
                    ui,
                    probe,
                    "settings.performance.multi",
                    "Allow multiple Roblox instances",
                    "Each Play starts a separate Roblox copy, so two accounts can run side by side.",
                    |ui, _probe| toggle_visual(ui, false),
                );
            },
        );
    });
}


pub fn settings_overlay(ui: &mut egui::Ui, probe: &mut Probe) {
    settings_shell(ui, probe, 3, |ui, probe| {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - 244.0).max(280.0));
                settings_card(ui, probe, "settings.overlay.panels", "Overlay panels", |ui, probe| {
                    for (i, (label, open)) in [
                        ("Server popup", true),
                        ("Live stats", true),
                        ("Party HUD", false),
                        ("FastFlags overlay", false),
                        ("Game info", false),
                        ("Crosshair", false),
                    ]
                    .iter()
                    .enumerate()
                    {
                        collapsible_row(
                            ui,
                            probe,
                            &format!("settings.overlay.panel.{i}"),
                            label,
                            *open,
                        );
                        if i < 5 {
                            ui.separator();
                        }
                    }
                    ui.add_space(6.0);
                    helper(
                        ui,
                        probe,
                        "settings.overlay.help",
                        "Each panel can be moved and resized from Edit HUD positions while a game is running.",
                        card(),
                    );
                });
            });
            ui.add_space(12.0);
            ui.vertical(|ui| {
                settings_card(ui, probe, "settings.overlay.preview", "Position preview", |ui, probe| {
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(196.0, 282.0), Sense::hover());
                    ui.painter().rect(
                        rect,
                        CornerRadius::same(10),
                        if light() { Color32::from_rgb(230, 235, 240) } else { Color32::from_rgb(18, 23, 30) },
                        Stroke::new(1.0, border()),
                        egui::StrokeKind::Inside,
                    );
                    let fake = Rect::from_min_size(rect.min + Vec2::new(12.0, 14.0), Vec2::new(86.0, 43.0));
                    ui.painter().rect_filled(fake, 5.0, Color32::from_black_alpha(125));
                    ui.painter().text(fake.center(), egui::Align2::CENTER_CENTER, "Server", font(10.0), Color32::WHITE);
                    let stats = Rect::from_min_size(rect.right_top() + Vec2::new(-102.0, 88.0), Vec2::new(90.0, 62.0));
                    ui.painter().rect_filled(stats, 5.0, Color32::from_black_alpha(125));
                    ui.painter().text(stats.center(), egui::Align2::CENTER_CENTER, "FPS 144\nPing 38 ms", mono(9.0), Color32::WHITE);
                    let party = Rect::from_min_size(rect.left_bottom() + Vec2::new(12.0, -66.0), Vec2::new(112.0, 50.0));
                    ui.painter().rect_filled(party, 5.0, Color32::from_black_alpha(125));
                    ui.painter().text(party.center(), egui::Align2::CENTER_CENTER, "Party · 3", font(10.0), Color32::WHITE);
                    probe.widget("settings.overlay.preview.frame", rect, false);
                });
            });
        });
    });
}

pub fn settings_fastflags(ui: &mut egui::Ui, probe: &mut Probe) {
    settings_shell(ui, probe, 4, |ui, probe| {
        settings_card(ui, probe, "settings.fastflags.card", "FastFlags", |ui, probe| {
            // The three presets are one segmented control in the shipping page; mirror that
            // here so the captures show the same control at every window size.
            segmented_visual(
                ui,
                &["Max FPS", "Quality", "Reset"],
                0,
                ui.available_width().min(300.0),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(7.0, 7.0);
                pill_button(ui, probe, "settings.fastflags.add", "+ Add", true);
                pill_button(ui, probe, "settings.fastflags.import", "Import", false);
                pill_button(ui, probe, "settings.fastflags.export", "Export JSON", false);
            });
            ui.add_space(10.0);
            setting_row(
                ui,
                probe,
                "settings.fastflags.fps",
                "Unlock frame rate",
                "Sets DFIntTaskSchedulerTargetFps to 999. Useful only on displays that can use it.",
                |ui, _probe| toggle_visual(ui, true),
            );
            setting_row(
                ui,
                probe,
                "settings.fastflags.lighting",
                "Performance lighting",
                "Uses Roblox's newer lighting path. Visual quality can differ from the default.",
                |ui, _probe| toggle_visual(ui, false),
            );
            ui.add_space(8.0);
            probe.label(
                ui,
                "settings.fastflags.table.title",
                "Custom flags",
                bold(14.0),
                text(),
                card(),
            );
            ui.add_space(4.0);
            let rows = [
                ("DFIntTaskSchedulerTargetFps", "999"),
                ("FFlagTaskSchedulerPreload", "True"),
                ("FIntRenderShadowIntensity", "0"),
            ];
            for (i, (key, value)) in rows.iter().enumerate() {
                let (rect, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), 30.0),
                    Sense::hover(),
                );
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(6),
                    if i % 2 == 0 { elevated() } else { card() },
                );
                ui.painter().text(
                    Pos2::new(rect.left() + 10.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    *key,
                    mono(11.0),
                    text(),
                );
                ui.painter().text(
                    Pos2::new(rect.right() - 68.0, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    *value,
                    mono(11.0),
                    muted(),
                );
                ui.painter().text(
                    Pos2::new(rect.right() - 10.0, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    "Edit",
                    font(10.5),
                    accent_text(),
                );
                probe.widget(format!("settings.fastflags.row.{i}"), rect, true);
            }
            helper(
                ui,
                probe,
                "settings.fastflags.help",
                "Changes are written on the next launch. Use Reset if a flag makes Roblox behave unexpectedly.",
                card(),
            );
        });
    });
}

pub fn settings_tray(ui: &mut egui::Ui, probe: &mut Probe) {
    settings_shell(ui, probe, 5, |ui, probe| {
        settings_card(ui, probe, "settings.tray.card", "System Tray & Startup", |ui, probe| {
            setting_row(
                ui,
                probe,
                "settings.tray.keep",
                "Keep in the tray",
                "Closing the window hides CREBLOX instead of quitting it. Choose the tray menu's Quit to exit fully.",
                |ui, _probe| toggle_visual(ui, true),
            );
            setting_row(
                ui,
                probe,
                "settings.tray.startup",
                "Start with Windows",
                "Opens CREBLOX when you sign in. On macOS this is a login item you can remove in System Settings.",
                |ui, _probe| toggle_visual(ui, false),
            );
            setting_row(
                ui,
                probe,
                "settings.tray.close",
                "Close button behavior",
                "Hide to the menu bar when the window's close button is clicked; Cmd+Q still quits.",
                |ui, _probe| segmented_visual(ui, &["Quit", "Tuck"], 1, 160.0),
            );
            setting_row(
                ui,
                probe,
                "settings.tray.notify",
                "Tray notifications",
                "Show a small notification when a game launches or an update is ready.",
                |ui, _probe| toggle_visual(ui, true),
            );
        });
    });
}

fn discord_toggle_fixture(
    ui: &mut egui::Ui,
    probe: &mut Probe,
    id: &str,
    label: &str,
    on: bool,
) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(40.0, 24.0), Sense::hover());
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(255),
            if on { accent() } else { p().widget_inactive },
        );
        let x = if on { rect.right() - 12.0 } else { rect.left() + 12.0 };
        ui.painter()
            .circle_filled(Pos2::new(x, rect.center().y), 8.0, Color32::WHITE);
        probe.widget(format!("{id}.toggle"), rect, true);
        probe.label(
            ui,
            format!("{id}.label"),
            label,
            font(11.5),
            text(),
            card(),
        );
    });
}

fn discord_field_fixture(
    ui: &mut egui::Ui,
    probe: &mut Probe,
    id: &str,
    label: &str,
    value: &str,
    tokens: &[&str],
) {
    probe.label(
        ui,
        format!("{id}.label"),
        label,
        font(11.0),
        text(),
        card(),
    );
    let frame = egui::Frame::new()
        .fill(elevated())
        .stroke(Stroke::new(1.0, border()))
        .corner_radius(RADIUS_BADGE)
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.label(
                RichText::new(value)
                    .font(font(10.5))
                    .color(text()),
            );
        });
    probe.widget(format!("{id}.field"), frame.response.rect, true);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for (i, token) in tokens.iter().take(4).enumerate() {
            let galley = ui
                .painter()
                .layout_no_wrap((*token).to_string(), font(8.5), muted());
            let width = galley.size().x + 12.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 20.0), Sense::hover());
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), elevated());
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                *token,
                font(8.5),
                muted(),
            );
            probe.widget(format!("{id}.token.{i}"), rect, false);
        }
    });
}

fn discord_preview_fixture(ui: &mut egui::Ui, probe: &mut Probe) {
    let bg = Color32::from_rgb(24, 25, 28);
    let surface = Color32::from_rgb(43, 45, 49);
    let white = Color32::from_rgb(242, 243, 245);
    let muted = Color32::from_rgb(181, 186, 196);
    let frame = egui::Frame::new()
        .fill(bg)
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().min(380.0));
            ui.horizontal(|ui| {
                probe.label(
                    ui,
                    "settings.discord.preview.header",
                    "DISCORD RICH PRESENCE",
                    font(9.5),
                    muted,
                    bg,
                );
                ui.add_space(8.0);
                probe.label(
                    ui,
                    "settings.discord.preview.live",
                    "LIVE PREVIEW",
                    font(9.5),
                    Color32::from_rgb(87, 242, 135),
                    bg,
                );
            });
            ui.add_space(7.0);
            ui.horizontal_top(|ui| {
                let (tile, _) = ui.allocate_exact_size(Vec2::new(56.0, 56.0), Sense::hover());
                ui.painter().rect_filled(
                    tile,
                    CornerRadius::same(7),
                    Color32::from_rgb(88, 101, 242),
                );
                ui.painter().text(
                    tile.center(),
                    egui::Align2::CENTER_CENTER,
                    "MM2",
                    font(14.0),
                    white,
                );
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    probe.label(
                        ui,
                        "settings.discord.preview.game",
                        "Murder Mystery 2",
                        bold(14.0),
                        white,
                        bg,
                    );
                    probe.label(
                        ui,
                        "settings.discord.preview.state",
                        "In Sydney, AU · 32 ms",
                        font(11.0),
                        muted,
                        bg,
                    );
                    probe.label(
                        ui,
                        "settings.discord.preview.elapsed",
                        "01:24:32 elapsed",
                        font(10.0),
                        Color32::from_rgb(148, 155, 164),
                        bg,
                    );
                    ui.horizontal(|ui| {
                        let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                        ui.painter().circle_filled(
                            dot.center(),
                            5.0,
                            Color32::from_rgb(88, 101, 242),
                        );
                        probe.label(
                            ui,
                            "settings.discord.preview.badge",
                            "CREBLOX Launcher",
                            font(9.0),
                            muted,
                            bg,
                        );
                    });
                });
            });
            ui.add_space(7.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (i, label) in ["View Game", "Party Invite"].iter().enumerate() {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(78.0, 22.0), Sense::hover());
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(4), surface);
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        *label,
                        font(9.0),
                        white,
                    );
                    probe.widget(format!("settings.discord.preview.button.{i}"), rect, false);
                }
            });
        });
    probe.widget("settings.discord.preview", frame.response.rect, false);
}

pub fn settings_discord(ui: &mut egui::Ui, probe: &mut Probe) {
    settings_shell(ui, probe, 6, |ui, probe| {
        settings_card(
            ui,
            probe,
            "settings.discord.card",
            "Discord Rich Presence",
            |ui, probe| {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        badge(ui, "CONNECTED", GREEN);
                    });
                });
                ui.add_space(2.0);
                discord_preview_fixture(ui, probe);
                ui.add_space(8.0);
                discord_toggle_fixture(
                    ui,
                    probe,
                    "settings.discord.enabled",
                    "Enable Discord Rich Presence",
                    true,
                );
                ui.add_space(3.0);
                discord_toggle_fixture(
                    ui,
                    probe,
                    "settings.discord.idle",
                    "Show idle presence when not in a game",
                    true,
                );
                ui.add_space(6.0);
                ui.columns(2, |columns| {
                    let left = &mut columns[0];
                    discord_field_fixture(
                        left,
                        probe,
                        "settings.discord.details",
                        "Custom Details (line 1)",
                        "Playing {game}",
                        &["{game}", "{username}", "{display_name}", "{region}"],
                    );
                    discord_field_fixture(
                        left,
                        probe,
                        "settings.discord.state",
                        "Custom State (line 2)",
                        "In {region} · {ping} ms",
                        &["{region}", "{ping}", "{party_size}", "{party_max}"],
                    );
                    discord_field_fixture(
                        left,
                        probe,
                        "settings.discord.idletext",
                        "Idle text",
                        "Browsing CREBLOX",
                        &[],
                    );

                    let right = &mut columns[1];
                    discord_toggle_fixture(
                        right,
                        probe,
                        "settings.discord.elapsed",
                        "Elapsed session timer",
                        true,
                    );
                    discord_toggle_fixture(
                        right,
                        probe,
                        "settings.discord.icon",
                        "Game icon / thumbnail",
                        true,
                    );
                    discord_toggle_fixture(
                        right,
                        probe,
                        "settings.discord.badge",
                        "CREBLOX badge & tooltip",
                        true,
                    );
                    discord_field_fixture(
                        right,
                        probe,
                        "settings.discord.badgetext",
                        "Badge tooltip",
                        "CREBLOX Launcher",
                        &[],
                    );
                    discord_toggle_fixture(
                        right,
                        probe,
                        "settings.discord.gamebutton",
                        "View Game button",
                        true,
                    );
                    discord_field_fixture(
                        right,
                        probe,
                        "settings.discord.gamebuttonlabel",
                        "Button label",
                        "View Game",
                        &[],
                    );
                    discord_toggle_fixture(
                        right,
                        probe,
                        "settings.discord.secondbutton",
                        "Second button",
                        true,
                    );
                    discord_field_fixture(
                        right,
                        probe,
                        "settings.discord.secondlabel",
                        "Second button label",
                        "Party Invite",
                        &[],
                    );
                });
                ui.add_space(8.0);
                probe.button(
                    ui,
                    "settings.discord.reset",
                    "Reset to Defaults",
                    Vec2::new(132.0, 28.0),
                    elevated(),
                    text(),
                );
            },
        );
    });
}

pub fn settings_updates(ui: &mut egui::Ui, probe: &mut Probe) {
    settings_shell(ui, probe, 7, |ui, probe| {
        settings_card(ui, probe, "settings.updates.card", "Updates", |ui, probe| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    probe.label(
                        ui,
                        "settings.updates.version",
                        "CREBLOX 0.5.80",
                        bold(20.0),
                        text(),
                        card(),
                    );
                    probe.label(
                        ui,
                        "settings.updates.state",
                        "Up to date · checked just now",
                        font(12.0),
                        accent_text(),
                        card(),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    pill_button(ui, probe, "settings.updates.check", "Check now", false);
                });
            });
            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);
            probe.label(
                ui,
                "settings.updates.notes.title",
                "What's new",
                bold(16.0),
                text(),
                card(),
            );
            for (heading, bullet) in [
                ("Design system", "A single token set now drives all six themes, with brighter helper text and tabular live values."),
                ("Faster browsing", "Virtualized grids and a leaner thumbnail queue keep scrolling smooth on 8 GB machines."),
                ("Reliability", "Continue thumbnails, party state and overlay positions hydrate correctly after a restart."),
            ] {
                ui.add_space(5.0);
                probe.label(
                    ui,
                    format!("settings.updates.notes.{heading}"),
                    heading,
                    bold(13.0),
                    text(),
                    card(),
                );
                helper(
                    ui,
                    probe,
                    &format!("settings.updates.notes.{heading}.body"),
                    bullet,
                    card(),
                );
            }
            ui.add_space(8.0);
            ui.separator();
            let details = probe.label(
                ui,
                "settings.updates.details",
                "Details",
                font(12.0),
                muted(),
                card(),
            );
            chevron_after(ui, details.rect, muted());
            helper(
                ui,
                probe,
                "settings.updates.details.help",
                "SHA-256, release asset names and the updater log stay tucked away unless you need them.",
                card(),
            );
        });
    });
}

pub fn settings_logs(ui: &mut egui::Ui, probe: &mut Probe) {
    settings_shell(ui, probe, 8, |ui, probe| {
        settings_card(ui, probe, "settings.logs.card", "Logs", |ui, probe| {
            ui.horizontal(|ui| {
                pill_button(ui, probe, "settings.logs.copy", "Copy All", false);
                pill_button(ui, probe, "settings.logs.folder", "Open Folder", false);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    probe.label(
                        ui,
                        "settings.logs.autoscroll",
                        "Auto-scroll  ON",
                        font(11.0),
                        accent_text(),
                        card(),
                    );
                });
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                seg_label(ui, probe, "All", true);
                seg_label(ui, probe, "INFO", false);
                seg_label(ui, probe, "WARN", false);
                seg_label(ui, probe, "ERROR", false);
                egui::Frame::new()
                    .fill(elevated())
                    .stroke(Stroke::new(1.0, border()))
                    .corner_radius(RADIUS_BADGE)
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        probe.label(
                            ui,
                            "settings.logs.search",
                            "Search logs...",
                            font(11.0),
                            muted(),
                            elevated(),
                        );
                    });
            });
            ui.add_space(8.0);
            let (rect, _) = ui.allocate_exact_size(
                Vec2::new(ui.available_width(), 262.0),
                Sense::hover(),
            );
            ui.painter().rect(
                rect,
                CornerRadius::same(8),
                if light() { Color32::from_rgb(247, 248, 250) } else { Color32::from_rgb(13, 16, 22) },
                Stroke::new(1.0, border()),
                egui::StrokeKind::Inside,
            );
            let logs = [
                ("INFO", "ui: rendered Home in 3.8 ms", GREEN),
                ("INFO", "thumbs: 18 queued, 6 uploaded, cache 42.1 MB", GREEN),
                ("WARN", "net: charts refresh backing off for 12 s", ORANGE),
                ("INFO", "party: heartbeat ok (3 members)", GREEN),
                ("INFO", "overlay: positions loaded from hud.json", GREEN),
                ("ERROR", "roblox: player not found, retrying discovery", RED),
                ("INFO", "ram: trimmed image cache below 192 MB", GREEN),
                ("INFO", "updater: release metadata is current", GREEN),
                ("WARN", "discord: waiting for the desktop client", ORANGE),
                ("INFO", "ui: settings snapshot saved", GREEN),
            ];
            for (i, (level, line, color)) in logs.iter().enumerate() {
                let y = rect.top() + 10.0 + i as f32 * 24.0;
                ui.painter().text(
                    Pos2::new(rect.left() + 10.0, y),
                    egui::Align2::LEFT_TOP,
                    format!("{i:02}"),
                    mono(10.0),
                    muted(),
                );
                ui.painter().text(
                    Pos2::new(rect.left() + 30.0, y),
                    egui::Align2::LEFT_TOP,
                    *level,
                    mono(10.0),
                    crate::theme::ink(*color, !light()),
                );
                ui.painter().text(
                    Pos2::new(rect.left() + 78.0, y),
                    egui::Align2::LEFT_TOP,
                    *line,
                    mono(10.5),
                    text(),
                );
            }
            probe.contrast("settings.logs.lines", text(), if light() { Color32::from_rgb(247, 248, 250) } else { Color32::from_rgb(13, 16, 22) });
            probe.widget("settings.logs.viewer", rect, false);
            helper(
                ui,
                probe,
                "settings.logs.help",
                "Only the tail is read, once a second, and only while this tab is open.",
                card(),
            );
        });
    });
}

pub fn settings_assets(ui: &mut egui::Ui, probe: &mut Probe) {
    settings_shell(ui, probe, 10, |ui, probe| {
        settings_card(
            ui,
            probe,
            "settings.proxy",
            "Asset proxy",
            |ui, probe| {
                helper(
                    ui,
                    probe,
                    "settings.proxy.about",
                    "Decrypts only Roblox asset and telemetry hosts on 127.0.0.1. Every other connection is tunnelled byte for byte. Off by default: no listener, no thread, no open socket.",
                    card(),
                );
                ui.add_space(6.0);
                setting_row(
                    ui,
                    probe,
                    "settings.proxy.enable",
                    "Enable the asset proxy",
                    "Off by default: no listener, no thread, no open socket.",
                    |ui, _probe| toggle_visual(ui, true),
                );
                ui.add_space(8.0);
                probe.label(
                    ui,
                    "settings.proxy.routing",
                    "Launch with proxy (recommended)",
                    bold(12.5),
                    text(),
                    card(),
                );
                helper(
                    ui,
                    probe,
                    "settings.proxy.listener",
                    "Listener: 127.0.0.1:58444 (loopback only)",
                    card(),
                );
                ui.add_space(6.0);
                probe.label(
                    ui,
                    "settings.proxy.cert",
                    "Certificate: Trusted",
                    bold(12.5),
                    text(),
                    card(),
                );
                helper(
                    ui,
                    probe,
                    "settings.proxy.cert.help",
                    "A root certificate is generated on this Mac and its key never leaves the CREBLOX folder. Trusting it needs your administrator password.",
                    card(),
                );
                ui.add_space(4.0);
                pill_button(ui, probe, "settings.proxy.cert.remove", "Remove", false);
                ui.add_space(8.0);
                probe.label(
                    ui,
                    "settings.proxy.diag",
                    "Diagnostics",
                    bold(12.5),
                    text(),
                    card(),
                );
                probe.label(
                    ui,
                    "settings.proxy.state",
                    "Listener 58444: running",
                    bold(12.5),
                    text(),
                    card(),
                );
                helper(
                    ui,
                    probe,
                    "settings.proxy.traffic",
                    "18 request(s): 14 intercepted, 4 tunnelled, 0 blocked.",
                    card(),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    pill_button(ui, probe, "settings.proxy.test", "Test connection", false);
                    pill_button(ui, probe, "settings.proxy.copy", "Copy diagnostics", false);
                    pill_button(ui, probe, "settings.proxy.repair", "Repair network settings", false);
                });
            },
        );
        ui.add_space(12.0);
        settings_card(
            ui,
            probe,
            "settings.assets.bundle",
            "Roblox bundle safety",
            |ui, probe| {
                helper(
                    ui,
                    probe,
                    "settings.assets.about",
                    "Backups, one-click restore and re-signing for Roblox.app. No content override ships in this release.",
                    card(),
                );
                ui.add_space(4.0);
                probe.label(
                    ui,
                    "settings.assets.version",
                    "Roblox 0.660.0.6600672 \u{00b7} Signature valid",
                    bold(13.0),
                    text(),
                    card(),
                );
                helper(
                    ui,
                    probe,
                    "settings.assets.path",
                    "/Applications/Roblox.app",
                    card(),
                );
                ui.add_space(6.0);
                probe.label(
                    ui,
                    "settings.assets.count",
                    "12 backed-up file(s) - 4.2 MB",
                    font(12.5),
                    text(),
                    card(),
                );
                helper(
                    ui,
                    probe,
                    "settings.assets.folder",
                    "Backup folder (4.2 MB total): ~/Library/Application Support/CREBLOX/roblox-backup/0.660.0.6600672",
                    card(),
                );
                helper(
                    ui,
                    probe,
                    "settings.assets.verify",
                    "Verified 12 backup(s): 11 unchanged, 1 modified in the bundle.",
                    card(),
                );
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    pill_button(ui, probe, "settings.assets.check", "Check again", false);
                    pill_button(ui, probe, "settings.assets.restore", "Restore backups", false);
                    pill_button(ui, probe, "settings.assets.resign", "Re-sign Roblox.app", false);
                    pill_button(ui, probe, "settings.assets.folder.open", "Open backup folder", false);
                });
            },
        );
    });
}

fn seg_label(ui: &mut egui::Ui, probe: &mut Probe, label: &str, active: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(62.0, 26.0), Sense::hover());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(255),
        if active { selected() } else { Color32::TRANSPARENT },
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font(10.5),
        if active { text() } else { muted() },
    );
    probe.widget(format!("settings.logs.filter.{label}"), rect, true);
}

// ---------------------------------------------------------------------------
// Gallery
// ---------------------------------------------------------------------------

/// The opt-in CA step on its own, so the warning, per-file state and both actions can be
/// inspected at the minimum window size without the rest of the Assets tab pushing them down.
pub fn settings_proxy_ca(ui: &mut egui::Ui, probe: &mut Probe) {
    settings_shell(ui, probe, 10, |ui, probe| {
        settings_card(
            ui,
            probe,
            "settings.proxy.ca",
            "Trust CA in Roblox",
            |ui, probe| {
                helper(
                    ui,
                    probe,
                    "settings.proxy.ca.about",
                    "Roblox checks its own CA files, not the keychain, so trusting the certificate above is not enough on its own.",
                    card(),
                );
                ui.add_space(6.0);
                helper(
                    ui,
                    probe,
                    "settings.proxy.ca.files",
                    "CA in Roblox bundle: yes (2/2) (player: yes (152 certs), installer: yes (152 certs))",
                    card(),
                );
                helper(
                    ui,
                    probe,
                    "settings.proxy.ca.help",
                    "Adds the CREBLOX root to two files inside Roblox.app, backs each up first and re-signs the app. Roblox must be closed.",
                    card(),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    probe.button(
                        ui,
                        "settings.proxy.ca.remove",
                        "Remove CA from Roblox",
                        Vec2::new(180.0, 28.0),
                        elevated(),
                        text(),
                    );
                    pill_button(ui, probe, "settings.proxy.ca.recheck", "Recheck", false);
                });
                ui.add_space(6.0);
                helper(
                    ui,
                    probe,
                    "settings.proxy.ca.last",
                    "Last CA step — add — ok — player CA file: added, read back verified (152 certificates)",
                    card(),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new(
                        "Removing restores the originals from backup, verifies each file and re-signs. It also runs when the proxy is turned off.",
                    )
                    .size(11.5)
                    .color(muted()),
                );
            },
        );
        ui.add_space(10.0);
        settings_card(
            ui,
            probe,
            "settings.proxy.ca.diag",
            "Diagnostics",
            |ui, probe| {
                helper(
                    ui,
                    probe,
                    "settings.proxy.ca.keychain",
                    "CA in keychain: yes \u{00b7} CA in Roblox bundle: yes (2/2)",
                    card(),
                );
                helper(
                    ui,
                    probe,
                    "settings.proxy.ca.bundle",
                    "CA bundle handed to Roblox: 152 certs, CREBLOX root yes",
                    card(),
                );
                helper(
                    ui,
                    probe,
                    "settings.proxy.ca.test",
                    "Test connection: TLS handshake with assetdelivery.roblox.com succeeded (leaf accepted, chain trusted).",
                    card(),
                );
            },
        );
    });
}

pub fn all() -> Vec<(&'static str, fn(&mut egui::Ui, &mut Probe))> {
    vec![
        ("home", home),
        ("charts", charts),
        ("profile", profile),
        ("inventory", inventory),
        ("avatar", avatar),
        ("notifications", notifications),
        ("settings-accounts", settings_accounts),
        ("settings-appearance", settings_appearance),
        ("settings-performance", settings_performance),
        ("settings-matchmaker", settings_matchmaker),
        ("settings-priority", settings_priority),
        ("settings-shortcuts", settings_shortcuts),
        ("settings-strap-import", settings_strap_import),
        ("settings-overlay", settings_overlay),
        ("settings-fastflags", settings_fastflags),
        ("settings-tray", settings_tray),
        ("settings-discord", settings_discord),
        ("settings-updates", settings_updates),
        ("settings-logs", settings_logs),
        ("settings-assets", settings_assets),
        ("settings-proxy-ca", settings_proxy_ca),
    ]
}

/// The Matchmaker card on its own, for the layout check: it lives at the top of the real
/// Performance tab, where a second long card cannot push it off a 900x700 window.
pub fn settings_matchmaker(ui: &mut egui::Ui, probe: &mut Probe) {
    settings_shell(ui, probe, 2, |ui, probe| {
        matchmaker_card(ui, probe);
    });
}

fn matchmaker_card(ui: &mut egui::Ui, probe: &mut Probe) {
        // The Matchmaker card: Play's best-server switch, the preferred region as a ping
        // ceiling, and the servers on the skip list. It opens the Performance tab (the real
        // card sits at the top of it), which keeps it on screen at 900x700.
        settings_card(ui, probe, "settings.matchmaker", "Matchmaker", |ui, probe| {
            helper(
                ui,
                probe,
                "settings.matchmaker.about",
                "Ranked by ping, then free seats.",
                card(),
            );
            setting_row(
                ui,
                probe,
                "settings.matchmaker.enabled",
                "Use the best server when I press Play",
                "Off means every Play is a normal launch, exactly as before.",
                |ui, _probe| toggle_visual(ui, true),
            );
            setting_row(
                ui,
                probe,
                "settings.matchmaker.region",
                "Preferred region",
                "A server above this ping is not chosen.",
                |ui, _probe| segmented_visual(ui, &["Any", "Nearby", "Regional", "Far"], 1, 260.0),
            );
            // The skip list is a list, not a switch: it sits under its own heading instead of
            // beside a control, which also keeps the card short on a 900x700 window.
            helper(
                ui,
                probe,
                "settings.matchmaker.skipped",
                "Skipped servers (1) \u{00B7} Clear list",
                card(),
            );
        });
}

/// The Process priority card on its own: the three exact choices and the macOS refusal note,
/// at the top of the real Performance tab.
pub fn settings_priority(ui: &mut egui::Ui, probe: &mut Probe) {
    settings_shell(ui, probe, 2, |ui, probe| {
        priority_card(ui, probe);
    });
}

/// The Launcher shortcuts card on its own: the Extras tab's target, format and name fields
/// are long, so this keeps the layout check on one 900x700 window.
pub fn settings_shortcuts(ui: &mut egui::Ui, probe: &mut Probe) {
    settings_shell(ui, probe, 9, |ui, probe| {
        settings_card(
            ui,
            probe,
            "settings.shortcuts",
            "Launcher shortcuts",
            |ui, probe| {
                helper(
                    ui,
                    probe,
                    "settings.shortcuts.about",
                    "A normal .app or .command that opens CREBLOX, Roblox or one game. Roblox.app is never changed.",
                    card(),
                );
                setting_row(
                    ui,
                    probe,
                    "settings.shortcuts.opens",
                    "Opens",
                    "CREBLOX, Roblox, or one game by place ID.",
                    |ui, _probe| {
                        segmented_visual(ui, &["CREBLOX", "Roblox", "Game"], 0, 280.0)
                    },
                );
                setting_row(
                    ui,
                    probe,
                    "settings.shortcuts.format",
                    "Format",
                    ".app keeps a custom icon; .command is a plain script.",
                    |ui, _probe| segmented_visual(ui, &[".app", ".command"], 0, 200.0),
                );
                setting_row(
                    ui,
                    probe,
                    "settings.shortcuts.name",
                    "Name",
                    "Used for the file and the app's label.",
                    |ui, _probe| text_field_visual(ui, "CREBLOX", 200.0),
                );
                setting_row(
                    ui,
                    probe,
                    "settings.shortcuts.icon",
                    "Icon",
                    "PNG, JPEG or ICNS; converted on this Mac.",
                    |ui, _probe| text_field_visual(ui, "Choose an image", 200.0),
                );
                setting_row(
                    ui,
                    probe,
                    "settings.shortcuts.folder",
                    "Save to",
                    "The folder the shortcut is written to.",
                    |ui, _probe| text_field_visual(ui, "~/Desktop", 200.0),
                );
                ui.add_space(8.0);
                primary_button_visual(ui, "Create shortcut", 150.0);
            },
        );
    });
}

/// The Bloxstrap/Fishstrap import card on its own, at the top of the FastFlags tab.
pub fn settings_strap_import(ui: &mut egui::Ui, probe: &mut Probe) {
    settings_shell(ui, probe, 4, |ui, probe| {
        settings_card(
            ui,
            probe,
            "settings.strap",
            "Import from Bloxstrap or Fishstrap",
            |ui, probe| {
                helper(
                    ui,
                    probe,
                    "settings.strap.about",
                    "Reads a copied Bloxstrap/Fishstrap folder; nothing inside Roblox.app is written.",
                    card(),
                );
                setting_row(
                    ui,
                    probe,
                    "settings.strap.source",
                    "Source",
                    "Bloxstrap \u{00B7} 412 FastFlags \u{00B7} 37 new, 2 changed, 373 unchanged",
                    |ui, _probe| {
                        segmented_visual(ui, &["Folder", "Settings.json"], 0, 240.0)
                    },
                );
                setting_row(
                    ui,
                    probe,
                    "settings.strap.mapped",
                    "Mapped settings",
                    "FPS cap, FPS counter, MSAA, quality and Discord Rich Presence.",
                    |ui, _probe| text_field_visual(ui, "FPS cap 240 \u{00B7} Discord off", 200.0),
                );
                helper(
                    ui,
                    probe,
                    "settings.strap.skipped",
                    "Not transferable: Theme, Locale, Channel",
                    card(),
                );
                ui.add_space(8.0);
                primary_button_visual(ui, "Import 417", 140.0);
            },
        );
    });
}

fn priority_card(ui: &mut egui::Ui, probe: &mut Probe) {
    settings_card(ui, probe, "settings.priority", "Process priority", |ui, probe| {
        helper(
            ui,
            probe,
            "settings.priority.about",
            "Roblox runs above normal work; the exact nice value is applied, never a stand-in.",
            card(),
        );
        setting_row(
            ui,
            probe,
            "settings.priority.choice",
            "Priority",
            "Default / Above normal / High",
            |ui, _probe| {
                segmented_visual(ui, &["Default", "Above normal", "High"], 1, 340.0)
            },
        );
        helper(
            ui,
            probe,
            "settings.priority.note",
            "macOS needs an administrator to lower nice; a refusal is shown, not hidden.",
            card(),
        );
    });
}
