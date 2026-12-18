//! SlopFlow glue between `slopflow-core` / `slopflow-win` and the Handy app.
//!
//! Wired in P1-0: `src-tauri/Cargo.toml` depends on both crates by path, and `lib.rs` has
//! four one-line hooks — `mod slopflow;`, `slopflow::init(app)` in setup (all modes),
//! `slopflow::start(&app_handle)` after Handy's core init (interactive app only, never the
//! headless CLI), and `slopflow::commands::wrap_invoke_handler(..)` around Handy's specta
//! invoke handler. `actions.rs` has two more: `pipeline::begin_session` at the top of
//! `TranscribeAction::start` and `paste_guard::paste` in place of `utils::paste`.
//! SlopFlow commands are deliberately kept out of `tauri-specta` (and so out of the generated
//! `src/bindings.ts`); their TypeScript types are mirrored by hand in `src/slopflow/types.ts`.
//!
//! Seams (line numbers from docs/HANDY_AUDIT.md, Handy v0.10.3):
//! * hotkey: `TranscriptionCoordinator::send_input` (transcription_coordinator.rs:659);
//!   cancel via `utils::cancel_current_operation` (utils.rs:221).
//! * pipeline: calls inside `TranscribeAction::{start,stop}` (actions.rs:517, 700-1050):
//!   begin_session (press snapshot), then cleanup, validate and learn as they land.
//! * audio: per-frame conditioning in `CaptureSink::process_chunk` and the preset's VAD
//!   threshold in `create_detector` (managers/audio.rs).
//! * audio_hold: replaces the hard-coded 30 s `STREAM_IDLE_TIMEOUT` (managers/audio.rs:21).
//! * paste_guard: wraps `clipboard::paste` (clipboard.rs:902).
//! * modes: quality-mode plan -> Handy's `selected_model` / `transcribe_accelerator`
//!   (`commands::models::switch_active_model`), auto Gaming detector.
//! * llm: supervised loopback llama-server for Polished cleanup, model/runtime downloads.
//! * ui: overlay "Connecting mic…" state + tray quality-mode items.
//!
//! Keep every Handy-file edit to a one-line call into this module (upstream-merge rule).

pub mod audio;
pub mod audio_hold;
pub mod commands;
#[cfg(windows)]
pub mod hotkey;
pub mod learn;
pub mod llm;
pub mod mic;
pub mod modes;
pub mod paste_guard;
pub mod pipeline;
pub mod refine;
pub mod training;
pub mod ui;

use slopflow_core::paths::SlopFlowPaths;
use slopflow_core::settings::SlopFlowSettings;
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

/// App-wide SlopFlow state, managed by Tauri (`app.state::<SlopFlowState>()`).
pub struct SlopFlowState {
    /// `None` only if neither portable mode nor the environment gives a base directory;
    /// settings then live in memory and `slopflow_set_settings` reports the save failure.
    pub paths: Option<SlopFlowPaths>,
    pub settings: Mutex<SlopFlowSettings>,
}

impl SlopFlowState {
    /// Snapshot of the current settings (cheap clone; never hold the lock across await/IO).
    pub fn settings(&self) -> SlopFlowSettings {
        self.settings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

/// Same base directories Handy uses: portable `Data\` next to the exe, else
/// `%APPDATA%\SlopFlow` (config) and `%LOCALAPPDATA%\SlopFlow` (data).
fn resolve_paths() -> Option<SlopFlowPaths> {
    if let Some(dir) = crate::portable::data_dir() {
        return Some(SlopFlowPaths::portable(dir));
    }
    SlopFlowPaths::from_env(|key| std::env::var(key).ok())
}

/// Called once from `lib.rs` setup. Loads `slopflow.json` (defaults if missing or
/// unreadable — a corrupt file is logged and left in place, never overwritten here).
/// Set when this start migrated an older `slopflow.json` (one-time changes to Handy settings
/// happen in [`personal_setup`]).
static MIGRATED_THIS_START: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// `settings_rev` of a saved settings file, without the migration `load` applies.
fn saved_rev(file: &std::path::Path) -> Option<u32> {
    let raw = std::fs::read_to_string(file).ok()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    Some(v.get("settingsRev").and_then(|r| r.as_u64()).unwrap_or(0) as u32)
}

pub fn init(app: &tauri::App) {
    let paths = resolve_paths();
    if let Some(p) = &paths {
        if saved_rev(&p.settings_file()).is_some_and(|r| r < slopflow_core::settings::SETTINGS_REV)
        {
            MIGRATED_THIS_START.store(true, std::sync::atomic::Ordering::Release);
        }
    }
    let settings = match &paths {
        Some(p) => {
            let file = p.settings_file();
            match SlopFlowSettings::load(&file) {
                Ok(s) => {
                    log::info!("SlopFlow settings loaded from {}", file.display());
                    // Persist a migration `load` may have applied (idempotent otherwise).
                    if file.exists() {
                        if let Err(e) = s.save(&file) {
                            log::warn!("SlopFlow: could not save migrated settings: {e}");
                        }
                    }
                    s
                }
                Err(e) => {
                    log::warn!(
                        "SlopFlow settings at {} unreadable ({e}); using defaults",
                        file.display()
                    );
                    SlopFlowSettings::default()
                }
            }
        }
        None => {
            log::warn!("SlopFlow: no config directory found; settings will not persist");
            SlopFlowSettings::default()
        }
    };
    // First publish: nothing to rebuild yet (Handy builds the VAD on first use).
    let _ = audio::publish(&settings);
    app.manage(SlopFlowState {
        paths,
        settings: Mutex::new(settings),
    });
}

/// SlopFlow is a single-user Windows app: these Handy settings are fixed at every start, so a
/// stray pick in a menu never sticks.
///
/// * English only. With Handy's default "auto", multilingual models (Cohere, Whisper) guess
///   the language per clip and turned short or quiet clips into Chinese; pinning
///   `selected_language` gives every model a fixed English plan
///   (`language_detection::policy::plan`).
/// * Ready on the first press: the speech model is never unloaded for idleness, and keyboard
///   injection and Handy's shortcuts start now instead of after onboarding's permission step
///   (Windows needs no permission; before this, Caps Lock dictation could run before them and
///   fail to paste with "Enigo state not initialized").
/// * No onboarding: the defaults are already chosen.
/// * The Live overlay, so the live preview is visible.
fn personal_setup(app: &AppHandle) {
    use crate::settings::{ModelUnloadTimeout, OverlayStyle};
    let mut s = crate::settings::get_settings(app);
    let done = s.selected_language == "en"
        && s.spoken_languages == ["en"]
        && matches!(s.model_unload_timeout, ModelUnloadTimeout::Never)
        && s.onboarding_completed
        && s.overlay_style == OverlayStyle::Live;
    if !done {
        log::info!(
            "SlopFlow: personal setup (language {:?} -> en, model unload {:?} -> never)",
            s.selected_language,
            s.model_unload_timeout
        );
        s.selected_language = "en".to_string();
        s.spoken_languages = vec!["en".to_string()];
        s.model_unload_timeout = ModelUnloadTimeout::Never;
        s.onboarding_completed = true;
        // Live overlay: shows the streaming model's text while you speak.
        s.overlay_style = OverlayStyle::Live;
        crate::settings::write_settings(app, s);
    }
    // Once, when an older settings file is migrated: turn on update checks so the footer's
    // Update button offers new SlopFlow releases (asked for; the user can turn it off again).
    if MIGRATED_THIS_START.load(std::sync::atomic::Ordering::Acquire) {
        let mut s = crate::settings::get_settings(app);
        if !s.update_checks_enabled {
            s.update_checks_enabled = true;
            crate::settings::write_settings(app, s);
            log::info!("SlopFlow: update checks turned on (GitHub releases of DacCram/SlopFlow)");
        }
    }
    if cfg!(windows) {
        if let Err(e) = crate::commands::initialize_enigo(app.clone()) {
            log::warn!("SlopFlow: keyboard injection unavailable at start: {e}");
        }
        let _ = crate::commands::initialize_shortcuts(app.clone());
    }
}

/// Live SlopFlow subsystems started by [`start`]. Dropping it uninstalls the hooks.
#[derive(Default)]
pub struct SlopFlowRuntime {
    #[cfg(windows)]
    pub ptt: Option<hotkey::PttRuntime>,
}

impl SlopFlowRuntime {
    /// Caps Lock hook installed and healthy (diagnostics).
    pub fn hook_active(&self) -> bool {
        #[cfg(windows)]
        {
            self.ptt.as_ref().is_some_and(|p| p.is_active())
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
}

/// Start the interactive subsystems (Caps Lock push-to-talk). Called once from `lib.rs` right
/// after Handy's `initialize_core_logic`; never in headless CLI mode.
pub fn start(app: &AppHandle) {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut runtime = SlopFlowRuntime::default();
    let settings = app.state::<SlopFlowState>().settings();
    personal_setup(app);
    paste_guard::ensure_reliable_paste(app, settings.paste.exclude_from_clipboard_history);
    audio_hold::ensure_lazy_close(app);
    #[cfg(windows)]
    {
        runtime.ptt = hotkey::start(app, settings.ptt);
    }
    modes::start(app);
    llm::start(app);
    app.manage(runtime);
}
