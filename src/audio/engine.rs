//! The audio engine thread.
//!
//! Owns the output stream (cpal streams are not `Send` on every platform, so
//! they live on one dedicated thread) and all voice bookkeeping. Other threads
//! talk to it through [`Command`]s; it reports asynchronous failures through
//! [`EngineEvent`]s and publishes read-only state in [`Shared`].

use std::fs::{self, File};
use std::io::{BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rodio::Decoder;

use super::cache::{self, ByteCache, MediaReader};
use super::device::{self, OpenedOutput, OutputDevice};
use super::plan::{PlaybackRules, VoiceView, plan_trigger};
use super::voice::{AtomicF32, ControlledSource, VoiceControl};
use crate::model::{PlayRequest, SoundId};

pub enum Command {
    Trigger(PlayRequest),
    StopSound(SoundId),
    StopAll,
    SetSoundVolume(SoundId, f32),
    SetRules(PlaybackRules),
    SetOutput {
        device: Option<String>,
        low_latency: bool,
    },
    RefreshDevices,
    Preload(Vec<PathBuf>),
    Shutdown,
}

/// Why a sound could not be played.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackError {
    /// The file no longer exists at its stored path.
    Missing,
    /// The file exists but could not be decoded.
    Decode(String),
    /// No output device is open.
    NoOutput,
}

impl std::fmt::Display for PlaybackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlaybackError::Missing => write!(f, "arquivo não encontrado"),
            PlaybackError::Decode(e) => write!(f, "não foi possível decodificar: {e}"),
            PlaybackError::NoOutput => write!(f, "nenhum dispositivo de saída disponível"),
        }
    }
}

#[derive(Debug, Clone)]
pub enum EngineEvent {
    PlaybackFailed {
        sound: SoundId,
        error: PlaybackError,
    },
    OutputError(String),
}

/// A voice as seen by other threads.
#[derive(Clone)]
pub struct VoiceRef {
    pub sound: SoundId,
    pub ctrl: Arc<VoiceControl>,
}

#[derive(Debug, Clone, Default)]
pub struct OutputStatus {
    pub device_name: Option<String>,
    pub sample_rate: u32,
    pub error: Option<String>,
}

/// State published by the engine for the UI (read-mostly, short locks).
pub struct Shared {
    pub master: Arc<AtomicF32>,
    pub voices: Mutex<Vec<VoiceRef>>,
    pub status: Mutex<OutputStatus>,
    pub devices: Mutex<Vec<OutputDevice>>,
    /// Set from the realtime error callback; handled by the engine thread.
    pub stream_error: AtomicBool,
}

impl Shared {
    pub fn new(master: f32) -> Self {
        Self {
            master: Arc::new(AtomicF32::new(master)),
            voices: Mutex::new(Vec::new()),
            status: Mutex::new(OutputStatus::default()),
            devices: Mutex::new(Vec::new()),
            stream_error: AtomicBool::new(false),
        }
    }
}

struct Voice {
    id: u64,
    sound: SoundId,
    protected: bool,
    ctrl: Arc<VoiceControl>,
}

pub type Notify = Arc<dyn Fn() + Send + Sync>;

pub struct Engine {
    rx: Receiver<Command>,
    events: Sender<EngineEvent>,
    shared: Arc<Shared>,
    notify: Notify,

    output: Option<OpenedOutput>,
    device_pref: Option<String>,
    low_latency: bool,
    last_open_attempt: Instant,

    voices: Vec<Voice>,
    next_voice: u64,
    rules: PlaybackRules,

    cache: Arc<Mutex<ByteCache>>,
    preload_tx: Sender<Vec<PathBuf>>,
}

/// How long to wait before re-opening a failed/lost output.
const REOPEN_INTERVAL: Duration = Duration::from_secs(2);

impl Engine {
    pub fn new(
        rx: Receiver<Command>,
        events: Sender<EngineEvent>,
        shared: Arc<Shared>,
        notify: Notify,
        rules: PlaybackRules,
    ) -> Self {
        let cache = Arc::new(Mutex::new(ByteCache::new(cache::DEFAULT_BUDGET)));
        let preload_tx = spawn_preloader(cache.clone());
        Self {
            rx,
            events,
            shared,
            notify,
            output: None,
            device_pref: None,
            low_latency: true,
            last_open_attempt: Instant::now() - REOPEN_INTERVAL,
            voices: Vec::new(),
            next_voice: 1,
            rules,
            cache,
            preload_tx,
        }
    }

    pub fn run(mut self) {
        loop {
            let timeout = if self.voices.is_empty() {
                Duration::from_millis(500)
            } else {
                Duration::from_millis(15)
            };
            match self.rx.recv_timeout(timeout) {
                Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(cmd) => self.handle(cmd),
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.maintain();
        }
        for v in &self.voices {
            v.ctrl.stop(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(30));
        log::info!("audio engine stopped");
    }

    fn handle(&mut self, cmd: Command) {
        match cmd {
            Command::Trigger(req) => self.trigger(req),
            Command::StopSound(sound) => {
                for v in self.voices.iter().filter(|v| v.sound == sound) {
                    v.ctrl.stop(self.rules.fade_out);
                }
            }
            Command::StopAll => {
                for v in &self.voices {
                    v.ctrl.stop(self.rules.fade_out);
                }
            }
            Command::SetSoundVolume(sound, vol) => {
                for v in self.voices.iter().filter(|v| v.sound == sound) {
                    v.ctrl.set_volume(vol);
                }
            }
            Command::SetRules(rules) => self.rules = rules,
            Command::SetOutput {
                device,
                low_latency,
            } => {
                self.device_pref = device;
                self.low_latency = low_latency;
                self.open_output(true);
            }
            Command::RefreshDevices => {
                *self.shared.devices.lock().unwrap() = device::list_output_devices();
                (self.notify)();
            }
            Command::Preload(paths) => {
                let _ = self.preload_tx.send(paths);
            }
            Command::Shutdown => unreachable!(),
        }
    }

    /// Periodic housekeeping: reap finished voices, recover lost devices.
    fn maintain(&mut self) {
        let before = self.voices.len();
        self.voices.retain(|v| !v.ctrl.is_finished());
        if self.voices.len() != before {
            self.publish_voices();
        }

        if self.shared.stream_error.swap(false, Ordering::AcqRel) {
            log::warn!("output stream error; reopening device");
            self.output = None;
            self.last_open_attempt = Instant::now();
        }
        if self.output.is_none() && self.last_open_attempt.elapsed() >= REOPEN_INTERVAL {
            self.open_output(false);
        }
    }

    fn open_output(&mut self, user_initiated: bool) {
        self.last_open_attempt = Instant::now();
        // Close the old stream first: some drivers refuse a second stream.
        self.output = None;
        let shared = self.shared.clone();
        let on_error = move |e: rodio::cpal::Error| {
            log::error!("audio stream error: {e}");
            shared.stream_error.store(true, Ordering::Release);
        };
        let result = device::open_output(self.device_pref.as_deref(), self.low_latency, on_error);
        let mut status = self.shared.status.lock().unwrap();
        match result {
            Ok(out) => {
                log::info!("audio output: {} @ {} Hz", out.device_name, out.sample_rate);
                status.device_name = Some(out.device_name.clone());
                status.sample_rate = out.sample_rate;
                status.error = out.fell_back.then(|| {
                    "o dispositivo escolhido não está disponível; usando o padrão do sistema"
                        .to_owned()
                });
                self.output = Some(out);
            }
            Err(e) => {
                log::error!("cannot open audio output: {e}");
                status.device_name = None;
                status.error = Some(e.clone());
                if user_initiated {
                    let _ = self.events.send(EngineEvent::OutputError(e));
                }
            }
        }
        drop(status);
        // Voices on the old stream are gone (their sources were dropped).
        self.voices.clear();
        self.publish_voices();
    }

    fn trigger(&mut self, req: PlayRequest) {
        // Reap first: a voice that ended a moment ago must not count as
        // playing (otherwise "toggle" would stop a sound that is silent).
        self.voices.retain(|v| !v.ctrl.is_finished());
        let audible: Vec<VoiceView> = self
            .voices
            .iter()
            .filter(|v| !v.ctrl.is_stopping())
            .map(|v| VoiceView {
                voice: v.id,
                sound: v.sound,
                protected: v.protected,
            })
            .collect();
        let plan = plan_trigger(&audible, &req, &self.rules);
        for (id, fade) in plan.stop {
            if let Some(v) = self.voices.iter().find(|v| v.id == id) {
                v.ctrl.stop(fade);
            }
        }
        if plan.start
            && let Err(error) = self.start_voice(&req)
        {
            log::warn!("cannot play {}: {error}", req.path.display());
            let _ = self.events.send(EngineEvent::PlaybackFailed {
                sound: req.sound_id,
                error,
            });
        }
        self.publish_voices();
    }

    fn start_voice(&mut self, req: &PlayRequest) -> Result<(), PlaybackError> {
        if self.output.is_none() {
            self.open_output(false);
        }
        let meta = fs::metadata(&req.path).map_err(|_| PlaybackError::Missing)?;
        if !meta.is_file() {
            return Err(PlaybackError::Missing);
        }
        let reader = self.open_reader(&req.path, &meta)?;

        let mut builder = Decoder::builder()
            .with_data(reader)
            .with_byte_len(meta.len())
            .with_seekable(true);
        if let Some(ext) = req.path.extension().and_then(|e| e.to_str()) {
            builder = builder.with_hint(ext);
        }
        let decoder = builder
            .build()
            .map_err(|e| PlaybackError::Decode(e.to_string()))?;

        let output = self.output.as_ref().ok_or(PlaybackError::NoOutput)?;
        let ctrl = VoiceControl::new(req.volume);
        let source = ControlledSource::new(
            decoder,
            ctrl.clone(),
            self.shared.master.clone(),
            self.rules.fade_in,
        );
        output.sink.mixer().add(source);

        self.voices.push(Voice {
            id: self.next_voice,
            sound: req.sound_id,
            protected: req.protected,
            ctrl,
        });
        self.next_voice += 1;
        Ok(())
    }

    fn open_reader(&self, path: &Path, meta: &fs::Metadata) -> Result<MediaReader, PlaybackError> {
        if let Some(bytes) = self.cache.lock().unwrap().get(path, meta) {
            return Ok(MediaReader::Memory(Cursor::new(bytes)));
        }
        if meta.len() <= cache::MAX_CACHED_FILE {
            let bytes = cache::read_all(path).map_err(|_| PlaybackError::Missing)?;
            self.cache
                .lock()
                .unwrap()
                .insert(path.to_path_buf(), bytes.clone(), meta);
            return Ok(MediaReader::Memory(Cursor::new(bytes)));
        }
        let file = File::open(path).map_err(|_| PlaybackError::Missing)?;
        Ok(MediaReader::File(BufReader::with_capacity(
            256 * 1024,
            file,
        )))
    }

    fn publish_voices(&self) {
        *self.shared.voices.lock().unwrap() = self
            .voices
            .iter()
            .map(|v| VoiceRef {
                sound: v.sound,
                ctrl: v.ctrl.clone(),
            })
            .collect();
        (self.notify)();
    }
}

/// Background thread that warms the byte cache so first plays are instant.
fn spawn_preloader(cache: Arc<Mutex<ByteCache>>) -> Sender<Vec<PathBuf>> {
    let (tx, rx) = std::sync::mpsc::channel::<Vec<PathBuf>>();
    std::thread::Builder::new()
        .name("rustpad-preload".into())
        .spawn(move || {
            for batch in rx {
                for path in batch {
                    let Ok(meta) = fs::metadata(&path) else {
                        continue;
                    };
                    if meta.len() > cache::MAX_CACHED_FILE {
                        continue;
                    }
                    {
                        let c = cache.lock().unwrap();
                        if c.contains(&path) {
                            continue;
                        }
                        if !c.has_room_for(meta.len()) {
                            break; // never evict on preload; keep what's hot
                        }
                    }
                    if let Ok(bytes) = cache::read_all(&path) {
                        cache.lock().unwrap().insert(path, bytes, &meta);
                    }
                }
            }
        })
        .expect("spawn preload thread");
    tx
}
