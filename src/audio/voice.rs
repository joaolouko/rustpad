//! A single playing instance of a sound ("voice") and its lock-free controls.
//!
//! [`ControlledSource`] wraps a decoder and runs *inside the audio callback*,
//! so it must never block or allocate. The engine and UI threads talk to it
//! only through the atomics in [`VoiceControl`]:
//!
//! * volume changes are smoothed per sample (no zipper noise / clicks),
//! * an optional linear fade-in is applied at the start,
//! * a stop request triggers a linear fade-out that always ends on a frame
//!   boundary, so the mixer never receives a partial frame (which would swap
//!   channels for every following sample).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use rodio::source::SeekError;
use rodio::{ChannelCount, Sample, SampleRate, Source};

/// `f32` stored in an `AtomicU32` (bit pattern), for lock-free sharing.
#[derive(Debug)]
pub struct AtomicF32(AtomicU32);

impl AtomicF32 {
    pub fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }
    pub fn load(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
    pub fn store(&self, v: f32) {
        self.0.store(v.to_bits(), Ordering::Relaxed)
    }
}

/// Shared state between a playing voice and the rest of the application.
#[derive(Debug)]
pub struct VoiceControl {
    volume: AtomicF32,
    stop_requested: AtomicBool,
    stop_fade_ms: AtomicU32,
    finished: AtomicBool,
    frames_played: AtomicU64,
    sample_rate: AtomicU32,
}

impl VoiceControl {
    pub fn new(volume: f32) -> Arc<Self> {
        Arc::new(Self {
            volume: AtomicF32::new(volume),
            stop_requested: AtomicBool::new(false),
            stop_fade_ms: AtomicU32::new(0),
            finished: AtomicBool::new(false),
            frames_played: AtomicU64::new(0),
            sample_rate: AtomicU32::new(0),
        })
    }

    pub fn set_volume(&self, v: f32) {
        self.volume.store(v.max(0.0));
    }

    /// Asks the voice to fade out over `fade` and then end.
    pub fn stop(&self, fade: Duration) {
        self.stop_fade_ms.store(
            fade.as_millis().min(u32::MAX as u128) as u32,
            Ordering::Relaxed,
        );
        self.stop_requested.store(true, Ordering::Release);
    }

    pub fn is_stopping(&self) -> bool {
        self.stop_requested.load(Ordering::Acquire)
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }

    /// Playback position of the voice.
    pub fn position(&self) -> Duration {
        let sr = self.sample_rate.load(Ordering::Relaxed);
        if sr == 0 {
            return Duration::ZERO;
        }
        Duration::from_secs_f64(self.frames_played.load(Ordering::Relaxed) as f64 / sr as f64)
    }
}

/// How often (in samples) the source re-reads the shared atomics.
const CONTROL_INTERVAL: u32 = 64;
/// Time constant for volume smoothing.
const SMOOTHING_MS: f32 = 8.0;

/// Source wrapper applying volume, master volume, fades and stop control.
pub struct ControlledSource<S: Source> {
    inner: S,
    ctrl: Arc<VoiceControl>,
    master: Arc<AtomicF32>,

    gain: f32,
    target: f32,
    smoothing: f32,

    fade_in_total: u64,
    fade_in_pos: u64,
    /// `(remaining, total)` samples of the fade-out, once stopping.
    fade_out: Option<(u64, u64)>,

    since_control: u32,
    samples: u64,
    done: bool,
}

impl<S: Source> ControlledSource<S> {
    pub fn new(
        inner: S,
        ctrl: Arc<VoiceControl>,
        master: Arc<AtomicF32>,
        fade_in: Duration,
    ) -> Self {
        let channels = inner.channels().get() as u64;
        let rate = inner.sample_rate().get();
        ctrl.sample_rate.store(rate, Ordering::Relaxed);
        let target = ctrl.volume.load() * master.load();
        let fade_in_total = (fade_in.as_secs_f64() * rate as f64) as u64 * channels;
        // One-pole smoothing coefficient for ~SMOOTHING_MS at this rate.
        let smoothing =
            1.0 - (-1.0 / (SMOOTHING_MS / 1000.0 * rate as f32 * channels as f32)).exp();
        Self {
            inner,
            ctrl,
            master,
            gain: target,
            target,
            smoothing,
            fade_in_total,
            fade_in_pos: 0,
            fade_out: None,
            since_control: 0,
            samples: 0,
            done: false,
        }
    }

    fn channels_u64(&self) -> u64 {
        self.inner.channels().get() as u64
    }

    fn finish(&mut self) {
        self.done = true;
        let frames = self.samples / self.channels_u64();
        self.ctrl.frames_played.store(frames, Ordering::Relaxed);
        self.ctrl.finished.store(true, Ordering::Release);
    }

    /// Reads the shared controls. Only called on frame boundaries so a
    /// fade-out always covers whole frames.
    fn poll_controls(&mut self) {
        self.target = self.ctrl.volume.load() * self.master.load();
        let frames = self.samples / self.channels_u64();
        self.ctrl.frames_played.store(frames, Ordering::Relaxed);

        if self.fade_out.is_none() && self.ctrl.stop_requested.load(Ordering::Acquire) {
            let ms = self.ctrl.stop_fade_ms.load(Ordering::Relaxed) as u64;
            let rate = self.inner.sample_rate().get() as u64;
            let total = (ms * rate / 1000) * self.channels_u64();
            self.fade_out = Some((total, total.max(1)));
        }
    }
}

impl<S: Source> Iterator for ControlledSource<S> {
    type Item = Sample;

    #[inline]
    fn next(&mut self) -> Option<Sample> {
        if self.done {
            return None;
        }
        let at_frame_boundary = self.samples.is_multiple_of(self.channels_u64());
        if at_frame_boundary {
            if self.since_control >= CONTROL_INTERVAL || self.samples == 0 {
                self.since_control = 0;
                self.poll_controls();
            }
            if let Some((0, _)) = self.fade_out {
                self.finish();
                return None;
            }
        }
        self.since_control += 1;

        let Some(sample) = self.inner.next() else {
            self.finish();
            return None;
        };
        self.samples += 1;

        self.gain += (self.target - self.gain) * self.smoothing;
        let mut g = self.gain;

        if self.fade_in_pos < self.fade_in_total {
            g *= self.fade_in_pos as f32 / self.fade_in_total as f32;
            self.fade_in_pos += 1;
        }
        if let Some((remaining, total)) = &mut self.fade_out {
            g *= *remaining as f32 / *total as f32;
            *remaining = remaining.saturating_sub(1);
        }
        Some(sample * g)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        if self.done {
            return (0, Some(0));
        }
        (0, self.inner.size_hint().1)
    }
}

impl<S: Source> Source for ControlledSource<S> {
    fn current_span_len(&self) -> Option<usize> {
        if self.done {
            return Some(0);
        }
        match (self.inner.current_span_len(), self.fade_out) {
            (Some(n), Some((rem, _))) => Some(n.min(rem as usize)),
            (None, Some((rem, _))) => Some(rem as usize),
            (n, None) => n,
        }
    }

    fn channels(&self) -> ChannelCount {
        self.inner.channels()
    }

    fn sample_rate(&self) -> SampleRate {
        self.inner.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        self.inner.try_seek(pos)
    }
}

impl<S: Source> Drop for ControlledSource<S> {
    /// The mixer drops sources when the device is closed; make sure the
    /// engine sees the voice as finished in that case too.
    fn drop(&mut self) {
        self.ctrl.finished.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::buffer::SamplesBuffer;
    use std::num::NonZero;

    fn ones(channels: u16, rate: u32, frames: usize) -> SamplesBuffer {
        SamplesBuffer::new(
            NonZero::new(channels).unwrap(),
            NonZero::new(rate).unwrap(),
            vec![1.0; frames * channels as usize],
        )
    }

    fn master(v: f32) -> Arc<AtomicF32> {
        Arc::new(AtomicF32::new(v))
    }

    #[test]
    fn applies_volume_and_master() {
        let ctrl = VoiceControl::new(0.5);
        let src = ControlledSource::new(
            ones(1, 1000, 100),
            ctrl.clone(),
            master(0.5),
            Duration::ZERO,
        );
        let out: Vec<f32> = src.collect();
        assert_eq!(out.len(), 100);
        assert!(out.iter().all(|s| (s - 0.25).abs() < 1e-4));
        assert!(ctrl.is_finished());
        assert_eq!(ctrl.position(), Duration::from_millis(100));
    }

    #[test]
    fn fade_in_ramps_up_linearly() {
        let ctrl = VoiceControl::new(1.0);
        let src = ControlledSource::new(
            ones(1, 1000, 200),
            ctrl,
            master(1.0),
            Duration::from_millis(100),
        );
        let out: Vec<f32> = src.collect();
        assert_eq!(out[0], 0.0);
        assert!((out[50] - 0.5).abs() < 0.02);
        assert!((out[150] - 1.0).abs() < 1e-4);
    }

    #[test]
    fn stop_fades_out_and_ends_on_frame_boundary() {
        let ctrl = VoiceControl::new(1.0);
        let mut src = ControlledSource::new(
            ones(2, 1000, 10_000),
            ctrl.clone(),
            master(1.0),
            Duration::ZERO,
        );
        // Consume an odd number of samples so the stop arrives mid-frame.
        for _ in 0..101 {
            src.next();
        }
        ctrl.stop(Duration::from_millis(50));
        let rest: Vec<f32> = src.by_ref().collect();
        let total = 101 + rest.len();
        assert_eq!(total % 2, 0, "must end on a frame boundary");
        // ~50 ms of stereo fade (+ up to one control interval of latency).
        assert!(
            rest.len() <= 100 + 64 + 2 && rest.len() >= 100,
            "len {}",
            rest.len()
        );
        assert!(rest.last().unwrap().abs() < 0.05);
        assert!(ctrl.is_finished());
    }

    #[test]
    fn immediate_stop_ends_quickly() {
        let ctrl = VoiceControl::new(1.0);
        let mut src = ControlledSource::new(
            ones(1, 1000, 10_000),
            ctrl.clone(),
            master(1.0),
            Duration::ZERO,
        );
        src.next();
        ctrl.stop(Duration::ZERO);
        let rest = src.by_ref().count();
        assert!(rest <= CONTROL_INTERVAL as usize);
        assert!(ctrl.is_finished());
    }

    #[test]
    fn volume_change_is_smoothed() {
        let ctrl = VoiceControl::new(1.0);
        let mut src = ControlledSource::new(
            ones(1, 48_000, 48_000),
            ctrl.clone(),
            master(1.0),
            Duration::ZERO,
        );
        for _ in 0..64 {
            src.next();
        }
        ctrl.set_volume(0.0);
        let out: Vec<f32> = src.by_ref().take(2000).collect();
        // No instantaneous jump to 0, but converges well within 40 ms.
        assert!(out[0] > 0.9);
        assert!(*out.last().unwrap() < 0.01);
    }
}
