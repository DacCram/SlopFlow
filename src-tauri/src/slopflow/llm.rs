//! Cleanup LLM (DECISIONS D-10/D-11): a supervised loopback `llama-server` per the current
//! [`ModePlan`](slopflow_core::contracts::ModePlan), started on demand (pre-warmed at key press
//! for Polished cleanup), stopped after `quality.llmIdleUnloadS` idle seconds or when the plan
//! drops it (Gaming), and tied to SlopFlow's lifetime with a kill-on-close job object.
//!
//! Files (all under `%LOCALAPPDATA%\SlopFlow\llm\`, or `Data\llm\` when portable):
//! `bin\llama-<tag>-<cuda|vulkan>\llama-server.exe` and `models\<file>.gguf`, downloaded by
//! [`download`] from the pinned URLs in `slopflow_core::cleanup::catalog` and kept only if the
//! byte size and SHA-256 match.
//!
//! A promoted personal adapter (`super::training`) replaces the stock weights of its base model.
//!
//! Fail-safe: when anything is missing, still loading or broken, [`backend`] returns `None`
//! and the engine uses deterministic cleanup. A start failure backs off for
//! [`RETRY_AFTER`] before the next attempt.

use super::SlopFlowState;
use futures_util::StreamExt;
use serde::Serialize;
use sha2::{Digest, Sha256};
use slopflow_core::cleanup::catalog::{self, LlmModel, Runtime};
use slopflow_core::cleanup::llm_server::{LlmServer, LlmServerConfig};
use slopflow_core::contracts::{Accelerator, LlmBackend};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

pub const EVENT_DOWNLOAD: &str = "slopflow://llm-download";

/// How long a dictation waits for a server that is still loading before falling back.
const START_WAIT: Duration = Duration::from_millis(1500);
/// First load of a multi-GB model from a cold disk can take a while.
const START_TIMEOUT_MS: u32 = 60_000;
/// Back-off after a failed start.
const RETRY_AFTER: Duration = Duration::from_secs(30);
/// Reaper period (idle unload, crashed child, plan changes).
const REAP_EVERY: Duration = Duration::from_secs(10);

/// What should be running.
#[derive(Debug, Clone, PartialEq)]
struct Want {
    model: &'static LlmModel,
    runtime: Runtime,
    exe: PathBuf,
    model_path: PathBuf,
    speculative: bool,
    idle_unload_s: u32,
    log_file: Option<PathBuf>,
}

enum Slot {
    Idle,
    Starting(Want),
    Running(Want, Arc<LlmServer>),
    Failed(Want, Instant, String),
}

struct Supervisor {
    slot: Mutex<Slot>,
    changed: Condvar,
}

static SUP: LazyLock<Supervisor> = LazyLock::new(|| Supervisor {
    slot: Mutex::new(Slot::Idle),
    changed: Condvar::new(),
});

static DOWNLOADING: AtomicBool = AtomicBool::new(false);

fn llm_dir(app: &AppHandle) -> Option<PathBuf> {
    app.try_state::<SlopFlowState>()?
        .paths
        .as_ref()
        .map(|p| p.llm_dir())
}

fn logs_dir(app: &AppHandle) -> Option<PathBuf> {
    app.try_state::<SlopFlowState>()?
        .paths
        .as_ref()
        .map(|p| p.logs_dir())
}

fn runtime_dir(dir: &Path, rt: Runtime) -> PathBuf {
    dir.join("bin").join(rt.dir_name())
}

fn runtime_exe(dir: &Path, rt: Runtime) -> PathBuf {
    runtime_dir(dir, rt).join("llama-server.exe")
}

fn model_path(dir: &Path, m: &LlmModel) -> PathBuf {
    dir.join("models").join(m.file)
}

fn runtime_ready(dir: &Path, rt: Runtime) -> bool {
    runtime_exe(dir, rt).is_file()
}

fn model_ready(dir: &Path, m: &LlmModel) -> bool {
    std::fs::metadata(model_path(dir, m)).is_ok_and(|md| md.len() == m.size_bytes)
}

/// Runtime this machine should download: CUDA on NVIDIA (NVML present), else Vulkan.
fn preferred_runtime() -> Runtime {
    match super::modes::gpu_accelerator() {
        Accelerator::Cuda => Runtime::Cuda,
        _ => Runtime::Vulkan,
    }
}

/// The plan's cleanup model, if any.
fn plan_model(app: &AppHandle) -> Option<(&'static LlmModel, Accelerator)> {
    let plan = super::modes::current_plan(app)?;
    let id = plan.cleanup_model_id.as_deref()?;
    let model = catalog::model(id).or_else(|| {
        log::warn!("SlopFlow LLM: unknown cleanup model id {id:?}; deterministic cleanup only");
        None
    })?;
    Some((model, plan.cleanup_accelerator))
}

/// What the current plan wants running, if its files are present.
fn want(app: &AppHandle) -> Option<Want> {
    let (model, acc) = plan_model(app)?;
    let dir = llm_dir(app)?;
    let preferred = Runtime::for_accelerator(acc)?;
    let other = match preferred {
        Runtime::Cuda => Runtime::Vulkan,
        Runtime::Vulkan => Runtime::Cuda,
    };
    let runtime = [preferred, other]
        .into_iter()
        .find(|rt| runtime_ready(&dir, *rt))?;
    // A promoted personal adapter (merged GGUF) replaces the stock weights of its base model.
    let weights = match super::training::active_gguf(app, model.id) {
        Some(adapter) => adapter,
        None if model_ready(&dir, model) => model_path(&dir, model),
        None => return None,
    };
    let settings = app.try_state::<SlopFlowState>()?.settings();
    Some(Want {
        model,
        runtime,
        exe: runtime_exe(&dir, runtime),
        model_path: weights,
        speculative: settings.quality.speculative_decoding,
        idle_unload_s: settings.quality.llm_idle_unload_s,
        log_file: logs_dir(app).map(|d| d.join("llama-server.log")),
    })
}

fn config(w: &Want) -> LlmServerConfig {
    let mut cfg = LlmServerConfig::new(w.exe.clone(), w.model_path.clone());
    cfg.gpu_layers = 99;
    cfg.ctx = catalog::CONTEXT_TOKENS;
    cfg.extra_args = catalog::server_args();
    cfg.idle_unload_s = w.idle_unload_s;
    cfg.speculative = w.speculative;
    cfg.spec_args = catalog::spec_args();
    cfg.start_timeout_ms = START_TIMEOUT_MS;
    cfg.log_file = w.log_file.clone();
    if let Some(dir) = w.log_file.as_ref().and_then(|f| f.parent()) {
        let _ = std::fs::create_dir_all(dir);
    }
    cfg
}

fn lock() -> std::sync::MutexGuard<'static, Slot> {
    SUP.slot.lock().unwrap_or_else(|e| e.into_inner())
}

/// Start `w` on a background thread (the caller holds the lock and has set `Starting(w)`).
/// Returns false if the thread could not be created.
fn spawn_start(w: Want) -> bool {
    let spawned = std::thread::Builder::new()
        .name("slopflow-llm-start".into())
        .spawn(move || {
            let t0 = Instant::now();
            let result = LlmServer::start_with(&config(&w), |pid| {
                #[cfg(windows)]
                if !slopflow_win::process::kill_on_exit(pid) {
                    log::warn!("SlopFlow LLM: could not tie llama-server ({pid}) to SlopFlow");
                }
                #[cfg(not(windows))]
                let _ = pid;
            });
            let mut g = lock();
            let still_wanted = matches!(&*g, Slot::Starting(cur) if *cur == w);
            match result {
                Ok(server) if still_wanted => {
                    log::info!(
                        "SlopFlow LLM: {} ready on 127.0.0.1:{} ({}, {} ms)",
                        w.model.id,
                        server.port(),
                        w.runtime.id(),
                        t0.elapsed().as_millis()
                    );
                    *g = Slot::Running(w, Arc::new(server));
                }
                Ok(server) => {
                    server.stop();
                }
                Err(e) => {
                    log::warn!(
                        "SlopFlow LLM: {} failed to start on {}: {e}",
                        w.model.id,
                        w.runtime.id()
                    );
                    if still_wanted {
                        *g = Slot::Failed(w, Instant::now(), e.to_string());
                    }
                }
            }
            SUP.changed.notify_all();
        });
    match spawned {
        Ok(_) => true,
        Err(e) => {
            log::warn!("SlopFlow LLM: start thread failed: {e}");
            false
        }
    }
}

/// Make the slot converge on `w`; wait up to `wait` for it to be running.
fn ensure(w: &Want, wait: Duration) -> Option<Arc<LlmServer>> {
    let deadline = Instant::now() + wait;
    let mut g = lock();
    loop {
        match &*g {
            Slot::Running(cur, server) if cur == w && server.is_running() => {
                return Some(server.clone());
            }
            Slot::Running(_, server) => {
                // Wrong model/runtime, or the child died: replace it.
                server.stop();
                *g = Slot::Idle;
                continue;
            }
            Slot::Failed(cur, at, _) if cur == w && at.elapsed() < RETRY_AFTER => return None,
            Slot::Starting(cur) if cur == w => {}
            // Idle, failed long enough ago, or another plan's start still loading (that one
            // is dropped when it finishes).
            _ => {
                *g = Slot::Starting(w.clone());
                if !spawn_start(w.clone()) {
                    *g = Slot::Idle;
                    return None;
                }
            }
        }
        let now = Instant::now();
        if now >= deadline {
            return None;
        }
        g = SUP
            .changed
            .wait_timeout(g, deadline - now)
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
}

/// The cleanup backend for a Polished dictation now, if the plan has an LLM and it is (or
/// becomes within [`START_WAIT`]) ready. Never blocks longer than that.
pub fn backend(app: &AppHandle) -> Option<Arc<dyn LlmBackend>> {
    let w = want(app)?;
    ensure(&w, START_WAIT).map(|s| s as Arc<dyn LlmBackend>)
}

/// Start loading the planned model without waiting (called at key press for Polished).
pub fn prewarm(app: &AppHandle) {
    if let Some(w) = want(app) {
        let _ = ensure(&w, Duration::ZERO);
    }
}

/// Stop the server if the new plan no longer wants it (Gaming, other model). Called by
/// `modes::replan` on every plan change; the next dictation starts the right one.
pub fn plan_changed(app: &AppHandle) {
    let w = want(app);
    let mut g = lock();
    let keep = match (&*g, &w) {
        (Slot::Running(cur, _), Some(w)) | (Slot::Starting(cur), Some(w)) => cur == w,
        (Slot::Idle, _) => true,
        _ => false,
    };
    if !keep {
        if let Slot::Running(_, server) = &*g {
            server.stop();
        }
        *g = Slot::Idle;
        SUP.changed.notify_all();
    }
}

/// Model id of the running server (recorded with each dictation that used it).
pub fn running_model_id() -> Option<String> {
    match &*lock() {
        Slot::Running(w, s) if s.is_running() => Some(w.model.id.to_string()),
        _ => None,
    }
}

pub fn is_running() -> bool {
    running_model_id().is_some()
}

/// Background reaper: idle unload, crashed children, plan drift.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("slopflow-llm-reaper".into())
        .spawn(move || loop {
            std::thread::sleep(REAP_EVERY);
            let wanted = want(&app);
            let mut g = lock();
            if let Slot::Running(cur, server) = &*g {
                let reason = if !server.is_running() {
                    Some("process exited")
                } else if server.should_unload(server.now_ms()) {
                    Some("idle")
                } else if wanted.as_ref() != Some(cur) {
                    Some("plan changed")
                } else {
                    None
                };
                if let Some(reason) = reason {
                    log::info!("SlopFlow LLM: stopping {} ({reason})", cur.model.id);
                    server.stop();
                    *g = Slot::Idle;
                    SUP.changed.notify_all();
                }
            }
        });
    if let Err(e) = spawned {
        log::warn!("SlopFlow LLM: reaper thread failed to start: {e}");
    }
}

// ---------------------------------------------------------------------------------------------
// Status + download (IPC)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmModelStatus {
    pub id: String,
    pub name: String,
    pub size_bytes: u64,
    pub license: String,
    pub vram_mb: u32,
    pub ready: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmStatus {
    /// `cuda` or `vulkan`: the llama.cpp build this machine uses.
    pub runtime: String,
    pub runtime_ready: bool,
    pub runtime_download_bytes: u64,
    /// The current plan's cleanup model (None in Gaming or with no LLM configured).
    pub plan_model_id: Option<String>,
    pub models: Vec<LlmModelStatus>,
    pub running: bool,
    pub running_model_id: Option<String>,
    pub downloading: bool,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub item: String,
    pub received_bytes: u64,
    pub total_bytes: u64,
    pub done: bool,
    pub error: Option<String>,
}

pub fn status(app: &AppHandle) -> LlmStatus {
    let dir = llm_dir(app);
    let rt = preferred_runtime();
    let ready = |f: &dyn Fn(&Path) -> bool| dir.as_deref().is_some_and(f);
    let last_error = match &*lock() {
        Slot::Failed(_, _, e) => Some(e.clone()),
        _ => None,
    };
    LlmStatus {
        runtime: rt.id().to_string(),
        runtime_ready: ready(&|d| runtime_ready(d, rt)),
        runtime_download_bytes: rt.download_bytes(),
        plan_model_id: plan_model(app).map(|(m, _)| m.id.to_string()),
        models: catalog::MODELS
            .iter()
            .map(|m| LlmModelStatus {
                id: m.id.to_string(),
                name: m.name.to_string(),
                size_bytes: m.size_bytes,
                license: m.license.to_string(),
                vram_mb: m.vram_mb,
                ready: ready(&|d| model_ready(d, m)),
            })
            .collect(),
        running: is_running(),
        running_model_id: running_model_id(),
        downloading: DOWNLOADING.load(Ordering::Acquire),
        last_error,
    }
}

struct DownloadGuard;

impl Drop for DownloadGuard {
    fn drop(&mut self) {
        DOWNLOADING.store(false, Ordering::Release);
    }
}

fn emit(app: &AppHandle, p: DownloadProgress) {
    let _ = app.emit(EVENT_DOWNLOAD, p);
}

/// Download (and verify) the llama.cpp runtime for this machine plus one cleanup model:
/// `model_id`, else the plan's model, else the Balanced default.
pub async fn download(app: AppHandle, model_id: Option<String>) -> Result<LlmStatus, String> {
    if DOWNLOADING.swap(true, Ordering::AcqRel) {
        return Err("a cleanup-model download is already running".into());
    }
    let _guard = DownloadGuard;
    let dir = llm_dir(&app).ok_or("no SlopFlow data directory")?;
    let model = match model_id.as_deref() {
        Some(id) => catalog::model(id).ok_or_else(|| format!("unknown cleanup model {id}"))?,
        None => match plan_model(&app) {
            Some((m, _)) => m,
            None => {
                let s = app
                    .try_state::<SlopFlowState>()
                    .map(|s| s.settings())
                    .unwrap_or_default();
                s.quality
                    .balanced_cleanup
                    .as_deref()
                    .and_then(catalog::model)
                    .ok_or("no cleanup model configured")?
            }
        },
    };
    let rt = preferred_runtime();
    let result = async {
        if !runtime_ready(&dir, rt) {
            install_runtime(&app, &dir, rt).await?;
        }
        if !model_ready(&dir, model) {
            let dest = model_path(&dir, model);
            fetch(
                &app,
                model.name,
                model.url,
                &dest,
                model.size_bytes,
                model.sha256,
            )
            .await?;
        }
        Ok::<(), String>(())
    }
    .await;
    if let Err(e) = &result {
        emit(
            &app,
            DownloadProgress {
                item: model.name.to_string(),
                received_bytes: 0,
                total_bytes: 0,
                done: true,
                error: Some(e.clone()),
            },
        );
        return Err(e.clone());
    }
    // A start that failed for lack of these files may retry at once.
    {
        let mut g = lock();
        if matches!(&*g, Slot::Failed(..)) {
            *g = Slot::Idle;
        }
    }
    Ok(status(&app))
}

async fn install_runtime(app: &AppHandle, dir: &Path, rt: Runtime) -> Result<(), String> {
    let dl = dir.join("dl");
    let staging = dir.join("bin").join(format!("{}.partial", rt.dir_name()));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| format!("create {}: {e}", staging.display()))?;
    for asset in rt.assets() {
        let zip = dl.join(asset.name);
        fetch(
            app,
            asset.name,
            asset.url,
            &zip,
            asset.size_bytes,
            asset.sha256,
        )
        .await?;
        extract_zip(&zip, &staging)?;
        let _ = std::fs::remove_file(&zip);
    }
    if !staging.join("llama-server.exe").is_file() {
        return Err("llama-server.exe missing from the downloaded runtime".into());
    }
    let final_dir = runtime_dir(dir, rt);
    let _ = std::fs::remove_dir_all(&final_dir);
    std::fs::rename(&staging, &final_dir).map_err(|e| format!("install runtime: {e}"))?;
    Ok(())
}

/// Unpack with Windows' own `tar.exe` (bsdtar, reads zip): no extra dependency.
fn extract_zip(zip: &Path, into: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let tar = Path::new(&root).join("System32").join("tar.exe");
        let out = std::process::Command::new(&tar)
            .arg("-xf")
            .arg(zip)
            .arg("-C")
            .arg(into)
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .output()
            .map_err(|e| format!("run {}: {e}", tar.display()))?;
        if !out.status.success() {
            return Err(format!(
                "unpacking {} failed: {}",
                zip.display(),
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (zip, into);
        Err("the cleanup LLM runtime is only packaged for Windows".into())
    }
}

/// Stream `url` to `dest`, verifying byte size and SHA-256; nothing is kept on mismatch.
async fn fetch(
    app: &AppHandle,
    item: &str,
    url: &str,
    dest: &Path,
    size: u64,
    sha256: &str,
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    let part = dest.with_extension("part");
    let client = reqwest::Client::builder()
        .user_agent("SlopFlow")
        .connect_timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("download {item}: {e}"))?;
    let mut file =
        std::fs::File::create(&part).map_err(|e| format!("create {}: {e}", part.display()))?;
    let mut hasher = Sha256::new();
    let mut received: u64 = 0;
    let mut last_emit = Instant::now();
    let mut stream = resp.bytes_stream();
    let mut outcome: Result<(), String> = Ok(());
    while let Some(chunk) = stream.next().await {
        let chunk = match chunk {
            Ok(c) => c,
            Err(e) => {
                outcome = Err(format!("download {item}: {e}"));
                break;
            }
        };
        if let Err(e) = file.write_all(&chunk) {
            outcome = Err(format!("write {}: {e}", part.display()));
            break;
        }
        hasher.update(&chunk);
        received += chunk.len() as u64;
        if received > size {
            outcome = Err(format!("{item}: more data than expected"));
            break;
        }
        if last_emit.elapsed() >= Duration::from_millis(250) {
            last_emit = Instant::now();
            emit(
                app,
                DownloadProgress {
                    item: item.to_string(),
                    received_bytes: received,
                    total_bytes: size,
                    done: false,
                    error: None,
                },
            );
        }
    }
    if outcome.is_ok() {
        outcome = file.flush().map_err(|e| e.to_string());
    }
    drop(file);
    let digest: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let verified = outcome.and_then(|()| {
        if received != size {
            Err(format!("{item}: got {received} bytes, expected {size}"))
        } else if !digest.eq_ignore_ascii_case(sha256) {
            Err(format!("{item}: SHA-256 mismatch"))
        } else {
            Ok(())
        }
    });
    if let Err(e) = verified {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, dest).map_err(|e| format!("install {}: {e}", dest.display()))?;
    emit(
        app,
        DownloadProgress {
            item: item.to_string(),
            received_bytes: received,
            total_bytes: size,
            done: true,
            error: None,
        },
    );
    Ok(())
}
