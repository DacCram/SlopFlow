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
//! * `TranscribeAction::start` (actions.rs) calls [`wait_for_live_mic`] between Handy's
//!   first-chunk readiness and its "recording ready" overlay cue + start chime. Over AirPods
//!   HFP the first chunks are digital silence while the SCO link comes up, so Handy's cue
//!   would say "speak now" before the mic hears anything; the overlay stays in its arming
//!   state until real PCM arrives instead.
//!
//! The preset is published to a process-wide snapshot by [`publish`] whenever SlopFlow
//! settings are loaded or saved, because the capture sink has no `AppHandle`.

use slopflow_core::audio::stream::{StreamConditioner, StreamStats};
use slopflow_core::contracts::{AudioPreset, MicProfile};
use slopflow_core::settings::SlopFlowSettings;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};

/// Active preset; `None` until SlopFlow settings load (Handy's behaviour applies meanwhile).
static PRESET: RwLock<Option<AudioPreset>> = RwLock::new(None);
/// Profile of the active preset.
static PROFILE: RwLock<Option<MicProfile>> = RwLock::new(None);
/// Raw statistics of the last finished recording.
static LAST_STATS: RwLock<Option<StreamStats>> = RwLock::new(None);

/// Most the "recording ready" cue waits for real audio. The AirPods SCO handshake takes
/// 1–2 s; past this the cue goes ahead (and the dead-air check catches a silent recording).
const LIVE_MIC_CAP: Duration = Duration::from_secs(4);

/// The current recording has delivered a non-zero sample (lock-free fast path for frames).
static LIVE: AtomicBool = AtomicBool::new(false);
/// Start of the current recording, and whether real audio has arrived (for the waiter).
static LIVE_STATE: Mutex<(Option<Instant>, bool)> = Mutex::new((None, false));
static LIVE_CV: Condvar = Condvar::new();
/// Recording start -> first non-zero sample of the last recording that had one, ms
/// (`u32::MAX` = none yet).
static LAST_READY_MS: AtomicU32 = AtomicU32::new(u32::MAX);

fn begin_recording() {
    LIVE.store(false, Ordering::Release);
    if let Ok(mut st) = LIVE_STATE.lock() {
        *st = (Some(Instant::now()), false);
    }
}

fn mark_live() {
    if LIVE.swap(true, Ordering::AcqRel) {
        return;
    }
    if let Ok(mut st) = LIVE_STATE.lock() {
        if let Some(start) = st.0 {
            let ms = start.elapsed().as_millis().min(u128::from(u32::MAX - 1)) as u32;
            LAST_READY_MS.store(ms, Ordering::Release);
        }
        st.1 = true;
    }
    LIVE_CV.notify_all();
}

/// Block (on Handy's readiness thread) until the current recording has delivered real audio,
/// for the AirPods (HFP) profile only and at most [`LIVE_MIC_CAP`]. Other mics return at once:
/// a wired mic's first chunk is already live, and a muted one should not delay the cue.
pub fn wait_for_live_mic() {
    if PROFILE.read().ok().and_then(|p| *p) != Some(MicProfile::AirPodsHfp) {
        return;
    }
    let Ok(st) = LIVE_STATE.lock() else {
        return;
    };
    let waited = LIVE_CV.wait_timeout_while(st, LIVE_MIC_CAP, |st| !st.1);
    match waited {
        Ok((_, t)) if t.timed_out() => log::info!(
            "SlopFlow: no real audio {} ms after the recording started; signalling ready anyway",
            LIVE_MIC_CAP.as_millis()
        ),
        Ok(_) => log::debug!(
            "SlopFlow: mic live {} ms after the recording started",
            LAST_READY_MS.load(Ordering::Acquire)
        ),
        Err(_) => {}
    }
}

/// Recording start -> first real audio of the last recording, ms (diagnostics).
pub fn last_ready_ms() -> Option<u32> {
    Some(LAST_READY_MS.load(Ordering::Acquire)).filter(|&ms| ms != u32::MAX)
}

/// Make `settings`' active mic preset the one new recordings use. Returns true when the
/// Silero threshold or hangover changed from an earlier preset: Handy reads those only when
/// it builds the detector, so the caller must rebuild it ([`reload_vad`]).
pub fn publish(settings: &SlopFlowSettings) -> bool {
    publish_profile(settings, settings.mic.active_profile)
}

/// As [`publish`], for the profile of the device actually being opened (`mic::preferred_microphone`).
pub fn publish_profile(settings: &SlopFlowSettings, profile: MicProfile) -> bool {
    let preset = *settings.mic.preset(profile);
    let Ok(mut p) = PRESET.write() else {
        return false;
    };
    let changed = p.is_some_and(|old| {
        old.vad.threshold != preset.vad.threshold || old.vad.hangover_ms != preset.vad.hangover_ms
    });
    *p = Some(preset);
    if let Ok(mut current) = PROFILE.write() {
        *current = Some(profile);
    }
    changed
}

/// Rebuild Handy's capture VAD so a new preset threshold/hangover applies without a restart.
/// Handy refuses while a recording runs, so this retries in the background until it is idle.
pub fn reload_vad(app: &tauri::AppHandle) {
    use tauri::Manager;
    let Some(manager) = app
        .try_state::<std::sync::Arc<crate::managers::audio::AudioRecordingManager>>()
        .map(|m| m.inner().clone())
    else {
        return;
    };
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("slopflow-vad-reload".into())
        .spawn(move || {
            const ATTEMPTS: u32 = 30;
            for attempt in 1..=ATTEMPTS {
                let backend = crate::settings::get_settings(&app).vad_backend;
                match manager.update_vad_backend(backend) {
                    Ok(()) => {
                        log::info!(
                            "SlopFlow: VAD rebuilt for the new mic preset (threshold {:.2})",
                            silero_threshold(0.0)
                        );
                        return;
                    }
                    Err(e) if attempt < ATTEMPTS => {
                        log::debug!("SlopFlow: VAD reload deferred ({e}); retrying");
                        std::thread::sleep(std::time::Duration::from_secs(2));
                    }
                    Err(e) => log::warn!("SlopFlow: VAD reload failed: {e}"),
                }
            }
        });
    if let Err(e) = spawned {
        log::warn!("SlopFlow: VAD reload thread failed to start: {e}");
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
        begin_recording();
        FrameConditioner {
            chain: preset().map(|p| StreamConditioner::new(p.conditioning)),
            scratch: Vec::new(),
        }
    }

    /// The conditioned copy of `frame` (or `frame` itself when conditioning is off).
    pub fn apply<'a>(&'a mut self, frame: &'a [f32]) -> &'a [f32] {
        if !LIVE.load(Ordering::Relaxed) && frame.iter().any(|&s| s != 0.0) {
            mark_live();
        }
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
