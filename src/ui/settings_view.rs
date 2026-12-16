//! Settings screen: audio, hotkeys, interface and data location.

use super::icons;
use egui::{RichText, Ui};

use super::{theme, widgets};
use crate::app::{Action, RustPadApp};
use crate::hotkeys::{HotkeyAction, keymap};

pub fn show(app: &mut RustPadApp, ui: &mut Ui) {
    ui.heading(RichText::new("Configurações").strong());
    ui.add_space(10.0);
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_max_width(760.0);
            audio_section(app, ui);
            ui.add_space(12.0);
            hotkey_section(app, ui);
            ui.add_space(12.0);
            interface_section(app, ui);
            ui.add_space(12.0);
            data_section(app, ui);
            ui.add_space(12.0);
            about(ui);
        });
}

fn section_title(ui: &mut Ui, icon: &str, title: &str) {
    ui.label(
        RichText::new(format!("{icon}  {title}"))
            .size(16.0)
            .strong()
            .color(theme::TEXT),
    );
    ui.add_space(6.0);
}

fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).small().color(theme::TEXT_DIM));
}

fn audio_section(app: &mut RustPadApp, ui: &mut Ui) {
    let mut changed = false;
    let mut reopen = false;
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_title(ui, icons::SPEAKER_HIGH, "Áudio");
        let status = app.engine.status();
        let devices = app.engine.devices();

        egui::Grid::new("audio_grid").num_columns(2).spacing([24.0, 12.0]).show(ui, |ui| {
            ui.label("Dispositivo de saída");
            ui.horizontal(|ui| {
                let s = &app.state.settings;
                let selected = match &s.output_device {
                    None => "Padrão do sistema".to_owned(),
                    Some(id) => devices
                        .iter()
                        .find(|d| &d.id == id)
                        .map(|d| d.name.clone())
                        .unwrap_or_else(|| "Dispositivo indisponível".into()),
                };
                let mut choice: Option<Option<String>> = None;
                egui::ComboBox::from_id_salt("settings_device")
                    .selected_text(selected)
                    .width(300.0)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(s.output_device.is_none(), "Padrão do sistema").clicked() {
                            choice = Some(None);
                        }
                        for d in &devices {
                            let label = if d.is_default { format!("{} (padrão)", d.name) } else { d.name.clone() };
                            if ui.selectable_label(s.output_device.as_ref() == Some(&d.id), label).clicked() {
                                choice = Some(Some(d.id.clone()));
                            }
                        }
                    });
                if let Some(c) = choice {
                    app.push(Action::SetOutputDevice(c));
                }
                if ui.button(icons::ARROWS_CLOCKWISE).on_hover_text("Atualizar lista de dispositivos").clicked() {
                    app.push(Action::RefreshDevices);
                }
            });
            ui.end_row();

            ui.label("");
            ui.vertical(|ui| {
                match &status.device_name {
                    Some(name) => hint(ui, &format!("Em uso: {name} · {} Hz", status.sample_rate)),
                    None => {
                        ui.label(RichText::new("Nenhuma saída aberta").color(theme::DANGER));
                    }
                }
                if let Some(e) = &status.error {
                    ui.label(RichText::new(format!("{} {e}", icons::WARNING)).small().color(theme::WARNING));
                }
            });
            ui.end_row();

            let s = &mut app.state.settings;
            ui.label("Volume geral");
            changed |= ui
                .add(egui::Slider::new(&mut s.master_volume, 0.0..=1.5).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)))
                .changed();
            ui.end_row();

            ui.label("Reprodução simultânea");
            ui.vertical(|ui| {
                changed |= ui.checkbox(&mut s.allow_simultaneous, "Permitir vários sons ao mesmo tempo").changed();
                hint(
                    ui,
                    "Desligado: tocar um som interrompe os outros, exceto os marcados como \"não interromper\".",
                );
            });
            ui.end_row();

            ui.label("Fade-in");
            changed |= ui
                .add(egui::Slider::new(&mut s.fade_in_ms, 0..=2000).suffix(" ms").logarithmic(false))
                .changed();
            ui.end_row();

            ui.label("Fade-out ao parar");
            changed |= ui.add(egui::Slider::new(&mut s.fade_out_ms, 0..=2000).suffix(" ms")).changed();
            ui.end_row();

            ui.label("Latência");
            ui.vertical(|ui| {
                if ui.checkbox(&mut s.low_latency, "Baixa latência (buffer ~20 ms)").changed() {
                    reopen = true;
                }
                hint(ui, "Se ouvir estalos ou falhas, desative para usar um buffer maior (~50 ms).");
            });
            ui.end_row();
        });
    });
    if reopen {
        app.push(Action::SetOutputDevice(
            app.state.settings.output_device.clone(),
        ));
    }
    if changed {
        app.push(Action::SettingsChanged);
    }
}

fn hotkey_section(app: &mut RustPadApp, ui: &mut Ui) {
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_title(ui, icons::KEYBOARD, "Atalhos globais");
        if let Some(e) = app.hotkeys.init_error() {
            ui.colored_label(theme::DANGER, e);
        }
        if ui
            .checkbox(
                &mut app.state.settings.hotkeys_enabled,
                "Ativar atalhos globais (funcionam com o RustPad minimizado)",
            )
            .changed()
        {
            app.push(Action::SettingsChanged);
        }
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            ui.label("Parar todos os sons:");
            let current = app.state.settings.stop_all_hotkey.clone();
            let (ev, capturing) = widgets::hotkey_recorder_with_id(
                ui,
                egui::Id::unique("stop_all_hk"),
                current.as_deref(),
            );
            app.ui.capturing_hotkey |= capturing;
            let err_id = egui::Id::unique("stop_all_hk_err");
            match ev {
                widgets::CaptureEvent::Captured(s) => {
                    match app.check_hotkey(&s, HotkeyAction::StopAll) {
                        Ok(c) => {
                            app.state.settings.stop_all_hotkey = Some(c);
                            ui.data_mut(|d| d.remove::<String>(err_id));
                            app.push(Action::SettingsChanged);
                        }
                        Err(e) => ui.data_mut(|d| {
                            d.insert_temp(err_id, e);
                        }),
                    }
                }
                widgets::CaptureEvent::Cleared => {
                    app.state.settings.stop_all_hotkey = None;
                    app.push(Action::SettingsChanged);
                }
                widgets::CaptureEvent::None => {}
            }
            if let Some(e) = ui.data(|d| d.get_temp::<String>(err_id)) {
                ui.colored_label(theme::DANGER, e);
            } else if let Some(e) = app.hotkeys.error_for(HotkeyAction::StopAll) {
                ui.colored_label(theme::DANGER, e);
            }
        });

        let assigned: Vec<_> = app
            .library()
            .sounds
            .iter()
            .filter_map(|s| Some((s.id, s.name.clone(), s.hotkey.clone()?)))
            .collect();
        ui.add_space(8.0);
        if assigned.is_empty() {
            hint(
                ui,
                "Nenhum som tem atalho. Defina atalhos em Editar (botão direito sobre um som).",
            );
        } else {
            egui::Grid::new("hk_list")
                .num_columns(3)
                .spacing([24.0, 6.0])
                .show(ui, |ui| {
                    for (id, name, hk) in assigned {
                        ui.label(
                            RichText::new(keymap::display(&hk))
                                .monospace()
                                .color(theme::ACCENT),
                        );
                        ui.label(name);
                        match app.hotkeys.error_for(HotkeyAction::Play(id)) {
                            Some(e) => {
                                ui.colored_label(theme::DANGER, format!("{} {e}", icons::WARNING))
                            }
                            None if app.state.settings.hotkeys_enabled => {
                                ui.colored_label(theme::SUCCESS, format!("{} ativo", icons::CHECK))
                            }
                            None => ui.colored_label(theme::TEXT_DIM, "desativado"),
                        };
                        ui.end_row();
                    }
                });
        }
        ui.add_space(6.0);
        hint(
            ui,
            "No Windows, um atalho global fica reservado para o RustPad enquanto ele está aberto: \
             outros programas deixam de recebê-lo. Teclas comuns exigem Ctrl/Alt/Shift; F1–F24 e o \
             teclado numérico podem ser usados sozinhos.",
        );
    });
}

fn interface_section(app: &mut RustPadApp, ui: &mut Ui) {
    let mut changed = false;
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_title(ui, icons::PALETTE, "Interface");
        let p = &mut app.state.settings.ui;
        egui::Grid::new("ui_grid")
            .num_columns(2)
            .spacing([24.0, 10.0])
            .show(ui, |ui| {
                ui.label("Tamanho dos botões");
                changed |= ui
                    .add(egui::Slider::new(&mut p.button_size, 100.0..=260.0).suffix(" px"))
                    .changed();
                ui.end_row();
                ui.label("Exibir nos botões");
                ui.horizontal(|ui| {
                    changed |= ui.checkbox(&mut p.show_duration, "Duração").changed();
                    changed |= ui.checkbox(&mut p.show_hotkey, "Atalho").changed();
                });
                ui.end_row();
            });
    });
    if changed {
        app.push(Action::SettingsChanged);
    }
}

fn data_section(app: &mut RustPadApp, ui: &mut Ui) {
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_title(ui, icons::FLOPPY_DISK, "Dados");
        hint(
            ui,
            "Biblioteca e configurações são salvas automaticamente neste arquivo:",
        );
        ui.horizontal(|ui| {
            ui.label(RichText::new(app.store_path.display().to_string()).monospace());
            if ui
                .small_button(icons::COPY)
                .on_hover_text("Copiar caminho")
                .clicked()
            {
                ui.ctx().copy_text(app.store_path.display().to_string());
            }
            if let Some(dir) = app.store_path.parent()
                && ui.small_button("Abrir pasta").clicked()
            {
                open_folder(dir);
            }
        });
    });
}

fn about(ui: &mut Ui) {
    ui.vertical_centered(|ui| {
        ui.label(
            RichText::new(format!(
                "RustPad {} · software livre (MIT)",
                env!("CARGO_PKG_VERSION")
            ))
            .small()
            .color(theme::TEXT_DIM),
        );
    });
}

fn open_folder(dir: &std::path::Path) {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    if let Err(e) = std::process::Command::new(program).arg(dir).spawn() {
        log::warn!("cannot open folder: {e}");
    }
}
