//! `SlopFlowSettings` (frozen v1): SlopFlow's own settings, persisted as `slopflow.json` in
//! the config dir. Deliberately separate from Handy's `settings_store.json` (the audit's
//! alternative — one nested field in `AppSettings` — is noted in docs/DECISIONS.md D-07).
//! Every field has a serde default so older/partial files load forward-compatibly.

use crate::contracts::*;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MicSettings {
    pub active_profile: MicProfile,
    pub airpods_endpoint: Option<EndpointIdentity>,
    pub wired_endpoint: Option<EndpointIdentity>,
    pub airpods_hold: AirPodsHoldMode,
    /// Subtle chime when the AirPods mic actually starts delivering audio.
    pub ready_chime: bool,
    pub airpods_preset: AudioPreset,
    pub wired_preset: AudioPreset,
    pub generic_preset: AudioPreset,
    /// Dictate with the wired (Blackwire) mic whenever it is plugged in, so the AirPods stay
    /// in stereo for listening; the AirPods mic is the fallback.
    pub prefer_wired_for_dictation: bool,
    /// Put Windows' default playback device back after the AirPods mic closes (Windows moves
    /// playback to the speakers while the Hands-Free link is up).
    pub restore_output_device: bool,
    /// Never fall back to virtual capture devices (Steam Streaming Microphone, VB-Cable, ...).
    pub skip_virtual_mics: bool,
}

impl Default for MicSettings {
    fn default() -> Self {
        MicSettings {
            active_profile: MicProfile::AirPodsHfp,
            airpods_endpoint: None,
            wired_endpoint: None,
            airpods_hold: AirPodsHoldMode::default(),
            ready_chime: false,
            airpods_preset: AudioPreset::default_for(MicProfile::AirPodsHfp),
            wired_preset: AudioPreset::default_for(MicProfile::WiredUsbWideband),
            generic_preset: AudioPreset::default_for(MicProfile::Generic),
            prefer_wired_for_dictation: false,
            restore_output_device: true,
            skip_virtual_mics: true,
        }
    }
}

impl MicSettings {
    pub fn preset(&self, profile: MicProfile) -> &AudioPreset {
        match profile {
            MicProfile::AirPodsHfp => &self.airpods_preset,
            MicProfile::WiredUsbWideband => &self.wired_preset,
            MicProfile::Generic => &self.generic_preset,
        }
    }
}

/// Model ids are Handy catalog ids (`src-tauri/src/catalog/catalog.json`) for ASR and
/// Per-mode ASR (Handy catalogue ids) and cleanup (`cleanup::catalog` ids). Defaults are the
/// target-hardware measurements in docs/BENCHMARKS.md §2–§5 (DECISIONS D-10).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QualitySettings {
    pub mode: QualityMode,
    pub balanced_asr: String,
    pub balanced_cleanup: Option<String>,
    pub max_asr: String,
    pub max_cleanup: Option<String>,
    pub gaming_asr: String,
    /// Hard cap on SlopFlow's resident VRAM, MiB.
    pub vram_cap_mb: u32,
    pub auto_gaming: bool,
    /// Enter Gaming when system VRAM use exceeds this percent.
    pub gaming_vram_pressure_pct: u8,
    /// Stop the cleanup LLM process after this many idle seconds (0 = never).
    pub llm_idle_unload_s: u32,
    pub speculative_decoding: bool,
    /// Show the live model's text in the overlay while you speak.
    pub live_preview: bool,
    /// Max Quality: re-transcribe the whole recording with this model after release (the live
    /// model gives the preview). `None` = no second pass.
    pub max_refine_asr: Option<String>,
    /// Balanced: optional second pass.
    pub balanced_refine_asr: Option<String>,
}

impl Default for QualitySettings {
    fn default() -> Self {
        QualitySettings {
            mode: QualityMode::MaxQuality,
            balanced_asr: "parakeet-unified-en-0.6b".into(),
            balanced_cleanup: Some("s1-mini-q4km".into()),
            max_asr: "parakeet-unified-en-0.6b".into(),
            max_cleanup: Some("qwen3-4b-2507-q4km".into()),
            gaming_asr: "parakeet-unified-en-0.6b".into(),
            vram_cap_mb: 6500,
            auto_gaming: true,
            gaming_vram_pressure_pct: 85,
            llm_idle_unload_s: 600,
            speculative_decoding: true,
            live_preview: true,
            max_refine_asr: Some("cohere-transcribe-2.0".into()),
            balanced_refine_asr: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CleanupSettings {
    pub level: CleanupLevel,
    pub llm_timeout_ms: u32,
    /// Reject LLM output whose length differs from the deterministic text by more than this.
    pub max_length_drift_pct: u32,
    pub snippets: Vec<Snippet>,
    pub spoken_commands: bool,
}

impl Default for CleanupSettings {
    fn default() -> Self {
        CleanupSettings {
            level: CleanupLevel::Polished,
            llm_timeout_ms: 1200,
            max_length_drift_pct: 40,
            snippets: vec![],
            spoken_commands: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ContextSettings {
    /// Global off-switch for UI Automation context capture.
    pub enabled: bool,
    pub capture_nearby_text: bool,
    /// Lower-case exe names never captured, learned from, or stored.
    pub excluded_processes: Vec<String>,
    /// UIA capture time budget at key press, ms.
    pub capture_budget_ms: u32,
}

impl Default for ContextSettings {
    fn default() -> Self {
        ContextSettings {
            enabled: true,
            capture_nearby_text: true,
            excluded_processes: vec![
                "keepass.exe".into(),
                "keepassxc.exe".into(),
                "1password.exe".into(),
                "bitwarden.exe".into(),
            ],
            capture_budget_ms: 150,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LearningSettings {
    pub enabled: bool,
    pub paused: bool,
    pub store_audio: bool,
    /// Rolling cap for the clips folder, MiB.
    pub audio_cap_mb: u32,
    pub observe_edits: bool,
    pub observe_window_s: u32,
    pub few_shot_k: u32,
    pub glossary_k: u32,
    /// Seeded personal dictionary.
    pub dictionary: Vec<String>,
}

impl Default for LearningSettings {
    fn default() -> Self {
        LearningSettings {
            enabled: true,
            paused: false,
            store_audio: true,
            audio_cap_mb: 5120,
            observe_edits: true,
            observe_window_s: 20,
            few_shot_k: 10,
            glossary_k: 40,
            dictionary: SEED_DICTIONARY.iter().map(|s| s.to_string()).collect(),
        }
    }
}

pub const SEED_DICTIONARY: &[&str] = &[
    "Slopcards",
    "Slopnotes",
    "SlopView",
    "OpenView",
    "Henley",
    "PwC",
    "AC113",
    "AC116",
    "LW1LBS",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PasteSettings {
    pub restore_clipboard: bool,
    /// Mark temporary clipboard writes with ExcludeClipboardContentFromMonitorProcessing /
    /// CanIncludeInClipboardHistory=0 / CanUploadToCloudClipboard=0.
    pub exclude_from_clipboard_history: bool,
    /// Re-check the foreground window before pasting.
    pub verify_focus: bool,
    /// When focus moved during the dictation, paste into the window that has focus now
    /// (unless it is a password field or elevated) instead of withholding.
    pub paste_into_new_focus: bool,
}

impl Default for PasteSettings {
    fn default() -> Self {
        PasteSettings {
            // The transcript stays on the clipboard, so a failed or withheld paste is one Ctrl+V away.
            restore_clipboard: false,
            exclude_from_clipboard_history: true,
            verify_focus: true,
            paste_into_new_focus: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SlopFlowSettings {
    pub contract_version: u32,
    pub ptt: PttConfig,
    pub mic: MicSettings,
    pub quality: QualitySettings,
    pub cleanup: CleanupSettings,
    pub context: ContextSettings,
    pub learning: LearningSettings,
    pub paste: PasteSettings,
    pub profiles: Vec<AppProfile>,
    /// History retention, days (0 = keep forever).
    pub history_retention_days: u32,
    /// Which [`SlopFlowSettings::migrate`] steps a saved file has had (0 = written before
    /// migrations existed).
    #[serde(default)]
    pub settings_rev: u32,
}

impl Default for SlopFlowSettings {
    fn default() -> Self {
        SlopFlowSettings {
            contract_version: CONTRACT_VERSION,
            ptt: PttConfig::default(),
            mic: MicSettings::default(),
            quality: QualitySettings::default(),
            cleanup: CleanupSettings::default(),
            context: ContextSettings::default(),
            learning: LearningSettings::default(),
            paste: PasteSettings::default(),
            profiles: vec![],
            // Every recording is kept: they are the personal test and tuning set.
            history_retention_days: 0,
            settings_rev: SETTINGS_REV,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
}

/// Current [`SlopFlowSettings::settings_rev`].
pub const SETTINGS_REV: u32 = 2;

impl SlopFlowSettings {
    /// Bring a file written by an older build onto the current defaults where those changed
    /// deliberately (not where the user chose otherwise later). Returns true if anything ran.
    pub fn migrate(&mut self) -> bool {
        if self.settings_rev >= SETTINGS_REV {
            return false;
        }
        if self.settings_rev < 2 {
            // Personal defaults after the first week of real use: best quality with a live
            // preview (Parakeet streams while you speak, Cohere 2.0 re-transcribes after
            // release), a 3-minute AirPods mic hold, the transcript left on the clipboard,
            // hands-free double tap, longer holds.
            let q = &mut self.quality;
            q.mode = QualityMode::MaxQuality;
            if q.max_asr == "cohere-transcribe-2.0" {
                q.max_asr = "parakeet-unified-en-0.6b".into();
            }
            q.max_refine_asr = Some("cohere-transcribe-2.0".into());
            q.live_preview = true;
            q.vram_cap_mb = q.vram_cap_mb.max(6500);
            if matches!(
                self.mic.airpods_hold,
                AirPodsHoldMode::SmartSessionHold { .. }
            ) {
                self.mic.airpods_hold = AirPodsHoldMode::default();
            }
            self.paste.restore_clipboard = false;
            self.paste.paste_into_new_focus = true;
            self.ptt.double_tap_latch = true;
            self.ptt.max_hold_ms = self.ptt.max_hold_ms.max(600_000);
            self.history_retention_days = 0;
        }
        self.settings_rev = SETTINGS_REV;
        true
    }

    /// Load, returning defaults if the file does not exist. Older files are migrated (the
    /// caller saves the result).
    pub fn load(path: &Path) -> Result<Self, SettingsError> {
        match std::fs::read_to_string(path) {
            Ok(s) => {
                let mut settings: Self = serde_json::from_str(&s)?;
                settings.migrate();
                Ok(settings)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Atomic save: write a temp file next to the target, then rename over it.
    pub fn save(&self, path: &Path) -> Result<(), SettingsError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_spec() {
        let s = SlopFlowSettings::default();
        assert_eq!(s.ptt.vk, 0x14);
        assert_eq!(s.ptt.min_hold_ms, 180);
        assert_eq!(s.ptt.escape, CapsEscape::ShiftCapsLock);
        assert!(matches!(
            s.mic.airpods_hold,
            AirPodsHoldMode::SmartSessionHold {
                idle_grace_ms: 180_000
            }
        ));
        let a = s.mic.preset(MicProfile::AirPodsHfp);
        assert!(
            !a.conditioning.extra_denoise,
            "no secondary denoise by default on AirPods"
        );
        assert!((0.15..=0.35).contains(&a.vad.threshold));
        assert!((250..=400).contains(&a.vad.pre_pad_ms));
        assert!((450..=650).contains(&a.vad.hangover_ms));
        assert!((350..=500).contains(&a.preroll_ms));
        assert!((70.0..=80.0).contains(&a.conditioning.highpass_hz));
        assert_eq!(s.quality.mode, QualityMode::MaxQuality);
        assert_eq!(s.quality.max_asr, "parakeet-unified-en-0.6b");
        assert_eq!(
            s.quality.max_refine_asr.as_deref(),
            Some("cohere-transcribe-2.0")
        );
        assert!(s.quality.live_preview);
        assert!(s.learning.dictionary.iter().any(|w| w == "LW1LBS"));
        assert!(s.paste.exclude_from_clipboard_history);
        assert!(!s.paste.restore_clipboard);
        assert!(s.paste.paste_into_new_focus);
        assert!(s.ptt.double_tap_latch);
        assert_eq!(s.history_retention_days, 0);
        assert_eq!(s.settings_rev, SETTINGS_REV);
    }

    #[test]
    fn old_files_migrate_to_the_personal_defaults_once() {
        let old = r#"{"quality":{"mode":"balanced","maxAsr":"cohere-transcribe-2.0","vramCapMb":6000},
            "mic":{"airpodsHold":{"kind":"smartSessionHold","idleGraceMs":20000}},
            "paste":{"restoreClipboard":true},"historyRetentionDays":90}"#;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slopflow.json");
        std::fs::write(&path, old).unwrap();
        let mut s = SlopFlowSettings::load(&path).unwrap();
        assert_eq!(s.settings_rev, SETTINGS_REV);
        assert_eq!(s.quality.mode, QualityMode::MaxQuality);
        assert_eq!(s.quality.max_asr, "parakeet-unified-en-0.6b");
        assert_eq!(s.quality.vram_cap_mb, 6500);
        assert_eq!(s.mic.airpods_hold, AirPodsHoldMode::default());
        assert!(!s.paste.restore_clipboard);
        assert_eq!(s.history_retention_days, 0);
        // A later user choice survives the next load.
        s.quality.mode = QualityMode::Balanced;
        s.save(&path).unwrap();
        assert_eq!(
            SlopFlowSettings::load(&path).unwrap().quality.mode,
            QualityMode::Balanced
        );
    }

    #[test]
    fn partial_json_fills_defaults_and_roundtrips() {
        let s: SlopFlowSettings =
            serde_json::from_str(r#"{"quality":{"mode":"maxQuality"}}"#).unwrap();
        assert_eq!(s.quality.mode, QualityMode::MaxQuality);
        assert_eq!(s.quality.vram_cap_mb, 6500);
        // Parsed directly (not via `load`), so not migrated yet; `load` would migrate it.
        let mut s = s;
        s.migrate();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("slopflow.json");
        assert_eq!(
            SlopFlowSettings::load(&path).unwrap(),
            SlopFlowSettings::default()
        );
        s.save(&path).unwrap();
        assert_eq!(SlopFlowSettings::load(&path).unwrap(), s);
    }

    #[test]
    fn contract_json_shapes_are_stable() {
        let v = serde_json::to_value(AirPodsHoldMode::default()).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"kind":"smartSessionHold","idleGraceMs":180000})
        );
        assert_eq!(
            serde_json::to_value(AirPodsHoldMode::AlwaysOpen).unwrap(),
            serde_json::json!({"kind":"alwaysOpen"})
        );
        let v = serde_json::to_value(PttAction::Cancel {
            t: 5,
            reason: CancelReason::ShortTap,
            silent: true,
        })
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"kind":"cancel","t":5,"reason":"shortTap","silent":true})
        );
        assert_eq!(
            serde_json::to_value(MicProfile::AirPodsHfp).unwrap(),
            "airPodsHfp"
        );
    }
}
