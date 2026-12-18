//! Capture-path audio for quiet/mumbled speech (P1-B), driven by the active mic profile's
//! `AudioPreset` (AirPods HFP, wired wideband, generic).
//!
//! Hooks in Handy files, one line each:
//! * `CaptureSink` (audio_toolkit/audio/sink.rs) owns a [`FrameConditioner`] and runs every
//!   frame through it before the level visualiser, the VAD and live decoding see it.
//! * `create_detector` / `create_capture_vad` (managers/audio.rs) take the Silero threshold
//!   and post-speech hangover from the preset via [`silero_threshold`] / [`hangover_ms`].
//! * `TranscribeAction::stop` (actions.rs) drops dead-air recordings via [`is_dead_air`]
//!   so Bluetooth static never reaches the ASR (which would hallucinate "Thank you.").
//!
//! The preset is published to a process-wide snapshot by [`publish`] whenever SlopFlow
//! settings are loaded or saved, because the capture sink has no `AppHandle`.

use slopflow_core::audio::stream::{StreamConditioner, StreamStats};
use slopflow_core::contracts::AudioPreset;
use slopflow_core::settings::SlopFlowSettings;
use std::sync::RwLock;

/// Active preset; `None` until SlopFlow settings load (Handy's behaviour applies meanwhile).
static PRESET: RwLock<Option<AudioPreset>> = RwLock::new(None);
/// Raw statistics of the last finished recording.
static LAST_STATS: RwLock<Option<StreamStats>> = RwLock::new(None);

/// Make `settings`' active mic preset the one new recordings use.
pub fn publish(settings: &SlopFlowSettings) {
    let preset = *settings.mic.preset(settings.mic.active_profile);
    if let Ok(mut p) = PRESET.write() {
        *p = Some(preset);
    }
}

fn preset() -> Option<AudioPreset> {
    PRESET.read().ok().and_then(|p| *p)
}

/// Per-recording conditioner owned by Handy's `CaptureSink`.
pub struct FrameConditioner {
    chain: Option<StreamConditioner>,
    scratch: Vec<f32>,
}

impl FrameConditioner {
    /// A conditioner for one recording, from the active preset (pass-through without one).
    pub fn for_recording() -> Self {
        if let Ok(mut s) = LAST_STATS.write() {
            *s = None;
        }
        FrameConditioner {
            chain: preset().map(|p| StreamConditioner::new(p.conditioning)),
            scratch: Vec::new(),
        }
    }

    /// The conditioned copy of `frame` (or `frame` itself when conditioning is off).
    pub fn apply<'a>(&'a mut self, frame: &'a [f32]) -> &'a [f32] {
        let Some(chain) = self.chain.as_mut() else {
            return frame;
        };
        self.scratch.clear();
        self.scratch.extend_from_slice(frame);
        chain.process(&mut self.scratch);
        &self.scratch
    }
}

impl Drop for FrameConditioner {
    fn drop(&mut self) {
        if let (Some(chain), Ok(mut s)) = (self.chain.as_ref(), LAST_STATS.write()) {
            *s = Some(chain.stats());
        }
    }
}

/// Silero speech threshold: the preset's (0.25 for AirPods) or Handy's own.
pub fn silero_threshold(handy_default: f32) -> f32 {
    preset().map_or(handy_default, |p| p.vad.threshold.clamp(0.05, 0.95))
}

/// Post-speech hangover for batch recordings: the longer of the preset's and Handy's, so
/// trailed-off word endings survive.
pub fn hangover_ms(handy_default: u64) -> u64 {
    preset().map_or(handy_default, |p| {
        u64::from(p.vad.hangover_ms).max(handy_default)
    })
}

/// The last recording never rose above the preset's `min_utterance_rms_dbfs` (raw level,
/// before any gain): it is dead air or static, not speech.
pub fn is_dead_air() -> bool {
    let (Some(p), Some(stats)) = (preset(), LAST_STATS.read().ok().and_then(|s| *s)) else {
        return false;
    };
    let dead = stats.frames > 0 && stats.max_raw_frame_rms_dbfs < p.vad.min_utterance_rms_dbfs;
    if dead {
        log::info!(
            "SlopFlow: recording discarded as dead air (loudest frame {:.1} dBFS < {:.1})",
            stats.max_raw_frame_rms_dbfs,
            p.vad.min_utterance_rms_dbfs
        );
    }
    dead
}
