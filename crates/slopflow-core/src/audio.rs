//! Pre-ASR audio for quiet/mumbled speech (work package P1-B).
//!
//! Planned submodules: `conditioning` (DC removal -> high-pass -> speech-gated loudness +
//! soft compression -> limiter, driven by `ConditioningConfig`), `preroll` (350–500 ms ring
//! buffer), `meter` (RMS/peak/SNR -> `AudioStats`, `LevelMeter`), `vad_gate` (Silero
//! probabilities + `VadParams` -> speech span with pre-pad/hangover, silence rejection),
//! `hfp_sim` (CVSD/mSBC/quiet/mumble degradation used by tests and benchmarks).
