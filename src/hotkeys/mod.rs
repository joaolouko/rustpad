//! System-wide hotkeys that work while RustPad is minimized or unfocused.
//!
//! `global-hotkey` registers keys with the OS (`RegisterHotKey` on Windows).
//! The manager must be created on the thread that runs the window event loop
//! (the main thread), because Windows delivers `WM_HOTKEY` to that thread's
//! message queue, which winit pumps for us.
//!
//! Events are dispatched in the global-hotkey event handler **directly to the
//! audio engine**, using a small dispatch table kept up to date by the app.
//! This way hotkeys keep working even if the UI is not repainting (minimized
//! window), and the audio engine stays independent of the GUI.

pub mod keymap;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

use crate::audio::AudioEngine;
use crate::model::{PlayRequest, SoundId};

/// What a hotkey does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyAction {
    Play(SoundId),
    StopAll,
}

#[derive(Default)]
struct DispatchTable {
    actions: HashMap<u32, HotkeyAction>,
    sounds: HashMap<SoundId, PlayRequest>,
}

pub struct HotkeyService {
    manager: Option<GlobalHotKeyManager>,
    registered: HashMap<u32, HotKey>,
    table: Arc<RwLock<DispatchTable>>,
    /// Dispatch switch (off while the user is recording a new hotkey).
    active: Arc<AtomicBool>,
    /// Last binding set applied, to make `sync` a no-op when unchanged.
    last_bindings: Vec<(String, HotkeyAction)>,
    errors: HashMap<HotkeyAction, String>,
    init_error: Option<String>,
}

impl HotkeyService {
    /// Must be called on the main (event loop) thread.
    pub fn new(engine: AudioEngine, notify: impl Fn() + Send + Sync + 'static) -> Self {
        let table: Arc<RwLock<DispatchTable>> = Arc::default();
        let active = Arc::new(AtomicBool::new(true));

        let (manager, init_error) = match GlobalHotKeyManager::new() {
            Ok(m) => (Some(m), None),
            Err(e) => {
                log::error!("global hotkeys unavailable: {e}");
                (
                    None,
                    Some(format!("atalhos globais indisponíveis neste sistema: {e}")),
                )
            }
        };

        if manager.is_some() {
            let table = table.clone();
            let active = active.clone();
            GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
                if event.state() != HotKeyState::Pressed || !active.load(Ordering::Relaxed) {
                    return;
                }
                let table = table.read().unwrap();
                match table.actions.get(&event.id()) {
                    Some(HotkeyAction::Play(id)) => {
                        if let Some(req) = table.sounds.get(id) {
                            engine.trigger(req.clone());
                        }
                    }
                    Some(HotkeyAction::StopAll) => engine.stop_all(),
                    None => {}
                }
                notify();
            }));
        }

        Self {
            manager,
            registered: HashMap::new(),
            table,
            active,
            last_bindings: Vec::new(),
            errors: HashMap::new(),
            init_error,
        }
    }

    pub fn init_error(&self) -> Option<&str> {
        self.init_error.as_deref()
    }

    /// Error message for a binding the OS refused (usually: another program
    /// already owns that key combination).
    pub fn error_for(&self, action: HotkeyAction) -> Option<&str> {
        self.errors.get(&action).map(String::as_str)
    }

    /// Temporarily ignores hotkey presses (e.g. while capturing a new one).
    pub fn set_dispatch(&self, on: bool) {
        self.active.store(on, Ordering::Relaxed);
    }

    /// Keeps the parameters used to play each sound up to date.
    pub fn update_sounds(&self, sounds: impl IntoIterator<Item = PlayRequest>) {
        let mut table = self.table.write().unwrap();
        table.sounds = sounds.into_iter().map(|r| (r.sound_id, r)).collect();
    }

    /// Makes the OS registrations match `bindings` exactly.
    /// Bindings must already be validated and conflict-free.
    pub fn sync(&mut self, bindings: Vec<(String, HotkeyAction)>) {
        if bindings == self.last_bindings {
            return;
        }
        let Some(manager) = &self.manager else {
            return;
        };

        let mut desired: HashMap<u32, (HotKey, HotkeyAction)> = HashMap::new();
        let mut errors = HashMap::new();
        for (s, action) in &bindings {
            match keymap::parse(s) {
                Ok(hk) => {
                    desired.insert(hk.id(), (hk, *action));
                }
                Err(e) => {
                    errors.insert(*action, e.to_string());
                }
            }
        }

        // Unregister what is no longer wanted.
        let stale: Vec<u32> = self
            .registered
            .keys()
            .filter(|id| !desired.contains_key(id))
            .copied()
            .collect();
        for id in stale {
            if let Some(hk) = self.registered.remove(&id)
                && let Err(e) = manager.unregister(hk)
            {
                log::warn!("unregister {hk}: {e}");
            }
        }

        // Register what is new.
        let mut actions = HashMap::new();
        for (id, (hk, action)) in desired {
            if let std::collections::hash_map::Entry::Vacant(e) = self.registered.entry(id) {
                if let Err(e) = manager.register(hk) {
                    log::warn!("register {hk}: {e}");
                    errors.insert(
                        action,
                        "o sistema recusou este atalho (provavelmente já está em uso por outro programa)"
                            .to_owned(),
                    );
                    continue;
                }
                e.insert(hk);
            }
            actions.insert(id, action);
        }

        self.table.write().unwrap().actions = actions;
        self.errors = errors;
        self.last_bindings = bindings;
    }
}

impl Drop for HotkeyService {
    fn drop(&mut self) {
        GlobalHotKeyEvent::set_event_handler(None::<fn(GlobalHotKeyEvent)>);
        if let Some(m) = &self.manager {
            let keys: Vec<HotKey> = self.registered.values().copied().collect();
            let _ = m.unregister_all(&keys);
        }
    }
}
