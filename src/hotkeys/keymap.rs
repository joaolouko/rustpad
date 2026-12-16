//! Conversion and validation of hotkey strings.
//!
//! Hotkeys are stored in the canonical `global-hotkey` string format
//! (`shift+control+alt+meta+Code`, e.g. `control+KeyQ`, `F1`), which is
//! stable, parseable and independent of the keyboard layout (it names
//! *physical* keys).

use std::str::FromStr;

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum HotkeyError {
    #[error("atalho inválido: {0}")]
    Invalid(String),
    #[error(
        "use Ctrl, Alt ou Shift junto com esta tecla, para não bloquear a digitação em outros programas"
    )]
    NeedsModifier,
    #[error("este atalho é reservado pelo sistema")]
    Reserved,
}

/// Parses any accepted spelling and returns the canonical string.
pub fn normalize(s: &str) -> Result<String, HotkeyError> {
    let hk = HotKey::from_str(s.trim()).map_err(|e| HotkeyError::Invalid(e.to_string()))?;
    Ok(hk.into_string())
}

/// Parses a canonical (or any accepted) string into a non-repeating hotkey.
pub fn parse(s: &str) -> Result<HotKey, HotkeyError> {
    let hk = HotKey::from_str(s.trim()).map_err(|e| HotkeyError::Invalid(e.to_string()))?;
    Ok(HotKey::new_with_repeat(Some(hk.mods), hk.key, false))
}

/// Keys that are safe to grab system-wide without any modifier.
fn allowed_without_modifier(code: Code) -> bool {
    use Code::*;
    matches!(
        code,
        F1 | F2
            | F3
            | F4
            | F5
            | F6
            | F7
            | F8
            | F9
            | F10
            | F11
            | F12
            | F13
            | F14
            | F15
            | F16
            | F17
            | F18
            | F19
            | F20
            | F21
            | F22
            | F23
            | F24
            | Pause
            | ScrollLock
            | Insert
            | PrintScreen
            | Numpad0
            | Numpad1
            | Numpad2
            | Numpad3
            | Numpad4
            | Numpad5
            | Numpad6
            | Numpad7
            | Numpad8
            | Numpad9
            | NumpadAdd
            | NumpadSubtract
            | NumpadMultiply
            | NumpadDivide
            | NumpadDecimal
    )
}

const RESERVED: &[&str] = &[
    "alt+F4",
    "alt+Tab",
    "control+Escape",
    "control+alt+Delete",
    "shift+control+Escape",
];

/// Full validation of a user-chosen hotkey. Returns the canonical string.
pub fn validate(s: &str) -> Result<String, HotkeyError> {
    let hk = parse(s)?;
    let canonical = hk.into_string();
    if RESERVED
        .iter()
        .any(|r| normalize(r).as_deref() == Ok(canonical.as_str()))
    {
        return Err(HotkeyError::Reserved);
    }
    let plain = hk.mods.is_empty() || hk.mods == Modifiers::SHIFT;
    if plain && !allowed_without_modifier(hk.key) {
        return Err(HotkeyError::NeedsModifier);
    }
    Ok(canonical)
}

/// Human-friendly label: `control+shift+KeyA` -> `Ctrl+Shift+A`.
pub fn display(s: &str) -> String {
    let Ok(hk) = parse(s) else {
        return s.to_owned();
    };
    let mut parts: Vec<String> = Vec::new();
    if hk.mods.contains(Modifiers::CONTROL) {
        parts.push("Ctrl".into());
    }
    if hk.mods.contains(Modifiers::ALT) {
        parts.push("Alt".into());
    }
    if hk.mods.contains(Modifiers::SHIFT) {
        parts.push("Shift".into());
    }
    if hk.mods.contains(Modifiers::META) {
        parts.push(
            if cfg!(target_os = "macos") {
                "Cmd"
            } else {
                "Win"
            }
            .into(),
        );
    }
    let key = hk.key.to_string();
    let key = key
        .strip_prefix("Key")
        .or_else(|| key.strip_prefix("Digit"))
        .map(str::to_owned)
        .unwrap_or_else(|| match key.as_str() {
            k if k.starts_with("Numpad") => format!("Num {}", &k[6..]),
            "ArrowUp" => "↑".into(),
            "ArrowDown" => "↓".into(),
            "ArrowLeft" => "←".into(),
            "ArrowRight" => "→".into(),
            _ => key.clone(),
        });
    parts.push(key);
    parts.join("+")
}

/// Builds a hotkey string from an egui key press (used by the capture
/// widget). Returns `None` for keys global hotkeys cannot represent.
pub fn from_egui(key: egui::Key, mods: egui::Modifiers) -> Option<String> {
    use egui::Key as K;
    let (token, implied_ctrl): (String, bool) = match key {
        K::Copy => ("C".into(), true),
        K::Cut => ("X".into(), true),
        K::Paste => ("V".into(), true),
        K::ArrowDown => ("ArrowDown".into(), false),
        K::ArrowLeft => ("ArrowLeft".into(), false),
        K::ArrowRight => ("ArrowRight".into(), false),
        K::ArrowUp => ("ArrowUp".into(), false),
        K::Tab => ("Tab".into(), false),
        K::Enter => ("Enter".into(), false),
        K::Space => ("Space".into(), false),
        K::Insert => ("Insert".into(), false),
        K::Delete => ("Delete".into(), false),
        K::Home => ("Home".into(), false),
        K::End => ("End".into(), false),
        K::PageUp => ("PageUp".into(), false),
        K::PageDown => ("PageDown".into(), false),
        K::Comma => ("Comma".into(), false),
        K::Backslash => ("Backslash".into(), false),
        K::Slash => ("Slash".into(), false),
        K::OpenBracket => ("BracketLeft".into(), false),
        K::CloseBracket => ("BracketRight".into(), false),
        K::Backtick => ("Backquote".into(), false),
        K::Minus => ("Minus".into(), false),
        K::Period => ("Period".into(), false),
        K::Equals | K::Plus => ("Equal".into(), false),
        K::Semicolon => ("Semicolon".into(), false),
        K::Quote => ("Quote".into(), false),
        K::Num0
        | K::Num1
        | K::Num2
        | K::Num3
        | K::Num4
        | K::Num5
        | K::Num6
        | K::Num7
        | K::Num8
        | K::Num9 => (key.name().trim_start_matches("Num").to_owned(), false),
        other => {
            let name = other.name();
            let is_letter = name.len() == 1 && name.chars().all(|c| c.is_ascii_alphabetic());
            let is_fkey = name.len() >= 2
                && name.starts_with('F')
                && name[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n));
            if is_letter || is_fkey {
                (name.to_owned(), false)
            } else {
                return None;
            }
        }
    };
    let mut s = String::new();
    if mods.shift {
        s.push_str("shift+");
    }
    if mods.ctrl || (mods.command && !cfg!(target_os = "macos")) || implied_ctrl {
        s.push_str("control+");
    }
    if mods.alt {
        s.push_str("alt+");
    }
    if mods.mac_cmd {
        s.push_str("meta+");
    }
    s.push_str(&token);
    normalize(&s).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_spellings() {
        assert_eq!(
            normalize("ctrl+shift+a").unwrap(),
            normalize("Shift+Control+KeyA").unwrap()
        );
        assert_eq!(normalize("F1").unwrap(), "F1");
        assert!(normalize("ctrl+").is_err());
    }

    #[test]
    fn validation_rules() {
        assert_eq!(validate("F12").unwrap(), "F12");
        assert!(validate("ctrl+Q").is_ok());
        assert_eq!(validate("A"), Err(HotkeyError::NeedsModifier));
        assert_eq!(validate("shift+A"), Err(HotkeyError::NeedsModifier));
        assert_eq!(validate("alt+F4"), Err(HotkeyError::Reserved));
        assert!(validate("Numpad5").is_ok());
    }

    #[test]
    fn display_is_friendly() {
        assert_eq!(display("control+shift+KeyA"), "Ctrl+Shift+A");
        assert_eq!(display("alt+Digit1"), "Alt+1");
        assert_eq!(display("F3"), "F3");
        assert_eq!(display("Numpad7"), "Num 7");
    }

    #[test]
    fn from_egui_builds_canonical_strings() {
        let ctrl = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        assert_eq!(
            from_egui(egui::Key::Q, ctrl).unwrap(),
            normalize("ctrl+Q").unwrap()
        );
        assert_eq!(
            from_egui(egui::Key::F5, egui::Modifiers::NONE).unwrap(),
            "F5"
        );
        assert_eq!(
            from_egui(egui::Key::Num3, ctrl).unwrap(),
            normalize("ctrl+3").unwrap()
        );
        assert_eq!(
            from_egui(egui::Key::Copy, egui::Modifiers::NONE).unwrap(),
            normalize("ctrl+C").unwrap()
        );
    }
}
