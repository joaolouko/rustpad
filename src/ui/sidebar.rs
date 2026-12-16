//! Left navigation: all sounds, library, categories, settings.

use super::icons;
use egui::{Align, Layout, RichText};

use super::{theme, widgets::nav_item};
use crate::app::{Action, RustPadApp};
use crate::config::SavedView;
use crate::library::Scope;
use crate::model::SoundId;

pub fn show(app: &mut RustPadApp, ui: &mut egui::Ui) {
    let mut actions = Vec::new();
    egui::Panel::left("sidebar")
        .resizable(true)
        .default_size(230.0)
        .size_range(190.0..=340.0)
        .show_separator_line(false)
        .frame(
            egui::Frame::new()
                .fill(theme::PANEL)
                .inner_margin(egui::Margin {
                    left: 12,
                    right: 12,
                    top: 16,
                    bottom: 12,
                }),
        )
        .show(ui, |ui| {
            brand(ui);
            ui.add_space(14.0);

            let lib = app.library();
            let view = app.ui.view;

            let all = nav_item(
                ui,
                icons::SQUARES_FOUR,
                "Todos os sons",
                Some(lib.sounds.len()),
                view == SavedView::Pad(Scope::All),
            );
            if all.clicked() {
                actions.push(Action::SetView(SavedView::Pad(Scope::All)));
            }
            drop_target(&all, None, &mut actions);

            if nav_item(
                ui,
                icons::BOOKS,
                "Biblioteca",
                None,
                view == SavedView::Library,
            )
            .clicked()
            {
                actions.push(Action::SetView(SavedView::Library));
            }

            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("CATEGORIAS")
                        .small()
                        .strong()
                        .color(theme::TEXT_DIM),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(egui::Button::new(RichText::new(icons::PLUS).strong()).frame(false))
                        .on_hover_text("Nova categoria")
                        .clicked()
                    {
                        actions.push(Action::NewCategory);
                    }
                });
            });

            egui::ScrollArea::vertical()
                .auto_shrink([false, true])
                .max_height(ui.available_height() - 48.0)
                .show(ui, |ui| {
                    let n = lib.categories.len();
                    for (i, cat) in lib.categories.iter().enumerate() {
                        let scope = Scope::Category(cat.id);
                        let r = nav_item(
                            ui,
                            icons::CIRCLE,
                            &cat.name,
                            Some(lib.count_in(scope)),
                            view == SavedView::Pad(scope),
                        );
                        if r.clicked() {
                            actions.push(Action::SetView(SavedView::Pad(scope)));
                        }
                        drop_target(&r, Some(cat.id), &mut actions);
                        r.context_menu(|ui| {
                            if ui
                                .button(format!("{} Renomear", icons::PENCIL_SIMPLE))
                                .clicked()
                            {
                                actions.push(Action::RenameCategory(cat.id));
                                ui.close();
                            }
                            if ui
                                .add_enabled(
                                    i > 0,
                                    egui::Button::new(format!(
                                        "{} Mover para cima",
                                        icons::ARROW_UP
                                    )),
                                )
                                .clicked()
                            {
                                actions.push(Action::ShiftCategory(cat.id, -1));
                                ui.close();
                            }
                            if ui
                                .add_enabled(
                                    i + 1 < n,
                                    egui::Button::new(format!(
                                        "{} Mover para baixo",
                                        icons::ARROW_DOWN
                                    )),
                                )
                                .clicked()
                            {
                                actions.push(Action::ShiftCategory(cat.id, 1));
                                ui.close();
                            }
                            ui.separator();
                            if ui
                                .button(
                                    RichText::new(format!("{} Excluir", icons::TRASH))
                                        .color(theme::DANGER),
                                )
                                .clicked()
                            {
                                actions.push(Action::AskDeleteCategory(cat.id));
                                ui.close();
                            }
                        });
                    }
                    let uncategorized = lib.count_in(Scope::Uncategorized);
                    if uncategorized > 0 || n == 0 {
                        let r = nav_item(
                            ui,
                            icons::CIRCLE_DASHED,
                            "Sem categoria",
                            Some(uncategorized),
                            view == SavedView::Pad(Scope::Uncategorized),
                        );
                        if r.clicked() {
                            actions.push(Action::SetView(SavedView::Pad(Scope::Uncategorized)));
                        }
                        drop_target(&r, None, &mut actions);
                    }
                    if n == 0 {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("Crie categorias com + e arraste sons para elas.")
                                .small()
                                .color(theme::TEXT_DIM),
                        );
                    }
                });

            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                if nav_item(
                    ui,
                    icons::GEAR,
                    "Configurações",
                    None,
                    view == SavedView::Settings,
                )
                .clicked()
                {
                    actions.push(Action::SetView(SavedView::Settings));
                }
            });
        });
    for a in actions {
        app.push(a);
    }
}

fn brand(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 8, theme::ACCENT);
        let c = rect.center();
        ui.painter().add(egui::Shape::convex_polygon(
            vec![
                c + egui::vec2(-4.0, -7.0),
                c + egui::vec2(7.0, 0.0),
                c + egui::vec2(-4.0, 7.0),
            ],
            egui::Color32::WHITE,
            egui::Stroke::NONE,
        ));
        ui.label(
            RichText::new("RustPad")
                .size(19.0)
                .strong()
                .color(theme::TEXT),
        );
    });
}

/// Lets sound buttons be dragged onto a category to move them there.
fn drop_target(
    r: &egui::Response,
    category: Option<crate::model::CategoryId>,
    actions: &mut Vec<Action>,
) {
    if r.dnd_hover_payload::<SoundId>().is_some() {
        r.ctx.layer_painter(r.layer_id).rect_stroke(
            r.rect,
            8,
            egui::Stroke::new(1.5, theme::ACCENT),
            egui::StrokeKind::Inside,
        );
    }
    if let Some(id) = r.dnd_release_payload::<SoundId>() {
        actions.push(Action::SetSoundCategory(*id, category));
    }
}
