//! Quality modes + VRAM budget + gaming auto-state (work package P1-C).
//!
//! * [`resolve`] turns the user's requested [`QualityMode`], the live VRAM snapshot and the
//!   gaming/fault flags into a concrete [`ModePlan`] (+ warnings), degrading gracefully:
//!   `MaxQuality -> Max ASR + compact cleanup -> Balanced -> Gaming`.
//! * [`GamingDetector`] is a pure hysteresis state machine (time is an input).
//! * [`VramEstimates`] is the model-id -> resident MiB table. The values in
//!   [`VramEstimates::provisional`] are PLACEHOLDERS until docs/BENCHMARKS.md has measured numbers.

use crate::contracts::*;
use crate::settings::QualitySettings;
use std::collections::HashMap;

/// Balanced-mode resident VRAM target (GPU ASR + compact cleanup LLM, no GPU preview model).
pub const BALANCED_TARGET_MB: u32 = 3000;
/// Free VRAM we always leave to the rest of the system when planning a GPU load.
pub const SAFETY_MARGIN_MB: u32 = 600;

/// Model-id -> estimated resident VRAM (MiB, weights + KV/context + runtime overhead).
#[derive(Debug, Clone, PartialEq)]
pub struct VramEstimates {
    table: HashMap<String, u32>,
    /// Used for ids missing from the table (deliberately pessimistic).
    pub unknown_mb: u32,
}

impl VramEstimates {
    /// PLACEHOLDER numbers derived from published model sizes (Q8 weights + ~15 % overhead).
    /// They MUST be replaced by measurements from docs/BENCHMARKS.md (P0-A/P0-B) via
    /// [`VramEstimates::from_measured`] / [`VramEstimates::set`].
    pub fn provisional() -> Self {
        let rows: &[(&str, u32)] = &[
            // ASR, MEASURED resident VRAM while transcribing on Vulkan (BENCHMARKS §2).
            // Ids are Handy catalogue ids (case-sensitive).
            ("parakeet-unified-en-0.6b", 767),
            ("parakeet-tdt-0.6b-v2", 753),
            ("parakeet-tdt-0.6b-v3", 382),
            ("cohere-transcribe-2.0-nano", 612),
            ("cohere-transcribe-2.0", 2387),
            ("whisper-large-v3-turbo", 1050),
            ("Qwen3-ASR-1.7B", 2528),
            // Cleanup LLMs, MEASURED loaded VRAM with a 4096-token context (BENCHMARKS §5, CUDA)
            ("s1-mini-q4km", 950),
            ("munrelscribe-nano-en-q4km", 965),
            ("qwen3-4b-2507-q4km", 3140),
            ("ministral3-3b-formatter-q4km", 2680),
            // Pre-D-10 ids (aliases in `cleanup::catalog`)
            ("qwen3-0.6b-cleanup", 950),
            ("qwen3-1.7b-cleanup", 950),
            ("ministral-3-3b-parakeet-formatter", 2680),
        ];
        Self::from_measured(rows.iter().map(|(k, v)| (k.to_string(), *v)), 3000)
    }

    /// Build from measured values.
    pub fn from_measured(rows: impl IntoIterator<Item = (String, u32)>, unknown_mb: u32) -> Self {
        VramEstimates {
            table: rows.into_iter().collect(),
            unknown_mb,
        }
    }

    pub fn set(&mut self, id: &str, mb: u32) {
        self.table.insert(id.to_string(), mb);
    }

    pub fn get(&self, id: &str) -> u32 {
        self.table.get(id).copied().unwrap_or(self.unknown_mb)
    }
}

impl Default for VramEstimates {
    fn default() -> Self {
        Self::provisional()
    }
}

#[derive(Debug, Clone)]
pub struct ModeInputs {
    pub requested: QualityMode,
    pub quality: QualitySettings,
    pub vram: Option<VramSnapshot>,
    pub foreground: Option<ForegroundInfo>,
    /// Gaming detector currently active (see [`GamingDetector::active`]).
    pub gaming_active: bool,
    /// GPU backend faulted (driver reset / OOM): stay on CPU.
    pub gpu_faulted: bool,
    pub estimates: VramEstimates,
}

impl ModeInputs {
    pub fn new(requested: QualityMode, quality: QualitySettings) -> Self {
        ModeInputs {
            requested,
            quality,
            vram: None,
            foreground: None,
            gaming_active: false,
            gpu_faulted: false,
            estimates: VramEstimates::provisional(),
        }
    }
}

/// VRAM we may plan to use right now, MiB (`None` = unknown, only the cap applies).
/// Our own resident usage is added back because it is already counted as "used".
fn free_budget(v: &Option<VramSnapshot>) -> Option<u32> {
    let v = v.as_ref()?;
    let free = match (v.free_mb, v.total_mb, v.used_mb) {
        (Some(f), _, _) => Some(f),
        (None, Some(t), Some(u)) => Some(t.saturating_sub(u)),
        _ => None,
    }?;
    Some(
        free.saturating_add(v.process_usage_mb.unwrap_or(0))
            .saturating_sub(SAFETY_MARGIN_MB),
    )
}

fn gpu_accelerator(v: &Option<VramSnapshot>) -> Accelerator {
    match v.as_ref().map(|s| s.source) {
        Some(VramSource::Dxgi) => Accelerator::Vulkan,
        _ => Accelerator::Cuda,
    }
}

fn gaming_plan(inp: &ModeInputs) -> ModePlan {
    ModePlan {
        mode: QualityMode::Gaming,
        asr_model_id: inp.quality.gaming_asr.clone(),
        asr_accelerator: Accelerator::Cpu,
        cleanup_model_id: None,
        cleanup_accelerator: Accelerator::Cpu,
        speculative_decoding: false,
        selective_second_pass: false,
        est_vram_mb: 0,
        refine_model_id: None,
    }
}

fn gpu_plan(
    inp: &ModeInputs,
    mode: QualityMode,
    asr: &str,
    refine: Option<&str>,
    cleanup: &Option<String>,
    second_pass: bool,
) -> ModePlan {
    let acc = gpu_accelerator(&inp.vram);
    // A refine model equal to the live one adds nothing (and no memory).
    let refine = refine.filter(|r| *r != asr);
    let est = inp.estimates.get(asr)
        + refine.map(|r| inp.estimates.get(r)).unwrap_or(0)
        + cleanup
            .as_deref()
            .map(|c| inp.estimates.get(c))
            .unwrap_or(0);
    ModePlan {
        mode,
        asr_model_id: asr.to_string(),
        asr_accelerator: acc,
        cleanup_model_id: cleanup.clone(),
        cleanup_accelerator: acc,
        speculative_decoding: inp.quality.speculative_decoding && cleanup.is_some(),
        selective_second_pass: second_pass,
        est_vram_mb: est,
        refine_model_id: refine.map(str::to_string),
    }
}

/// Resolve the plan for the requested mode.
///
/// * `gpu_faulted` -> Gaming-style CPU plan + `GpuFaultFallback`.
/// * `gaming_active && auto_gaming` or `requested == Gaming` -> Gaming plan (no warning; the
///   detector already emitted `AutoGaming`).
/// * Otherwise candidates are tried best-first against `min(vram_cap, tier cap, free - margin)`;
///   if the first does not fit, the first that does is chosen with `InsufficientVram`.
pub fn resolve(inp: &ModeInputs) -> (ModePlan, Vec<ModeWarning>) {
    let mut warnings = Vec::new();
    if inp.gpu_faulted {
        warnings.push(ModeWarning::GpuFaultFallback {
            detail: "GPU backend faulted; running ASR on CPU with deterministic cleanup".into(),
        });
        return (gaming_plan(inp), warnings);
    }
    if inp.requested == QualityMode::Gaming || (inp.gaming_active && inp.quality.auto_gaming) {
        return (gaming_plan(inp), warnings);
    }

    let q = &inp.quality;
    let cap = q.vram_cap_mb;
    let free = free_budget(&inp.vram);
    let avail = |tier_cap: u32| -> u32 {
        let a = cap.min(tier_cap);
        free.map(|f| a.min(f)).unwrap_or(a)
    };

    let max_refine = q.max_refine_asr.as_deref();
    let max_plan = gpu_plan(
        inp,
        QualityMode::MaxQuality,
        &q.max_asr,
        max_refine,
        &q.max_cleanup,
        true,
    );
    let max_compact = gpu_plan(
        inp,
        QualityMode::MaxQuality,
        &q.max_asr,
        max_refine,
        &q.balanced_cleanup,
        true,
    );
    // Without the second pass, but still the Max cleanup model.
    let max_single = gpu_plan(
        inp,
        QualityMode::MaxQuality,
        &q.max_asr,
        None,
        &q.max_cleanup,
        true,
    );
    let balanced = gpu_plan(
        inp,
        QualityMode::Balanced,
        &q.balanced_asr,
        q.balanced_refine_asr.as_deref(),
        &q.balanced_cleanup,
        false,
    );

    // (plan, budget for that tier)
    let mut candidates: Vec<(ModePlan, u32)> = Vec::new();
    if inp.requested == QualityMode::MaxQuality {
        candidates.push((max_plan, avail(u32::MAX)));
        candidates.push((max_compact, avail(u32::MAX)));
        candidates.push((max_single, avail(u32::MAX)));
    }
    candidates.push((balanced, avail(BALANCED_TARGET_MB)));

    let first_need = candidates[0].0.est_vram_mb;
    let first_avail = candidates[0].1;
    for (plan, budget) in candidates.iter() {
        if plan.est_vram_mb <= *budget {
            if plan != &candidates[0].0 {
                warnings.push(ModeWarning::InsufficientVram {
                    requested: inp.requested,
                    needed_mb: first_need,
                    available_mb: first_avail,
                });
            }
            return (plan.clone(), warnings);
        }
    }
    warnings.push(ModeWarning::InsufficientVram {
        requested: inp.requested,
        needed_mb: first_need,
        available_mb: first_avail,
    });
    (gaming_plan(inp), warnings)
}

// ---------------------------------------------------------------------------------------------
// Gaming detector
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct GamingConfig {
    /// A fullscreen foreground app / VRAM pressure must persist this long to enter, ms.
    pub enter_after_ms: Millis,
    /// Neither condition may hold for this long to exit, ms.
    pub exit_after_ms: Millis,
    pub vram_pressure_pct: u8,
    /// Our own process id (never treated as a game).
    pub own_pid: u32,
}

impl GamingConfig {
    pub fn from_quality(q: &QualitySettings, own_pid: u32) -> Self {
        GamingConfig {
            enter_after_ms: 8_000,
            exit_after_ms: 20_000,
            vram_pressure_pct: q.gaming_vram_pressure_pct,
            own_pid,
        }
    }
}

/// Foreground processes that are fullscreen-ish but not games. Apps with a built-in profile
/// (browsers, chat, editors, AI apps; see `profiles::categorize`) are excluded as well.
const NON_GAME_PROCESSES: &[&str] = &[
    "vlc.exe",
    "mpv.exe",
    "mpc-hc64.exe",
    "mpc-be64.exe",
    "potplayermini64.exe",
    "wmplayer.exe",
    "microsoft.media.player.exe",
    "video.ui.exe",
    "spotify.exe",
    "photos.exe",
    "microsoft.photos.exe",
    "winword.exe",
    "excel.exe",
    "powerpnt.exe",
    "onenote.exe",
    "outlook.exe",
    "acrobat.exe",
    "acrord32.exe",
    "notepad.exe",
    "notepad++.exe",
    "zoom.exe",
    "msedgewebview2.exe",
    "snippingtool.exe",
    "screenclippinghost.exe",
    "explorer.exe",
    "searchhost.exe",
    "searchapp.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "applicationframehost.exe",
    "lockapp.exe",
    "slopflow.exe",
    "handy.exe",
    "dwm.exe",
    "taskmgr.exe",
];

#[derive(Debug, Clone)]
pub struct GamingDetector {
    cfg: GamingConfig,
    active: bool,
    /// Since when the "gaming" condition has continuously held (entering).
    cond_since: Option<Millis>,
    /// Since when it has continuously not held (exiting).
    calm_since: Option<Millis>,
}

impl GamingDetector {
    pub fn new(cfg: GamingConfig) -> Self {
        GamingDetector {
            cfg,
            active: false,
            cond_since: None,
            calm_since: None,
        }
    }

    pub fn active(&self) -> bool {
        self.active
    }

    fn condition(
        &self,
        fg: Option<&ForegroundInfo>,
        vram: Option<&VramSnapshot>,
    ) -> Option<String> {
        if let Some(f) = fg {
            let name = f.process_name.to_lowercase();
            if f.is_fullscreen
                && f.process_id != self.cfg.own_pid
                && !name.is_empty()
                && !NON_GAME_PROCESSES.contains(&name.as_str())
                && crate::profiles::categorize(&f.process_name, &f.window_title)
                    == AppCategory::Other
            {
                return Some(format!("fullscreen app {}", f.process_name));
            }
        }
        if let Some(v) = vram {
            if let (Some(total), Some(used)) = (
                v.total_mb,
                v.used_mb.or_else(|| match (v.total_mb, v.free_mb) {
                    (Some(t), Some(f)) => Some(t.saturating_sub(f)),
                    _ => None,
                }),
            ) {
                // Do not count our own resident models as "pressure".
                let others = used.saturating_sub(v.process_usage_mb.unwrap_or(0));
                if total > 0 {
                    let pct = others as u64 * 100 / total as u64;
                    if pct > self.cfg.vram_pressure_pct as u64 {
                        return Some(format!("VRAM pressure {pct}%"));
                    }
                }
            }
        }
        None
    }

    /// Feed one observation. Returns `Some(AutoGaming{..})` exactly when gaming is entered.
    pub fn update(
        &mut self,
        now: Millis,
        fg: Option<&ForegroundInfo>,
        vram: Option<&VramSnapshot>,
    ) -> Option<ModeWarning> {
        let cond = self.condition(fg, vram);
        if !self.active {
            self.calm_since = None;
            match cond {
                Some(reason) => {
                    let since = *self.cond_since.get_or_insert(now);
                    if now.saturating_sub(since) >= self.cfg.enter_after_ms {
                        self.active = true;
                        self.cond_since = None;
                        return Some(ModeWarning::AutoGaming { reason });
                    }
                }
                None => self.cond_since = None,
            }
        } else {
            match cond {
                Some(_) => self.calm_since = None,
                None => {
                    let since = *self.calm_since.get_or_insert(now);
                    if now.saturating_sub(since) >= self.cfg.exit_after_ms {
                        self.active = false;
                        self.calm_since = None;
                    }
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(total: u32, free: u32) -> VramSnapshot {
        VramSnapshot {
            total_mb: Some(total),
            used_mb: Some(total - free),
            free_mb: Some(free),
            source: VramSource::Nvml,
            ..Default::default()
        }
    }

    fn inputs(mode: QualityMode, vram: Option<VramSnapshot>) -> ModeInputs {
        let mut i = ModeInputs::new(mode, QualitySettings::default());
        i.vram = vram;
        i
    }

    #[test]
    fn balanced_fits_under_3gb() {
        let (p, w) = resolve(&inputs(QualityMode::Balanced, Some(snap(8188, 7000))));
        assert_eq!(p.mode, QualityMode::Balanced);
        assert!(p.est_vram_mb <= BALANCED_TARGET_MB);
        assert!(!p.selective_second_pass);
        assert!(w.is_empty());
        assert_eq!(p.asr_accelerator, Accelerator::Cuda);
    }

    #[test]
    fn max_quality_with_plenty_of_vram() {
        // Default 6500 MB cap: Parakeet live 767 + Cohere 2.0 refine 2387 + Qwen3-4B 3140 = 6294.
        let i = inputs(QualityMode::MaxQuality, Some(snap(8188, 7500)));
        let (p, w) = resolve(&i);
        assert_eq!(p.mode, QualityMode::MaxQuality);
        assert_eq!(p.asr_model_id, "parakeet-unified-en-0.6b");
        assert_eq!(p.refine_model_id.as_deref(), Some("cohere-transcribe-2.0"));
        assert_eq!(p.est_vram_mb, 767 + 2387 + 3140);
        assert_eq!(p.cleanup_model_id.as_deref(), Some("qwen3-4b-2507-q4km"));
        assert!(p.selective_second_pass);
        assert!(w.is_empty());
    }

    #[test]
    fn max_quality_respects_user_cap() {
        let mut i = inputs(QualityMode::MaxQuality, Some(snap(8188, 7500)));
        i.quality.vram_cap_mb = 4500; // 2387 + 3140 > 4500; 2387 + 950 fits
        let (p, w) = resolve(&i);
        assert_eq!(p.mode, QualityMode::MaxQuality);
        assert_eq!(p.cleanup_model_id.as_deref(), Some("s1-mini-q4km"));
        assert!(matches!(
            w[0],
            ModeWarning::InsufficientVram {
                requested: QualityMode::MaxQuality,
                ..
            }
        ));
    }

    #[test]
    fn max_degrades_to_balanced_when_free_vram_low() {
        let (p, w) = resolve(&inputs(QualityMode::MaxQuality, Some(snap(8188, 3000))));
        // 3000 - 600 margin = 2400 free: neither Max variant (5527, 3337) fits, Balanced (1717) does.
        assert_eq!(p.mode, QualityMode::Balanced);
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn degrades_to_gaming_when_nothing_fits() {
        let (p, w) = resolve(&inputs(QualityMode::MaxQuality, Some(snap(8188, 1000))));
        assert_eq!(p.mode, QualityMode::Gaming);
        assert_eq!(p.asr_accelerator, Accelerator::Cpu);
        assert_eq!(p.cleanup_model_id, None);
        assert_eq!(p.est_vram_mb, 0);
        assert!(matches!(w[0], ModeWarning::InsufficientVram { .. }));
    }

    #[test]
    fn balanced_without_room_falls_to_gaming() {
        let (p, w) = resolve(&inputs(QualityMode::Balanced, Some(snap(8188, 800))));
        assert_eq!(p.mode, QualityMode::Gaming);
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn process_usage_is_added_back_to_free() {
        // Only 1500 MiB free but we ourselves hold 1800 -> 3300 - 600 = 2700 available.
        let mut s = snap(8188, 1500);
        s.process_usage_mb = Some(1800);
        let (p, w) = resolve(&inputs(QualityMode::Balanced, Some(s)));
        assert_eq!(p.mode, QualityMode::Balanced);
        assert!(w.is_empty());
    }

    #[test]
    fn unknown_vram_only_cap_applies() {
        let (p, _) = resolve(&inputs(QualityMode::MaxQuality, None));
        assert_eq!(p.mode, QualityMode::MaxQuality);
    }

    #[test]
    fn requested_gaming_is_cpu_only() {
        let (p, w) = resolve(&inputs(QualityMode::Gaming, Some(snap(8188, 7000))));
        assert_eq!(p.mode, QualityMode::Gaming);
        assert_eq!(p.asr_model_id, "parakeet-unified-en-0.6b");
        assert!(!p.speculative_decoding);
        assert!(w.is_empty());
    }

    #[test]
    fn gpu_fault_forces_cpu_with_warning() {
        let mut i = inputs(QualityMode::MaxQuality, Some(snap(8188, 7000)));
        i.gpu_faulted = true;
        let (p, w) = resolve(&i);
        assert_eq!(p.asr_accelerator, Accelerator::Cpu);
        assert!(matches!(w[0], ModeWarning::GpuFaultFallback { .. }));
    }

    #[test]
    fn gaming_active_overrides_only_when_auto_enabled() {
        let mut i = inputs(QualityMode::Balanced, Some(snap(8188, 7000)));
        i.gaming_active = true;
        assert_eq!(resolve(&i).0.mode, QualityMode::Gaming);
        i.quality.auto_gaming = false;
        assert_eq!(resolve(&i).0.mode, QualityMode::Balanced);
    }

    #[test]
    fn dxgi_source_selects_vulkan() {
        let mut s = snap(8188, 7000);
        s.source = VramSource::Dxgi;
        let (p, _) = resolve(&inputs(QualityMode::Balanced, Some(s)));
        assert_eq!(p.asr_accelerator, Accelerator::Vulkan);
    }

    #[test]
    fn no_cleanup_model_means_no_speculation() {
        let mut i = inputs(QualityMode::Balanced, None);
        i.quality.balanced_cleanup = None;
        let (p, _) = resolve(&i);
        assert!(!p.speculative_decoding);
        assert_eq!(p.cleanup_model_id, None);
    }

    #[test]
    fn estimates_unknown_is_pessimistic_and_settable() {
        let mut e = VramEstimates::provisional();
        assert_eq!(e.get("nope"), 3000);
        e.set("nope", 10);
        assert_eq!(e.get("nope"), 10);
        let m = VramEstimates::from_measured([("a".to_string(), 5)], 7);
        assert_eq!((m.get("a"), m.get("b")), (5, 7));
    }

    fn game_fg() -> ForegroundInfo {
        ForegroundInfo {
            process_name: "Game.exe".into(),
            process_id: 99,
            is_fullscreen: true,
            ..Default::default()
        }
    }

    fn det() -> GamingDetector {
        GamingDetector::new(GamingConfig {
            enter_after_ms: 5_000,
            exit_after_ms: 10_000,
            vram_pressure_pct: 85,
            own_pid: 1,
        })
    }

    #[test]
    fn fullscreen_apps_that_are_not_games_never_enter() {
        for name in [
            "claude.exe",
            "chrome.exe",
            "Code.exe",
            "vlc.exe",
            "WINWORD.EXE",
        ] {
            let mut d = det();
            let fg = ForegroundInfo {
                process_name: name.into(),
                ..game_fg()
            };
            for t in [0, 5_000, 60_000] {
                assert!(d.update(t, Some(&fg), None).is_none(), "{name}");
            }
            assert!(!d.active(), "{name}");
        }
    }

    #[test]
    fn detector_enters_after_persistence_and_emits_once() {
        let mut d = det();
        let fg = game_fg();
        assert!(d.update(0, Some(&fg), None).is_none());
        assert!(d.update(4_000, Some(&fg), None).is_none());
        assert!(!d.active());
        let w = d.update(5_000, Some(&fg), None);
        assert!(matches!(w, Some(ModeWarning::AutoGaming { .. })));
        assert!(d.active());
        assert!(d.update(6_000, Some(&fg), None).is_none());
    }

    #[test]
    fn detector_blip_resets_entry_timer() {
        let mut d = det();
        let fg = game_fg();
        d.update(0, Some(&fg), None);
        d.update(3_000, None, None); // alt-tab
        d.update(4_000, Some(&fg), None);
        assert!(d.update(8_000, Some(&fg), None).is_none());
        assert!(!d.active());
        assert!(d.update(9_000, Some(&fg), None).is_some());
    }

    #[test]
    fn detector_ignores_explorer_and_own_process() {
        let mut d = det();
        let mut fg = game_fg();
        fg.process_name = "explorer.exe".into();
        d.update(0, Some(&fg), None);
        d.update(60_000, Some(&fg), None);
        assert!(!d.active());
        let mut own = game_fg();
        own.process_id = 1;
        d.update(70_000, Some(&own), None);
        d.update(90_000, Some(&own), None);
        assert!(!d.active());
    }

    #[test]
    fn detector_exits_only_after_calm_period() {
        let mut d = det();
        let fg = game_fg();
        d.update(0, Some(&fg), None);
        d.update(5_000, Some(&fg), None);
        assert!(d.active());
        d.update(6_000, None, None);
        d.update(15_000, None, None);
        assert!(d.active(), "9s calm is not enough");
        d.update(16_000, None, None);
        assert!(!d.active());
    }

    #[test]
    fn detector_calm_blip_while_active_resets_exit() {
        let mut d = det();
        let fg = game_fg();
        d.update(0, Some(&fg), None);
        d.update(5_000, Some(&fg), None);
        d.update(6_000, None, None);
        d.update(12_000, Some(&fg), None); // back in the game
        d.update(20_000, None, None);
        d.update(29_000, None, None);
        assert!(d.active());
        d.update(30_000, None, None);
        assert!(!d.active());
    }

    #[test]
    fn detector_vram_pressure_enters_and_discounts_own_usage() {
        let mut d = det();
        let hot = snap(8000, 600); // 92 % used
        d.update(0, None, Some(&hot));
        let w = d.update(5_000, None, Some(&hot));
        assert!(matches!(w, Some(ModeWarning::AutoGaming { reason }) if reason.contains("VRAM")));

        // Our own 5 GiB resident does not count as pressure.
        let mut d2 = det();
        let mut mine = snap(8000, 600);
        mine.process_usage_mb = Some(5000);
        d2.update(0, None, Some(&mine));
        d2.update(30_000, None, Some(&mine));
        assert!(!d2.active());
    }
}
