//! Press-time context policy (work package P2-A). Pure: turns raw facts sampled by
//! `slopflow-win::uia` / `focus` into a `DictationContext`, deciding what may be captured.
//!
//! Planned API: `PrivacyRules::from_settings(&ContextSettings)`, `is_private_window(process,
//! title) -> bool` (InPrivate/Incognito/private-browsing heuristics), `build(raw: RawContext,
//! &ContextSettings, now) -> DictationContext` (password/private/excluded ⇒ no text fields at
//! all; caret text clipped to ~400 before / ~200 after on char boundaries).
