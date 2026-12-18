//! Cleanup LLM access for the pipeline (P1-C, docs/DECISIONS.md D-11).
//!
//! The runtime is a supervised loopback `llama-server` (`slopflow_core::cleanup::llm_server`)
//! started on demand for Polished cleanup and stopped after `llm_idle_unload_s`. Until the
//! P0-B benchmark has picked the model and server build, no backend is available and the
//! engine degrades Polished to deterministic cleanup (never an error, never empty text).

use slopflow_core::contracts::{LlmBackend, QualityMode};
use slopflow_core::settings::SlopFlowSettings;
use std::sync::Arc;
use tauri::AppHandle;

/// The cleanup backend to use now, if one is running or can be started.
pub fn backend(_app: &AppHandle) -> Option<Arc<dyn LlmBackend>> {
    None
}

/// Catalogue id of the cleanup model for the current quality mode.
pub fn model_id(settings: &SlopFlowSettings) -> Option<String> {
    match settings.quality.mode {
        QualityMode::Balanced => settings.quality.balanced_cleanup.clone(),
        QualityMode::MaxQuality => settings.quality.max_cleanup.clone(),
        QualityMode::Gaming => None,
    }
}
