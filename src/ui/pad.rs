//! The soundpad: header (title, search, import) and the responsive grid of
//! sound buttons.

use super::icons;
use std::time::Duration;

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui,
    Vec2,
};

use super::theme;
use crate::app::{Action, RustPadApp};
use crate::hotkeys::{HotkeyAction, keymap};
use crate::library::Scope;
use crate::model::{CategoryId, SoundId, format_duration};

/// Owned per-frame view of one button (avoids borrowing the library while
/// queuing actions).
struct ButtonModel {
    id: SoundId,
    name: String,
    color: Color32,
    duration: Option<Duration>,
    hotkey: Option<String>,
    hotkey_error: bool,
    available: bool,
    /// Playback progress `0..=1` of the most recent voice, if playing.
    progress: Option<f32>,
    voices: usize,
    category: Option<CategoryId>,
}

pub fn show(app: &mut RustPadApp, ui: &mut Ui, scope: Scope) {
    let title = match scope {
        Scope::All => "Todos os sons".to_owned(),
        Scope::Uncategorized => "Sem categoria".to_owned(),
        Scope::Category(id) => app
            .library()
            .category(id)
            .map(|c| c.name.clone())
            .unwrap_or_default(),
    };
    let count = app.library().count_in(scope);
    header(app, ui, &title, count);
    ui.add_space(10.0);

    let lib = app.library();
    let models: Vec<ButtonModel> = lib
        .view(scope, &app.ui.search)
        .into_iter()
        .map(|s| {
            let voices: Vec<_> = app
                .playing
                .iter()
                .filter(|v| v.sound == s.id && !v.stopping)
                .collect();
            let duration = s.meta.as_ref().and_then(|m| m.duration());
            let progress = voices.last().map(|v| match duration {
                Some(d) if !d.is_zero() => {
                    (v.position.as_secs_f32() / d.as_secs_f32()).clamp(0.0, 1.0)
                }
                _ => 0.0,
            });
            ButtonModel {
                id: s.id,
                name: s.name.clone(),
                color: theme::rgb(s.color),
                duration,
                hotkey: s.hotkey.clone(),
                hotkey_error: app.hotkeys.error_for(HotkeyAction::Play(s.id)).is_some(),
                available: app.is_available(s.id),
                progress,
                voices: voices.len(),
                category: s.category,
            }
        })
        .collect();
    let categories: Vec<(CategoryId, String)> = lib
        .categories
        .iter()
        .map(|c| (c.id, c.name.clone()))
        .collect();
    let total_in_scope = lib.count_in(scope);
    let prefs = app.state.settings.ui.clone();

    if models.is_empty() {
        empty_state(app, ui, total_in_scope > 0);
        return;
    }

    let mut actions = Vec::new();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let spacing = 12.0;
        let w = prefs.button_size.clamp(100.0, 260.0);
        let h = (w * 0.62).max(72.0);
        let avail = ui.available_width();
        let cols = ((avail + spacing) / (w + spacing)).floor().max(1.0) as usize;
        // Stretch buttons to use the full width (responsive layout).
        let w = ((avail - spacing * (cols as f32 - 1.0)) / cols as f32).max(w.min(avail));

        for row in models.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = spacing;
                for m in row {
                    sound_button(ui, m, Vec2::new(w, h), &prefs, &categories, &mut actions);
                }
            });
            ui.add_space(spacing - ui.spacing().item_spacing.y);
        }
        ui.add_space(8.0);
        ui.label(
            RichText::new("Dica: clique com o botão direito para editar · arraste para reordenar ou para uma categoria")
                .small()
                .color(theme::TEXT_DIM),
        );
    });
    for a in actions {
        app.push(a);
    }
}

fn header(app: &mut RustPadApp, ui: &mut Ui, title: &str, count: usize) {
    ui.horizontal(|ui| {
        ui.heading(RichText::new(title).strong().color(theme::TEXT));
        ui.label(
            RichText::new(format!(
                "{count} {}",
                if count == 1 { "som" } else { "sons" }
            ))
            .color(theme::TEXT_DIM),
        );
        if let Some(n) = app.ui.importing {
            ui.add(egui::Spinner::new());
            ui.label(
                RichText::new(if n > 0 {
                    format!("Importando {n}…")
                } else {
                    "Importando…".into()
                })
                .color(theme::TEXT_DIM),
            );
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(theme::primary_button(format!(
                    "{}  Adicionar sons",
                    icons::PLUS
                )))
                .on_hover_text("Escolher arquivos de áudio (ou arraste-os para a janela)")
                .clicked()
            {
                app.push(Action::PickImport { folder: false });
            }
            if ui
                .button(format!("{}  Pasta", icons::FOLDER_PLUS))
                .on_hover_text("Importar todos os áudios de uma pasta")
                .clicked()
            {
                app.push(Action::PickImport { folder: true });
            }
            search_box(ui, &mut app.ui.search);
        });
    });
}

pub fn search_box(ui: &mut Ui, search: &mut String) {
    let r = ui.add(
        egui::TextEdit::singleline(search)
            .hint_text(format!("{}  Pesquisar…", icons::MAGNIFYING_GLASS))
            .desired_width(220.0)
            .margin(egui::Margin::symmetric(10, 6)),
    );
    if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) {
        r.request_focus();
    }
    if r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        search.clear();
    }
}

fn empty_state(app: &mut RustPadApp, ui: &mut Ui, filtered: bool) {
    ui.add_space(ui.available_height() * 0.22);
    ui.vertical_centered(|ui| {
        if filtered {
            ui.label(
                RichText::new(icons::MAGNIFYING_GLASS)
                    .size(40.0)
                    .color(theme::TEXT_DIM),
            );
            ui.label(
                RichText::new("Nenhum som corresponde à pesquisa")
                    .size(18.0)
                    .color(theme::TEXT),
            );
            if ui.button("Limpar pesquisa").clicked() {
                app.ui.search.clear();
            }
        } else {
            ui.label(
                RichText::new(icons::MUSIC_NOTES)
                    .size(44.0)
                    .color(theme::TEXT_DIM),
            );
            ui.label(
                RichText::new("Nenhum som aqui ainda")
                    .size(18.0)
                    .color(theme::TEXT),
            );
            ui.label(
                RichText::new(
                    "Arraste arquivos de áudio para esta janela ou clique em Adicionar sons.",
                )
                .color(theme::TEXT_DIM),
            );
            ui.add_space(10.0);
            if ui
                .add(theme::primary_button(format!(
                    "{}  Adicionar sons",
                    icons::PLUS
                )))
                .clicked()
            {
                app.push(Action::PickImport { folder: false });
            }
        }
    });
}

fn sound_button(
    ui: &mut Ui,
    m: &ButtonModel,
    size: Vec2,
    prefs: &crate::config::UiPrefs,
    categories: &[(CategoryId, String)],
    actions: &mut Vec<Action>,
) {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let id = response.id;

    if response.clicked() {
        actions.push(Action::Trigger(m.id));
    }
    response.dnd_set_drag_payload(m.id);
    let drop_hover = response
        .dnd_hover_payload::<SoundId>()
        .is_some_and(|p| *p != m.id);
    if let Some(dragged) = response.dnd_release_payload::<SoundId>()
        && *dragged != m.id
    {
        actions.push(Action::MoveSound {
            dragged: *dragged,
            target: m.id,
        });
    }

    if ui.is_rect_visible(rect) {
        let ctx = ui.ctx();
        let hover = ctx.animate_bool(id.with("hover"), response.hovered());
        let playing = m.progress.is_some();
        let play_anim = ctx.animate_bool(id.with("play"), playing);
        let pressed = response.is_pointer_button_down_on();
        let rect = if pressed { rect.shrink(2.0) } else { rect };

        let mut base = m.color;
        if !m.available {
            base = theme::shade(base.lerp_to_gamma(Color32::from_gray(70), 0.75), -0.35);
        }
        let fill = theme::shade(base, -0.18 + 0.12 * hover + 0.06 * play_anim);
        let fg = theme::text_on(fill);
        let p = ui.painter_at(rect.expand(4.0));
        let radius = CornerRadius::same(theme::RADIUS + 2);

        p.rect_filled(rect, radius, fill);

        if play_anim > 0.0 {
            // Pulsing outline while playing.
            let t = ctx.input(|i| i.time) as f32;
            let pulse = 0.6 + 0.4 * (t * 5.0).sin().abs();
            p.rect_stroke(
                rect.expand(1.5),
                radius,
                Stroke::new(
                    2.5 * play_anim,
                    Color32::WHITE.gamma_multiply(pulse * play_anim),
                ),
                egui::StrokeKind::Outside,
            );
        }
        if drop_hover {
            p.rect_stroke(
                rect.expand(3.0),
                radius,
                Stroke::new(2.0, theme::ACCENT),
                egui::StrokeKind::Outside,
            );
        }

        let pad = 12.0;
        // Name (wraps up to the available height).
        let name_galley = p.layout(
            m.name.clone(),
            FontId::proportional(15.5),
            fg,
            rect.width() - pad * 2.0 - 18.0,
        );
        let name_rect = Rect::from_min_size(rect.min + Vec2::splat(pad), name_galley.size());
        p.with_clip_rect(
            rect.shrink2(Vec2::new(pad, pad * 0.5))
                .intersect(Rect::everything_above(rect.max.y - 30.0)),
        )
        .galley(name_rect.min, name_galley, fg);

        // Status icon (top-right).
        let icon_pos = Pos2::new(rect.max.x - pad, rect.min.y + pad + 2.0);
        if !m.available {
            p.text(
                icon_pos,
                Align2::RIGHT_TOP,
                icons::WARNING,
                FontId::proportional(15.0),
                theme::WARNING,
            );
        } else if playing {
            let label = if m.voices > 1 {
                format!("{}{}", icons::SPEAKER_HIGH, m.voices)
            } else {
                icons::SPEAKER_HIGH.to_owned()
            };
            p.text(
                icon_pos,
                Align2::RIGHT_TOP,
                label,
                FontId::proportional(14.0),
                fg,
            );
        }

        // Footer: duration (left) and hotkey badge (right).
        let footer_y = rect.max.y - pad - 2.0;
        let small = FontId::proportional(11.5);
        if !m.available {
            p.text(
                Pos2::new(rect.min.x + pad, footer_y),
                Align2::LEFT_BOTTOM,
                "Arquivo indisponível",
                small.clone(),
                fg.gamma_multiply(0.85),
            );
        } else if prefs.show_duration
            && let Some(d) = m.duration
        {
            p.text(
                Pos2::new(rect.min.x + pad, footer_y),
                Align2::LEFT_BOTTOM,
                format_duration(d),
                small.clone(),
                fg.gamma_multiply(0.8),
            );
        }
        if prefs.show_hotkey
            && let Some(hk) = &m.hotkey
        {
            let text = keymap::display(hk);
            let galley = p.layout_no_wrap(text, small.clone(), Color32::WHITE);
            let badge = Rect::from_min_size(
                Pos2::new(
                    rect.max.x - pad - galley.size().x - 12.0,
                    footer_y - galley.size().y - 4.0,
                ),
                galley.size() + Vec2::new(12.0, 6.0),
            );
            let badge_fill = if m.hotkey_error {
                theme::DANGER
            } else {
                Color32::from_black_alpha(90)
            };
            p.rect_filled(badge, CornerRadius::same(6), badge_fill);
            p.galley(badge.min + Vec2::new(6.0, 3.0), galley, Color32::WHITE);
        }

        // Progress bar along the bottom edge.
        if let Some(progress) = m.progress {
            let bar_h = 4.0;
            let track = Rect::from_min_max(
                Pos2::new(rect.min.x + 8.0, rect.max.y - bar_h - 4.0),
                Pos2::new(rect.max.x - 8.0, rect.max.y - 4.0),
            );
            p.rect_filled(track, CornerRadius::same(2), Color32::from_black_alpha(60));
            let mut bar = track;
            bar.set_width(track.width() * progress);
            p.rect_filled(bar, CornerRadius::same(2), fg.gamma_multiply(0.9));
        }
    }

    let response = response.on_hover_ui(|ui| {
        ui.label(RichText::new(&m.name).strong());
        if !m.available {
            ui.colored_label(
                theme::WARNING,
                "Arquivo não encontrado — clique com o botão direito para localizar.",
            );
        } else {
            ui.label("Clique para tocar / parar");
        }
        if m.hotkey_error {
            ui.colored_label(
                theme::DANGER,
                "O atalho não pôde ser registrado no sistema.",
            );
        }
    });

    response.context_menu(|ui| {
        ui.set_min_width(200.0);
        if m.progress.is_some() {
            if ui.button(format!("{} Parar", icons::STOP)).clicked() {
                actions.push(Action::StopSound(m.id));
                ui.close();
            }
        } else if ui.button(format!("{} Tocar", icons::PLAY)).clicked() {
            actions.push(Action::Trigger(m.id));
            ui.close();
        }
        if ui
            .button(format!("{} Editar…", icons::PENCIL_SIMPLE))
            .clicked()
        {
            actions.push(Action::EditSound(m.id));
            ui.close();
        }
        if !m.available
            && ui
                .button(
                    RichText::new(format!("{} Localizar arquivo…", icons::FOLDER_OPEN))
                        .color(theme::WARNING),
                )
                .clicked()
        {
            actions.push(Action::PickRelocate(m.id));
            ui.close();
        }
        ui.menu_button(format!("{} Categoria", icons::TAG), |ui| {
            if ui.radio(m.category.is_none(), "Sem categoria").clicked() {
                actions.push(Action::SetSoundCategory(m.id, None));
                ui.close();
            }
            for (cid, name) in categories {
                if ui.radio(m.category == Some(*cid), name).clicked() {
                    actions.push(Action::SetSoundCategory(m.id, Some(*cid)));
                    ui.close();
                }
            }
        });
        ui.separator();
        if ui
            .button(
                RichText::new(format!("{} Remover da biblioteca", icons::TRASH))
                    .color(theme::DANGER),
            )
            .clicked()
        {
            actions.push(Action::AskRemoveSound(m.id));
            ui.close();
        }
    });
}
