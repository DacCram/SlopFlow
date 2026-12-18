//! Cleanup engine (work package P1-C; spoken commands/snippets are P2-C).
//!
//! * [`deterministic`] — fillers, stutters, self-corrections, spoken punctuation, caps, numbers.
//! * [`prompt`] — `CleanupRequest` -> `LlmRequest` (strict editor prompt, glossary, few-shots).
//! * [`validator`] — constrained-edit checks (DECISIONS D-12) -> `Vec<ValidationFailure>`.
//! * [`engine`] — `run(&CleanupRequest, Option<&dyn LlmBackend>, &CleanupSettings)`; always
//!   falls back to the deterministic text.
//! * [`catalog`] — pinned llama.cpp runtime + cleanup models (URLs, sizes, SHA-256, flags).
//! * `llm_server` (feature `http`) — loopback `llama-server` supervisor + HTTP backend.

pub mod catalog;
pub mod deterministic;
pub mod engine;
#[cfg(feature = "http")]
pub mod llm_server;
pub mod prompt;
pub mod validator;

pub use engine::run;
