//! Graphical interface (egui). Reads application state and emits
//! [`Action`](crate::app::Action)s; it never talks to the audio engine,
//! the file system or the OS directly.

/// Phosphor icon codepoints (font registered in [`theme::apply`]).
pub mod icons {
    pub use egui_phosphor::regular::*;
}

pub mod bottom_bar;
pub mod dialogs;
pub mod editor;
pub mod library_view;
pub mod pad;
pub mod settings_view;
pub mod sidebar;
pub mod theme;
pub mod widgets;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Align2, Color32, CornerRadius, Id, RichText};

use crate::app::RustPadApp;
use crate::config::SavedView;

/// Draws the whole window for one frame.
pub fn draw(app: &mut RustPadApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    app.ui.last_window_size = ctx.input(|i| i.viewport().inner_rect.map(|r| r.size()));

    bottom_bar::show(app, ui);
    sidebar::show(app, ui);

    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme::BG)
                .inner_margin(egui::Margin::symmetric(24, 18)),
        )
        .show(ui, |ui| match app.ui.view {
            SavedView::Pad(scope) => pad::show(app, ui, scope),
            SavedView::Library => library_view::show(app, ui),
            SavedView::Settings => settings_view::show(app, ui),
        });

    dialogs::show(app, &ctx);
    drop_overlay(&ctx);
    app.ui.toasts.show(&ctx);
}

/// Full-window hint while files are dragged over the app.
fn drop_overlay(ctx: &egui::Context) {
    let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
    if !hovering {
        return;
    }
    let screen = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        Id::unique("drop_overlay"),
    ));
    painter.rect_filled(screen, 0, Color32::from_black_alpha(190));
    let inner = screen.shrink(24.0);
    painter.rect_stroke(
        inner,
        CornerRadius::same(18),
        egui::Stroke::new(2.0, theme::ACCENT),
        egui::StrokeKind::Inside,
    );
    painter.text(
        screen.center() - egui::vec2(0.0, 14.0),
        Align2::CENTER_CENTER,
        "Solte para importar",
        egui::FontId::proportional(26.0),
        Color32::WHITE,
    );
    painter.text(
        screen.center() + egui::vec2(0.0, 20.0),
        Align2::CENTER_CENTER,
        "Arquivos MP3, WAV, OGG, FLAC, M4A ou pastas",
        egui::FontId::proportional(15.0),
        theme::TEXT_DIM,
    );
}

// ------------------------------------------------------------------ toasts

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

struct Toast {
    text: String,
    kind: ToastKind,
    expires: Instant,
}

/// Small transient notifications. Thread-safe so background threads
/// (e.g. the saver) can report errors too.
#[derive(Clone, Default)]
pub struct Toasts {
    items: Arc<Mutex<Vec<Toast>>>,
}

impl Toasts {
    pub fn sender(&self) -> Toasts {
        self.clone()
    }

    fn push(&self, text: String, kind: ToastKind) {
        let secs = if kind == ToastKind::Error { 7 } else { 3 };
        let mut items = self.items.lock().unwrap();
        items.retain(|t| t.text != text);
        items.push(Toast {
            text,
            kind,
            expires: Instant::now() + Duration::from_secs(secs),
        });
        let excess = items.len().saturating_sub(5);
        items.drain(..excess);
    }

    pub fn info(&self, text: String) {
        self.push(text, ToastKind::Info);
    }
    pub fn success(&self, text: String) {
        self.push(text, ToastKind::Success);
    }
    pub fn error(&self, text: String) {
        self.push(text, ToastKind::Error);
    }

    fn show(&self, ctx: &egui::Context) {
        let mut items = self.items.lock().unwrap();
        let now = Instant::now();
        items.retain(|t| t.expires > now);
        if items.is_empty() {
            return;
        }
        let mut close = None;
        egui::Area::new(Id::unique("toasts"))
            .anchor(Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -72.0))
            .order(egui::Order::Tooltip)
            .show(ctx, |ui| {
                ui.set_max_width(380.0);
                for (i, t) in items.iter().enumerate() {
                    let (icon, color) = match t.kind {
                        ToastKind::Info => (icons::INFO, theme::TEXT_DIM),
                        ToastKind::Success => (icons::CHECK, theme::SUCCESS),
                        ToastKind::Error => (icons::WARNING, theme::DANGER),
                    };
                    let r = egui::Frame::new()
                        .fill(theme::SURFACE_HI)
                        .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.6)))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(icon).color(color).strong());
                                ui.add(
                                    egui::Label::new(RichText::new(&t.text).color(theme::TEXT))
                                        .wrap(),
                                );
                            });
                        });
                    if r.response.interact(egui::Sense::click()).clicked() {
                        close = Some(i);
                    }
                }
            });
        if let Some(i) = close {
            items.remove(i);
        }
        let next = items.iter().map(|t| t.expires).min();
        if let Some(next) = next {
            ctx.request_repaint_after(next.saturating_duration_since(now));
        }
    }
}
