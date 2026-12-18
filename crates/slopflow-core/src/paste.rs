//! Paste policy (work package P1-D): pure decisions only; execution is in `slopflow-win`.
//!
//! Planned API: `decide(press: &DictationContext, now: &ForegroundInfo, method: PasteMethod, text: &str) -> PasteDecision`;
//! `default_method(process_name: &str, category: AppCategory) -> PasteMethod`.
