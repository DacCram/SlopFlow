//! Fast-loop learning glue (P2-B): the SlopFlow learning store (`slopflow.db`), the row
//! written after each successful paste, and the post-paste edit observer that turns the
//! user's corrections into confusion pairs for few-shot cleanup.
//!
//! Privacy: nothing is stored or observed when learning is off or paused, when the press
//! context is sensitive (password field, private window, excluded app — the store refuses
//! those rows itself as well), or when the matched app profile turns learning off.

use super::pipeline::{self, now_ms, Processed};
use super::SlopFlowState;
use slopflow_core::contracts::{
    AudioStats, CorrectionExample, DictationContext, DictationRecord, StageLatency,
};
use slopflow_core::learning::{self, LearningStore};
use slopflow_core::settings::SlopFlowSettings;
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

static STORE: Mutex<Option<LearningStore>> = Mutex::new(None);

/// Run `f` with the learning store, opening it on first use. `None` if it cannot be opened.
pub fn with_store<R>(app: &AppHandle, f: impl FnOnce(&LearningStore) -> R) -> Option<R> {
    let mut guard = STORE.lock().unwrap_or_else(|p| p.into_inner());
    if guard.is_none() {
        let state = app.try_state::<SlopFlowState>()?;
        let path = state.paths.as_ref()?.learning_db();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match LearningStore::open(&path) {
            Ok(store) => *guard = Some(store),
            Err(e) => {
                log::warn!(
                    "SlopFlow: learning store {} unavailable: {e}",
                    path.display()
                );
                return None;
            }
        }
    }
    guard.as_ref().map(f)
}

fn learning_active(settings: &SlopFlowSettings) -> bool {
    settings.learning.enabled && !settings.learning.paused
}

/// Few-shot corrections relevant to this utterance (empty when learning is off).
pub fn few_shots(
    app: &AppHandle,
    settings: &SlopFlowSettings,
    ctx: &DictationContext,
    raw: &str,
) -> Vec<CorrectionExample> {
    if !learning_active(settings) || ctx.is_sensitive() || settings.learning.few_shot_k == 0 {
        return Vec::new();
    }
    let pairs = with_store(app, |s| s.list_confusions().unwrap_or_default()).unwrap_or_default();
    let scope = (!ctx.process_name.is_empty()).then_some(ctx.process_name.as_str());
    learning::few_shots(
        &pairs,
        raw,
        scope,
        settings.learning.few_shot_k as usize,
        now_ms(),
    )
}

/// After a successful paste: store the dictation and start observing the user's edits.
pub fn on_pasted(app: &AppHandle, pasted: &str) {
    let Some(processed) = pipeline::take_current() else {
        return;
    };
    let Some(settings) = app.try_state::<SlopFlowState>().map(|s| s.settings()) else {
        return;
    };
    if !learning_active(&settings)
        || processed.ctx.is_sensitive()
        || processed.profile.as_ref().is_some_and(|p| !p.learning)
    {
        return;
    }
    let app = app.clone();
    let pasted = pasted.to_string();
    let spawned = std::thread::Builder::new()
        .name("slopflow-learn".into())
        .spawn(move || record_and_observe(&app, &settings, processed, &pasted));
    if let Err(e) = spawned {
        log::warn!("SlopFlow: learning thread failed to start: {e}");
    }
}

fn record_and_observe(
    app: &AppHandle,
    settings: &SlopFlowSettings,
    processed: Processed,
    pasted: &str,
) {
    let handy = crate::settings::get_settings(app);
    let record = DictationRecord {
        id: 0,
        created_at: now_ms(),
        mic: settings.mic.active_profile,
        stats: AudioStats::default(),
        raw_asr: processed.raw_asr.clone(),
        cleaned: processed.cleaned.clone(),
        pasted: pasted.to_string(),
        verified: None,
        process_name: processed.ctx.process_name.clone(),
        window_title: processed.ctx.window_title.clone(),
        category: processed.ctx.app_category,
        raw_wav: None,
        conditioned_wav: None,
        asr_model_id: handy.selected_model.clone(),
        cleanup_model_id: processed
            .used_llm
            .then(super::llm::running_model_id)
            .flatten(),
        mode: super::modes::snapshot()
            .0
            .map(|p| p.mode)
            .unwrap_or(settings.quality.mode),
        latency: StageLatency::default(),
    };
    let id = match with_store(app, |s| s.insert_dictation(&record, &processed.ctx)) {
        Some(Ok(Some(id))) => id,
        Some(Err(e)) => {
            log::warn!("SlopFlow: could not store dictation: {e}");
            return;
        }
        _ => return,
    };
    retention(app, settings);
    #[cfg(windows)]
    if settings.learning.observe_edits {
        observe(app, settings, &processed.ctx, pasted, id);
    }
}

/// Apply the history retention window (rows; clip files when audio retention lands).
fn retention(app: &AppHandle, settings: &SlopFlowSettings) {
    let days = settings.history_retention_days;
    if days == 0 {
        return;
    }
    if let Some(Err(e)) = with_store(app, |s| s.purge_older_than(days, now_ms())) {
        log::warn!("SlopFlow: history retention failed: {e}");
    }
}

/// Watch the focused field for up to `observe_window_s` and learn from the user's edits of
/// the pasted region.
#[cfg(windows)]
fn observe(
    app: &AppHandle,
    settings: &SlopFlowSettings,
    ctx: &DictationContext,
    pasted: &str,
    id: i64,
) {
    use learning::{Anchor, EditObserver, ObserveResult, ObserverConfig, ObserverInput};
    use std::time::Duration;

    const FIRST_SAMPLE: Duration = Duration::from_millis(800);
    const SAMPLE_EVERY: Duration = Duration::from_millis(1000);
    const MAX_FIELD_CHARS: usize = 4000;

    let Some(target) = slopflow_win::focus::foreground_info() else {
        return;
    };
    let mut observer = EditObserver::new(
        ObserverConfig::from_settings(&settings.learning),
        Anchor::from_context(ctx),
        pasted,
        now_ms(),
    );
    std::thread::sleep(FIRST_SAMPLE);
    while !observer.is_done() {
        let now = now_ms();
        let focus = slopflow_win::focus::foreground_info();
        let left = focus.as_ref().is_none_or(|f| {
            f.hwnd != target.hwnd || (target.focus_hwnd != 0 && f.focus_hwnd != target.focus_hwnd)
        });
        // Moving into a password field ends observation like leaving the window does.
        let input = if left || focus.is_some_and(|f| f.is_password_focus) {
            ObserverInput::FocusLeft { now }
        } else {
            ObserverInput::Snapshot {
                now,
                field: slopflow_win::uia::read_focused_text(MAX_FIELD_CHARS),
            }
        };
        observer.on_input(input);
        if !observer.is_done() {
            std::thread::sleep(SAMPLE_EVERY);
        }
    }
    let learning::ObserverState::Done(result) = observer.state() else {
        return;
    };
    let ObserveResult::Verified { text, edited } = result else {
        log::debug!("SlopFlow: edit observer ended without a verified text ({result:?})");
        return;
    };
    let outcome = with_store(app, |s| {
        s.set_verified(id, text)?;
        if *edited {
            learning::learn_from_edit(s, ctx, pasted, text, now_ms()).map(Some)
        } else {
            Ok(None)
        }
    });
    match outcome {
        Some(Ok(Some(o))) if !o.learned.is_empty() => {
            log::info!("SlopFlow: learned {} correction(s)", o.learned.len())
        }
        Some(Err(e)) => log::warn!("SlopFlow: storing the verified text failed: {e}"),
        _ => {}
    }
}
