//! Deep-loop training support (D-16): the registry of trained cleanup-LLM adapters/models and a
//! pure builder for the trainer's command lines. No process spawning and no clocks here; the
//! Tauri glue spawns the commands and supplies timestamps.
//!
//! Gate decisions come from `core::eval`; this module only records them and refuses to promote
//! anything that was not approved by the gate.

use crate::contracts::{EvalMetrics, GateDecision, Millis};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const REGISTRY_FILE: &str = "adapters.json";
pub const REGISTRY_VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum TrainingError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unknown adapter id: {0}")]
    UnknownId(String),
    #[error("duplicate adapter id: {0}")]
    DuplicateId(String),
    #[error("adapter {0} was not approved by the hold-out gate")]
    NotApproved(String),
    #[error("adapter {0} is {1:?} and cannot be promoted")]
    BadStatus(String, AdapterStatus),
}

pub type Result<T> = std::result::Result<T, TrainingError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AdapterStatus {
    Candidate,
    Active,
    Retired,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdapterRecord {
    pub id: String,
    pub created_at: Millis,
    pub base_model: String,
    pub gguf_path: PathBuf,
    pub manifest_path: PathBuf,
    pub holdout_metrics: EvalMetrics,
    pub active_metrics_at_train: EvalMetrics,
    pub decision: GateDecision,
    pub status: AdapterStatus,
}

impl AdapterRecord {
    pub fn is_approved(&self) -> bool {
        matches!(self.decision, GateDecision::Promote { .. })
    }
}

/// `adapters.json` in `trainer_dir`. `history` is the activation stack (oldest first); its last
/// entry is the current active adapter, used by [`Registry::rollback`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Registry {
    pub version: u32,
    #[serde(default)]
    pub adapters: Vec<AdapterRecord>,
    #[serde(default)]
    pub history: Vec<String>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            version: REGISTRY_VERSION,
            adapters: Vec::new(),
            history: Vec::new(),
        }
    }
}

impl Registry {
    pub fn path(trainer_dir: &Path) -> PathBuf {
        trainer_dir.join(REGISTRY_FILE)
    }

    /// Load; a missing file is an empty registry.
    pub fn load(trainer_dir: &Path) -> Result<Self> {
        match fs::read_to_string(Self::path(trainer_dir)) {
            Ok(s) => Ok(serde_json::from_str(&s)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Atomic save: write a temp file next to the target, fsync, then rename over it.
    pub fn save(&self, trainer_dir: &Path) -> Result<()> {
        fs::create_dir_all(trainer_dir)?;
        let target = Self::path(trainer_dir);
        let tmp = trainer_dir.join(format!("{REGISTRY_FILE}.tmp"));
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(serde_json::to_string_pretty(self)?.as_bytes())?;
            f.write_all(b"\n")?;
            f.sync_all()?;
        }
        fs::rename(&tmp, &target)?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&AdapterRecord> {
        self.adapters.iter().find(|a| a.id == id)
    }

    pub fn active(&self) -> Option<&AdapterRecord> {
        self.adapters
            .iter()
            .find(|a| a.status == AdapterStatus::Active)
    }

    /// Register a new trained model. Status is forced from the gate decision: `Promote` becomes
    /// `Candidate` (awaiting the user's/glue's promote), `Reject` becomes `Rejected`.
    pub fn add(&mut self, mut rec: AdapterRecord) -> Result<()> {
        if self.get(&rec.id).is_some() {
            return Err(TrainingError::DuplicateId(rec.id));
        }
        rec.status = if rec.is_approved() {
            AdapterStatus::Candidate
        } else {
            AdapterStatus::Rejected
        };
        self.adapters.push(rec);
        Ok(())
    }

    /// Make `id` the active model; the previous active one becomes `Retired`.
    /// Only gate-approved `Candidate`/`Retired` records can be promoted.
    pub fn promote(&mut self, id: &str) -> Result<()> {
        let rec = self
            .get(id)
            .ok_or_else(|| TrainingError::UnknownId(id.into()))?;
        if !rec.is_approved() {
            return Err(TrainingError::NotApproved(id.into()));
        }
        match rec.status {
            AdapterStatus::Candidate | AdapterStatus::Retired => {}
            s => return Err(TrainingError::BadStatus(id.into(), s)),
        }
        for a in &mut self.adapters {
            if a.status == AdapterStatus::Active {
                a.status = AdapterStatus::Retired;
            }
            if a.id == id {
                a.status = AdapterStatus::Active;
            }
        }
        self.history.retain(|h| h != id);
        self.history.push(id.to_string());
        Ok(())
    }

    /// One-click rollback: retire the current active model and re-activate the most recently
    /// active earlier one that still exists. Returns the re-activated id, or `None` when there is
    /// no earlier model (then the active model is retired too, i.e. back to the stock cleanup LLM).
    pub fn rollback(&mut self) -> Option<String> {
        let current = self.active()?.id.clone();
        self.history.retain(|h| *h != current);
        let prev = self
            .history
            .iter()
            .rev()
            .find(|h| {
                self.get(h)
                    .map(|a| a.status == AdapterStatus::Retired)
                    .unwrap_or(false)
            })
            .cloned();
        for a in &mut self.adapters {
            if a.id == current {
                a.status = AdapterStatus::Retired;
            }
            if Some(&a.id) == prev.as_ref() {
                a.status = AdapterStatus::Active;
            }
        }
        if let Some(p) = &prev {
            self.history.retain(|h| h != p);
            self.history.push(p.clone());
        }
        prev
    }

    /// Remove a non-active record (e.g. user deletes a rejected candidate).
    pub fn remove(&mut self, id: &str) -> Result<AdapterRecord> {
        let idx = self
            .adapters
            .iter()
            .position(|a| a.id == id)
            .ok_or_else(|| TrainingError::UnknownId(id.into()))?;
        if self.adapters[idx].status == AdapterStatus::Active {
            return Err(TrainingError::BadStatus(id.into(), AdapterStatus::Active));
        }
        self.history.retain(|h| h != id);
        Ok(self.adapters.remove(idx))
    }
}

// ---------------------------------------------------------------------------------------------
// Trainer command lines
// ---------------------------------------------------------------------------------------------

/// A process invocation for the glue to spawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrainCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Working directory: the folder containing the `slopflow_trainer` package.
    pub cwd: PathBuf,
}

/// Builds `python -m slopflow_trainer <step> ...` invocations.
#[derive(Debug, Clone)]
pub struct TrainCommandBuilder {
    pub python: PathBuf,
    pub package_dir: PathBuf,
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

impl TrainCommandBuilder {
    pub fn new(python: PathBuf, package_dir: PathBuf) -> Self {
        Self {
            python,
            package_dir,
        }
    }

    /// Default venv interpreter location under `trainer_dir` (Windows layout).
    pub fn venv_python(trainer_dir: &Path) -> PathBuf {
        trainer_dir.join("venv").join("Scripts").join("python.exe")
    }

    fn cmd(&self, step: &str, rest: Vec<String>) -> TrainCommand {
        let mut args = vec!["-m".into(), "slopflow_trainer".into(), step.into()];
        args.extend(rest);
        TrainCommand {
            program: self.python.clone(),
            args,
            cwd: self.package_dir.clone(),
        }
    }

    pub fn prepare(&self, export: &Path, out: &Path, holdout: f32, seed: u64) -> TrainCommand {
        self.cmd(
            "prepare",
            vec![
                "--export".into(),
                s(export),
                "--out".into(),
                s(out),
                "--holdout".into(),
                holdout.to_string(),
                "--seed".into(),
                seed.to_string(),
            ],
        )
    }

    pub fn train(&self, data: &Path, base: &Path, out: &Path, epochs: Option<u32>) -> TrainCommand {
        let mut r = vec![
            "--data".into(),
            s(data),
            "--base".into(),
            s(base),
            "--out".into(),
            s(out),
        ];
        if let Some(e) = epochs {
            r.push("--epochs".into());
            r.push(e.to_string());
        }
        self.cmd("train", r)
    }

    pub fn eval(&self, data: &Path, adapter: &Path, out_jsonl: &Path) -> TrainCommand {
        self.cmd(
            "eval",
            vec![
                "--data".into(),
                s(data),
                "--adapter".into(),
                s(adapter),
                "--out".into(),
                s(out_jsonl),
            ],
        )
    }

    pub fn export(&self, adapter: &Path, out_gguf: &Path, llama_cpp: &Path) -> TrainCommand {
        self.cmd(
            "export",
            vec![
                "--adapter".into(),
                s(adapter),
                "--out".into(),
                s(out_gguf),
                "--llama-cpp".into(),
                s(llama_cpp),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics(wer: f32) -> EvalMetrics {
        EvalMetrics {
            samples: 40,
            wer,
            ..Default::default()
        }
    }

    fn rec(id: &str, approved: bool) -> AdapterRecord {
        AdapterRecord {
            id: id.into(),
            created_at: 1000,
            base_model: "qwen".into(),
            gguf_path: PathBuf::from(format!("{id}.gguf")),
            manifest_path: PathBuf::from(format!("{id}/slopflow_manifest.json")),
            holdout_metrics: metrics(0.05),
            active_metrics_at_train: metrics(0.08),
            decision: if approved {
                GateDecision::Promote {
                    summary: "better".into(),
                }
            } else {
                GateDecision::Reject {
                    reasons: vec!["wer".into()],
                }
            },
            status: AdapterStatus::Candidate,
        }
    }

    fn ids(r: &Registry, st: AdapterStatus) -> Vec<String> {
        r.adapters
            .iter()
            .filter(|a| a.status == st)
            .map(|a| a.id.clone())
            .collect()
    }

    #[test]
    fn load_missing_is_empty() {
        let d = tempfile::tempdir().unwrap();
        let r = Registry::load(d.path()).unwrap();
        assert_eq!(r, Registry::default());
        assert!(r.active().is_none());
    }

    #[test]
    fn save_load_round_trip_and_no_temp_left() {
        let d = tempfile::tempdir().unwrap();
        let mut r = Registry::default();
        r.add(rec("a", true)).unwrap();
        r.add(rec("b", false)).unwrap();
        r.promote("a").unwrap();
        r.save(d.path()).unwrap();
        assert_eq!(Registry::load(d.path()).unwrap(), r);
        assert!(!d.path().join("adapters.json.tmp").exists());
        r.save(d.path()).unwrap(); // overwrite works
    }

    #[test]
    fn save_creates_missing_dir() {
        let d = tempfile::tempdir().unwrap();
        let nested = d.path().join("x").join("trainer");
        Registry::default().save(&nested).unwrap();
        assert!(Registry::path(&nested).exists());
    }

    #[test]
    fn corrupt_file_is_an_error_not_silent_reset() {
        let d = tempfile::tempdir().unwrap();
        fs::write(Registry::path(d.path()), "{ nope").unwrap();
        assert!(matches!(
            Registry::load(d.path()),
            Err(TrainingError::Json(_))
        ));
    }

    #[test]
    fn add_sets_status_from_gate() {
        let mut r = Registry::default();
        let mut a = rec("a", true);
        a.status = AdapterStatus::Active; // caller cannot smuggle a status in
        r.add(a).unwrap();
        r.add(rec("b", false)).unwrap();
        assert_eq!(ids(&r, AdapterStatus::Candidate), vec!["a"]);
        assert_eq!(ids(&r, AdapterStatus::Rejected), vec!["b"]);
        assert!(r.active().is_none());
    }

    #[test]
    fn add_rejects_duplicate_id() {
        let mut r = Registry::default();
        r.add(rec("a", true)).unwrap();
        assert!(matches!(
            r.add(rec("a", true)),
            Err(TrainingError::DuplicateId(_))
        ));
    }

    #[test]
    fn promote_activates_and_retires_previous() {
        let mut r = Registry::default();
        r.add(rec("a", true)).unwrap();
        r.add(rec("b", true)).unwrap();
        r.promote("a").unwrap();
        assert_eq!(r.active().unwrap().id, "a");
        r.promote("b").unwrap();
        assert_eq!(r.active().unwrap().id, "b");
        assert_eq!(ids(&r, AdapterStatus::Retired), vec!["a"]);
        assert_eq!(r.history, vec!["a", "b"]);
    }

    #[test]
    fn promote_refuses_rejected_unknown_and_active() {
        let mut r = Registry::default();
        r.add(rec("bad", false)).unwrap();
        r.add(rec("a", true)).unwrap();
        assert!(matches!(
            r.promote("bad"),
            Err(TrainingError::NotApproved(_))
        ));
        assert!(matches!(r.promote("zzz"), Err(TrainingError::UnknownId(_))));
        r.promote("a").unwrap();
        assert!(matches!(
            r.promote("a"),
            Err(TrainingError::BadStatus(_, AdapterStatus::Active))
        ));
        assert_eq!(r.active().unwrap().id, "a");
    }

    #[test]
    fn promote_refuses_if_status_forced_rejected_even_when_approved() {
        let mut r = Registry::default();
        r.add(rec("a", true)).unwrap();
        r.adapters[0].status = AdapterStatus::Rejected;
        assert!(matches!(
            r.promote("a"),
            Err(TrainingError::BadStatus(_, AdapterStatus::Rejected))
        ));
    }

    #[test]
    fn rollback_reactivates_previous() {
        let mut r = Registry::default();
        for id in ["a", "b", "c"] {
            r.add(rec(id, true)).unwrap();
        }
        r.promote("a").unwrap();
        r.promote("b").unwrap();
        r.promote("c").unwrap();
        assert_eq!(r.rollback().as_deref(), Some("b"));
        assert_eq!(r.active().unwrap().id, "b");
        assert_eq!(r.get("c").unwrap().status, AdapterStatus::Retired);
        assert_eq!(r.rollback().as_deref(), Some("a"));
        assert_eq!(r.active().unwrap().id, "a");
    }

    #[test]
    fn rollback_with_no_previous_retires_active() {
        let mut r = Registry::default();
        r.add(rec("a", true)).unwrap();
        r.promote("a").unwrap();
        assert_eq!(r.rollback(), None);
        assert!(r.active().is_none());
        assert_eq!(r.get("a").unwrap().status, AdapterStatus::Retired);
        assert_eq!(r.rollback(), None); // nothing active: no-op
    }

    #[test]
    fn rollback_skips_removed_and_can_repromote() {
        let mut r = Registry::default();
        for id in ["a", "b", "c"] {
            r.add(rec(id, true)).unwrap();
        }
        r.promote("a").unwrap();
        r.promote("b").unwrap();
        r.promote("c").unwrap();
        r.remove("b").unwrap();
        assert_eq!(r.rollback().as_deref(), Some("a"));
        r.promote("c").unwrap(); // retired approved model can come back
        assert_eq!(r.active().unwrap().id, "c");
    }

    #[test]
    fn remove_refuses_active() {
        let mut r = Registry::default();
        r.add(rec("a", true)).unwrap();
        r.promote("a").unwrap();
        assert!(r.remove("a").is_err());
        assert!(r.get("a").is_some());
    }

    #[test]
    fn json_shape_is_camel_case() {
        let mut r = Registry::default();
        r.add(rec("a", true)).unwrap();
        let v = serde_json::to_value(&r).unwrap();
        let a = &v["adapters"][0];
        assert_eq!(a["baseModel"], "qwen");
        assert_eq!(a["status"], "candidate");
        assert_eq!(a["decision"]["kind"], "promote");
        assert!(a["holdoutMetrics"]["zeroEditRate"].is_number());
        assert!(a["activeMetricsAtTrain"].is_object());
        assert_eq!(v["version"], 1);
    }

    #[test]
    fn train_commands_have_exact_argv() {
        let b = TrainCommandBuilder::new(PathBuf::from("py.exe"), PathBuf::from("trainer"));
        let c = b.prepare(Path::new("e.jsonl"), Path::new("d"), 0.18, 7);
        assert_eq!(c.program, PathBuf::from("py.exe"));
        assert_eq!(c.cwd, PathBuf::from("trainer"));
        assert_eq!(
            c.args,
            [
                "-m",
                "slopflow_trainer",
                "prepare",
                "--export",
                "e.jsonl",
                "--out",
                "d",
                "--holdout",
                "0.18",
                "--seed",
                "7"
            ]
        );
        let t = b.train(Path::new("d"), Path::new("base"), Path::new("ad"), Some(2));
        assert_eq!(
            t.args,
            [
                "-m",
                "slopflow_trainer",
                "train",
                "--data",
                "d",
                "--base",
                "base",
                "--out",
                "ad",
                "--epochs",
                "2"
            ]
        );
        assert!(!b
            .train(Path::new("d"), Path::new("b"), Path::new("a"), None)
            .args
            .contains(&"--epochs".to_string()));
        let e = b.eval(Path::new("d"), Path::new("ad"), Path::new("o.jsonl"));
        assert_eq!(e.args[2], "eval");
        assert_eq!(e.args[e.args.len() - 1], "o.jsonl");
        let x = b.export(Path::new("ad"), Path::new("m.gguf"), Path::new("llama.cpp"));
        assert_eq!(x.args[2], "export");
        assert_eq!(&x.args[x.args.len() - 2..], ["--llama-cpp", "llama.cpp"]);
    }

    #[test]
    fn venv_python_path() {
        let p = TrainCommandBuilder::venv_python(Path::new("T"));
        assert!(p.ends_with("python.exe"));
        assert!(p.starts_with("T"));
    }

    /// The trainer's `prompt.txt` must equal the runtime system prompt (category Other, no extras).
    #[test]
    fn trainer_prompt_matches_runtime_prompt() {
        use crate::cleanup::prompt;
        use crate::contracts::*;
        let req = CleanupRequest {
            raw_text: "x".into(),
            level: CleanupLevel::Polished,
            category: AppCategory::Other,
            literal: false,
            few_shots: vec![],
            glossary: vec![],
            text_before_caret: None,
        };
        let runtime = prompt::build(&req).system;
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../trainer/slopflow_trainer/prompt.txt");
        let file = fs::read_to_string(path).unwrap();
        assert_eq!(file.trim_end_matches('\n'), runtime);
        assert!(!file.contains('\r'));
    }

    /// The trainer must present examples exactly as the runtime does: same fixed shots, same
    /// `<transcript>` wrapping.
    #[test]
    fn trainer_shots_and_wrapping_match_runtime() {
        use crate::cleanup::prompt;
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../trainer/slopflow_trainer/data.py");
        let src = fs::read_to_string(path).unwrap();
        for (heard, intended) in prompt::DEFAULT_SHOTS {
            assert!(src.contains(heard), "trainer is missing shot {heard:?}");
            assert!(
                src.contains(intended),
                "trainer is missing shot {intended:?}"
            );
        }
        assert_eq!(
            prompt::wrap_transcript("T"),
            "<transcript>\nT\n</transcript>"
        );
        assert!(src.contains(r#"f"<transcript>\n{text}\n</transcript>""#));
    }

    /// Category lines used by the trainer must match the runtime ones.
    #[test]
    fn trainer_category_lines_match_runtime() {
        use crate::cleanup::prompt;
        use crate::contracts::*;
        let cases = [
            (AppCategory::Chat, "a chat message"),
            (AppCategory::Email, "an email"),
            (AppCategory::Docs, "a document"),
            (AppCategory::CodeEditor, "a code editor"),
            (AppCategory::Terminal, "a terminal"),
            (AppCategory::AiPrompt, "a prompt for an AI assistant"),
        ];
        for (cat, phrase) in cases {
            let req = CleanupRequest {
                raw_text: "x".into(),
                level: CleanupLevel::Polished,
                category: cat,
                literal: false,
                few_shots: vec![],
                glossary: vec![],
                text_before_caret: None,
            };
            assert!(prompt::build(&req)
                .system
                .ends_with(&format!("The text will be pasted into {phrase}.")));
        }
    }
}
