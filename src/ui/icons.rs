//! Official Lucide icons, embedded and rasterized once per egui context.
//!
//! The SVG files in `assets/icons/` are the unmodified `lucide-static` 1.84.0 files (ISC,
//! see `assets/icons/LICENSE`). They are compiled into the binary with `include_bytes!`, so
//! icons never touch the network and `CREBLOX.exe` stays a single standalone file.
//!
//! Each 24x24 SVG is rasterized at 32x32 (2x for a 16 pt glyph) into a white-alpha texture
//! once. Drawing multiplies that white texture by the caller's theme colour, so one texture
//! per icon works across every screen, theme and DPI scale.

use std::sync::Arc;

use eframe::egui::{self, Color32, Pos2, Rect, Vec2};

/// A 16 pt icon at 2x. At 4 bytes per texel the full set is 88 KiB.
const ICON_SIZE: u32 = 32;
const TEXTURE_CACHE: &str = "creblox.lucide.icons.v1";

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Home,
    Charts,
    Profile,
    Avatar,
    Notifications,
    Settings,
    Search,
    Play,
    Hop,
    Party,
    Plus,
    Check,
    Star,
    ThumbsUp,
    Users,
    Refresh,
    Sliders,
    Terminal,
    Download,
    X,
    ChevronLeft,
    ChevronRight,
}

impl Icon {
    const ALL: [Self; 22] = [
        Self::Home,
        Self::Charts,
        Self::Profile,
        Self::Avatar,
        Self::Notifications,
        Self::Settings,
        Self::Search,
        Self::Play,
        Self::Hop,
        Self::Party,
        Self::Plus,
        Self::Check,
        Self::Star,
        Self::ThumbsUp,
        Self::Users,
        Self::Refresh,
        Self::Sliders,
        Self::Terminal,
        Self::Download,
        Self::X,
        Self::ChevronLeft,
        Self::ChevronRight,
    ];

    /// The exact official Lucide file bundled for this icon.
    fn svg(self) -> &'static [u8] {
        match self {
            Self::Home => include_bytes!("../../assets/icons/home.svg"),
            Self::Charts => include_bytes!("../../assets/icons/bar-chart-2.svg"),
            Self::Profile => include_bytes!("../../assets/icons/user.svg"),
            Self::Avatar => include_bytes!("../../assets/icons/smile.svg"),
            Self::Notifications => include_bytes!("../../assets/icons/bell.svg"),
            Self::Settings => include_bytes!("../../assets/icons/settings.svg"),
            Self::Search => include_bytes!("../../assets/icons/search.svg"),
            Self::Play => include_bytes!("../../assets/icons/play.svg"),
            // A server hop and the Lucide shuffle mark are the same two-arrows gesture.
            Self::Hop => include_bytes!("../../assets/icons/shuffle.svg"),
            Self::Party => include_bytes!("../../assets/icons/users.svg"),
            Self::Plus => include_bytes!("../../assets/icons/plus.svg"),
            Self::Check => include_bytes!("../../assets/icons/check.svg"),
            Self::Star => include_bytes!("../../assets/icons/star.svg"),
            Self::ThumbsUp => include_bytes!("../../assets/icons/thumbs-up.svg"),
            Self::Users => include_bytes!("../../assets/icons/users.svg"),
            Self::Refresh => include_bytes!("../../assets/icons/refresh-cw.svg"),
            Self::Sliders => include_bytes!("../../assets/icons/sliders-horizontal.svg"),
            Self::Terminal => include_bytes!("../../assets/icons/terminal.svg"),
            Self::Download => include_bytes!("../../assets/icons/download.svg"),
            Self::X => include_bytes!("../../assets/icons/x.svg"),
            Self::ChevronLeft => include_bytes!("../../assets/icons/chevron-left.svg"),
            Self::ChevronRight => include_bytes!("../../assets/icons/chevron-right.svg"),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Charts => "bar-chart-2",
            Self::Profile => "user",
            Self::Avatar => "smile",
            Self::Notifications => "bell",
            Self::Settings => "settings",
            Self::Search => "search",
            Self::Play => "play",
            Self::Hop => "shuffle",
            Self::Party => "users",
            Self::Plus => "plus",
            Self::Check => "check",
            Self::Star => "star",
            Self::ThumbsUp => "thumbs-up",
            Self::Users => "users",
            Self::Refresh => "refresh-cw",
            Self::Sliders => "sliders-horizontal",
            Self::Terminal => "terminal",
            Self::Download => "download",
            Self::X => "x",
            Self::ChevronLeft => "chevron-left",
            Self::ChevronRight => "chevron-right",
        }
    }
}

struct IconTextures {
    /// Indexed by `icon as usize`, matching `Icon::ALL`.
    textures: Vec<egui::TextureHandle>,
}

/// Rasterizes and uploads the complete icon set once, so the first painted frame does not
/// pay for SVG parsing or texture creation.
pub fn preload(ctx: &egui::Context) {
    let _ = textures(ctx);
}

/// Paints `icon` inside `rect` in `color`, using the cached white-alpha Lucide texture.
pub fn paint(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let rect = Rect::from_center_size(rect.center(), Vec2::splat(rect.width().min(rect.height())));
    let cache = textures(painter.ctx());
    let Some(texture) = cache.textures.get(icon as usize) else {
        return;
    };
    painter.image(
        texture.id(),
        rect,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        color,
    );
}

fn textures(ctx: &egui::Context) -> Arc<IconTextures> {
    let id = egui::Id::unique(TEXTURE_CACHE);
    if let Some(cache) = ctx.data(|data| data.get_temp::<Arc<IconTextures>>(id)) {
        return cache;
    }

    let mut textures = Vec::with_capacity(Icon::ALL.len());
    for icon in Icon::ALL {
        let image = rasterize(icon.svg()).unwrap_or_else(|| {
            debug_assert!(false, "embedded Lucide icon failed to rasterize: {icon:?}");
            egui::ColorImage::filled([1, 1], Color32::TRANSPARENT)
        });
        textures.push(ctx.load_texture(
            format!("lucide/{}", icon.name()),
            image,
            egui::TextureOptions::LINEAR,
        ));
    }

    let cache = Arc::new(IconTextures { textures });
    ctx.data_mut(|data| data.insert_temp(id, Arc::clone(&cache)));
    cache
}

/// Renders one official SVG into a white, premultiplied 32x32 image.
fn rasterize(svg: &[u8]) -> Option<egui::ColorImage> {
    let svg = std::str::from_utf8(svg).ok()?;
    // Lucide strokes use `currentColor`; usvg resolves it to black. Replace the placeholder
    // with white so the texture is a pure alpha mask and can be tinted to any theme colour.
    let svg = svg.replace("currentColor", "#ffffff");
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).ok()?;
    let source = tree.size().width();
    if !source.is_finite() || source <= 0.0 {
        return None;
    }

    let mut pixmap = resvg::tiny_skia::Pixmap::new(ICON_SIZE, ICON_SIZE)?;
    let scale = ICON_SIZE as f32 / source;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Some(egui::ColorImage::from_rgba_premultiplied(
        [ICON_SIZE as usize, ICON_SIZE as usize],
        pixmap.data(),
    ))
}

/// A small square click target for an icon, used for compact controls such as the carousel
/// chevrons. Returns the interaction response; the caller paints hover/focus state.
#[allow(dead_code)]
pub fn icon_button(ui: &mut egui::Ui, icon: Icon, size: f32, color: Color32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        paint(ui.painter(), rect.shrink(size * 0.2), icon, color);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_official_icon_rasterizes_with_visible_ink() {
        let mut bytes = 0;
        for icon in Icon::ALL {
            let image = rasterize(icon.svg())
                .unwrap_or_else(|| panic!("{} failed to rasterize", icon.name()));
            assert_eq!(
                image.size,
                [ICON_SIZE as usize, ICON_SIZE as usize],
                "{} has the wrong size",
                icon.name()
            );
            let covered = image.pixels.iter().filter(|pixel| pixel.a() > 8).count();
            assert!(
                covered >= 24,
                "{} rasterized empty ({covered} visible pixels)",
                icon.name()
            );
            bytes += image.pixels.len() * 4;
        }
        assert!(
            bytes < 100 * 1024,
            "icon textures exceed the 100 KiB budget: {bytes} bytes"
        );
    }
}
