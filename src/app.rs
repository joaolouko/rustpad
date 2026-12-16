//! Application controller: owns the persisted state and the services
//! (audio engine, hotkeys, persistence, library worker) and applies the
//! [`Action`]s produced by the UI.
//!
//! The UI code (`crate::ui`) only reads state and emits actions; every
//! mutation goes through [`RustPadApp::apply`], which then calls
//! [`RustPadApp::commit`] to persist and propagate the change.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use crate::audio::{AudioEngine, EngineConfig, EngineEvent, PlaybackError, PlayingVoice};
use crate::config::SavedView;
use crate::hotkeys::{HotkeyAction, HotkeyService, keymap};
use crate::library::worker::{Job, PickPurpose, WorkResult, Worker};
use crate::library::{Library, Scope};
use crate::model::{CategoryId, PlayRequest, Sound, SoundId};
use crate::persistence::{PersistedState, Saver, Store};
use crate::ui::{self, Toasts};

/// Everything the user can do. Produced by UI code, applied by the app.
#[derive(Debug, Clone)]
pub enum Action {
    Trigger(SoundId),
    StopSound(SoundId),
    StopAll,
    SetView(SavedView),
    PickImport {
        folder: bool,
    },
    Import(Vec<PathBuf>),
    EditSound(SoundId),
    SaveSound(Box<Sound>),
    AskRemoveSound(SoundId),
    RemoveSound(SoundId),
    PickRelocate(SoundId),
    SetSoundCategory(SoundId, Option<CategoryId>),
    MoveSound {
        dragged: SoundId,
        target: SoundId,
    },
    NewCategory,
    RenameCategory(CategoryId),
    SaveCategoryName {
        id: Option<CategoryId>,
        name: String,
    },
    AskDeleteCategory(CategoryId),
    DeleteCategory(CategoryId),
    ShiftCategory(CategoryId, isize),
    SetMasterVolume(f32),
    SetOutputDevice(Option<String>),
    RefreshDevices,
    /// Settings were edited in place; persist and propagate.
    SettingsChanged,
    ValidateFiles,
}

/// Transient dialogs.
pub enum Dialog {
    EditSound(ui::editor::SoundEditor),
    CategoryName {
        id: Option<CategoryId>,
        name: String,
        error: Option<String>,
    },
    Confirm {
        title: String,
        message: String,
        confirm_label: String,
        action: Action,
    },
}

/// UI-only state (not persisted, except `view` via settings).
pub struct UiState {
    pub view: SavedView,
    pub search: String,
    pub dialog: Option<Dialog>,
    pub toasts: Toasts,
    /// Sounds whose file was found missing (`false`) at the last check.
    pub availability: HashMap<SoundId, bool>,
    pub importing: Option<usize>,
    /// Set while a hotkey capture widget is listening.
    pub capturing_hotkey: bool,
    pub last_window_size: Option<egui::Vec2>,
}

pub struct RustPadApp {
    pub state: PersistedState,
    pub engine: AudioEngine,
    engine_events: Receiver<EngineEvent>,
    pub hotkeys: HotkeyService,
    saver: Saver,
    pub store_path: PathBuf,
    worker: Worker,
    pub ui: UiState,
    pub playing: Vec<PlayingVoice>,
    last_validation: Instant,
    pending: Vec<Action>,
}

const VALIDATE_EVERY: Duration = Duration::from_secs(15);

impl RustPadApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        state: PersistedState,
        store: Store,
        startup_warning: Option<String>,
    ) -> Self {
        ui::theme::apply(&cc.egui_ctx);

        let repaint = {
            let ctx = cc.egui_ctx.clone();
            move || ctx.request_repaint()
        };

        let (engine, engine_events) = AudioEngine::start(
            EngineConfig {
                master_volume: state.settings.master_volume,
                device: state.settings.output_device.clone(),
                low_latency: state.settings.low_latency,
                rules: state.settings.rules(),
            },
            repaint.clone(),
        );
        engine.preload(
            state
                .library
                .sounds
                .iter()
                .map(|s| s.path.clone())
                .collect(),
        );

        let hotkeys = HotkeyService::new(engine.clone(), repaint.clone());

        let toasts = Toasts::default();
        let save_errors = toasts.sender();
        let store_path = store.path().to_path_buf();
        let saver = Saver::spawn(store, move |e| save_errors.error(e));

        let worker = Worker::spawn(Arc::new(repaint));

        let mut app = Self {
            ui: UiState {
                view: state.settings.ui.last_view,
                search: String::new(),
                dialog: None,
                toasts,
                availability: HashMap::new(),
                importing: None,
                capturing_hotkey: false,
                last_window_size: None,
            },
            state,
            engine,
            engine_events,
            hotkeys,
            saver,
            store_path,
            worker,
            playing: Vec::new(),
            last_validation: Instant::now(),
            pending: Vec::new(),
        };
        // A stale view (e.g. deleted category) falls back to "all sounds".
        if let SavedView::Pad(Scope::Category(c)) = app.ui.view
            && app.state.library.category(c).is_none()
        {
            app.ui.view = SavedView::Pad(Scope::All);
        }
        if let Some(w) = startup_warning {
            app.ui.toasts.error(w);
        }
        if let Some(e) = app.hotkeys.init_error() {
            app.ui.toasts.error(e.to_owned());
        }
        app.propagate();
        app.validate_files();
        app
    }

    pub fn library(&self) -> &Library {
        &self.state.library
    }

    pub fn push(&mut self, action: Action) {
        self.pending.push(action);
    }

    pub fn is_available(&self, id: SoundId) -> bool {
        self.ui.availability.get(&id).copied().unwrap_or(true)
    }

    /// Persists the state and pushes derived data to the services.
    fn commit(&mut self) {
        self.state.settings.ui.last_view = self.ui.view;
        self.saver.save(self.state.clone());
        self.propagate();
    }

    fn propagate(&mut self) {
        let s = &self.state.settings;
        self.engine.set_rules(s.rules());
        self.engine.set_master_volume(s.master_volume);
        self.hotkeys
            .update_sounds(self.state.library.sounds.iter().map(PlayRequest::from));
        self.hotkeys.sync(self.hotkey_bindings());
    }

    /// Desired OS hotkey registrations (empty when disabled).
    fn hotkey_bindings(&self) -> Vec<(String, HotkeyAction)> {
        if !self.state.settings.hotkeys_enabled {
            return Vec::new();
        }
        let mut b: Vec<(String, HotkeyAction)> = self
            .state
            .library
            .sounds
            .iter()
            .filter_map(|s| Some((s.hotkey.clone()?, HotkeyAction::Play(s.id))))
            .collect();
        if let Some(h) = &self.state.settings.stop_all_hotkey {
            b.push((h.clone(), HotkeyAction::StopAll));
        }
        b
    }

    /// Validates a hotkey for `owner` and checks it against every other
    /// binding. Returns the canonical string or a user-facing message.
    pub fn check_hotkey(&self, candidate: &str, owner: HotkeyAction) -> Result<String, String> {
        let canonical = keymap::validate(candidate).map_err(|e| e.to_string())?;
        if owner != HotkeyAction::StopAll
            && self.state.settings.stop_all_hotkey.as_deref() == Some(canonical.as_str())
        {
            return Err("já usado por \"Parar todos os sons\"".to_owned());
        }
        let except = match owner {
            HotkeyAction::Play(id) => Some(id),
            HotkeyAction::StopAll => None,
        };
        if let Some(other) = self.state.library.hotkey_owner(&canonical, except) {
            return Err(format!("já usado por \"{}\"", other.name));
        }
        Ok(canonical)
    }

    fn validate_files(&mut self) {
        self.last_validation = Instant::now();
        let entries = self
            .state
            .library
            .sounds
            .iter()
            .map(|s| (s.id, s.path.clone(), s.meta.is_none()))
            .collect();
        self.worker.submit(Job::Validate { entries });
    }

    /// Per-frame housekeeping before drawing.
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.engine_events.try_recv() {
            match ev {
                EngineEvent::PlaybackFailed { sound, error } => {
                    let name = self
                        .state
                        .library
                        .sound(sound)
                        .map(|s| s.name.clone())
                        .unwrap_or_default();
                    if error == PlaybackError::Missing {
                        self.ui.availability.insert(sound, false);
                    }
                    self.ui.toasts.error(format!("\"{name}\": {error}"));
                }
                EngineEvent::OutputError(e) => self.ui.toasts.error(e),
            }
        }

        while let Some(result) = self.worker.try_recv() {
            self.handle_work(result);
        }

        // Files dragged from the OS onto the window.
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if !dropped.is_empty() {
            self.push(Action::Import(dropped));
        }

        self.playing = self.engine.playing();
        if !self.playing.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
        if self.last_validation.elapsed() >= VALIDATE_EVERY {
            self.validate_files();
        }
        ctx.request_repaint_after(VALIDATE_EVERY);

        // The flag is re-set by any recorder that is listening while drawing.
        self.hotkeys.set_dispatch(!self.ui.capturing_hotkey);
        self.ui.capturing_hotkey = false;
    }

    fn handle_work(&mut self, result: WorkResult) {
        match result {
            WorkResult::ImportStarted { count } => self.ui.importing = Some(count),
            WorkResult::Imported {
                ok,
                failed,
                unsupported,
                category,
            } => {
                self.ui.importing = None;
                let mut added = Vec::new();
                let mut duplicates = 0;
                for (path, meta) in ok {
                    match self
                        .state
                        .library
                        .import(path.clone(), Some(meta), category)
                    {
                        Some(id) => {
                            self.ui.availability.insert(id, true);
                            added.push(path);
                        }
                        None => duplicates += 1,
                    }
                }
                if !added.is_empty() {
                    self.ui.toasts.success(format!(
                        "{} {} importado{}",
                        added.len(),
                        if added.len() == 1 { "som" } else { "sons" },
                        if added.len() == 1 { "" } else { "s" }
                    ));
                    self.engine.preload(added);
                    self.commit();
                }
                if duplicates > 0 {
                    self.ui
                        .toasts
                        .info(format!("{duplicates} já estava(m) na biblioteca"));
                }
                for (path, err) in failed.iter().take(3) {
                    self.ui.toasts.error(format!("{}: {err}", file_name(path)));
                }
                if failed.len() > 3 {
                    self.ui.toasts.error(format!(
                        "... e mais {} arquivo(s) com erro",
                        failed.len() - 3
                    ));
                }
                if !unsupported.is_empty() {
                    self.ui.toasts.error(format!(
                        "{} arquivo(s) ignorado(s): formato não suportado",
                        unsupported.len()
                    ));
                }
            }
            WorkResult::Relocated {
                sound,
                path,
                result,
            } => match result {
                Ok(meta) => {
                    if self
                        .state
                        .library
                        .relocate(sound, path.clone(), Some(meta))
                        .is_ok()
                    {
                        self.ui.availability.insert(sound, true);
                        self.ui.toasts.success("Arquivo localizado".to_owned());
                        self.engine.preload(vec![path]);
                        self.commit();
                    }
                }
                Err(e) => self.ui.toasts.error(format!("{}: {e}", file_name(&path))),
            },
            WorkResult::Validated {
                availability,
                metas,
            } => {
                self.ui.availability.extend(availability);
                if !metas.is_empty() {
                    for (id, meta) in metas {
                        if let Some(s) = self.state.library.sound_mut(id) {
                            s.meta = Some(meta);
                        }
                    }
                    self.commit();
                }
            }
            WorkResult::Picked { purpose, paths } => match purpose {
                PickPurpose::Import { category } => {
                    self.worker.submit(Job::Import {
                        inputs: paths,
                        category,
                    });
                    self.ui.importing = Some(0);
                }
                PickPurpose::Relocate(sound) => {
                    if let Some(path) = paths.into_iter().next() {
                        self.worker.submit(Job::Relocate { sound, path });
                    }
                }
            },
        }
    }

    fn current_scope(&self) -> Scope {
        match self.ui.view {
            SavedView::Pad(scope) => scope,
            _ => Scope::All,
        }
    }

    /// Applies all actions queued during this frame.
    pub fn apply_pending(&mut self) {
        let actions = std::mem::take(&mut self.pending);
        for a in actions {
            self.apply(a);
        }
    }

    pub fn apply(&mut self, action: Action) {
        let lib = &mut self.state.library;
        match action {
            Action::Trigger(id) => {
                if let Some(s) = lib.sound(id) {
                    self.engine.trigger(PlayRequest::from(s));
                }
            }
            Action::StopSound(id) => self.engine.stop_sound(id),
            Action::StopAll => self.engine.stop_all(),
            Action::SetView(view) => {
                self.ui.view = view;
                self.commit();
            }
            Action::PickImport { folder } => {
                let category = self.current_scope().import_category();
                self.worker.pick(PickPurpose::Import { category }, folder);
            }
            Action::Import(paths) => {
                let category = self.current_scope().import_category();
                self.worker.submit(Job::Import {
                    inputs: paths,
                    category,
                });
                self.ui.importing = Some(0);
            }
            Action::EditSound(id) => {
                if let Some(s) = lib.sound(id) {
                    self.ui.dialog =
                        Some(Dialog::EditSound(ui::editor::SoundEditor::new(s.clone())));
                }
            }
            Action::SaveSound(sound) => {
                let sound = *sound;
                let name = sound.name.clone();
                if let Some(slot) = lib.sound_mut(sound.id) {
                    let volume_changed = slot.volume != sound.volume;
                    *slot = sound.clone();
                    // Re-applies the name through the validated path (trimming).
                    let _ = lib.rename_sound(sound.id, &name);
                    if volume_changed {
                        self.engine.set_sound_volume(sound.id, sound.volume);
                    }
                    self.commit();
                }
            }
            Action::AskRemoveSound(id) => {
                if let Some(s) = lib.sound(id) {
                    self.ui.dialog = Some(Dialog::Confirm {
                        title: "Remover som".into(),
                        message: format!(
                            "Remover \"{}\" da biblioteca?\nO arquivo de áudio no seu computador NÃO será apagado.",
                            s.name
                        ),
                        confirm_label: "Remover".into(),
                        action: Action::RemoveSound(id),
                    });
                }
            }
            Action::RemoveSound(id) => {
                self.engine.stop_sound(id);
                if lib.remove_sound(id).is_some() {
                    self.ui.availability.remove(&id);
                    self.commit();
                }
            }
            Action::PickRelocate(id) => self.worker.pick(PickPurpose::Relocate(id), false),
            Action::SetSoundCategory(id, cat) => {
                if lib.set_sound_category(id, cat).is_ok() {
                    self.commit();
                }
            }
            Action::MoveSound { dragged, target } => {
                lib.move_sound(dragged, target);
                self.commit();
            }
            Action::NewCategory => {
                self.ui.dialog = Some(Dialog::CategoryName {
                    id: None,
                    name: String::new(),
                    error: None,
                })
            }
            Action::RenameCategory(id) => {
                if let Some(c) = lib.category(id) {
                    self.ui.dialog = Some(Dialog::CategoryName {
                        id: Some(id),
                        name: c.name.clone(),
                        error: None,
                    });
                }
            }
            Action::SaveCategoryName { id, name } => {
                let result = match id {
                    Some(id) => lib.rename_category(id, &name).map(|_| id),
                    None => lib.add_category(&name),
                };
                match result {
                    Ok(new_id) => {
                        self.ui.dialog = None;
                        if id.is_none() {
                            self.ui.view = SavedView::Pad(Scope::Category(new_id));
                        }
                        self.commit();
                    }
                    Err(e) => {
                        if let Some(Dialog::CategoryName { error, .. }) = &mut self.ui.dialog {
                            *error = Some(e.to_string());
                        }
                    }
                }
            }
            Action::AskDeleteCategory(id) => {
                if let Some(c) = lib.category(id) {
                    let n = lib.count_in(Scope::Category(id));
                    self.ui.dialog = Some(Dialog::Confirm {
                        title: "Excluir categoria".into(),
                        message: format!(
                            "Excluir a categoria \"{}\"?\nOs {n} som(ns) dela continuam na biblioteca, sem categoria.",
                            c.name
                        ),
                        confirm_label: "Excluir".into(),
                        action: Action::DeleteCategory(id),
                    });
                }
            }
            Action::DeleteCategory(id) => {
                if lib.remove_category(id).is_ok() {
                    if self.ui.view == SavedView::Pad(Scope::Category(id)) {
                        self.ui.view = SavedView::Pad(Scope::All);
                    }
                    self.commit();
                }
            }
            Action::ShiftCategory(id, d) => {
                lib.shift_category(id, d);
                self.commit();
            }
            Action::SetMasterVolume(v) => {
                self.state.settings.master_volume = v;
                self.commit();
            }
            Action::SetOutputDevice(dev) => {
                self.state.settings.output_device = dev.clone();
                self.engine.set_output(dev, self.state.settings.low_latency);
                self.commit();
            }
            Action::RefreshDevices => self.engine.refresh_devices(),
            Action::SettingsChanged => self.commit(),
            Action::ValidateFiles => self.validate_files(),
        }
    }

    pub fn shutdown(&mut self, window_size: Option<egui::Vec2>) {
        if let Some(size) = window_size {
            self.state.settings.ui.window_size = Some([size.x, size.y]);
        }
        self.state.settings.ui.last_view = self.ui.view;
        self.saver.save(self.state.clone());
        self.saver.flush_and_stop();
        self.engine.shutdown();
    }
}

fn file_name(p: &std::path::Path) -> String {
    p.file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl eframe::App for RustPadApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        ui::draw(self, ui);
        self.apply_pending();
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shutdown(self.ui.last_window_size);
    }
}
