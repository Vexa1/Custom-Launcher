//! One geometric, 1.5 px-stroke icon set drawn with `egui::Painter`.
//!
//! The launcher used to mix raster navigation glyphs, separate stat PNGs and a handful of
//! text symbols. They all resolve to slightly different weights and optical sizes. These
//! icons share a 24x24 grid, round joins and a single stroke width, so a row of them reads as
//! one family even at 12 px.
//!
//! Everything here is plain line/circle painting: no textures, no extra allocations per
//! frame beyond the tessellator's own vertices.

use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke, Vec2};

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
}

fn point(rect: Rect, x: f32, y: f32) -> Pos2 {
    Pos2::new(
        rect.left() + x / 24.0 * rect.width(),
        rect.top() + y / 24.0 * rect.height(),
    )
}

fn stroke(rect: Rect, color: Color32) -> Stroke {
    // A 1.5 px stroke on a 20 px glyph; thinner at caption sizes and barely heavier on a
    // large empty-state glyph, never the hairline-swallowing 1 px of the old mixed set.
    Stroke::new(1.5 * (rect.width() / 20.0).clamp(0.75, 1.2), color)
}

fn line(painter: &egui::Painter, rect: Rect, a: (f32, f32), b: (f32, f32), color: Color32) {
    painter.line_segment(
        [point(rect, a.0, a.1), point(rect, b.0, b.1)],
        stroke(rect, color),
    );
}

fn polyline(painter: &egui::Painter, rect: Rect, pts: &[(f32, f32)], color: Color32, close: bool) {
    let points: Vec<Pos2> = pts.iter().map(|&(x, y)| point(rect, x, y)).collect();
    if points.len() < 2 {
        return;
    }
    let s = stroke(rect, color);
    if close {
        painter.add(Shape::closed_line(points, s));
    } else {
        painter.add(Shape::line(points, s));
    }
}

fn circle(
    painter: &egui::Painter,
    rect: Rect,
    x: f32,
    y: f32,
    radius: f32,
    color: Color32,
    filled: bool,
) {
    let center = point(rect, x, y);
    let r = radius / 24.0 * rect.width().max(rect.height());
    if filled {
        painter.circle_filled(center, r, color);
    } else {
        painter.circle_stroke(center, r, stroke(rect, color));
    }
}

fn arc_points(cx: f32, cy: f32, r: f32, from_deg: f32, to_deg: f32, steps: usize) -> Vec<(f32, f32)> {
    let mut out = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = from_deg + (to_deg - from_deg) * i as f32 / steps as f32;
        let rad = t.to_radians();
        out.push((cx + r * rad.cos(), cy + r * rad.sin()));
    }
    out
}

/// Paints `icon` inside `rect` in `color` at the set's uniform stroke weight.
pub fn paint(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let rect = Rect::from_center_size(rect.center(), Vec2::splat(rect.width().min(rect.height())));
    match icon {
        Icon::Home => {
            polyline(
                painter,
                rect,
                &[(3.0, 11.0), (12.0, 3.5), (21.0, 11.0)],
                color,
                false,
            );
            polyline(
                painter,
                rect,
                &[
                    (5.0, 10.0),
                    (5.0, 20.5),
                    (9.5, 20.5),
                    (9.5, 14.5),
                    (14.5, 14.5),
                    (14.5, 20.5),
                    (19.0, 20.5),
                    (19.0, 10.0),
                ],
                color,
                false,
            );
        }
        Icon::Charts => {
            line(painter, rect, (3.5, 20.5), (20.5, 20.5), color);
            line(painter, rect, (5.0, 20.0), (5.0, 14.0), color);
            line(painter, rect, (10.0, 20.0), (10.0, 8.5), color);
            line(painter, rect, (15.0, 20.0), (15.0, 11.5), color);
            line(painter, rect, (20.0, 20.0), (20.0, 4.5), color);
        }
        Icon::Profile => {
            circle(painter, rect, 12.0, 8.0, 3.6, color, false);
            polyline(
                painter,
                rect,
                &[
                    (4.5, 20.5),
                    (4.8, 18.1),
                    (7.2, 15.8),
                    (16.8, 15.8),
                    (19.2, 18.1),
                    (19.5, 20.5),
                ],
                color,
                false,
            );
        }
        Icon::Avatar => {
            circle(painter, rect, 12.0, 12.0, 9.0, color, false);
            circle(painter, rect, 9.0, 9.5, 0.8, color, true);
            circle(painter, rect, 15.0, 9.5, 0.8, color, true);
            let mouth = arc_points(12.0, 12.0, 5.0, 25.0, 155.0, 8);
            polyline(painter, rect, &mouth, color, false);
        }
        Icon::Notifications => {
            polyline(
                painter,
                rect,
                &[
                    (6.0, 17.5),
                    (7.0, 15.0),
                    (7.0, 10.8),
                    (7.3, 9.0),
                    (8.5, 7.0),
                    (10.5, 5.6),
                    (12.0, 5.2),
                    (13.5, 5.6),
                    (15.5, 7.0),
                    (16.7, 9.0),
                    (17.0, 10.8),
                    (17.0, 15.0),
                    (18.0, 17.5),
                ],
                color,
                false,
            );
            line(painter, rect, (6.0, 17.5), (18.0, 17.5), color);
            polyline(
                painter,
                rect,
                &[(10.5, 20.0), (13.5, 20.0)],
                color,
                false,
            );
            line(painter, rect, (12.0, 3.0), (12.0, 4.5), color);
        }
        Icon::Settings => {
            circle(painter, rect, 12.0, 12.0, 6.6, color, false);
            circle(painter, rect, 12.0, 12.0, 2.6, color, false);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let (sin, cos) = a.sin_cos();
                line(
                    painter,
                    rect,
                    (12.0 + 6.4 * cos, 12.0 + 6.4 * sin),
                    (12.0 + 9.0 * cos, 12.0 + 9.0 * sin),
                    color,
                );
            }
        }
        Icon::Search => {
            circle(painter, rect, 10.5, 10.5, 6.5, color, false);
            line(painter, rect, (15.2, 15.2), (20.5, 20.5), color);
        }
        Icon::Play => {
            polyline(
                painter,
                rect,
                &[(8.0, 4.5), (20.0, 12.0), (8.0, 19.5)],
                color,
                true,
            );
        }
        Icon::Hop => {
            let arc = arc_points(12.0, 18.5, 9.0, 180.0, 330.0, 12);
            polyline(painter, rect, &arc, color, false);
            polyline(
                painter,
                rect,
                &[(17.0, 6.2), (19.7, 8.7), (16.0, 9.4)],
                color,
                false,
            );
            line(painter, rect, (3.0, 20.5), (21.0, 20.5), color);
        }
        Icon::Party => {
            polyline(
                painter,
                rect,
                &[
                    (9.0, 3.5),
                    (10.0, 7.0),
                    (13.5, 8.0),
                    (10.0, 9.0),
                    (9.0, 12.5),
                    (8.0, 9.0),
                    (4.5, 8.0),
                    (8.0, 7.0),
                ],
                color,
                true,
            );
            line(painter, rect, (17.0, 4.0), (17.0, 9.0), color);
            line(painter, rect, (14.5, 6.5), (19.5, 6.5), color);
            line(painter, rect, (15.0, 16.0), (15.0, 21.0), color);
            line(painter, rect, (12.5, 18.5), (17.5, 18.5), color);
            circle(painter, rect, 18.5, 13.5, 1.2, color, true);
        }
        Icon::Plus => {
            line(painter, rect, (12.0, 4.0), (12.0, 20.0), color);
            line(painter, rect, (4.0, 12.0), (20.0, 12.0), color);
        }
        Icon::Check => {
            polyline(
                painter,
                rect,
                &[(4.0, 12.5), (9.5, 18.0), (20.0, 6.0)],
                color,
                false,
            );
        }
        Icon::Star => {
            let mut pts = Vec::with_capacity(10);
            for i in 0..10 {
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                let r = if i % 2 == 0 { 9.0 } else { 3.9 };
                pts.push((12.0 + r * a.cos(), 12.0 + r * a.sin()));
            }
            polyline(painter, rect, &pts, color, true);
        }
        Icon::ThumbsUp => {
            polyline(
                painter,
                rect,
                &[
                    (3.5, 10.0),
                    (7.0, 10.0),
                    (10.0, 6.5),
                    (11.2, 3.2),
                    (13.2, 3.2),
                    (14.0, 5.2),
                    (13.2, 10.0),
                    (20.5, 10.0),
                    (19.4, 19.0),
                    (9.0, 20.2),
                    (3.5, 19.0),
                ],
                color,
                true,
            );
            line(painter, rect, (7.0, 10.0), (7.0, 20.2), color);
        }
        Icon::Users => {
            circle(painter, rect, 9.0, 8.2, 3.3, color, false);
            polyline(
                painter,
                rect,
                &[
                    (2.8, 20.2),
                    (3.1, 17.6),
                    (5.5, 14.8),
                    (12.5, 14.8),
                    (14.9, 17.6),
                    (15.2, 20.2),
                ],
                color,
                false,
            );
            circle(painter, rect, 17.0, 9.2, 2.4, color, false);
            polyline(
                painter,
                rect,
                &[
                    (16.0, 14.8),
                    (19.0, 15.0),
                    (21.0, 17.6),
                    (21.0, 20.0),
                ],
                color,
                false,
            );
        }
        Icon::Refresh => {
            let arc = arc_points(12.0, 12.0, 7.2, 205.0, 505.0, 14);
            polyline(painter, rect, &arc, color, false);
            polyline(
                painter,
                rect,
                &[(17.0, 3.8), (19.6, 5.2), (18.8, 8.1)],
                color,
                false,
            );
        }
        Icon::Sliders => {
            for (y, knob) in [(5.5, 8.0), (12.0, 16.0), (18.5, 10.5)] {
                line(painter, rect, (3.0, y), (21.0, y), color);
                circle(painter, rect, knob, y, 2.0, color, true);
            }
        }
        Icon::Terminal => {
            polyline(
                painter,
                rect,
                &[
                    (3.0, 5.0),
                    (21.0, 5.0),
                    (21.0, 19.0),
                    (3.0, 19.0),
                    (3.0, 5.0),
                ],
                color,
                false,
            );
            polyline(
                painter,
                rect,
                &[(7.0, 9.0), (10.0, 12.0), (7.0, 15.0)],
                color,
                false,
            );
            line(painter, rect, (13.0, 15.0), (17.0, 15.0), color);
        }
        Icon::Download => {
            line(painter, rect, (12.0, 3.5), (12.0, 15.0), color);
            polyline(
                painter,
                rect,
                &[(7.5, 10.5), (12.0, 15.0), (16.5, 10.5)],
                color,
                false,
            );
            polyline(
                painter,
                rect,
                &[
                    (3.5, 17.0),
                    (3.5, 20.5),
                    (20.5, 20.5),
                    (20.5, 17.0),
                ],
                color,
                false,
            );
        }
    }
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
