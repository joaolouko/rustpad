//! Library table: every imported sound with its technical details,
//! availability and management actions.

use super::icons;
use egui::{Align, Layout, RichText, Ui};

use super::{pad::search_box, theme};
use crate::app::{Action, RustPadApp};
use crate::hotkeys::keymap;
use crate::library::Scope;
use crate::model::format_duration;

pub fn show(app: &mut RustPadApp, ui: &mut Ui) {
    let missing = app
        .library()
        .sounds
        .iter()
        .filter(|s| !app.is_available(s.id))
        .count();

    ui.horizontal(|ui| {
        ui.heading(RichText::new("Biblioteca").strong());
        ui.label(
            RichText::new(format!("{} sons", app.library().sounds.len())).color(theme::TEXT_DIM),
        );
        if missing > 0 {
            ui.label(
                RichText::new(format!("{} {missing} indisponível(is)", icons::WARNING))
                    .color(theme::WARNING),
            );
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(theme::primary_button(format!(
                    "{}  Adicionar sons",
                    icons::PLUS
                )))
                .clicked()
            {
                app.push(Action::PickImport { folder: false });
            }
            if ui
                .button(format!("{}  Pasta", icons::FOLDER_PLUS))
                .clicked()
            {
                app.push(Action::PickImport { folder: true });
            }
            if ui
                .button(format!("{} Verificar arquivos", icons::ARROWS_CLOCKWISE))
                .on_hover_text("Verifica se os arquivos ainda existem")
                .clicked()
            {
                app.push(Action::ValidateFiles);
            }
            search_box(ui, &mut app.ui.search);
        });
    });
    ui.label(
        RichText::new("Os arquivos continuam onde estão no seu computador; o RustPad guarda apenas o caminho.")
            .small()
            .color(theme::TEXT_DIM),
    );
    ui.add_space(8.0);

    let lib = app.library();
    let rows = lib.view(Scope::All, &app.ui.search);
    if rows.is_empty() {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Nada para mostrar.").color(theme::TEXT_DIM));
        });
        return;
    }

    let mut actions = Vec::new();
    theme::card().show(ui, |ui| {
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("library_grid")
                    .striped(true)
                    .num_columns(8)
                    .spacing([16.0, 10.0])
                    .min_col_width(20.0)
                    .show(ui, |ui| {
                        for h in [
                            "",
                            "Nome",
                            "Categoria",
                            "Formato",
                            "Duração",
                            "Atalho",
                            "Arquivo",
                            "",
                        ] {
                            ui.label(RichText::new(h).small().strong().color(theme::TEXT_DIM));
                        }
                        ui.end_row();

                        for s in rows {
                            let available = app.is_available(s.id);
                            let playing =
                                app.playing.iter().any(|v| v.sound == s.id && !v.stopping);

                            // Play / stop
                            let icon = if playing { icons::STOP } else { icons::PLAY };
                            if ui
                                .add_enabled(
                                    available,
                                    egui::Button::new(icon).min_size(egui::vec2(30.0, 26.0)),
                                )
                                .clicked()
                            {
                                actions.push(if playing {
                                    Action::StopSound(s.id)
                                } else {
                                    Action::Trigger(s.id)
                                });
                            }

                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(
                                    egui::vec2(10.0, 10.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter()
                                    .circle_filled(r.center(), 5.0, theme::rgb(s.color));
                                ui.label(RichText::new(&s.name).color(theme::TEXT));
                            });

                            let current = s
                                .category
                                .and_then(|c| lib.category(c))
                                .map(|c| c.name.clone())
                                .unwrap_or_else(|| "—".into());
                            egui::ComboBox::from_id_salt(("cat", s.id))
                                .selected_text(current)
                                .width(130.0)
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(s.category.is_none(), "Sem categoria")
                                        .clicked()
                                    {
                                        actions.push(Action::SetSoundCategory(s.id, None));
                                    }
                                    for c in &lib.categories {
                                        if ui
                                            .selectable_label(s.category == Some(c.id), &c.name)
                                            .clicked()
                                        {
                                            actions
                                                .push(Action::SetSoundCategory(s.id, Some(c.id)));
                                        }
                                    }
                                });

                            let meta = s.meta.as_ref();
                            ui.label(meta.map(|m| m.format.clone()).unwrap_or_else(|| "—".into()));
                            ui.label(
                                meta.and_then(|m| m.duration())
                                    .map(format_duration)
                                    .unwrap_or_else(|| "—".into()),
                            );
                            ui.label(
                                s.hotkey
                                    .as_deref()
                                    .map(keymap::display)
                                    .unwrap_or_else(|| "—".into()),
                            );

                            if available {
                                ui.label(
                                    RichText::new(s.path.display().to_string())
                                        .small()
                                        .color(theme::TEXT_DIM),
                                )
                                .on_hover_text(s.path.display().to_string());
                            } else {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("{} não encontrado", icons::WARNING))
                                            .color(theme::WARNING),
                                    )
                                    .on_hover_text(s.path.display().to_string());
                                    if ui.small_button("Localizar…").clicked() {
                                        actions.push(Action::PickRelocate(s.id));
                                    }
                                });
                            }

                            ui.horizontal(|ui| {
                                if ui
                                    .small_button(icons::PENCIL_SIMPLE)
                                    .on_hover_text("Editar / renomear")
                                    .clicked()
                                {
                                    actions.push(Action::EditSound(s.id));
                                }
                                if ui
                                    .small_button(RichText::new(icons::TRASH).color(theme::DANGER))
                                    .on_hover_text("Remover da biblioteca")
                                    .clicked()
                                {
                                    actions.push(Action::AskRemoveSound(s.id));
                                }
                            });
                            ui.end_row();
                        }
                    });
            });
    });
    for a in actions {
        app.push(a);
    }
}
