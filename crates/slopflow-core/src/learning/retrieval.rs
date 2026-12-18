//! Few-shot retrieval: pick the learned confusion pairs most relevant to a raw ASR string.

use crate::contracts::{ConfusionPair, CorrectionExample, Millis};
use crate::text::{normalize_for_compare, phonetic_similarity, words};

/// Minimum phonetic similarity between a pair's `heard` and some n-gram of the raw text.
const MIN_MATCH: f32 = 0.6;
const HALF_LIFE_MS: f64 = 30.0 * 86_400_000.0;

/// A pair is usable when the user approved it or it has been seen at least twice.
pub fn is_usable(p: &ConfusionPair) -> bool {
    p.approved || p.count >= 2
}

fn best_match(raw_words: &[&str], heard: &str) -> f32 {
    let n = words(heard).len();
    if n == 0 || raw_words.is_empty() {
        return 0.0;
    }
    let mut best = 0f32;
    for size in n.saturating_sub(1).max(1)..=n + 1 {
        if size > raw_words.len() {
            break;
        }
        for win in raw_words.windows(size) {
            let s = phonetic_similarity(&win.join(" "), heard);
            if s > best {
                best = s;
            }
        }
    }
    best
}

fn contains_phrase(norm_text: &str, norm_phrase: &str) -> bool {
    if norm_phrase.is_empty() {
        return false;
    }
    format!(" {norm_text} ").contains(&format!(" {norm_phrase} "))
}

/// Top-`k` usable pairs for `raw_asr`, scored by phonetic match (dominant), app-scope match,
/// recency (30-day half-life), repetition count and approval. Pairs scoped to another app are
/// excluded. Each (heard, intended) appears once (best-scoring scope wins).
pub fn few_shots(
    pairs: &[ConfusionPair],
    raw_asr: &str,
    app_scope: Option<&str>,
    k: usize,
    now: Millis,
) -> Vec<CorrectionExample> {
    if k == 0 {
        return Vec::new();
    }
    let raw_norm = normalize_for_compare(raw_asr);
    let raw_words: Vec<&str> = words(&raw_norm);
    let scope = app_scope.map(|s| s.trim().to_lowercase());
    let mut scored: Vec<(f32, i64, CorrectionExample)> = Vec::new();
    for p in pairs.iter().filter(|p| is_usable(p)) {
        let scope_score = match (&p.app_scope, &scope) {
            (None, _) => 0.5,
            (Some(a), Some(b)) if a.eq_ignore_ascii_case(b) => 1.0,
            _ => continue,
        };
        let heard_n = normalize_for_compare(&p.heard);
        // Already correct in the raw text: nothing to teach.
        if !contains_phrase(&raw_norm, &heard_n)
            && contains_phrase(&raw_norm, &normalize_for_compare(&p.intended))
        {
            continue;
        }
        let sim = best_match(&raw_words, &heard_n);
        if sim < MIN_MATCH {
            continue;
        }
        let age = now.saturating_sub(p.last_seen) as f64;
        let recency = 0.5f64.powf(age / HALF_LIFE_MS) as f32;
        let count = ((1.0 + p.count as f32).ln() / 11f32.ln()).min(1.0);
        let approved = if p.approved { 0.05 } else { 0.0 };
        let score =
            (0.55 * sim + 0.15 * scope_score + 0.15 * recency + 0.10 * count + approved).min(1.0);
        scored.push((
            score,
            p.id,
            CorrectionExample {
                heard: p.heard.clone(),
                intended: p.intended.clone(),
                score,
            },
        ));
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut out: Vec<CorrectionExample> = Vec::new();
    for (_, _, ex) in scored {
        if out
            .iter()
            .any(|o| o.heard == ex.heard && o.intended == ex.intended)
        {
            continue;
        }
        out.push(ex);
        if out.len() == k {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(
        id: i64,
        heard: &str,
        intended: &str,
        scope: Option<&str>,
        count: u32,
    ) -> ConfusionPair {
        ConfusionPair {
            id,
            heard: heard.into(),
            intended: intended.into(),
            phonetic_signature: String::new(),
            app_scope: scope.map(String::from),
            confidence: 0.5,
            count,
            last_seen: 1_000_000,
            approved: false,
        }
    }

    const NOW: Millis = 1_000_000;

    #[test]
    fn unusable_pairs_are_dropped() {
        let p = [pair(1, "slop cards", "Slopcards", None, 1)];
        assert!(few_shots(&p, "open slop cards", None, 5, NOW).is_empty());
        let mut a = p[0].clone();
        a.approved = true;
        assert_eq!(few_shots(&[a], "open slop cards", None, 5, NOW).len(), 1);
        let p2 = [pair(1, "slop cards", "Slopcards", None, 2)];
        assert_eq!(few_shots(&p2, "open slop cards", None, 5, NOW).len(), 1);
    }

    #[test]
    fn matches_fuzzy_phonetic_ngram() {
        let p = [pair(1, "henly", "Henley", None, 3)];
        let r = few_shots(&p, "email henlee about it", None, 5, NOW);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].intended, "Henley");
        assert!(r[0].score > 0.5 && r[0].score <= 1.0);
    }

    #[test]
    fn unrelated_text_matches_nothing() {
        let p = [pair(1, "slop cards", "Slopcards", None, 3)];
        assert!(few_shots(&p, "the weather is nice today", None, 5, NOW).is_empty());
    }

    #[test]
    fn other_app_scope_excluded() {
        let p = [pair(1, "henly", "Henley", Some("outlook.exe"), 3)];
        assert!(few_shots(&p, "henly", Some("code.exe"), 5, NOW).is_empty());
        assert!(few_shots(&p, "henly", None, 5, NOW).is_empty());
        assert_eq!(few_shots(&p, "henly", Some("Outlook.exe"), 5, NOW).len(), 1);
    }

    #[test]
    fn app_scope_match_outranks_global() {
        let p = [
            pair(1, "henly", "Henley", None, 3),
            pair(2, "henly", "Henley Co", Some("outlook.exe"), 3),
        ];
        let r = few_shots(&p, "henly", Some("outlook.exe"), 5, NOW);
        assert_eq!(r[0].intended, "Henley Co");
    }

    #[test]
    fn recency_and_count_break_ties() {
        let mut old = pair(1, "henly", "Henley", None, 3);
        old.last_seen = 0;
        let now = 200 * 86_400_000;
        let mut fresh = pair(2, "henly", "Henlee", None, 3);
        fresh.last_seen = now;
        let r = few_shots(&[old, fresh], "henly", None, 5, now);
        assert_eq!(r[0].intended, "Henlee");
        let a = pair(1, "henly", "A", None, 2);
        let b = pair(2, "henly", "B", None, 9);
        let r = few_shots(&[a, b], "henly", None, 5, NOW);
        assert_eq!(r[0].intended, "B");
    }

    #[test]
    fn k_limits_and_zero() {
        let p = [
            pair(1, "henly", "Henley", None, 3),
            pair(2, "slop cards", "Slopcards", None, 3),
        ];
        assert_eq!(few_shots(&p, "henly slop cards", None, 1, NOW).len(), 1);
        assert!(few_shots(&p, "henly slop cards", None, 0, NOW).is_empty());
        assert_eq!(few_shots(&p, "henly slop cards", None, 10, NOW).len(), 2);
    }

    #[test]
    fn already_correct_text_is_skipped() {
        let p = [pair(1, "slop cards", "Slopcards", None, 3)];
        assert!(few_shots(&p, "open Slopcards now", None, 5, NOW).is_empty());
    }

    #[test]
    fn duplicates_collapsed() {
        let p = [
            pair(1, "henly", "Henley", None, 3),
            pair(2, "henly", "Henley", Some("code.exe"), 3),
        ];
        let r = few_shots(&p, "henly", Some("code.exe"), 5, NOW);
        assert_eq!(r.len(), 1);
    }

    #[test]
    fn clock_skew_does_not_panic() {
        let mut p = pair(1, "henly", "Henley", None, 3);
        p.last_seen = NOW + 10_000;
        assert_eq!(few_shots(&[p], "henly", None, 5, NOW).len(), 1);
    }
}
