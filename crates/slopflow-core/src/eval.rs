//! Personal evaluation metrics + promotion gate (work package P3-A).
//!
//! Everything here is pure: no clocks, no I/O. Text is compared after
//! [`normalize_for_compare`] (case/punctuation-insensitive word tokens).
//!
//! * [`wer`], [`word_edits`], [`align`] / [`WordAlignment`]: word-level Levenshtein.
//! * [`compute`]: corpus-level [`EvalMetrics`] over [`EvalSample`]s.
//! * [`gate`]: promote a candidate pipeline/adapter only on a strict WER win with no
//!   regression in hallucination, false flips, entity recall, and bounded p95 latency.
//! * [`split_holdout`]: deterministic, append-stable train/hold-out split by id.
//! * [`samples_from_records`]: verified `DictationRecord`s -> samples.

use crate::contracts::{DictationRecord, EvalMetrics, GateDecision};
use crate::text::{normalize_for_compare, words};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// One evaluation item: what ASR heard, what the candidate pipeline produced and what the
/// user finally verified.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EvalSample {
    pub raw_asr: String,
    pub candidate: String,
    /// Verified (ground truth) text.
    pub reference: String,
    #[serde(default)]
    pub glossary: Vec<String>,
    /// Key release -> paste latency, if measured.
    #[serde(default)]
    pub latency_ms: Option<u32>,
}

/// One step of a word alignment (indices into the token lists).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordOp {
    Match {
        r: usize,
        h: usize,
    },
    Sub {
        r: usize,
        h: usize,
    },
    /// Hypothesis word with no reference counterpart.
    Ins {
        h: usize,
    },
    /// Reference word missing from the hypothesis.
    Del {
        r: usize,
    },
}

/// Minimum-edit alignment of hypothesis against reference.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WordAlignment {
    pub ops: Vec<WordOp>,
}

impl WordAlignment {
    pub fn substitutions(&self) -> usize {
        self.count(|o| matches!(o, WordOp::Sub { .. }))
    }
    pub fn insertions(&self) -> usize {
        self.count(|o| matches!(o, WordOp::Ins { .. }))
    }
    pub fn deletions(&self) -> usize {
        self.count(|o| matches!(o, WordOp::Del { .. }))
    }
    pub fn matches(&self) -> usize {
        self.count(|o| matches!(o, WordOp::Match { .. }))
    }
    /// Total edits (S + I + D).
    pub fn edits(&self) -> usize {
        self.ops.len() - self.matches()
    }
    fn count(&self, f: impl Fn(&WordOp) -> bool) -> usize {
        self.ops.iter().filter(|o| f(o)).count()
    }
}

/// Normalized word tokens of `s`.
fn tokens(s: &str) -> Vec<String> {
    normalize_for_compare(s)
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

fn align_tokens(r: &[String], h: &[String]) -> WordAlignment {
    let (n, m) = (r.len(), h.len());
    let w = m + 1;
    let mut d = vec![0usize; (n + 1) * w];
    for (j, cell) in d.iter_mut().enumerate().take(m + 1) {
        *cell = j;
    }
    for i in 0..=n {
        d[i * w] = i;
    }
    for i in 1..=n {
        for j in 1..=m {
            let sub = d[(i - 1) * w + j - 1] + usize::from(r[i - 1] != h[j - 1]);
            let del = d[(i - 1) * w + j] + 1;
            let ins = d[i * w + j - 1] + 1;
            d[i * w + j] = sub.min(del).min(ins);
        }
    }
    let (mut i, mut j) = (n, m);
    let mut ops = Vec::with_capacity(n.max(m));
    while i > 0 || j > 0 {
        if i > 0 && j > 0 {
            let same = r[i - 1] == h[j - 1];
            if d[i * w + j] == d[(i - 1) * w + j - 1] + usize::from(!same) {
                ops.push(if same {
                    WordOp::Match { r: i - 1, h: j - 1 }
                } else {
                    WordOp::Sub { r: i - 1, h: j - 1 }
                });
                i -= 1;
                j -= 1;
                continue;
            }
        }
        if i > 0 && d[i * w + j] == d[(i - 1) * w + j] + 1 {
            ops.push(WordOp::Del { r: i - 1 });
            i -= 1;
        } else {
            ops.push(WordOp::Ins { h: j - 1 });
            j -= 1;
        }
    }
    ops.reverse();
    WordAlignment { ops }
}

/// Align `hypothesis` against `reference` on normalized words.
pub fn align(reference: &str, hypothesis: &str) -> WordAlignment {
    align_tokens(&tokens(reference), &tokens(hypothesis))
}

/// Word-level edit distance on normalized words.
pub fn word_edits(reference: &str, hypothesis: &str) -> usize {
    align(reference, hypothesis).edits()
}

/// Word error rate = edits / reference words. Empty reference: 0.0 if the hypothesis is
/// empty too, else 1.0. May exceed 1.0 when the hypothesis has many insertions.
pub fn wer(reference: &str, hypothesis: &str) -> f32 {
    let n = tokens(reference).len();
    let e = word_edits(reference, hypothesis);
    if n == 0 {
        return if e == 0 { 0.0 } else { 1.0 };
    }
    e as f32 / n as f32
}

/// Nearest-rank percentile (`p` in 0..=100) of `values`; 0.0 when empty.
pub fn percentile(values: &[u32], p: f32) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let mut v = values.to_vec();
    v.sort_unstable();
    let rank = ((p / 100.0) * v.len() as f32).ceil() as usize;
    v[rank.clamp(1, v.len()) - 1] as f32
}

/// True if the consecutive token sequence of `term` occurs in `text`. Terms containing an
/// uppercase letter match case-sensitively, others case-insensitively.
fn contains_term(text: &str, term: &str) -> bool {
    let case_sensitive = term.chars().any(char::is_uppercase);
    let t: Vec<String> = words(term)
        .into_iter()
        .map(|w| fold(w, case_sensitive))
        .collect();
    if t.is_empty() {
        return false;
    }
    let hay: Vec<String> = words(text)
        .into_iter()
        .map(|w| fold(w, case_sensitive))
        .collect();
    hay.windows(t.len()).any(|win| win == t.as_slice())
}

fn fold(w: &str, case_sensitive: bool) -> String {
    let w: String = w
        .chars()
        .filter(|c| !matches!(c, '\'' | '\u{2019}' | '\u{2018}' | '\u{02BC}' | '`'))
        .collect();
    if case_sensitive {
        w
    } else {
        w.to_lowercase()
    }
}

/// Does the candidate contain a token found in neither raw ASR nor the reference?
fn hallucinated(s: &EvalSample) -> bool {
    let known: HashSet<String> = tokens(&s.raw_asr)
        .into_iter()
        .chain(tokens(&s.reference))
        .collect();
    tokens(&s.candidate).iter().any(|t| !known.contains(t))
}

/// Compute corpus-level metrics. Empty input yields `EvalMetrics::default()`.
///
/// * `wer` = total candidate-vs-reference edits / total reference words.
/// * `edits_per_100_words` = total edits * 100 / total candidate words (reference words if
///   the candidates are all empty).
/// * `false_flip_rate` = raw words that matched the reference but were changed or dropped by
///   the candidate, over all raw words.
/// * `entity_recall` = glossary terms present in the reference that the candidate also
///   contains, over all such terms (1.0 when no sample has any).
pub fn compute(samples: &[EvalSample]) -> EvalMetrics {
    if samples.is_empty() {
        return EvalMetrics::default();
    }
    let (mut edits, mut ref_words, mut cand_words) = (0usize, 0usize, 0usize);
    let (mut zero, mut halluc) = (0usize, 0usize);
    let (mut flips, mut raw_words) = (0usize, 0usize);
    let (mut ent_total, mut ent_hit) = (0usize, 0usize);
    let mut lat: Vec<u32> = Vec::new();

    for s in samples {
        let r = tokens(&s.reference);
        let c = tokens(&s.candidate);
        let raw = tokens(&s.raw_asr);
        let e = align_tokens(&r, &c).edits();
        edits += e;
        ref_words += r.len();
        cand_words += c.len();
        if e == 0 {
            zero += 1;
        }
        if hallucinated(s) {
            halluc += 1;
        }
        // False flips: raw words correct vs reference, then not kept by candidate.
        let raw_vs_ref = align_tokens(&r, &raw);
        let raw_vs_cand = align_tokens(&c, &raw);
        let kept: HashSet<usize> = raw_vs_cand
            .ops
            .iter()
            .filter_map(|o| match o {
                WordOp::Match { h, .. } => Some(*h),
                _ => None,
            })
            .collect();
        flips += raw_vs_ref
            .ops
            .iter()
            .filter(|o| matches!(o, WordOp::Match { h, .. } if !kept.contains(h)))
            .count();
        raw_words += raw.len();
        for term in &s.glossary {
            if contains_term(&s.reference, term) {
                ent_total += 1;
                if contains_term(&s.candidate, term) {
                    ent_hit += 1;
                }
            }
        }
        if let Some(l) = s.latency_ms {
            lat.push(l);
        }
    }

    let n = samples.len() as f32;
    let wer = if ref_words == 0 {
        if edits == 0 {
            0.0
        } else {
            1.0
        }
    } else {
        edits as f32 / ref_words as f32
    };
    let out_words = if cand_words > 0 {
        cand_words
    } else {
        ref_words
    };
    EvalMetrics {
        samples: samples.len() as u32,
        wer,
        edits_per_100_words: if out_words == 0 {
            0.0
        } else {
            edits as f32 * 100.0 / out_words as f32
        },
        zero_edit_rate: zero as f32 / n,
        hallucination_rate: halluc as f32 / n,
        false_flip_rate: if raw_words == 0 {
            0.0
        } else {
            flips as f32 / raw_words as f32
        },
        entity_recall: if ent_total == 0 {
            1.0
        } else {
            ent_hit as f32 / ent_total as f32
        },
        latency_p50_ms: percentile(&lat, 50.0),
        latency_p95_ms: percentile(&lat, 95.0),
        latency_p99_ms: percentile(&lat, 99.0),
    }
}

/// Promotion thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GateConfig {
    /// Minimum samples in both metric sets.
    pub min_samples: u32,
    /// Required absolute WER improvement (and always strictly > 0).
    pub min_wer_gain: f32,
    pub max_hallucination_increase: f32,
    pub max_false_flip_increase: f32,
    /// Allowed entity-recall drop.
    pub max_entity_recall_drop: f32,
    /// Allowed p95 latency growth, percent.
    pub max_p95_latency_increase_pct: f32,
}

impl Default for GateConfig {
    fn default() -> Self {
        Self {
            min_samples: 30,
            min_wer_gain: 0.005,
            max_hallucination_increase: 0.0,
            max_false_flip_increase: 0.0,
            max_entity_recall_drop: 0.0,
            max_p95_latency_increase_pct: 25.0,
        }
    }
}

const EPS: f32 = 1e-6;

/// Decide whether `candidate` may replace `active` (both measured on the same hold-out).
pub fn gate(active: &EvalMetrics, candidate: &EvalMetrics, cfg: &GateConfig) -> GateDecision {
    let mut reasons = Vec::new();
    if active.samples < cfg.min_samples || candidate.samples < cfg.min_samples {
        reasons.push(format!(
            "not enough hold-out samples: active {}, candidate {}, need at least {}",
            active.samples, candidate.samples, cfg.min_samples
        ));
    }
    let gain = active.wer - candidate.wer;
    if gain <= EPS || gain + EPS < cfg.min_wer_gain {
        reasons.push(format!(
            "WER gain {:.2} points is below the required {:.2} points (active {:.2}%, candidate {:.2}%)",
            gain * 100.0,
            cfg.min_wer_gain.max(0.0) * 100.0,
            active.wer * 100.0,
            candidate.wer * 100.0
        ));
    }
    let dh = candidate.hallucination_rate - active.hallucination_rate;
    if dh > cfg.max_hallucination_increase + EPS {
        reasons.push(format!(
            "hallucination rate rose by {:.2} points ({:.2}% -> {:.2}%)",
            dh * 100.0,
            active.hallucination_rate * 100.0,
            candidate.hallucination_rate * 100.0
        ));
    }
    let df = candidate.false_flip_rate - active.false_flip_rate;
    if df > cfg.max_false_flip_increase + EPS {
        reasons.push(format!(
            "false-flip rate rose by {:.2} points ({:.2}% -> {:.2}%)",
            df * 100.0,
            active.false_flip_rate * 100.0,
            candidate.false_flip_rate * 100.0
        ));
    }
    let de = active.entity_recall - candidate.entity_recall;
    if de > cfg.max_entity_recall_drop + EPS {
        reasons.push(format!(
            "entity recall dropped by {:.2} points ({:.2}% -> {:.2}%)",
            de * 100.0,
            active.entity_recall * 100.0,
            candidate.entity_recall * 100.0
        ));
    }
    let pct = if active.latency_p95_ms > 0.0 {
        (candidate.latency_p95_ms - active.latency_p95_ms) / active.latency_p95_ms * 100.0
    } else {
        0.0
    };
    if pct > cfg.max_p95_latency_increase_pct + EPS {
        reasons.push(format!(
            "p95 latency rose {:.1}% ({:.0} ms -> {:.0} ms), limit {:.1}%",
            pct, active.latency_p95_ms, candidate.latency_p95_ms, cfg.max_p95_latency_increase_pct
        ));
    }
    if reasons.is_empty() {
        GateDecision::Promote {
            summary: format!(
                "WER {:.2}% -> {:.2}% (-{:.2} points); hallucination {:+.2} pts, false flips {:+.2} pts, entity recall {:+.2} pts, p95 latency {:+.1}% over {} samples",
                active.wer * 100.0,
                candidate.wer * 100.0,
                gain * 100.0,
                dh * 100.0,
                df * 100.0,
                -de * 100.0,
                pct,
                candidate.samples
            ),
        }
    } else {
        GateDecision::Reject { reasons }
    }
}

fn mix64(mut x: u64) -> u64 {
    // splitmix64 finalizer
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Deterministic hold-out split. Each id is assigned by a seeded hash independent of other
/// ids, so appending new ids never moves existing ones. `fraction` is clamped to 0.15..=0.20
/// (non-finite -> 0.15). Returns `(train, holdout)` preserving input order.
pub fn split_holdout(ids: &[i64], fraction: f32, seed: u64) -> (Vec<i64>, Vec<i64>) {
    let f = if fraction.is_finite() {
        fraction.clamp(0.15, 0.20)
    } else {
        0.15
    };
    let (mut train, mut holdout) = (Vec::new(), Vec::new());
    for &id in ids {
        let h = mix64(mix64(seed) ^ (id as u64));
        let u = (h >> 11) as f64 / (1u64 << 53) as f64;
        if u < f as f64 {
            holdout.push(id);
        } else {
            train.push(id);
        }
    }
    (train, holdout)
}

/// Build eval samples from dictation history. Only rows with a non-blank verified text are
/// used; candidate = pasted text (or cleaned if nothing was pasted).
pub fn samples_from_records(records: &[DictationRecord], glossary: &[String]) -> Vec<EvalSample> {
    records
        .iter()
        .filter_map(|r| {
            let verified = r.verified.as_deref().filter(|v| !v.trim().is_empty())?;
            let candidate = if r.pasted.trim().is_empty() {
                &r.cleaned
            } else {
                &r.pasted
            };
            Some(EvalSample {
                raw_asr: r.raw_asr.clone(),
                candidate: candidate.clone(),
                reference: verified.to_owned(),
                glossary: glossary.to_vec(),
                latency_ms: (r.latency.release_to_paste_ms > 0)
                    .then_some(r.latency.release_to_paste_ms),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{AppCategory, AudioStats, MicProfile, QualityMode, StageLatency};

    fn s(raw: &str, cand: &str, reference: &str) -> EvalSample {
        EvalSample {
            raw_asr: raw.into(),
            candidate: cand.into(),
            reference: reference.into(),
            ..Default::default()
        }
    }

    // ---- WER ----
    #[test]
    fn wer_identical_is_zero() {
        assert_eq!(wer("hello world", "hello world"), 0.0);
    }
    #[test]
    fn wer_ignores_case_and_punctuation() {
        assert_eq!(wer("Hello, world!", "hello world"), 0.0);
        assert_eq!(wer("don't", "dont"), 0.0);
    }
    #[test]
    fn wer_both_empty_zero() {
        assert_eq!(wer("", ""), 0.0);
        assert_eq!(wer("  ", "..."), 0.0);
    }
    #[test]
    fn wer_empty_reference_nonempty_hyp_is_one() {
        assert_eq!(wer("", "hi there"), 1.0);
    }
    #[test]
    fn wer_empty_hyp_is_one() {
        assert_eq!(wer("a b c", ""), 1.0);
    }
    #[test]
    fn wer_all_wrong() {
        assert_eq!(wer("a b c", "x y z"), 1.0);
    }
    #[test]
    fn wer_single_sub() {
        assert!((wer("a b c d", "a x c d") - 0.25).abs() < 1e-6);
    }
    #[test]
    fn wer_can_exceed_one() {
        assert!(wer("a", "a b c") > 1.0);
    }
    #[test]
    fn alignment_counts() {
        let a = align("the cat sat down", "the dog sat");
        assert_eq!(a.matches(), 2);
        assert_eq!(a.substitutions(), 1);
        assert_eq!(a.deletions(), 1);
        assert_eq!(a.insertions(), 0);
        assert_eq!(a.edits(), 2);
        assert_eq!(word_edits("a b", "a b c"), 1);
        assert_eq!(align("a b", "a b c").insertions(), 1);
    }

    // ---- percentiles ----
    #[test]
    fn percentile_nearest_rank() {
        let v: Vec<u32> = (1..=100).collect();
        assert_eq!(percentile(&v, 50.0), 50.0);
        assert_eq!(percentile(&v, 95.0), 95.0);
        assert_eq!(percentile(&v, 99.0), 99.0);
        assert_eq!(percentile(&[7], 99.0), 7.0);
        assert_eq!(percentile(&[], 50.0), 0.0);
        assert_eq!(percentile(&[10, 20, 30, 40], 50.0), 20.0);
    }
    #[test]
    fn latency_ignores_none() {
        let mut a = s("a", "a", "a");
        a.latency_ms = Some(100);
        let b = s("a", "a", "a");
        let mut c = s("a", "a", "a");
        c.latency_ms = Some(300);
        let m = compute(&[a, b, c]);
        assert_eq!(m.latency_p50_ms, 100.0);
        assert_eq!(m.latency_p95_ms, 300.0);
        assert_eq!(m.latency_p99_ms, 300.0);
    }

    // ---- compute ----
    #[test]
    fn compute_empty_is_default() {
        assert_eq!(compute(&[]), EvalMetrics::default());
    }
    #[test]
    fn compute_corpus_level_wer() {
        // 1 edit over 2 words + 0 edits over 8 words = 1/10, not mean of (0.5, 0.0)
        let m = compute(&[
            s("a x", "a x", "a b"),
            s("1 2 3 4 5 6 7 8", "1 2 3 4 5 6 7 8", "1 2 3 4 5 6 7 8"),
        ]);
        assert!((m.wer - 0.1).abs() < 1e-6);
        assert_eq!(m.samples, 2);
    }
    #[test]
    fn compute_zero_edit_rate() {
        let m = compute(&[s("a", "a", "a"), s("a", "b", "a"), s("a", "a.", "A")]);
        assert!((m.zero_edit_rate - 2.0 / 3.0).abs() < 1e-6);
    }
    #[test]
    fn compute_edits_per_100() {
        let m = compute(&[s("a b c d", "a b c x", "a b c d")]);
        assert!((m.edits_per_100_words - 25.0).abs() < 1e-4);
    }
    #[test]
    fn hallucination_detects_invented_token() {
        let m = compute(&[s("send the file", "send the file please", "send the file")]);
        assert_eq!(m.hallucination_rate, 1.0);
    }
    #[test]
    fn hallucination_not_for_legit_fix() {
        // "teh" fixed to "the": token present in reference, so supported.
        let m = compute(&[s("teh cat", "the cat", "the cat")]);
        assert_eq!(m.hallucination_rate, 0.0);
    }
    #[test]
    fn hallucination_counts_numbers() {
        let m = compute(&[s("call me at five", "call me at 5", "call me at five")]);
        assert_eq!(m.hallucination_rate, 1.0);
        let m = compute(&[s("call me at five", "call me at 5", "call me at 5")]);
        assert_eq!(m.hallucination_rate, 0.0);
    }
    #[test]
    fn false_flip_when_correct_word_changed() {
        let m = compute(&[s("the cat sat", "the cap sat", "the cat sat")]);
        assert!((m.false_flip_rate - 1.0 / 3.0).abs() < 1e-6);
    }
    #[test]
    fn false_flip_when_correct_word_dropped() {
        let m = compute(&[s("the cat sat", "the sat", "the cat sat")]);
        assert!((m.false_flip_rate - 1.0 / 3.0).abs() < 1e-6);
    }
    #[test]
    fn no_false_flip_when_wrong_word_fixed() {
        let m = compute(&[s("the cap sat", "the cat sat", "the cat sat")]);
        assert_eq!(m.false_flip_rate, 0.0);
    }
    #[test]
    fn no_false_flip_when_only_formatting_changes() {
        let m = compute(&[s("the cat sat", "The cat sat.", "the cat sat")]);
        assert_eq!(m.false_flip_rate, 0.0);
    }
    #[test]
    fn entity_recall_basic() {
        let mut a = s("ask open view", "ask OpenView", "ask OpenView");
        a.glossary = vec!["OpenView".into(), "Zed".into()];
        // Zed is not in the reference, so it is not counted.
        assert_eq!(compute(&[a]).entity_recall, 1.0);
    }
    #[test]
    fn entity_recall_miss_and_case_sensitive() {
        let mut a = s("ask openview", "ask openview", "ask OpenView");
        a.glossary = vec!["OpenView".into()];
        assert_eq!(compute(&[a]).entity_recall, 0.0);
        let mut b = s("ask OpenView", "ask openview", "ask openview");
        b.glossary = vec!["openview".into()];
        assert_eq!(compute(&[b]).entity_recall, 1.0);
    }
    #[test]
    fn entity_recall_multiword_and_partial() {
        let mut a = s("x", "meet Slop Flow now", "meet Slop Flow now Bob");
        a.glossary = vec!["Slop Flow".into(), "Bob".into()];
        assert!((compute(&[a]).entity_recall - 0.5).abs() < 1e-6);
    }
    #[test]
    fn entity_recall_defaults_to_one_without_terms() {
        assert_eq!(compute(&[s("a", "a", "a")]).entity_recall, 1.0);
    }

    // ---- gate ----
    fn base() -> EvalMetrics {
        EvalMetrics {
            samples: 50,
            wer: 0.10,
            hallucination_rate: 0.02,
            false_flip_rate: 0.01,
            entity_recall: 0.90,
            latency_p95_ms: 400.0,
            ..Default::default()
        }
    }
    fn better() -> EvalMetrics {
        EvalMetrics {
            wer: 0.08,
            ..base()
        }
    }
    fn reasons(d: GateDecision) -> Vec<String> {
        match d {
            GateDecision::Reject { reasons } => reasons,
            GateDecision::Promote { summary } => panic!("unexpected promote: {summary}"),
        }
    }
    #[test]
    fn gate_promotes_strict_win() {
        match gate(&base(), &better(), &GateConfig::default()) {
            GateDecision::Promote { summary } => assert!(summary.contains("10.00% -> 8.00%")),
            d => panic!("{d:?}"),
        }
    }
    #[test]
    fn gate_rejects_too_few_samples() {
        let c = EvalMetrics {
            samples: 10,
            ..better()
        };
        let r = reasons(gate(&base(), &c, &GateConfig::default()));
        assert!(r.iter().any(|x| x.contains("not enough")));
    }
    #[test]
    fn gate_rejects_equal_wer() {
        let r = reasons(gate(&base(), &base(), &GateConfig::default()));
        assert_eq!(r.len(), 1);
        assert!(r[0].contains("WER"));
    }
    #[test]
    fn gate_rejects_small_gain() {
        let c = EvalMetrics {
            wer: 0.098,
            ..base()
        };
        assert_eq!(reasons(gate(&base(), &c, &GateConfig::default())).len(), 1);
    }
    #[test]
    fn gate_accepts_gain_exactly_at_threshold() {
        let c = EvalMetrics {
            wer: 0.095,
            ..base()
        };
        assert!(matches!(
            gate(&base(), &c, &GateConfig::default()),
            GateDecision::Promote { .. }
        ));
    }
    #[test]
    fn gate_zero_min_gain_still_needs_strict_win() {
        let cfg = GateConfig {
            min_wer_gain: 0.0,
            ..Default::default()
        };
        assert!(matches!(
            gate(&base(), &base(), &cfg),
            GateDecision::Reject { .. }
        ));
    }
    #[test]
    fn gate_rejects_hallucination_regression() {
        let c = EvalMetrics {
            hallucination_rate: 0.03,
            ..better()
        };
        let r = reasons(gate(&base(), &c, &GateConfig::default()));
        assert!(r.iter().any(|x| x.contains("hallucination")));
    }
    #[test]
    fn gate_rejects_false_flip_regression() {
        let c = EvalMetrics {
            false_flip_rate: 0.02,
            ..better()
        };
        let r = reasons(gate(&base(), &c, &GateConfig::default()));
        assert!(r.iter().any(|x| x.contains("false-flip")));
    }
    #[test]
    fn gate_rejects_entity_recall_drop() {
        let c = EvalMetrics {
            entity_recall: 0.85,
            ..better()
        };
        let r = reasons(gate(&base(), &c, &GateConfig::default()));
        assert!(r.iter().any(|x| x.contains("entity recall")));
    }
    #[test]
    fn gate_rejects_latency_blowup_but_allows_bounded() {
        let slow = EvalMetrics {
            latency_p95_ms: 600.0,
            ..better()
        };
        let r = reasons(gate(&base(), &slow, &GateConfig::default()));
        assert!(r.iter().any(|x| x.contains("latency")));
        let ok = EvalMetrics {
            latency_p95_ms: 480.0,
            ..better()
        };
        assert!(matches!(
            gate(&base(), &ok, &GateConfig::default()),
            GateDecision::Promote { .. }
        ));
    }
    #[test]
    fn gate_lists_every_failed_criterion() {
        let c = EvalMetrics {
            samples: 5,
            wer: 0.2,
            hallucination_rate: 0.5,
            false_flip_rate: 0.5,
            entity_recall: 0.1,
            latency_p95_ms: 4000.0,
            ..Default::default()
        };
        assert_eq!(reasons(gate(&base(), &c, &GateConfig::default())).len(), 6);
    }
    #[test]
    fn gate_respects_relaxed_config() {
        let cfg = GateConfig {
            max_hallucination_increase: 0.05,
            ..Default::default()
        };
        let c = EvalMetrics {
            hallucination_rate: 0.05,
            ..better()
        };
        assert!(matches!(
            gate(&base(), &c, &cfg),
            GateDecision::Promote { .. }
        ));
    }

    // ---- split ----
    #[test]
    fn split_is_deterministic_and_partitions() {
        let ids: Vec<i64> = (1..=500).collect();
        let a = split_holdout(&ids, 0.2, 7);
        assert_eq!(a, split_holdout(&ids, 0.2, 7));
        assert_eq!(a.0.len() + a.1.len(), 500);
        assert!(a.0.iter().all(|i| !a.1.contains(i)));
    }
    #[test]
    fn split_seed_changes_assignment() {
        let ids: Vec<i64> = (1..=500).collect();
        assert_ne!(split_holdout(&ids, 0.2, 1).1, split_holdout(&ids, 0.2, 2).1);
    }
    #[test]
    fn split_stable_when_appending() {
        let ids: Vec<i64> = (1..=300).collect();
        let more: Vec<i64> = (1..=600).collect();
        let (_, h1) = split_holdout(&ids, 0.18, 42);
        let (_, h2) = split_holdout(&more, 0.18, 42);
        let h2_old: Vec<i64> = h2.iter().copied().filter(|i| *i <= 300).collect();
        assert_eq!(h1, h2_old);
    }
    #[test]
    fn split_fraction_roughly_respected_and_clamped() {
        let ids: Vec<i64> = (1..=5000).collect();
        let (_, h) = split_holdout(&ids, 0.2, 3);
        let f = h.len() as f32 / 5000.0;
        assert!((0.17..0.23).contains(&f), "{f}");
        assert_eq!(split_holdout(&ids, 0.9, 3), split_holdout(&ids, 0.2, 3));
        assert_eq!(split_holdout(&ids, 0.0, 3), split_holdout(&ids, 0.15, 3));
        assert_eq!(
            split_holdout(&ids, f32::NAN, 3),
            split_holdout(&ids, 0.15, 3)
        );
    }
    #[test]
    fn split_handles_empty_and_negative_ids() {
        assert_eq!(split_holdout(&[], 0.2, 1), (vec![], vec![]));
        let (t, h) = split_holdout(&[-5, -1, 0], 0.2, 1);
        assert_eq!(t.len() + h.len(), 3);
    }

    // ---- records ----
    fn rec(id: i64, verified: Option<&str>, pasted: &str, cleaned: &str) -> DictationRecord {
        DictationRecord {
            id,
            created_at: 0,
            mic: MicProfile::default(),
            stats: AudioStats::default(),
            raw_asr: "raw text".into(),
            cleaned: cleaned.into(),
            pasted: pasted.into(),
            verified: verified.map(Into::into),
            process_name: String::new(),
            window_title: String::new(),
            category: AppCategory::default(),
            raw_wav: None,
            conditioned_wav: None,
            asr_model_id: String::new(),
            cleanup_model_id: None,
            mode: QualityMode::default(),
            latency: StageLatency {
                release_to_paste_ms: 250,
                ..Default::default()
            },
        }
    }
    #[test]
    fn records_only_verified_rows() {
        let recs = vec![
            rec(1, Some("good text"), "pasted", "cleaned"),
            rec(2, None, "p", "c"),
            rec(3, Some("   "), "p", "c"),
            rec(4, Some("v"), "", "cleaned only"),
        ];
        let out = samples_from_records(&recs, &["Bob".to_string()]);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].candidate, "pasted");
        assert_eq!(out[0].reference, "good text");
        assert_eq!(out[0].raw_asr, "raw text");
        assert_eq!(out[0].latency_ms, Some(250));
        assert_eq!(out[0].glossary, vec!["Bob".to_string()]);
        assert_eq!(out[1].candidate, "cleaned only");
    }
    #[test]
    fn zero_latency_becomes_none() {
        let mut r = rec(1, Some("v"), "p", "c");
        r.latency.release_to_paste_ms = 0;
        assert_eq!(samples_from_records(&[r], &[])[0].latency_ms, None);
    }

    // ---- serde ----
    #[test]
    fn sample_json_camel_case_with_defaults() {
        let j = r#"{"rawAsr":"a","candidate":"b","reference":"c"}"#;
        let v: EvalSample = serde_json::from_str(j).unwrap();
        assert!(v.glossary.is_empty() && v.latency_ms.is_none());
        let back = serde_json::to_value(&v).unwrap();
        assert!(back.get("rawAsr").is_some() && back.get("latencyMs").is_some());
    }
}
