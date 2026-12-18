//! # slopflow-core
//!
//! Platform-agnostic SlopFlow logic. **No OS APIs, no Tauri, no GPU runtimes** — everything
//! here is deterministic and unit-testable with `cargo test -p slopflow-core` in seconds.
//! Windows specifics live in `crates/slopflow-win`; app wiring in `src-tauri/src/slopflow/`.
//!
//! Module ownership and frozen public APIs are listed in `AGENTS.md` ("SlopFlow module map").
//! Phase 0 ships the contracts, settings and paths; the other modules are boundaries with
//! their planned API documented and are filled in by the Phase 1–3 work packages in
//! `docs/PROGRESS.md`.

pub mod contracts;
pub mod paths;
pub mod settings;

// --- Module boundaries (implemented by the work packages in docs/PROGRESS.md) ---
pub mod audio;
pub mod cleanup;
pub mod context;
pub mod dictionary;
pub mod eval;
pub mod learning;
pub mod modes;
pub mod paste;
pub mod profiles;
pub mod ptt;
pub mod session;
pub mod spoken;
pub mod stats;
pub mod text;
pub mod training;

pub use contracts::*;
