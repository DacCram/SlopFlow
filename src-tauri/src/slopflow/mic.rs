//! Which microphone a dictation opens, and keeping playback on the AirPods.
//!
//! Handy opens either the mic picked in its menu or the Windows default capture device, and
//! forgets the pick after one failed open. On this machine Windows sometimes makes "Steam
//! Streaming Microphone" the default, which records digital silence. [`preferred_microphone`]
//! (one-line hook in `AudioRecordingManager::desired_microphone`) chooses instead with
//! `slopflow_core::audio::mic_choice`: the wired headset when "prefer wired" is on and it is
//! plugged in, the user's pick, the AirPods, the wired headset, any real mic; never a virtual
//! one. The conditioning/VAD preset follows the device actually opened.
//!
//! Opening the AirPods mic (Hands-Free) makes Windows move playback to the speakers, and it
//! does not move it back when the mic closes. [`on_stream_closed`] (hook in
//! `stop_microphone_stream`) polls for the AirPods' stereo endpoint to return and makes it
//! the default again (`slopflow_win::audio_endpoints::OutputGuard`).

use super::SlopFlowState;
use crate::settings::AppSettings;
use slopflow_core::audio::mic_choice::{self, MicChoiceInputs};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// Device to open instead of Handy's own resolution, or `None` to let Handy decide.
pub fn preferred_microphone(app: &AppHandle, handy: &AppSettings) -> Option<String> {
    let state = app.try_state::<SlopFlowState>()?;
    let sf = state.settings();
    let devices = match handy_recorder::list_input_devices() {
        Ok(d) => d,
        Err(e) => {
            log::debug!("SlopFlow: mic list unavailable ({e}); Handy picks the mic");
            return None;
        }
    };
    let names: Vec<&str> = devices.iter().map(|d| d.name.as_str()).collect();
    let inputs = MicChoiceInputs {
        selected: handy.selected_microphone.as_deref(),
        airpods_name: sf
            .mic
            .airpods_endpoint
            .as_ref()
            .map(|e| e.friendly_name.as_str()),
        wired_name: sf
            .mic
            .wired_endpoint
            .as_ref()
            .map(|e| e.friendly_name.as_str()),
        prefer_wired: sf.mic.prefer_wired_for_dictation,
        skip_virtual: sf.mic.skip_virtual_mics,
    };
    let (i, profile) = mic_choice::choose(&names, &inputs)?;
    let name = names[i].to_string();
    if super::audio::publish_profile(&sf, profile) {
        super::audio::reload_vad(app);
    }
    if profile == slopflow_core::contracts::MicProfile::AirPodsHfp && sf.mic.restore_output_device {
        remember_output();
    }
    if handy.selected_microphone.as_deref() != Some(name.as_str()) {
        log::info!("SlopFlow: dictating with \"{name}\" ({profile:?})");
    }
    Some(name)
}

#[cfg(windows)]
static GUARD: Mutex<Option<slopflow_win::audio_endpoints::OutputGuard>> = Mutex::new(None);
/// Bumped on every open so a stale restore poller stops.
static GENERATION: Mutex<u64> = Mutex::new(0);

fn remember_output() {
    #[cfg(windows)]
    {
        use slopflow_win::audio_endpoints::{default_render, OutputGuard};
        if let Ok(mut g) = GENERATION.lock() {
            *g += 1;
        }
        let now = default_render().ok().flatten();
        if let Ok(mut guard) = GUARD.lock() {
            guard
                .get_or_insert_with(OutputGuard::new)
                .on_mic_open(now.as_ref());
        }
    }
}

/// Called after Handy closes the mic stream: put playback back on the AirPods once their
/// stereo endpoint returns (up to 8 s).
pub fn on_stream_closed(_app: &AppHandle) {
    #[cfg(windows)]
    {
        use slopflow_win::audio_endpoints::{
            default_render, list_render, set_default_render, OutputAction,
        };
        let remembering = GUARD
            .lock()
            .ok()
            .is_some_and(|g| g.as_ref().is_some_and(|g| g.remembered().is_some()));
        if !remembering {
            return;
        }
        let generation = GENERATION.lock().map(|g| *g).unwrap_or(0);
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(8);
            while Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(500));
                if GENERATION.lock().map(|g| *g).unwrap_or(0) != generation {
                    return; // a new dictation reopened the mic
                }
                let now = default_render().ok().flatten();
                let all = list_render().unwrap_or_default();
                let action = match GUARD.lock() {
                    Ok(mut g) => match g.as_mut() {
                        Some(g) => g.on_mic_closed_tick(now.as_ref(), &all),
                        None => return,
                    },
                    Err(_) => return,
                };
                match action {
                    OutputAction::Nothing => {
                        let still = GUARD
                            .lock()
                            .ok()
                            .is_some_and(|g| g.as_ref().is_some_and(|g| g.remembered().is_some()));
                        if !still {
                            return;
                        }
                    }
                    OutputAction::GiveUp => return,
                    OutputAction::Restore(id) => {
                        match set_default_render(&id) {
                            Ok(()) => log::info!("SlopFlow: playback moved back to the AirPods"),
                            Err(e) => log::warn!("SlopFlow: could not restore playback: {e}"),
                        }
                        return;
                    }
                }
            }
            if let Ok(mut g) = GUARD.lock() {
                if let Some(g) = g.as_mut() {
                    g.give_up();
                }
            }
            log::info!("SlopFlow: AirPods playback endpoint did not return within 8 s");
        });
    }
}
