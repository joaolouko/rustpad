//! Reusable widgets: sidebar navigation item and hotkey recorder.

use egui::{Align2, Color32, CornerRadius, FontId, Response, Sense, Ui, Vec2};

use super::theme;
use crate::hotkeys::keymap;

/// Sidebar navigation row with icon, label and optional counter.
pub fn nav_item(
    ui: &mut Ui,
    icon: &str,
    label: &str,
    count: Option<usize>,
    selected: bool,
) -> Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click_and_drag());
    if ui.is_rect_visible(rect) {
        let hover = ui.ctx().animate_bool(response.id, response.hovered());
        let bg = if selected {
            theme::ACCENT.gamma_multiply(0.22)
        } else {
            Color32::from_white_alpha((hover * 10.0) as u8)
        };
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(8), bg);
        if selected {
            let bar = egui::Rect::from_min_size(
                rect.left_top() + egui::vec2(0.0, 8.0),
                egui::vec2(3.0, rect.height() - 16.0),
            );
            p.rect_filled(bar, CornerRadius::same(2), theme::ACCENT);
        }
        let color = if selected {
            theme::TEXT
        } else {
            theme::TEXT_DIM.lerp_to_gamma(theme::TEXT, hover)
        };
        p.text(
            rect.left_center() + egui::vec2(14.0, 0.0),
            Align2::LEFT_CENTER,
            icon,
            FontId::proportional(15.0),
            color,
        );
        let max_label = rect.width() - 74.0;
        let galley = p.layout(
            label.to_owned(),
            FontId::proportional(14.5),
            color,
            max_label.max(20.0),
        );
        let label_pos = rect.left_center() + egui::vec2(40.0, -galley.size().y / 2.0);
        p.galley(label_pos, galley, color);
        if let Some(n) = count {
            p.text(
                rect.right_center() - egui::vec2(12.0, 0.0),
                Align2::RIGHT_CENTER,
                n.to_string(),
                FontId::proportional(12.0),
                theme::TEXT_DIM,
            );
        }
    }
    response
}

/// Outcome of one frame of the hotkey recorder.
pub enum CaptureEvent {
    None,
    /// A new key combination was pressed (canonical string).
    Captured(String),
    /// The user cleared the hotkey.
    Cleared,
}

/// [`hotkey_recorder`] that keeps its "listening" flag in egui memory.
/// Returns the event and whether it is still listening.
pub fn hotkey_recorder_with_id(
    ui: &mut Ui,
    id: egui::Id,
    current: Option<&str>,
) -> (CaptureEvent, bool) {
    let mut capturing = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    let ev = hotkey_recorder(ui, current, &mut capturing);
    ui.data_mut(|d| d.insert_temp(id, capturing));
    (ev, capturing)
}

/// Button that records the next key combination when active.
///
/// `capturing` must be persisted by the caller across frames. While it is
/// `true`, key presses are consumed: Esc cancels, Backspace/Delete clears.
pub fn hotkey_recorder(ui: &mut Ui, current: Option<&str>, capturing: &mut bool) -> CaptureEvent {
    let text = if *capturing {
        "Pressione as teclas…  (Esc cancela)".to_owned()
    } else {
        current
            .map(keymap::display)
            .unwrap_or_else(|| "Nenhum — clique para definir".to_owned())
    };
    let button = egui::Button::new(egui::RichText::new(text).color(if *capturing {
        Color32::WHITE
    } else {
        theme::TEXT
    }))
    .fill(if *capturing {
        theme::ACCENT
    } else {
        theme::SURFACE_HI
    })
    .min_size(egui::vec2(230.0, 30.0));
    let response = ui.add(button);
    if response.clicked() {
        *capturing = !*capturing;
    }
    if !*capturing {
        return CaptureEvent::None;
    }
    if response.clicked_elsewhere() {
        *capturing = false;
        return CaptureEvent::None;
    }

    let mut event = CaptureEvent::None;
    ui.input_mut(|input| {
        let mut consumed = Vec::new();
        for (i, e) in input.events.iter().enumerate() {
            let egui::Event::Key {
                key,
                physical_key,
                pressed: true,
                modifiers,
                ..
            } = e
            else {
                continue;
            };
            consumed.push(i);
            let key = physical_key.unwrap_or(*key);
            match key {
                egui::Key::Escape => *capturing = false,
                egui::Key::Backspace | egui::Key::Delete if modifiers.is_none() => {
                    *capturing = false;
                    event = CaptureEvent::Cleared;
                }
                _ => {
                    if let Some(s) = keymap::from_egui(key, *modifiers) {
                        *capturing = false;
                        event = CaptureEvent::Captured(s);
                    }
                }
            }
            break;
        }
        for i in consumed.into_iter().rev() {
            input.events.remove(i);
        }
    });
    if *capturing {
        ui.ctx().request_repaint();
    }
    event
}
