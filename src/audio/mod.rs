//! Audio engine: independent of the GUI.
//!
//! ```text
//!  UI thread ─┐                      ┌─> Shared (voices, status, devices)  ──> UI reads
//!  hotkeys  ──┼─ Command (mpsc) ──> engine thread ── mixer.add(source) ──> cpal callback
//!             └──────────────────<── EngineEvent (errors)
//! ```
//!
//! * Decoding happens lazily inside the realtime callback (rodio + symphonia),
//!   so starting a sound costs only opening the decoder.
//! * Encoded file bytes are cached in RAM ([`cache`]) to avoid disk latency.
//! * Volume / fades / stop are lock-free atomics ([`voice`]).

pub mod cache;
pub mod device;
mod engine;
pub mod plan;
pub mod voice;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

pub use device::OutputDevice;
pub use engine::{EngineEvent, OutputStatus, PlaybackError};
pub use plan::PlaybackRules;

use crate::model::{PlayRequest, SoundId};
use engine::{Command, Engine, Shared};

/// Snapshot of one playing voice.
#[derive(Debug, Clone, Copy)]
pub struct PlayingVoice {
    pub sound: SoundId,
    pub position: Duration,
    pub stopping: bool,
}

/// Initial engine configuration.
pub struct EngineConfig {
    pub master_volume: f32,
    pub device: Option<String>,
    pub low_latency: bool,
    pub rules: PlaybackRules,
}

/// Cheap, cloneable handle to the engine thread. All methods are
/// non-blocking (they only enqueue a command or read a short-lived lock).
#[derive(Clone)]
pub struct AudioEngine {
    tx: Sender<Command>,
    shared: Arc<Shared>,
}

impl AudioEngine {
    /// Spawns the engine thread. `notify` is invoked (from the engine thread)
    /// whenever the set of playing voices or the output status changes; the
    /// UI uses it to request a repaint.
    pub fn start(
        config: EngineConfig,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> (Self, Receiver<EngineEvent>) {
        let (tx, rx) = mpsc::channel();
        let (ev_tx, ev_rx) = mpsc::channel();
        let shared = Arc::new(Shared::new(config.master_volume));
        let engine = Engine::new(rx, ev_tx, shared.clone(), Arc::new(notify), config.rules);
        std::thread::Builder::new()
            .name("rustpad-audio".into())
            .spawn(move || engine.run())
            .expect("spawn audio thread");

        let handle = Self { tx, shared };
        handle.send(Command::SetOutput {
            device: config.device,
            low_latency: config.low_latency,
        });
        handle.send(Command::RefreshDevices);
        (handle, ev_rx)
    }

    fn send(&self, cmd: Command) {
        if self.tx.send(cmd).is_err() {
            log::error!("audio engine is not running");
        }
    }

    /// Plays / toggles / restarts a sound according to its retrigger mode.
    pub fn trigger(&self, req: PlayRequest) {
        self.send(Command::Trigger(req));
    }

    pub fn stop_sound(&self, sound: SoundId) {
        self.send(Command::StopSound(sound));
    }

    pub fn stop_all(&self) {
        self.send(Command::StopAll);
    }

    /// Applied immediately (atomic), smoothed in the audio callback.
    pub fn set_master_volume(&self, v: f32) {
        self.shared.master.store(v.clamp(0.0, 1.5));
    }

    pub fn set_sound_volume(&self, sound: SoundId, v: f32) {
        self.send(Command::SetSoundVolume(sound, v));
    }

    pub fn set_rules(&self, rules: PlaybackRules) {
        self.send(Command::SetRules(rules));
    }

    pub fn set_output(&self, device: Option<String>, low_latency: bool) {
        self.send(Command::SetOutput {
            device,
            low_latency,
        });
    }

    pub fn refresh_devices(&self) {
        self.send(Command::RefreshDevices);
    }

    pub fn preload(&self, paths: Vec<PathBuf>) {
        self.send(Command::Preload(paths));
    }

    pub fn shutdown(&self) {
        self.send(Command::Shutdown);
    }

    pub fn playing(&self) -> Vec<PlayingVoice> {
        self.shared
            .voices
            .lock()
            .unwrap()
            .iter()
            .filter(|v| !v.ctrl.is_finished())
            .map(|v| PlayingVoice {
                sound: v.sound,
                position: v.ctrl.position(),
                stopping: v.ctrl.is_stopping(),
            })
            .collect()
    }

    pub fn status(&self) -> OutputStatus {
        self.shared.status.lock().unwrap().clone()
    }

    pub fn devices(&self) -> Vec<OutputDevice> {
        self.shared.devices.lock().unwrap().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::RetriggerMode;

    /// Needs a real output device: `cargo test -- --ignored engine_plays`.
    #[test]
    #[ignore = "requires an audio output device"]
    fn engine_plays_toggles_and_finishes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tone.wav");
        crate::decode::tests::write_test_wav(&path, 44_100, 2, 0.6);

        let (engine, events) = AudioEngine::start(
            EngineConfig {
                master_volume: 0.05,
                device: None,
                low_latency: true,
                rules: PlaybackRules::default(),
            },
            || {},
        );
        let sound = SoundId::new();
        let req = PlayRequest {
            sound_id: sound,
            path: path.clone(),
            volume: 1.0,
            retrigger: RetriggerMode::Toggle,
            protected: false,
        };
        let wait_until = |cond: &dyn Fn() -> bool| {
            let t = std::time::Instant::now();
            while !cond() {
                assert!(
                    t.elapsed() < Duration::from_secs(5),
                    "timeout; status={:?} playing={:?}",
                    engine.status(),
                    engine.playing()
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        wait_until(&|| engine.status().device_name.is_some() || engine.status().error.is_some());
        assert!(
            engine.status().device_name.is_some(),
            "{:?}",
            engine.status()
        );

        // Play -> audible, position advances, then finishes by itself.
        engine.trigger(req.clone());
        wait_until(&|| !engine.playing().is_empty());
        wait_until(&|| {
            engine
                .playing()
                .first()
                .is_some_and(|v| v.position > Duration::from_millis(100))
        });
        wait_until(&|| engine.playing().is_empty());

        // Toggle: second trigger stops it early.
        engine.trigger(req.clone());
        wait_until(&|| !engine.playing().is_empty());
        engine.trigger(req.clone());
        wait_until(&|| engine.playing().is_empty());

        // Missing file -> error event.
        engine.trigger(PlayRequest {
            path: dir.path().join("nope.wav"),
            ..req
        });
        let ev = events.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(
            ev,
            EngineEvent::PlaybackFailed {
                error: PlaybackError::Missing,
                ..
            }
        ));
        engine.shutdown();
    }
}
