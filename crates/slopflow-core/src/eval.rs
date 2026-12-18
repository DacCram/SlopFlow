//! Personal evaluation metrics + training promotion gate (work package P3-A/P3-B).
//!
//! Planned API: `wer(reference, hypothesis) -> f32`, `edits_per_100_words`, `hallucination`,
//! `false_flips`, `percentiles`, `compute(&[EvalSample]) -> EvalMetrics`,
//! `gate(active: &EvalMetrics, candidate: &EvalMetrics) -> GateDecision` (promote only on a
//! strict quality win with no hallucination/false-flip regression).
