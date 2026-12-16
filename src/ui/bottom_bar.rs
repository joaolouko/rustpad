//! Bottom bar: stop all, master volume, output device and what is playing.

use super::icons;
use egui::{Align, Layout, RichText};

use super::theme;
use crate::app::{Action, RustPadApp};
use crate::hotkeys::keymap;

pub fn show(app: &mut RustPadApp, ui: &mut egui::Ui) {
    let mut actions = Vec::new();
    egui::Panel::bottom("bottom_bar")
        .exact_size(58.0)
        .show_separator_line(false)
        .frame(
            egui::Frame::new()
                .fill(theme::PANEL)
                .stroke(egui::Stroke::new(1.0, theme::BORDER))
                .inner_margin(egui::Margin::symmetric(16, 10)),
        )
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let any_playing = !app.playing.is_empty();
                let stop = egui::Button::new(
                    RichText::new(format!("{}  Parar tudo", icons::STOP))
                        .color(egui::Color32::WHITE)
                        .strong(),
                )
                .fill(if any_playing {
                    theme::DANGER
                } else {
                    theme::SURFACE_HI
                })
                .min_size(egui::vec2(120.0, 34.0));
                let mut tip = "Interrompe todos os sons".to_owned();
                if let Some(h) = &app.state.settings.stop_all_hotkey {
                    tip += &format!(" ({})", keymap::display(h));
                }
                if ui.add(stop).on_hover_text(tip).clicked() {
                    actions.push(Action::StopAll);
                }

                ui.add_space(12.0);
                let mut vol = app.state.settings.master_volume;
                let icon = match vol {
                    v if v <= 0.001 => icons::SPEAKER_X,
                    v if v < 0.5 => icons::SPEAKER_LOW,
                    _ => icons::SPEAKER_HIGH,
                };
                if ui
                    .add(egui::Button::new(icon).frame(false))
                    .on_hover_text("Volume geral")
                    .clicked()
                {
                    // Quick mute / unmute.
                    vol = if vol > 0.0 { 0.0 } else { 0.8 };
                    actions.push(Action::SetMasterVolume(vol));
                }
                let r = ui.add(
                    egui::Slider::new(&mut vol, 0.0..=1.5)
                        .show_value(false)
                        .trailing_fill(true),
                );
                ui.label(
                    RichText::new(format!("{:.0}%", vol * 100.0))
                        .color(theme::TEXT_DIM)
                        .monospace(),
                );
                if r.changed() {
                    actions.push(Action::SetMasterVolume(vol));
                }

                ui.add_space(12.0);
                device_picker(app, ui, &mut actions);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    playing_indicator(app, ui, &mut actions);
                });
            });
        });
    for a in actions {
        app.push(a);
    }
}

fn device_picker(app: &RustPadApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let status = app.engine.status();
    let devices = app.engine.devices();
    let label = match (&app.state.settings.output_device, &status.device_name) {
        (None, Some(name)) => format!("{} Padrão ({name})", icons::HEADPHONES),
        (_, Some(name)) => format!("{} {name}", icons::HEADPHONES),
        (_, None) if status.error.is_none() => format!("{} Abrindo saída…", icons::HEADPHONES),
        (_, None) => format!("{} Sem saída de áudio", icons::HEADPHONES),
    };
    let combo = egui::ComboBox::from_id_salt("bottom_device")
        .selected_text(RichText::new(label).color(
            if status.device_name.is_some() || status.error.is_none() {
                theme::TEXT
            } else {
                theme::DANGER
            },
        ))
        .width(250.0)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(
                    app.state.settings.output_device.is_none(),
                    "Padrão do sistema",
                )
                .clicked()
            {
                actions.push(Action::SetOutputDevice(None));
            }
            for d in &devices {
                let selected = app.state.settings.output_device.as_ref() == Some(&d.id);
                if ui.selectable_label(selected, &d.name).clicked() {
                    actions.push(Action::SetOutputDevice(Some(d.id.clone())));
                }
            }
        });
    if combo.response.clicked() {
        // Re-enumerate when opened so newly plugged devices show up.
        actions.push(Action::RefreshDevices);
    }
    if let Some(e) = &status.error {
        ui.label(RichText::new(icons::WARNING).color(theme::WARNING))
            .on_hover_text(e);
    }
}

fn playing_indicator(app: &RustPadApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let mut ids: Vec<_> = app
        .playing
        .iter()
        .filter(|v| !v.stopping)
        .map(|v| v.sound)
        .collect();
    ids.dedup();
    if ids.is_empty() {
        ui.label(RichText::new("Nada tocando").color(theme::TEXT_DIM));
        return;
    }
    let names: Vec<String> = ids
        .iter()
        .filter_map(|id| app.library().sound(*id).map(|s| s.name.clone()))
        .collect();
    let text = format!(
        "▶ {} tocando",
        if names.len() == 1 {
            names[0].clone()
        } else {
            format!("{} sons", names.len())
        }
    );
    let r = ui.add(
        egui::Label::new(RichText::new(text).color(theme::SUCCESS)).sense(egui::Sense::click()),
    );
    r.on_hover_ui(|ui| {
        for n in &names {
            ui.label(n);
        }
        ui.label(
            RichText::new("Clique para parar tudo")
                .small()
                .color(theme::TEXT_DIM),
        );
    })
    .clicked()
    .then(|| actions.push(Action::StopAll));
}
