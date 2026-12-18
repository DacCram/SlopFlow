//! Quality modes + VRAM budget + gaming auto-state (work package P1-C).
//!
//! Planned API: `resolve(&ModeInputs) -> (ModePlan, Vec<ModeWarning>)`;
//! `GamingDetector` with enter/exit hysteresis fed by `ForegroundInfo` + `VramSnapshot`.
//! Model ids come from `settings::QualitySettings`; VRAM estimates from a static table that
//! must be replaced by measured numbers from docs/BENCHMARKS.md.
