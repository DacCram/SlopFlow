//! Per-app profiles (work package P2-C).
//!
//! Planned API: `builtin_profiles() -> Vec<AppProfile>`; `match_profile(&[AppProfile], &ForegroundInfo) -> Option<&AppProfile>`
//! (most specific wins; user profiles beat built-ins); `categorize(process, title) -> AppCategory`.
