//! Speech span selection from per-frame VAD probabilities.
//!
//! The span is returned in **milliseconds from the start of the buffer** (`[start_ms, end_ms)`),
//! already widened by `pre_pad_ms` / `hangover_ms` and clamped to
//! `[0, probs.len() * frame_ms]`. Callers convert with [`Span::to_samples`] and clamp to the
//! real buffer length (the final frame may be partial).

use crate::contracts::VadParams;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start_ms: u32,
    pub end_ms: u32,
}

impl Span {
    pub fn len_ms(&self) -> u32 {
        self.end_ms - self.start_ms
    }

    /// Sample range `[start, end)` at `sample_rate`.
    pub fn to_samples(&self, sample_rate: u32) -> (usize, usize) {
        (
            (self.start_ms as u64 * sample_rate as u64 / 1000) as usize,
            (self.end_ms as u64 * sample_rate as u64 / 1000) as usize,
        )
    }
}

/// Select the utterance span.
///
/// * Hysteresis: a run starts at a frame with `prob >= threshold` and continues while
///   `prob >= neg_threshold`.
/// * Runs shorter than `min_speech_ms` are discarded (clicks).
/// * The span covers the first surviving run through the last (gaps between are kept).
/// * `None` if no run survives, or if no entry of `frame_rms_dbfs` reaches
///   `min_utterance_rms_dbfs` (silence / dead Bluetooth audio).
pub fn gate(
    probs: &[f32],
    frame_rms_dbfs: &[f32],
    frame_ms: u32,
    params: &VadParams,
) -> Option<Span> {
    if probs.is_empty() || frame_ms == 0 {
        return None;
    }
    if !frame_rms_dbfs
        .iter()
        .any(|&r| r >= params.min_utterance_rms_dbfs)
    {
        return None;
    }

    let mut first: Option<usize> = None;
    let mut last_end: usize = 0;
    let mut run_start: Option<usize> = None;
    let n = probs.len();

    let close_run = |start: usize, end: usize, first: &mut Option<usize>, last_end: &mut usize| {
        if (end - start) as u64 * frame_ms as u64 >= params.min_speech_ms as u64 {
            if first.is_none() {
                *first = Some(start);
            }
            *last_end = end;
        }
    };

    for (i, &p) in probs.iter().enumerate() {
        match run_start {
            None => {
                if p >= params.threshold {
                    run_start = Some(i);
                }
            }
            Some(s) => {
                if p < params.neg_threshold {
                    close_run(s, i, &mut first, &mut last_end);
                    run_start = None;
                    // The frame that ended the run may itself start a new one.
                    if p >= params.threshold {
                        run_start = Some(i);
                    }
                }
            }
        }
    }
    if let Some(s) = run_start {
        close_run(s, n, &mut first, &mut last_end);
    }

    let first = first?;
    let total_ms = n as u64 * frame_ms as u64;
    let start = (first as u64 * frame_ms as u64).saturating_sub(params.pre_pad_ms as u64);
    let end = (last_end as u64 * frame_ms as u64 + params.hangover_ms as u64).min(total_ms);
    Some(Span {
        start_ms: start as u32,
        end_ms: end as u32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FM: u32 = 32;

    fn params() -> VadParams {
        VadParams::default()
    }

    /// `n` frames at probability `p`.
    fn seg(p: f32, n: usize) -> Vec<f32> {
        vec![p; n]
    }

    fn loud(n: usize) -> Vec<f32> {
        vec![-30.0; n]
    }

    #[test]
    fn rejects_all_zero_probs() {
        let probs = seg(0.0, 100);
        assert_eq!(gate(&probs, &loud(100), FM, &params()), None);
    }

    #[test]
    fn rejects_silence_even_with_high_probs() {
        let probs = seg(0.9, 50);
        let rms = vec![-80.0; 50];
        assert_eq!(gate(&probs, &rms, FM, &params()), None);
    }

    #[test]
    fn rejects_empty_input() {
        assert_eq!(gate(&[], &[], FM, &params()), None);
    }

    #[test]
    fn keeps_pre_pad_and_hangover() {
        let mut probs = seg(0.0, 40);
        probs.extend(seg(0.8, 20)); // frames 40..60
        probs.extend(seg(0.0, 60));
        let s = gate(&probs, &loud(120), FM, &params()).unwrap();
        assert_eq!(s.start_ms, 40 * FM - 320);
        assert_eq!(s.end_ms, 60 * FM + 550);
    }

    #[test]
    fn clamps_at_buffer_start() {
        let mut probs = seg(0.8, 10);
        probs.extend(seg(0.0, 50));
        let s = gate(&probs, &loud(60), FM, &params()).unwrap();
        assert_eq!(s.start_ms, 0);
    }

    #[test]
    fn clamps_at_buffer_end() {
        let mut probs = seg(0.0, 50);
        probs.extend(seg(0.8, 10));
        let s = gate(&probs, &loud(60), FM, &params()).unwrap();
        assert_eq!(s.end_ms, 60 * FM);
    }

    #[test]
    fn ignores_sub_min_clicks() {
        let mut probs = seg(0.0, 30);
        probs.extend(seg(0.9, 2)); // 64 ms < 90 ms
        probs.extend(seg(0.0, 30));
        assert_eq!(gate(&probs, &loud(62), FM, &params()), None);
    }

    #[test]
    fn click_then_real_speech_uses_real_speech() {
        let mut probs = seg(0.0, 10);
        probs.extend(seg(0.9, 1));
        probs.extend(seg(0.0, 40));
        probs.extend(seg(0.9, 10)); // frames 51..61
        probs.extend(seg(0.0, 40));
        let s = gate(&probs, &loud(101), FM, &params()).unwrap();
        assert_eq!(s.start_ms, 51 * FM - 320);
    }

    #[test]
    fn hysteresis_continues_between_thresholds() {
        // 0.3 starts; 0.2 (>= neg 0.15, < start 0.25) continues; then drops.
        let mut probs = seg(0.0, 10);
        probs.extend(seg(0.3, 3));
        probs.extend(seg(0.2, 10));
        probs.extend(seg(0.0, 40));
        let s = gate(&probs, &loud(63), FM, &params()).unwrap();
        assert_eq!(s.end_ms, 23 * FM + 550);
    }

    #[test]
    fn mid_probability_alone_never_starts() {
        let probs = seg(0.2, 50); // below start threshold 0.25
        assert_eq!(gate(&probs, &loud(50), FM, &params()), None);
    }

    #[test]
    fn short_gap_below_neg_threshold_splits_runs_but_span_covers_both() {
        let mut probs = seg(0.0, 5);
        probs.extend(seg(0.9, 5));
        probs.extend(seg(0.05, 3));
        probs.extend(seg(0.9, 5));
        probs.extend(seg(0.0, 30));
        let s = gate(&probs, &loud(48), FM, &params()).unwrap();
        assert_eq!(s.start_ms, (5 * FM).saturating_sub(320));
        assert_eq!(s.end_ms, 18 * FM + 550);
    }

    #[test]
    fn span_to_samples() {
        let s = Span {
            start_ms: 100,
            end_ms: 600,
        };
        assert_eq!(s.to_samples(16000), (1600, 9600));
        assert_eq!(s.len_ms(), 500);
    }
}
