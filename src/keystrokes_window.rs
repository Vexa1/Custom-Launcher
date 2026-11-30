//! The click-through keystroke overlay process (`creblox --keystrokes-window`).
//!
//! Transparent, borderless, always on top and mouse-transparent. It polls the OS key state in
//! [`crate::keystrokes`] and draws only while something is held. The parent holds our stdin
//! pipe; when the launcher exits the pipe closes and this process exits instead of leaving a
//! ghost window on screen.

use eframe::egui;
use std::io::Read;

pub const WINDOW_FLAG: &str = "--keystrokes-window";

/// Entry point for `creblox --keystrokes-window`.
pub fn run() -> eframe::Result<()> {
    // A thread owns stdin. The launcher keeps the write end open for the child's lifetime;
    // parent exit closes it, this read returns 0 and the overlay exits.
    std::thread::spawn(|| {
        let mut stdin = std::io::stdin();
        let mut buf = [0u8; 64];
        loop {
            match stdin.read(&mut buf) {
                Ok(0) | Err(_) => std::process::exit(0),
                Ok(_) => {}
            }
        }
    });

    #[cfg(target_os = "macos")]
    crate::overlay_window::set_accessory_policy();

    let viewport = egui::ViewportBuilder::default()
        .with_title("CREBLOX Keystrokes")
        .with_inner_size([320.0, 96.0])
        .with_position([48.0, 700.0])
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_mouse_passthrough(true)
        .with_taskbar(false)
        .with_resizable(false)
        .with_active(false);
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "CREBLOX Keystrokes",
        options,
        Box::new(|cc| {
            let mut visuals = egui::Visuals::dark();
            visuals.panel_fill = egui::Color32::TRANSPARENT;
            visuals.window_fill = egui::Color32::TRANSPARENT;
            visuals.extreme_bg_color = egui::Color32::TRANSPARENT;
            cc.egui_ctx.set_visuals(visuals);
            let show_mouse = crate::auth::load_settings().keystrokes_show_mouse;
            Ok(Box::new(KeystrokesApp {
                tracker: crate::keystrokes::Tracker::new(),
                show_mouse,
            }))
        }),
    )
}

struct KeystrokesApp {
    tracker: crate::keystrokes::Tracker,
    show_mouse: bool,
}

impl eframe::App for KeystrokesApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.tracker.update(crate::keystrokes::read_down());
        let labels = self.tracker.labels(self.show_mouse);
        let ctx = ui.ctx().clone();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(egui::Color32::TRANSPARENT))
            .show(ui, |ui| {
                if labels.is_empty() {
                    return;
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    for label in labels {
                        egui::Frame::new()
                            .fill(egui::Color32::from_rgba_unmultiplied(8, 10, 14, 205))
                            .stroke(egui::Stroke::new(
                                1.0,
                                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 45),
                            ))
                            .corner_radius(egui::CornerRadius::same(7))
                            .inner_margin(egui::Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(label)
                                        .size(16.0)
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                );
                            });
                        ui.add_space(5.0);
                    }
                });
            });
        // 30 Hz is enough for a key overlay and cheap when nothing is pressed; event-driven
        // repaints alone would miss a key that went down since the last frame.
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }
}
