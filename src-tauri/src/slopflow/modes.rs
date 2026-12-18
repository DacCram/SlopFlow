//! Quality modes (P1-C glue): resolves the [`ModePlan`] from the SlopFlow settings, the live
//! VRAM snapshot and the gaming detector (`slopflow_core::modes`), switches Handy's ASR model
//! and accelerator to match, and lets the cleanup LLM supervisor (`super::llm`) follow.
//! Every change is announced on `slopflow://mode-changed`.
//!
//! The ASR model is owned by the quality mode: Balanced/Max Quality/Gaming each name one in
//! `slopflow.json`. A plan whose model is not downloaded yet starts Handy's own download and
//! keeps the current model until it finishes (never an empty dictation).

use super::SlopFlowState;
use slopflow_core::contracts::{Accelerator, ModePlan, ModeWarning, VramSnapshot};
use slopflow_core::modes::{self, GamingConfig, GamingDetector, ModeInputs, VramEstimates};
use slopflow_core::settings::SlopFlowSettings;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

pub const EVENT_MODE_CHANGED: &str = "slopflow://mode-changed";

/// How often the gaming detector looks at the foreground window and VRAM.
const GAMING_POLL: Duration = Duration::from_secs(2);

#[derive(Default)]
struct ModeState {
    plan: Option<ModePlan>,
    warnings: Vec<ModeWarning>,
    vram: Option<VramSnapshot>,
    gaming: Option<GamingDetector>,
}

static STATE: LazyLock<Mutex<ModeState>> = LazyLock::new(|| Mutex::new(ModeState::default()));
static EPOCH: LazyLock<Instant> = LazyLock::new(Instant::now);

#[cfg(windows)]
static PROBE: LazyLock<Box<dyn slopflow_core::VramProbe>> =
    LazyLock::new(slopflow_win::gpu::best_probe);

fn now_ms() -> u64 {
    EPOCH.elapsed().as_millis() as u64
}

fn state() -> std::sync::MutexGuard<'static, ModeState> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn settings(app: &AppHandle) -> Option<SlopFlowSettings> {
    app.try_state::<SlopFlowState>().map(|s| s.settings())
}

/// Current VRAM snapshot (None off Windows or when no probe has data).
pub fn vram_snapshot() -> Option<VramSnapshot> {
    #[cfg(windows)]
    {
        let s = PROBE.snapshot(now_ms());
        (s.total_mb.is_some() || s.free_mb.is_some()).then_some(s)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Accelerator a GPU plan will use on this machine (NVML present => CUDA, else Vulkan).
pub fn gpu_accelerator() -> Accelerator {
    match vram_snapshot().map(|s| s.source) {
        Some(slopflow_core::contracts::VramSource::Nvml) => Accelerator::Cuda,
        _ => Accelerator::Vulkan,
    }
}

/// The plan in force (resolved on first use).
pub fn current_plan(app: &AppHandle) -> Option<ModePlan> {
    if let Some(p) = state().plan.clone() {
        return Some(p);
    }
    replan(app).map(|(p, _)| p)
}

/// Plan + warnings + the VRAM snapshot they were resolved against (diagnostics).
pub fn snapshot() -> (Option<ModePlan>, Vec<ModeWarning>, Option<VramSnapshot>) {
    let s = state();
    (s.plan.clone(), s.warnings.clone(), s.vram)
}

fn inputs(settings: &SlopFlowSettings, vram: Option<VramSnapshot>, gaming: bool) -> ModeInputs {
    let mut i = ModeInputs::new(settings.quality.mode, settings.quality.clone());
    i.vram = vram;
    i.gaming_active = gaming;
    i.estimates = VramEstimates::provisional();
    i
}

/// Resolve the plan from the current settings and VRAM; apply and announce it if it changed.
pub fn replan(app: &AppHandle) -> Option<(ModePlan, Vec<ModeWarning>)> {
    let settings = settings(app)?;
    let vram = vram_snapshot();
    let mut st = state();
    let gaming = st.gaming.as_ref().is_some_and(|g| g.active());
    let (mut plan, warnings) = modes::resolve(&inputs(&settings, vram, gaming));
    // Resolve against what is in VRAM now: our own resident models count as free for us.
    if plan.asr_accelerator != Accelerator::Cpu {
        plan.asr_accelerator = gpu_accelerator();
        if plan.cleanup_model_id.is_some() {
            plan.cleanup_accelerator = plan.asr_accelerator;
        }
    }
    let changed = st.plan.as_ref() != Some(&plan);
    st.plan = Some(plan.clone());
    st.warnings = warnings.clone();
    st.vram = vram;
    drop(st);
    if changed {
        log::info!(
            "SlopFlow mode: {:?} (ASR {} on {}, cleanup {:?} on {:?}, est. {} MiB){}",
            plan.mode,
            plan.asr_model_id,
            if plan.asr_accelerator == Accelerator::Cpu {
                "CPU"
            } else {
                "GPU (Vulkan)"
            },
            plan.cleanup_model_id,
            plan.cleanup_accelerator,
            plan.est_vram_mb,
            if warnings.is_empty() {
                String::new()
            } else {
                format!(" warnings: {warnings:?}")
            }
        );
        apply_asr(app, &plan);
        super::refine::sync(app);
        super::llm::plan_changed(app);
        let _ = app.emit(EVENT_MODE_CHANGED, &plan);
    }
    Some((plan, warnings))
}

/// Make Handy's ASR model and accelerator match the plan. Errors are logged; the current
/// model stays in use.
fn apply_asr(app: &AppHandle, plan: &ModePlan) {
    use crate::settings::{get_settings, write_settings, TranscribeAcceleratorSetting};

    let mut handy = get_settings(app);
    let wanted_acc = match plan.asr_accelerator {
        Accelerator::Cpu => TranscribeAcceleratorSetting::Cpu,
        _ => TranscribeAcceleratorSetting::Auto,
    };
    if handy.transcribe_accelerator != wanted_acc {
        handy.transcribe_accelerator = wanted_acc;
        write_settings(app, handy.clone());
        if let Some(tm) =
            app.try_state::<std::sync::Arc<crate::managers::transcription::TranscriptionManager>>()
        {
            tm.reload_model_on_next_use();
            if wanted_acc == TranscribeAcceleratorSetting::Cpu {
                // Gaming: hand the VRAM back now rather than at the next dictation. Non-blocking;
                // a transcription in progress finishes first, the next one loads on CPU.
                tm.request_unload();
            }
        }
    }

    let Some(mm) = app.try_state::<std::sync::Arc<crate::managers::model::ModelManager>>() else {
        return;
    };
    let asr_id = registry_model_id(&mm, &plan.asr_model_id);
    if handy.selected_model == asr_id {
        return;
    }
    let Some(info) = mm.get_model_info(&asr_id) else {
        log::warn!(
            "SlopFlow mode: ASR model {} is not in the catalogue; keeping {}",
            plan.asr_model_id,
            handy.selected_model
        );
        return;
    };
    if info.is_downloaded {
        switch_asr(app, &asr_id);
        return;
    }
    if info.is_downloading {
        return;
    }
    log::info!(
        "SlopFlow mode: downloading ASR model {} (keeping {} until it is ready)",
        plan.asr_model_id,
        handy.selected_model
    );
    let app = app.clone();
    let planned = plan.asr_model_id.clone();
    let id = asr_id;
    tauri::async_runtime::spawn(async move {
        let mm = app
            .state::<std::sync::Arc<crate::managers::model::ModelManager>>()
            .inner()
            .clone();
        match mm.download_model(&id).await {
            Ok(()) => {
                // Only switch if the plan still wants this model.
                if current_plan(&app).is_some_and(|p| p.asr_model_id == planned) {
                    switch_asr(&app, &id);
                }
            }
            Err(e) => log::warn!("SlopFlow mode: ASR model {id} download failed: {e}"),
        }
    });
}

/// Handy's registry id for a quality-mode ASR id. `slopflow.json` uses the catalogue's short id
/// (`parakeet-unified-en-0.6b`, the Hugging Face repo name without `-gguf`); Handy's registry
/// uses `<repository>/<default file>`. A registry or custom-model id passes through unchanged.
pub(super) fn registry_model_id(mm: &crate::managers::model::ModelManager, id: &str) -> String {
    use crate::managers::model::ModelSource;
    if mm.get_model_info(id).is_some() {
        return id.to_string();
    }
    crate::catalog::CATALOG
        .iter()
        .find(|d| match &d.source {
            ModelSource::HuggingFace { repo_id, .. } => {
                repo_id
                    .rsplit('/')
                    .next()
                    .and_then(|n| n.strip_suffix("-gguf"))
                    == Some(id)
            }
            _ => false,
        })
        .map(|d| d.id.clone())
        .unwrap_or_else(|| id.to_string())
}

fn switch_asr(app: &AppHandle, id: &str) {
    let app = app.clone();
    let id = id.to_string();
    // Model loads block; keep them off the caller's thread (often the IPC thread).
    std::thread::spawn(move || {
        if let Err(e) = crate::commands::models::switch_active_model(&app, &id) {
            log::warn!("SlopFlow mode: switching ASR to {id} failed: {e}");
        }
    });
}

/// Start the gaming detector loop (auto Gaming on fullscreen apps / VRAM pressure).
pub fn start(app: &AppHandle) {
    let _ = replan(app);
    #[cfg(windows)]
    {
        let app = app.clone();
        let spawned = std::thread::Builder::new()
            .name("slopflow-gaming".into())
            .spawn(move || loop {
                std::thread::sleep(GAMING_POLL);
                gaming_tick(&app);
            });
        if let Err(e) = spawned {
            log::warn!("SlopFlow: gaming detector thread failed to start: {e}");
        }
    }
}

#[cfg(windows)]
fn gaming_tick(app: &AppHandle) {
    let Some(settings) = settings(app) else {
        return;
    };
    let mut st = state();
    if !settings.quality.auto_gaming {
        let was = st.gaming.take().is_some_and(|g| g.active());
        drop(st);
        if was {
            let _ = replan(app);
        }
        return;
    }
    let cfg = GamingConfig::from_quality(&settings.quality, std::process::id());
    let det = st.gaming.get_or_insert_with(|| GamingDetector::new(cfg));
    let before = det.active();
    let fg = slopflow_win::focus::foreground_window_info();
    let vram = vram_snapshot();
    let entered = det.update(now_ms(), fg.as_ref(), vram.as_ref());
    let after = det.active();
    drop(st);
    if let Some(w) = entered {
        log::info!("SlopFlow: entering Gaming automatically ({w:?})");
    }
    if before != after {
        let _ = replan(app);
    }
}
