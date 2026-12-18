//! Tauri commands (frozen names, see AGENTS.md "IPC"): slopflow_get_settings,
//! slopflow_set_settings, slopflow_get_diagnostics, slopflow_list_mics,
//! slopflow_set_mic_profile, slopflow_set_quality_mode, slopflow_record_test,
//! slopflow_learning_* (P2), slopflow_train_* (P3). Events: slopflow://overlay-state,
//! slopflow://level, slopflow://mode-changed, slopflow://withheld.
//!
//! These are registered through [`wrap_invoke_handler`], not tauri-specta, so the generated
//! `src/bindings.ts` stays byte-identical to upstream Handy's; the frontend uses the
//! hand-mirrored types in `src/slopflow/types.ts`.

use super::{SlopFlowRuntime, SlopFlowState};
use slopflow_core::contracts::{
    Diagnostics, EndpointIdentity, MicProfile, MicStatus, CONTRACT_VERSION,
};
use slopflow_core::settings::SlopFlowSettings;
use tauri::ipc::Invoke;
use tauri::{AppHandle, Manager, State, Wry};

/// Prefix that routes an IPC call to SlopFlow's handler instead of Handy's.
const PREFIX: &str = "slopflow_";

/// Route `slopflow_*` commands to SlopFlow and everything else to Handy's specta handler.
pub fn wrap_invoke_handler<H>(handy: H) -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static
where
    H: Fn(Invoke<Wry>) -> bool + Send + Sync + 'static,
{
    // The fn-pointer type gives the macro's closure its runtime (`Wry`); nothing is captured.
    let slopflow: fn(Invoke<Wry>) -> bool = tauri::generate_handler![
        slopflow_get_settings,
        slopflow_set_settings,
        slopflow_get_diagnostics,
        slopflow_list_mics,
        slopflow_set_mic_profile,
    ];
    move |invoke: Invoke<Wry>| {
        if invoke.message.command().starts_with(PREFIX) {
            slopflow(invoke)
        } else {
            handy(invoke)
        }
    }
}

#[tauri::command]
pub fn slopflow_get_settings(state: State<'_, SlopFlowState>) -> SlopFlowSettings {
    state.settings()
}

/// Replace the settings and persist them atomically. Returns what was stored.
#[tauri::command]
pub fn slopflow_set_settings(
    state: State<'_, SlopFlowState>,
    settings: SlopFlowSettings,
) -> Result<SlopFlowSettings, String> {
    let paths = state
        .paths
        .as_ref()
        .ok_or_else(|| "no SlopFlow config directory; settings not saved".to_string())?;
    settings
        .save(&paths.settings_file())
        .map_err(|e| format!("saving SlopFlow settings failed: {e}"))?;
    *state
        .settings
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = settings.clone();
    super::audio::publish(&settings);
    Ok(settings)
}

/// Snapshot for the diagnostics page. Fields are filled in as their subsystems are wired
/// (mic session P1-B, modes/VRAM P1-C, hook P1-A); until then they report defaults.
#[tauri::command]
pub fn slopflow_get_diagnostics(app: AppHandle, state: State<'_, SlopFlowState>) -> Diagnostics {
    let settings = state.settings();
    let hook_active = app
        .try_state::<SlopFlowRuntime>()
        .is_some_and(|runtime| runtime.hook_active());
    Diagnostics {
        contract_version: CONTRACT_VERSION,
        mode: settings.quality.mode,
        mic: MicStatus {
            profile: settings.mic.active_profile,
            ..Default::default()
        },
        hook_active,
        ..Default::default()
    }
}

/// Capture endpoints with Bluetooth/HFP classification (empty on non-Windows).
#[tauri::command]
pub fn slopflow_list_mics() -> Result<Vec<EndpointIdentity>, String> {
    #[cfg(windows)]
    {
        slopflow_win::audio_endpoints::list_capture().map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        Ok(Vec::new())
    }
}

/// Switch the active mic profile (AirPods HFP / wired wideband / generic) and persist it.
#[tauri::command]
pub fn slopflow_set_mic_profile(
    state: State<'_, SlopFlowState>,
    profile: MicProfile,
) -> Result<SlopFlowSettings, String> {
    let mut settings = state.settings();
    settings.mic.active_profile = profile;
    slopflow_set_settings(state, settings)
}
