//! Spoken commands and snippets (work package P2-C).
//!
//! Planned API: `parse(text: &str, &CleanupSettings) -> SpokenOutcome` recognising whole-
//! utterance commands ("scratch that", "cancel that", "new line", "new paragraph") and
//! snippet triggers (`Snippet`), and inline punctuation words only where unambiguous.
