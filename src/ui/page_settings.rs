use crate::app::Creblox;
use crate::process_priority::ProcessPriority;
use crate::auth::{data_dir, save_settings, write_ids};
use crate::discord_rpc::{PresenceContext, PresenceOptions, render_game_activity};
use crate::fastflags::{
    LightingMode, RendererMode, export_effective_flags_json, format_flag_value,
    import_custom_flags_json, parse_flag_value, save_fastflags, sync_client_fastflags,
    sync_client_fastflags_user_only,
};
use crate::roblox_process::{
    apply_fps_setting, close_tray_roblox_processes, find_player, handler_status, register, restore,
};
use crate::theme::{
    BLUE, GREEN, ORANGE, Palette, RED, THEME_PRESETS, accent_color, apply_theme, card_frame,
    effective_dark_mode, is_dark_color, pal,
};
use crate::tray::set_startup;
use crate::types::{Action, BgMode, Msg, Settings, TextColorMode};
use crate::ui::icons::{Icon, paint as paint_icon};
use crate::ui::page_login::draw_login_marquee;
use crate::ui::update_card;
use crate::ui::widgets::*;
use crate::types::ServerRegion;
use crate::updater::{CREBLOX_RELEASES_URL, UpdateKind};
use eframe::egui::{self, Color32, CornerRadius, RichText, Sense};
use std::sync::atomic::Ordering;

/// Left-to-right order of the settings rail.
pub const SETTINGS_SECTIONS: [&str; 11] = [
    "Accounts",
    "Appearance",
    "Performance",
    "Overlay",
    "FastFlags",
    "Tray",
    "Discord",
    "Updates",
    "Logs",
    "Extras",
    "Assets",
];

/// One 1.5 px painter icon per rail row, in `SETTINGS_SECTIONS` order.
const SETTINGS_ICONS: [Icon; 11] = [
    Icon::Users,
    Icon::Star,
    Icon::Charts,
    Icon::Play,
    Icon::Sliders,
    Icon::Notifications,
    Icon::Party,
    Icon::Download,
    Icon::Terminal,
    Icon::Check,
    Icon::Download,
];

/// Bytes as a short human string for the cache readout: `912 B`, `41.2 KB`, `17.3 MB`.
/// One overlay panel: a real collapsing section so a long Overlay tab stays scannable.
/// `default_open` only seeds the first frame; the user's expand/collapse choice is kept
/// by egui after that.
fn overlay_section(
    ui: &mut egui::Ui,
    title: &str,
    default_open: bool,
    body: impl FnOnce(&mut egui::Ui),
) {
    egui::CollapsingHeader::new(egui::RichText::new(title).size(14.0).strong())
        .id_salt(title)
        .default_open(default_open)
        .show(ui, body);
}

fn cache_size(bytes: usize) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    let b = bytes as f64;
    if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// A compact live meter for the Settings performance card: label and tabular value on one
/// line, a high-contrast track underneath. Explicit child rects keep the value pinned to the
/// right without letting a layout child widen the card.
fn launcher_meter(
    ui: &mut egui::Ui,
    label: &str,
    value: String,
    ratio: f32,
    color: Color32,
    width: f32,
) {
    let p = pal(ui);
    ui.vertical(|ui| {
        ui.set_width(width);
        let (head, _) = ui.allocate_exact_size(egui::vec2(width, 15.0), Sense::hover());
        let mut left = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(egui::Rect::from_min_max(
                    head.min,
                    egui::pos2(head.right() - 92.0, head.bottom()),
                ))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        left.label(RichText::new(label).size(12.0).color(p.muted));
        let mut right = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(egui::Rect::from_min_max(
                    egui::pos2(head.right() - 92.0, head.top()),
                    head.right_bottom(),
                ))
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        right.label(
            RichText::new(value)
                .font(crate::theme::font_tabular(11.0))
                .color(p.text),
        );
        let (track, _) = ui.allocate_exact_size(egui::vec2(width, 7.0), Sense::hover());
        ui.painter()
            .rect_filled(track, CornerRadius::same(4), p.surface_bg);
        let fill = egui::Rect::from_min_size(
            track.min,
            egui::vec2(track.width() * ratio.clamp(0.0, 1.0), track.height()),
        );
        ui.painter().rect_filled(fill, CornerRadius::same(4), color);
    });
}

const DISCORD_TOKENS: [&str; 9] = [
    "{game}",
    "{username}",
    "{display_name}",
    "{place_id}",
    "{players}",
    "{region}",
    "{ping}",
    "{party_size}",
    "{party_max}",
];

/// Compact Discord-like profile card. All values come from the settings being edited right
/// now, so the preview follows every keystroke and toggle without a repaint timer.
fn discord_preview(ui: &mut egui::Ui, settings: &Settings) {
    let context = PresenceContext::sample();
    let options = PresenceOptions::from_settings(settings);
    let activity = render_game_activity(
        &context,
        &options,
        Some(1_700_000_000),
        "Murder Mystery 2",
        "Sydney, AU · 32 ms",
    );

    let bg = Color32::from_rgb(24, 25, 28);
    let elevated = Color32::from_rgb(43, 45, 49);
    let white = Color32::from_rgb(242, 243, 245);
    let muted = Color32::from_rgb(181, 186, 196);
    let green = Color32::from_rgb(87, 242, 135);

    egui::Frame::new()
        .fill(bg)
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().min(380.0));
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("DISCORD RICH PRESENCE")
                        .size(9.5)
                        .strong()
                        .color(muted),
                );
                ui.add_space(8.0);
                let (label, color) = if settings.discord_rpc_enabled {
                    ("LIVE PREVIEW", green)
                } else {
                    ("OFF", muted)
                };
                ui.label(RichText::new(label).size(9.5).strong().color(color));
            });
            ui.add_space(7.0);
            ui.horizontal_top(|ui| {
                if settings.discord_rpc_show_game_icon {
                    let (tile, _) = ui.allocate_exact_size(egui::vec2(56.0, 56.0), Sense::hover());
                    ui.painter().rect_filled(
                        tile,
                        CornerRadius::same(7),
                        Color32::from_rgb(88, 101, 242),
                    );
                    ui.painter().text(
                        tile.center(),
                        egui::Align2::CENTER_CENTER,
                        "MM2",
                        egui::FontId::proportional(14.0),
                        white,
                    );
                    ui.add_space(10.0);
                }
                ui.vertical(|ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&activity.details)
                                .size(14.5)
                                .strong()
                                .color(white),
                        )
                        .wrap(),
                    );
                    ui.add(
                        egui::Label::new(RichText::new(&activity.state).size(11.5).color(muted))
                            .wrap(),
                    );
                    if activity.start_epoch_secs > 0 {
                        ui.label(
                            RichText::new("01:24:32 elapsed")
                                .size(10.5)
                                .color(Color32::from_rgb(148, 155, 164)),
                        );
                    }
                    if activity.small_image.is_some() {
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            let (dot, _) =
                                ui.allocate_exact_size(egui::vec2(12.0, 12.0), Sense::hover());
                            ui.painter().circle_filled(
                                dot.center(),
                                6.0,
                                Color32::from_rgb(88, 101, 242),
                            );
                            ui.painter().text(
                                dot.center(),
                                egui::Align2::CENTER_CENTER,
                                "C",
                                egui::FontId::proportional(7.0),
                                white,
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(
                                        activity.small_text.as_deref().unwrap_or("CREBLOX"),
                                    )
                                    .size(9.5)
                                    .color(muted),
                                )
                                .wrap(),
                            );
                        });
                    }
                });
            });
            if !activity.buttons.is_empty() {
                ui.add_space(7.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for button in &activity.buttons {
                        egui::Frame::new()
                            .fill(elevated)
                            .corner_radius(4)
                            .inner_margin(egui::Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.label(RichText::new(&button.label).size(10.0).color(white));
                            });
                    }
                });
            }
        });
}

/// Text edits are live on every keystroke but only persisted when the field loses focus.
/// Returning both flags avoids rewriting `settings.json` on each key without making Discord
/// wait for Enter.
fn discord_changed_text(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut String,
    hint: &str,
) -> (bool, bool) {
    ui.label(RichText::new(label).size(12.0).strong());
    let response = ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(hint)
            .desired_width(ui.available_width()),
    );
    (response.changed(), response.lost_focus())
}

fn discord_template_field(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut String,
    hint: &str,
) -> (bool, bool) {
    ui.add_space(4.0);
    let (mut live, mut saved) = discord_changed_text(ui, label, value, hint);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for token in DISCORD_TOKENS {
            if ui
                .add(
                    egui::Button::new(RichText::new(token).size(9.5))
                        .frame(false)
                        .corner_radius(4),
                )
                .clicked()
            {
                value.push_str(token);
                live = true;
                saved = true;
            }
        }
    });
    (live, saved)
}

fn discord_message_controls(ui: &mut egui::Ui, settings: &mut Settings) -> (bool, bool) {
    let (mut live, mut saved) = discord_template_field(
        ui,
        "Custom Details (line 1)",
        &mut settings.discord_rpc_details,
        "e.g. Playing {game}",
    );
    let edit = discord_template_field(
        ui,
        "Custom State (line 2)",
        &mut settings.discord_rpc_state,
        "e.g. In {region} · {ping} ms",
    );
    live |= edit.0;
    saved |= edit.1;
    let edit = discord_changed_text(
        ui,
        "Idle text",
        &mut settings.discord_rpc_idle_text,
        "Browsing CREBLOX",
    );
    live |= edit.0;
    saved |= edit.1;
    (live, saved)
}

fn discord_display_controls(ui: &mut egui::Ui, settings: &mut Settings) -> (bool, bool) {
    let mut live = false;
    let mut saved = false;
    for changed in [
        toggle_switch(
            ui,
            &mut settings.discord_rpc_show_elapsed,
            "Elapsed session timer",
        )
        .changed(),
        toggle_switch(
            ui,
            &mut settings.discord_rpc_show_game_icon,
            "Game icon / thumbnail",
        )
        .changed(),
        toggle_switch(
            ui,
            &mut settings.discord_rpc_show_badge,
            "CREBLOX badge & tooltip",
        )
        .changed(),
    ] {
        live |= changed;
        saved |= changed;
    }
    if settings.discord_rpc_show_badge {
        let edit = discord_changed_text(
            ui,
            "Badge tooltip",
            &mut settings.discord_rpc_badge_text,
            "CREBLOX Launcher",
        );
        live |= edit.0;
        saved |= edit.1;
    }

    ui.add_space(4.0);
    let changed = toggle_switch(
        ui,
        &mut settings.discord_rpc_show_game_button,
        "\"View Game\" button",
    )
    .changed();
    live |= changed;
    saved |= changed;
    if settings.discord_rpc_show_game_button {
        let edit = discord_changed_text(
            ui,
            "Button label",
            &mut settings.discord_rpc_game_button_label,
            "View Game",
        );
        live |= edit.0;
        saved |= edit.1;
    }

    ui.add_space(4.0);
    let changed = toggle_switch(
        ui,
        &mut settings.discord_rpc_show_second_button,
        "Second button",
    )
    .changed();
    live |= changed;
    saved |= changed;
    if settings.discord_rpc_show_second_button {
        let edit = discord_changed_text(
            ui,
            "Second button label",
            &mut settings.discord_rpc_second_button_label,
            "Party Invite",
        );
        live |= edit.0;
        saved |= edit.1;
        let edit = discord_changed_text(
            ui,
            "Second button URL (optional)",
            &mut settings.discord_rpc_second_button_url,
            "https://…  blank uses the game page",
        );
        live |= edit.0;
        saved |= edit.1;
    }
    (live, saved)
}

impl Creblox {
    pub fn page_settings(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let p = pal(ui);
        ui.add_space(12.0);
        crate::theme::page_header(
            ui,
            crate::i18n::t(&self.settings.locale, "settings.title"),
        );
        ui.add_space(10.0);

        let mut section = (self.settings_section as usize).min(SETTINGS_SECTIONS.len() - 1);
        let locale = self.settings.locale.clone();
        let available = ui.available_width();
        // A fixed rail width keeps every category on one line. 170 px fits the longest
        // label ("Performance") plus its icon with room to spare, and the content column
        // still holds its 360 px minimum at the 900 px window floor.
        let rail_width = 170.0;
        let content_width = (available - rail_width - 16.0).clamp(360.0, 980.0);

        ui.horizontal_top(|ui| {
            // Left category rail: the page tree stays put while the cards on the right swap.
            card_frame(ui, 8).show(ui, |ui| {
                // `card_frame` inherits its parent's layout, and this rail sits inside a
                // horizontal page row. Without this explicit top-down child every category
                // is allocated side by side, which crushed all nine into one line.
                ui.vertical(|ui| {
                    ui.set_width(rail_width - 16.0);
                    ui.set_min_width(rail_width - 16.0);
                    ui.spacing_mut().item_spacing.y = 4.0;
                    for i in 0..SETTINGS_SECTIONS.len() {
                        let label = crate::i18n::section(&locale, i);
                        let active = section == i;
                        let (rect, resp) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 31.0),
                            Sense::click(),
                        );
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        if active {
                            ui.painter()
                                .rect_filled(rect, CornerRadius::same(8), p.selected_bg);
                            ui.painter().rect_filled(
                                egui::Rect::from_min_max(
                                    egui::pos2(rect.left() + 2.0, rect.center().y - 8.0),
                                    egui::pos2(rect.left() + 4.0, rect.center().y + 8.0),
                                ),
                                CornerRadius::same(2),
                                accent_color(ui),
                            );
                        } else if resp.hovered() {
                            ui.painter()
                                .rect_filled(rect, CornerRadius::same(8), p.hover_bg);
                        }
                        let icon_color = if active { accent_color(ui) } else { p.muted };
                        paint_icon(
                            ui.painter(),
                            egui::Rect::from_center_size(
                                egui::pos2(rect.left() + 16.0, rect.center().y),
                                egui::vec2(15.0, 15.0),
                            ),
                            SETTINGS_ICONS[i],
                            icon_color,
                        );
                        ui.painter().text(
                            egui::pos2(rect.left() + 35.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            label,
                            egui::FontId::proportional(12.0),
                            if active { p.text } else { p.muted },
                        );
                        if resp.clicked() {
                            section = i;
                            self.scroll_to_top = true;
                        }
                    }
                });
            });
            ui.add_space(16.0);

            ui.vertical(|ui| {
            ui.set_width(content_width);
            ui.set_max_width(content_width);

            // A newer build owns this settings.json: this build's keys are merged into it and
            // its own settings are kept, so say that here and not only in the log.
            if let Some(version) = crate::auth::newer_settings_file() {
                card_frame(ui, 12).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(format!("Settings file from a newer CREBLOX (v{version})"))
                            .size(13.0)
                            .strong()
                            .color(crate::theme::warning_ink(ui.visuals().dark_mode)),
                    );
                    ui.add_space(2.0);
                    small_text(
                        ui,
                        "Changes you make here are saved into it; its other settings are left \
                         untouched."
                            .to_string(),
                    );
                });
                ui.add_space(10.0);
            }

            ui.add_space(12.0);

            if section == 0 {
            // Accounts card
            card_frame(ui, 18).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Accounts").size(17.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("+ Add account").clicked() {
                            acts.push(Action::AddAccount);
                        }
                        if self.cookie.is_some() {
                            if ui.button("Sign out").clicked() {
                                self.sign_out();
                            }
                            if ui.button("Refresh").clicked() {
                                self.sync_auth_session(true);
                                self.status = "Refreshing profile & friends...".to_string();
                            }
                        }
                    });
                });
                ui.add_space(6.0);

                if !self.saved_accounts.is_empty() {
                    let active_id = self.me.as_ref().map(|m| m.user.id);
                    let saved = self.saved_accounts.clone();
                    for acc in &saved {
                        let is_active = active_id == Some(acc.id)
                            || self.cookie.as_deref() == Some(acc.cookie.as_str());
                        egui::Frame::new()
                            .fill(if is_active {
                                p.selected_bg.gamma_multiply(0.35)
                            } else {
                                p.surface_bg
                            })
                            .stroke(egui::Stroke::new(1.0, p.border))
                            .corner_radius(8)
                            .inner_margin(egui::Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    // The headshot is a downloaded texture, so a fresh
                                    // account (or one whose image is still in flight) used
                                    // to show a blank black disc. Fall back to a coloured
                                    // initial badge until the real picture is available.
                                    let headshot = acc.headshot.trim();
                                    if !headshot.is_empty()
                                        && thumb_texture(ui.ctx(), headshot).is_some()
                                    {
                                        let _ = thumb_styled(
                                            ui,
                                            Some(&acc.headshot),
                                            egui::vec2(28.0, 28.0),
                                            14,
                                            true,
                                        );
                                    } else {
                                        let (avatar_rect, _) = ui.allocate_exact_size(
                                            egui::vec2(28.0, 28.0),
                                            Sense::hover(),
                                        );
                                        let badge = if is_active {
                                            accent_color(ui)
                                        } else {
                                            crate::theme::BLUE
                                        };
                                        ui.painter().circle_filled(
                                            avatar_rect.center(),
                                            14.0,
                                            badge.gamma_multiply(0.22),
                                        );
                                        ui.painter().circle_stroke(
                                            avatar_rect.center(),
                                            13.5,
                                            egui::Stroke::new(1.0, badge.gamma_multiply(0.65)),
                                        );
                                        let initial = acc
                                            .display
                                            .trim()
                                            .chars()
                                            .next()
                                            .unwrap_or('?')
                                            .to_uppercase()
                                            .to_string();
                                        ui.painter().text(
                                            avatar_rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            initial,
                                            egui::FontId::new(
                                                12.0,
                                                egui::FontFamily::Name("Bold".into()),
                                            ),
                                            p.text,
                                        );
                                    }
                                    ui.add_space(4.0);
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 0.0;
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(&acc.display).size(13.0).strong());
                                            if acc.verified {
                                                verified_badge_tip(ui, 12.5, "Verified Account");
                                            }
                                            if is_active {
                                                ui.label(RichText::new("• Active").size(11.5).color(crate::theme::text_ink(ui, GREEN)));
                                            }
                                        });
                                        small_text(ui, format!("@{}", acc.name));
                                    });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.button(RichText::new("Remove").size(11.5).color(crate::theme::text_ink(ui, RED))).clicked() {
                                                acts.push(Action::RemoveAccount(acc.id));
                                            }
                                            if !is_active && ui.button("Switch").clicked() {
                                                acts.push(Action::SwitchAccount(acc.id));
                                            }
                                        },
                                    );
                                });
                            });
                        ui.add_space(5.0);
                    }
                } else if self.cookie.is_none() {
                    ui.label(RichText::new("Not signed in.").color(p.muted));
                    ui.add_space(6.0);
                    if ui.button("Sign in with Quick Login").clicked() {
                        acts.push(Action::StartQuickLogin);
                    }
                }
            });

            }

            ui.add_space(12.0);

            // CREBLOX Self-Updater card
            if section == 7 {
                self.settings_updates_card(ui, acts);
            }

            ui.add_space(12.0);

            // Theme & Background card
            if section == 1 {
                self.settings_theme_card(ui);
            }

            ui.add_space(12.0);

            // Matchmaker: where Play goes when "best server" is on. First in the tab, so
            // the switch that changes what Play does is what you see first.
            if section == 2 {
                self.settings_matchmaker_card(ui);
                ui.add_space(12.0);
                self.settings_priority_card(ui);
                ui.add_space(12.0);
            }

            // Roblox Client & Performance card
            if section == 2 {
            card_frame(ui, 18).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Roblox Client & Performance").size(17.0).strong());
                ui.add_space(8.0);
                let prev_fps = self.settings.target_fps;
                let fps_label = |fps: Option<u32>| match fps {
                    None => "Default".to_string(),
                    Some(999) => "999 FPS (Unlimited)".to_string(),
                    Some(n) => format!("{n} FPS"),
                };
                ui.horizontal(|ui| {
                    ui.label("Target FPS limit:");
                    egui::ComboBox::from_id_salt("target_fps")
                        .selected_text(fps_label(self.settings.target_fps))
                        .show_ui(ui, |ui| {
                            for opt in [None, Some(60), Some(120), Some(144), Some(240), Some(999)] {
                                ui.selectable_value(&mut self.settings.target_fps, opt, fps_label(opt));
                            }
                        });
                });
                if self.settings.target_fps != prev_fps {
                    save_settings(&self.settings);
                    self.player_path = find_player();
                    self.status = match apply_fps_setting(self.settings.target_fps) {
                        Ok(()) => format!("Target FPS set to {}", fps_label(self.settings.target_fps)),
                        Err(e) => format!("Saved preference, but {e}"),
                    };
                }
                ui.add_space(4.0);
                small_text(
                    ui,
                    "Writes DFIntTaskSchedulerTargetFps to Roblox's ClientAppSettings.json (applied on launch)."
                        .to_string(),
                );

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(10.0);

                // CREBLOX app RAM allocation & CPU limiter controls (also adjustable from left performance dock)
                let p = pal(ui);
                let accent = accent_color(ui);
                let accent_fg = if is_dark_color([accent.r(), accent.g(), accent.b()]) {
                    Color32::WHITE
                } else {
                    Color32::from_rgb(16, 19, 26)
                };
                let mut limits_changed = false;
                let mut trim_now = false;

                // Live meters sit directly above the limit controls they describe. RAM is
                // the real process reading; CPU is the cap this launcher is currently held to.
                ui.label(RichText::new("Live launcher usage").size(13.0).strong());
                ui.add_space(5.0);
                let ram_now = crate::telemetry::current_process_ram_mb().unwrap_or(0.0);
                let ram_limit = self.settings.ram_limit_mb.unwrap_or(192);
                let cpu_cap = self.settings.cpu_limit_pct.unwrap_or(100);
                let meter_w = ((ui.available_width() - 22.0) / 2.0).max(120.0);
                ui.horizontal(|ui| {
                    launcher_meter(
                        ui,
                        "RAM",
                        format!("{ram_now:.0} / {ram_limit} MB"),
                        ram_now / ram_limit.max(1) as f32,
                        GREEN,
                        meter_w,
                    );
                    ui.add_space(22.0);
                    launcher_meter(
                        ui,
                        "CPU cap",
                        if cpu_cap >= 100 {
                            "Unlimited".to_string()
                        } else {
                            format!("{cpu_cap}%")
                        },
                        cpu_cap as f32 / 100.0,
                        BLUE,
                        meter_w,
                    );
                });
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    ui.label("Launcher RAM limit:");
                    let cur_txt = self
                        .settings
                        .ram_limit_mb
                        .map(|mb| format!("{mb} MB"))
                        .unwrap_or_else(|| "Auto".to_string());
                    ui.label(
                        RichText::new(cur_txt)
                            .strong()
                            .color(crate::theme::text_ink(ui, accent)),
                    );
                    if let Some(used_mb) = crate::telemetry::current_process_ram_mb() {
                        ui.label(
                            RichText::new(format!("(currently {used_mb:.0} MB)"))
                                .size(12.0)
                                .color(p.muted),
                        );
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    for (opt, lbl) in [
                        (None, "Auto"),
                        (Some(192), "192 MB"),
                        (Some(256), "256 MB"),
                        (Some(512), "512 MB"),
                        (Some(1024), "1024 MB"),
                    ] {
                        let sel = self.settings.ram_limit_mb == opt;
                        let btn = egui::Button::new(
                            RichText::new(lbl)
                                .size(12.0)
                                .strong()
                                .color(if sel { accent_fg } else { p.text }),
                        )
                        .fill(if sel { accent } else { p.surface_bg })
                        .corner_radius(7);
                        if ui.add(btn).clicked() && !sel {
                            self.settings.ram_limit_mb = opt;
                            limits_changed = true;
                        }
                    }
                    let mut mb_val = self.settings.ram_limit_mb.unwrap_or(512) as f32;
                    if ui
                        .add(
                            egui::Slider::new(&mut mb_val, 128.0..=2048.0)
                                .step_by(32.0)
                                .suffix(" MB"),
                        )
                        .changed()
                    {
                        self.settings.ram_limit_mb = Some((mb_val.round() as u32).clamp(128, 2048));
                        limits_changed = true;
                    }
                    if ui.button("Trim RAM Now").clicked() {
                        trim_now = true;
                    }
                });

                // The launcher's own caches, in the same bytes the budget trims. Tucking the
                // window into the tray flushes them, so this is where that can be confirmed.
                ui.add_space(6.0);
                let usage = self.ram_usage();
                ui.horizontal_wrapped(|ui| {
                    ui.label("Image caches:");
                    ui.label(
                        RichText::new(format!(
                            "{} / {} MB",
                            cache_size(usage.total()),
                            crate::ram_budget::total_cap_bytes() / (1024 * 1024)
                        ))
                        .strong()
                        .color(crate::theme::text_ink(ui, accent)),
                    );
                    let note = if crate::window_lifecycle::hidden_to_tray() {
                        "tucked into the tray, caches flushed".to_string()
                    } else {
                        format!(
                            "{} textures · {} waiting · {} video · {} avatar · {} profiles",
                            cache_size(usage.thumbnail_textures),
                            cache_size(usage.pending_images),
                            cache_size(usage.video_frames),
                            cache_size(usage.avatar_scene),
                            cache_size(usage.profile),
                        )
                    };
                    ui.label(RichText::new(note).size(12.0).color(p.muted));
                    // The process total includes eframe's own image loader, the driver and
                    // the overlay, so the two numbers together say where the RAM went.
                    if let Some(rss) = crate::telemetry::current_process_ram_mb() {
                        ui.label(
                            RichText::new(format!("· process {rss:.0} MB"))
                                .size(12.0)
                                .color(p.muted),
                        );
                    }
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label("Launcher CPU limit:");
                    let cur_txt = self
                        .settings
                        .cpu_limit_pct
                        .map(|pct| format!("{pct}%"))
                        .unwrap_or_else(|| "Unlimited".to_string());
                    ui.label(
                        RichText::new(cur_txt)
                            .strong()
                            .color(crate::theme::text_ink(ui, accent)),
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    for (opt, lbl) in [
                        (None, "Unlimited"),
                        (Some(25), "25%"),
                        (Some(50), "50%"),
                        (Some(75), "75%"),
                    ] {
                        let sel = self.settings.cpu_limit_pct == opt;
                        let btn = egui::Button::new(
                            RichText::new(lbl)
                                .size(12.0)
                                .strong()
                                .color(if sel { accent_fg } else { p.text }),
                        )
                        .fill(if sel { accent } else { p.surface_bg })
                        .corner_radius(7);
                        if ui.add(btn).clicked() && !sel {
                            self.settings.cpu_limit_pct = opt;
                            limits_changed = true;
                        }
                    }
                    let mut cpu_val = self.settings.cpu_limit_pct.unwrap_or(100) as f32;
                    if ui
                        .add(
                            egui::Slider::new(&mut cpu_val, 15.0..=100.0)
                                .step_by(5.0)
                                .suffix("%"),
                        )
                        .changed()
                    {
                        let v = cpu_val.round() as u8;
                        self.settings.cpu_limit_pct = if v >= 100 { None } else { Some(v.clamp(10, 95)) };
                        limits_changed = true;
                    }
                });
                small_text(
                    ui,
                    "Caps only the launcher itself (also quick-tweakable from the bottom-left performance dock); Roblox games stay uncapped."
                        .to_string(),
                );
                if limits_changed {
                    save_settings(&self.settings);
                }
                if limits_changed || trim_now {
                    self.apply_runtime_resource_limits(trim_now);
                }

                ui.add_space(10.0);
                ui.add_space(10.0);
                let prev_multi = self.settings.multi_instance;
                toggle_switch(
                    ui,
                    &mut self.settings.multi_instance,
                    "Allow multiple Roblox instances (two accounts at once)",
                );
                if self.settings.multi_instance != prev_multi {
                    save_settings(&self.settings);
                    self.status = if self.settings.multi_instance {
                        "Multi-instance on: every Play starts a separate Roblox copy.".to_string()
                    } else {
                        "Multi-instance off: Play reuses the running Roblox app.".to_string()
                    };
                }
                small_text(
                    ui,
                    "macOS: launches Roblox with `open -n` so a second account gets its own copy. While this is on, the launcher never auto-closes Roblox processes, so one instance cannot kill the other."
                        .to_string(),
                );

                ui.add_space(10.0);
                let prev_auto_close = self.settings.auto_close_roblox;
                toggle_switch(
                    ui,
                    &mut self.settings.auto_close_roblox,
                    "Auto-close Roblox app after leaving a game (also closes Roblox tray)",
                );
                if self.settings.auto_close_roblox != prev_auto_close {
                    save_settings(&self.settings);
                    self.auto_close_flag
                        .store(self.settings.auto_close_roblox, Ordering::Relaxed);
                    if self.settings.auto_close_roblox {
                        close_tray_roblox_processes();
                        self.status = "Auto-close Roblox app enabled.".to_string();
                    } else {
                        self.status = "Auto-close Roblox app disabled.".to_string();
                    }
                }
                small_text(
                    ui,
                    "Closes the Roblox desktop/tray app after leaving a game. Active only while the launcher is running - closing it stops it completely so the official Roblox app runs normally."
                        .to_string(),
                );

                ui.add_space(10.0);
                if let Some(path) = &self.player_path.clone() {
                    if cfg!(target_os = "macos") {
                        // Report the bundle that was actually found (it may live in
                        // ~/Applications or a versioned folder), not the default path.
                        let shown = path
                            .parent()
                            .and_then(|p| p.parent())
                            .and_then(|p| p.parent())
                            .filter(|p| p.extension().is_some_and(|e| e == "app"))
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|| path.display().to_string());
                        ui.label(format!("Detected Roblox install: {shown}"));
                    } else {
                        let ver = path
                            .parent()
                            .and_then(|d| d.file_name())
                            .and_then(|n| n.to_str())
                            .unwrap_or("Unknown");
                        ui.label(format!("Detected Roblox version: {ver}"));
                    }
                    small_text(ui, path.display().to_string());
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("Open Roblox folder").clicked() {
                            if let Some(dir) = path.parent() {
                                let _ = open::that(dir);
                            }
                        }
                        if ui.button("Re-scan").clicked() {
                            self.player_path = find_player();
                            self.status = "Checked Roblox installation".to_string();
                        }
                        if ui.button("Check Update").clicked() {
                            self.check_updates(true);
                        }
                    });
                } else {
                    ui.colored_label(
                        crate::theme::text_ink(ui, ORANGE),
                        format!(
                            "{} was not found. Install Roblox once from roblox.com first.",
                            crate::platform::player_label()
                        ),
                    );
                    ui.add_space(4.0);
                    if ui.button("Re-scan").clicked() {
                        self.player_path = find_player();
                    }
                }
            });

            }

            ui.add_space(12.0);

            // Discord Rich Presence card
            if section == 6 {
                self.settings_discord_card(ui);
            }

            ui.add_space(12.0);

            // System Tray & Startup card
            if section == 5 {
                self.settings_tray_startup_card(ui);
            }

            ui.add_space(12.0);

            // Animations & performance card
            if section == 2 {
                self.settings_animations_card(ui);
            }

            ui.add_space(12.0);

            // In-game overlay & launch behaviour card
            if section == 3 {
                self.settings_game_overlay_card(ui);
            }

            ui.add_space(12.0);

            // Built-in FastFlags card
            if section == 4 {
                self.strap_import_card(ui);
                self.settings_fastflags_card(ui);
            }

            ui.add_space(12.0);

            // Advanced collapsible section (Roblox Links + Data & Cache)
            if section == 7 {
                self.settings_advanced_card(ui);
            }

            ui.add_space(12.0);

            // Logs: everything the app writes, readable and copyable in place.
            if section == 8 {
                self.settings_logs_card(ui);
            }

            if section == 9 {
                self.settings_extras_card(ui);
            }

            // Assets: the guarded path for content overrides. Reading the bundle starts on
            // the first frame the section is open, off the UI thread.
            if section == 10 {
                if !self.assets.loaded && !self.assets.busy {
                    self.refresh_bundle_state();
                }
                if !self.assets.proxy_loaded {
                    self.assets.proxy_loaded = true;
                    if self.settings.proxy_enabled {
                        self.proxy_apply();
                    } else {
                        self.refresh_proxy_status(true);
                    }
                } else {
                    self.refresh_proxy_status(false);
                }
                self.settings_assets_card(ui);
            }
            });
        });
        if self.settings_section as usize != section {
            self.settings_section = section as u8;
        }
        ui.add_space(crate::theme::SPACE_8);
    }

    /// Matchmaker ("best server at launch"): the on/off switch, the preferred region as a
    /// ping ceiling, and the servers the player has told it to avoid.
    fn settings_matchmaker_card(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        let mut save_changed = false;
        card_frame(ui, 18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Matchmaker").size(17.0).strong());
            small_text(
                ui,
                "Play lists the place's public servers, ranks them by ping and free seats, \
                 and joins the best one. If no server qualifies it launches normally and says \
                 why. Best-server launches can be asked for from the game page at any time."
                    .to_string(),
            );
            ui.add_space(8.0);
            // The shipping switch row: one control with its own label and a full-width
            // click target, the same as every other toggle in Settings.
            save_changed |= crate::ui::controls::toggle_switch(
                ui,
                &mut self.settings.matchmaker_enabled,
                "Use the best server when I press Play",
            )
            .clicked();

            ui.add_space(10.0);
            ui.label(RichText::new("Preferred region").size(13.0).strong());
            small_text(
                ui,
                "Roblox does not publish a server's datacenter, so a region here is a ping \
                 ceiling: a server that reports a higher ping (or none) is not chosen."
                    .to_string(),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let current = ServerRegion::from_cap(self.settings.matchmaker_max_ping);
                for region in ServerRegion::ALL {
                    let selected = current == region;
                    let pill = egui::Button::new(
                        RichText::new(region.label())
                            .size(12.0)
                            .color(if selected { Color32::WHITE } else { p.text }),
                    )
                    .fill(if selected {
                        crate::theme::GREEN
                    } else {
                        p.card_bg
                    })
                    .stroke(egui::Stroke::new(1.0, p.border))
                    .corner_radius(8)
                    .min_size(egui::vec2(0.0, 26.0));
                    if ui
                        .add(pill)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                        && !selected
                    {
                        self.settings.matchmaker_max_ping = region.cap_ms();
                        save_changed = true;
                    }
                }
            });

            ui.add_space(10.0);
            let skipped = self.settings.matchmaker_skip.len();
            ui.horizontal(|ui| {
                ui.label(RichText::new("Skipped servers").size(13.0).strong());
                ui.label(
                    RichText::new(format!("{skipped}"))
                        .size(12.0)
                        .color(p.muted),
                );
                if skipped > 0 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.link(RichText::new("Clear list").size(12.0)).clicked() {
                            self.settings.matchmaker_skip.clear();
                            save_changed = true;
                        }
                    });
                }
            });
            small_text(
                ui,
                if skipped == 0 {
                    "No servers skipped. Add one from the Servers tab of any game page."
                        .to_string()
                } else {
                    "These servers are never chosen by the Matchmaker, even when they rank best."
                        .to_string()
                },
            );
            // Show a few, never the whole list: it is bounded at 64 and this card must stay
            // small on the 2012 machine.
            for id in self.settings.matchmaker_skip.iter().take(4) {
                small_text(ui, format!("\u{2022} {id}"));
            }
            if skipped > 4 {
                small_text(ui, format!("\u{2026} and {} more", skipped - 4));
            }
        });
        if save_changed {
            save_settings(&self.settings);
        }
    }

    /// Scheduling priority for the Roblox game process: three exact nice values, applied by
    /// the watcher as soon as it sees the process. macOS refuses a negative nice value for a
    /// user-owned process; that refusal is shown rather than quietly downgraded.
    fn settings_priority_card(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        let mut pick = None;
        card_frame(ui, 18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Process priority").size(17.0).strong());
            small_text(
                ui,
                "Asks the system to schedule the Roblox game process above normal work. \
                 The chosen nice value is applied to every Roblox process, including a second \
                 copy from multi-instance, and is never quietly replaced with a different one."
                    .to_string(),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for choice in ProcessPriority::ALL {
                    let selected = self.settings.roblox_priority == choice;
                    let pill = egui::Button::new(
                        RichText::new(choice.label())
                            .size(12.0)
                            .color(if selected { Color32::WHITE } else { p.text }),
                    )
                    .fill(if selected { GREEN } else { p.card_bg })
                    .stroke(egui::Stroke::new(1.0, p.border))
                    .corner_radius(8)
                    .min_size(egui::vec2(0.0, 26.0));
                    let resp = ui
                        .add(pill)
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.clicked() && !selected {
                        pick = Some(choice);
                    }
                    resp.on_hover_text(choice.detail());
                }
            });
            ui.add_space(6.0);
            small_text(
                ui,
                "Above normal and High lower the process's nice value. macOS only allows an \
                 administrator to do that, so a normal user sees the refusal in the status \
                 line and a notification; the game is not silently left on another priority."
                    .to_string(),
            );
        });
        if let Some(choice) = pick {
            self.set_roblox_priority(choice);
        }
    }

    fn settings_discord_card(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        let rpc_status = self.discord_rpc.status();
        let mut live_changed = false;
        let mut save_changed = false;

        card_frame(ui, 18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Discord Rich Presence").size(17.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (badge_txt, badge_col) = if !self.settings.discord_rpc_enabled {
                        ("Disabled", p.muted)
                    } else if rpc_status.connected {
                        ("Connected", GREEN)
                    } else {
                        ("Waiting for Discord", ORANGE)
                    };
                    egui::Frame::new()
                        .fill(p.surface_bg)
                        .stroke(egui::Stroke::new(1.0, badge_col.gamma_multiply(0.55)))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(badge_txt)
                                    .size(11.5)
                                    .strong()
                                    .color(crate::theme::text_ink(ui, badge_col)),
                            );
                        });
                });
            });
            ui.add_space(8.0);
            discord_preview(ui, &self.settings);
            ui.add_space(10.0);

            if toggle_switch(
                ui,
                &mut self.settings.discord_rpc_enabled,
                "Enable Discord Rich Presence",
            )
            .changed()
            {
                live_changed = true;
                save_changed = true;
            }

            if self.settings.discord_rpc_enabled {
                ui.add_space(4.0);
                if toggle_switch(
                    ui,
                    &mut self.settings.discord_rpc_show_idle,
                    "Show idle presence when not in a game",
                )
                .changed()
                {
                    live_changed = true;
                    save_changed = true;
                }

                ui.add_space(6.0);
                let settings = &mut self.settings;
                let (left_live, left_saved) = if ui.available_width() >= 560.0 {
                    let mut edits = (false, false);
                    ui.columns(2, |columns| {
                        let left = discord_message_controls(&mut columns[0], settings);
                        let right = discord_display_controls(&mut columns[1], settings);
                        edits = (left.0 || right.0, left.1 || right.1);
                    });
                    edits
                } else {
                    let left = discord_message_controls(ui, settings);
                    ui.add_space(6.0);
                    let right = discord_display_controls(ui, settings);
                    (left.0 || right.0, left.1 || right.1)
                };
                live_changed |= left_live;
                save_changed |= left_saved;

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label("Application ID (optional):");
                    let edit = egui::TextEdit::singleline(&mut self.settings.discord_rpc_app_id)
                        .hint_text(format!(
                            "Default ({})",
                            crate::discord_rpc::DEFAULT_DISCORD_APP_ID
                        ))
                        .desired_width(210.0);
                    if ui.add(edit).lost_focus() {
                        let trimmed = self.settings.discord_rpc_app_id.trim().to_string();
                        if self.settings.discord_rpc_app_id != trimmed {
                            self.settings.discord_rpc_app_id = trimmed;
                        }
                        live_changed = true;
                        save_changed = true;
                    }
                    if !self.settings.discord_rpc_app_id.trim().is_empty()
                        && ui.button("Use Default").clicked()
                    {
                        self.settings.discord_rpc_app_id.clear();
                        live_changed = true;
                        save_changed = true;
                    }
                });
                ui.add_space(4.0);
                small_text(
                    ui,
                    "Templates support the token chips above. Unknown values disappear cleanly, so `{region} · {ping} ms` still reads well before a server is located. Edits go live in Discord as you type; settings are saved when you click away or press Enter."
                        .to_string(),
                );
                if !rpc_status.status_text.is_empty() {
                    ui.add_space(2.0);
                    small_text(ui, format!("Status: {}", rpc_status.status_text));
                }
            } else {
                ui.add_space(4.0);
                small_text(
                    ui,
                    "Discord Rich Presence is off. The sender is asleep and sends no IPC frames. Enable it to use the preview's status in Discord."
                        .to_string(),
                );
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Reset to Defaults").clicked() {
                    self.settings.reset_discord_presence();
                    live_changed = true;
                    save_changed = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !rpc_status.connected && self.settings.discord_rpc_enabled {
                        ui.label(
                            RichText::new("IPC sleeps until Discord is running")
                                .size(10.5)
                                .color(p.muted),
                        );
                    }
                });
            });
        });

        if save_changed {
            save_settings(&self.settings);
        }
        if live_changed {
            self.sync_discord_presence();
        }
    }

    fn settings_tray_startup_card(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        let mut save_needed = false;

        card_frame(ui, 18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(crate::platform::tray_card_title())
                        .size(17.0)
                        .strong(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (badge_txt, badge_col) =
                        match (self.settings.tray_enabled, self.settings.start_with_windows) {
                            (true, true) => ("Tray & Startup On", GREEN),
                            (true, false) => ("Tray Active", GREEN),
                            (false, true) => ("Startup On", ORANGE),
                            (false, false) => ("Standard Window", p.muted),
                        };
                    egui::Frame::new()
                        .fill(p.surface_bg)
                        .stroke(egui::Stroke::new(1.0, badge_col.gamma_multiply(0.55)))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(badge_txt)
                                    .size(11.5)
                                    .strong()
                                    .color(crate::theme::text_ink(ui, badge_col)),
                            );
                        });
                });
            });
            ui.add_space(8.0);

            let prev_tray = self.settings.tray_enabled;
            if toggle_switch(
                ui,
                &mut self.settings.tray_enabled,
                &format!(
                    "Keep the launcher icon in the {} ({})",
                    crate::platform::tray_label(),
                    crate::platform::os_name()
                ),
            )
            .changed()
            {
                save_needed = true;
                self.status = if self.settings.tray_enabled {
                    format!("{} mode enabled.", crate::platform::tray_label_titlecase())
                } else {
                    format!("{} mode disabled.", crate::platform::tray_label_titlecase())
                };
            }

            ui.indent("tray_sub_options", |ui| {
                ui.add_enabled_ui(self.settings.tray_enabled, |ui| {
                    // macOS: the red button quits CREBLOX like any other app, so there is no
                    // "minimize on close" to offer there (`window_lifecycle`).
                    if !cfg!(target_os = "macos")
                        && toggle_switch(
                            ui,
                            &mut self.settings.tray_minimize_on_close,
                            &format!(
                                "Minimize to the {} when clicking Close (X)",
                                crate::platform::tray_label()
                            ),
                        )
                        .changed()
                    {
                        save_needed = true;
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.button("Minimize now").clicked() {
                            let show_tip = !self.tray_minimize_balloon_shown;
                            self.tray_minimize_balloon_shown = true;
                            self.hide_to_tray(&ui.ctx().clone(), show_tip);
                        }
                        if ui
                            .button(RichText::new("Quit Launcher").color(crate::theme::text_ink(ui, RED)))
                            .clicked()
                        {
                            self.quit_app();
                        }
                    });
                });
            });
            if prev_tray != self.settings.tray_enabled {
                self.sync_tray_state();
            }

            ui.add_space(10.0);

            // One switch for every periodic background refresh. Off means the lists and counts
            // only move when the user loads a page, changes a tab or filter, or asks for a
            // refresh: no timer re-fetches anything.
            let mut auto_refresh = self.settings.auto_refresh;
            if toggle_switch(ui, &mut auto_refresh, "Automatic background refresh").changed() {
                self.settings.auto_refresh = auto_refresh;
                save_needed = true;
                self.status = if auto_refresh {
                    "Automatic background refresh on.".to_string()
                } else {
                    "Automatic background refresh off: lists only change when you ask."
                        .to_string()
                };
            }
            ui.label(
                RichText::new(
                    "Silently update game lists, player counts, and friends activity in the background",
                )
                .size(12.0)
                .color(p.muted),
            );
            ui.add_space(10.0);

            let mut startup_enabled = self.settings.start_with_windows;
            if toggle_switch(
                ui,
                &mut startup_enabled,
                &format!(
                    "Start the launcher automatically with {}",
                    crate::platform::os_name()
                ),
            )
            .changed()
            {
                match set_startup(startup_enabled, self.settings.start_minimized_to_tray) {
                    Ok(()) => {
                        self.settings.start_with_windows = startup_enabled;
                        self.startup_err = None;
                        save_needed = true;
                        self.status = if startup_enabled {
                            "Enabled start at login.".to_string()
                        } else {
                            "Disabled start at login.".to_string()
                        };
                    }
                    Err(e) => {
                        self.startup_err = Some(e);
                    }
                }
            }

            ui.indent("startup_sub_options", |ui| {
                ui.add_enabled_ui(self.settings.start_with_windows, |ui| {
                    if toggle_switch(
                        ui,
                        &mut self.settings.start_minimized_to_tray,
                        &format!(
                            "Start minimized to the {} on boot (--tray)",
                            crate::platform::tray_label()
                        ),
                    )
                    .changed()
                    {
                        match set_startup(true, self.settings.start_minimized_to_tray) {
                            Ok(()) => {
                                self.startup_err = None;
                                save_needed = true;
                            }
                            Err(e) => {
                                self.startup_err = Some(e);
                            }
                        }
                    }
                });
            });

            ui.add_space(4.0);
            small_text(ui, crate::platform::tray_help_text().to_string());
            if let Some(err) = &self.startup_err {
                ui.add_space(4.0);
                ui.label(RichText::new(err).size(12.0).color(crate::theme::text_ink(ui, RED)));
            }
        });

        if save_needed {
            save_settings(&self.settings);
            self.sync_tray_state();
        }
    }

    fn settings_animations_card(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        card_frame(ui, 18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Animations & Performance")
                    .size(17.0)
                    .strong(),
            );
            ui.add_space(6.0);
            let master = self.settings.animations_enabled;
            changed |= toggle_switch(ui, &mut self.settings.animations_enabled, "All animations")
                .on_hover_text(
                    "Master switch: off means no fades, no slides and no moving UI at all.",
                )
                .changed();
            ui.add_enabled_ui(master, |ui| {
                ui.indent("anim_details", |ui| {
                    changed |= toggle_switch(
                        ui,
                        &mut self.settings.hover_animations,
                        "Hover fades, rings and the sliding nav bar",
                    )
                    .changed();
                    changed |= toggle_switch(
                        ui,
                        &mut self.settings.animated_backgrounds,
                        "Animated backgrounds (login backdrop, appearance previews)",
                    )
                    .changed();
                    changed |= toggle_switch(
                        ui,
                        &mut self.settings.video_previews,
                        "Game preview videos on hover (uses extra RAM, CPU and data)",
                    )
                    .changed();
                });
            });
            ui.add_space(4.0);
            if master && ui.button("Turn every animation off").clicked() {
                self.settings.animations_enabled = false;
                self.settings.hover_animations = false;
                self.settings.animated_backgrounds = false;
                changed = true;
            }
            small_text(
                ui,
                "Turning these off makes the launcher lighter and calmer; nothing else changes."
                    .to_string(),
            );
        });
        if changed {
            save_settings(&self.settings);
            apply_theme(ui.ctx(), &self.settings);
        }
    }

    fn settings_game_overlay_card(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        card_frame(ui, 18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("In-Game Overlay & Launch Behavior").size(17.0).strong());
            ui.add_space(6.0);

            overlay_section(
                ui,
                "Server popup",
                self.settings.overlay_enabled,
                |ui| {
            changed |= ui
                .checkbox(
                    &mut self.settings.overlay_enabled,
                    "Show server region popup on top of the Roblox game",
                )
                .changed();
            ui.add_enabled_ui(self.settings.overlay_enabled, |ui| {
                ui.indent("overlay_options", |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Position:");
                        let labels = ["Top left", "Top right", "Bottom left", "Bottom right"];
                        let cur = self.settings.overlay_corner.min(3) as usize;
                        egui::ComboBox::from_id_salt("overlay_corner")
                            .selected_text(labels[cur])
                            .show_ui(ui, |ui| {
                                for (i, label) in labels.iter().enumerate() {
                                    if ui
                                        .selectable_label(cur == i, *label)
                                        .clicked()
                                    {
                                        self.settings.overlay_corner = i as u8;
                                        changed = true;
                                    }
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        ui.label("Visible for:");
                        let mut secs = self.settings.overlay_duration_secs as i32;
                        let resp = ui.add(
                            // The formatter already carries the unit; a suffix here would
                            // paint "10 s s".
                            egui::Slider::new(&mut secs, 0..=60).custom_formatter(|v, _| {
                                if v < 0.5 {
                                    "until game closes".to_string()
                                } else {
                                    format!("{v:.0} s")
                                }
                            }),
                        );
                        if resp.changed() {
                            self.settings.overlay_duration_secs = secs.clamp(0, 255) as u8;
                            changed = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Opacity:");
                        changed |= ui
                            .add(egui::Slider::new(&mut self.settings.overlay_opacity, 0.2..=1.0))
                            .changed();
                    });
                    changed |= ui
                        .checkbox(&mut self.settings.overlay_show_ip, "Show server IP address")
                        .changed();
                    changed |= ui
                        .checkbox(&mut self.settings.overlay_show_job_id, "Show server Job ID")
                        .changed();
                });
            });
            small_text(
                ui,
                "Overlays are drawn above the game window (including fullscreen), only while Roblox is in front, and cannot be clicked. Changes apply live, even in the middle of a game."
                    .to_string(),
            );
                },
            );

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);

            let corner_labels = ["Top left", "Top right", "Bottom left", "Bottom right"];

            overlay_section(
                ui,
                "Party HUD",
                self.settings.party_overlay,
                |ui| {
            changed |= toggle_switch(
                ui,
                &mut self.settings.party_overlay,
                "Party overlay (member tiles with in-server / loading / disconnected outlines)",
            )
            .changed();
            ui.add_enabled_ui(self.settings.party_overlay, |ui| {
                ui.indent("party_overlay_options", |ui| {
                    ui.label("Position");
                    ui.add_space(2.0);
                    let mut corner = self.settings.party_overlay_corner.min(3) as usize;
                    if segmented(
                        ui,
                        "party_overlay_corner",
                        &corner_labels,
                        &mut corner,
                    ) {
                        self.settings.party_overlay_corner = corner as u8;
                        changed = true;
                    }
                });
            });
            small_text(
                ui,
                "Green means the member is in this exact server, grey that they are still loading in, red that their connection dropped."
                    .to_string(),
            );
                },
            );

            ui.add_space(8.0);
            overlay_section(
                ui,
                "Live stats",
                self.settings.overlay_stats_enabled,
                |ui| {
            changed |= ui
                .checkbox(
                    &mut self.settings.overlay_stats_enabled,
                    "Live stats overlay (CPU, RAM, ping, session timer, clock)",
                )
                .changed();
            ui.add_enabled_ui(self.settings.overlay_stats_enabled, |ui| {
                ui.indent("overlay_stats_options", |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Position:");
                        let cur = self.settings.overlay_stats_corner.min(3) as usize;
                        egui::ComboBox::from_id_salt("overlay_stats_corner")
                            .selected_text(corner_labels[cur])
                            .show_ui(ui, |ui| {
                                for (i, label) in corner_labels.iter().enumerate() {
                                    if ui.selectable_label(cur == i, *label).clicked() {
                                        self.settings.overlay_stats_corner = i as u8;
                                        changed = true;
                                    }
                                }
                            });
                    });
                    ui.horizontal_wrapped(|ui| {
                        changed |= ui.checkbox(&mut self.settings.overlay_stats_cpu, "CPU").changed();
                        changed |= ui.checkbox(&mut self.settings.overlay_stats_ram, "RAM").changed();
                        changed |= ui.checkbox(&mut self.settings.overlay_stats_ping, "Ping").changed();
                        changed |= ui
                            .checkbox(&mut self.settings.overlay_stats_fps_cap, "FPS cap")
                            .changed();
                        // Roblox's own counter is the only accurate FPS reading available from
                        // outside the game, so the toggle enables it instead of guessing.
                        let mut show_fps = self.fastflags.show_fps;
                        if ui
                            .checkbox(&mut show_fps, "FPS counter (Roblox's own)")
                            .changed()
                        {
                            self.fastflags.show_fps = show_fps;
                            let _ = save_fastflags(&self.fastflags);
                            let _ = sync_client_fastflags(
                                &self.fastflags,
                                self.settings.target_fps,
                                &[],
                            );
                            self.status = if show_fps {
                                "Roblox's FPS counter will appear on the next game launch".to_string()
                            } else {
                                "Roblox's FPS counter turned off".to_string()
                            };
                        }
                        changed |= ui
                            .checkbox(&mut self.settings.overlay_stats_session, "Session timer")
                            .changed();
                        changed |= ui
                            .checkbox(&mut self.settings.overlay_stats_clock, "Clock")
                            .changed();
                    });
                    small_text(
                        ui,
                        "CPU / RAM are Roblox's own usage. Ping is a live TCP round trip to the game server (it falls back to Roblox's web edge). The FPS counter is Roblox's own accurate counter, drawn by the game itself."
                            .to_string(),
                    );
                });
            });
                },
            );

            ui.add_space(8.0);
            overlay_section(
                ui,
                "FastFlags overlay",
                self.settings.overlay_flags_enabled,
                |ui| {
            changed |= ui
                .checkbox(
                    &mut self.settings.overlay_flags_enabled,
                    "FastFlags overlay (shows the FastFlags that are active)",
                )
                .changed();
            ui.add_enabled_ui(self.settings.overlay_flags_enabled, |ui| {
                ui.indent("overlay_flags_options", |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Position:");
                        let cur = self.settings.overlay_flags_corner.min(3) as usize;
                        egui::ComboBox::from_id_salt("overlay_flags_corner")
                            .selected_text(corner_labels[cur])
                            .show_ui(ui, |ui| {
                                for (i, label) in corner_labels.iter().enumerate() {
                                    if ui.selectable_label(cur == i, *label).clicked() {
                                        self.settings.overlay_flags_corner = i as u8;
                                        changed = true;
                                    }
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        ui.label("Max lines:");
                        let mut lines = self.settings.overlay_flags_max_lines as i32;
                        if ui.add(egui::Slider::new(&mut lines, 1..=40)).changed() {
                            self.settings.overlay_flags_max_lines = lines.clamp(1, 40) as u8;
                            changed = true;
                        }
                    });
                });
            });
                },
            );

            ui.add_space(8.0);
            overlay_section(
                ui,
                "Game info",
                self.settings.overlay_game_enabled,
                |ui| {
            changed |= ui
                .checkbox(
                    &mut self.settings.overlay_game_enabled,
                    "Game info overlay (game name, players online, place ID)",
                )
                .changed();
            ui.add_enabled_ui(self.settings.overlay_game_enabled, |ui| {
                ui.indent("overlay_game_options", |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Position:");
                        let cur = self.settings.overlay_game_corner.min(3) as usize;
                        egui::ComboBox::from_id_salt("overlay_game_corner")
                            .selected_text(corner_labels[cur])
                            .show_ui(ui, |ui| {
                                for (i, label) in corner_labels.iter().enumerate() {
                                    if ui.selectable_label(cur == i, *label).clicked() {
                                        self.settings.overlay_game_corner = i as u8;
                                        changed = true;
                                    }
                                }
                            });
                    });
                });
            });
                },
            );

            ui.add_space(8.0);
            overlay_section(
                ui,
                "Crosshair",
                self.settings.crosshair_enabled,
                |ui| {
            changed |= ui
                .checkbox(
                    &mut self.settings.crosshair_enabled,
                    "Crosshair overlay (drawn in the middle of the game)",
                )
                .changed();
            ui.add_enabled_ui(self.settings.crosshair_enabled, |ui| {
                ui.indent("crosshair_options", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Style:");
                        let styles = ["Dot", "Cross", "Circle", "Cross + dot"];
                        let cur = self.settings.crosshair_style.min(3) as usize;
                        egui::ComboBox::from_id_salt("crosshair_style")
                            .selected_text(styles[cur])
                            .show_ui(ui, |ui| {
                                for (i, label) in styles.iter().enumerate() {
                                    if ui.selectable_label(cur == i, *label).clicked() {
                                        self.settings.crosshair_style = i as u8;
                                        changed = true;
                                    }
                                }
                            });
                        ui.add_space(8.0);
                        ui.label("Color:");
                        changed |= ui
                            .color_edit_button_srgb(&mut self.settings.crosshair_color)
                            .changed();
                    });
                    changed |= ui
                        .add(egui::Slider::new(&mut self.settings.crosshair_size, 4..=120).text("Size"))
                        .changed();
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.settings.crosshair_thickness, 1..=10)
                                .text("Thickness"),
                        )
                        .changed();
                    changed |= ui
                        .add(egui::Slider::new(&mut self.settings.crosshair_gap, 0..=60).text("Center gap"))
                        .changed();
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.settings.crosshair_opacity, 0.1..=1.0)
                                .text("Opacity"),
                        )
                        .changed();
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.settings.crosshair_offset_x, -100..=100)
                                .text("Offset X"),
                        )
                        .changed();
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.settings.crosshair_offset_y, -100..=100)
                                .text("Offset Y"),
                        )
                        .changed();
                    small_text(
                        ui,
                        "Use Offset X / Y to line the crosshair up exactly with the middle of your game view."
                            .to_string(),
                    );
                });
            });
                },
            );

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);

            // One entry point for the on-screen editor: it starts from the positions the HUD
            // is using right now, and the custom image can be moved and resized there too.
            ui.horizontal(|ui| {
                if ui.button("Edit HUD positions…").clicked() {
                    self.start_overlay_edit();
                }
                small_text(
                    ui,
                    "Drag every card, the crosshair and the picture itself (corner handles resize)."
                        .to_string(),
                );
            });
            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);

            // Custom image overlay: any picture on top of the game, in a corner of choice.
            changed |= ui
                .checkbox(
                    &mut self.settings.overlay_image_enabled,
                    "Custom image overlay (PNG / JPG / WEBP drawn on top of the game)",
                )
                .changed();
            ui.add_enabled_ui(self.settings.overlay_image_enabled, |ui| {
                ui.indent("overlay_image_options", |ui| {
                    ui.horizontal(|ui| {
                        let mut path = self.settings.overlay_image_path.clone();
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut path)
                                    .hint_text("Path to an image file")
                                    .desired_width(320.0),
                            )
                            .changed()
                        {
                            self.settings.overlay_image_path = path;
                            changed = true;
                        }
                        if ui.button("Choose image…").clicked() {
                            if let Some(picked) = choose_image_file() {
                                self.settings.overlay_image_path = picked;
                                changed = true;
                            }
                        }
                        if ui.button("Clear").clicked() {
                            self.settings.overlay_image_path.clear();
                            changed = true;
                        }
                    });
                    if !self.settings.overlay_image_path.is_empty()
                        && !std::path::Path::new(&self.settings.overlay_image_path).is_file()
                    {
                        ui.colored_label(crate::theme::text_ink(ui, RED), "That file does not exist (or cannot be read).");
                    }
                    ui.horizontal(|ui| {
                        ui.label("Position:");
                        let cur = self.settings.overlay_image_corner.min(3) as usize;
                        egui::ComboBox::from_id_salt("overlay_image_corner")
                            .selected_text(corner_labels[cur])
                            .show_ui(ui, |ui| {
                                for (i, label) in corner_labels.iter().enumerate() {
                                    if ui.selectable_label(cur == i, *label).clicked() {
                                        self.settings.overlay_image_corner = i as u8;
                                        changed = true;
                                    }
                                }
                            });
                    });
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.settings.overlay_image_size, 5..=100)
                                .suffix(" % height")
                                .text("Size"),
                        )
                        .changed();
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.settings.overlay_image_opacity, 0.1..=1.0)
                                .text("Opacity"),
                        )
                        .changed();
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.settings.overlay_image_offset_x, -2000..=2000)
                                .text("Offset X"),
                        )
                        .changed();
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.settings.overlay_image_offset_y, -2000..=2000)
                                .text("Offset Y"),
                        )
                        .changed();
                    small_text(
                        ui,
                        if (crate::overlay_spec::SavedImageBox {
                            x: self.settings.overlay_image_x,
                            y: self.settings.overlay_image_y,
                            w: self.settings.overlay_image_w,
                            h: self.settings.overlay_image_h,
                        })
                        .is_saved()
                        {
                            format!(
                                "Saved from the HUD editor: {} x {} at {}, {}. Use Edit HUD positions… to move it again, or Reset there to go back to the corner.",
                                self.settings.overlay_image_w,
                                self.settings.overlay_image_h,
                                self.settings.overlay_image_x,
                                self.settings.overlay_image_y
                            )
                        } else {
                            "The picture keeps its aspect ratio and is scaled by height. Use the offsets to fine-tune the corner placement, or drag it in Edit HUD positions…."
                                .to_string()
                        },
                    );
                });
            });

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);

            changed |= ui
                .checkbox(
                    &mut self.settings.show_server_badge,
                    "Show the \"Connected server\" badge in the launcher",
                )
                .changed();
            // A window the user hid themselves still comes back when the game ends.
            changed |= ui
                .checkbox(
                    &mut self.settings.return_to_launcher_on_leave,
                    "Return to the launcher when I leave a game",
                )
                .changed();
            // On macOS the game tuck is not optional, so neither of these exists there:
            // starting a game always moves CREBLOX into the menu bar.
            #[cfg(not(target_os = "macos"))]
            {
                changed |= ui
                    .checkbox(
                        &mut self.settings.minimize_on_game_launch,
                        "Minimize the launcher while a game is launching",
                    )
                    .changed();
                changed |= ui
                    .checkbox(
                        &mut self.settings.close_launcher_during_game,
                        "Close the launcher window while I play (it stays in the menu bar)",
                    )
                    .changed();
                small_text(
                    ui,
                    "The launcher keeps running in the tray while you play: the tray icon, the in-game overlays and the settings stay available, and the window comes back by itself when you leave the game."
                        .to_string(),
                );
            }
            #[cfg(target_os = "macos")]
            small_text(
                ui,
                "Starting a game moves CREBLOX into the menu bar: the menu-bar icon, the in-game overlays and your settings stay available, and Open CREBLOX brings the window back. Finishing a game leaves it there. The red close button quits CREBLOX like any other Mac app."
                    .to_string(),
            );
        });
        if changed {
            save_settings(&self.settings);
        }
    }

    /// Settings -> Assets -> Roblox bundle safety. This is the inspection and repair surface
    /// for the backup service: it shows the detected bundle, its signature and the backups
    /// for the installed version, and can restore or re-sign. It never edits the bundle.
    /// Settings -> Assets -> Asset proxy.
    ///
    /// The master switch, the routing method, the certificate lifecycle and the diagnostics
    /// card all live here. Every button hands its work to a worker thread; this function only
    /// draws the last snapshot and sends one message.

    /// Telemetry blocking and the capture list. Lives in Settings -> Assets, directly under the
    /// Asset proxy card; every switch applies to a running listener without a restart.
    fn settings_asset_traffic_card(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        let mut save = false;
        let mut apply = false;
        let mut action: Option<(crate::netproxy::Action, &'static str)> = None;
        let status = self.assets.proxy.clone();

        card_frame(ui, 18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Traffic and capture").size(17.0).strong());
            small_text(
                ui,
                "Optional tools that use the asset proxy. Both are off by default and do \
                 nothing while the proxy itself is off."
                    .to_string(),
            );
            ui.add_space(8.0);
        ui.add_space(10.0);
        ui.label(RichText::new("Telemetry blocking").size(13.0).strong());
        if ui
            .checkbox(
                &mut self.settings.proxy_telemetry_block,
                "Block Roblox telemetry",
            )
            .on_hover_text(
                "Answers telemetry requests locally so they never leave the Mac. \
                 Game traffic and asset downloads are not affected.",
            )
            .changed()
        {
            save = true;
            apply = true;
        }
        small_text(
            ui,
            "Requests to these hosts get an empty local answer instead of reaching \
             Roblox. The count is for this session.",
        );
        let hits = status
            .as_ref()
            .map(|s| s.telemetry.clone())
            .unwrap_or_default();
        let host_line = crate::netproxy::rules::TELEMETRY_HOSTS
            .iter()
            .map(|host| {
                let count = hits
                    .iter()
                    .find(|hit| hit.host == *host)
                    .map(|hit| hit.count)
                    .unwrap_or(0);
                format!("{host} ({count})")
            })
            .collect::<Vec<_>>()
            .join("  ·  ");
        small_text(ui, host_line);
        if let Some(status) = status.as_ref() {
            small_text(
                ui,
                format!(
                    "{} telemetry request(s) blocked in this session.",
                    status.stats.telemetry_hits
                ),
            );
        }

        ui.add_space(10.0);
        ui.label(RichText::new("Capture list").size(13.0).strong());
        if ui
            .checkbox(
                &mut self.settings.proxy_capture,
                "Keep captured assets in memory",
            )
            .changed()
        {
            save = true;
            apply = true;
            self.assets.clear_previews();
        }
        small_text(
            ui,
            "Stores the newest 300 responses so you can see what the game fetches. \
             Only the host, the path without its query, the type, the size and a PNG \
             preview are kept; previews share a 48 MB budget and are dropped oldest \
             first. Turning this off clears the list.",
        );
        if self.settings.proxy_capture {
            if ui
                .checkbox(
                    &mut self.settings.proxy_capture_disk,
                    "Also cache asset files on disk (up to 256 MB)",
                )
                .changed()
            {
                save = true;
                apply = true;
            }
            if let Some(status) = status.as_ref() {
                small_text(
                    ui,
                    format!(
                        "{} entr{} in memory, {:.1} MB of previews.",
                        status.capture_entries,
                        if status.capture_entries == 1 { "y" } else { "ies" },
                        status.capture_preview_bytes as f64 / (1024.0 * 1024.0)
                    ),
                );
            }
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.assets.capture_query)
                        .hint_text("Search type, host or path")
                        .desired_width(200.0),
                );
                let mut kind = self.assets.capture_kind;
                egui::ComboBox::from_id_salt("proxy_capture_kind")
                    .selected_text(kind.map(|k| k.label()).unwrap_or("All types"))
                    .width(100.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut kind, None, "All types");
                        for option in [
                            crate::netproxy::rules::AssetKind::Texture,
                            crate::netproxy::rules::AssetKind::Decal,
                            crate::netproxy::rules::AssetKind::Mesh,
                            crate::netproxy::rules::AssetKind::Animation,
                            crate::netproxy::rules::AssetKind::Audio,
                            crate::netproxy::rules::AssetKind::Other,
                        ] {
                            ui.selectable_value(&mut kind, Some(option), option.label());
                        }
                    });
                self.assets.capture_kind = kind;
                if ui
                    .add_enabled(
                        !self.assets.proxy_busy,
                        egui::Button::new("Clear list"),
                    )
                    .clicked()
                {
                    self.assets.clear_previews();
                    action = Some((crate::netproxy::Action::ClearCapture, "clear list"));
                }
                if ui
                    .add_enabled(
                        !self.assets.proxy_busy,
                        egui::Button::new("Clear disk cache"),
                    )
                    .clicked()
                {
                    action = Some((
                        crate::netproxy::Action::ClearDiskCache,
                        "clear disk cache",
                    ));
                }
            });
            ui.horizontal_wrapped(|ui| {
                let roblox_busy = status.as_ref().is_some_and(|s| s.roblox_running);
                if ui
                    .add_enabled(
                        !self.assets.proxy_busy && !roblox_busy,
                        egui::Button::new("Clear Roblox cache"),
                    )
                    .on_disabled_hover_text("Quit Roblox first.")
                    .clicked()
                {
                    action = Some((
                        crate::netproxy::Action::ClearRobloxCache,
                        "clear Roblox cache",
                    ));
                }
                if ui
                    .add_enabled(
                        !self.assets.proxy_busy && !roblox_busy,
                        egui::Button::new("Restore cache"),
                    )
                    .on_disabled_hover_text("Quit Roblox first.")
                    .clicked()
                {
                    action = Some((
                        crate::netproxy::Action::RestoreRobloxCache,
                        "restore Roblox cache",
                    ));
                }
                small_text(
                    ui,
                    "Moves rbx-storage* out of ~/Library/Roblox into a timestamped folder under \
                     the CREBLOX data folder, and back. Nothing is deleted; \
                     InExperience_cache and UniversalApp_cache are never touched."
                        .to_string(),
                );
            });
            let rows = crate::netproxy::controller().capture_page(
                &self.assets.capture_query,
                self.assets.capture_kind,
            );
            if rows.is_empty() {
                small_text(
                    ui,
                    if self.assets.capture_query.trim().is_empty() {
                        "No asset has been captured yet. Launch a game with the proxy on."
                    } else {
                        "Nothing matches that search."
                    }
                    .to_string(),
                );
            } else {
                let size = |bytes: u64| {
                    if bytes >= 1024 * 1024 {
                        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
                    } else {
                        format!("{:.0} KB", bytes as f64 / 1024.0)
                    }
                };
                for row in rows.iter().take(20) {
                    ui.horizontal(|ui| {
                        match self.assets.preview_texture(ui.ctx(), row) {
                            Some(texture) => {
                                ui.add(
                                    egui::Image::new(&texture)
                                        .fit_to_exact_size(egui::vec2(34.0, 34.0)),
                                );
                            }
                            None => {
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::vec2(34.0, 34.0),
                                    Sense::hover(),
                                );
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(4),
                                    p.surface_bg,
                                );
                            }
                        }
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{}  ·  id {}{}{}",
                                    row.kind.label(),
                                    row.id,
                                    match row.asset_id {
                                        Some(asset) => format!("  ·  asset #{asset}"),
                                        None => String::new(),
                                    },
                                    if row.self_test { "  ·  self-test" } else { "" }
                                ))
                                .size(12.5)
                                .strong(),
                            );
                            small_text(
                                ui,
                                format!(
                                    "{}  ·  {}  ·  {}",
                                    row.host,
                                    row.path,
                                    size(row.bytes)
                                ),
                            );
                        });
                    });
                }
                if rows.len() > 20 {
                    small_text(
                        ui,
                        format!("...and {} more. Narrow the search to see them.", rows.len() - 20),
                    );
                }
            }
        }

        });

        if save {
            save_settings(&self.settings);
        }
        if apply {
            self.proxy_apply();
        }
        if let Some((action, label)) = action {
            self.proxy_action(action, label);
        }
    }


    /// Replacements and strips: the per-asset rule list, its add form and its revert action.
    fn settings_asset_rules_card(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        let mut action: Option<(crate::netproxy::Action, &'static str)> = None;
        let mut pick = false;
        let status = self.assets.proxy.clone();

        card_frame(ui, 18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Replacements and strips").size(17.0).strong());
            small_text(
                ui,
                "Rules answer an asset id from this Mac instead of Roblox. A replacement \
                 file must be PNG, JPEG or WebP, at most 8 MB and 4096 px on a side, and is \
                 checked before the rule is saved. A strip serves a transparent pixel for a \
                 texture or decal, and an empty 204 for a mesh, animation, audio or other \
                 asset, which some games will not render."
                    .to_string(),
            );
            ui.add_space(8.0);

            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Asset id").size(12.5));
                ui.add(
                    egui::TextEdit::singleline(&mut self.assets.rule_input_id)
                        .hint_text("e.g. 123456789")
                        .desired_width(120.0),
                );
                egui::ComboBox::from_id_salt("proxy_rule_kind")
                    .selected_text(if self.assets.rule_replace {
                        "Replace"
                    } else {
                        "Strip"
                    })
                    .width(90.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.assets.rule_replace, true, "Replace");
                        ui.selectable_value(&mut self.assets.rule_replace, false, "Strip");
                    });
                if self.assets.rule_replace {
                    if ui.button("Choose image...").clicked() {
                        pick = true;
                    }
                } else {
                    egui::ComboBox::from_id_salt("proxy_rule_category")
                        .selected_text(self.assets.rule_category.label())
                        .width(110.0)
                        .show_ui(ui, |ui| {
                            for option in [
                                crate::netproxy::rules::AssetKind::Texture,
                                crate::netproxy::rules::AssetKind::Decal,
                                crate::netproxy::rules::AssetKind::Mesh,
                                crate::netproxy::rules::AssetKind::Animation,
                                crate::netproxy::rules::AssetKind::Audio,
                                crate::netproxy::rules::AssetKind::Other,
                            ] {
                                ui.selectable_value(
                                    &mut self.assets.rule_category,
                                    option,
                                    option.label(),
                                );
                            }
                        });
                }
                let can_add = !self.assets.rule_input_id.trim().is_empty();
                if ui
                    .add_enabled(can_add, egui::Button::new("Add rule"))
                    .clicked()
                {
                    match self.assets.rule_input_id.trim().parse::<u64>() {
                        Ok(asset_id) if asset_id > 0 => {
                            let rule_action = if self.assets.rule_replace {
                                let path = self.assets.rule_path.trim();
                                if path.is_empty() {
                                    self.assets.rule_error =
                                        Some("Choose a replacement image first.".to_string());
                                    None
                                } else {
                                    Some(crate::netproxy::rules::Action::Replace {
                                        path: std::path::PathBuf::from(path),
                                    })
                                }
                            } else {
                                Some(crate::netproxy::rules::Action::Strip {
                                    category: self.assets.rule_category,
                                })
                            };
                            if let Some(rule_action) = rule_action {
                                self.assets.rule_error = None;
                                action = Some((
                                    crate::netproxy::Action::AddRule {
                                        asset_id,
                                        action: rule_action,
                                    },
                                    "add rule",
                                ));
                            }
                        }
                        _ => {
                            self.assets.rule_error =
                                Some("Enter the asset id as a positive number.".to_string());
                        }
                    }
                }
            });
            if self.assets.rule_replace {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("File").size(12.5));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.assets.rule_path)
                            .hint_text("/Users/you/Pictures/texture.png")
                            .desired_width(320.0),
                    );
                });
            }
            if let Some(error) = self.assets.rule_error.as_ref() {
                ui.label(
                    RichText::new(error)
                        .size(12.0)
                        .color(crate::theme::text_ink(ui, ORANGE)),
                );
            }

            ui.add_space(8.0);
            let rules = status.as_ref().map(|s| s.rules_list.clone()).unwrap_or_default();
            if rules.is_empty() {
                small_text(ui, "No rules yet. Add one above; it applies to the next request.");
            } else {
                let enabled = rules.iter().filter(|r| r.enabled).count();
                small_text(
                    ui,
                    format!("{} rule(s), {enabled} on. Rules apply while the proxy is on.", rules.len()),
                );
                for rule in rules.iter().take(40) {
                    ui.horizontal_wrapped(|ui| {
                        let mut on = rule.enabled;
                        if ui
                            .checkbox(&mut on, "")
                            .on_hover_text("Turn this rule on or off")
                            .changed()
                        {
                            action = Some((
                                crate::netproxy::Action::SetRuleEnabled(rule.asset_id, on),
                                "rule switch",
                            ));
                        }
                        ui.label(
                            RichText::new(rule.asset_id.to_string())
                                .size(12.5)
                                .strong(),
                        );
                        ui.label(
                            RichText::new(rule.summary())
                                .size(12.0)
                                .color(p.muted),
                        );
                        if ui.small_button("Revert").clicked() {
                            action = Some((
                                crate::netproxy::Action::RemoveRule(rule.asset_id),
                                "revert rule",
                            ));
                        }
                    });
                }
                if enabled > 0 && ui.button("Disable all").clicked() {
                    action = Some((crate::netproxy::Action::DisableAllRules, "disable rules"));
                }
            }
        });

        if pick {
            self.spawn(|| Msg::ProxyPickedFile(crate::netproxy::pick_replacement_file()));
        }
        if let Some((action, label)) = action {
            self.proxy_action(action, label);
        }
    }

    fn settings_asset_proxy_card(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        let mut save = false;
        let mut apply = false;
        let mut action: Option<(crate::netproxy::Action, &'static str)> = None;
        let mut copy_diagnostics = false;
        let status = self.assets.proxy.clone();
        let method = crate::netproxy::RoutingMethod::from_key(&self.settings.proxy_method);

        card_frame(ui, 18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Asset proxy").size(17.0).strong());
            small_text(
                ui,
                "Routes Roblox's asset and telemetry hosts through 127.0.0.1 so a later release \
                 can inspect or replace them. This release passes them through untouched and \
                 counts them; every other connection is tunnelled byte for byte. Off by \
                 default: no listener, no thread, no open socket."
                    .to_string(),
            );
            ui.add_space(8.0);

            let toggle = ui.checkbox(
                &mut self.settings.proxy_enabled,
                "Enable the asset proxy",
            );
            if toggle.changed() {
                save = true;
                apply = true;
            }

            if self.settings.proxy_enabled {
                ui.add_space(8.0);
                ui.label(RichText::new("Routing").size(13.0).strong());
                small_text(
                    ui,
                    "How Roblox is pointed at the listener. The default changes nothing \
                     outside the launched game."
                        .to_string(),
                );
                for option in [
                    crate::netproxy::RoutingMethod::EnvProxy,
                    crate::netproxy::RoutingMethod::SystemProxy,
                    crate::netproxy::RoutingMethod::HostsRedirect,
                ] {
                    if ui
                        .radio(method == option, option.label())
                        .on_hover_text(option.hint())
                        .clicked()
                        && method != option
                    {
                        // A redirect with no helper behind it turns every asset request into a
                        // failure. Refuse the switch here, where the reason is readable, rather
                        // than letting the next launch fail. An outdated helper still counts: it
                        // can be replaced when the redirect is enabled.
                        let helper_ready = matches!(
                            status.as_ref().map(|status| &status.helper),
                            Some(
                                crate::helper::State::Running { .. }
                                    | crate::helper::State::Outdated { .. }
                            )
                        );
                        if option == crate::netproxy::RoutingMethod::HostsRedirect
                            && status.is_some()
                            && !helper_ready
                        {
                            self.status = format!(
                                "Hosts redirect needs the helper running; it is {}. Nothing was \
                                 changed.",
                                status
                                    .as_ref()
                                    .map(|status| status.helper.label())
                                    .unwrap_or_default()
                            );
                        } else {
                            self.settings.proxy_method = option.key().to_string();
                            save = true;
                        }
                    }
                }
                small_text(ui, method.hint().to_string());
                small_text(
                    ui,
                    format!(
                        "Listener: 127.0.0.1:{} (loopback only)",
                        self.settings.proxy_port
                    ),
                );

                ui.add_space(10.0);
                ui.label(RichText::new("Certificate").size(13.0).strong());
                if method == crate::netproxy::RoutingMethod::SystemProxy {
                    small_text(
                        ui,
                        "The system proxy is only changed while Roblox launches or runs. The \
                         previous settings are saved first and put back when it exits, when \
                         CREBLOX quits, and at the next start if CREBLOX crashed."
                            .to_string(),
                    );
                }
                let ca = status.as_ref().map(|s| s.ca.clone()).unwrap_or_default();
                let trust_color = match ca.trust {
                    crate::netproxy::ca::Trust::Trusted => GREEN,
                    crate::netproxy::ca::Trust::Untrusted | crate::netproxy::ca::Trust::Unknown => {
                        ORANGE
                    }
                    crate::netproxy::ca::Trust::Absent => p.muted,
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("Certificate: {}", ca.trust.label()))
                            .size(12.5)
                            .strong()
                            .color(crate::theme::text_ink(ui, trust_color)),
                    );
                    if let Some(error) = ca.error.as_ref() {
                        ui.label(
                            RichText::new(error)
                                .size(11.5)
                                .color(crate::theme::text_ink(ui, ORANGE)),
                        );
                    }
                });
                small_text(
                    ui,
                    "A root certificate is generated on this Mac and its key never leaves \
                     the CREBLOX folder. Trusting it needs your administrator password because \
                     macOS stores that trust in the System keychain."
                        .to_string(),
                );

                ui.horizontal_wrapped(|ui| {
                    let trusted = ca.trust == crate::netproxy::ca::Trust::Trusted;
                    if !trusted
                        && ui
                            .add_enabled(!self.assets.proxy_busy, egui::Button::new("Trust certificate..."))
                            .clicked()
                    {
                        self.assets.proxy_confirm_cert = true;
                    }
                    if ca.cert_path.is_some()
                        && ui
                            .add_enabled(
                                !self.assets.proxy_busy,
                                egui::Button::new("Remove certificate"),
                            )
                            .clicked()
                    {
                        action = Some((
                            crate::netproxy::Action::RemoveCertificate,
                            "remove certificate",
                        ));
                    }
                });

                if self.assets.proxy_confirm_cert {
                    ui.add_space(6.0);
                    egui::Frame::new()
                        .fill(p.surface_bg)
                        .stroke(egui::Stroke::new(
                            1.0,
                            crate::theme::text_ink(ui, ORANGE).gamma_multiply(0.55),
                        ))
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(
                                    "Let macOS trust the CREBLOX certificate for SSL?",
                                )
                                .size(12.5)
                                .strong(),
                            );
                            small_text(
                                ui,
                                "macOS will ask for your administrator password and add \
                                 'CREBLOX Asset Proxy CA' to the System keychain, trusted for \
                                 SSL only. Continue only if you started this yourself. The \
                                 certificate is removed when you turn the proxy off."
                                    .to_string(),
                            );
                            ui.horizontal(|ui| {
                                if ui.button("Continue to the admin prompt").clicked() {
                                    self.assets.proxy_confirm_cert = false;
                                    action = Some((
                                        crate::netproxy::Action::TrustCertificate,
                                        "trust certificate",
                                    ));
                                }
                                if ui.button("Cancel").clicked() {
                                    self.assets.proxy_confirm_cert = false;
                                }
                            });
                        });
                }

                ui.add_space(10.0);
                ui.label(RichText::new("Trust CA in Roblox").size(13.0).strong());
                small_text(
                    ui,
                    "Roblox checks its own CA files instead of the macOS keychain, so trusting \
                     the certificate in the keychain is not enough on its own. This adds the \
                     CREBLOX root to both files below and re-signs Roblox.app. Only those two \
                     files are changed, and each is backed up first.",
                );
                if let Some(status) = status.as_ref() {
                    let per_file = status
                        .ca_bundle
                        .files
                        .iter()
                        .map(|file| {
                            match file.read_error.as_ref() {
                                Some(_) => format!(
                                    "{}: unreadable",
                                    if file.path.contains("RobloxPlayerInstaller") {
                                        "installer"
                                    } else {
                                        "player"
                                    }
                                ),
                                None => format!(
                                    "{}: {} ({} certs)",
                                    if file.path.contains("RobloxPlayerInstaller") {
                                        "installer"
                                    } else {
                                        "player"
                                    },
                                    if file.present { "yes" } else { "no" },
                                    file.certs
                                ),
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    small_text(
                        ui,
                        format!("CA in Roblox bundle: {} ({per_file})", status.ca_bundle.label()),
                    );
                    for file in &status.ca_bundle.files {
                        if let Some(error) = file.read_error.as_ref() {
                            ui.label(
                                RichText::new(format!(
                                    "{} could not be read: {error}",
                                    if file.path.contains("RobloxPlayerInstaller") {
                                        "The installer CA file"
                                    } else {
                                        "The player CA file"
                                    }
                                ))
                                .size(12.0)
                                .color(crate::theme::text_ink(ui, RED)),
                            );
                        }
                    }
                    if let Some(error) = status.ca_bundle.error.as_ref() {
                        ui.label(
                            RichText::new(format!("Roblox could not be checked: {error}"))
                                .size(12.0)
                                .color(crate::theme::text_ink(ui, RED)),
                        );
                    }
                    if status.roblox_running {
                        ui.label(
                            RichText::new(
                                "Roblox is running. Quit Roblox before adding or removing the \
                                 CA; the buttons stay disabled until it is closed.",
                            )
                            .size(12.0)
                            .color(crate::theme::text_ink(ui, ORANGE)),
                        );
                    }
                    if status.ca_bundle.files.iter().any(|file| !file.backed_up)
                        && status.ca_bundle.any_present()
                    {
                        small_text(
                            ui,
                            "No backup exists for one of these files yet; Restore backups in \
                             Roblox bundle safety cannot put it back.",
                        );
                    }
                } else if self.assets.proxy_busy {
                    small_text(ui, "Checking Roblox's CA files...".to_string());
                }
                let ca_present = status
                    .as_ref()
                    .is_some_and(|status| status.ca_bundle.any_present());
                let roblox_busy = status.as_ref().is_some_and(|s| s.roblox_running);
                ui.horizontal(|ui| {
                    if !ca_present {
                        if ui
                            .add_enabled(
                                !self.assets.proxy_busy && !roblox_busy,
                                egui::Button::new("Trust CA in Roblox..."),
                            )
                            .on_disabled_hover_text("Quit Roblox first.")
                            .clicked()
                        {
                            self.assets.proxy_confirm_ca_bundle = true;
                        }
                    } else if ui
                        .add_enabled(
                            !self.assets.proxy_busy && !roblox_busy,
                            egui::Button::new("Remove CA from Roblox"),
                        )
                        .on_disabled_hover_text("Quit Roblox first.")
                        .clicked()
                    {
                        self.settings.proxy_ca_in_bundle = false;
                        save = true;
                        action = Some((
                            crate::netproxy::Action::RemoveRobloxCa,
                            "remove CA from Roblox",
                        ));
                    }
                });
                if self.assets.proxy_confirm_ca_bundle {
                    ui.add_space(6.0);
                    egui::Frame::new()
                        .fill(p.surface_bg)
                        .stroke(egui::Stroke::new(
                            1.0,
                            crate::theme::text_ink(ui, ORANGE).gamma_multiply(0.55),
                        ))
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(
                                    "This edits files inside /Applications/Roblox.app and re-signs \
                                     the app. Roblox updates replace those files, a future Roblox \
                                     build may reject the edit, and other software that checks app \
                                     signatures may object. Only continue if you understand this.",
                                )
                                .size(12.0)
                                .color(crate::theme::text_ink(ui, ORANGE)),
                            );
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        !roblox_busy,
                                        egui::Button::new("Add the CA to Roblox"),
                                    )
                                    .on_disabled_hover_text("Quit Roblox first.")
                                    .clicked()
                                {
                                    self.assets.proxy_confirm_ca_bundle = false;
                                    self.settings.proxy_ca_in_bundle = true;
                                    save = true;
                                    action = Some((
                                        crate::netproxy::Action::TrustRobloxCa,
                                        "trust CA in Roblox",
                                    ));
                                }
                                if ui.button("Cancel").clicked() {
                                    self.assets.proxy_confirm_ca_bundle = false;
                                }
                            });
                        });
                }
                // The last step is shown here, next to the buttons that start one: a failure can
                // never be only at the bottom of the card, below the fold.
                if let Some(step) = status.as_ref().and_then(|status| status.last_ca.as_ref()) {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!(
                            "Last CA step — {} — {}",
                            step.action,
                            if step.ok { "ok" } else { "FAILED" }
                        ))
                        .size(12.0)
                        .strong()
                        .color(crate::theme::text_ink(
                            ui,
                            if step.ok { GREEN } else { RED },
                        )),
                    );
                    ui.label(
                        RichText::new(&step.message)
                            .size(12.0)
                            .color(crate::theme::text_ink(
                                ui,
                                if step.ok { p.muted } else { RED },
                            )),
                    );
                }

                ui.add_space(10.0);
                // The privileged hosts-redirect helper. Installing it is the only thing in this
                // card that needs an administrator password, so it is explained before macOS
                // asks, and this build says plainly that it changes nothing yet.
                ui.add_space(8.0);
                ui.label(RichText::new("Hosts redirect helper").size(13.0).strong());
                let helper = status.as_ref().map(|status| status.helper.clone());
                let helper_outdated = matches!(
                    helper.as_ref(),
                    Some(crate::helper::State::Outdated { .. })
                );
                let report = status.as_ref().map(|status| status.helper_report.clone());
                match report.as_ref() {
                    Some(report) => {
                        small_text(ui, format!("Helper: {}", report.state.label()));
                        small_text(
                            ui,
                            format!(
                                "Socket: {} — owner uid {}, mode {}",
                                report.socket,
                                report.owner_text(),
                                report.mode_text()
                            ),
                        );
                        small_text(
                            ui,
                            format!(
                                "Installed for uid {} · version {} · protocol {} · process: {}",
                                report.recorded_text(),
                                report.version.as_deref().unwrap_or("—"),
                                report.protocol_text(),
                                report.process
                            ),
                        );
                        if let Some(error) = &report.connect {
                            small_text(ui, format!("Connect: {error}"));
                        }
                    }
                    None => small_text(
                        ui,
                        "Helper: unknown until the proxy status loads.".to_string(),
                    ),
                }
                small_text(
                    ui,
                    "A root launchd service, installed only after macOS asks for an administrator \
                     password. It listens on /var/run/com.creblox.helper.sock, answers only your \
                     user account, and can only ping, report status, change /etc/hosts and relay \
                     port 443."
                        .to_string(),
                );
                ui.horizontal_wrapped(|ui| {
                    if !self.assets.proxy_confirm_helper
                        && ui
                            .add_enabled(
                                !self.assets.proxy_busy,
                                egui::Button::new(if helper_outdated {
                                    "Reinstall helper..."
                                } else {
                                    "Install helper..."
                                }),
                            )
                            .clicked()
                    {
                        self.assets.proxy_confirm_helper = true;
                    }
                    if ui
                        .add_enabled(!self.assets.proxy_busy, egui::Button::new("Remove helper"))
                        .clicked()
                    {
                        action = Some((
                            crate::netproxy::Action::RemoveHelper,
                            "remove helper",
                        ));
                    }
                });
                if self.assets.proxy_confirm_helper {
                    ui.add_space(6.0);
                    egui::Frame::new()
                        .fill(p.surface_bg)
                        .stroke(egui::Stroke::new(
                            1.0,
                            crate::theme::text_ink(ui, ORANGE).gamma_multiply(0.55),
                        ))
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(
                                    "This installs a background service that runs as root. It can \
                                     edit /etc/hosts and listen on port 443 for Roblox's asset \
                                     hosts, so it can change where this Mac sends those \
                                     connections. It accepts commands only from your user account, \
                                     and macOS asks for your administrator password now.",
                                )
                                .size(12.0)
                                .color(crate::theme::text_ink(ui, ORANGE)),
                            );
                            ui.horizontal(|ui| {
                                if ui.button("Install helper").clicked() {
                                    self.assets.proxy_confirm_helper = false;
                                    action = Some((
                                        crate::netproxy::Action::InstallHelper,
                                        "install helper",
                                    ));
                                }
                                if ui.button("Cancel").clicked() {
                                    self.assets.proxy_confirm_helper = false;
                                }
                            });
                        });
                }
                ui.add_space(8.0);
                ui.label(RichText::new("Hosts redirect").size(13.0).strong());
                let redirect_state = status.as_ref().map(|status| status.redirect.clone());
                small_text(
                    ui,
                    match redirect_state.as_ref() {
                        Some(state) => format!("Redirect: {}", state.label()),
                        None => "Redirect: unknown until the proxy status loads.".to_string(),
                    },
                );
                if let Some(probe) = crate::netproxy::redirect::last_probe() {
                    small_text(ui, format!("Last redirect check: {probe}"));
                }
                small_text(
                    ui,
                    format!(
                        "Points only {} at this Mac, through one marked block in /etc/hosts, so \
                         Roblox's asset traffic reaches the proxy. One verified host at a time; \
                         no other line is touched, and the startup, auth and login hosts are \
                         never redirected.",
                        crate::helper::hosts::HOSTS.join(", ")
                    ),
                );
                // An outdated helper can still be used here: enabling asks to reinstall it
                // first, which is the one way out of a protocol mismatch.
                let helper_running = matches!(
                    status.as_ref().map(|status| &status.helper),
                    Some(
                        crate::helper::State::Running { .. }
                            | crate::helper::State::Outdated { .. }
                    )
                );
                ui.horizontal_wrapped(|ui| {
                    if !self.assets.proxy_confirm_redirect
                        && ui
                            .add_enabled(
                                !self.assets.proxy_busy && helper_running,
                                egui::Button::new("Enable hosts redirect..."),
                            )
                            .clicked()
                    {
                        self.assets.proxy_confirm_redirect = true;
                    }
                    if ui
                        .add_enabled(
                            !self.assets.proxy_busy,
                            egui::Button::new("Remove redirect"),
                        )
                        .clicked()
                    {
                        action = Some((
                            crate::netproxy::Action::DisableRedirect,
                            "remove hosts redirect",
                        ));
                    }
                    if ui
                        .add_enabled(
                            !self.assets.proxy_busy,
                            egui::Button::new("Repair hosts file"),
                        )
                        .clicked()
                    {
                        action = Some((
                            crate::netproxy::Action::RepairHosts,
                            "repair hosts file",
                        ));
                    }
                });
                if !helper_running {
                    small_text(
                        ui,
                        "The redirect needs the helper running; install it above first."
                            .to_string(),
                    );
                } else if helper_outdated {
                    small_text(
                        ui,
                        "That helper is from an older build. Enabling reinstalls it first; \
                         Reinstall helper above does the same."
                            .to_string(),
                    );
                }
                if self.assets.proxy_confirm_redirect {
                    ui.add_space(6.0);
                    egui::Frame::new()
                        .fill(p.surface_bg)
                        .stroke(egui::Stroke::new(
                            1.0,
                            crate::theme::text_ink(ui, ORANGE).gamma_multiply(0.55),
                        ))
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(format!(
                                    "This edits /etc/hosts as root, through the helper. It adds \
                                     one marked block pointing {} at this Mac; every other line \
                                     is kept exactly as it is, and the startup, auth and login \
                                     hosts are never redirected. A copy from before the first \
                                     edit is kept in CREBLOX's data folder, and Remove redirect \
                                     or Repair hosts file puts it back.",
                                    crate::helper::hosts::HOSTS.join(", ")
                                ))
                                .size(12.0)
                                .color(crate::theme::text_ink(ui, ORANGE)),
                            );
                            ui.horizontal(|ui| {
                                if ui.button("Enable redirect").clicked() {
                                    self.assets.proxy_confirm_redirect = false;
                                    action = Some((
                                        crate::netproxy::Action::EnableRedirect,
                                        "enable hosts redirect",
                                    ));
                                }
                                if ui.button("Cancel").clicked() {
                                    self.assets.proxy_confirm_redirect = false;
                                }
                            });
                        });
                }
                ui.label(RichText::new("Diagnostics").size(13.0).strong());
                match status.as_ref() {
                    Some(status) => {
                        let state = if status.running {
                            ("running", GREEN)
                        } else {
                            ("off", p.muted)
                        };
                        ui.label(
                            RichText::new(format!(
                                "Listener {}: {}",
                                if status.port == 0 {
                                    self.settings.proxy_port.to_string()
                                } else {
                                    status.port.to_string()
                                },
                                state.0
                            ))
                            .size(12.5)
                            .strong()
                            .color(crate::theme::text_ink(ui, state.1)),
                        );
                        small_text(ui, status.traffic_line());
                        // The same records Copy diagnostics prints, newest first: a handshake
                        // that carried no request is the thing to look at, so it is coloured.
                        if !status.connections.is_empty() {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!(
                                    "Connections (last {}, newest first, allowlisted hosts only)",
                                    status.connections.len()
                                ))
                                .size(12.5)
                                .strong(),
                            );
                            for (index, conn) in status.connections.iter().rev().enumerate() {
                                let handshake = if conn.handshake == "ok" {
                                    format!("handshake ok, {} request(s)", conn.requests)
                                } else {
                                    conn.handshake.replace('\n', " | ")
                                };
                                let line = format!(
                                    "#{} {} · {} · {} · in {} out {} · closed by {}",
                                    index + 1,
                                    conn.host,
                                    handshake,
                                    conn.version,
                                    conn.bytes_in,
                                    conn.bytes_out,
                                    conn.closed_by
                                );
                                let colour = if conn.handshake != "ok" {
                                    Some(RED)
                                } else if conn.requests == 0 {
                                    Some(ORANGE)
                                } else {
                                    None
                                };
                                match colour {
                                    Some(colour) => {
                                        ui.label(
                                            RichText::new(line)
                                                .size(12.0)
                                                .color(crate::theme::text_ink(ui, colour)),
                                        );
                                    }
                                    None => small_text(ui, line),
                                }
                            }
                        }
                        let per_file = status
                            .ca_bundle
                            .files
                            .iter()
                            .map(|file| {
                                format!(
                                    "{}: {}",
                                    if file.path.contains("RobloxPlayerInstaller") {
                                        "installer"
                                    } else {
                                        "player"
                                    },
                                    if file.present { "yes" } else { "no" }
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(", ");
                        small_text(
                            ui,
                            format!(
                                "CA in Roblox bundle: {} ({per_file})",
                                status.ca_bundle.label()
                            ),
                        );
                        small_text(
                            ui,
                            format!(
                                "CA in keychain: {}",
                                match status.ca.trust {
                                    crate::netproxy::ca::Trust::Trusted => "yes",
                                    crate::netproxy::ca::Trust::Untrusted => "no",
                                    crate::netproxy::ca::Trust::Absent => "no certificate yet",
                                    crate::netproxy::ca::Trust::Unknown => "unknown",
                                }
                            ),
                        );
                        small_text(
                            ui,
                            format!(
                                "CA bundle handed to Roblox: {} certs, CREBLOX root {} ({})",
                                status.trust_bundle.certs,
                                if status.trust_bundle.root_present {
                                    "yes"
                                } else {
                                    "no"
                                },
                                status.trust_bundle.path
                            ),
                        );
                        if !status.trust_bundle.source.is_empty() {
                            small_text(
                                ui,
                                format!("Built from {}", status.trust_bundle.source),
                            );
                        }
                        if let Some(error) = status.trust_bundle.error.as_ref() {
                            ui.label(
                                RichText::new(format!("CA bundle: {error}"))
                                    .size(12.0)
                                    .color(crate::theme::text_ink(ui, RED)),
                            );
                        }
                        if let Some(step) = status.last_ca.as_ref() {
                            ui.label(
                                RichText::new(format!(
                                    "Last CA step: {} — {} — {}",
                                    step.action,
                                    if step.ok { "ok" } else { "FAILED" },
                                    step.message.replace('\n', " | ")
                                ))
                                .size(12.0)
                                .color(crate::theme::text_ink(
                                    ui,
                                    if step.ok { p.muted } else { RED },
                                )),
                            );
                        }
                        for failure in &status.stats.tls_failures {
                            ui.label(
                                RichText::new(format!(
                                    "TLS reset: {} x{} — {}",
                                    failure.host, failure.count, failure.last
                                ))
                                .size(12.0)
                                .color(crate::theme::text_ink(ui, RED)),
                            );
                        }
                        small_text(
                            ui,
                            format!(
                                "System proxy: {}",
                                if status.system.applied {
                                    format!(
                                        "changed for {} service(s), listener {}",
                                        status.system.services,
                                        if status.system.reachable {
                                            "reachable"
                                        } else {
                                            "NOT reachable"
                                        }
                                    )
                                } else {
                                    "unchanged".to_string()
                                }
                            ),
                        );
                        if status.fleasion {
                            ui.label(
                                RichText::new(
                                    "Fleasion is running. CREBLOX leaves the routing alone so \
                                     the two do not fight over it.",
                                )
                                .size(12.0)
                                .color(crate::theme::text_ink(ui, ORANGE)),
                            );
                        }
                        if let Some(error) = status.stats.last_error.as_ref() {
                            ui.label(
                                RichText::new(format!("Last error: {error}"))
                                    .size(12.0)
                                    .color(crate::theme::text_ink(ui, RED)),
                            );
                        }
                        if let Some(note) = status.notice.as_ref() {
                            ui.label(
                                RichText::new(note)
                                    .size(12.0)
                                    .color(crate::theme::text_ink(ui, ORANGE)),
                            );
                        }
                    }
                    None => {
                        small_text(
                            ui,
                            if self.assets.proxy_busy {
                                "Reading the listener and certificate...".to_string()
                            } else {
                                "No reading yet. This card refreshes itself when the section \
                                 opens and after every action."
                                    .to_string()
                            },
                        );
                    }
                }

                if self.assets.proxy_busy {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        small_text(ui, "Working off the UI thread...".to_string());
                    });
                }
                if let Some(error) = self.assets.proxy_error.as_ref() {
                    ui.label(
                        RichText::new(error)
                            .size(12.0)
                            .color(crate::theme::text_ink(ui, RED)),
                    );
                }
                if let Some(result) = self.assets.proxy_result.as_ref() {
                    ui.label(
                        RichText::new(result)
                            .size(12.0)
                            .color(crate::theme::text_ink(ui, GREEN)),
                    );
                }

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            !self.assets.proxy_busy && status.as_ref().is_some_and(|s| s.running),
                            egui::Button::new("Test connection"),
                        )
                        .clicked()
                    {
                        action = Some((crate::netproxy::Action::TestConnection, "test"));
                    }
                    if ui
                        .add_enabled(!self.assets.proxy_busy, egui::Button::new("Copy diagnostics"))
                        .clicked()
                    {
                        copy_diagnostics = true;
                    }
                    if ui
                        .add_enabled(
                            !self.assets.proxy_busy,
                            egui::Button::new("Repair network settings"),
                        )
                        .clicked()
                    {
                        action = Some((crate::netproxy::Action::RepairNetwork, "repair"));
                    }
                });
                small_text(
                    ui,
                    "If the diagnostics say no Roblox traffic was seen, the game ignored the \
                     launch variables: switch Routing to System proxy and launch again."
                        .to_string(),
                );
            }
        });

        if save {
            save_settings(&self.settings);
        }
        if apply {
            self.proxy_apply();
        }
        if copy_diagnostics && !self.assets.proxy_busy {
            // The Hosts-redirect self-test makes a real TLS request through 127.0.0.1:443, so the
            // report is built on a worker and copied there; the button shows busy until it is
            // done instead of freezing the window for the length of a socket timeout.
            self.assets.proxy_busy = true;
            self.assets.proxy_result = None;
            let ctx = ui.ctx().clone();
            self.spawn(move || {
                let text = crate::netproxy::controller().diagnostics(method);
                ctx.copy_text(text);
                Msg::Diagnostics
            });
        }
        if let Some((action, label)) = action {
            self.proxy_action(action, label);
        }
    }

    fn settings_assets_card(&mut self, ui: &mut egui::Ui) {
        self.settings_asset_proxy_card(ui);
        ui.add_space(12.0);
        self.settings_asset_traffic_card(ui);
        ui.add_space(12.0);
        self.settings_asset_rules_card(ui);
        ui.add_space(12.0);
        let p = pal(ui);
        let mut refresh = false;
        let mut restore = false;
        let mut resign = false;
        let mut confirm = false;
        let mut cancel = false;
        let mut open_backup = false;

        card_frame(ui, 18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Roblox bundle safety").size(17.0).strong());
            small_text(
                ui,
                "Backups, one-click restore and re-signing for Roblox.app. Every content \
                 override is written only after each file it touches is copied to the backup \
                 folder below, and restoring puts those originals back and re-signs the app. \
                 No content override ships in this release: this card checks and repairs the \
                 service the next release will use."
                    .to_string(),
            );
            ui.add_space(8.0);

            if self.assets.busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    small_text(ui, "Checking Roblox.app...".to_string());
                });
            }
            if let Some(error) = self.assets.error.as_ref() {
                ui.label(
                    RichText::new(error)
                        .size(12.0)
                        .color(crate::theme::text_ink(ui, RED)),
                );
                ui.add_space(4.0);
            }

            match self.assets.snapshot.as_ref() {
                Some(snapshot) => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("Roblox {}", snapshot.location.version))
                                .size(13.0)
                                .strong(),
                        );
                        let (text, color) = match snapshot.signature {
                            crate::roblox_bundle::SignatureState::Valid => {
                                ("Signature valid", GREEN)
                            }
                            crate::roblox_bundle::SignatureState::Invalid => {
                                ("Signature invalid", RED)
                            }
                            crate::roblox_bundle::SignatureState::Unknown => {
                                ("Signature not checked", p.muted)
                            }
                        };
                        ui.label(
                            RichText::new(text)
                                .size(12.0)
                                .color(crate::theme::text_ink(ui, color)),
                        );
                    });
                    small_text(ui, snapshot.location.app.display().to_string());

                    ui.add_space(6.0);
                    match snapshot.backup.current.as_ref() {
                        Some(current) => {
                            ui.label(
                                RichText::new(format!(
                                    "{} backed-up file(s) - {}",
                                    current.files,
                                    cache_size(current.bytes as usize)
                                ))
                                .size(12.5)
                                .strong(),
                            );
                        }
                        None => {
                            ui.label(
                                RichText::new("No files are backed up for this Roblox version.")
                                    .size(12.5)
                                    .strong(),
                            );
                            small_text(
                                ui,
                                "The first content override you enable will save each file \
                                 it changes here before writing. Nothing in this release \
                                 writes into Roblox.app."
                                    .to_string(),
                            );
                        }
                    }
                    small_text(
                        ui,
                        format!(
                            "Backup folder ({} total): {}",
                            cache_size(snapshot.backup.total_bytes as usize),
                            snapshot.backup_root.display()
                        ),
                    );
                    if !snapshot.stale_removed.is_empty() {
                        small_text(
                            ui,
                            format!(
                                "Removed stale backups for Roblox {}.",
                                snapshot.stale_removed.join(", ")
                            ),
                        );
                    }
                    if let Some(error) = snapshot.prune_error.as_ref() {
                        ui.label(
                            RichText::new(format!("Stale backups were not removed: {error}"))
                                .size(12.0)
                                .color(crate::theme::text_ink(ui, ORANGE)),
                        );
                    }
                    if let Some(verify) = snapshot.verify.as_ref() {
                        let mut line = format!(
                            "Verified {} backup(s): {} unchanged, {} modified in the bundle",
                            verify.checked, verify.unchanged, verify.modified
                        );
                        if !verify.damaged.is_empty() {
                            line.push_str(&format!(", {} damaged", verify.damaged.len()));
                        }
                        if !verify.missing.is_empty() {
                            line.push_str(&format!(", {} missing", verify.missing.len()));
                        }
                        line.push('.');
                        small_text(ui, line);
                        for failed in verify.damaged.iter().take(2) {
                            ui.label(
                                RichText::new(format!("{}: {}", failed.path, failed.error))
                                    .size(11.5)
                                    .color(crate::theme::text_ink(ui, RED)),
                            );
                        }
                    }
                    if self.roblox_running {
                        ui.label(
                            RichText::new("Quit Roblox before restoring or re-signing.")
                                .size(12.0)
                                .color(crate::theme::text_ink(ui, ORANGE)),
                        );
                    }

                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(!self.assets.busy, egui::Button::new("Check again"))
                            .clicked()
                        {
                            refresh = true;
                        }
                        let has_backups = snapshot.backup.current.is_some();
                        if ui
                            .add_enabled(
                                !self.assets.busy && has_backups && !self.roblox_running,
                                egui::Button::new("Restore backups"),
                            )
                            .clicked()
                        {
                            restore = true;
                        }
                        if ui
                            .add_enabled(
                                !self.assets.busy && !self.roblox_running,
                                egui::Button::new("Re-sign Roblox.app"),
                            )
                            .clicked()
                        {
                            resign = true;
                        }
                        if snapshot.backup_root.is_dir()
                            && ui.button("Open backup folder").clicked()
                        {
                            open_backup = true;
                        }
                    });

                    if self.assets.confirm_restore {
                        ui.add_space(6.0);
                        egui::Frame::new()
                            .fill(p.surface_bg)
                            .stroke(egui::Stroke::new(
                                1.0,
                                crate::theme::text_ink(ui, RED).gamma_multiply(0.55),
                            ))
                            .corner_radius(8)
                            .inner_margin(egui::Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new(
                                        "Restore the backed-up files and re-sign Roblox.app?",
                                    )
                                    .size(12.5)
                                    .strong(),
                                );
                                small_text(
                                    ui,
                                    "Only the files listed in the backup manifest are written, \
                                     then codesign runs. Close Roblox first."
                                        .to_string(),
                                );
                                ui.horizontal(|ui| {
                                    if ui.button("Restore and re-sign").clicked() {
                                        confirm = true;
                                    }
                                    if ui.button("Cancel").clicked() {
                                        cancel = true;
                                    }
                                });
                            });
                    }
                }
                None => {
                    if !self.assets.busy {
                        small_text(
                            ui,
                            "Check Roblox.app to read its version, signature and backup state."
                                .to_string(),
                        );
                        if ui.button("Check Roblox.app").clicked() {
                            refresh = true;
                        }
                    }
                }
            }
        });

        if refresh {
            self.refresh_bundle_state();
        }
        if restore {
            self.assets.confirm_restore = true;
        }
        if cancel {
            self.assets.confirm_restore = false;
        }
        if confirm {
            self.run_bundle_action(crate::roblox_bundle::BundleAction::Restore);
        }
        if resign {
            self.run_bundle_action(crate::roblox_bundle::BundleAction::Resign);
        }
        if open_backup {
            if let Some(snapshot) = self.assets.snapshot.as_ref() {
                let _ = open::that(&snapshot.backup_root);
            }
        }
    }

    /// Bloxstrap/Fishstrap import: reads their JSON, previews the merge, and writes only
    /// CREBLOX config plus the user-level Roblox preferences file.
    fn strap_import_card(&mut self, ui: &mut egui::Ui) {
        let mut pick_folder = false;
        let mut pick_file = false;
        let mut import = false;
        let mut cancel = false;
        card_frame(ui, 18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Import from Bloxstrap or Fishstrap")
                    .size(15.0)
                    .strong(),
            );
            small_text(
                ui,
                "Reads Settings.json and Modifications/ClientSettings/ClientAppSettings.json from a folder you choose. FastFlags merge into your custom flags; the FPS cap, FPS counter, MSAA, quality and Discord Rich Presence become CREBLOX settings. Nothing is uploaded and nothing inside Roblox.app is written."
                    .to_string(),
            );
            ui.horizontal_wrapped(|ui| {
                if ui.button("Choose folder…").clicked() {
                    pick_folder = true;
                }
                if ui.button("Choose Settings.json…").clicked() {
                    pick_file = true;
                }
            });
            if self.extras.strap_busy {
                small_text(ui, "Reading…".to_string());
            }
            if let Some(error) = self.extras.strap_error.as_ref() {
                ui.label(
                    RichText::new(error)
                        .size(12.0)
                        .color(crate::theme::text_ink(ui, RED)),
                );
            }
            if let Some(plan) = self.extras.strap_plan.as_ref() {
                let counts = plan.merge_counts(&self.fastflags.custom_flags);
                ui.add_space(6.0);
                let mut files = Vec::new();
                if plan.settings_path.is_some() {
                    files.push("Settings.json");
                }
                if plan.flags_path.is_some() {
                    files.push("ClientAppSettings.json");
                }
                if !files.is_empty() {
                    small_text(ui, format!("Read {}", files.join(" + ")));
                }
                ui.label(
                    RichText::new(format!(
                        "{} · {} FastFlags · {} new, {} changed, {} unchanged",
                        plan.source,
                        plan.flags.len(),
                        counts.added,
                        counts.updated,
                        counts.unchanged
                    ))
                    .size(12.5)
                    .strong(),
                );
                let mut mapped = Vec::new();
                if let Some(fps) = plan.target_fps {
                    mapped.push(format!("FPS cap {fps}"));
                }
                if let Some(on) = plan.show_fps {
                    mapped.push(format!("FPS counter {}", if on { "on" } else { "off" }));
                }
                if let Some(samples) = plan.msaa {
                    mapped.push(format!("MSAA {samples}x"));
                }
                if let Some(level) = plan.quality_level {
                    mapped.push(format!("quality {level}"));
                }
                if let Some(on) = plan.discord_rpc {
                    mapped.push(format!(
                        "Discord Rich Presence {}",
                        if on { "on" } else { "off" }
                    ));
                }
                if !mapped.is_empty() {
                    small_text(ui, mapped.join(" · "));
                }
                if !plan.skipped_settings.is_empty() {
                    small_text(
                        ui,
                        format!("Not transferable: {}", plan.skipped_settings.join(", ")),
                    );
                }
                if plan.skipped_values > 0 {
                    small_text(
                        ui,
                        format!(
                            "{} nested value(s) skipped; FastFlags must be booleans, numbers or strings.",
                            plan.skipped_values
                        ),
                    );
                }
                ui.horizontal(|ui| {
                    let total = plan.flags.len() + plan.settings_count();
                    if ui.button(format!("Import {total}")).clicked() {
                        import = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            }
        });
        if pick_folder {
            self.extras.strap_busy = true;
            self.extras.strap_error = None;
            self.spawn(|| crate::types::Msg::StrapPicked(crate::strap_import::pick_folder()));
        }
        if pick_file {
            self.extras.strap_busy = true;
            self.extras.strap_error = None;
            self.spawn(|| crate::types::Msg::StrapPicked(crate::strap_import::pick_file()));
        }
        if cancel {
            self.extras.strap_plan = None;
            self.extras.strap_error = None;
        }
        if import {
            if let Some(plan) = self.extras.strap_plan.take() {
                let counts = plan.merge_counts(&self.fastflags.custom_flags);
                for key in plan.mapped_keys() {
                    self.fastflags.custom_flags.remove(key);
                }
                for (key, value) in &plan.flags {
                    self.fastflags.custom_flags.insert(key.clone(), value.clone());
                }
                if let Some(fps) = plan.target_fps {
                    self.settings.target_fps = Some(fps);
                }
                if let Some(show) = plan.show_fps {
                    self.fastflags.show_fps = show;
                }
                if let Some(samples) = plan.msaa {
                    self.fastflags.msaa = Some(samples);
                }
                if let Some(level) = plan.quality_level {
                    self.fastflags.quality_level = Some(level);
                }
                if let Some(enabled) = plan.discord_rpc {
                    self.settings.discord_rpc_enabled = enabled;
                }
                let _ = save_fastflags(&self.fastflags);
                save_settings(&self.settings);
                let removed = plan.mapped_keys();
                let sync = sync_client_fastflags_user_only(
                    &self.fastflags,
                    self.settings.target_fps,
                    &removed,
                );
                let summary = format!(
                    "Imported {} FastFlags ({} new, {} changed) and {} settings from {}.",
                    plan.flags.len(),
                    counts.added,
                    counts.updated,
                    plan.settings_count(),
                    plan.source
                );
                self.extras.strap_error = None;
                match sync {
                    Ok(()) => {
                        self.status = summary.clone();
                        self.push_toast(
                            crate::types::NotificationSource::Creblox,
                            crate::types::ToastKind::Success,
                            "Settings imported",
                            summary,
                            None,
                            None,
                            None,
                            5.0,
                            true,
                        );
                    }
                    Err(error) => {
                        self.extras.strap_error = Some(error.clone());
                        self.status =
                            format!("{summary} But applying them to Roblox failed: {error}");
                    }
                }
            }
        }
    }

    fn settings_fastflags_card(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);

        card_frame(ui, 18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut changed = false;
            let mut removed_keys: Vec<String> = Vec::new();

            ui.label(RichText::new("FastFlags").size(17.0).strong());
            ui.add_space(8.0);
            ui.label(RichText::new("Preset").size(12.0).color(p.muted));
            ui.add_space(4.0);
            // The three presets share the one segmented control instead of three loose
            // buttons, so the active preset is visible at a glance. `segmented_click` also
            // reports a click on the segment that is already selected: Reset must still
            // clear a hand-edited config, which reads as the Reset state.
            let mut preset = self.fastflags.preset_index();
            let mut preset_note: Option<(&'static str, &'static str)> = None;
            if let Some(chosen) = segmented_click(
                ui,
                "fastflags_preset",
                &["Max FPS", "Quality", "Reset"],
                &mut preset,
            ) {
                match chosen {
                    0 => {
                        self.fastflags.apply_competitive_preset();
                        preset_note = Some((
                            "Max FPS preset applied",
                            "Competitive renderer, Voxel lighting and shadows off.",
                        ));
                    }
                    1 => {
                        self.fastflags.apply_quality_preset();
                        preset_note = Some((
                            "Quality preset applied",
                            "Automatic renderer and Future lighting, full quality.",
                        ));
                    }
                    _ => {
                        for k in self.fastflags.custom_flags.keys() {
                            removed_keys.push(k.clone());
                        }
                        self.fastflags.reset_all();
                        preset_note = Some((
                            "FastFlags reset",
                            "Every built-in and custom FastFlag was cleared.",
                        ));
                    }
                }
                changed = true;
            }
            ui.add_space(10.0);

            ui.horizontal_wrapped(|ui| {
                ui.label("Renderer:");
                let prev_ren = self.fastflags.renderer;
                egui::ComboBox::from_id_salt("ff_renderer")
                    .selected_text(self.fastflags.renderer.label())
                    .show_ui(ui, |ui| {
                        for mode in RendererMode::ALL {
                            ui.selectable_value(&mut self.fastflags.renderer, mode, mode.label());
                        }
                    });
                if self.fastflags.renderer != prev_ren {
                    changed = true;
                }

                ui.add_space(12.0);
                ui.label("Lighting:");
                let prev_light = self.fastflags.lighting;
                egui::ComboBox::from_id_salt("ff_lighting")
                    .selected_text(self.fastflags.lighting.label())
                    .show_ui(ui, |ui| {
                        for mode in LightingMode::ALL {
                            ui.selectable_value(&mut self.fastflags.lighting, mode, mode.label());
                        }
                    });
                if self.fastflags.lighting != prev_light {
                    changed = true;
                }
            });

            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.label("Anti-aliasing (MSAA):");
                let prev_msaa = self.fastflags.msaa;
                egui::ComboBox::from_id_salt("ff_msaa")
                    .selected_text(match self.fastflags.msaa {
                        None => "Default".to_string(),
                        Some(n) => format!("{n}x"),
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.fastflags.msaa, None, "Default");
                        for n in [1u8, 2, 4, 8] {
                            ui.selectable_value(&mut self.fastflags.msaa, Some(n), format!("{n}x"));
                        }
                    });
                if self.fastflags.msaa != prev_msaa {
                    changed = true;
                }

                ui.add_space(12.0);
                ui.label("Quality level:");
                let prev_q = self.fastflags.quality_level;
                egui::ComboBox::from_id_salt("ff_quality_level")
                    .selected_text(match self.fastflags.quality_level {
                        None => "Default (in-game slider)".to_string(),
                        Some(n) => format!("Forced {n}"),
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.fastflags.quality_level,
                            None,
                            "Default (in-game slider)",
                        );
                        for n in 1u8..=21 {
                            ui.selectable_value(
                                &mut self.fastflags.quality_level,
                                Some(n),
                                format!("Forced {n}"),
                            );
                        }
                    });
                if self.fastflags.quality_level != prev_q {
                    changed = true;
                }
            });
            ui.add_space(8.0);
            let prev = (
                self.fastflags.disable_shadows,
                self.fastflags.low_quality_textures,
                self.fastflags.disable_post_fx,
                self.fastflags.disable_grass,
                self.fastflags.disable_telemetry,
                self.fastflags.show_fps,
            );
            toggle_switch(
                ui,
                &mut self.fastflags.disable_shadows,
                "Disable player & world shadows",
            );
            toggle_switch(
                ui,
                &mut self.fastflags.low_quality_textures,
                "Low texture quality",
            );
            toggle_switch(
                ui,
                &mut self.fastflags.disable_post_fx,
                "Disable post-processing (bloom/blur)",
            );
            toggle_switch(ui, &mut self.fastflags.disable_grass, "Disable 3D grass");
            toggle_switch(
                ui,
                &mut self.fastflags.disable_telemetry,
                "Disable telemetry",
            );
            toggle_switch(
                ui,
                &mut self.fastflags.show_fps,
                "Show Roblox's built-in FPS counter in game",
            );
            if prev
                != (
                    self.fastflags.disable_shadows,
                    self.fastflags.low_quality_textures,
                    self.fastflags.disable_post_fx,
                    self.fastflags.disable_grass,
                    self.fastflags.disable_telemetry,
                    self.fastflags.show_fps,
                )
            {
                changed = true;
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.label(RichText::new("Custom Flags").size(14.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(if self.ff_json_open {
                            "Hide JSON"
                        } else {
                            "JSON"
                        })
                        .clicked()
                    {
                        self.ff_json_open = !self.ff_json_open;
                        if self.ff_json_open && self.ff_json_buf.trim().is_empty() {
                            self.ff_json_buf = export_effective_flags_json(
                                &self.fastflags,
                                self.settings.target_fps,
                            );
                        }
                    }
                });
            });
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.ff_new_key)
                        .hint_text("FFlag name")
                        .desired_width(230.0),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.ff_new_val)
                        .hint_text("Value")
                        .desired_width(120.0),
                );
                if ui.button("Add").clicked() {
                    let key = self.ff_new_key.trim().to_string();
                    if key.is_empty() {
                        self.ff_err = Some("Enter a FastFlag name.".to_string());
                    } else {
                        let val = if self.ff_new_val.trim().is_empty() {
                            serde_json::Value::Bool(true)
                        } else {
                            parse_flag_value(&self.ff_new_val)
                        };
                        self.fastflags.custom_flags.insert(key, val);
                        self.ff_new_key.clear();
                        self.ff_new_val.clear();
                        self.ff_err = None;
                        changed = true;
                    }
                }
            });

            if !self.fastflags.custom_flags.is_empty() {
                ui.add_space(6.0);
                let entries: Vec<(String, serde_json::Value)> = self
                    .fastflags
                    .custom_flags
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                for (k, v) in entries {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&k).monospace().size(12.0));
                        ui.label(RichText::new("=").color(p.muted));
                        ui.label(
                            RichText::new(format_flag_value(&v))
                                .monospace()
                                .size(12.0)
                                .color(p.muted),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button(
                                    RichText::new("Remove")
                                        .size(11.0)
                                        .color(crate::theme::text_ink(ui, RED)),
                                )
                                .clicked()
                            {
                                self.fastflags.custom_flags.remove(&k);
                                removed_keys.push(k.clone());
                                changed = true;
                            }
                        });
                    });
                }
            }

            if self.ff_json_open {
                ui.add_space(6.0);
                ui.add(
                    egui::TextEdit::multiline(&mut self.ff_json_buf)
                        .font(egui::TextStyle::Monospace)
                        .desired_rows(6)
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button("Import JSON").clicked() {
                        match import_custom_flags_json(&self.ff_json_buf, &mut self.fastflags) {
                            Ok(n) => {
                                self.ff_err = None;
                                self.status = format!("Imported {n} FastFlags.");
                                changed = true;
                            }
                            Err(e) => self.ff_err = Some(e),
                        }
                    }
                    if ui.button("Load Current").clicked() {
                        self.ff_json_buf =
                            export_effective_flags_json(&self.fastflags, self.settings.target_fps);
                        self.ff_err = None;
                    }
                    if ui.button("Copy").clicked() {
                        ui.ctx().copy_text(export_effective_flags_json(
                            &self.fastflags,
                            self.settings.target_fps,
                        ));
                        self.status = "Copied FastFlags JSON.".to_string();
                    }
                });
            }

            if let Some(err) = &self.ff_err {
                ui.add_space(4.0);
                ui.colored_label(crate::theme::text_ink(ui, RED), err);
            }

            if changed {
                if let Err(e) = save_fastflags(&self.fastflags) {
                    self.ff_err = Some(format!("Failed saving fastflags.json: {e}"));
                } else {
                    self.player_path = find_player();
                    let removed_refs: Vec<&str> = removed_keys.iter().map(String::as_str).collect();
                    match sync_client_fastflags(
                        &self.fastflags,
                        self.settings.target_fps,
                        &removed_refs,
                    ) {
                        Ok(()) => {
                            self.ff_err = None;
                            self.status = "FastFlags updated.".to_string();
                            if let Some((title, body)) = preset_note {
                                self.toast(title, body);
                            }
                        }
                        Err(e) => {
                            self.ff_err = Some(e);
                        }
                    }
                }
            }
        });
    }

    fn settings_theme_card(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        let accent = accent_color(ui);
        let accent_fg = if is_dark_color([accent.r(), accent.g(), accent.b()]) {
            Color32::WHITE
        } else {
            Color32::from_rgb(16, 19, 26)
        };
        let mut changed = false;

        card_frame(ui, 18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let def_s = Settings::default();
            let has_custom = self.settings.bg_mode != BgMode::ThemeDefault
                || self.settings.text_mode != TextColorMode::Auto
                || self.settings.glass_edition
                || self.settings.corner_roundness != def_s.corner_roundness
                || self.settings.borders_color.is_some()
                || self.settings.profile_color.is_some()
                || self.settings.friends_color.is_some()
                || self.settings.games_border_color.is_some()
                || self.settings.text_border_color.is_some();

            ui.horizontal(|ui| {
                ui.label(RichText::new("Theme").size(17.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if has_custom && ui.button("Reset to Default").clicked() {
                        self.settings.bg_mode = BgMode::ThemeDefault;
                        self.settings.text_mode = TextColorMode::Auto;
                        self.settings.glass_edition = false;
                        self.settings.glass_opacity = def_s.glass_opacity;
                        self.settings.glass_highlight = def_s.glass_highlight;
                        self.settings.corner_roundness = def_s.corner_roundness;
                        self.settings.borders_color = None;
                        self.settings.profile_color = None;
                        self.settings.friends_color = None;
                        self.settings.games_border_color = None;
                        self.settings.text_border_color = None;
                        changed = true;
                    }
                });
            });
            ui.add_space(8.0);

            // 1. Simple 1-click theme chips
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                ui.label(RichText::new("Style:").color(p.muted));
                for pack in THEME_PRESETS {
                    let is_active = self.settings.bg_mode == pack.bg_mode
                        && self.settings.borders_color == pack.borders
                        && self.settings.profile_color == pack.profile
                        && self.settings.friends_color == pack.friends
                        && self.settings.games_border_color == pack.games
                        && self.settings.text_border_color == pack.text_border
                        && if pack.bg_mode == BgMode::ThemeDefault {
                            effective_dark_mode(&self.settings) == pack.dark
                        } else {
                            self.settings.bg_color == pack.bg_color
                        };

                    let dot = Color32::from_rgb(pack.accent[0], pack.accent[1], pack.accent[2]);
                    // A miniature of the real UI: chrome strip, canvas, one card and the
                    // preset accent. It answers "what will this look like?" without making
                    // the user apply all six in turn.
                    let preview = Palette::of(pack.dark);
                    let canvas = if pack.bg_mode == BgMode::ThemeDefault {
                        preview.bg
                    } else {
                        Color32::from_rgb(pack.bg_color[0], pack.bg_color[1], pack.bg_color[2])
                    };
                    let resp = egui::Frame::new()
                        .fill(if is_active {
                            p.selected_bg
                        } else {
                            p.surface_bg
                        })
                        .stroke(egui::Stroke::new(
                            if is_active { 1.5 } else { 1.0 },
                            if is_active { accent } else { p.border },
                        ))
                        .corner_radius(8)
                        .inner_margin(6)
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 5.0;
                                let (rect, _) =
                                    ui.allocate_exact_size(egui::vec2(96.0, 58.0), Sense::hover());
                                let painter = ui.painter_at(rect);
                                painter.rect_filled(rect, 6.0, canvas);
                                let chrome = egui::Rect::from_min_size(
                                    rect.min,
                                    egui::vec2(rect.width(), 13.0),
                                );
                                painter.rect_filled(
                                    chrome,
                                    egui::CornerRadius {
                                        nw: 6,
                                        ne: 6,
                                        sw: 0,
                                        se: 0,
                                    },
                                    preview.chrome_bg,
                                );
                                painter.rect_filled(
                                    egui::Rect::from_min_size(
                                        egui::pos2(rect.left() + 7.0, rect.top() + 5.0),
                                        egui::vec2(18.0, 3.0),
                                    ),
                                    2.0,
                                    dot,
                                );
                                let card = egui::Rect::from_min_size(
                                    egui::pos2(rect.left() + 7.0, rect.top() + 21.0),
                                    egui::vec2(rect.width() - 14.0, 29.0),
                                );
                                painter.rect(
                                    card,
                                    4.0,
                                    preview.card_bg,
                                    egui::Stroke::new(1.0, preview.border),
                                    egui::StrokeKind::Inside,
                                );
                                painter.rect_filled(
                                    egui::Rect::from_min_size(
                                        egui::pos2(card.left() + 6.0, card.top() + 6.0),
                                        egui::vec2(16.0, 16.0),
                                    ),
                                    4.0,
                                    dot.gamma_multiply(0.75),
                                );
                                painter.rect_filled(
                                    egui::Rect::from_min_size(
                                        egui::pos2(card.left() + 27.0, card.top() + 7.0),
                                        egui::vec2(card.width() - 36.0, 3.0),
                                    ),
                                    1.5,
                                    preview.text.gamma_multiply(0.7),
                                );
                                painter.rect_filled(
                                    egui::Rect::from_min_size(
                                        egui::pos2(card.left() + 27.0, card.top() + 14.0),
                                        egui::vec2((card.width() - 36.0) * 0.62, 2.0),
                                    ),
                                    1.0,
                                    preview.muted.gamma_multiply(0.7),
                                );
                                painter.rect_stroke(
                                    rect,
                                    6.0,
                                    egui::Stroke::new(1.0, preview.border),
                                    egui::StrokeKind::Inside,
                                );
                                ui.label(
                                    RichText::new(pack.name)
                                        .size(12.5)
                                        .strong()
                                        .color(if is_active { p.text } else { p.muted }),
                                );
                            });
                        })
                        .response
                        .interact(Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);

                    if resp.clicked() {
                        self.settings.dark = pack.dark;
                        self.settings.bg_mode = pack.bg_mode;
                        if pack.bg_mode == BgMode::SolidColor {
                            self.settings.bg_color = pack.bg_color;
                        }
                        self.settings.text_mode = pack.text_mode;
                        self.settings.borders_color = pack.borders;
                        self.settings.profile_color = pack.profile;
                        self.settings.friends_color = pack.friends;
                        self.settings.games_border_color = pack.games;
                        self.settings.text_border_color = pack.text_border;
                        changed = true;
                    }
                }

                // Toggleable Liquid Glass UI chip (works on top of any style/background)
                let glass_active = self.settings.glass_edition;
                let glass_label = if glass_active {
                    "Liquid Glass: ON"
                } else {
                    "Liquid Glass: OFF"
                };
                let glass_resp = egui::Frame::new()
                    .fill(if glass_active {
                        p.selected_bg
                    } else {
                        p.surface_bg
                    })
                    .stroke(egui::Stroke::new(
                        if glass_active { 1.5 } else { 1.0 },
                        if glass_active { accent } else { p.border },
                    ))
                    .corner_radius(8)
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (dr, _) =
                                ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
                            let ring_col = if glass_active { accent } else { p.muted };
                            ui.painter().circle_stroke(
                                dr.center(),
                                4.2,
                                egui::Stroke::new(1.5, ring_col),
                            );
                            ui.label(RichText::new(glass_label).size(12.5).strong());
                        });
                    })
                    .response
                    .interact(Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if glass_resp.clicked() {
                    self.settings.glass_edition = !self.settings.glass_edition;
                    changed = true;
                }
            });

            ui.add_space(10.0);

            // 2. Simple Mode + Background switcher
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                ui.label(RichText::new("Mode:").color(p.muted));
                let active_dark = effective_dark_mode(&self.settings);
                for (dark_opt, label) in [(false, "Light"), (true, "Dark")] {
                    let selected = active_dark == dark_opt;
                    let btn = egui::Button::new(
                        RichText::new(label).size(12.5).strong().color(if selected {
                            accent_fg
                        } else {
                            p.text
                        }),
                    )
                    .fill(if selected { accent } else { p.surface_bg })
                    .corner_radius(7);
                    if ui.add(btn).clicked() && !selected {
                        self.settings.dark = dark_opt;
                        self.settings.text_mode = TextColorMode::Auto;
                        changed = true;
                    }
                }

                ui.add_space(10.0);
                ui.label(RichText::new("Background:").color(p.muted));
                for (mode_opt, label) in [
                    (BgMode::ThemeDefault, "Default"),
                    (BgMode::SolidColor, "Solid Color"),
                    (BgMode::Wallpaper, "Wallpaper"),
                ] {
                    let selected = self.settings.bg_mode == mode_opt;
                    let btn = egui::Button::new(
                        RichText::new(label).size(12.5).strong().color(if selected {
                            accent_fg
                        } else {
                            p.text
                        }),
                    )
                    .fill(if selected { accent } else { p.surface_bg })
                    .corner_radius(7);
                    if ui.add(btn).clicked() && !selected {
                        self.settings.bg_mode = mode_opt;
                        self.settings.text_mode = TextColorMode::Auto;
                        if mode_opt == BgMode::SolidColor {
                            self.settings.dark = is_dark_color(self.settings.bg_color);
                        }
                        changed = true;
                        if mode_opt == BgMode::Wallpaper
                            && self.wallpaper_tex.is_none()
                            && !self.settings.bg_wallpaper.trim().is_empty()
                        {
                            let path = self.settings.bg_wallpaper.clone();
                            self.request_wallpaper_load(path);
                        }
                    }
                }
            });

            if self.settings.bg_mode == BgMode::SolidColor {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label("Background color:");
                    if ui
                        .color_edit_button_srgb(&mut self.settings.bg_color)
                        .changed()
                    {
                        self.settings.dark = is_dark_color(self.settings.bg_color);
                        self.settings.text_mode = TextColorMode::Auto;
                        changed = true;
                    }
                    let [r, g, b] = self.settings.bg_color;
                    ui.label(
                        RichText::new(format!("#{r:02X}{g:02X}{b:02X}"))
                            .monospace()
                            .size(12.0)
                            .color(p.muted),
                    );
                });
            } else if self.settings.bg_mode == BgMode::Wallpaper {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Choose Image...").clicked() {
                        self.open_wallpaper_picker();
                    }
                    if !self.settings.bg_wallpaper.is_empty() && ui.button("Clear").clicked() {
                        self.settings.bg_wallpaper.clear();
                        self.settings.bg_mode = BgMode::ThemeDefault;
                        self.wallpaper_tex = None;
                        self.wallpaper_err = None;
                        changed = true;
                    }
                    ui.add_space(8.0);
                    ui.label("Dim:");
                    let mut pct = (self.settings.bg_overlay * 100.0).round();
                    if ui
                        .add(egui::Slider::new(&mut pct, 0.0..=85.0).suffix("%"))
                        .changed()
                    {
                        self.settings.bg_overlay = (pct / 100.0).clamp(0.0, 0.85);
                        changed = true;
                    }
                });
                if let Some(err) = &self.wallpaper_err {
                    ui.colored_label(crate::theme::text_ink(ui, RED), err);
                }
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui
                    .checkbox(
                        &mut self.settings.glass_edition,
                        RichText::new(
                            "Glass Liquid Edition (translucent frosted UI cards & liquid sheen)",
                        )
                        .strong(),
                    )
                    .changed()
                {
                    changed = true;
                }
            });
            if self.settings.glass_edition {
                ui.add_space(6.0);
                egui::Frame::new()
                    .fill(p.surface_bg)
                    .stroke(egui::Stroke::new(1.0, p.border))
                    .corner_radius(10)
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(12.0, 6.0);
                            ui.horizontal(|ui| {
                                ui.label("Glass frost:");
                                let mut pct = (self.settings.glass_opacity * 100.0).round();
                                if ui
                                    .add(egui::Slider::new(&mut pct, 20.0..=92.0).suffix("%"))
                                    .changed()
                                {
                                    self.settings.glass_opacity = (pct / 100.0).clamp(0.20, 0.92);
                                    changed = true;
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("Liquid sheen:");
                                let mut sheen_pct = (self.settings.glass_highlight * 100.0).round();
                                if ui
                                    .add(egui::Slider::new(&mut sheen_pct, 0.0..=100.0).suffix("%"))
                                    .changed()
                                {
                                    self.settings.glass_highlight =
                                        (sheen_pct / 100.0).clamp(0.0, 1.0);
                                    changed = true;
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("Card roundness:");
                                let mut r_val = self.settings.corner_roundness as f32;
                                if ui
                                    .add(
                                        egui::Slider::new(&mut r_val, 6.0..=22.0)
                                            .step_by(1.0)
                                            .suffix(" px"),
                                    )
                                    .changed()
                                {
                                    self.settings.corner_roundness =
                                        (r_val.round() as u8).clamp(6, 22);
                                    changed = true;
                                }
                            });
                        });
                    });
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            // 3. Clean tabbed Preview (Home | Profile | Login)
            self.settings_theme_showcase(ui, p, accent);

            ui.add_space(10.0);

            // 4. Optional Borders drawer (closed by default so it stays simple!)
            if self.settings_border_colors_section(ui, p) {
                changed = true;
            }
        });

        if changed {
            save_settings(&self.settings);
            apply_theme(ui.ctx(), &self.settings);
        }
    }

    fn settings_border_colors_section(&mut self, ui: &mut egui::Ui, p: Palette) -> bool {
        let mut changed = false;
        let toggle_id = egui::Id::NULL.with("settings_borders_drawer_open");
        let mut is_open = ui
            .ctx()
            .data(|d| d.get_temp::<bool>(toggle_id))
            .unwrap_or(false);

        ui.horizontal(|ui| {
            let arrow = if is_open { "▾" } else { "▸" };
            let r = ui.add(
                egui::Label::new(
                    RichText::new(format!("{arrow} Border Colors (optional)"))
                        .size(13.0)
                        .color(p.muted),
                )
                .sense(Sense::click()),
            );
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                is_open = !is_open;
                ui.ctx().data_mut(|d| d.insert_temp(toggle_id, is_open));
            }
        });

        if !is_open {
            return false;
        }

        ui.add_space(6.0);
        let rows = [
            ("Borders", self.settings.borders_color, p.border, 0u8),
            ("Profile", self.settings.profile_color, p.profile_border, 1),
            ("Friends", self.settings.friends_color, p.friends_border, 2),
            ("Games", self.settings.games_border_color, p.games_border, 3),
            (
                "Text boxes",
                self.settings.text_border_color,
                p.text_border,
                4,
            ),
        ];
        for (label, cur, fallback, slot_id) in rows {
            ui.horizontal(|ui| {
                ui.add_sized([90.0, 20.0], egui::Label::new(label));
                let mut rgb = cur.unwrap_or([fallback.r(), fallback.g(), fallback.b()]);
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    match slot_id {
                        0 => self.settings.borders_color = Some(rgb),
                        1 => self.settings.profile_color = Some(rgb),
                        2 => self.settings.friends_color = Some(rgb),
                        3 => self.settings.games_border_color = Some(rgb),
                        _ => self.settings.text_border_color = Some(rgb),
                    }
                    changed = true;
                }
                if cur.is_some() && ui.small_button("Reset").clicked() {
                    match slot_id {
                        0 => self.settings.borders_color = None,
                        1 => self.settings.profile_color = None,
                        2 => self.settings.friends_color = None,
                        3 => self.settings.games_border_color = None,
                        _ => self.settings.text_border_color = None,
                    }
                    changed = true;
                }
            });
        }
        changed
    }

    fn settings_advanced_card(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        card_frame(ui, 18).show(ui, |ui| {
            ui.set_width(ui.available_width());

            let header = ui.horizontal(|ui| {
                let angle = if self.settings_advanced_open {
                    std::f32::consts::FRAC_PI_2
                } else {
                    0.0
                };
                let chevron =
                    egui::Image::new(egui::include_image!("../../assets/icon_arrow_right.png"))
                        .fit_to_exact_size(egui::vec2(12.0, 12.0))
                        .rotate(angle, egui::Vec2::splat(0.5))
                        .tint(p.muted);
                let arrow_resp = ui.add(chevron.sense(Sense::click()));
                let title_resp = ui.add(
                    egui::Label::new(RichText::new("Advanced").size(17.0).strong())
                        .sense(Sense::click()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let summary = if self.settings_advanced_open {
                        "Hide"
                    } else {
                        "Roblox Links  •  Data & Cache"
                    };
                    ui.add(
                        egui::Label::new(RichText::new(summary).size(12.0).color(p.muted))
                            .sense(Sense::click()),
                    )
                })
                .inner
                .clicked()
                    || arrow_resp.clicked()
                    || title_resp.clicked()
            });

            if header.response.hovered() && !crate::ui::widgets::fast_scrolling(ui) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if header.inner {
                self.settings_advanced_open = !self.settings_advanced_open;
            }

            if self.settings_advanced_open {
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);

                // Roblox Links subsection
                ui.label(RichText::new("Roblox Links").size(15.0).strong());
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Make the launcher open when you click Play on roblox.com.")
                        .color(p.muted),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Active handler:").color(p.muted));
                    ui.label(RichText::new(&self.handler).strong());
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Use the launcher for Roblox links").clicked() {
                        self.status = register().unwrap_or_else(|e| format!("Error: {e}"));
                        self.handler = handler_status();
                    }
                    if ui.button("Restore original").clicked() {
                        self.status = restore().unwrap_or_else(|e| format!("Error: {e}"));
                        self.handler = handler_status();
                    }
                });

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(10.0);

                // Data & Cache subsection
                ui.label(RichText::new("Data & Cache").size(15.0).strong());
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Refresh games").clicked() {
                        self.force_refresh_games();
                    }
                    if ui.button("Clear Continue list").clicked() {
                        self.just_launched.clear();
                        self.recent_ids.clear();
                        self.recent.clear();
                        write_ids("recent.txt", &self.recent_ids);
                    }
                    if ui.button("Open data folder").clicked() {
                        let _ = open::that(data_dir());
                    }
                });
                ui.add_space(6.0);
                small_text(ui, format!("Saved in {}", data_dir().display()));
            }
        });
    }

    fn settings_theme_showcase(&self, ui: &mut egui::Ui, p: Palette, accent: Color32) {
        let tab_id = egui::Id::NULL.with("settings_preview_tab");
        let mut tab: u8 = ui.ctx().data(|d| d.get_temp(tab_id)).unwrap_or(0);

        ui.horizontal(|ui| {
            ui.label(RichText::new("Preview:").color(p.muted));
            for (idx, label) in [(0u8, "Home"), (1, "Profile"), (2, "Login")] {
                if ui.selectable_label(tab == idx, label).clicked() {
                    tab = idx;
                    ui.ctx().data_mut(|d| d.insert_temp(tab_id, tab));
                }
            }
        });
        ui.add_space(6.0);

        let card_w = ui.available_width().min(360.0);
        let preview_h = 136.0_f32;
        let dark = effective_dark_mode(&self.settings);
        let animated = self.settings.animated_backgrounds && self.settings.animations_enabled;
        let t = if animated {
            ui.input(|i| i.time as f32)
        } else {
            0.0
        };
        if tab == 2 && animated {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        }

        let paint_base = |ui: &mut egui::Ui, rect: egui::Rect| {
            let painter = ui.painter();
            painter.rect_filled(rect, CornerRadius::same(10), p.bg);
            if self.settings.bg_mode == BgMode::SolidColor {
                let [r, g, b] = self.settings.bg_color;
                painter.rect_filled(rect, CornerRadius::same(10), Color32::from_rgb(r, g, b));
            } else if self.settings.bg_mode == BgMode::Wallpaper {
                let base = Palette::of(dark).bg;
                painter.rect_filled(rect, CornerRadius::same(10), base);
                if let Some((_, tex)) = &self.wallpaper_tex {
                    let mut clipped = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                    clipped.set_clip_rect(rect.intersect(ui.clip_rect()));
                    egui::Image::new(tex)
                        .corner_radius(CornerRadius::same(10))
                        .paint_at(&clipped, rect);
                    let overlay_col = if dark {
                        Color32::from_black_alpha((self.settings.bg_overlay * 255.0).round() as u8)
                    } else {
                        Color32::from_white_alpha((self.settings.bg_overlay * 255.0).round() as u8)
                    };
                    clipped
                        .painter()
                        .rect_filled(rect, CornerRadius::same(10), overlay_col);
                }
            }
        };

        let draw_home = |ui: &mut egui::Ui, w: f32| {
            ui.vertical(|ui| {
                ui.set_width(w);
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(w, preview_h), egui::Sense::hover());
                paint_base(ui, rect);
                let painter = ui.painter_at(rect);

                // Top bar
                let top_h = 20.0;
                let top_rect = egui::Rect::from_min_max(
                    rect.min,
                    egui::pos2(rect.right(), rect.top() + top_h),
                );
                painter.rect_filled(
                    top_rect,
                    CornerRadius {
                        nw: 10,
                        ne: 10,
                        sw: 0,
                        se: 0,
                    },
                    p.card_bg,
                );
                painter.line_segment(
                    [top_rect.left_bottom(), top_rect.right_bottom()],
                    egui::Stroke::new(1.0, p.border),
                );
                // Search pill (text_border)
                let search_rect = egui::Rect::from_min_size(
                    egui::pos2(rect.left() + 48.0, rect.top() + 4.5),
                    egui::vec2((w - 86.0).max(36.0), 11.0),
                );
                painter.rect_filled(search_rect, CornerRadius::same(5), p.surface_bg);
                painter.rect_stroke(
                    search_rect,
                    CornerRadius::same(5),
                    egui::Stroke::new(1.0, p.text_border),
                    egui::StrokeKind::Inside,
                );
                painter.circle_filled(
                    egui::pos2(rect.right() - 12.0, top_rect.center().y),
                    5.0,
                    accent,
                );

                // Left sidebar
                let side_w = 38.0;
                let side_rect = egui::Rect::from_min_max(
                    egui::pos2(rect.left(), top_rect.bottom()),
                    egui::pos2(rect.left() + side_w, rect.bottom()),
                );
                painter.rect_filled(
                    side_rect,
                    CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: 10,
                        se: 0,
                    },
                    p.card_bg,
                );
                painter.line_segment(
                    [side_rect.right_top(), side_rect.right_bottom()],
                    egui::Stroke::new(1.0, p.border),
                );
                for idx in 0..4 {
                    let y = side_rect.top() + 8.0 + idx as f32 * 15.0;
                    let pill = egui::Rect::from_min_size(
                        egui::pos2(side_rect.left() + 5.0, y),
                        egui::vec2(side_w - 5.0, 10.0),
                    );
                    if idx == 0 {
                        painter.rect_filled(
                            pill,
                            CornerRadius {
                                nw: 4,
                                sw: 4,
                                ne: 0,
                                se: 0,
                            },
                            accent.gamma_multiply(0.26),
                        );
                        painter.rect_filled(
                            egui::Rect::from_min_size(
                                egui::pos2(pill.right() - 2.5, pill.top()),
                                egui::vec2(2.5, pill.height()),
                            ),
                            CornerRadius::ZERO,
                            accent,
                        );
                    } else {
                        painter.rect_filled(
                            pill.shrink2(egui::vec2(2.0, 2.0)),
                            CornerRadius::same(3),
                            p.muted.gamma_multiply(0.28),
                        );
                    }
                }

                // Body: Friends row + Game cards
                let bx = side_rect.right() + 10.0;
                let by = top_rect.bottom() + 8.0;
                painter.rect_filled(
                    egui::Rect::from_min_size(egui::pos2(bx, by), egui::vec2(36.0, 5.0)),
                    CornerRadius::same(2),
                    p.text.gamma_multiply(0.85),
                );
                for f in 0..3 {
                    let fc = egui::Rect::from_min_size(
                        egui::pos2(bx + f as f32 * 30.0, by + 9.0),
                        egui::vec2(24.0, 26.0),
                    );
                    if fc.right() < rect.right() - 6.0 {
                        painter.rect_filled(fc, CornerRadius::same(5), p.friends_card_bg);
                        painter.rect_stroke(
                            fc,
                            CornerRadius::same(5),
                            egui::Stroke::new(1.1, p.friends_border),
                            egui::StrokeKind::Inside,
                        );
                        painter.circle_filled(
                            egui::pos2(fc.center().x, fc.top() + 10.0),
                            5.5,
                            p.muted.gamma_multiply(0.45),
                        );
                        painter.circle_filled(
                            egui::pos2(fc.right() - 5.0, fc.top() + 5.0),
                            2.5,
                            GREEN,
                        );
                    }
                }

                let gy = by + 43.0;
                painter.rect_filled(
                    egui::Rect::from_min_size(egui::pos2(bx, gy), egui::vec2(44.0, 5.0)),
                    CornerRadius::same(2),
                    p.text.gamma_multiply(0.85),
                );
                let gcard_w = ((rect.right() - 10.0 - bx - 8.0) / 2.0).max(40.0);
                for g in 0..2 {
                    let gc = egui::Rect::from_min_size(
                        egui::pos2(bx + g as f32 * (gcard_w + 8.0), gy + 9.0),
                        egui::vec2(gcard_w, 46.0),
                    );
                    painter.rect_filled(gc, CornerRadius::same(6), p.card_bg);
                    painter.rect_stroke(
                        gc,
                        CornerRadius::same(6),
                        egui::Stroke::new(1.1, p.games_border),
                        egui::StrokeKind::Inside,
                    );
                    let thumb =
                        egui::Rect::from_min_max(gc.min, egui::pos2(gc.right(), gc.top() + 26.0));
                    let tcol = if g == 0 { BLUE } else { accent };
                    painter.rect_filled(
                        thumb,
                        CornerRadius {
                            nw: 6,
                            ne: 6,
                            sw: 0,
                            se: 0,
                        },
                        tcol.gamma_multiply(0.55),
                    );
                    painter.rect_filled(
                        egui::Rect::from_min_size(
                            egui::pos2(gc.left() + 5.0, thumb.bottom() + 5.0),
                            egui::vec2((gcard_w - 14.0).max(16.0), 4.0),
                        ),
                        CornerRadius::same(2),
                        p.text.gamma_multiply(0.85),
                    );
                    painter.rect_filled(
                        egui::Rect::from_min_size(
                            egui::pos2(gc.left() + 5.0, thumb.bottom() + 12.0),
                            egui::vec2((gcard_w * 0.55).max(12.0), 3.0),
                        ),
                        CornerRadius::same(2),
                        p.muted.gamma_multiply(0.7),
                    );
                }

                // Outer border
                painter.rect_stroke(
                    rect,
                    CornerRadius::same(10),
                    egui::Stroke::new(1.2, p.border),
                    egui::StrokeKind::Inside,
                );
                ui.add_space(4.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Home").size(12.0).strong().color(p.muted));
                });
            });
        };

        let draw_profile = |ui: &mut egui::Ui, w: f32| {
            ui.vertical(|ui| {
                ui.set_width(w);
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(w, preview_h), egui::Sense::hover());
                paint_base(ui, rect);
                let painter = ui.painter_at(rect);

                // Top bar
                let top_h = 20.0;
                let top_rect = egui::Rect::from_min_max(
                    rect.min,
                    egui::pos2(rect.right(), rect.top() + top_h),
                );
                painter.rect_filled(
                    top_rect,
                    CornerRadius {
                        nw: 10,
                        ne: 10,
                        sw: 0,
                        se: 0,
                    },
                    p.card_bg,
                );
                painter.line_segment(
                    [top_rect.left_bottom(), top_rect.right_bottom()],
                    egui::Stroke::new(1.0, p.border),
                );

                // Left sidebar
                let side_w = 38.0;
                let side_rect = egui::Rect::from_min_max(
                    egui::pos2(rect.left(), top_rect.bottom()),
                    egui::pos2(rect.left() + side_w, rect.bottom()),
                );
                painter.rect_filled(
                    side_rect,
                    CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: 10,
                        se: 0,
                    },
                    p.card_bg,
                );
                painter.line_segment(
                    [side_rect.right_top(), side_rect.right_bottom()],
                    egui::Stroke::new(1.0, p.border),
                );
                for idx in 0..4 {
                    let y = side_rect.top() + 8.0 + idx as f32 * 15.0;
                    let pill = egui::Rect::from_min_size(
                        egui::pos2(side_rect.left() + 5.0, y),
                        egui::vec2(side_w - 5.0, 10.0),
                    );
                    if idx == 2 {
                        painter.rect_filled(
                            pill,
                            CornerRadius {
                                nw: 4,
                                sw: 4,
                                ne: 0,
                                se: 0,
                            },
                            accent.gamma_multiply(0.26),
                        );
                        painter.rect_filled(
                            egui::Rect::from_min_size(
                                egui::pos2(pill.right() - 2.5, pill.top()),
                                egui::vec2(2.5, pill.height()),
                            ),
                            CornerRadius::ZERO,
                            accent,
                        );
                    } else {
                        painter.rect_filled(
                            pill.shrink2(egui::vec2(2.0, 2.0)),
                            CornerRadius::same(3),
                            p.muted.gamma_multiply(0.28),
                        );
                    }
                }

                // Profile Header Card (profile_card_bg + profile_border)
                let bx = side_rect.right() + 10.0;
                let bw = (rect.right() - 10.0 - bx).max(60.0);
                let prof_card = egui::Rect::from_min_size(
                    egui::pos2(bx, top_rect.bottom() + 8.0),
                    egui::vec2(bw, 44.0),
                );
                painter.rect_filled(prof_card, CornerRadius::same(7), p.profile_card_bg);
                painter.rect_stroke(
                    prof_card,
                    CornerRadius::same(7),
                    egui::Stroke::new(1.1, p.profile_border),
                    egui::StrokeKind::Inside,
                );
                // Round avatar inside profile
                let av_center = egui::pos2(prof_card.left() + 20.0, prof_card.center().y);
                painter.circle_filled(av_center, 13.0, p.surface_bg);
                painter.circle_stroke(av_center, 13.0, egui::Stroke::new(1.2, p.profile_border));
                painter.circle_filled(av_center, 5.5, p.muted.gamma_multiply(0.55));
                // Name + @handle + verified dot
                painter.rect_filled(
                    egui::Rect::from_min_size(
                        egui::pos2(prof_card.left() + 40.0, prof_card.top() + 12.0),
                        egui::vec2((bw * 0.45).max(28.0), 5.5),
                    ),
                    CornerRadius::same(2),
                    p.text.gamma_multiply(0.9),
                );
                painter.circle_filled(
                    egui::pos2(
                        prof_card.left() + 44.0 + (bw * 0.45).max(28.0),
                        prof_card.top() + 14.5,
                    ),
                    3.0,
                    BLUE,
                );
                painter.rect_filled(
                    egui::Rect::from_min_size(
                        egui::pos2(prof_card.left() + 40.0, prof_card.top() + 22.0),
                        egui::vec2((bw * 0.30).max(20.0), 3.5),
                    ),
                    CornerRadius::same(2),
                    p.muted.gamma_multiply(0.75),
                );

                // Bio / About card (text_border)
                let bio_card = egui::Rect::from_min_size(
                    egui::pos2(bx, prof_card.bottom() + 7.0),
                    egui::vec2(bw, 26.0),
                );
                painter.rect_filled(bio_card, CornerRadius::same(6), p.surface_bg);
                painter.rect_stroke(
                    bio_card,
                    CornerRadius::same(6),
                    egui::Stroke::new(1.1, p.text_border),
                    egui::StrokeKind::Inside,
                );
                painter.rect_filled(
                    egui::Rect::from_min_size(
                        egui::pos2(bio_card.left() + 7.0, bio_card.top() + 7.0),
                        egui::vec2((bw - 24.0).max(20.0), 3.5),
                    ),
                    CornerRadius::same(2),
                    p.text.gamma_multiply(0.75),
                );
                painter.rect_filled(
                    egui::Rect::from_min_size(
                        egui::pos2(bio_card.left() + 7.0, bio_card.top() + 14.0),
                        egui::vec2((bw * 0.55).max(16.0), 3.5),
                    ),
                    CornerRadius::same(2),
                    p.muted.gamma_multiply(0.65),
                );

                // Favorite / Badge chips (games_border)
                let chip_y = bio_card.bottom() + 7.0;
                let chip_w = ((bw - 8.0) / 2.0).max(26.0);
                for c in 0..2 {
                    let chip = egui::Rect::from_min_size(
                        egui::pos2(bx + c as f32 * (chip_w + 8.0), chip_y),
                        egui::vec2(chip_w, 16.0),
                    );
                    painter.rect_filled(chip, CornerRadius::same(5), p.card_bg);
                    painter.rect_stroke(
                        chip,
                        CornerRadius::same(5),
                        egui::Stroke::new(1.0, p.games_border),
                        egui::StrokeKind::Inside,
                    );
                }

                painter.rect_stroke(
                    rect,
                    CornerRadius::same(10),
                    egui::Stroke::new(1.2, p.border),
                    egui::StrokeKind::Inside,
                );
                ui.add_space(4.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Profile").size(12.0).strong().color(p.muted));
                });
            });
        };

        let draw_login = |ui: &mut egui::Ui, w: f32| {
            ui.vertical(|ui| {
                ui.set_width(w);
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(w, preview_h), egui::Sense::hover());
                let painter = ui.painter();
                let login_bg = if dark {
                    Color32::from_rgb(17, 19, 25)
                } else {
                    Color32::from_rgb(245, 246, 250)
                };
                painter.rect_filled(rect, CornerRadius::same(10), login_bg);

                // Real live miniature sideways-scrolling Ferris & Roblox backdrop!
                draw_login_marquee(ui, rect, t, dark, 0.36);

                // Mini centered Login card
                let card_rect = egui::Rect::from_center_size(
                    rect.center(),
                    egui::vec2((w * 0.60).clamp(96.0, 146.0), 88.0),
                );
                let card_bg = if dark {
                    Color32::from_rgba_unmultiplied(21, 25, 34, 242)
                } else {
                    Color32::from_rgba_unmultiplied(255, 253, 250, 245)
                };
                let card_border = if dark {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 26)
                } else {
                    Color32::from_rgba_unmultiplied(255, 130, 72, 70)
                };
                let painter = ui.painter_at(rect);
                painter.rect_filled(
                    card_rect.translate(egui::vec2(0.0, 3.0)),
                    CornerRadius::same(9),
                    Color32::from_black_alpha(if dark { 80 } else { 28 }),
                );
                painter.rect_filled(card_rect, CornerRadius::same(9), card_bg);
                painter.rect_stroke(
                    card_rect,
                    CornerRadius::same(9),
                    egui::Stroke::new(1.0, card_border),
                    egui::StrokeKind::Inside,
                );

                // Mini static logo
                let logo_rect = egui::Rect::from_center_size(
                    egui::pos2(card_rect.center().x, card_rect.top() + 14.0),
                    egui::vec2(14.0, 14.0),
                );
                egui::Image::new(egui::include_image!("../../assets/logo.png"))
                    .paint_at(ui, logo_rect);

                // Mini title + subtitle bars
                painter.rect_filled(
                    egui::Rect::from_center_size(
                        egui::pos2(card_rect.center().x, card_rect.top() + 27.0),
                        egui::vec2(46.0, 4.5),
                    ),
                    CornerRadius::same(2),
                    p.text.gamma_multiply(0.88),
                );
                painter.rect_filled(
                    egui::Rect::from_center_size(
                        egui::pos2(card_rect.center().x, card_rect.top() + 35.0),
                        egui::vec2(64.0, 3.0),
                    ),
                    CornerRadius::same(1),
                    p.muted.gamma_multiply(0.7),
                );

                // Mini white QR square hint + tactile orange button
                let qr_mini = egui::Rect::from_center_size(
                    egui::pos2(card_rect.center().x, card_rect.top() + 52.0),
                    egui::vec2(18.0, 18.0),
                );
                painter.rect_filled(qr_mini, CornerRadius::same(3), Color32::WHITE);
                painter.rect_filled(
                    qr_mini.shrink(4.0),
                    CornerRadius::same(1),
                    Color32::from_rgb(28, 32, 40),
                );

                let btn_rect = egui::Rect::from_center_size(
                    egui::pos2(card_rect.center().x, card_rect.bottom() - 14.0),
                    egui::vec2(card_rect.width() - 28.0, 14.0),
                );
                painter.rect_filled(
                    btn_rect.translate(egui::vec2(0.0, 2.0)),
                    CornerRadius::same(4),
                    Color32::from_rgb(168, 70, 28),
                );
                painter.rect_filled(
                    btn_rect,
                    CornerRadius::same(4),
                    Color32::from_rgb(255, 107, 43),
                );

                painter.rect_stroke(
                    rect,
                    CornerRadius::same(10),
                    egui::Stroke::new(1.2, p.border),
                    egui::StrokeKind::Inside,
                );
                ui.add_space(4.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Login").size(12.0).strong().color(p.muted));
                });
            });
        };

        match tab {
            0 => draw_home(ui, card_w),
            1 => draw_profile(ui, card_w),
            _ => draw_login(ui, card_w),
        }
    }

    fn settings_updates_card(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let p = pal(ui);
        let accent = accent_color(ui);
        let accent_fg = if is_dark_color([accent.r(), accent.g(), accent.b()]) {
            Color32::WHITE
        } else {
            Color32::from_rgb(16, 19, 26)
        };

        card_frame(ui, 18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Launcher Updates").size(17.0).strong());
                ui.add_space(4.0);
                egui::Frame::new()
                    .fill(p.surface_bg)
                    .stroke(egui::Stroke::new(1.0, p.border))
                    .corner_radius(6)
                    .inner_margin(egui::Margin::symmetric(7, 2))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                                .size(11.0)
                                .strong()
                                .color(p.muted),
                        );
                    });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Releases").clicked() {
                        acts.push(Action::OpenUrl(CREBLOX_RELEASES_URL.to_string()));
                    }
                    let check_label = if self.app_update_checking {
                        "Checking..."
                    } else {
                        "Check for Updates"
                    };
                    if ui
                        .add_enabled(
                            !self.app_update_checking && !self.app_update_downloading,
                            egui::Button::new(check_label),
                        )
                        .clicked()
                    {
                        self.check_app_updates(true);
                    }
                });
            });

            ui.add_space(4.0);
            small_text(
                ui,
                "Downloads the latest release from GitHub inside the app. Installing happens when you click Install & Restart, or automatically when Automatic updates is on and no match is running."
                    .to_string(),
            );
            ui.add_space(6.0);
            let prev_auto_check = self.settings.auto_check_updates;
            toggle_switch(
                ui,
                &mut self.settings.auto_check_updates,
                "Check for launcher updates on startup",
            );
            if self.settings.auto_check_updates != prev_auto_check {
                save_settings(&self.settings);
                self.status = if self.settings.auto_check_updates {
                    "Startup launcher update checks enabled.".to_string()
                } else {
                    "Startup launcher update checks disabled — click Check for Updates anytime."
                        .to_string()
                };
            }
            let prev_auto_update = self.settings.auto_update;
            toggle_switch(
                ui,
                &mut self.settings.auto_update,
                "Automatic updates (check every 30 seconds, install and restart outside a match)",
            );
            if self.settings.auto_update != prev_auto_update {
                save_settings(&self.settings);
                self.auto_updater
                    .set_enabled(self.settings.auto_update);
                if self.settings.auto_update {
                    self.auto_updater.retry();
                    self.auto_update_failed_note = None;
                    self.status =
                        "Automatic updates on — checking and installing every release."
                            .to_string();
                } else {
                    self.status = "Automatic updates off — checks stay manual.".to_string();
                }
            }
            if self.settings.auto_update {
                let stage = match self.auto_updater.stage() {
                    crate::auto_update::Stage::Checking => {
                        Some("Checking GitHub for a newer release...")
                    }
                    crate::auto_update::Stage::Downloading => {
                        Some("Downloading and verifying the update automatically...")
                    }
                    crate::auto_update::Stage::Installing => Some("Installing automatically..."),
                    crate::auto_update::Stage::Restarting => {
                        Some("Restarting into the new version...")
                    }
                    crate::auto_update::Stage::WaitingForLobby => {
                        Some("Update ready; installing when your Roblox match ends.")
                    }
                    crate::auto_update::Stage::Failed | crate::auto_update::Stage::Idle => None,
                };
                if let Some(line) = stage {
                    small_text(ui, line.to_string());
                }
            }
            if let Some(failed) = self.auto_update_failed_note.clone() {
                small_text(
                    ui,
                    format!(
                        "Automatic install of {failed} failed; it will not retry all session. \
                         Install & Restart retries now, and a newer release is tried automatically."
                    ),
                );
            }
            let prev_auto_download = self.settings.auto_download_updates;
            toggle_switch(
                ui,
                &mut self.settings.auto_download_updates,
                "Download updates automatically when available (install stays manual)",
            );
            if self.settings.auto_download_updates != prev_auto_download {
                save_settings(&self.settings);
                self.status = if self.settings.auto_download_updates {
                    "Automatic update downloads enabled.".to_string()
                } else {
                    "Manual update downloads — click Download when an update appears.".to_string()
                };
            }

            ui.add_space(8.0);
            if self.update_token_saved {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("GitHub token saved — private repository checks are enabled.")
                            .size(12.0)
                            .color(crate::theme::text_ink(ui, GREEN)),
                    );
                    if ui.small_button("Remove").clicked() {
                        self.clear_update_token();
                    }
                });
            } else {
                small_text(
                    ui,
                    "Private repository? Add a read-only GitHub token (Contents: Read) so the launcher can see its releases. The token is stored in the macOS Keychain, not in settings."
                        .to_string(),
                );
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.update_token_input)
                            .password(true)
                            .hint_text("github_pat_...")
                            .desired_width(250.0),
                    );
                    if ui.button("Save Token").clicked() {
                        self.save_update_token();
                    }
                    if ui.small_button("Create Token").clicked() {
                        acts.push(Action::OpenUrl(
                            "https://github.com/settings/tokens?type=beta".to_string(),
                        ));
                    }
                });
            }

            if self.app_update_downloading {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Downloading update...")
                        .size(12.5)
                        .strong()
                        .color(p.text),
                );
                ui.add_space(4.0);
                let (done, total) = self
                    .app_update_progress
                    .as_ref()
                    .map(|(d, t)| (d.load(Ordering::Relaxed), t.load(Ordering::Relaxed)))
                    .unwrap_or((0, 0));
                let frac = if total > 0 {
                    (done as f32 / total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let bar_text = if total > 0 {
                    format!(
                        "{:.1} / {:.1} MB ({:.0}%)",
                        done as f64 / (1024.0 * 1024.0),
                        total as f64 / (1024.0 * 1024.0),
                        frac * 100.0
                    )
                } else {
                    format!("{:.1} MB downloaded...", done as f64 / (1024.0 * 1024.0))
                };
                ui.add(
                    egui::ProgressBar::new(frac)
                        .text(bar_text)
                        .animate(true)
                        .corner_radius(6),
                );
            } else if let Some(progress) = self.app_update_install.clone() {
                ui.add_space(10.0);
                let stage = progress.stage();
                ui.label(
                    RichText::new(stage.label())
                        .size(12.5)
                        .strong()
                        .color(p.text),
                );
                ui.add_space(4.0);
                ui.add(
                    egui::ProgressBar::new(0.0)
                        .animate(true)
                        .corner_radius(6)
                        .text("Updating CREBLOX"),
                );
                ui.add_space(4.0);
                let log = progress.log();
                let count = log.lock().map(|lines| lines.len()).unwrap_or(0);
                egui::CollapsingHeader::new(format!("Details ({count} lines)"))
                    .id_salt("creblox_update_details")
                    .show(ui, |ui| {
                        // Only the rows on screen are laid out: the installer's log can
                        // run to thousands of lines and every one of them used to be built
                        // on every drawn frame of this box.
                        let row_h = ui
                            .painter()
                            .layout_no_wrap(
                                "0".to_string(),
                                egui::FontId::monospace(11.0),
                                p.muted,
                            )
                            .size()
                            .y;
                        egui::ScrollArea::vertical()
                            .id_salt("creblox_update_log")
                            .max_height(170.0)
                            .stick_to_bottom(true)
                            .show_rows(ui, row_h, count, |ui, rows| {
                                if let Ok(lines) = log.lock() {
                                    for line in lines.get(rows.clone()).unwrap_or(&[]) {
                                        // `show_rows` reserves exactly one row height per
                                        // line, so a long line must not wrap: keep it on a
                                        // single row and offer the cut-off tail on hover.
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(line)
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(p.muted),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(line.as_str());
                                    }
                                }
                            });
                    });
            } else if let Some(rel) = self.app_update_available.clone() {
                ui.add_space(10.0);
                let is_patch = rel.kind == UpdateKind::Patch && rel.zip_url.is_none();
                // A fresh release may be visible before its prebuilt app has uploaded. Keep the
                // card on the wait state so the source fallback cannot start a slow local build.
                let waiting_prebuilt = cfg!(target_os = "macos")
                    && crate::updater::waits_for_prebuilt(&rel)
                    && !crate::updater::cached_update_is_prebuilt(&rel.version);
                let can_zip = cfg!(target_os = "macos")
                    && crate::updater::has_update_zip(&rel)
                    && !waiting_prebuilt;
                let downloaded = can_zip && self.app_update_zip.is_some();
                let already_patched =
                    self.app_patch_applied.as_deref() == Some(rel.version.as_str());
                egui::Frame::new()
                    .fill(p.surface_bg)
                    .stroke(egui::Stroke::new(1.0, GREEN.gamma_multiply(0.55)))
                    .corner_radius(10)
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let heading = if waiting_prebuilt {
                                format!("New version building: v{}", rel.version)
                            } else if downloaded {
                                format!("Update v{} downloaded", rel.version)
                            } else if already_patched {
                                format!("Patch v{} active (no restart needed)", rel.version)
                            } else if is_patch {
                                format!("Small patch ready: v{} (No restart)", rel.version)
                            } else {
                                format!("New version ready: v{}", rel.version)
                            };
                            ui.label(RichText::new(heading).size(13.5).strong().color(crate::theme::text_ink(ui, GREEN)));
                            let download_size = crate::updater::update_download_size(&rel);
                            let shown_size = if download_size > 0 {
                                download_size
                            } else {
                                rel.exe_size
                            };
                            if shown_size > 0 && !already_patched && !waiting_prebuilt {
                                let name_prefix = crate::updater::update_download_name(&rel)
                                    .or(rel.exe_name.as_deref())
                                    .map(|n| format!("{n} · "))
                                    .unwrap_or_default();
                                ui.label(
                                    RichText::new(format!(
                                        "({name_prefix}{:.1} MB)",
                                        shown_size as f64 / (1024.0 * 1024.0)
                                    ))
                                    .size(11.5)
                                    .color(p.muted),
                                );
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if waiting_prebuilt {
                                        ui.label(
                                            RichText::new(
                                                crate::updater::PREBUILT_WAIT_STATUS,
                                            )
                                            .size(11.5)
                                            .color(p.muted),
                                        );
                                    } else if downloaded && !self.app_update_installing {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(format!(
                                                        "Install & Restart v{}",
                                                        rel.version
                                                    ))
                                                    .size(12.0)
                                                    .strong()
                                                    .color(accent_fg),
                                                )
                                                .fill(accent)
                                                .corner_radius(7),
                                            )
                                            .on_hover_text(
                                                "Installs the update and reopens the launcher",
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            self.install_app_update();
                                        }
                                    } else if can_zip {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(format!(
                                                        "Download v{}",
                                                        rel.version
                                                    ))
                                                    .size(12.0)
                                                    .strong()
                                                    .color(accent_fg),
                                                )
                                                .fill(accent)
                                                .corner_radius(7),
                                            )
                                            .on_hover_text(
                                                "Downloads the update inside the launcher; installing is a separate click",
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            self.start_app_update_download(false);
                                        }
                                    } else if already_patched {
                                        if self.app_staged_patch.is_some()
                                            && ui.small_button("Restart Now").clicked()
                                        {
                                            self.start_app_update_download(true);
                                        }
                                    } else if is_patch {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(format!(
                                                        "Apply Patch v{}",
                                                        rel.version
                                                    ))
                                                    .size(12.0)
                                                    .strong()
                                                    .color(accent_fg),
                                                )
                                                .fill(accent)
                                                .corner_radius(7),
                                            )
                                            .on_hover_text(
                                                "Applies patch in background without closing the launcher",
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            self.start_app_update_download(false);
                                        }
                                    } else {
                                        let btn_txt = if rel.exe_url.is_some() {
                                            format!("Update v{}", rel.version)
                                        } else {
                                            format!("Open Release v{}", rel.version)
                                        };
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(btn_txt)
                                                        .size(12.0)
                                                        .strong()
                                                        .color(accent_fg),
                                                )
                                                .fill(accent)
                                                .corner_radius(7),
                                            )
                                            .on_hover_text(
                                                "Closes the launcher, downloads update, and launches automatically",
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            self.start_app_update_download(true);
                                        }
                                    }
                                },
                            );
                        });
                        if !rel.title.is_empty() && rel.title != rel.tag_name {
                            ui.add_space(4.0);
                            ui.label(RichText::new(&rel.title).size(12.5).strong().color(p.text));
                        }
                        if !rel.notes.is_empty() {
                            ui.add_space(6.0);
                            update_card::paint_notes(ui, &rel.notes);
                        }
                    });
            } else if let Some(status) = &self.app_update_status {
                ui.add_space(6.0);
                ui.label(RichText::new(status).size(12.0).color(p.muted));
            }

            if let Some(err) = self.app_update_error.clone() {
                ui.add_space(6.0);
                let build_failed = update_card::is_build_failure(&err);
                let release_url = self
                    .app_update_available
                    .as_ref()
                    .map(|rel| rel.html_url.clone());
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&err).size(12.0).color(crate::theme::text_ink(ui, ORANGE)));
                    if let Some(url) = release_url {
                        if ui.small_button("Download in Browser").clicked() {
                            acts.push(Action::OpenUrl(url));
                        }
                    }
                    if build_failed {
                        let label = if self.app_update_error_open {
                            "Hide Error Log"
                        } else {
                            "View Error Log"
                        };
                        if ui.small_button(label).clicked() {
                            self.app_update_error_open = !self.app_update_error_open;
                        }
                    }
                });
                if build_failed && self.app_update_error_open {
                    ui.add_space(4.0);
                    update_card::paint_log(ui, &self.app_update_error_log);
                }
            }
        });
    }
}

/// The enclosing `.app` of the running launcher, when it was started from one.
fn creblox_bundle_path() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    crate::launcher_shortcuts::enclosing_app(&exe)
}

/// The installed Roblox app bundle, when a player exists.
fn roblox_bundle_path() -> Option<std::path::PathBuf> {
    find_player().and_then(|player| crate::launcher_shortcuts::enclosing_app(&player))
}

/// Opens the native file picker and returns the chosen image path.
fn choose_image_file() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("/usr/bin/osascript")
            .args([
                "-e",
                "POSIX path of (choose file with prompt \"Choose an overlay image\" of type {\"public.image\"})",
            ])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if path.is_empty() { None } else { Some(path) }
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

impl Creblox {
    /// Extras: native tools ported from Voidstrap. FastFlag profiles live here because they
    /// are a layer above the existing editor, not a second FastFlags page.
    fn settings_extras_card(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        if !self.extras.news_loaded && self.extras.news_rx.is_none() {
            self.extras.news_rx = Some(crate::news_feed::spawn());
        }
        let mut incoming = None;
        if let Some(rx) = self.extras.news_rx.as_ref() {
            if let Ok(result) = rx.try_recv() {
                incoming = Some(result);
            }
        }
        if let Some(result) = incoming {
            self.extras.news_rx = None;
            self.extras.news_loaded = true;
            match result {
                Ok(items) => self.extras.news = items,
                Err(e) => self.extras.news_error = e,
            }
        }
        let mut status = std::mem::take(&mut self.extras.status);
        let mut pick_shortcut_icon = false;
        let mut pick_shortcut_folder = false;
        let mut create_shortcut = false;
        card_frame(ui, 18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(crate::i18n::t(&self.settings.locale, "nav.extras"))
                    .size(17.0)
                    .strong(),
            );
            small_text(
                ui,
                "Native, local-only tools. Nothing here reads Roblox memory or changes the client."
                    .to_string(),
            );
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label("Language");
                let current = crate::i18n::LOCALES
                    .iter()
                    .find(|(tag, _)| *tag == crate::i18n::normalize(&self.settings.locale))
                    .map(|(_, name)| *name)
                    .unwrap_or("English");
                egui::ComboBox::from_id_salt("creblox_locale")
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        for (tag, name) in crate::i18n::LOCALES {
                            if ui
                                .selectable_label(self.settings.locale == tag, name)
                                .clicked()
                            {
                                self.settings.locale = tag.to_string();
                                save_settings(&self.settings);
                                status = format!("Language set to {name}.");
                            }
                        }
                    });
            });
            ui.add_space(8.0);

            ui.label(
                RichText::new(crate::i18n::t(&self.settings.locale, "extras.keystrokes"))
                    .size(14.0)
                    .strong(),
            );
            small_text(
                ui,
                "A separate transparent window shows the keys and mouse buttons you are holding. It polls the OS key state and never hooks Roblox."
                    .to_string(),
            );
            let mut keystrokes_changed = toggle_switch(
                ui,
                &mut self.settings.keystrokes_enabled,
                "Show keystrokes while playing",
            )
            .changed();
            keystrokes_changed |= toggle_switch(
                ui,
                &mut self.settings.keystrokes_show_mouse,
                "Include mouse buttons",
            )
            .changed();
            if keystrokes_changed {
                save_settings(&self.settings);
                self.extras.stop_keystrokes();
                status = if self.settings.keystrokes_enabled {
                    match self.extras.start_keystrokes() {
                        Ok(()) => "Keystroke overlay started.".to_string(),
                        Err(e) => e,
                    }
                } else {
                    "Keystroke overlay stopped.".to_string()
                };
            } else if self.extras.keystrokes_running() {
                small_text(ui, "Overlay is running.".to_string());
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);
            ui.label(RichText::new("Global shortcuts").size(14.0).strong());
            if toggle_switch(
                ui,
                &mut self.settings.global_shortcuts_enabled,
                "Enable Cmd/Ctrl+Shift shortcuts",
            )
            .changed()
            {
                save_settings(&self.settings);
                crate::global_shortcuts::set_enabled(self.settings.global_shortcuts_enabled);
                status = if self.settings.global_shortcuts_enabled {
                    "Global shortcuts enabled.".to_string()
                } else {
                    "Global shortcuts disabled.".to_string()
                };
            }
            small_text(
                ui,
                if cfg!(target_os = "macos") {
                    "Cmd+Shift+L shows the launcher; Cmd+Shift+O toggles the server HUD."
                } else {
                    "Ctrl+Shift+L shows the launcher; Ctrl+Shift+O toggles the server HUD."
                }
                .to_string(),
            );

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);
            ui.label(RichText::new("Launcher shortcuts").size(14.0).strong());
            small_text(
                ui,
                "Create a normal .app or .command that opens CREBLOX, Roblox or one game. Pick any name and, for .app, any image as the icon. It is saved where you choose; nothing inside Roblox.app or CREBLOX.app is ever changed."
                    .to_string(),
            );
            let shortcut_target = self.extras.shortcut_target;
            let shortcut_format = self.extras.shortcut_format;
            let place_id = self
                .extras
                .shortcut_place
                .trim()
                .parse::<u64>()
                .unwrap_or(0);
            ui.horizontal_wrapped(|ui| {
                ui.label("Opens:");
                for target in crate::launcher_shortcuts::ShortcutTarget::ALL {
                    if ui
                        .selectable_label(shortcut_target == target, target.label())
                        .clicked()
                    {
                        self.extras.shortcut_target = target;
                    }
                }
            });
            if shortcut_target == crate::launcher_shortcuts::ShortcutTarget::Game {
                ui.horizontal(|ui| {
                    ui.label("Place ID:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.extras.shortcut_place)
                            .desired_width(120.0)
                            .hint_text("e.g. 1818"),
                    );
                });
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("Format:");
                for format in crate::launcher_shortcuts::ShortcutFormat::ALL {
                    if ui
                        .selectable_label(shortcut_format == format, format.label())
                        .clicked()
                    {
                        self.extras.shortcut_format = format;
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("Name:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.extras.shortcut_name)
                        .desired_width(220.0)
                        .hint_text(crate::launcher_shortcuts::default_name(
                            shortcut_target,
                            place_id,
                        )),
                );
            });
            if shortcut_format == crate::launcher_shortcuts::ShortcutFormat::App {
                ui.horizontal(|ui| {
                    ui.label("Icon:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.extras.shortcut_icon)
                            .desired_width(220.0)
                            .hint_text("PNG, JPEG or ICNS"),
                    );
                    if ui.button("Choose…").clicked() {
                        pick_shortcut_icon = true;
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.label("Save to:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.extras.shortcut_folder)
                        .desired_width(260.0)
                        .hint_text("Folder"),
                );
                if ui.button("Choose…").clicked() {
                    pick_shortcut_folder = true;
                }
            });
            if ui.button("Create shortcut").clicked() {
                create_shortcut = true;
            }
            small_text(
                ui,
                if shortcut_format == crate::launcher_shortcuts::ShortcutFormat::App {
                    "The .app opens like any other app and can be renamed or deleted. The icon is converted locally; no image is uploaded."
                } else {
                    "The .command is a plain script. Finder shows the Terminal icon for it, so a custom icon needs .app."
                }
                .to_string(),
            );

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);
            ui.label(
                RichText::new(crate::i18n::t(&self.settings.locale, "extras.profiles"))
                    .size(14.0)
                    .strong(),
            );
            small_text(
                ui,
                "Save the current custom flags under a name and switch between sets without losing the others."
                    .to_string(),
            );
            ui.add_space(4.0);
            let profiles = crate::fastflag_profiles::load_profiles();
            let mut chosen = None;
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.extras.profile_name)
                        .desired_width(190.0)
                        .hint_text("Profile name"),
                );
                if ui.button("Save profile").clicked() {
                    match crate::fastflag_profiles::save_profile(
                        &self.extras.profile_name,
                        &self.fastflags.custom_flags,
                    ) {
                        Ok(name) => status = format!("Saved profile {name}."),
                        Err(e) => status = e,
                    }
                }
                if ui.button("Apply").clicked() {
                    match crate::fastflag_profiles::load_profiles()
                        .get(self.extras.profile_name.trim())
                    {
                        Some(flags) => {
                            self.fastflags.custom_flags = flags.clone();
                            let _ = save_fastflags(&self.fastflags);
                            let _ = sync_client_fastflags(
                                &self.fastflags,
                                self.settings.target_fps,
                                &[],
                            );
                            status = format!("Applied {} custom flags.", flags.len());
                        }
                        None => status = "No profile with that name.".to_string(),
                    }
                }
                if ui.button("Delete").clicked() {
                    match crate::fastflag_profiles::delete_profile(&self.extras.profile_name) {
                        Ok(()) => status = "Profile deleted.".to_string(),
                        Err(e) => status = e,
                    }
                }
            });
            if !profiles.is_empty() {
                egui::ComboBox::from_id_salt("creblox_ff_profiles")
                    .selected_text(if self.extras.profile_name.trim().is_empty() {
                        "Choose a saved profile".to_string()
                    } else {
                        self.extras.profile_name.clone()
                    })
                    .show_ui(ui, |ui| {
                        for name in profiles.keys() {
                            if ui
                                .selectable_label(
                                    self.extras.profile_name == *name,
                                    format!("{name} ({} flags)", profiles[name].len()),
                                )
                                .clicked()
                            {
                                chosen = Some(name.clone());
                            }
                        }
                    });
            }
            if let Some(name) = chosen {
                self.extras.profile_name = name;
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);
            ui.label(RichText::new("FastFlag search").size(14.0).strong());
            ui.add(
                egui::TextEdit::singleline(&mut self.extras.flag_query)
                    .desired_width(280.0)
                    .hint_text("Search custom keys and values..."),
            );
            let matches = crate::fastflag_profiles::filter(
                &self.fastflags.custom_flags,
                &self.extras.flag_query,
            );
            let mut remove = None;
            if matches.is_empty() {
                small_text(ui, "No custom flag matches this search.".to_string());
            } else {
                for (key, value) in matches.iter().take(12) {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(*key)
                                .font(crate::theme::font_tabular(11.0))
                                .color(p.text),
                        );
                        ui.label(
                            RichText::new(format_flag_value(value))
                                .font(crate::theme::font_tabular(11.0))
                                .color(p.muted),
                        );
                        if ui.small_button("Remove").clicked() {
                            remove = Some((*key).clone());
                        }
                    });
                }
                if matches.len() > 12 {
                    small_text(ui, format!("{} more matches; narrow the search.", matches.len() - 12));
                }
            }
            if let Some(key) = remove {
                self.fastflags.custom_flags.remove(&key);
                let _ = save_fastflags(&self.fastflags);
                let _ = sync_client_fastflags(&self.fastflags, self.settings.target_fps, &[]);
                status = format!("Removed {key}.");
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);
            ui.label(
                RichText::new(crate::i18n::t(&self.settings.locale, "extras.themes"))
                    .size(14.0)
                    .strong(),
            );
            small_text(
                ui,
                "Save the current colours, background, glass and corners as a reusable theme. Accounts, performance and flags are never included."
                    .to_string(),
            );
            ui.add_space(4.0);
            let themes = crate::theme_packs::load_packs();
            let mut chosen_theme = None;
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.extras.theme_name)
                        .desired_width(190.0)
                        .hint_text("Theme name"),
                );
                if ui.button("Save current theme").clicked() {
                    match crate::theme_packs::save_current(
                        &self.extras.theme_name,
                        &self.settings,
                    ) {
                        Ok(name) => status = format!("Saved theme {name}."),
                        Err(e) => status = e,
                    }
                }
                if ui.button("Apply theme").clicked() {
                    match themes
                        .iter()
                        .find(|(name, _)| name == self.extras.theme_name.trim())
                    {
                        Some((_, pack)) => {
                            pack.apply_to(&mut self.settings);
                            save_settings(&self.settings);
                            apply_theme(ui.ctx(), &self.settings);
                            crate::theme::reset_palette_cache();
                            status = "Theme applied.".to_string();
                        }
                        None => status = "No theme with that name.".to_string(),
                    }
                }
                if ui.button("Delete theme").clicked() {
                    match crate::theme_packs::delete_pack(&self.extras.theme_name) {
                        Ok(()) => status = "Theme deleted.".to_string(),
                        Err(e) => status = e,
                    }
                }
            });
            if !themes.is_empty() {
                egui::ComboBox::from_id_salt("creblox_theme_packs")
                    .selected_text(if self.extras.theme_name.trim().is_empty() {
                        "Choose a saved theme".to_string()
                    } else {
                        self.extras.theme_name.clone()
                    })
                    .show_ui(ui, |ui| {
                        for (name, pack) in &themes {
                            if ui
                                .selectable_label(
                                    self.extras.theme_name == *name,
                                    format!("{name} ({})", if pack.dark { "dark" } else { "light" }),
                                )
                                .clicked()
                            {
                                chosen_theme = Some(name.clone());
                            }
                        }
                    });
            }
            if let Some(name) = chosen_theme {
                self.extras.theme_name = name;
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);
            ui.label(
                RichText::new(crate::i18n::t(&self.settings.locale, "extras.crashes"))
                    .size(14.0)
                    .strong(),
            );
            let crashes = crate::crash_report::report_count();
            small_text(
                ui,
                if crashes == 0 {
                    "No local crash reports. Reports stay on this machine and are never uploaded."
                        .to_string()
                } else {
                    format!(
                        "{crashes} local crash report{} in the data folder. Nothing is uploaded.",
                        if crashes == 1 { "" } else { "s" }
                    )
                },
            );
            ui.horizontal(|ui| {
                if ui.button("Open reports folder").clicked() {
                    status = match crate::crash_report::open_reports_folder() {
                        Ok(()) => "Opened the crash reports folder.".to_string(),
                        Err(e) => e,
                    };
                }
                if crashes > 0 && ui.button("Clear reports").clicked() {
                    status = match crate::crash_report::clear_reports() {
                        Ok(n) => format!("Removed {n} crash report(s)."),
                        Err(e) => e,
                    };
                }
            });

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(crate::i18n::t(&self.settings.locale, "extras.news"))
                        .size(14.0)
                        .strong(),
                );
                if ui.small_button("Refresh").clicked() {
                    self.extras.news_loaded = false;
                    self.extras.news_rx = None;
                    self.extras.news_error.clear();
                }
            });
            if !self.extras.news_error.is_empty() {
                small_text(ui, self.extras.news_error.clone());
            } else if !self.extras.news_loaded {
                small_text(ui, "Loading releases…".to_string());
            } else if self.extras.news.is_empty() {
                small_text(ui, "No published releases yet.".to_string());
            } else {
                for item in self.extras.news.iter().take(4) {
                    ui.add_space(5.0);
                    ui.label(RichText::new(&item.title).size(12.5).strong().color(p.text));
                    small_text(
                        ui,
                        format!(
                            "{} · {}",
                            if item.published.is_empty() {
                                "undated"
                            } else {
                                &item.published
                            },
                            item.tag
                        ),
                    );
                    if !item.body.is_empty() {
                        let excerpt: String = item.body.chars().take(220).collect();
                        small_text(ui, excerpt);
                    }
                    if ui.small_button("Open release").clicked() {
                        status = match open::that(&item.url) {
                            Ok(()) => "Opened the release in your browser.".to_string(),
                            Err(e) => format!("Could not open the release: {e}"),
                        };
                    }
                }
            }

            if !status.is_empty() {
                ui.add_space(6.0);
                small_text(ui, status.clone());
            }
        });
        if pick_shortcut_icon {
            self.spawn(|| crate::types::Msg::ShortcutIconPicked(crate::launcher_shortcuts::pick_icon()));
        }
        if pick_shortcut_folder {
            self.spawn(|| {
                crate::types::Msg::ShortcutFolderPicked(crate::launcher_shortcuts::pick_folder())
            });
        }
        if create_shortcut {
            let icon = self.extras.shortcut_icon.trim();
            let request = crate::launcher_shortcuts::ShortcutRequest {
                target: self.extras.shortcut_target,
                format: self.extras.shortcut_format,
                name: self.extras.shortcut_name.clone(),
                place_id: self
                    .extras
                    .shortcut_place
                    .trim()
                    .parse::<u64>()
                    .unwrap_or(0),
                icon: if icon.is_empty() {
                    None
                } else {
                    Some(std::path::PathBuf::from(icon))
                },
                folder: std::path::PathBuf::from(self.extras.shortcut_folder.trim()),
                creblox_bundle: creblox_bundle_path(),
                roblox_bundle: roblox_bundle_path(),
            };
            self.spawn(move || {
                crate::types::Msg::ShortcutCreated(crate::launcher_shortcuts::create(&request))
            });
        }
        self.extras.status = status;
    }

    /// Logs page: one virtualized, colour-coded tail of the app and overlay logs, with a
    /// level filter, search, copy, folder, refresh and auto-scroll.
    fn settings_logs_card(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        card_frame(ui, 18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Logs").size(17.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Copy All").clicked() {
                        let all = format!(
                            "== log.txt ==\n{}\n\n== overlay.log ==\n{}",
                            crate::auth::log_text("log.txt", 2000),
                            crate::auth::log_text("overlay.log", 2000)
                        );
                        ui.ctx().copy_text(all);
                        self.status = "Copied the logs to the clipboard".to_string();
                    }
                    if ui.button("Open Folder").clicked() {
                        let _ = open::that(data_dir());
                    }
                });
            });
            small_text(
                ui,
                "Everything the launcher does is written here, with a timestamp. Filter by level or search a message, then Copy All if something needs a closer look."
                    .to_string(),
            );
            ui.add_space(7.0);

            let mut refresh_logs = false;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                if ui.button("Refresh").clicked() {
                    refresh_logs = true;
                    ui.ctx().request_repaint();
                }
                if ui.button("Clear Logs").clicked() {
                    crate::auth::clear_log("log.txt");
                    crate::auth::clear_log("overlay.log");
                    self.logs_view = None;
                    self.logs_view_at = None;
                    refresh_logs = true;
                    self.status = "Cleared the logs".to_string();
                }
                ui.add_space(6.0);
                for (level, label) in [(0u8, "All"), (1, "INFO"), (2, "WARN"), (3, "ERROR")] {
                    if ui
                        .selectable_label(self.logs_level == level, label)
                        .clicked()
                    {
                        self.logs_level = level;
                    }
                }
                ui.add_space(6.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.logs_query)
                        .desired_width(190.0)
                        .hint_text("Search logs..."),
                );
                ui.add_space(4.0);
                ui.checkbox(&mut self.logs_autoscroll, "Auto-scroll");
            });
            small_text(ui, format!("Folder: {}", data_dir().display()));
            ui.add_space(8.0);

            // The page redraws every frame, so re-reading both files (and their tails)
            // each frame was constant disk I/O. Read them at most once a second, or when
            // Refresh/Clear is pressed, and keep the strings here so they are not cloned
            // back into the cache on every frame either.
            let due = refresh_logs
                || self
                    .logs_view_at
                    .is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(1));
            let (mut app_text, mut overlay_text) = self.logs_view.take().unwrap_or_default();
            if due {
                app_text = crate::auth::log_text("log.txt", 250);
                overlay_text = crate::auth::log_text("overlay.log", 250);
                self.logs_view_at = Some(std::time::Instant::now());
            }

            let query = self.logs_query.trim().to_ascii_lowercase();
            let mut entries: Vec<(&'static str, &str)> = Vec::new();
            for (source, text) in [("app", app_text.as_str()), ("ovl", overlay_text.as_str())] {
                for line in text.lines() {
                    let level = log_level(line);
                    if self.logs_level != 0 && self.logs_level != level {
                        continue;
                    }
                    if !query.is_empty() && !line.to_ascii_lowercase().contains(&query) {
                        continue;
                    }
                    entries.push((source, line));
                }
            }

            egui::Frame::new()
                .fill(p.surface_bg)
                .stroke(egui::Stroke::new(1.0, p.border))
                .corner_radius(8)
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    if entries.is_empty() {
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(if query.is_empty() {
                                "No log lines yet."
                            } else {
                                "No log lines match this search."
                            })
                            .size(12.0)
                            .color(p.muted),
                        );
                        ui.add_space(2.0);
                        return;
                    }
                    // Fixed 18 px rows plus show_rows: a 250-line tail never lays out text
                    // outside the visible window, even while it is growing.
                    let row_h = 18.0;
                    egui::ScrollArea::vertical()
                        .id_salt("creblox_log_viewer")
                        .max_height(340.0)
                        .auto_shrink([false, false])
                        .stick_to_bottom(self.logs_autoscroll)
                        .show_rows(ui, row_h, entries.len(), |ui, rows| {
                            for (source, line) in &entries[rows] {
                                let color = match log_level(line) {
                                    3 => crate::theme::text_ink(ui, RED),
                                    2 => crate::theme::text_ink(ui, ORANGE),
                                    _ => crate::theme::text_ink(ui, GREEN),
                                };
                                let text = format!("{source:<4} {line}");
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(text)
                                            .font(crate::theme::font_tabular(11.0))
                                            .color(color),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                            }
                        });
                });
            // Put the (possibly refreshed) tails back for the next frames.
            self.logs_view = Some((app_text, overlay_text));
        });
    }
}

/// 1 = INFO/plain, 2 = WARN, 3 = ERROR. Case-sensitive on purpose: the writer emits the
/// upper-case tag, and a message quoting "warn" should not be reclassified.
fn log_level(line: &str) -> u8 {
    if line.contains("ERROR") {
        3
    } else if line.contains("WARN") {
        2
    } else {
        1
    }
}
