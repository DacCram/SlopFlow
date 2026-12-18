//! Cleanup engine (work package P1-C; spoken commands/snippets P2-C).
//!
//! Planned submodules: `deterministic` (fillers, stutters, false starts, spoken
//! self-corrections, spoken punctuation, number/date/currency formatting), `prompt`
//! (`CleanupRequest` -> `LlmRequest` with few-shots + glossary), `validator`
//! (constrained-edit checks -> `Vec<ValidationFailure>`), `engine`
//! (`CleanupEngine::run(&CleanupRequest, Option<&dyn LlmBackend>) -> CleanupOutcome`, always
//! falls back to deterministic text), `llm_server` (loopback llama-server supervisor,
//! feature `http`).
