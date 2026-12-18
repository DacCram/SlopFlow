//! Post-recording refinement: a second, more accurate ASR model re-transcribes the whole
//! recording after release, while the live (streaming) model gives the preview.
//!
//! The mode plan names the model (`ModePlan::refine_model_id`: Max Quality uses Cohere
//! Transcribe 2.0 behind Parakeet's live preview). It runs in its own transcribe.cpp worker
//! process (a second `EngineSupervisor`), kept loaded so a dictation never waits for a load,
//! and is dropped when the plan stops asking for it (Gaming, Balanced, VRAM pressure).
//!
//! Fail-safe: when the refiner is not loaded yet, busy, slower than its budget, fails, or
//! returns nothing, the live model's text stands. English is fixed (as for the live model).

use crate::engine_supervisor::{DeviceSelector, EngineSupervisor, LoadSpec};
use crate::managers::transcription::Transcription;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use transcribe_cpp::{Backend, RunOptions};

struct Refiner {
    engine: EngineSupervisor,
    /// Catalogue id of the loaded model.
    model_id: String,
}

/// The loaded refiner; locked for the whole of a load or a run (a busy refiner is skipped).
static REFINER: Mutex<Option<Arc<Mutex<Refiner>>>> = Mutex::new(None);
/// Catalogue id a load is in progress for.
static LOADING: Mutex<Option<String>> = Mutex::new(None);

/// Least time a refine pass may take; longer recordings get `REFINE_BUDGET_PER_S` more per
/// second of audio.
const REFINE_BUDGET_MIN: Duration = Duration::from_millis(2500);
const REFINE_BUDGET_PER_S: Duration = Duration::from_millis(150);

fn planned_model(app: &AppHandle) -> Option<String> {
    super::modes::current_plan(app)?.refine_model_id
}

fn loaded() -> Option<Arc<Mutex<Refiner>>> {
    REFINER.lock().ok()?.clone()
}

/// Load, swap or drop the refiner to match the current mode plan. Cheap when nothing
/// changes; loads in the background.
pub fn sync(app: &AppHandle) {
    let want = planned_model(app);
    let have = loaded().and_then(|r| r.lock().ok().map(|r| r.model_id.clone()));
    if want == have {
        return;
    }
    if want.is_none() {
        if let Ok(mut r) = REFINER.lock() {
            if r.take().is_some() {
                log::info!("SlopFlow refine: second pass off; refine model unloaded");
            }
        }
        return;
    }
    let want = want.unwrap_or_default();
    {
        let Ok(mut loading) = LOADING.lock() else {
            return;
        };
        if loading.as_deref() == Some(want.as_str()) {
            return;
        }
        *loading = Some(want.clone());
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let result = load(&app, &want);
        if let Ok(mut loading) = LOADING.lock() {
            *loading = None;
        }
        match result {
            Ok(r) => {
                if planned_model(&app).as_deref() == Some(want.as_str()) {
                    if let Ok(mut slot) = REFINER.lock() {
                        *slot = Some(Arc::new(Mutex::new(r)));
                    }
                }
            }
            Err(e) => log::warn!("SlopFlow refine: {want} unavailable ({e}); live text is final"),
        }
    });
}

fn load(app: &AppHandle, model_id: &str) -> Result<Refiner, String> {
    let mm = app
        .try_state::<Arc<crate::managers::model::ModelManager>>()
        .ok_or("model manager not ready")?;
    let id = super::modes::registry_model_id(&mm, model_id);
    let info = mm.get_model_info(&id).ok_or("not in the catalogue")?;
    if !info.is_downloaded {
        if !info.is_downloading {
            log::info!("SlopFlow refine: downloading {model_id}");
            let mm2 = mm.inner().clone();
            let app2 = app.clone();
            let id2 = id.clone();
            tauri::async_runtime::spawn(async move {
                match mm2.download_model(&id2).await {
                    Ok(()) => sync(&app2),
                    Err(e) => log::warn!("SlopFlow refine: download of {id2} failed: {e}"),
                }
            });
        }
        return Err("not downloaded yet".into());
    }
    let path = mm.get_model_path(&id).map_err(|e| e.to_string())?;
    let started = Instant::now();
    let engine = EngineSupervisor::new(true);
    let info = engine
        .load(LoadSpec {
            path,
            backend: Backend::Auto,
            device: DeviceSelector::Auto,
        })
        .map_err(|e| e.to_string())?;
    log::info!(
        "SlopFlow refine: {model_id} loaded on {} in {} ms",
        info.backend,
        started.elapsed().as_millis()
    );
    Ok(Refiner {
        engine,
        model_id: model_id.to_string(),
    })
}

/// Whether the caller should keep a copy of the recording for [`apply`].
pub fn wants_audio(_app: &AppHandle) -> bool {
    loaded().is_some()
}

/// Replace the live transcript with the refiner's, when there is one in time.
pub fn apply(
    app: &AppHandle,
    live: anyhow::Result<Transcription>,
    audio: Option<Vec<f32>>,
) -> anyhow::Result<Transcription> {
    let live = live?;
    let Some(audio) = audio.filter(|a| !a.is_empty()) else {
        return Ok(live);
    };
    match refine(app, audio) {
        Some(text) if !text.trim().is_empty() => Ok(Transcription {
            text,
            language: live.language,
        }),
        _ => Ok(live),
    }
}

fn refine(_app: &AppHandle, audio: Vec<f32>) -> Option<String> {
    let refiner = loaded()?;
    let secs = audio.len() as f64 / 16_000.0;
    let budget = REFINE_BUDGET_MIN + REFINE_BUDGET_PER_S.mul_f64(secs);
    let (tx, rx) = mpsc::channel();
    let worker = refiner.clone();
    std::thread::spawn(move || {
        // A refiner still busy with an earlier (timed-out) run is skipped, not waited for.
        let Ok(r) = worker.try_lock() else {
            let _ = tx.send(Err("busy".to_string()));
            return;
        };
        let run = RunOptions {
            language: Some("en".to_string()),
            ..Default::default()
        };
        let started = Instant::now();
        let out = r
            .engine
            .transcribe(audio, run)
            .map(|t| (t.text, started.elapsed()))
            .map_err(|e| e.to_string());
        let _ = tx.send(out);
    });
    match rx.recv_timeout(budget) {
        Ok(Ok((text, took))) => {
            let text = crate::audio_toolkit::text::normalize_transcription_output(text.trim());
            log::info!(
                "SlopFlow refine: {:.1} s of audio re-transcribed in {} ms ({} chars)",
                secs,
                took.as_millis(),
                text.chars().count()
            );
            Some(text)
        }
        Ok(Err(e)) => {
            log::warn!("SlopFlow refine: skipped ({e}); live text is final");
            None
        }
        Err(_) => {
            log::warn!(
                "SlopFlow refine: over its {} ms budget; live text is final",
                budget.as_millis()
            );
            None
        }
    }
}
