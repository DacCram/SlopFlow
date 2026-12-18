//! SlopFlow glue between `slopflow-core` / `slopflow-win` and the Handy app.
//!
//! Wired in P1-0: `src-tauri/Cargo.toml` depends on both crates by path, and `lib.rs` has
//! exactly three one-line hooks — `mod slopflow;`, `slopflow::init(app)` in setup, and
//! `slopflow::commands::wrap_invoke_handler(..)` around Handy's specta invoke handler.
//! SlopFlow commands are deliberately kept out of `tauri-specta` (and so out of the generated
//! `src/bindings.ts`); their TypeScript types are mirrored by hand in `src/slopflow/types.ts`.
//!
//! Seams (line numbers from docs/HANDY_AUDIT.md, Handy v0.10.3):
//! * hotkey      -> `TranscriptionCoordinator::send_input` (transcription_coordinator.rs:659),
//!                  cancel via `utils::cancel_current_operation` (utils.rs:221).
//! * pipeline    -> five calls inside `TranscribeAction::{start,stop}` (actions.rs:517, 700-1050):
//!                  begin_session (context capture), condition_audio, cleanup, validate, learn.
//! * audio_hold  -> replaces the hard-coded 30 s `STREAM_IDLE_TIMEOUT` (managers/audio.rs:21).
//! * paste_guard -> wraps `clipboard::paste` (clipboard.rs:902).
//! * ui          -> overlay "Connecting mic…" state + tray quality-mode items.
//!
//! Keep every Handy-file edit to a one-line call into this module (upstream-merge rule).

pub mod audio_hold;
pub mod commands;
pub mod hotkey;
pub mod modes;
pub mod paste_guard;
pub mod pipeline;
pub mod ui;

use slopflow_core::paths::SlopFlowPaths;
use slopflow_core::settings::SlopFlowSettings;
use std::sync::Mutex;
use tauri::Manager;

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
pub fn init(app: &tauri::App) {
    let paths = resolve_paths();
    let settings = match &paths {
        Some(p) => {
            let file = p.settings_file();
            match SlopFlowSettings::load(&file) {
                Ok(s) => {
                    log::info!("SlopFlow settings loaded from {}", file.display());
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
    app.manage(SlopFlowState {
        paths,
        settings: Mutex::new(settings),
    });
}
