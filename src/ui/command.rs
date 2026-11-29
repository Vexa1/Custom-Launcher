//! The Cmd/Ctrl+K command palette.
//!
//! One search box over the three things a launcher user actually reaches for: games they
//! already have, friends, and the settings tabs. It is a modal surface (one dimmed backdrop,
//! no extra windows at rest) and it works entirely from data already in memory, so opening it
//! never starts a network request or stalls a frame.

use crate::app::Creblox;
use crate::theme::{Palette, RADIUS_CARD, TEXT_BODY, TEXT_META, font_tabular};
use crate::types::{Action, Game, Page, User};
use crate::ui::icons::{Icon, paint};
use crate::ui::page_settings::SETTINGS_SECTIONS;
use eframe::egui::{self, Color32, CornerRadius, RichText, Sense, Vec2};
use std::collections::HashSet;

enum Target {
    Game(Game),
    Friend(User),
    Settings(u8),
    Page(Page),
    Place(u64),
}

struct Entry {
    icon: Icon,
    label: String,
    meta: String,
    kind: &'static str,
    target: Target,
}

fn page_entry(icon: Icon, label: &str, meta: &str, page: Page) -> Entry {
    Entry {
        icon,
        label: label.to_string(),
        meta: meta.to_string(),
        kind: "Page",
        target: Target::Page(page),
    }
}

impl Creblox {
    pub fn render_command_palette(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        if !self.command_palette_open {
            return;
        }
        let p = Palette::from_settings(&self.settings);
        let screen = ctx.content_rect();
        let query = self.command_query.trim().to_ascii_lowercase();
        let entries = self.command_entries(&query);
        let mut selected = self.command_selected.min(entries.len().saturating_sub(1));
        let mut chosen: Option<Target> = None;
        let mut close = false;

        // One backdrop, click-to-dismiss. It also keeps clicks from reaching the page behind
        // the palette, which is what makes this read as a modal rather than a floating list.
        let mut backdrop_clicked = false;
        egui::Area::new(egui::Id::NULL.with("command_palette_backdrop"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_black_alpha(138));
                backdrop_clicked = resp.clicked();
            });
        if backdrop_clicked {
            close = true;
        }

        let window = egui::Window::new("command_palette")
            .id(egui::Id::NULL.with("creblox_command_palette"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 66.0])
            .min_width(620.0)
            .max_width(620.0)
            .frame(
                egui::Frame::new()
                    .fill(p.card_bg)
                    .stroke(egui::Stroke::new(1.0, p.border))
                    .corner_radius(RADIUS_CARD)
                    .inner_margin(8),
            )
            .show(ctx, |ui| {
                // Search row: a pint-sized search field with the shortcut hint, on its own
                // tinted strip so the result list below has a clear boundary.
                egui::Frame::new()
                    .fill(crate::theme::tokens(ui).elevated)
                    .stroke(egui::Stroke::new(1.0, p.border))
                    .corner_radius(8)
                    .inner_margin(egui::Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let (ir, _) =
                                ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                            paint(ui.painter(), ir, Icon::Search, p.muted);
                            let search_id = egui::Id::NULL.with("command_search_field");
                            if ui.memory(|m| m.focused().is_none()) {
                                ui.memory_mut(|m| m.request_focus(search_id));
                            }
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.command_query)
                                    .id(search_id)
                                    .frame(egui::Frame::NONE)
                                    .hint_text("Search games, friends, settings...")
                                    .desired_width(f32::INFINITY)
                                    .margin(egui::Margin::symmetric(2, 2)),
                            );
                            if resp.changed() {
                                selected = 0;
                            }
                            ui.label(
                                RichText::new("ESC")
                                    .font(font_tabular(TEXT_META))
                                    .color(p.muted),
                            );
                        });
                    });
                ui.add_space(6.0);

                if entries.is_empty() {
                    ui.add_space(18.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("No matching games, friends or settings")
                                .size(TEXT_BODY)
                                .color(p.muted),
                        );
                        if !query.is_empty() {
                            ui.add_space(3.0);
                            ui.label(
                                RichText::new(format!(
                                    "Try a game title, a Place ID, @friend, or a settings tab"
                                ))
                                .size(TEXT_META)
                                .color(p.muted),
                            );
                        }
                    });
                    ui.add_space(18.0);
                } else {
                    ui.label(
                        RichText::new(if query.is_empty() {
                            "QUICK LINKS"
                        } else {
                            "RESULTS"
                        })
                        .size(10.0)
                        .strong()
                        .color(p.muted),
                    );
                    ui.add_space(3.0);
                    egui::ScrollArea::vertical()
                        .id_salt("command_results")
                        .max_height(330.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for (i, entry) in entries.iter().enumerate() {
                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), 42.0),
                                    Sense::click(),
                                );
                                if resp.hovered() {
                                    selected = i;
                                }
                                if i == selected || resp.hovered() {
                                    ui.painter().rect_filled(
                                        rect,
                                        CornerRadius::same(8),
                                        p.selected_bg,
                                    );
                                }
                                if resp.clicked() {
                                    selected = i;
                                    chosen = Some(match &entry.target {
                                        Target::Game(g) => Target::Game(g.clone()),
                                        Target::Friend(u) => Target::Friend(u.clone()),
                                        Target::Settings(s) => Target::Settings(*s),
                                        Target::Page(pg) => Target::Page(pg.clone()),
                                        Target::Place(id) => Target::Place(*id),
                                    });
                                }
                                let row = rect.shrink2(egui::vec2(9.0, 5.0));
                                let icon_rect = egui::Rect::from_center_size(
                                    egui::pos2(row.left() + 9.0, row.center().y),
                                    Vec2::splat(18.0),
                                );
                                paint(
                                    ui.painter(),
                                    icon_rect,
                                    entry.icon,
                                    if i == selected { p.text } else { p.muted },
                                );
                                ui.painter().text(
                                    egui::pos2(row.left() + 27.0, row.center().y - 6.0),
                                    egui::Align2::LEFT_CENTER,
                                    &entry.label,
                                    egui::FontId::proportional(TEXT_BODY),
                                    p.text,
                                );
                                ui.painter().text(
                                    egui::pos2(row.left() + 27.0, row.center().y + 9.0),
                                    egui::Align2::LEFT_CENTER,
                                    &entry.meta,
                                    egui::FontId::proportional(TEXT_META),
                                    p.muted,
                                );
                                ui.painter().text(
                                    egui::pos2(row.right(), row.center().y),
                                    egui::Align2::RIGHT_CENTER,
                                    entry.kind,
                                    font_tabular(TEXT_META),
                                    p.muted,
                                );
                            }
                        });
                }
                // The footer is a keyboard hint, not another control row.
                ui.separator();
                ui.horizontal(|ui| {
                    small_hint(ui, p, "↑↓", "navigate");
                    small_hint(ui, p, "↵", "open");
                    small_hint(ui, p, "esc", "close");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new("Cmd/Ctrl+K")
                                .font(font_tabular(TEXT_META))
                                .color(p.muted),
                        );
                    });
                });
            });

        if !window.is_some() {
            close = true;
        }

        // Keyboard is read once, outside the closure, to avoid two stacked input polls.
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if !entries.is_empty() {
            let step = ctx.input(|i| {
                if i.key_pressed(egui::Key::ArrowDown) {
                    1i32
                } else if i.key_pressed(egui::Key::ArrowUp) {
                    -1
                } else {
                    0
                }
            });
            if step != 0 {
                let last = entries.len() as i32 - 1;
                selected = (selected as i32 + step).clamp(0, last) as usize;
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                chosen = Some(match &entries[selected].target {
                    Target::Game(g) => Target::Game(g.clone()),
                    Target::Friend(u) => Target::Friend(u.clone()),
                    Target::Settings(s) => Target::Settings(*s),
                    Target::Page(pg) => Target::Page(pg.clone()),
                    Target::Place(id) => Target::Place(*id),
                });
            }
        }

        self.command_selected = selected;
        if close {
            self.command_palette_open = false;
            self.command_selected = 0;
        }
        if let Some(target) = chosen {
            self.command_palette_open = false;
            self.command_selected = 0;
            match target {
                Target::Game(g) => acts.push(Action::Open(g)),
                Target::Friend(u) => acts.push(Action::OpenFriend(u)),
                Target::Settings(section) => {
                    self.settings_section = section;
                    acts.push(Action::Go(Page::Settings));
                }
                Target::Page(page) => acts.push(Action::Go(page)),
                Target::Place(place_id) => acts.push(Action::JoinPlace(place_id)),
            }
        }
    }

    fn command_entries(&self, query: &str) -> Vec<Entry> {
        let mut entries = Vec::new();
        if query.is_empty() {
            entries.extend([
                page_entry(Icon::Home, "Home", "Friends, parties and your games", Page::Home),
                page_entry(
                    Icon::Charts,
                    "Charts",
                    "Browse and filter the game feed",
                    Page::Charts,
                ),
                page_entry(
                    Icon::Profile,
                    "Profile",
                    "Your profile and inventory",
                    Page::Profile,
                ),
                page_entry(Icon::Avatar, "Avatar", "Edit your avatar", Page::Avatar),
                page_entry(
                    Icon::Notifications,
                    "Notifications",
                    "Friend requests and launcher updates",
                    Page::Notifications,
                ),
                page_entry(
                    Icon::Settings,
                    "Settings",
                    "Accounts, appearance and performance",
                    Page::Settings,
                ),
            ]);
            for (i, section) in SETTINGS_SECTIONS.iter().enumerate() {
                entries.push(Entry {
                    icon: Icon::Sliders,
                    label: (*section).to_string(),
                    meta: "Settings tab".to_string(),
                    kind: "Setting",
                    target: Target::Settings(i as u8),
                });
            }
            // Recent games are the most useful thing to put under an empty palette.
            for game in self.recent.iter().take(4) {
                entries.push(game_entry(game));
            }
            return entries;
        }

        // Settings first: the tab names are short and exact, so a query like "perf" should
        // land on Performance before a game called "Perfume Tycoon".
        for (i, section) in SETTINGS_SECTIONS.iter().enumerate() {
            if section.to_ascii_lowercase().contains(query) {
                entries.push(Entry {
                    icon: Icon::Sliders,
                    label: (*section).to_string(),
                    meta: "Settings tab".to_string(),
                    kind: "Setting",
                    target: Target::Settings(i as u8),
                });
            }
        }
        for friend in self.friends.iter() {
            let label = crate::friend_names::label(&friend.display, &friend.name);
            let haystack = format!("{label} {} {}", friend.name, friend.display).to_ascii_lowercase();
            if haystack.contains(query) {
                entries.push(Entry {
                    icon: Icon::Profile,
                    label: label.to_string(),
                    meta: if friend.name.is_empty() {
                        format!("User #{}", friend.id)
                    } else {
                        format!("@{}", friend.name)
                    },
                    kind: "Friend",
                    target: Target::Friend(friend.clone()),
                });
            }
            if entries.len() >= 16 {
                break;
            }
        }

        if query.chars().all(|c| c.is_ascii_digit()) && query.len() >= 5 {
            if let Ok(id) = query.parse::<u64>() {
                entries.insert(
                    0,
                    Entry {
                        icon: Icon::Play,
                        label: format!("Play Place ID {id}"),
                        meta: "Launch this Roblox place directly".to_string(),
                        kind: "Place ID",
                        target: Target::Place(id),
                    },
                );
            }
        }

        let mut seen = HashSet::new();
        let mut add_game = |game: &Game, entries: &mut Vec<Entry>| {
            if entries.len() >= 20 || !seen.insert(game.universe_id) {
                return;
            }
            let haystack = format!("{} {}", game.name, game.creator).to_ascii_lowercase();
            if haystack.contains(query) {
                entries.push(game_entry(game));
            }
        };
        for game in self.recent.iter().chain(self.favs.iter()) {
            add_game(game, &mut entries);
        }
        if let Some(Ok(sorts)) = &self.sorts {
            for game in sorts.iter().flat_map(|sort| sort.games.iter()) {
                add_game(game, &mut entries);
                if entries.len() >= 20 {
                    break;
                }
            }
        }

        // Rank exact and prefix matches first without disturbing the order inside each group.
        entries.sort_by_key(|entry| {
            let lower = entry.label.to_ascii_lowercase();
            if lower == query {
                0
            } else if lower.starts_with(query) {
                1
            } else {
                2
            }
        });
        entries.truncate(20);
        entries
    }
}

fn game_entry(game: &Game) -> Entry {
    Entry {
        icon: Icon::Play,
        label: game.name.clone(),
        meta: format!(
            "{}  ·  {} playing",
            if game.creator.is_empty() {
                "Roblox"
            } else {
                game.creator.as_str()
            },
            crate::theme::compact(game.playing)
        ),
        kind: "Game",
        target: Target::Game(game.clone()),
    }
}

fn small_hint(ui: &mut egui::Ui, p: Palette, key: &str, label: &str) {
    ui.label(
        RichText::new(key)
            .font(font_tabular(TEXT_META))
            .color(p.text),
    );
    ui.label(RichText::new(label).size(TEXT_META).color(p.muted));
    ui.add_space(8.0);
}
