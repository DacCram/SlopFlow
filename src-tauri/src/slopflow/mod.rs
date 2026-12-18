//! SlopFlow glue between `slopflow-core` / `slopflow-win` and the Handy app.
//!
//! STATUS (Phase 0): skeleton only and **intentionally not yet compiled** — `lib.rs` has no
//! `mod slopflow;` and `src-tauri/Cargo.toml` has no `slopflow-core` dependency, so the first
//! native Windows MSVC build verifies pure upstream Handy + the rebrand. Wiring is work
//! package P1-0 in docs/PROGRESS.md:
//!   1. `src-tauri/Cargo.toml`: `slopflow-core = { path = "../crates/slopflow-core" }` and
//!      (windows target) `slopflow-win = { path = "../crates/slopflow-win" }`.
//!   2. `lib.rs`: `mod slopflow;`, call `slopflow::init(app)` in setup, register
//!      `slopflow::commands::*` in the invoke handler.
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
