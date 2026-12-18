//! Deterministic pre-ASR conditioning chain.
//!
//! DC removal -> Butterworth high-pass -> speech-gated loudness -> soft-knee compressor ->
//! peak limiter. Heavy denoising is intentionally absent (`extra_denoise` is a documented
//! no-op: no RNNoise dependency; AirPods already beamform and suppress noise, and a second
//! denoiser erases quiet consonants).

use super::{db_to_lin, to_dbfs, DB_FLOOR, SAMPLE_RATE};
use crate::contracts::{AudioStats, ConditioningConfig};

/// Analysis frame: 20 ms at 16 kHz.
pub const FRAME: usize = 320;
const FRAME_S: f32 = FRAME as f32 / SAMPLE_RATE as f32;
/// Frames within this many dB of the loudest frame count as speech.
const SPEECH_WINDOW_DB: f32 = 25.0;
const MIN_GAIN_DB: f32 = -12.0;
/// Upper bound on compressor makeup gain, dB.
const MAX_MAKEUP_DB: f32 = 6.0;
const KNEE_DB: f32 = 6.0;

// ---------------------------------------------------------------------------------------------
// Biquad (RBJ cookbook), f64 state.
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub(crate) struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    fn from_coeffs(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Biquad {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// 2nd-order Butterworth (Q = 1/sqrt 2) high-pass.
    pub(crate) fn highpass(fs: f32, fc: f32) -> Self {
        Self::highpass_q(fs, fc, std::f64::consts::FRAC_1_SQRT_2)
    }

    fn highpass_q(fs: f32, fc: f32, q: f64) -> Self {
        let w0 = 2.0 * std::f64::consts::PI * (fc as f64) / (fs as f64);
        let (s, c) = w0.sin_cos();
        let alpha = s / (2.0 * q);
        Self::from_coeffs(
            (1.0 + c) / 2.0,
            -(1.0 + c),
            (1.0 + c) / 2.0,
            1.0 + alpha,
            -2.0 * c,
            1.0 - alpha,
        )
    }

    /// 2nd-order low-pass with the given Q.
    pub(crate) fn lowpass_q(fs: f32, fc: f32, q: f64) -> Self {
        let w0 = 2.0 * std::f64::consts::PI * (fc as f64) / (fs as f64);
        let (s, c) = w0.sin_cos();
        let alpha = s / (2.0 * q);
        Self::from_coeffs(
            (1.0 - c) / 2.0,
            1.0 - c,
            (1.0 - c) / 2.0,
            1.0 + alpha,
            -2.0 * c,
            1.0 - alpha,
        )
    }

    #[inline]
    pub(crate) fn tick(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y as f32
    }

    pub(crate) fn process(&mut self, buf: &mut [f32]) {
        for s in buf {
            *s = self.tick(*s);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Frame analysis helpers
// ---------------------------------------------------------------------------------------------

/// Mean-square energy per 20 ms frame (the last frame may be shorter).
fn frame_energies(buf: &[f32], out: &mut Vec<f32>) {
    out.clear();
    for chunk in buf.chunks(FRAME) {
        let e: f64 = chunk.iter().map(|&x| (x as f64) * (x as f64)).sum();
        out.push((e / chunk.len() as f64) as f32);
    }
}

fn frame_len(i: usize, n: usize) -> usize {
    (n - i * FRAME).min(FRAME)
}

fn ms_to_db(e: f32) -> f32 {
    if e <= 1e-12 {
        DB_FLOOR
    } else {
        (10.0 * e.log10()).max(DB_FLOOR)
    }
}

/// Mark speech frames: above `floor_db` and within [`SPEECH_WINDOW_DB`] of the loudest frame.
fn classify(energies: &[f32], floor_db: f32, mask: &mut Vec<bool>) -> usize {
    mask.clear();
    let loudest = energies
        .iter()
        .map(|&e| ms_to_db(e))
        .fold(DB_FLOOR, f32::max);
    let mut count = 0;
    for &e in energies {
        let db = ms_to_db(e);
        let s = db > floor_db && db >= loudest - SPEECH_WINDOW_DB;
        count += s as usize;
        mask.push(s);
    }
    count
}

/// Length-weighted mean energy over frames where `mask == want`. `None` if no samples.
fn mean_energy(energies: &[f32], mask: &[bool], n: usize, want: bool) -> Option<f32> {
    let mut sum = 0.0f64;
    let mut cnt = 0usize;
    for (i, (&e, &m)) in energies.iter().zip(mask).enumerate() {
        if m == want {
            let l = frame_len(i, n);
            sum += e as f64 * l as f64;
            cnt += l;
        }
    }
    (cnt > 0).then(|| (sum / cnt as f64) as f32)
}

// ---------------------------------------------------------------------------------------------
// Chain
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Chain {
    cfg: ConditioningConfig,
    raw_e: Vec<f32>,
    e: Vec<f32>,
    mask: Vec<bool>,
}

impl Chain {
    pub fn new(cfg: ConditioningConfig) -> Self {
        Chain {
            cfg,
            raw_e: Vec::new(),
            e: Vec::new(),
            mask: Vec::new(),
        }
    }

    pub fn config(&self) -> &ConditioningConfig {
        &self.cfg
    }

    /// Condition `buf` in place (one utterance, 16 kHz mono) and return its statistics.
    /// With `enabled == false` the samples are untouched but stats are still measured.
    pub fn process(&mut self, buf: &mut [f32]) -> AudioStats {
        let n = buf.len();
        if n == 0 {
            return AudioStats::default();
        }
        let cfg = self.cfg;
        frame_energies(buf, &mut self.raw_e);
        let mut applied_gain_db = 0.0f32;

        if cfg.enabled {
            if cfg.dc_removal {
                dc_remove(buf);
            }
            if cfg.highpass_hz > 0.0 {
                // Two passes of nothing fancy: a single 2nd-order Butterworth.
                Biquad::highpass(SAMPLE_RATE as f32, cfg.highpass_hz).process(buf);
            }
            // `extra_denoise`: documented no-op (see module docs).

            frame_energies(buf, &mut self.e);
            let speech_frames = classify(&self.e, cfg.silence_floor_dbfs, &mut self.mask);
            if speech_frames > 0 {
                let e = mean_energy(&self.e, &self.mask, n, true).unwrap_or(0.0);
                let speech_db = ms_to_db(e);
                let gain_db = (cfg.target_speech_rms_dbfs - speech_db)
                    .clamp(MIN_GAIN_DB, cfg.max_gain_db.max(MIN_GAIN_DB));
                let g = db_to_lin(gain_db);
                for s in buf.iter_mut() {
                    *s *= g;
                }
                applied_gain_db = gain_db;

                if cfg.compressor_ratio > 1.0 {
                    compress(buf, cfg.compressor_threshold_dbfs, cfg.compressor_ratio);
                    // Restore (a bounded part of) the loudness the compressor took away.
                    frame_energies(buf, &mut self.e);
                    let post = mean_energy(&self.e, &self.mask, n, true).unwrap_or(0.0);
                    let pre_db = speech_db + gain_db;
                    let makeup = (pre_db - ms_to_db(post)).clamp(0.0, MAX_MAKEUP_DB);
                    if makeup > 0.05 {
                        let m = db_to_lin(makeup);
                        for s in buf.iter_mut() {
                            *s *= m;
                        }
                        applied_gain_db += makeup;
                    }
                }
            }
            limit(buf, db_to_lin(cfg.limiter_ceiling_dbfs));
        } else {
            self.e.clear();
            self.e.extend_from_slice(&self.raw_e);
            classify(&self.e, cfg.silence_floor_dbfs, &mut self.mask);
        }

        self.stats(buf, applied_gain_db)
    }

    /// Measure `buf` using the speech mask computed during `process`.
    fn stats(&mut self, buf: &[f32], applied_gain_db: f32) -> AudioStats {
        let n = buf.len();
        frame_energies(buf, &mut self.e);
        let frames = self.e.len();
        let speech_frames = self.mask.iter().filter(|&&m| m).count();

        let raw_speech = mean_energy(&self.raw_e, &self.mask, n, true);
        let speech = mean_energy(&self.e, &self.mask, n, true);
        let non_speech = mean_energy(&self.e, &self.mask, n, false);
        let snr_db = match (speech, non_speech) {
            (Some(s), Some(ns)) => (ms_to_db(s) - ms_to_db(ns)).clamp(0.0, 90.0),
            (Some(_), None) => 90.0,
            _ => 0.0,
        };

        // Syllable-rate proxy: local maxima of the speech-frame energy envelope.
        let mut peaks = 0usize;
        if let Some(mean) = speech {
            for i in 1..frames.saturating_sub(1) {
                let (p, c, nx) = (self.e[i - 1], self.e[i], self.e[i + 1]);
                if self.mask[i] && c > p && c >= nx && c > mean * 0.5 {
                    peaks += 1;
                }
            }
        }
        let speech_secs = speech_frames as f32 * FRAME_S;
        let speech_rate = if speech_secs > 0.0 {
            peaks as f32 / speech_secs
        } else {
            0.0
        };

        AudioStats {
            duration_ms: (n as u64 * 1000 / SAMPLE_RATE as u64) as u32,
            raw_speech_rms_dbfs: raw_speech.map_or(DB_FLOOR, ms_to_db),
            speech_rms_dbfs: speech.map_or(DB_FLOOR, ms_to_db),
            peak_dbfs: to_dbfs(super::peak(buf)),
            snr_db,
            speech_ratio: speech_frames as f32 / frames as f32,
            applied_gain_db,
            speech_rate_per_s: speech_rate,
        }
    }
}

/// One-pole DC blocker: `y[n] = x[n] - x[n-1] + R y[n-1]`.
fn dc_remove(buf: &mut [f32]) {
    const R: f64 = 0.995;
    let (mut x1, mut y1) = (0.0f64, 0.0f64);
    // Seed with the first sample so a constant offset does not produce a start-up step.
    if let Some(&f) = buf.first() {
        x1 = f as f64;
    }
    for s in buf {
        let x = *s as f64;
        let y = x - x1 + R * y1;
        x1 = x;
        y1 = y;
        *s = y as f32;
    }
}

/// Soft-knee downward compressor with a peak-envelope detector (3 ms attack / 60 ms release).
fn compress(buf: &mut [f32], threshold_db: f32, ratio: f32) {
    let fs = SAMPLE_RATE as f32;
    let att = (-1.0 / (0.003 * fs)).exp();
    let rel = (-1.0 / (0.060 * fs)).exp();
    let inv_r = 1.0 / ratio;
    let mut env = 0.0f32;
    for s in buf {
        let a = s.abs();
        let c = if a > env { att } else { rel };
        env = c * env + (1.0 - c) * a;
        let x_db = to_dbfs(env);
        let over = x_db - threshold_db;
        let y_db = if 2.0 * over < -KNEE_DB {
            x_db
        } else if 2.0 * over.abs() <= KNEE_DB {
            x_db + (inv_r - 1.0) * (over + KNEE_DB / 2.0).powi(2) / (2.0 * KNEE_DB)
        } else {
            threshold_db + over * inv_r
        };
        *s *= db_to_lin(y_db - x_db);
    }
}

/// Peak limiter: instant attack, ~50 ms release, plus a final hard clamp so the ceiling is
/// never exceeded.
fn limit(buf: &mut [f32], ceiling: f32) {
    let rel = 1.0 / (0.050 * SAMPLE_RATE as f32);
    let mut g = 1.0f32;
    for s in buf {
        let a = s.abs();
        if a * g > ceiling {
            g = ceiling / a;
        } else {
            g += (1.0 - g) * rel;
        }
        *s = (*s * g).clamp(-ceiling, ceiling);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{peak, rms};

    /// Harmonic bursts (F0 140 Hz, 12 harmonics) with a raised-cosine envelope, 220 ms on /
    /// 120 ms off, scaled so the RMS inside the bursts is `db` dBFS.
    fn speechlike(db: f32, secs: f32) -> Vec<f32> {
        let n = (secs * 16000.0) as usize;
        let on = 3520usize;
        let period = on + 1920;
        let mut v: Vec<f32> = (0..n)
            .map(|i| {
                let p = i % period;
                if p >= on {
                    return 0.0;
                }
                let env = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * p as f32 / on as f32).cos();
                let t = i as f32 / 16000.0;
                let mut s = 0.0;
                for k in 1..=12 {
                    s += (2.0 * std::f32::consts::PI * 140.0 * k as f32 * t).sin() / k as f32;
                }
                s * env
            })
            .collect();
        // Normalize on the burst samples only.
        let active: Vec<f32> = v.iter().copied().filter(|x| *x != 0.0).collect();
        let g = db_to_lin(db) / rms(&active);
        for s in &mut v {
            *s *= g;
        }
        v
    }

    fn noise(db: f32, n: usize, seed: u32) -> Vec<f32> {
        let mut x = seed.max(1);
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x as f32 / u32::MAX as f32 * 2.0 - 1.0) * db_to_lin(db) * 1.732
            })
            .collect()
    }

    #[test]
    fn quiet_speech_lifted_to_target_without_clipping() {
        let cfg = ConditioningConfig::default();
        let mut buf = speechlike(-40.0, 3.0);
        let st = Chain::new(cfg).process(&mut buf);
        assert!(
            (st.speech_rms_dbfs + 20.0).abs() <= 2.0,
            "speech rms {}",
            st.speech_rms_dbfs
        );
        assert!(
            st.peak_dbfs <= cfg.limiter_ceiling_dbfs + 0.01,
            "{}",
            st.peak_dbfs
        );
        assert!(peak(&buf) <= db_to_lin(cfg.limiter_ceiling_dbfs) + 1e-6);
        assert!(st.applied_gain_db > 15.0);
        assert!(st.raw_speech_rms_dbfs < -35.0);
        assert!(st.speech_ratio > 0.3 && st.speech_ratio < 0.9);
    }

    #[test]
    fn silence_only_buffer_is_not_boosted() {
        let mut buf = noise(-70.0, 16000, 7);
        let st = Chain::new(ConditioningConfig::default()).process(&mut buf);
        assert!(st.applied_gain_db.abs() < 0.5, "{}", st.applied_gain_db);
        assert!(to_dbfs(rms(&buf)) < -65.0);
        assert_eq!(st.speech_ratio, 0.0);
    }

    #[test]
    fn dc_offset_removed() {
        let mut buf: Vec<f32> = noise(-50.0, 16000, 3).iter().map(|x| x + 0.1).collect();
        let cfg = ConditioningConfig {
            max_gain_db: 0.0,
            ..Default::default()
        };
        Chain::new(cfg).process(&mut buf);
        let mean: f32 = buf[8000..].iter().sum::<f32>() / 8000.0;
        assert!(mean.abs() < 0.002, "mean {mean}");
    }

    #[test]
    fn highpass_attenuates_30hz_hum_at_least_12db() {
        let hum = |f: f32| -> Vec<f32> {
            (0..16000)
                .map(|i| 0.2 * (2.0 * std::f32::consts::PI * f * i as f32 / 16000.0).sin())
                .collect()
        };
        let mut a = hum(30.0);
        let mut b = hum(1000.0);
        let mut hp = Biquad::highpass(16000.0, 75.0);
        hp.process(&mut a);
        let mut hp = Biquad::highpass(16000.0, 75.0);
        hp.process(&mut b);
        let att = to_dbfs(rms(&b[4000..])) - to_dbfs(rms(&a[4000..]));
        assert!(att >= 12.0, "attenuation {att}");
    }

    #[test]
    fn disabled_is_passthrough_with_stats() {
        let cfg = ConditioningConfig {
            enabled: false,
            ..Default::default()
        };
        let orig = speechlike(-30.0, 1.5);
        let mut buf = orig.clone();
        let st = Chain::new(cfg).process(&mut buf);
        assert_eq!(buf, orig);
        assert_eq!(st.applied_gain_db, 0.0);
        assert!((st.speech_rms_dbfs - st.raw_speech_rms_dbfs).abs() < 1e-3);
        assert!(st.speech_rms_dbfs > -35.0);
        assert_eq!(st.duration_ms, 1500);
    }

    #[test]
    fn limiter_never_exceeds_ceiling_on_loud_input() {
        let mut buf = speechlike(-3.0, 2.0);
        for s in buf.iter_mut().step_by(777) {
            *s = 1.0;
        }
        let cfg = ConditioningConfig::default();
        let st = Chain::new(cfg).process(&mut buf);
        assert!(peak(&buf) <= db_to_lin(cfg.limiter_ceiling_dbfs) + 1e-6);
        assert!(st.applied_gain_db <= 0.0 + 1e-3 || st.applied_gain_db < 7.0);
    }

    #[test]
    fn loud_speech_is_attenuated_by_at_most_12db() {
        let cfg = ConditioningConfig {
            compressor_ratio: 1.0,
            ..Default::default()
        };
        let mut buf = speechlike(-2.0, 1.5);
        let st = Chain::new(cfg).process(&mut buf);
        assert!((st.applied_gain_db + 12.0).abs() < 0.01);
    }

    #[test]
    fn gain_never_exceeds_max_gain() {
        let cfg = ConditioningConfig {
            max_gain_db: 10.0,
            compressor_ratio: 1.0,
            ..Default::default()
        };
        let mut buf = speechlike(-50.0, 1.5);
        let st = Chain::new(cfg).process(&mut buf);
        assert!((st.applied_gain_db - 10.0).abs() < 0.01);
    }

    #[test]
    fn noise_between_bursts_not_boosted_like_speech() {
        let mut buf = speechlike(-40.0, 3.0);
        let nz = noise(-75.0, buf.len(), 11);
        for (s, n) in buf.iter_mut().zip(&nz) {
            *s += n;
        }
        let st = Chain::new(ConditioningConfig::default()).process(&mut buf);
        assert!(st.snr_db > 25.0, "snr {}", st.snr_db);
        assert!((st.speech_rms_dbfs + 20.0).abs() <= 2.0);
    }

    #[test]
    fn speech_rate_counts_bursts() {
        let mut buf = speechlike(-30.0, 4.0);
        let st = Chain::new(ConditioningConfig {
            enabled: false,
            ..Default::default()
        })
        .process(&mut buf);
        // ~0.34 s period, 0.22 s of speech per period => ~4.5 peaks per speech second.
        assert!(
            st.speech_rate_per_s > 2.0 && st.speech_rate_per_s < 9.0,
            "{}",
            st.speech_rate_per_s
        );
    }

    #[test]
    fn empty_buffer_ok() {
        let st = Chain::new(ConditioningConfig::default()).process(&mut []);
        assert_eq!(st, AudioStats::default());
    }

    #[test]
    fn deterministic() {
        let mut a = speechlike(-40.0, 1.0);
        let mut b = a.clone();
        let sa = Chain::new(ConditioningConfig::default()).process(&mut a);
        let sb = Chain::new(ConditioningConfig::default()).process(&mut b);
        assert_eq!(a, b);
        assert_eq!(sa, sb);
    }
}
