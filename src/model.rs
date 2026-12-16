//! Core entities shared by every layer (library, audio, hotkeys, persistence, UI).
//!
//! Everything here is plain data: no I/O, no threads. All types are `serde`
//! serializable so they can be persisted as-is. New fields must use
//! `#[serde(default)]` so that older configuration files keep loading.

use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Stable identifier of a sound in the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SoundId(pub Uuid);

impl SoundId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for SoundId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for SoundId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Stable identifier of a category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CategoryId(pub Uuid);

impl CategoryId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for CategoryId {
    fn default() -> Self {
        Self::new()
    }
}

/// An sRGB color stored as `[r, g, b]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rgb(pub [u8; 3]);

impl Rgb {
    /// Pleasant, high-contrast palette used for new sounds and the color picker.
    pub const PALETTE: [Rgb; 12] = [
        Rgb([0x8b, 0x5c, 0xf6]), // violet
        Rgb([0x3b, 0x82, 0xf6]), // blue
        Rgb([0x06, 0xb6, 0xd4]), // cyan
        Rgb([0x10, 0xb9, 0x81]), // emerald
        Rgb([0x84, 0xcc, 0x16]), // lime
        Rgb([0xea, 0xb3, 0x08]), // amber
        Rgb([0xf9, 0x73, 0x16]), // orange
        Rgb([0xef, 0x44, 0x44]), // red
        Rgb([0xec, 0x48, 0x99]), // pink
        Rgb([0xa8, 0x55, 0xf7]), // purple
        Rgb([0x64, 0x74, 0x8b]), // slate
        Rgb([0x14, 0xb8, 0xa6]), // teal
    ];

    pub fn palette(index: usize) -> Rgb {
        Self::PALETTE[index % Self::PALETTE.len()]
    }
}

impl Default for Rgb {
    fn default() -> Self {
        Self::PALETTE[0]
    }
}

/// What happens when a sound is triggered while it is already playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum RetriggerMode {
    /// A second trigger stops the sound (play / stop toggle).
    #[default]
    Toggle,
    /// A second trigger restarts the sound from the beginning.
    Restart,
    /// A second trigger starts another, overlapping instance.
    Overlap,
}

impl RetriggerMode {
    pub const ALL: [RetriggerMode; 3] = [Self::Toggle, Self::Restart, Self::Overlap];

    pub fn label(self) -> &'static str {
        match self {
            Self::Toggle => "Parar (alternar play/stop)",
            Self::Restart => "Reiniciar do começo",
            Self::Overlap => "Tocar outra instância por cima",
        }
    }
}

/// Technical information extracted from the audio file at import time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioMeta {
    /// Duration in milliseconds, when it can be determined.
    pub duration_ms: Option<u64>,
    /// Short codec / container name, e.g. `MP3`, `FLAC`.
    pub format: String,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
}

impl AudioMeta {
    pub fn duration(&self) -> Option<Duration> {
        self.duration_ms.map(Duration::from_millis)
    }
}

/// A sound in the library. The audio file stays where the user keeps it;
/// only its path is stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sound {
    pub id: SoundId,
    pub name: String,
    pub path: PathBuf,
    #[serde(default)]
    pub category: Option<CategoryId>,
    #[serde(default)]
    pub color: Rgb,
    /// Per-sound gain, `0.0..=1.5`.
    #[serde(default = "default_volume")]
    pub volume: f32,
    /// Global hotkey in `global-hotkey` string format, e.g. `control+shift+F1`.
    #[serde(default)]
    pub hotkey: Option<String>,
    #[serde(default)]
    pub retrigger: RetriggerMode,
    /// When `true`, this sound keeps playing even if exclusive playback is on
    /// and another sound starts.
    #[serde(default)]
    pub protected: bool,
    #[serde(default)]
    pub meta: Option<AudioMeta>,
}

fn default_volume() -> f32 {
    1.0
}

impl Sound {
    pub fn new(name: impl Into<String>, path: PathBuf, color: Rgb) -> Self {
        Self {
            id: SoundId::new(),
            name: name.into(),
            path,
            category: None,
            color,
            volume: 1.0,
            hotkey: None,
            retrigger: RetriggerMode::default(),
            protected: false,
            meta: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Category {
    pub id: CategoryId,
    pub name: String,
}

impl Category {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: CategoryId::new(),
            name: name.into(),
        }
    }
}

/// Everything the audio engine needs to start a sound. Decoupled from
/// [`Sound`] so the engine does not depend on library/UI concerns.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayRequest {
    pub sound_id: SoundId,
    pub path: PathBuf,
    pub volume: f32,
    pub retrigger: RetriggerMode,
    pub protected: bool,
}

impl From<&Sound> for PlayRequest {
    fn from(s: &Sound) -> Self {
        Self {
            sound_id: s.id,
            path: s.path.clone(),
            volume: s.volume,
            retrigger: s.retrigger,
            protected: s.protected,
        }
    }
}

/// Formats a duration as `m:ss` (or `h:mm:ss`).
pub fn format_duration(d: Duration) -> String {
    let total = d.as_secs();
    let (h, m, s) = (total / 3600, (total / 60) % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else if total < 10 {
        // Short clips: show tenths, e.g. `2.4s`.
        format!("{:.1}s", d.as_secs_f32())
    } else {
        format!("{m}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_durations() {
        assert_eq!(format_duration(Duration::from_millis(2400)), "2.4s");
        assert_eq!(format_duration(Duration::from_secs(75)), "1:15");
        assert_eq!(format_duration(Duration::from_secs(3725)), "1:02:05");
    }

    #[test]
    fn sound_deserializes_with_missing_optional_fields() {
        let json = r#"{"id":"6f1c2b9e-7d43-4b5e-9a49-1f0b8c2d3e4f","name":"a","path":"C:/a.mp3"}"#;
        let s: Sound = serde_json::from_str(json).unwrap();
        assert_eq!(s.volume, 1.0);
        assert_eq!(s.retrigger, RetriggerMode::Toggle);
        assert!(s.hotkey.is_none());
    }
}
