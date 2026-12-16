//! "Edit sound" dialog: name, color, volume, hotkey, category, behavior.

use super::icons;
use egui::{Color32, CornerRadius, RichText, Sense, Ui};

use super::{theme, widgets};
use crate::app::{Action, RustPadApp};
use crate::hotkeys::HotkeyAction;
use crate::model::{RetriggerMode, Rgb, Sound, format_duration};

pub struct SoundEditor {
    pub draft: Sound,
    capturing: bool,
    name_error: Option<String>,
    hotkey_error: Option<String>,
}

pub enum EditorOutcome {
    Open,
    Close,
}

impl SoundEditor {
    pub fn new(sound: Sound) -> Self {
        Self {
            draft: sound,
            capturing: false,
            name_error: None,
            hotkey_error: None,
        }
    }

    pub fn is_capturing(&self) -> bool {
        self.capturing
    }

    pub fn show(&mut self, app: &mut RustPadApp, ui: &mut Ui) -> EditorOutcome {
        let mut outcome = EditorOutcome::Open;
        ui.set_width(460.0);
        ui.label(RichText::new("Editar som").size(19.0).strong());
        ui.add_space(10.0);

        egui::Grid::new("editor_grid")
            .num_columns(2)
            .spacing([18.0, 12.0])
            .show(ui, |ui| {
                ui.label("Nome");
                ui.vertical(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.draft.name).desired_width(300.0));
                    if let Some(e) = &self.name_error {
                        ui.colored_label(theme::DANGER, e);
                    }
                });
                ui.end_row();

                ui.label("Cor");
                color_picker(ui, &mut self.draft.color);
                ui.end_row();

                ui.label("Volume");
                ui.add(
                    egui::Slider::new(&mut self.draft.volume, 0.0..=1.5)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                );
                ui.end_row();

                ui.label("Atalho global");
                ui.vertical(|ui| {
                    match widgets::hotkey_recorder(
                        ui,
                        self.draft.hotkey.as_deref(),
                        &mut self.capturing,
                    ) {
                        widgets::CaptureEvent::Captured(s) => {
                            match app.check_hotkey(&s, HotkeyAction::Play(self.draft.id)) {
                                Ok(c) => {
                                    self.draft.hotkey = Some(c);
                                    self.hotkey_error = None;
                                }
                                Err(e) => self.hotkey_error = Some(e),
                            }
                        }
                        widgets::CaptureEvent::Cleared => {
                            self.draft.hotkey = None;
                            self.hotkey_error = None;
                        }
                        widgets::CaptureEvent::None => {}
                    }
                    if let Some(e) = &self.hotkey_error {
                        ui.colored_label(theme::DANGER, e);
                    } else if self.draft.hotkey.is_some() {
                        ui.label(
                            RichText::new("Backspace durante a gravação remove o atalho.")
                                .small()
                                .color(theme::TEXT_DIM),
                        );
                    }
                });
                ui.end_row();

                ui.label("Categoria");
                let lib = app.library();
                let current = self
                    .draft
                    .category
                    .and_then(|c| lib.category(c))
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| "Sem categoria".into());
                egui::ComboBox::from_id_salt("editor_cat")
                    .selected_text(current)
                    .width(200.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.draft.category, None, "Sem categoria");
                        for c in &lib.categories {
                            ui.selectable_value(&mut self.draft.category, Some(c.id), &c.name);
                        }
                    });
                ui.end_row();

                ui.label("Ao tocar de novo");
                egui::ComboBox::from_id_salt("editor_retrigger")
                    .selected_text(self.draft.retrigger.label())
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        for m in RetriggerMode::ALL {
                            ui.selectable_value(&mut self.draft.retrigger, m, m.label());
                        }
                    });
                ui.end_row();

                ui.label("");
                ui.checkbox(
                    &mut self.draft.protected,
                    "Não interromper quando outro som começar",
                )
                .on_hover_text(
                    "Só tem efeito com a reprodução simultânea desligada nas configurações.",
                );
                ui.end_row();

                ui.label("Arquivo");
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(self.draft.path.display().to_string())
                            .small()
                            .color(theme::TEXT_DIM),
                    );
                    if let Some(m) = &self.draft.meta {
                        let mut info = m.format.clone();
                        if let Some(d) = m.duration() {
                            info += &format!(" · {}", format_duration(d));
                        }
                        if let Some(sr) = m.sample_rate {
                            info += &format!(" · {sr} Hz");
                        }
                        if let Some(ch) = m.channels {
                            info += if ch == 1 { " · mono" } else { " · estéreo" };
                        }
                        ui.label(RichText::new(info).small().color(theme::TEXT_DIM));
                    }
                    if ui
                        .small_button(format!(
                            "{} Trocar / localizar arquivo…",
                            icons::FOLDER_OPEN
                        ))
                        .clicked()
                    {
                        app.push(Action::PickRelocate(self.draft.id));
                    }
                });
                ui.end_row();
            });

        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if ui.button(format!("{} Testar", icons::PLAY)).clicked() {
                // Play with the *draft* volume so the user hears the change.
                app.engine.trigger((&self.draft).into());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(theme::primary_button("Salvar")).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Enter) && !self.capturing)
                {
                    let name = self.draft.name.trim().to_owned();
                    if name.is_empty() {
                        self.name_error = Some("O nome não pode ficar vazio".into());
                    } else {
                        self.draft.name = name;
                        // The path may have been relocated meanwhile; keep the latest.
                        if let Some(current) = app.library().sound(self.draft.id) {
                            self.draft.path = current.path.clone();
                            self.draft.meta = current.meta.clone();
                        }
                        app.push(Action::SaveSound(Box::new(self.draft.clone())));
                        outcome = EditorOutcome::Close;
                    }
                }
                if ui.button("Cancelar").clicked() {
                    outcome = EditorOutcome::Close;
                }
            });
        });
        outcome
    }
}

fn color_picker(ui: &mut Ui, color: &mut Rgb) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        for c in Rgb::PALETTE {
            let (rect, r) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), Sense::click());
            let selected = *color == c;
            ui.painter()
                .rect_filled(rect, CornerRadius::same(6), theme::rgb(c));
            if selected || r.hovered() {
                ui.painter().rect_stroke(
                    rect.expand(2.0),
                    CornerRadius::same(7),
                    egui::Stroke::new(
                        2.0,
                        if selected {
                            Color32::WHITE
                        } else {
                            theme::TEXT_DIM
                        },
                    ),
                    egui::StrokeKind::Outside,
                );
            }
            if r.clicked() {
                *color = c;
            }
        }
        let mut rgb = color.0;
        if ui
            .color_edit_button_srgb(&mut rgb)
            .on_hover_text("Cor personalizada")
            .changed()
        {
            *color = Rgb(rgb);
        }
    });
}
