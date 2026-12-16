//! Modal dialogs (edit sound, category name, confirmation).

use egui::{Id, RichText};

use super::editor::EditorOutcome;
use super::theme;
use crate::app::{Action, Dialog, RustPadApp};

pub fn show(app: &mut RustPadApp, ctx: &egui::Context) {
    let Some(mut dialog) = app.ui.dialog.take() else {
        return;
    };
    let mut keep = true;

    let modal = egui::Modal::new(Id::unique("rustpad_modal"));
    let response = modal.show(ctx, |ui| match &mut dialog {
        Dialog::EditSound(editor) => {
            if let EditorOutcome::Close = editor.show(app, ui) {
                keep = false;
            }
            app.ui.capturing_hotkey |= editor.is_capturing();
        }
        Dialog::CategoryName { id, name, error } => {
            ui.set_width(340.0);
            let title = if id.is_some() {
                "Renomear categoria"
            } else {
                "Nova categoria"
            };
            ui.label(RichText::new(title).size(18.0).strong());
            ui.add_space(8.0);
            let r = ui.add(
                egui::TextEdit::singleline(name)
                    .hint_text("Ex.: Memes, Reações, Música…")
                    .desired_width(f32::INFINITY),
            );
            if !r.has_focus() && !r.lost_focus() {
                r.request_focus();
            }
            if let Some(e) = error {
                ui.colored_label(theme::DANGER, e.as_str());
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.add(theme::primary_button("Salvar")).clicked() || enter {
                        // The app closes the dialog on success or sets `error`.
                        app.push(Action::SaveCategoryName {
                            id: *id,
                            name: name.clone(),
                        });
                    }
                    if ui.button("Cancelar").clicked() {
                        keep = false;
                    }
                });
            });
        }
        Dialog::Confirm {
            title,
            message,
            confirm_label,
            action,
        } => {
            ui.set_width(380.0);
            ui.label(RichText::new(title.as_str()).size(18.0).strong());
            ui.add_space(6.0);
            ui.label(message.as_str());
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let danger = egui::Button::new(
                        RichText::new(confirm_label.as_str()).color(egui::Color32::WHITE),
                    )
                    .fill(theme::DANGER);
                    if ui.add(danger).clicked() {
                        app.push(action.clone());
                        keep = false;
                    }
                    if ui.button("Cancelar").clicked() {
                        keep = false;
                    }
                });
            });
        }
    });

    // Esc / click outside closes, except while recording a hotkey.
    if response.should_close() && !app.ui.capturing_hotkey {
        keep = false;
    }
    // An action applied this frame may have replaced the dialog already.
    if keep && app.ui.dialog.is_none() {
        app.ui.dialog = Some(dialog);
    }
}
