//! Personal dictionary with phonetic-gated ranking (work package P2-A).
//!
//! Planned API: `Dictionary::new(terms)`, `glossary(&self, raw_asr: &str, k) -> Vec<&str>`
//! (terms most relevant to this utterance, for the cleanup prompt), `propose(&self, raw_asr)
//! -> Vec<TermMatch>` (spans of raw ASR that phonetically match a term, e.g. "slop cards" →
//! "Slopcards", "a c one one three" → "AC113", gated so ordinary words are never rewritten).
