//! Personal cleanup-model adapters (P3-B glue): registry status, promotion of a gate-approved
//! candidate, and one-click rollback. The registry is `adapters.json` in the trainer folder
//! (`%LOCALAPPDATA%\SlopFlow\trainer`); training itself runs in the isolated Python venv there
//! (`trainer/README.md`), never inside the app.
//!
//! The cleanup LLM loads the active adapter's merged GGUF in place of the stock model when
//! its `baseModel` matches the plan's cleanup model (`super::llm`).

use super::SlopFlowState;
use serde::Serialize;
use slopflow_core::training::{Registry, TrainCommandBuilder};
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrainStatus {
    pub trainer_dir: Option<String>,
    /// The trainer venv's python.exe exists.
    pub venv_ready: bool,
    pub registry: Registry,
}

fn trainer_dir(app: &AppHandle) -> Option<PathBuf> {
    app.try_state::<SlopFlowState>()?
        .paths
        .as_ref()
        .map(|p| p.trainer_dir())
}

fn load(app: &AppHandle) -> Result<(PathBuf, Registry), String> {
    let dir = trainer_dir(app).ok_or("no SlopFlow data directory")?;
    let reg = Registry::load(&dir).map_err(|e| format!("adapter registry: {e}"))?;
    Ok((dir, reg))
}

pub fn status(app: &AppHandle) -> Result<TrainStatus, String> {
    let (dir, registry) = load(app)?;
    Ok(TrainStatus {
        venv_ready: TrainCommandBuilder::venv_python(&dir).is_file(),
        trainer_dir: Some(dir.display().to_string()),
        registry,
    })
}

/// Activate a gate-approved candidate (or re-activate a retired one).
pub fn promote(app: &AppHandle, id: &str) -> Result<TrainStatus, String> {
    let (dir, mut reg) = load(app)?;
    reg.promote(id).map_err(|e| e.to_string())?;
    reg.save(&dir).map_err(|e| e.to_string())?;
    log::info!("SlopFlow: personal cleanup adapter {id} promoted");
    super::llm::plan_changed(app);
    status(app)
}

/// Retire the active adapter and go back to the previous one (or the stock model).
pub fn rollback(app: &AppHandle) -> Result<TrainStatus, String> {
    let (dir, mut reg) = load(app)?;
    let now = reg.rollback();
    reg.save(&dir).map_err(|e| e.to_string())?;
    log::info!(
        "SlopFlow: personal cleanup adapter rolled back to {}",
        now.as_deref().unwrap_or("the stock model")
    );
    super::llm::plan_changed(app);
    status(app)
}

/// Merged GGUF of the active adapter trained on `base` (a cleanup model id), if it exists.
pub fn active_gguf(app: &AppHandle, base: &str) -> Option<PathBuf> {
    let (_, reg) = load(app).ok()?;
    let rec = reg.active()?;
    (rec.base_model == base && rec.gguf_path.is_file()).then(|| rec.gguf_path.clone())
}
