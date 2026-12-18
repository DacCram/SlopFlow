//! Tauri commands (frozen names, see AGENTS.md "IPC"): slopflow_get_settings,
//! slopflow_set_settings, slopflow_get_diagnostics, slopflow_list_mics,
//! slopflow_set_mic_profile, slopflow_set_quality_mode, slopflow_record_test,
//! slopflow_learning_* (P2), slopflow_train_* (P3). Events: slopflow://overlay-state,
//! slopflow://level, slopflow://mode-changed, slopflow://withheld.
//!
//! These are registered through [`wrap_invoke_handler`], not tauri-specta, so the generated
//! `src/bindings.ts` stays byte-identical to upstream Handy's; the frontend uses the
//! hand-mirrored types in `src/slopflow/types.ts`.

use super::learn::with_store;
use super::{SlopFlowRuntime, SlopFlowState};
use slopflow_core::contracts::{
    AppProfile, ConfusionPair, Diagnostics, DictationContext, DictationRecord, EndpointIdentity,
    MicProfile, MicStatus, ModePlan, QualityMode, CONTRACT_VERSION,
};
use slopflow_core::learning;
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
        slopflow_get_usage_stats,
        slopflow_list_mics,
        slopflow_set_mic_profile,
        slopflow_set_quality_mode,
        slopflow_llm_status,
        slopflow_llm_download,
        slopflow_train_status,
        slopflow_train_promote,
        slopflow_train_rollback,
        slopflow_builtin_profiles,
        slopflow_learning_list_dictations,
        slopflow_learning_verify,
        slopflow_learning_list_confusions,
        slopflow_learning_approve_confusion,
        slopflow_learning_delete_confusion,
        slopflow_learning_purge,
        slopflow_learning_export,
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
    app: AppHandle,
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
    if super::audio::publish(&settings) {
        super::audio::reload_vad(&app);
    }
    super::audio_hold::ensure_lazy_close(&app);
    // Quality mode, VRAM cap, model choices or auto-gaming may have changed.
    let _ = super::modes::replan(&app);
    Ok(settings)
}

/// Dictation totals for the home page, from Handy's history (`history.db`). Recording
/// lengths come from the WAV sizes (16 kHz mono 16-bit).
#[tauri::command]
pub async fn slopflow_get_usage_stats(
    app: AppHandle,
) -> Result<slopflow_core::contracts::UsageStats, String> {
    use chrono::{Local, TimeZone};
    use slopflow_core::stats::{compute, word_count, Dictation};
    let hm = app
        .try_state::<std::sync::Arc<crate::managers::history::HistoryManager>>()
        .ok_or("history not ready")?
        .inner()
        .clone();
    tauri::async_runtime::spawn_blocking(move || {
        let recordings = hm.recordings_dir().to_path_buf();
        let db = recordings
            .parent()
            .ok_or("no app data dir")?
            .join("history.db");
        let conn =
            rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT file_name, timestamp, transcription_text, post_processed_text \
                 FROM transcription_history WHERE source_name IS NULL",
            )
            .map_err(|e| e.to_string())?;
        let day_of = |ts: i64| -> i64 {
            Local
                .timestamp_opt(ts, 0)
                .single()
                .map(|t| {
                    t.date_naive()
                        .signed_duration_since(chrono::NaiveDate::default())
                        .num_days()
                })
                .unwrap_or(0)
        };
        let rows: Vec<Dictation> = stmt
            .query_map([], |r| {
                let file: String = r.get(0)?;
                let ts: i64 = r.get(1)?;
                let raw: String = r.get(2)?;
                let processed: Option<String> = r.get(3)?;
                Ok((file, ts, processed.unwrap_or(raw)))
            })
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .map(|(file, ts, text)| Dictation {
                day: day_of(ts),
                words: word_count(&text),
                seconds: std::fs::metadata(recordings.join(&file))
                    .ok()
                    .map(|m| m.len().saturating_sub(44) as f32 / 32_000.0),
            })
            .collect();
        let today = day_of(chrono::Utc::now().timestamp());
        Ok(compute(&rows, today))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Snapshot for the diagnostics page. Fields are filled in as their subsystems are wired
/// (mic session P1-B, modes/VRAM P1-C, hook P1-A); until then they report defaults.
#[tauri::command]
pub fn slopflow_get_diagnostics(app: AppHandle, state: State<'_, SlopFlowState>) -> Diagnostics {
    let settings = state.settings();
    let hook_active = app
        .try_state::<SlopFlowRuntime>()
        .is_some_and(|runtime| runtime.hook_active());
    let (plan, warnings, _) = super::modes::snapshot();
    Diagnostics {
        contract_version: CONTRACT_VERSION,
        mode: settings.quality.mode,
        asr_accelerator: plan.as_ref().map(|p| p.asr_accelerator),
        plan,
        warnings,
        vram: super::modes::vram_snapshot(),
        mic: MicStatus {
            profile: settings.mic.active_profile,
            last_ready_ms: super::audio::last_ready_ms(),
            ..Default::default()
        },
        llm_running: super::llm::is_running(),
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
    app: AppHandle,
    state: State<'_, SlopFlowState>,
    profile: MicProfile,
) -> Result<SlopFlowSettings, String> {
    let mut settings = state.settings();
    settings.mic.active_profile = profile;
    slopflow_set_settings(app, state, settings)
}

/// Switch Balanced / Max Quality / Gaming, persist it and return the plan now in force
/// (which may be a fallback, e.g. Max Quality without enough free VRAM).
#[tauri::command]
pub fn slopflow_set_quality_mode(
    app: AppHandle,
    state: State<'_, SlopFlowState>,
    mode: QualityMode,
) -> Result<ModePlan, String> {
    let mut settings = state.settings();
    settings.quality.mode = mode;
    slopflow_set_settings(app.clone(), state, settings)?;
    super::modes::current_plan(&app).ok_or_else(|| "no mode plan".to_string())
}

/// Cleanup-LLM files and process state for the settings page.
#[tauri::command]
pub fn slopflow_llm_status(app: AppHandle) -> super::llm::LlmStatus {
    super::llm::status(&app)
}

/// Download and verify the llama.cpp runtime and a cleanup model (`modelId`, else the
/// current plan's). Progress arrives on `slopflow://llm-download`.
#[tauri::command]
pub async fn slopflow_llm_download(
    app: AppHandle,
    model_id: Option<String>,
) -> Result<super::llm::LlmStatus, String> {
    super::llm::download(app, model_id).await
}

/// Personal cleanup-model adapters: trainer folder, venv presence, registry.
#[tauri::command]
pub fn slopflow_train_status(app: AppHandle) -> Result<super::training::TrainStatus, String> {
    super::training::status(&app)
}

/// Activate a gate-approved adapter.
#[tauri::command]
pub fn slopflow_train_promote(
    app: AppHandle,
    id: String,
) -> Result<super::training::TrainStatus, String> {
    super::training::promote(&app, &id)
}

/// One-click rollback to the previous adapter (or the stock model).
#[tauri::command]
pub fn slopflow_train_rollback(app: AppHandle) -> Result<super::training::TrainStatus, String> {
    super::training::rollback(&app)
}

/// Built-in app profiles (read-only in the UI; user profiles live in settings).
#[tauri::command]
pub fn slopflow_builtin_profiles() -> Vec<AppProfile> {
    slopflow_core::profiles::builtin_profiles()
}

fn store_err(e: impl std::fmt::Display) -> String {
    format!("learning store: {e}")
}

/// Run `f` against the learning store, or fail with a readable error.
fn learning_call<R>(
    app: &AppHandle,
    f: impl FnOnce(&learning::LearningStore) -> Result<R, learning::LearningError>,
) -> Result<R, String> {
    with_store(app, f)
        .ok_or_else(|| "learning store unavailable".to_string())?
        .map_err(store_err)
}

/// Stored dictations, newest first.
#[tauri::command]
pub fn slopflow_learning_list_dictations(
    app: AppHandle,
    limit: usize,
    offset: usize,
) -> Result<Vec<DictationRecord>, String> {
    learning_call(&app, |s| s.list_dictations(limit.min(500), offset))
}

/// Set a dictation's verified text by hand; a corrected text teaches the confusion store
/// exactly like an observed edit.
#[tauri::command]
pub fn slopflow_learning_verify(
    app: AppHandle,
    state: State<'_, SlopFlowState>,
    id: i64,
    text: String,
) -> Result<DictationRecord, String> {
    let learning_on = {
        let s = state.settings();
        s.learning.enabled && !s.learning.paused
    };
    learning_call(&app, |s| {
        let record = s.get_dictation(id)?.ok_or_else(|| {
            learning::LearningError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("dictation {id} not found"),
            ))
        })?;
        s.set_verified(id, &text)?;
        if learning_on && text.trim() != record.pasted.trim() {
            let ctx = DictationContext {
                process_name: record.process_name.clone(),
                window_title: record.window_title.clone(),
                app_category: record.category,
                ..Default::default()
            };
            learning::learn_from_edit(s, &ctx, &record.pasted, &text, super::pipeline::now_ms())?;
        }
        Ok(s.get_dictation(id)?.unwrap_or(record))
    })
}

#[tauri::command]
pub fn slopflow_learning_list_confusions(app: AppHandle) -> Result<Vec<ConfusionPair>, String> {
    learning_call(&app, |s| s.list_confusions())
}

#[tauri::command]
pub fn slopflow_learning_approve_confusion(
    app: AppHandle,
    id: i64,
    approved: bool,
) -> Result<(), String> {
    learning_call(&app, |s| s.approve_confusion(id, approved).map(|_| ()))
}

#[tauri::command]
pub fn slopflow_learning_delete_confusion(app: AppHandle, id: i64) -> Result<(), String> {
    learning_call(&app, |s| s.delete_confusion(id).map(|_| ()))
}

#[derive(serde::Serialize)]
pub struct PurgeResult {
    deleted: usize,
}

/// Delete stored dictations (and their clips) older than `older_than_days`, or everything
/// (dictations and learned corrections) when it is `null`.
#[tauri::command]
pub fn slopflow_learning_purge(
    app: AppHandle,
    state: State<'_, SlopFlowState>,
    older_than_days: Option<u32>,
) -> Result<PurgeResult, String> {
    let report = learning_call(&app, |s| match older_than_days {
        Some(days) => s.purge_older_than(days.max(1), super::pipeline::now_ms()),
        None => s.purge_all(),
    })?;
    if let Some(paths) = state.paths.as_ref() {
        let clips = paths.clips_dir();
        for rel in &report.clips {
            let _ = std::fs::remove_file(clips.join(rel));
        }
    }
    Ok(PurgeResult {
        deleted: report.dictations + report.confusions,
    })
}

#[derive(serde::Serialize)]
pub struct ExportResult {
    path: String,
}

/// Export verified dictations as JSONL (the trainer's input) under the data directory.
#[tauri::command]
pub fn slopflow_learning_export(
    app: AppHandle,
    state: State<'_, SlopFlowState>,
) -> Result<ExportResult, String> {
    let dir = state
        .paths
        .as_ref()
        .ok_or("no SlopFlow data directory")?
        .data_dir
        .join("exports");
    std::fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    let path = dir.join(format!(
        "slopflow-learning-{}.jsonl",
        chrono::Utc::now().format("%Y%m%d-%H%M%S")
    ));
    let mut file = std::io::BufWriter::new(
        std::fs::File::create(&path).map_err(|e| format!("creating {}: {e}", path.display()))?,
    );
    learning_call(&app, |s| s.export_jsonl(&mut file))?;
    use std::io::Write;
    file.flush().map_err(|e| e.to_string())?;
    Ok(ExportResult {
        path: path.display().to_string(),
    })
}
