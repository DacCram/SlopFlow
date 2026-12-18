//! Shared text utilities (tokenize, normalize, phonetic keys) used by cleanup, learning and
//! eval (work package P1-A, frozen before Phase 2).
//!
//! Planned API: `words(&str) -> Vec<&str>`, `normalize_for_compare(&str) -> String`,
//! `phonetic_key(&str) -> String`, `phonetic_similarity(&str, &str) -> f32`.
