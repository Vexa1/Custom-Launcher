use crate::settings::{BgMode, Settings, TextColorMode};
use eframe::egui::{self, Color32, CornerRadius};
use std::fs;
use std::sync::Arc;

const THEME_PALETTE_KEY: &str = "creblox_theme_palette";

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    /// The window canvas, behind every page.
    pub bg: Color32,
    /// Sidebar and top chrome: one step above the canvas, below cards.
    pub chrome_bg: Color32,
    pub card_bg: Color32,
    pub surface_bg: Color32,
    pub border: Color32,
    pub profile_border: Color32,
    pub profile_card_bg: Color32,
    pub friends_border: Color32,
    pub friends_card_bg: Color32,
    pub games_border: Color32,
    pub text_border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub placeholder: Color32,
    pub selected_bg: Color32,
    pub hover_bg: Color32,
    pub extreme_bg: Color32,
    pub widget_inactive: Color32,
    pub widget_hovered: Color32,
    pub glass_edition: bool,
    pub glass_highlight: f32,
    pub corner_radius: u8,
}

fn mix_color(a: Color32, b: [u8; 3], t: f32, alpha: u8) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 * inv + b[0] as f32 * t)
            .round()
            .clamp(0.0, 255.0) as u8,
        (a.g() as f32 * inv + b[1] as f32 * t)
            .round()
            .clamp(0.0, 255.0) as u8,
        (a.b() as f32 * inv + b[2] as f32 * t)
            .round()
            .clamp(0.0, 255.0) as u8,
        alpha,
    )
}

fn tint_card_surface(base_card: Color32, accent_rgb: [u8; 3], dark: bool) -> Color32 {
    mix_color(
        base_card,
        accent_rgb,
        if dark { 0.16 } else { 0.11 },
        base_card.a(),
    )
}

fn harmonize_auto_border(bg_rgb: [u8; 3], dark: bool) -> Color32 {
    if dark {
        mix_color(
            Color32::from_rgb(bg_rgb[0], bg_rgb[1], bg_rgb[2]),
            [238, 242, 250],
            0.48,
            84,
        )
    } else {
        mix_color(
            Color32::from_rgb(bg_rgb[0], bg_rgb[1], bg_rgb[2]),
            [34, 40, 54],
            0.42,
            86,
        )
    }
}

impl Palette {
    pub fn of(dark: bool) -> Self {
        if dark {
            // Precision Obsidian: canvas #0B0C10, then three crisp elevations -
            // chrome #111319, cards #161922, raised/hover #1D212D - and a 7% hairline.
            let border = Color32::from_rgba_unmultiplied(255, 255, 255, 18);
            let card_bg = Color32::from_rgb(0x16, 0x19, 0x22);
            Self {
                bg: Color32::from_rgb(0x0B, 0x0C, 0x10),
                chrome_bg: Color32::from_rgb(0x11, 0x13, 0x19),
                card_bg,
                surface_bg: Color32::from_rgb(0x1D, 0x21, 0x2D),
                border,
                profile_border: border,
                profile_card_bg: card_bg,
                friends_border: border,
                friends_card_bg: card_bg,
                games_border: border,
                text_border: Color32::from_rgba_unmultiplied(255, 255, 255, 33),
                // Brighter than the old #8E939E so helper text reads at a glance.
                text: Color32::from_rgb(0xF2, 0xF4, 0xF8),
                muted: Color32::from_rgb(0xB0, 0xB6, 0xC2),
                placeholder: Color32::from_rgb(0x10, 0x12, 0x18),
                selected_bg: Color32::from_rgb(0x23, 0x28, 0x36),
                hover_bg: Color32::from_rgb(0x1D, 0x21, 0x2D),
                extreme_bg: Color32::from_rgb(0x0E, 0x10, 0x15),
                widget_inactive: Color32::from_rgb(0x1D, 0x21, 0x2D),
                widget_hovered: Color32::from_rgb(0x26, 0x2B, 0x39),
                glass_edition: false,
                glass_highlight: 0.0,
                corner_radius: 12,
            }
        } else {
            // Crisp Studio Alabaster: canvas #F6F7F9, card #FFFFFF, raised #F1F2F5,
            // hover #EAECEF, 7% hairline.
            let border = Color32::from_rgba_unmultiplied(0, 0, 0, 18);
            let card_bg = Color32::WHITE;
            Self {
                bg: Color32::from_rgb(0xF6, 0xF7, 0xF9),
                chrome_bg: card_bg,
                card_bg,
                surface_bg: Color32::from_rgb(0xF1, 0xF2, 0xF5),
                border,
                profile_border: border,
                profile_card_bg: card_bg,
                friends_border: border,
                friends_card_bg: card_bg,
                games_border: border,
                text_border: Color32::from_rgba_unmultiplied(0, 0, 0, 38),
                text: Color32::from_rgb(0x17, 0x19, 0x1D),
                // 6.9:1 on the card, so secondary text reads there too.
                muted: Color32::from_rgb(0x56, 0x5E, 0x6B),
                placeholder: Color32::from_rgb(0xEE, 0xF0, 0xF3),
                selected_bg: Color32::from_rgb(0xE2, 0xE5, 0xEA),
                hover_bg: Color32::from_rgb(0xEA, 0xEC, 0xEF),
                extreme_bg: Color32::from_rgb(0xEC, 0xEF, 0xF3),
                widget_inactive: Color32::from_rgb(0xF1, 0xF2, 0xF5),
                widget_hovered: Color32::from_rgb(0xEA, 0xEC, 0xEF),
                glass_edition: false,
                glass_highlight: 0.0,
                corner_radius: 12,
            }
        }
    }

    pub fn from_settings(settings: &Settings) -> Self {
        let dark = effective_dark_mode(settings);
        let text = effective_text_color(settings);
        let custom_bg = settings.bg_mode != BgMode::ThemeDefault;
        let radius = settings.corner_roundness.clamp(6, 22);
        let muted = Color32::from_rgba_unmultiplied(
            text.r(),
            text.g(),
            text.b(),
            if dark { 208 } else { 188 },
        );

        let mut p = if !custom_bg {
            let mut base = Palette::of(dark);
            base.text = text;
            base.muted = Color32::from_rgba_unmultiplied(
                text.r(),
                text.g(),
                text.b(),
                if dark { 185 } else { 172 },
            );
            base
        } else if settings.bg_mode == BgMode::SolidColor {
            let bg_rgb = settings.bg_color;
            let (
                card_bg,
                surface_bg,
                extreme_bg,
                selected_bg,
                hover_bg,
                placeholder,
                widget_inactive,
                widget_hovered,
            ) = if dark {
                (
                    mix_color(Color32::from_rgb(15, 17, 24), bg_rgb, 0.20, 218),
                    mix_color(Color32::from_rgb(255, 255, 255), bg_rgb, 0.22, 34),
                    mix_color(Color32::from_rgb(13, 15, 21), bg_rgb, 0.16, 216),
                    mix_color(Color32::from_rgb(255, 255, 255), bg_rgb, 0.25, 48),
                    mix_color(Color32::from_rgb(255, 255, 255), bg_rgb, 0.20, 26),
                    mix_color(Color32::from_rgb(24, 28, 38), bg_rgb, 0.25, 180),
                    mix_color(Color32::from_rgb(255, 255, 255), bg_rgb, 0.20, 32),
                    mix_color(Color32::from_rgb(255, 255, 255), bg_rgb, 0.26, 52),
                )
            } else {
                (
                    mix_color(Color32::from_rgb(255, 255, 255), bg_rgb, 0.14, 232),
                    mix_color(Color32::from_rgb(16, 20, 30), bg_rgb, 0.34, 26),
                    mix_color(Color32::from_rgb(255, 255, 255), bg_rgb, 0.10, 228),
                    mix_color(Color32::from_rgb(16, 20, 30), bg_rgb, 0.30, 38),
                    mix_color(Color32::from_rgb(16, 20, 30), bg_rgb, 0.25, 20),
                    mix_color(Color32::from_rgb(232, 236, 242), bg_rgb, 0.28, 210),
                    mix_color(Color32::from_rgb(16, 20, 30), bg_rgb, 0.30, 22),
                    mix_color(Color32::from_rgb(16, 20, 30), bg_rgb, 0.36, 38),
                )
            };
            let auto_border = harmonize_auto_border(bg_rgb, dark);
            Self {
                bg: Color32::TRANSPARENT,
                chrome_bg: card_bg,
                card_bg,
                surface_bg,
                border: auto_border,
                profile_border: auto_border,
                profile_card_bg: card_bg,
                friends_border: auto_border,
                friends_card_bg: card_bg,
                games_border: auto_border,
                text_border: mix_color(
                    auto_border,
                    if dark { [255, 255, 255] } else { [24, 28, 38] },
                    0.22,
                    118,
                ),
                text,
                muted,
                placeholder,
                selected_bg,
                hover_bg,
                extreme_bg,
                widget_inactive,
                widget_hovered,
                glass_edition: false,
                glass_highlight: 0.0,
                corner_radius: radius,
            }
        } else if dark {
            let border = Color32::from_rgba_unmultiplied(255, 255, 255, 42);
            let card_bg = Color32::from_rgba_unmultiplied(16, 19, 27, 214);
            Self {
                bg: Color32::TRANSPARENT,
                chrome_bg: card_bg,
                card_bg,
                surface_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                border,
                profile_border: border,
                profile_card_bg: card_bg,
                friends_border: border,
                friends_card_bg: card_bg,
                games_border: border,
                text_border: Color32::from_rgba_unmultiplied(255, 255, 255, 62),
                text,
                muted,
                placeholder: Color32::from_rgba_unmultiplied(255, 255, 255, 22),
                selected_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 42),
                hover_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 22),
                extreme_bg: Color32::from_rgba_unmultiplied(14, 17, 24, 210),
                widget_inactive: Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                widget_hovered: Color32::from_rgba_unmultiplied(255, 255, 255, 46),
                glass_edition: false,
                glass_highlight: 0.0,
                corner_radius: radius,
            }
        } else {
            let border = Color32::from_rgba_unmultiplied(16, 19, 26, 42);
            let card_bg = Color32::from_rgba_unmultiplied(255, 255, 255, 226);
            Self {
                bg: Color32::TRANSPARENT,
                chrome_bg: card_bg,
                card_bg,
                surface_bg: Color32::from_rgba_unmultiplied(16, 19, 26, 20),
                border,
                profile_border: border,
                profile_card_bg: card_bg,
                friends_border: border,
                friends_card_bg: card_bg,
                games_border: border,
                text_border: Color32::from_rgba_unmultiplied(16, 19, 26, 62),
                text,
                muted,
                placeholder: Color32::from_rgba_unmultiplied(16, 19, 26, 22),
                selected_bg: Color32::from_rgba_unmultiplied(16, 19, 26, 32),
                hover_bg: Color32::from_rgba_unmultiplied(16, 19, 26, 16),
                extreme_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 220),
                widget_inactive: Color32::from_rgba_unmultiplied(16, 19, 26, 18),
                widget_hovered: Color32::from_rgba_unmultiplied(16, 19, 26, 34),
                glass_edition: false,
                glass_highlight: 0.0,
                corner_radius: radius,
            }
        };

        if settings.glass_edition {
            let opacity = settings.glass_opacity.clamp(0.20, 0.92);
            let highlight = settings.glass_highlight.clamp(0.0, 1.0);
            let card_alpha = (opacity * 165.0 + 38.0).round().clamp(52.0, 224.0) as u8;
            let surf_alpha = (opacity * 92.0 + 24.0).round().clamp(26.0, 136.0) as u8;
            let rim_alpha = (58.0 + highlight * 118.0).round().clamp(36.0, 200.0) as u8;

            if dark {
                let card_base = if settings.bg_mode == BgMode::SolidColor {
                    mix_color(
                        Color32::from_rgb(20, 22, 28),
                        settings.bg_color,
                        0.16,
                        card_alpha,
                    )
                } else {
                    Color32::from_rgba_unmultiplied(26, 28, 34, card_alpha)
                };
                p.card_bg = card_base;
                p.surface_bg = Color32::from_rgba_unmultiplied(255, 255, 255, surf_alpha);
                p.extreme_bg = Color32::from_rgba_unmultiplied(
                    18,
                    20,
                    25,
                    card_alpha.saturating_add(24).min(242),
                );
                p.selected_bg = Color32::from_rgba_unmultiplied(
                    255,
                    255,
                    255,
                    surf_alpha.saturating_add(26).min(165),
                );
                p.hover_bg = Color32::from_rgba_unmultiplied(
                    255,
                    255,
                    255,
                    surf_alpha.saturating_sub(6).max(20),
                );
                p.placeholder = Color32::from_rgba_unmultiplied(255, 255, 255, 24);
                p.widget_inactive = p.surface_bg;
                p.widget_hovered = Color32::from_rgba_unmultiplied(
                    255,
                    255,
                    255,
                    surf_alpha.saturating_add(28).min(170),
                );
            } else {
                let card_base = if settings.bg_mode == BgMode::SolidColor {
                    mix_color(
                        Color32::from_rgb(255, 255, 255),
                        settings.bg_color,
                        0.10,
                        card_alpha,
                    )
                } else {
                    Color32::from_rgba_unmultiplied(255, 255, 255, card_alpha)
                };
                p.card_bg = card_base;
                p.surface_bg =
                    Color32::from_rgba_unmultiplied(18, 20, 26, (surf_alpha / 2).max(16));
                p.extreme_bg = Color32::from_rgba_unmultiplied(
                    255,
                    255,
                    255,
                    card_alpha.saturating_add(20).min(242),
                );
                p.selected_bg = Color32::from_rgba_unmultiplied(18, 20, 26, 40);
                p.hover_bg = Color32::from_rgba_unmultiplied(18, 20, 26, 22);
                p.placeholder = Color32::from_rgba_unmultiplied(18, 20, 26, 26);
                p.widget_inactive = p.surface_bg;
                p.widget_hovered = Color32::from_rgba_unmultiplied(18, 20, 26, 44);
            }
            let glass_rim = if dark {
                Color32::from_rgba_unmultiplied(255, 255, 255, rim_alpha)
            } else {
                mix_color(
                    Color32::from_rgb(198, 204, 214),
                    [255, 255, 255],
                    highlight * 0.40,
                    rim_alpha.saturating_add(28).min(235),
                )
            };
            p.border = glass_rim;
            p.profile_border = glass_rim;
            p.friends_border = glass_rim;
            p.games_border = glass_rim;
            p.text_border = glass_rim;
            p.profile_card_bg = p.card_bg;
            p.friends_card_bg = p.card_bg;
            p.glass_edition = true;
            p.glass_highlight = highlight;
            p.corner_radius = radius;
        } else {
            p.corner_radius = radius;
        }

        let to_c32 = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
        if let Some(rgb) = settings.borders_color {
            let c = to_c32(rgb);
            p.border = c;
            p.profile_border = c;
            p.friends_border = c;
            p.games_border = c;
            p.text_border = c;
        }
        if let Some(rgb) = settings.profile_color {
            p.profile_border = to_c32(rgb);
            p.profile_card_bg = tint_card_surface(p.card_bg, rgb, dark);
        }
        if let Some(rgb) = settings.friends_color {
            p.friends_border = to_c32(rgb);
            p.friends_card_bg = tint_card_surface(p.card_bg, rgb, dark);
        }
        if let Some(rgb) = settings.games_border_color {
            p.games_border = to_c32(rgb);
        }
        if let Some(rgb) = settings.text_border_color {
            p.text_border = to_c32(rgb);
        }

        p
    }
}

/// Bumped by [`apply_theme`] whenever the palette changes, so the hot-path cache
/// below can never serve a stale theme.
static PALETTE_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

thread_local! {
    /// `pal()` is called hundreds of times per frame; this skips the context lock
    /// and lookup (and the per-frame clone) once the palette is known.
    static PALETTE_CACHE: std::cell::Cell<Option<(u64, Palette)>> = const { std::cell::Cell::new(None) };
}

#[inline]
/// Drops the per-thread palette cache, so `pal()` re-derives from `ui.visuals().dark_mode`.
///
/// Production calls this from `apply_theme`; the headless previews call it after switching the
/// egui theme, otherwise a light render would keep painting the dark palette cached by the
/// previous render on the same thread.
pub fn reset_palette_cache() {
    PALETTE_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

#[inline]
pub fn pal(ui: &egui::Ui) -> Palette {
    let generation = PALETTE_GENERATION.load(std::sync::atomic::Ordering::Relaxed);
    if let Some(cached) = PALETTE_CACHE.with(|c| match c.get() {
        Some((cached_gen, palette)) if cached_gen == generation => Some(palette),
        _ => None,
    }) {
        return cached;
    }
    let palette = ui
        .ctx()
        .data(|d| d.get_temp::<Palette>(egui::Id::NULL.with(THEME_PALETTE_KEY)))
        .unwrap_or_else(|| Palette::of(ui.visuals().dark_mode));
    PALETTE_CACHE.with(|c| c.set(Some((generation, palette))));
    palette
}

pub const GREEN: Color32 = Color32::from_rgb(0x00, 0xB0, 0x6B);
/// Ink for text on a filled accent (the green Join buttons). White on `GREEN` is 2.5:1,
/// which is not readable; this is 7.3:1 on the same fill.
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x06, 0x1A, 0x12);
pub const BLUE: Color32 = Color32::from_rgb(0, 162, 255);
pub const ORANGE: Color32 = Color32::from_rgb(246, 136, 2);
/// The accent colours as *text* on the light palette. The accents themselves are fills: they
/// are 2.5-3:1 on white, these are 5.5-6.6:1 on the light card and 4.9-5.6:1 on its surface.
pub const GREEN_INK: Color32 = Color32::from_rgb(0x00, 0x6B, 0x45);
pub const BLUE_INK: Color32 = Color32::from_rgb(0x00, 0x5F, 0x9E);
pub const ORANGE_INK: Color32 = Color32::from_rgb(0x9A, 0x54, 0x00);
pub const RED_INK: Color32 = Color32::from_rgb(0xB3, 0x26, 0x1E);

/// An accent's readable text form on the current theme: the accent itself on the dark palette,
/// the matching ink on the light one. Unknown colours are returned unchanged.
pub fn ink(color: Color32, dark: bool) -> Color32 {
    if dark {
        return color;
    }
    if color == GREEN {
        GREEN_INK
    } else if color == BLUE {
        BLUE_INK
    } else if color == ORANGE {
        ORANGE_INK
    } else if color == RED {
        RED_INK
    } else {
        // A custom accent, or any other colour a page picked: keep its hue and darken it just
        // enough to read on the light card.
        darken_for_light(color)
    }
}

/// WCAG contrast ratio between two colours, 1:1 (identical) to 21:1 (black on white).
pub fn contrast_ratio(a: Color32, b: Color32) -> f32 {
    let la = relative_luminance([a.r(), a.g(), a.b()]);
    let lb = relative_luminance([b.r(), b.g(), b.b()]);
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Contrast of a colour against a white card, the ratio the light palette's text must clear.
pub fn contrast_on_white(color: Color32) -> f32 {
    contrast_ratio(color, Color32::WHITE)
}

/// `color` blended towards black until it clears 4.5:1 on white, so an accent that is not one of
/// the four named ones still reads as text in the light theme.
fn darken_for_light(color: Color32) -> Color32 {
    let mut out = color;
    for _ in 0..24 {
        if contrast_on_white(out) >= 4.5 {
            break;
        }
        let next = out.gamma_multiply(0.86);
        if next == out {
            break;
        }
        out = next;
    }
    out
}

/// The text form of an accent for the theme `ui` is currently drawing, which is what pages use
/// in a label or a button caption. Fills keep the accent itself.
pub fn text_ink(ui: &egui::Ui, color: Color32) -> Color32 {
    ink(color, ui.visuals().dark_mode)
}

/// Ink for a warning line or title drawn on the current theme's card background.
pub fn warning_ink(dark: bool) -> Color32 {
    ink(ORANGE, dark)
}
pub const RED: Color32 = Color32::from_rgb(210, 50, 50);

pub fn compact(n: u64) -> String {
    let (v, s) = if n >= 1_000_000 {
        (n as f64 / 1_000_000.0, "M")
    } else if n >= 1_000 {
        (n as f64 / 1_000.0, "K")
    } else {
        return n.to_string();
    };
    let t = format!("{v:.1}");
    format!("{}{s}", t.trim_end_matches(".0"))
}

pub fn crisp_font_tweak() -> egui::FontTweak {
    egui::FontTweak {
        hinting: Some(true),
        hinting_target: egui::epaint::text::HintingTarget::Smooth(
            egui::epaint::text::SmoothHinting {
                light: false,
                symmetric_rendering: false,
                preserve_linear_metrics: false,
            },
        ),
        subpixel_binning: Some(false),
        ..Default::default()
    }
}

#[cfg(windows)]
const UI_FONT_CANDIDATES: &[&str] = &[
    r"C:\Windows\Fonts\segoeui.ttf",
    r"C:\Windows\Fonts\arial.ttf",
];
#[cfg(target_os = "macos")]
const UI_FONT_CANDIDATES: &[&str] = &[
    "/System/Library/Fonts/SFNS.ttf",
    "/System/Library/Fonts/Supplemental/Arial.ttf",
    "/Library/Fonts/Arial.ttf",
];

/// Consolas is the crisp Windows terminal font; the fallback is the bitmap-safe system
/// Courier so a stripped Windows install still gets a monospaced face.
#[cfg(windows)]
const MONO_FONT_CANDIDATES: &[&str] = &[
    r"C:\Windows\Fonts\consola.ttf",
    r"C:\Windows\Fonts\cour.ttf",
];

#[cfg(windows)]
const SYMBOL_FONT_CANDIDATES: &[&str] = &[r"C:\Windows\Fonts\seguisym.ttf"];
#[cfg(target_os = "macos")]
const SYMBOL_FONT_CANDIDATES: &[&str] = &[
    "/System/Library/Fonts/Apple Symbols.ttf",
    "/System/Library/Fonts/Symbol.ttf",
];

#[cfg(windows)]
const BOLD_FONT_CANDIDATES: &[&str] = &[
    r"C:\Windows\Fonts\segoeuib.ttf",
    r"C:\Windows\Fonts\arialbd.ttf",
];
#[cfg(target_os = "macos")]
const BOLD_FONT_CANDIDATES: &[&str] = &[
    "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
    "/System/Library/Fonts/Supplemental/Arial Rounded Bold.ttf",
];

#[cfg(windows)]
const BLACK_FONT_CANDIDATES: &[&str] = &[
    r"C:\Windows\Fonts\seguibl.ttf",
    r"C:\Windows\Fonts\ariblk.ttf",
    r"C:\Windows\Fonts\segoeuib.ttf",
];
#[cfg(target_os = "macos")]
const BLACK_FONT_CANDIDATES: &[&str] = &[
    "/System/Library/Fonts/Supplemental/Arial Black.ttf",
    "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
];

/// No system font paths on a platform with neither font layout above: `install_fonts` then
/// keeps egui's built-in faces. The headless harness compiles this file on Linux to check the
/// palette, so the names still have to exist.
#[cfg(not(any(windows, target_os = "macos")))]
const UI_FONT_CANDIDATES: &[&str] = &[];
#[cfg(not(any(windows, target_os = "macos")))]
const SYMBOL_FONT_CANDIDATES: &[&str] = &[];
#[cfg(not(any(windows, target_os = "macos")))]
const BOLD_FONT_CANDIDATES: &[&str] = &[];
#[cfg(not(any(windows, target_os = "macos")))]
const BLACK_FONT_CANDIDATES: &[&str] = &[];

fn read_first_font(candidates: &[&str]) -> Option<Vec<u8>> {
    candidates.iter().find_map(|path| fs::read(path).ok())
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let tweak = crisp_font_tweak();

    if let Some(bytes) = read_first_font(UI_FONT_CANDIDATES) {
        let mut data = egui::FontData::from_owned(bytes);
        data.tweak = tweak.clone();
        fonts
            .font_data
            .insert("segoe_ui".to_owned(), Arc::new(data));
        if let Some(prop) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            prop.insert(0, "segoe_ui".to_owned());
        }
    }

    // Numbers in the HUD and the logs are read in the monospaced family; Consolas keeps
    // them aligned the way the macOS build's system mono face does.
    #[cfg(windows)]
    if let Some(bytes) = read_first_font(MONO_FONT_CANDIDATES) {
        let mut data = egui::FontData::from_owned(bytes);
        data.tweak = tweak.clone();
        fonts
            .font_data
            .insert("creblox_mono".to_owned(), Arc::new(data));
        if let Some(mono) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
            mono.insert(0, "creblox_mono".to_owned());
        }
    }

    if let Some(bytes) = read_first_font(SYMBOL_FONT_CANDIDATES) {
        let mut data = egui::FontData::from_owned(bytes);
        data.tweak = tweak.clone();
        fonts
            .font_data
            .insert("segoe_sym".to_owned(), Arc::new(data));
        if let Some(prop) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            let pos = usize::from(prop.first().is_some_and(|s| s == "segoe_ui"));
            prop.insert(pos, "segoe_sym".to_owned());
        }
    }

    let bold_bytes = read_first_font(BOLD_FONT_CANDIDATES);
    let mut bold_chain = Vec::new();
    if let Some(bytes) = bold_bytes {
        let mut data = egui::FontData::from_owned(bytes);
        data.tweak = tweak.clone();
        fonts
            .font_data
            .insert("segoe_bold".to_owned(), Arc::new(data));
        bold_chain.push("segoe_bold".to_owned());
    }
    if fonts.font_data.contains_key("segoe_sym") {
        bold_chain.push("segoe_sym".to_owned());
    }
    if let Some(prop) = fonts.families.get(&egui::FontFamily::Proportional) {
        bold_chain.extend(prop.iter().cloned());
    }
    fonts
        .families
        .insert(egui::FontFamily::Name("Bold".into()), bold_chain);

    let logo_bytes = read_first_font(BLACK_FONT_CANDIDATES);
    let mut logo_chain = Vec::new();
    if let Some(bytes) = logo_bytes {
        let mut data = egui::FontData::from_owned(bytes);
        data.tweak = tweak;
        fonts
            .font_data
            .insert("logo_black".to_owned(), Arc::new(data));
        logo_chain.push("logo_black".to_owned());
    }
    if let Some(prop) = fonts.families.get(&egui::FontFamily::Proportional) {
        logo_chain.extend(prop.iter().cloned());
    }
    fonts
        .families
        .insert(egui::FontFamily::Name("LogoBlack".into()), logo_chain);

    ctx.set_fonts(fonts);
}

fn relative_luminance(rgb: [u8; 3]) -> f32 {
    let ch = |c: u8| {
        let s = c as f32 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * ch(rgb[0]) + 0.7152 * ch(rgb[1]) + 0.0722 * ch(rgb[2])
}

pub fn is_dark_color(rgb: [u8; 3]) -> bool {
    let lum = relative_luminance(rgb);
    // Warm/rose hues stay cleaner with crisp white text up to slightly higher luminance
    if rgb[0] > rgb[1].saturating_add(35) {
        lum < 0.28
    } else {
        lum < 0.20
    }
}

pub fn effective_dark_mode(settings: &Settings) -> bool {
    settings.dark
}

pub fn effective_text_color(settings: &Settings) -> Color32 {
    let dark = effective_dark_mode(settings);
    let custom_bg = settings.bg_mode != BgMode::ThemeDefault;
    match settings.text_mode {
        TextColorMode::Green => {
            if dark {
                Color32::from_rgb(126, 248, 172)
            } else {
                Color32::from_rgb(12, 118, 68)
            }
        }
        TextColorMode::Auto | TextColorMode::White | TextColorMode::Dark => {
            if custom_bg {
                if dark {
                    Color32::from_rgb(252, 253, 255)
                } else {
                    Color32::from_rgb(16, 19, 26)
                }
            } else {
                Palette::of(dark).text
            }
        }
    }
}

pub fn panel_chrome_fill(ui: &egui::Ui, settings: &Settings) -> Color32 {
    let dark = effective_dark_mode(settings);
    if settings.glass_edition {
        let alpha = (settings.glass_opacity.clamp(0.20, 0.92) * 145.0 + 36.0)
            .round()
            .clamp(44.0, 212.0) as u8;
        return match settings.bg_mode {
            BgMode::SolidColor => {
                if dark {
                    mix_color(
                        Color32::from_rgb(18, 20, 25),
                        settings.bg_color,
                        0.16,
                        alpha,
                    )
                } else {
                    mix_color(
                        Color32::from_rgb(255, 255, 255),
                        settings.bg_color,
                        0.10,
                        alpha,
                    )
                }
            }
            BgMode::ThemeDefault | BgMode::Wallpaper => {
                if dark {
                    Color32::from_rgba_unmultiplied(20, 22, 27, alpha)
                } else {
                    Color32::from_rgba_unmultiplied(255, 255, 255, alpha)
                }
            }
        };
    }
    match settings.bg_mode {
        BgMode::ThemeDefault => tokens(ui).chrome,
        BgMode::SolidColor => {
            if dark {
                mix_color(Color32::from_rgb(13, 15, 21), settings.bg_color, 0.16, 200)
            } else {
                mix_color(
                    Color32::from_rgb(255, 255, 255),
                    settings.bg_color,
                    0.12,
                    214,
                )
            }
        }
        BgMode::Wallpaper => {
            if dark {
                Color32::from_rgba_unmultiplied(15, 18, 24, 194)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 206)
            }
        }
    }
}

#[allow(dead_code)]
pub fn paint_glass_sheen(painter: &egui::Painter, rect: egui::Rect, radius: u8, p: Palette) {
    if !p.glass_edition || p.glass_highlight <= 0.01 || rect.width() < 12.0 || rect.height() < 10.0
    {
        return;
    }
    let h = (rect.height() * 0.28).clamp(8.0, 26.0);
    let band = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), rect.top() + h));
    let top_alpha = (18.0 * p.glass_highlight).round().clamp(4.0, 26.0) as u8;
    painter.rect_filled(
        band,
        CornerRadius {
            nw: radius,
            ne: radius,
            sw: 0,
            se: 0,
        },
        Color32::from_rgba_unmultiplied(255, 255, 255, top_alpha),
    );
    let inset = (radius as f32 * 0.45).clamp(4.0, rect.width() * 0.25);
    let rim_alpha = (55.0 + 95.0 * p.glass_highlight).round().clamp(30.0, 170.0) as u8;
    painter.line_segment(
        [
            egui::pos2(rect.left() + inset, rect.top() + 0.8),
            egui::pos2(rect.right() - inset, rect.top() + 0.8),
        ],
        egui::Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(255, 255, 255, rim_alpha),
        ),
    );
}

fn rgb_to_hsv(rgb: [u8; 3]) -> (f32, f32, f32) {
    let r = rgb[0] as f32 / 255.0;
    let g = rgb[1] as f32 / 255.0;
    let b = rgb[2] as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d < 1e-5 {
        0.0
    } else if (max - r).abs() < 1e-5 {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if (max - g).abs() < 1e-5 {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max < 1e-5 { 0.0 } else { d / max };
    (h, s, max)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> Color32 {
    let c = v * s;
    let x = c * (1.0 - (((h / 60.0) % 2.0) - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = match (h / 60.0).floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Color32::from_rgb(
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

pub fn theme_accent(settings: &Settings) -> Color32 {
    let dark = effective_dark_mode(settings);
    if settings.bg_mode == BgMode::SolidColor {
        let (h, s, _) = rgb_to_hsv(settings.bg_color);
        if s >= 0.14 {
            return hsv_to_rgb(h, s.clamp(0.68, 0.90), if dark { 0.88 } else { 0.68 });
        }
    }
    if settings.text_mode == TextColorMode::Green {
        GREEN
    } else if dark {
        GREEN
    } else {
        BLUE
    }
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    mix_color(a, [b.r(), b.g(), b.b()], t, a.a())
}

pub fn accent_color(ui: &egui::Ui) -> Color32 {
    ui.visuals().selection.stroke.color
}

pub fn apply_theme(ctx: &egui::Context, settings: &Settings) {
    let dark = effective_dark_mode(settings);
    let custom_bg = settings.bg_mode != BgMode::ThemeDefault;
    let p = Palette::from_settings(settings);
    let text_color = p.text;
    ctx.data_mut(|d| d.insert_temp(egui::Id::NULL.with(THEME_PALETTE_KEY), p));
    reset_palette_cache();
    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = if custom_bg {
        Color32::TRANSPARENT
    } else {
        p.bg
    };
    v.window_fill = if settings.glass_edition {
        Color32::from_rgba_unmultiplied(
            p.card_bg.r(),
            p.card_bg.g(),
            p.card_bg.b(),
            p.card_bg.a().saturating_add(24).min(240),
        )
    } else if custom_bg {
        if dark {
            mix_color(Color32::from_rgb(18, 22, 30), settings.bg_color, 0.14, 244)
        } else {
            mix_color(
                Color32::from_rgb(252, 253, 255),
                settings.bg_color,
                0.08,
                246,
            )
        }
    } else {
        p.bg
    };
    v.extreme_bg_color = p.extreme_bg;
    v.faint_bg_color = p.card_bg;
    v.override_text_color = Some(text_color);
    v.text_options.font_hinting = true;
    // Subpixel binning snaps glyphs to the pixel grid: sharper text, no fuzzy stems.
    v.text_options.subpixel_binning = true;
    // 6 px controls, 8 px cards, 10 px modals - the whole radius scale from one token.
    v.window_corner_radius = CornerRadius::same(
        p.corner_radius
            .saturating_add(2)
            .min(RADIUS_MODAL),
    );
    v.window_stroke = egui::Stroke::new(1.0, p.border);
    if settings.glass_edition {
        v.window_shadow = egui::Shadow {
            offset: [0, 8],
            blur: 22,
            spread: 0,
            color: Color32::from_black_alpha(if dark { 86 } else { 26 }),
        };
    }

    // Controls sit one step below cards: 12 px cards give 8 px buttons, and the scale never
    // exceeds the modal radius however round the user makes the corners.
    let r8 = CornerRadius::same(
        p.corner_radius
            .saturating_sub(4)
            .clamp(RADIUS_CONTROL, RADIUS_MODAL),
    );
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, p.border);
    v.widgets.noninteractive.corner_radius = r8;
    v.widgets.noninteractive.fg_stroke.color = text_color;
    v.widgets.inactive.weak_bg_fill = p.widget_inactive;
    v.widgets.inactive.bg_fill = p.widget_inactive;
    v.widgets.inactive.bg_stroke = if settings.text_border_color.is_some() || settings.glass_edition
    {
        egui::Stroke::new(1.0, p.text_border)
    } else {
        egui::Stroke::NONE
    };
    v.widgets.inactive.corner_radius = r8;
    v.widgets.inactive.fg_stroke.color = text_color;
    v.widgets.hovered.weak_bg_fill = p.widget_hovered;
    v.widgets.hovered.bg_fill = p.widget_hovered;
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, p.border);
    v.widgets.hovered.corner_radius = r8;
    v.widgets.hovered.fg_stroke.color = text_color;
    v.widgets.active.weak_bg_fill = p.selected_bg;
    v.widgets.active.bg_fill = p.selected_bg;
    let accent = theme_accent(settings);
    // Focus is a 1 px accent rim at 65%, never a thicker or brighter glow: it stays crisp on
    // the OpenGL renderer and reads on both the canvas and a card.
    let focus = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 166);
    v.widgets.active.bg_stroke = egui::Stroke::new(1.0, focus);
    v.widgets.active.corner_radius = r8;
    v.widgets.active.fg_stroke.color = text_color;
    v.widgets.open.corner_radius = r8;
    // Inactive inputs keep the hairline border, so a field is a field even before it is
    // touched. Hovered controls use the stronger hairline, active ones the accent rim.
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, p.border);
    v.selection.bg_fill = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 55);
    v.selection.stroke = egui::Stroke::new(1.0, focus);

    let theme = if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    // Read by the handful of places that animate on their own clock (toasts).
    ctx.data_mut(|d| {
        d.insert_temp(
            egui::Id::NULL.with("creblox_motion_on"),
            settings.animations_enabled,
        );
    });
    ctx.set_theme(theme);
    ctx.style_mut_of(theme, |s| {
        s.visuals = v;
        // 0 turns off every built-in egui fade/slide (hover, collapsing, scrolling...).
        s.animation_time = if settings.animations_enabled && settings.hover_animations {
            0.16
        } else {
            0.0
        };
        s.spacing.button_padding = egui::vec2(14.0, 7.0);
        s.spacing.item_spacing = egui::vec2(10.0, 8.0);
        // No visible scroll handle: wheel and trackpad already scroll every page, and
        // the thin bar on the right only covered content. A zero-width floating style
        // keeps the scrolling itself (and its momentum) but draws nothing.
        let mut scroll = egui::style::ScrollStyle::floating();
        scroll.bar_width = 0.0;
        scroll.floating_width = 0.0;
        scroll.floating_allocated_width = 0.0;
        scroll.content_margin = egui::Margin::ZERO;
        s.spacing.scroll = scroll;
    });
}

/// True while the user has left interface motion on. Set by [`apply_theme`].
pub fn motion_enabled(ctx: &egui::Context) -> bool {
    ctx.data(|d| {
        d.get_temp::<bool>(egui::Id::NULL.with("creblox_motion_on"))
            .unwrap_or(true)
    })
}

// ---------------------------------------------------------------------------
// CREBLOX design system
// ---------------------------------------------------------------------------
//
// One vocabulary for the whole app: 4 px spacing rhythm, three radii, four type sizes, one
// accent and three semantic status colours. Pages ask for a *role* (card, control, modal),
// never a number, so a single change here moves every view together.

/// Spacing rhythm. Everything is a multiple of 4 px; 16, 20, 24 and 32 separate sections.
pub const SPACE_1: f32 = 4.0;
pub const SPACE_2: f32 = 8.0;
pub const SPACE_3: f32 = 12.0;
pub const SPACE_4: f32 = 16.0;
pub const SPACE_5: f32 = 20.0;
pub const SPACE_6: f32 = 24.0;
pub const SPACE_8: f32 = 32.0;

/// Badges and text fields.
pub const RADIUS_BADGE: u8 = 6;
/// Buttons, dropdowns and sustained controls.
pub const RADIUS_CONTROL: u8 = 8;
/// Cards, panels and dialogs.
pub const RADIUS_CARD: u8 = 12;
/// Floating surfaces (windows, modals).
pub const RADIUS_MODAL: u8 = 12;
/// Fully rounded controls: pills, chips, toggle tracks and segmented controls. egui takes a
/// `u8`, so 255 is the pill radius - visually identical to the 999 px in the design spec.
pub const RADIUS_PILL: u8 = 255;

/// Hero names and the largest page title.
pub const TEXT_HERO: f32 = 26.0;
/// Page title/the one primary heading per screen.
pub const TEXT_PAGE: f32 = 20.0;
/// Group headings inside a page.
pub const TEXT_SECTION: f32 = 16.0;
/// Card titles.
pub const TEXT_CARD: f32 = 14.0;
pub const TEXT_BODY: f32 = 13.0;
pub const TEXT_SMALL: f32 = 12.0;
pub const TEXT_META: f32 = 11.0;

/// Resolved roles for the current theme. A view of [`Palette`] in design-system terms.
///
/// Elevation lives in the palette (`p.bg` -> canvas, `p.card_bg` -> surface,
/// `p.hover_bg` -> hover); these are the text, hairline and accent roles that cards,
/// sections and controls share.
#[derive(Clone, Copy, Debug)]
pub struct Tokens {
    /// 1 px resting border: `rgba(255,255,255,0.07)` dark, `rgba(0,0,0,0.07)` light.
    pub hairline: Color32,
    /// 1 px hover/focus border, roughly twice the resting contrast.
    pub hairline_strong: Color32,
    /// The window canvas.
    pub canvas: Color32,
    /// Sidebar and top chrome.
    pub chrome: Color32,
    /// Cards and containers.
    pub card: Color32,
    /// Hovered cards, popovers and raised controls.
    pub elevated: Color32,
    pub text: Color32,
    pub muted: Color32,
    /// The single signature accent (primary CTA, active nav, focused input).
    pub accent: Color32,
}

/// One of the six shipped themes. A preset is only a set of settings values: the palette
/// itself is still generated by [`Palette::from_settings`], so every screen reads the same
/// token roles whichever theme is active.
#[derive(Clone, Copy, Debug)]
pub struct ThemePreset {
    pub name: &'static str,
    pub dark: bool,
    pub bg_mode: BgMode,
    pub bg_color: [u8; 3],
    pub text_mode: TextColorMode,
    pub borders: Option<[u8; 3]>,
    pub profile: Option<[u8; 3]>,
    pub friends: Option<[u8; 3]>,
    pub games: Option<[u8; 3]>,
    pub text_border: Option<[u8; 3]>,
    /// The colour of the preset's dot and live preview swatch.
    pub accent: [u8; 3],
}

/// Dark, Light, Mint, Rose, Ocean and Sand. This is the single source of truth for the theme
/// swatches; Settings only applies the chosen preset's values to `Settings`.
pub const THEME_PRESETS: [ThemePreset; 6] = [
    ThemePreset {
        name: "Dark",
        dark: true,
        bg_mode: BgMode::ThemeDefault,
        bg_color: [17, 19, 24],
        text_mode: TextColorMode::Auto,
        borders: None,
        profile: None,
        friends: None,
        games: None,
        text_border: None,
        accent: [0, 176, 111],
    },
    ThemePreset {
        name: "Light",
        dark: false,
        bg_mode: BgMode::ThemeDefault,
        bg_color: [248, 249, 250],
        text_mode: TextColorMode::Auto,
        borders: None,
        profile: None,
        friends: None,
        games: None,
        text_border: None,
        accent: [0, 148, 255],
    },
    ThemePreset {
        name: "Mint",
        dark: true,
        bg_mode: BgMode::SolidColor,
        bg_color: [14, 22, 30],
        text_mode: TextColorMode::Auto,
        borders: Some([34, 197, 148]),
        profile: Some([0, 214, 143]),
        friends: Some([56, 224, 168]),
        games: Some([28, 170, 132]),
        text_border: Some([48, 210, 160]),
        accent: [0, 214, 143],
    },
    ThemePreset {
        name: "Rose",
        dark: true,
        bg_mode: BgMode::SolidColor,
        bg_color: [56, 18, 34],
        text_mode: TextColorMode::Auto,
        borders: Some([232, 92, 142]),
        profile: Some([255, 118, 168]),
        friends: Some([248, 138, 180]),
        games: Some([212, 76, 128]),
        text_border: Some([244, 122, 168]),
        accent: [255, 118, 168],
    },
    ThemePreset {
        name: "Ocean",
        dark: true,
        bg_mode: BgMode::SolidColor,
        bg_color: [14, 28, 48],
        text_mode: TextColorMode::Auto,
        borders: Some([62, 162, 240]),
        profile: Some([76, 194, 255]),
        friends: Some([96, 210, 255]),
        games: Some([52, 146, 224]),
        text_border: Some([86, 188, 255]),
        accent: [76, 194, 255],
    },
    ThemePreset {
        name: "Sand",
        dark: false,
        bg_mode: BgMode::SolidColor,
        bg_color: [244, 237, 226],
        text_mode: TextColorMode::Auto,
        borders: Some([178, 156, 130]),
        profile: Some([152, 124, 94]),
        friends: Some([134, 156, 118]),
        games: Some([168, 144, 118]),
        text_border: Some([154, 132, 106]),
        accent: [152, 124, 94],
    },
];

/// Semantic status colours: only ever drawn as a 5 px dot.
pub const EMERALD_RGB: (u8, u8, u8) = (0x34, 0xD3, 0x99);
pub const AMBER_RGB: (u8, u8, u8) = (0xF5, 0xB0, 0x4B);

/// Resolves the design tokens for this frame.
pub fn tokens(ui: &egui::Ui) -> Tokens {
    let p = pal(ui);
    let dark = ui.visuals().dark_mode;
    Tokens {
        hairline: p.border,
        hairline_strong: if dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 33)
        } else {
            Color32::from_rgba_unmultiplied(0, 0, 0, 38)
        },
        canvas: p.bg,
        chrome: p.chrome_bg,
        card: p.card_bg,
        elevated: p.surface_bg,
        text: p.text,
        muted: p.muted,
        accent: accent_color(ui),
    }
}

/// Page header: 20 px semibold.
pub fn font_page() -> egui::FontId {
    egui::FontId::new(
        TEXT_PAGE,
        egui::FontFamily::Name("Bold".into()),
    )
}

/// Hero or dialog title: 26 px semibold.
pub fn font_title() -> egui::FontId {
    egui::FontId::new(
        TEXT_HERO,
        egui::FontFamily::Name("Bold".into()),
    )
}

/// Group heading: 16 px semibold.
pub fn font_section() -> egui::FontId {
    egui::FontId::new(
        TEXT_SECTION,
        egui::FontFamily::Name("Bold".into()),
    )
}

/// Card title: 14 px semibold.
pub fn font_card() -> egui::FontId {
    egui::FontId::new(
        TEXT_CARD,
        egui::FontFamily::Name("Bold".into()),
    )
}

/// Helper text: 12 px, one step above metadata so descriptions stay effortless to read.
pub fn font_small() -> egui::FontId {
    egui::FontId::proportional(TEXT_SMALL)
}

/// Metadata and micro-labels: 11 px.
pub fn font_meta() -> egui::FontId {
    egui::FontId::proportional(TEXT_META)
}

/// Numbers that must not jitter between frames: monospaced digits.
pub fn font_tabular(size: f32) -> egui::FontId {
    egui::FontId::monospace(size)
}

pub fn page_header(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let t = tokens(ui);
    ui.add(
        egui::Label::new(
            egui::RichText::new(text)
                .font(font_page())
                .color(t.text),
        )
        .truncate(),
    )
}

/// Section header with the 24 px block rhythm the pages share.
pub fn section_header(ui: &mut egui::Ui, text: &str) {
    let t = tokens(ui);
    ui.add_space(SPACE_6);
    ui.add(
        egui::Label::new(
            egui::RichText::new(text)
                .font(font_section())
                .color(t.text),
        )
        .truncate(),
    );
    ui.add_space(SPACE_2);
}

/// An outlined pill for compact filters and value badges (`Any`, `75%+`, `1M+`).
pub fn value_pill(ui: &mut egui::Ui, text: &str, active: bool) -> egui::Response {
    let t = tokens(ui);
    let label = egui::RichText::new(text)
        .font(font_tabular(TEXT_META))
        .color(if active { t.text } else { t.muted });
    ui.add(
        egui::Button::new(label)
            .fill(if active { pal(ui).hover_bg } else { Color32::TRANSPARENT })
            .stroke(egui::Stroke::new(
                1.0,
                if active { t.hairline_strong } else { t.hairline },
            ))
            .corner_radius(RADIUS_PILL)
            .min_size(egui::vec2(0.0, 22.0)),
    )
}

pub fn card_frame_colored(margin: i8, fill: Color32, border: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, border))
        .corner_radius(RADIUS_CARD)
        .inner_margin(margin)
}

pub fn card_frame(ui: &egui::Ui, margin: i8) -> egui::Frame {
    let p = pal(ui);
    let t = tokens(ui);
    let mut frame = egui::Frame::new()
        .fill(t.card)
        .stroke(egui::Stroke::new(1.0, t.hairline))
        .corner_radius(p.corner_radius)
        .inner_margin(margin);
    if p.glass_edition {
        let dark = ui.visuals().dark_mode;
        frame = frame.shadow(egui::Shadow {
            offset: [0, 5],
            blur: 16,
            spread: 0,
            color: Color32::from_black_alpha(if dark { 58 } else { 20 }),
        });
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::{BLUE, GREEN, Palette, is_dark_color, theme_accent};
    use crate::settings::{BgMode, Settings};
    use eframe::egui::Color32;

    #[test]
    fn detects_rose_and_light_dark_contrast_correctly() {
        // Deep rose & vibrant rose should trigger light/white text
        assert!(is_dark_color([184, 50, 95]));
        assert!(is_dark_color([222, 74, 122]));
        // Soft pastel rose & warm sand should trigger dark text
        assert!(!is_dark_color([248, 212, 226]));
        assert!(!is_dark_color([245, 239, 230]));
        // Deep navy should trigger light text
        assert!(is_dark_color([16, 30, 48]));
    }

    #[test]
    fn theme_accent_tracks_theme_mode_and_color() {
        let mut s = Settings::default();
        s.dark = true;
        s.bg_mode = BgMode::ThemeDefault;
        assert_eq!(theme_accent(&s), GREEN);

        s.dark = false;
        assert_eq!(theme_accent(&s), BLUE);

        s.bg_mode = BgMode::SolidColor;
        s.bg_color = [184, 50, 95]; // rose theme -> red-dominant accent
        let rose_accent = theme_accent(&s);
        assert!(rose_accent.r() > rose_accent.g() && rose_accent.r() > rose_accent.b());
    }

    #[test]
    fn custom_borders_and_harmonized_background_apply_cleanly() {
        let mut s = Settings::default();
        s.bg_mode = BgMode::SolidColor;
        s.bg_color = [184, 50, 95];
        s.borders_color = Some([240, 210, 220]);
        s.profile_color = Some([255, 130, 175]);
        s.friends_color = Some([110, 220, 170]);
        s.games_border_color = Some([120, 185, 255]);
        s.text_border_color = Some([255, 235, 130]);

        let p = Palette::from_settings(&s);
        assert_eq!(p.border, Color32::from_rgb(240, 210, 220));
        assert_eq!(p.profile_border, Color32::from_rgb(255, 130, 175));
        assert_eq!(p.friends_border, Color32::from_rgb(110, 220, 170));
        assert_eq!(p.games_border, Color32::from_rgb(120, 185, 255));
        assert_eq!(p.text_border, Color32::from_rgb(255, 235, 130));
        // Card surface should pick up warm rose harmony
        assert!(p.card_bg.r() > p.card_bg.g());
    }

    #[test]
    fn glass_liquid_edition_applies_neutral_glass_and_roundness() {
        let mut s = Settings::default();
        s.dark = true;
        s.glass_edition = true;
        s.glass_opacity = 0.45;
        s.glass_highlight = 0.85;
        s.corner_roundness = 18;

        let p = Palette::from_settings(&s);
        assert!(p.glass_edition);
        // Keeps the normal background color untouched while making UI cards/surfaces frosted liquid glass.
        assert_eq!(p.bg, Palette::of(true).bg);
        assert_eq!(p.corner_radius, 18);
        assert!(p.card_bg.a() < 200);
        assert!(p.surface_bg.a() < 120);
        assert!(p.border.a() > 100);
    }
}
