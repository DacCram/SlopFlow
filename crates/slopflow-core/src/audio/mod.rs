//! Pre-ASR audio for quiet/mumbled speech (work package P1-B).
//!
//! All buffers are 16 kHz mono `f32` in `[-1, 1]`, processed in batch per utterance.
//!
//! * [`conditioning`] — DC removal -> high-pass -> speech-gated loudness -> soft compressor ->
//!   peak limiter, driven by `ConditioningConfig`; also fills `AudioStats`.
//! * [`preroll`] — fixed-capacity sample ring kept while the stream is warm.
//! * [`meter`] — live `LevelMeter` with a slow noise-floor tracker for SNR.
//! * [`vad_gate`] — Silero probabilities + `VadParams` -> speech span with pre-pad/hangover and
//!   silence rejection.
//! * [`stream`] — the conditioning chain in causal per-frame form for the capture hot path
//!   (live decode and VAD never see a finished utterance), plus raw utterance statistics.
//! * [`hfp_sim`] — deterministic CVSD/mSBC/quiet/mumble degradation for tests and benchmarks.

pub mod conditioning;
pub mod hfp_sim;
pub mod meter;
pub mod mic_choice;
pub mod preroll;
pub mod stream;
pub mod vad_gate;

/// Sample rate of every buffer handled by this module.
pub const SAMPLE_RATE: u32 = 16_000;

/// Floor used when converting silence to dBFS.
pub const DB_FLOOR: f32 = -120.0;

/// Convert a linear amplitude/RMS to dBFS, floored at [`DB_FLOOR`].
pub fn to_dbfs(x: f32) -> f32 {
    if x <= 1e-6 {
        DB_FLOOR
    } else {
        (20.0 * x.log10()).max(DB_FLOOR)
    }
}

/// Convert dB to a linear gain.
pub fn db_to_lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// RMS of a slice (0 for empty).
pub fn rms(buf: &[f32]) -> f32 {
    if buf.is_empty() {
        return 0.0;
    }
    let e: f64 = buf.iter().map(|&x| (x as f64) * (x as f64)).sum();
    (e / buf.len() as f64).sqrt() as f32
}

/// Absolute peak of a slice.
pub fn peak(buf: &[f32]) -> f32 {
    buf.iter().fold(0.0f32, |m, &x| m.max(x.abs()))
}
