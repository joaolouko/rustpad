//! Pure decision logic for "the user triggered sound X".
//!
//! Kept separate from the engine thread so the rules (toggle / restart /
//! overlap, exclusive playback, protected sounds) are unit tested without
//! an audio device.

use std::time::Duration;

use crate::model::{PlayRequest, RetriggerMode, SoundId};

/// Minimal view of a running voice needed to decide what to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceView {
    pub voice: u64,
    pub sound: SoundId,
    pub protected: bool,
}

/// Global playback rules, configured in the settings screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackRules {
    /// When `false`, starting a sound stops every other non-protected sound.
    pub allow_simultaneous: bool,
    pub fade_in: Duration,
    pub fade_out: Duration,
}

impl Default for PlaybackRules {
    fn default() -> Self {
        Self {
            allow_simultaneous: true,
            fade_in: Duration::ZERO,
            fade_out: Duration::from_millis(30),
        }
    }
}

/// Short anti-click fade used when a sound is cut by a restart.
pub const RESTART_FADE: Duration = Duration::from_millis(15);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerPlan {
    /// Voices to stop, each with its fade-out length.
    pub stop: Vec<(u64, Duration)>,
    /// Whether a new voice must be started.
    pub start: bool,
}

/// Decides how to react to `req` given the currently audible voices
/// (voices already fading out must not be included).
pub fn plan_trigger(active: &[VoiceView], req: &PlayRequest, rules: &PlaybackRules) -> TriggerPlan {
    let own: Vec<u64> = active
        .iter()
        .filter(|v| v.sound == req.sound_id)
        .map(|v| v.voice)
        .collect();

    let mut plan = TriggerPlan {
        stop: Vec::new(),
        start: true,
    };

    if !own.is_empty() {
        match req.retrigger {
            RetriggerMode::Toggle => {
                plan.stop = own.into_iter().map(|v| (v, rules.fade_out)).collect();
                plan.start = false;
                return plan;
            }
            RetriggerMode::Restart => {
                let fade = rules.fade_out.min(RESTART_FADE);
                plan.stop.extend(own.into_iter().map(|v| (v, fade)));
            }
            RetriggerMode::Overlap => {}
        }
    }

    if !rules.allow_simultaneous {
        plan.stop.extend(
            active
                .iter()
                .filter(|v| v.sound != req.sound_id && !v.protected)
                .map(|v| (v.voice, rules.fade_out)),
        );
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(sound: SoundId, mode: RetriggerMode) -> PlayRequest {
        PlayRequest {
            sound_id: sound,
            path: "x.wav".into(),
            volume: 1.0,
            retrigger: mode,
            protected: false,
        }
    }

    fn v(voice: u64, sound: SoundId, protected: bool) -> VoiceView {
        VoiceView {
            voice,
            sound,
            protected,
        }
    }

    #[test]
    fn starts_when_idle() {
        let p = plan_trigger(
            &[],
            &req(SoundId::new(), RetriggerMode::Toggle),
            &PlaybackRules::default(),
        );
        assert!(p.start && p.stop.is_empty());
    }

    #[test]
    fn toggle_stops_running_instance() {
        let a = SoundId::new();
        let rules = PlaybackRules::default();
        let p = plan_trigger(&[v(1, a, false)], &req(a, RetriggerMode::Toggle), &rules);
        assert!(!p.start);
        assert_eq!(p.stop, vec![(1, rules.fade_out)]);
    }

    #[test]
    fn restart_stops_and_starts() {
        let a = SoundId::new();
        let p = plan_trigger(
            &[v(1, a, false)],
            &req(a, RetriggerMode::Restart),
            &PlaybackRules::default(),
        );
        assert!(p.start);
        assert_eq!(p.stop, vec![(1, RESTART_FADE)]);
    }

    #[test]
    fn overlap_keeps_running_instance() {
        let a = SoundId::new();
        let p = plan_trigger(
            &[v(1, a, false)],
            &req(a, RetriggerMode::Overlap),
            &PlaybackRules::default(),
        );
        assert!(p.start && p.stop.is_empty());
    }

    #[test]
    fn exclusive_mode_stops_others_except_protected() {
        let (a, b, c) = (SoundId::new(), SoundId::new(), SoundId::new());
        let rules = PlaybackRules {
            allow_simultaneous: false,
            ..Default::default()
        };
        let p = plan_trigger(
            &[v(1, b, false), v(2, c, true)],
            &req(a, RetriggerMode::Toggle),
            &rules,
        );
        assert!(p.start);
        assert_eq!(p.stop, vec![(1, rules.fade_out)]);
    }

    #[test]
    fn simultaneous_mode_leaves_others_alone() {
        let (a, b) = (SoundId::new(), SoundId::new());
        let p = plan_trigger(
            &[v(1, b, false)],
            &req(a, RetriggerMode::Toggle),
            &PlaybackRules::default(),
        );
        assert!(p.start && p.stop.is_empty());
    }
}
