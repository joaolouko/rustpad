//! User settings (audio, hotkeys, interface). Persisted with the library.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::audio::PlaybackRules;
use crate::library::Scope;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Master volume, `0.0..=1.5`.
    pub master_volume: f32,
    /// Preferred output device id (`None` = follow the system default).
    pub output_device: Option<String>,
    /// Ask the driver for a ~20 ms buffer instead of ~50 ms.
    pub low_latency: bool,
    /// When `false`, starting a sound stops the others (except protected ones).
    pub allow_simultaneous: bool,
    pub fade_in_ms: u32,
    pub fade_out_ms: u32,
    pub hotkeys_enabled: bool,
    pub stop_all_hotkey: Option<String>,
    pub ui: UiPrefs,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            master_volume: 0.8,
            output_device: None,
            low_latency: true,
            allow_simultaneous: true,
            fade_in_ms: 0,
            fade_out_ms: 30,
            hotkeys_enabled: true,
            stop_all_hotkey: None,
            ui: UiPrefs::default(),
        }
    }
}

impl Settings {
    pub fn rules(&self) -> PlaybackRules {
        PlaybackRules {
            allow_simultaneous: self.allow_simultaneous,
            fade_in: Duration::from_millis(self.fade_in_ms as u64),
            // A few ms of fade is always applied to avoid clicks.
            fade_out: Duration::from_millis(self.fade_out_ms.max(5) as u64),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPrefs {
    /// Width of soundpad buttons in points.
    pub button_size: f32,
    pub show_duration: bool,
    pub show_hotkey: bool,
    /// Last opened screen, restored on startup.
    pub last_view: SavedView,
    /// Inner window size restored on startup.
    pub window_size: Option<[f32; 2]>,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            button_size: 150.0,
            show_duration: true,
            show_hotkey: true,
            last_view: SavedView::Pad(Scope::All),
            window_size: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SavedView {
    Pad(Scope),
    Library,
    Settings,
}
