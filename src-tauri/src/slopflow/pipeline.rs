//! Per-dictation pipeline, each step called from a single line in Handy's `actions.rs`:
//! * [`begin_session`] — top of `TranscribeAction::start`: snapshot the target (foreground
//!   window, focused control, password/elevation, nearby text) at key press, on a worker
//!   thread with a time budget because UIA blocks on hung apps.
//! * [`process`] — replaces the dictation's `process_transcription_output` call: spoken
//!   commands and snippets, personal dictionary, then the cleanup engine (deterministic, or
//!   the loopback LLM behind the constrained-edit validator) for the matched app profile.
//!   Handy's own LLM post-processing binding still goes to Handy unchanged.
//!
//! The press snapshot feeds `paste_guard` (focus/password/elevation checks) and `learn`
//! (what gets stored and observed). Every failure falls back to Handy's behaviour.

use super::SlopFlowState;
use crate::actions::{process_transcription_output, ProcessedTranscription};
use slopflow_core::cleanup::engine;
use slopflow_core::contracts::{
    AppCategory, AppProfile, CleanupLevel, CleanupRequest, DictationContext, ForegroundInfo,
};
use slopflow_core::dictionary::Dictionary;
use slopflow_core::settings::SlopFlowSettings;
use slopflow_core::spoken::{self, ParseOptions, SpokenCommand, SpokenOutcome};
use slopflow_core::{context, profiles};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};

/// Bumped on every key press; a snapshot is only trusted if it belongs to the latest press.
static SESSION: AtomicU64 = AtomicU64::new(0);
static PRESS: Mutex<Option<(u64, DictationContext)>> = Mutex::new(None);
/// What [`process`] produced for the current session, for `learn` after the paste.
static CURRENT: Mutex<Option<Processed>> = Mutex::new(None);

/// Budget for the password-field query when the full context capture is off or busy.
#[cfg(windows)]
const PASSWORD_FALLBACK_BUDGET_MS: u32 = 150;

/// UIA budget when the settings give none.
#[cfg(windows)]
const DEFAULT_CAPTURE_BUDGET_MS: u32 = 120;

/// The result of SlopFlow's text processing for one dictation.
#[derive(Debug, Clone)]
pub struct Processed {
    pub session: u64,
    pub ctx: DictationContext,
    pub profile: Option<AppProfile>,
    pub raw_asr: String,
    pub cleaned: String,
    pub used_llm: bool,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn settings(app: &AppHandle) -> Option<SlopFlowSettings> {
    app.try_state::<SlopFlowState>().map(|s| s.settings())
}

/// Every profile, user profiles first.
pub fn all_profiles(settings: &SlopFlowSettings) -> Vec<AppProfile> {
    let mut all = settings.profiles.clone();
    all.extend(profiles::builtin_profiles());
    all
}

fn foreground_of(ctx: &DictationContext) -> ForegroundInfo {
    ForegroundInfo {
        hwnd: ctx.hwnd,
        focus_hwnd: ctx.focus_hwnd,
        process_name: ctx.process_name.clone(),
        process_id: ctx.process_id,
        window_title: ctx.window_title.clone(),
        is_password_focus: ctx.is_password,
        is_elevated: ctx.is_elevated,
        ..Default::default()
    }
}

/// The profile that applies to a press target, if any.
pub fn profile_for(settings: &SlopFlowSettings, ctx: &DictationContext) -> Option<AppProfile> {
    let all = all_profiles(settings);
    profiles::match_profile(&all, &foreground_of(ctx)).cloned()
}

/// Record the foreground target at key press. Returns immediately; the snapshot is taken on
/// a short-lived thread and is simply absent if it has not finished by paste time.
pub fn begin_session(app: &AppHandle) {
    let session = SESSION.fetch_add(1, Ordering::AcqRel) + 1;
    if let Ok(mut guard) = PRESS.lock() {
        *guard = None;
    }
    if let Ok(mut guard) = CURRENT.lock() {
        *guard = None;
    }
    #[cfg(windows)]
    {
        let settings = settings(app);
        let app = app.clone();
        let spawned = std::thread::Builder::new()
            .name("slopflow-press-context".into())
            .spawn(move || {
                let Some(ctx) = capture_press_context(settings.as_ref()) else {
                    return;
                };
                // Load the cleanup LLM while the user is still talking.
                if let Some(s) = settings.as_ref() {
                    let level = profile_for(s, &ctx)
                        .map(|p| profiles::effective_cleanup(&p, s.cleanup.level))
                        .unwrap_or(s.cleanup.level);
                    if level == CleanupLevel::Polished {
                        super::llm::prewarm(&app);
                    }
                }
                if SESSION.load(Ordering::Acquire) == session {
                    if let Ok(mut guard) = PRESS.lock() {
                        *guard = Some((session, ctx));
                    }
                }
            });
        if let Err(e) = spawned {
            log::warn!("SlopFlow: press-context thread failed to start: {e}");
        }
    }
    #[cfg(not(windows))]
    let _ = app;
}

#[cfg(windows)]
fn capture_press_context(settings: Option<&SlopFlowSettings>) -> Option<DictationContext> {
    let context_settings = settings.map(|s| s.context.clone()).unwrap_or_default();
    let raw = if context_settings.enabled {
        let budget = if context_settings.capture_budget_ms == 0 {
            DEFAULT_CAPTURE_BUDGET_MS
        } else {
            context_settings.capture_budget_ms
        };
        slopflow_win::uia::capture_context(budget)
    } else {
        None
    };
    // Context capture off (or UIA busy/failed): still record the target window, password
    // and elevation state, which the paste guard needs.
    let raw = match raw {
        Some(raw) => raw,
        None => {
            // Budgeted like the capture itself: UIA blocks on a hung app.
            let mut fg = slopflow_win::focus::foreground_window_info()?;
            fg.is_password_focus =
                slopflow_win::uia::focused_is_password_within(PASSWORD_FALLBACK_BUDGET_MS)
                    .unwrap_or(false);
            context::RawContext {
                hwnd: fg.hwnd,
                focus_hwnd: fg.focus_hwnd,
                process_name: fg.process_name,
                process_id: fg.process_id,
                window_title: fg.window_title,
                is_password: fg.is_password_focus,
                is_elevated: fg.is_elevated,
                ..Default::default()
            }
        }
    };
    let mut ctx = context::build(raw, &context_settings, now_ms());
    let profile = settings.and_then(|s| profile_for(s, &ctx));
    ctx.app_category = match &profile {
        Some(p) => p.category,
        None => profiles::categorize(&ctx.process_name, &ctx.window_title),
    };
    if profile.as_ref().is_some_and(|p| !p.context_capture) {
        ctx.selected_text = None;
        ctx.text_before_caret = None;
        ctx.text_after_caret = None;
    }
    Some(ctx)
}

/// The press-time context of the current dictation, if it was captured.
pub fn press_context() -> Option<DictationContext> {
    let current = SESSION.load(Ordering::Acquire);
    PRESS.lock().ok().and_then(|g| {
        g.as_ref()
            .filter(|(s, _)| *s == current)
            .map(|(_, c)| c.clone())
    })
}

/// Handy keeps a history row and the recording of every dictation. When this dictation's press
/// context is sensitive (password field, private window, excluded app) SlopFlow keeps neither:
/// it deletes the recording `file_name` and returns true so the caller skips the history row.
pub fn keep_out_of_history(app: &AppHandle, file_name: &str) -> bool {
    if !press_context().is_some_and(|c| c.is_sensitive()) {
        return false;
    }
    if let Some(hm) = app.try_state::<std::sync::Arc<crate::managers::history::HistoryManager>>() {
        let path = hm.recordings_dir().join(file_name);
        if let Err(e) = std::fs::remove_file(&path) {
            log::warn!("SlopFlow: could not delete a sensitive recording: {e}");
        }
    }
    log::info!("SlopFlow: sensitive target; this dictation is not kept in history");
    true
}

/// What SlopFlow made of the current dictation (for learning after the paste).
pub fn take_current() -> Option<Processed> {
    let current = SESSION.load(Ordering::Acquire);
    CURRENT
        .lock()
        .ok()
        .and_then(|mut g| g.take().filter(|p| p.session == current))
}

/// Drop-in for the dictation's `process_transcription_output` call.
pub async fn process(
    app: &AppHandle,
    transcription: &str,
    post_process: bool,
) -> ProcessedTranscription {
    // Handy's own LLM binding (the user configured it): leave it alone.
    if post_process {
        return process_transcription_output(app, transcription, true).await;
    }
    let session = SESSION.load(Ordering::Acquire);
    let app2 = app.clone();
    let text = transcription.to_string();
    let result = tauri::async_runtime::spawn_blocking(move || {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            process_blocking(&app2, &text, session)
        }))
    })
    .await;
    match result {
        Ok(Ok(Some(processed))) => processed,
        Ok(Ok(None)) => process_transcription_output(app, transcription, false).await,
        Ok(Err(_)) | Err(_) => {
            log::error!("SlopFlow: text processing failed; using Handy's output");
            process_transcription_output(app, transcription, false).await
        }
    }
}

fn output(final_text: String, raw: &str) -> ProcessedTranscription {
    let changed = final_text != raw;
    ProcessedTranscription {
        post_processed_text: changed.then(|| final_text.clone()),
        final_text,
        post_process_prompt: None,
        post_process_failed: false,
    }
}

fn process_blocking(app: &AppHandle, raw: &str, session: u64) -> Option<ProcessedTranscription> {
    let settings = settings(app)?;
    let ctx = press_context().unwrap_or_default();
    let profile = profile_for(&settings, &ctx);
    let category = match &profile {
        Some(p) => p.category,
        None if ctx.hwnd != 0 => ctx.app_category,
        None => AppCategory::Other,
    };
    let literal = profile.as_ref().is_some_and(|p| p.literal)
        || matches!(category, AppCategory::Terminal | AppCategory::CodeEditor);

    let opts = ParseOptions {
        inline_breaks: !literal,
    };
    let text = match spoken::parse_with(raw, &settings.cleanup, opts) {
        SpokenOutcome::Command { command } => {
            run_command(app, command);
            return Some(output(String::new(), raw));
        }
        SpokenOutcome::Snippet { expansion, .. } => {
            remember(session, ctx, profile, raw, &expansion, false);
            return Some(output(expansion, raw));
        }
        SpokenOutcome::Text { text } => text,
    };

    let dictionary = Dictionary::new(&settings.learning.dictionary);
    let text = dictionary.apply_confident(&text);
    let glossary = dictionary.glossary(&text, settings.learning.glossary_k as usize);
    let few_shots = super::learn::few_shots(app, &settings, &ctx, &text);

    let level = profile.as_ref().map_or(settings.cleanup.level, |p| {
        profiles::effective_cleanup(p, settings.cleanup.level)
    });
    let request = CleanupRequest {
        raw_text: text,
        level,
        category,
        literal,
        few_shots,
        glossary,
        text_before_caret: ctx.text_before_caret.clone(),
    };
    let backend = if level == CleanupLevel::Polished {
        super::llm::backend(app)
    } else {
        None
    };
    let outcome = engine::run(&request, backend.as_deref(), &settings.cleanup);
    if !outcome.rejected.is_empty() && backend.is_some() {
        log::info!(
            "SlopFlow: cleanup candidate rejected ({:?}); using deterministic text",
            outcome.rejected
        );
    }
    log::debug!(
        "SlopFlow cleanup: level={level:?} llm={} total={}ms",
        outcome.used_llm,
        outcome.total_ms
    );
    remember(session, ctx, profile, raw, &outcome.text, outcome.used_llm);
    Some(output(outcome.text, raw))
}

fn remember(
    session: u64,
    ctx: DictationContext,
    profile: Option<AppProfile>,
    raw: &str,
    cleaned: &str,
    used_llm: bool,
) {
    if let Ok(mut g) = CURRENT.lock() {
        *g = Some(Processed {
            session,
            ctx,
            profile,
            raw_asr: raw.to_string(),
            cleaned: cleaned.to_string(),
            used_llm,
        });
    }
}

/// Spoken commands act on the window the user is in now, only if it is still the press
/// target and is safe to type into.
fn run_command(app: &AppHandle, command: SpokenCommand) {
    log::info!("SlopFlow: spoken command {command:?}");
    match command {
        SpokenCommand::CancelThat => {}
        #[cfg(windows)]
        SpokenCommand::UndoThat => {
            if super::paste_guard::target_accepts_keys(app) {
                slopflow_win::input::send_steps(&slopflow_win::input::undo_sequence());
            }
        }
        #[cfg(windows)]
        SpokenCommand::ScratchThat => {
            if let Some(chars) = super::paste_guard::last_paste_chars_in_target(app) {
                let steps = slopflow_win::input::backspace_sequence(chars);
                slopflow_win::input::send_steps(&steps);
            }
        }
        #[cfg(not(windows))]
        _ => {
            let _ = app;
        }
    }
}
