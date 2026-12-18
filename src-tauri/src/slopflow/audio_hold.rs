//! AirPods HFP Smart Session Hold / On-Demand (Instant Release) on top of Handy's lazy
//! stream close (P1-B; docs/HANDY_AUDIT.md §3).
//!
//! Handy keeps an on-demand mic stream open for a fixed 30 s after each dictation when
//! `lazy_stream_close` is on. SlopFlow turns that on and makes the delay follow its own
//! settings: for the AirPods (HFP) profile, Smart Session Hold keeps the stream warm for
//! `idle_grace_ms` (default 20 s, so the next dictation skips the 1–2 s SCO handshake) and
//! On-Demand closes it at once (the headset returns to A2DP music quality immediately).
//! Wired/generic mics keep a short fixed hold. `managers/audio.rs` calls [`idle_timeout`]
//! where it used to sleep for its constant.
//!
//! The first-non-zero-PCM readiness cue (overlay arming state and start chime) lives in
//! `audio::wait_for_live_mic`, on Handy's own readiness thread.

use super::SlopFlowState;
use crate::settings::{get_settings, write_settings};
use slopflow_core::contracts::{AirPodsHoldMode, MicProfile};
use std::time::Duration;
use tauri::{AppHandle, Manager};

/// Hold for wired/generic mics: opening them is cheap, but a short hold still saves the
/// device-open cost on quick follow-up dictations.
const NON_HFP_HOLD: Duration = Duration::from_millis(slopflow_core::session::NON_HFP_GRACE_MS);

/// How long to keep the idle stream open after a dictation. Falls back to Handy's own value
/// if SlopFlow state is unavailable.
pub fn idle_timeout(app: &AppHandle, handy_default: Duration) -> Duration {
    let Some(state) = app.try_state::<SlopFlowState>() else {
        return handy_default;
    };
    let mic = state.settings().mic;
    hold_for(mic.active_profile, mic.airpods_hold)
}

fn hold_for(profile: MicProfile, hold: AirPodsHoldMode) -> Duration {
    match (profile, hold) {
        (MicProfile::AirPodsHfp, AirPodsHoldMode::SmartSessionHold { idle_grace_ms }) => {
            Duration::from_millis(u64::from(idle_grace_ms))
        }
        (MicProfile::AirPodsHfp, AirPodsHoldMode::InstantRelease) => Duration::ZERO,
        // Handy's always-on mode keeps the stream open; this only covers a lazy close.
        (_, AirPodsHoldMode::AlwaysOpen) => Duration::from_secs(24 * 3600),
        _ => NON_HFP_HOLD,
    }
}

/// Turn on Handy's `lazy_stream_close` so [`idle_timeout`] governs when the stream closes,
/// and Handy's always-on microphone exactly when the hold mode is "always open". Called at
/// startup and when SlopFlow settings change.
pub fn ensure_lazy_close(app: &AppHandle) {
    let always = app
        .try_state::<SlopFlowState>()
        .is_some_and(|s| matches!(s.settings().mic.airpods_hold, AirPodsHoldMode::AlwaysOpen));
    let mut settings = get_settings(app);
    if !settings.lazy_stream_close || settings.always_on_microphone != always {
        settings.lazy_stream_close = true;
        settings.always_on_microphone = always;
        write_settings(app, settings);
        log::info!("SlopFlow: mic hold set (lazy close on, always open {always})");
        if let Some(manager) =
            app.try_state::<std::sync::Arc<crate::managers::audio::AudioRecordingManager>>()
        {
            let _ = manager.update_mode(if always {
                crate::managers::audio::MicrophoneMode::AlwaysOn
            } else {
                crate::managers::audio::MicrophoneMode::OnDemand
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hold_follows_profile_and_mode() {
        let smart = AirPodsHoldMode::SmartSessionHold {
            idle_grace_ms: 20_000,
        };
        assert_eq!(
            hold_for(MicProfile::AirPodsHfp, smart),
            Duration::from_secs(20)
        );
        assert_eq!(
            hold_for(MicProfile::AirPodsHfp, AirPodsHoldMode::InstantRelease),
            Duration::ZERO
        );
        assert_eq!(hold_for(MicProfile::WiredUsbWideband, smart), NON_HFP_HOLD);
        assert_eq!(
            hold_for(MicProfile::Generic, AirPodsHoldMode::InstantRelease),
            NON_HFP_HOLD
        );
    }
}
