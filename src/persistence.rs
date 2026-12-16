//! Reliable persistence of the library + settings as a single JSON file.
//!
//! * Writes are atomic: data goes to `state.json.tmp`, is flushed to disk and
//!   then renamed over `state.json`, so a crash never leaves a half-written
//!   file. The previous version is kept as `state.json.bak`.
//! * A corrupt file is never overwritten silently: it is moved aside to
//!   `state.corrupt-<timestamp>.json` and the user is told.
//! * Saving happens on a background thread with debouncing, so dragging a
//!   volume slider does not hammer the disk or block the UI.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::config::Settings;
use crate::library::Library;

/// Bump when the format changes incompatibly; add migrations in [`Store::load`].
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PersistedState {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub library: Library,
    #[serde(default)]
    pub settings: Settings,
}

pub enum LoadOutcome {
    /// No file yet (first run).
    Fresh(PersistedState),
    Loaded(PersistedState),
    /// The file was unreadable; it was moved to `backup` and defaults are used.
    Recovered {
        state: PersistedState,
        backup: Option<PathBuf>,
        error: String,
    },
}

#[derive(Debug, Clone)]
pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// `%APPDATA%\RustPad\config\state.json` on Windows,
    /// `~/.config/rustpad/state.json` on Linux,
    /// `~/Library/Application Support/io.github.RustPad/state.json` on macOS.
    pub fn default_location() -> Option<PathBuf> {
        directories::ProjectDirs::from("io.github", "RustPad", "RustPad")
            .map(|d| d.config_dir().join("state.json"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> LoadOutcome {
        let text = match fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return LoadOutcome::Fresh(PersistedState {
                    schema_version: SCHEMA_VERSION,
                    ..Default::default()
                });
            }
            Err(e) => {
                return LoadOutcome::Recovered {
                    state: PersistedState::default(),
                    backup: None,
                    error: format!("não foi possível ler {}: {e}", self.path.display()),
                };
            }
        };
        match serde_json::from_str::<PersistedState>(&text) {
            Ok(mut state) => {
                // Future migrations go here, keyed on `state.schema_version`.
                state.schema_version = SCHEMA_VERSION;
                LoadOutcome::Loaded(state)
            }
            Err(e) => {
                let stamp = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let backup = self
                    .path
                    .with_file_name(format!("state.corrupt-{stamp}.json"));
                let backup = fs::rename(&self.path, &backup).ok().map(|_| backup);
                LoadOutcome::Recovered {
                    state: PersistedState {
                        schema_version: SCHEMA_VERSION,
                        ..Default::default()
                    },
                    backup,
                    error: format!("arquivo de configuração inválido: {e}"),
                }
            }
        }
    }

    /// Atomically replaces the state file.
    pub fn save(&self, state: &PersistedState) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_vec_pretty(state).map_err(io::Error::other)?;
        let tmp = self.path.with_extension("json.tmp");
        {
            let mut f = File::create(&tmp)?;
            f.write_all(&json)?;
            f.sync_all()?;
        }
        if self.path.exists() {
            // Best effort: keep the last good version around.
            let _ = fs::copy(&self.path, self.path.with_extension("json.bak"));
        }
        fs::rename(&tmp, &self.path)
    }
}

/// Debounced background writer.
pub struct Saver {
    tx: Option<Sender<PersistedState>>,
    thread: Option<JoinHandle<()>>,
}

const DEBOUNCE: Duration = Duration::from_millis(400);

impl Saver {
    pub fn spawn(store: Store, on_error: impl Fn(String) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel::<PersistedState>();
        let thread = std::thread::Builder::new()
            .name("rustpad-save".into())
            .spawn(move || {
                while let Ok(mut latest) = rx.recv() {
                    // Coalesce bursts of changes into one write.
                    loop {
                        match rx.recv_timeout(DEBOUNCE) {
                            Ok(newer) => latest = newer,
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => break,
                        }
                    }
                    if let Err(e) = store.save(&latest) {
                        log::error!("save failed: {e}");
                        on_error(format!("falha ao salvar configurações: {e}"));
                    }
                }
            })
            .expect("spawn save thread");
        Self {
            tx: Some(tx),
            thread: Some(thread),
        }
    }

    pub fn save(&self, state: PersistedState) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(state);
        }
    }

    /// Writes any pending state and waits for the writer to finish.
    pub fn flush_and_stop(&mut self) {
        self.tx = None; // closes the channel; the thread drains and exits
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        self.flush_and_stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_state() -> PersistedState {
        let mut state = PersistedState::default();
        let cat = state.library.add_category("Memes").unwrap();
        state.library.import("C:/a.mp3".into(), None, Some(cat));
        state.settings.master_volume = 0.42;
        state.settings.stop_all_hotkey = Some("F12".into());
        state
    }

    #[test]
    fn roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("cfg/state.json"));
        assert!(matches!(store.load(), LoadOutcome::Fresh(_)));
        let state = sample_state();
        store.save(&state).unwrap();
        store.save(&state).unwrap(); // second save creates the .bak
        assert!(dir.path().join("cfg/state.json.bak").exists());
        assert!(!dir.path().join("cfg/state.json.tmp").exists());
        match store.load() {
            LoadOutcome::Loaded(loaded) => assert_eq!(loaded.library, state.library),
            _ => panic!("expected Loaded"),
        }
    }

    #[test]
    fn corrupt_file_is_moved_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        fs::write(&path, "{ not json").unwrap();
        match Store::new(path.clone()).load() {
            LoadOutcome::Recovered { backup, .. } => {
                assert!(backup.unwrap().exists());
                assert!(!path.exists());
            }
            _ => panic!("expected Recovered"),
        }
    }

    #[test]
    fn saver_flushes_last_state_on_stop() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("state.json"));
        let mut saver = Saver::spawn(store.clone(), |_| {});
        let mut state = sample_state();
        for i in 0..10 {
            state.settings.master_volume = i as f32 / 10.0;
            saver.save(state.clone());
        }
        saver.flush_and_stop();
        match store.load() {
            LoadOutcome::Loaded(s) => assert_eq!(s.settings.master_volume, 0.9),
            _ => panic!("expected Loaded"),
        }
    }

    #[test]
    fn unknown_fields_and_missing_sections_are_tolerated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        fs::write(&path, r#"{"schema_version":1,"future_field":true}"#).unwrap();
        assert!(matches!(Store::new(path).load(), LoadOutcome::Loaded(_)));
    }
}
