//! Streaming (per-frame) form of the conditioning chain, for the capture hot path.
//!
//! [`super::conditioning::Chain`] works on a whole utterance: it measures speech loudness
//! first and then applies one gain. Audio that is decoded live while the key is still held
//! (streaming models, chunked long-form decode) and the VAD itself never see a finished
//! utterance, so they get this causal version instead: the same DC blocker and Butterworth
//! high-pass with carried state, an AGC whose gain follows the running speech level (fast to
//! cut, slow to boost, frozen on silence so Bluetooth hiss is not pumped up), then the same
//! soft-knee compressor and peak limiter with their envelopes carried across frames.
//!
//! It also keeps raw (pre-gain) statistics for the utterance, which the glue uses to reject
//! dead-air recordings (`VadParams::min_utterance_rms_dbfs`) before they reach the ASR.

use super::conditioning::Biquad;
use super::{db_to_lin, to_dbfs, DB_FLOOR, SAMPLE_RATE};
use crate::contracts::ConditioningConfig;

/// Gain changes per second when the AGC is raising the level (slow: no pumping on pauses).
const BOOST_DB_PER_S: f32 = 12.0;
/// Gain changes per second when the AGC is cutting the level (fast: no clipping on a shout).
const CUT_DB_PER_S: f32 = 60.0;
/// A frame counts as speech if it is above the silence floor and within this many dB of the
/// running speech peak.
const SPEECH_WINDOW_DB: f32 = 25.0;
/// Decay of the running speech peak, dB per second.
const PEAK_DECAY_DB_PER_S: f32 = 3.0;
/// Speech level is a mean-square average over roughly this long.
const LEVEL_TC_S: f32 = 0.4;
const MIN_GAIN_DB: f32 = -12.0;
const KNEE_DB: f32 = 6.0;

/// Raw statistics of everything fed since the last [`StreamConditioner::reset`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreamStats {
    /// Loudest raw frame RMS, dBFS (before any gain).
    pub max_raw_frame_rms_dbfs: f32,
    /// Frames counted as speech.
    pub speech_frames: u32,
    /// Frames seen.
    pub frames: u32,
    /// Gain the AGC is currently applying, dB.
    pub gain_db: f32,
}

impl Default for StreamStats {
    fn default() -> Self {
        StreamStats {
            max_raw_frame_rms_dbfs: DB_FLOOR,
            speech_frames: 0,
            frames: 0,
            gain_db: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StreamConditioner {
    cfg: ConditioningConfig,
    hp: Biquad,
    dc_x1: f64,
    dc_y1: f64,
    dc_seeded: bool,
    /// Running mean-square of speech frames (after the filters, before gain).
    speech_ms: f32,
    /// Running speech peak, dB.
    peak_db: f32,
    gain_db: f32,
    comp_env: f32,
    lim_g: f32,
    stats: StreamStats,
}

impl StreamConditioner {
    pub fn new(cfg: ConditioningConfig) -> Self {
        StreamConditioner {
            cfg,
            hp: Biquad::highpass(SAMPLE_RATE as f32, cfg.highpass_hz.max(1.0)),
            dc_x1: 0.0,
            dc_y1: 0.0,
            dc_seeded: false,
            speech_ms: 0.0,
            peak_db: DB_FLOOR,
            gain_db: 0.0,
            comp_env: 0.0,
            lim_g: 1.0,
            stats: StreamStats::default(),
        }
    }

    pub fn config(&self) -> &ConditioningConfig {
        &self.cfg
    }

    /// Forget all state: call at the start of each recording.
    pub fn reset(&mut self) {
        *self = Self::new(self.cfg);
    }

    pub fn stats(&self) -> StreamStats {
        self.stats
    }

    /// Condition one frame in place (any length; the capture path uses 32 ms frames).
    /// With `enabled == false` the samples are untouched but raw stats are still kept.
    pub fn process(&mut self, frame: &mut [f32]) {
        if frame.is_empty() {
            return;
        }
        let raw_db = ms_db(mean_square(frame));
        self.stats.frames += 1;
        self.stats.max_raw_frame_rms_dbfs = self.stats.max_raw_frame_rms_dbfs.max(raw_db);
        let cfg = self.cfg;
        let frame_s = frame.len() as f32 / SAMPLE_RATE as f32;

        if !cfg.enabled {
            if raw_db > cfg.silence_floor_dbfs {
                self.stats.speech_frames += 1;
            }
            return;
        }

        if cfg.dc_removal {
            self.dc_block(frame);
        }
        if cfg.highpass_hz > 0.0 {
            self.hp.process(frame);
        }

        // Speech detection against a decaying running peak.
        let e = mean_square(frame);
        let db = ms_db(e);
        self.peak_db = (self.peak_db - PEAK_DECAY_DB_PER_S * frame_s).max(db);
        let speech = db > cfg.silence_floor_dbfs && db >= self.peak_db - SPEECH_WINDOW_DB;
        if speech {
            self.stats.speech_frames += 1;
            let a = (frame_s / LEVEL_TC_S).min(1.0);
            self.speech_ms = if self.speech_ms <= 0.0 {
                e
            } else {
                self.speech_ms + a * (e - self.speech_ms)
            };
            let want = (cfg.target_speech_rms_dbfs - ms_db(self.speech_ms))
                .clamp(MIN_GAIN_DB, cfg.max_gain_db.max(MIN_GAIN_DB));
            let step = if want > self.gain_db {
                BOOST_DB_PER_S * frame_s
            } else {
                CUT_DB_PER_S * frame_s
            };
            self.gain_db += (want - self.gain_db).clamp(-step, step);
        }
        // Silence: hold the gain (do not pump hiss up during pauses).
        self.stats.gain_db = self.gain_db;

        let g = db_to_lin(self.gain_db);
        for s in frame.iter_mut() {
            *s *= g;
        }
        if cfg.compressor_ratio > 1.0 {
            self.compress(frame);
        }
        self.limit(frame);
    }

    fn dc_block(&mut self, frame: &mut [f32]) {
        const R: f64 = 0.995;
        if !self.dc_seeded {
            self.dc_x1 = frame[0] as f64;
            self.dc_seeded = true;
        }
        for s in frame.iter_mut() {
            let x = *s as f64;
            let y = x - self.dc_x1 + R * self.dc_y1;
            self.dc_x1 = x;
            self.dc_y1 = y;
            *s = y as f32;
        }
    }

    fn compress(&mut self, frame: &mut [f32]) {
        let fs = SAMPLE_RATE as f32;
        let att = (-1.0 / (0.003 * fs)).exp();
        let rel = (-1.0 / (0.060 * fs)).exp();
        let threshold_db = self.cfg.compressor_threshold_dbfs;
        let inv_r = 1.0 / self.cfg.compressor_ratio;
        for s in frame.iter_mut() {
            let a = s.abs();
            let c = if a > self.comp_env { att } else { rel };
            self.comp_env = c * self.comp_env + (1.0 - c) * a;
            let x_db = to_dbfs(self.comp_env);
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

    fn limit(&mut self, frame: &mut [f32]) {
        let ceiling = db_to_lin(self.cfg.limiter_ceiling_dbfs);
        let rel = 1.0 / (0.050 * SAMPLE_RATE as f32);
        for s in frame.iter_mut() {
            let a = s.abs();
            if a * self.lim_g > ceiling {
                self.lim_g = ceiling / a;
            } else {
                self.lim_g += (1.0 - self.lim_g) * rel;
            }
            *s = (*s * self.lim_g).clamp(-ceiling, ceiling);
        }
    }
}

fn mean_square(buf: &[f32]) -> f32 {
    let e: f64 = buf.iter().map(|&x| (x as f64) * (x as f64)).sum();
    (e / buf.len().max(1) as f64) as f32
}

fn ms_db(e: f32) -> f32 {
    if e <= 1e-12 {
        DB_FLOOR
    } else {
        (10.0 * e.log10()).max(DB_FLOOR)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{peak, rms};

    const F: usize = 512;

    /// Harmonic bursts (F0 140 Hz) with 220 ms on / 120 ms off, burst RMS `db` dBFS.
    fn speechlike(db: f32, secs: f32) -> Vec<f32> {
        let n = (secs * 16000.0) as usize;
        let on = 3520usize;
        let period = on + 1920;
        let mut v: Vec<f32> = (0..n)
            .map(|i| {
                if i % period >= on {
                    return 0.0;
                }
                let t = i as f32 / 16000.0;
                (1..=8)
                    .map(|h| (2.0 * std::f32::consts::PI * 140.0 * h as f32 * t).sin() / h as f32)
                    .sum::<f32>()
            })
            .collect();
        let on_rms = {
            let s: Vec<f32> = v
                .iter()
                .enumerate()
                .filter(|(i, _)| i % period < on)
                .map(|(_, &x)| x)
                .collect();
            rms(&s)
        };
        let g = db_to_lin(db) / on_rms;
        v.iter_mut().for_each(|x| *x *= g);
        v
    }

    fn run(c: &mut StreamConditioner, buf: &mut [f32]) {
        for frame in buf.chunks_mut(F) {
            c.process(frame);
        }
    }

    fn burst_rms_db(buf: &[f32]) -> f32 {
        let loud: Vec<f32> = buf
            .chunks(320)
            .filter(|c| rms(c) > 1e-4)
            .flatten()
            .copied()
            .collect();
        to_dbfs(rms(&loud))
    }

    #[test]
    fn quiet_speech_is_raised_toward_target() {
        let mut buf = speechlike(-45.0, 6.0);
        let mut c = StreamConditioner::new(ConditioningConfig::default());
        run(&mut c, &mut buf);
        // Look at the last 2 s, after the AGC has settled.
        let tail = &buf[buf.len() - 32_000..];
        let level = burst_rms_db(tail);
        assert!(level > -30.0, "level {level}");
        assert!(c.stats().gain_db > 15.0);
        assert!(c.stats().max_raw_frame_rms_dbfs < -40.0);
    }

    #[test]
    fn gain_never_exceeds_max() {
        let mut buf = speechlike(-70.0, 4.0);
        let cfg = ConditioningConfig {
            silence_floor_dbfs: -90.0,
            ..Default::default()
        };
        let mut c = StreamConditioner::new(cfg);
        run(&mut c, &mut buf);
        assert!(c.stats().gain_db <= cfg.max_gain_db + 1e-3);
    }

    #[test]
    fn loud_speech_is_not_boosted_and_never_clips() {
        let mut buf = speechlike(-6.0, 3.0);
        let mut c = StreamConditioner::new(ConditioningConfig::default());
        run(&mut c, &mut buf);
        assert!(c.stats().gain_db <= 0.0);
        assert!(peak(&buf) <= db_to_lin(-1.0) + 1e-6);
    }

    #[test]
    fn silence_and_hiss_are_not_pumped() {
        // Hiss at -75 dBFS, below the -62 dBFS silence floor.
        let mut state = 12345u32;
        let mut buf: Vec<f32> = (0..48_000)
            .map(|_| {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                ((state >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 2.0 * db_to_lin(-75.0) * 1.7
            })
            .collect();
        let before = rms(&buf);
        let mut c = StreamConditioner::new(ConditioningConfig::default());
        run(&mut c, &mut buf);
        assert_eq!(c.stats().speech_frames, 0);
        assert!(rms(&buf) <= before * 1.05);
    }

    #[test]
    fn disabled_is_bit_exact_but_measures() {
        let orig = speechlike(-40.0, 1.0);
        let mut buf = orig.clone();
        let cfg = ConditioningConfig {
            enabled: false,
            ..Default::default()
        };
        let mut c = StreamConditioner::new(cfg);
        run(&mut c, &mut buf);
        assert_eq!(buf, orig);
        assert!(c.stats().frames > 0);
        assert!(c.stats().max_raw_frame_rms_dbfs > -45.0);
    }

    #[test]
    fn dc_offset_is_removed() {
        let mut buf = vec![0.2f32; 16_000];
        let mut c = StreamConditioner::new(ConditioningConfig::default());
        run(&mut c, &mut buf);
        let tail_mean: f32 = buf[8_000..].iter().sum::<f32>() / 8_000.0;
        assert!(tail_mean.abs() < 0.01, "mean {tail_mean}");
    }

    #[test]
    fn reset_clears_state_and_stats() {
        let mut buf = speechlike(-45.0, 3.0);
        let mut c = StreamConditioner::new(ConditioningConfig::default());
        run(&mut c, &mut buf);
        c.reset();
        assert_eq!(c.stats(), StreamStats::default());
    }

    #[test]
    fn frame_size_does_not_matter_much() {
        let src = speechlike(-45.0, 6.0);
        let mut a = src.clone();
        let mut b = src;
        let mut ca = StreamConditioner::new(ConditioningConfig::default());
        let mut cb = StreamConditioner::new(ConditioningConfig::default());
        for f in a.chunks_mut(512) {
            ca.process(f);
        }
        for f in b.chunks_mut(256) {
            cb.process(f);
        }
        let (la, lb) = (
            burst_rms_db(&a[a.len() - 32_000..]),
            burst_rms_db(&b[b.len() - 32_000..]),
        );
        assert!((la - lb).abs() < 3.0, "{la} vs {lb}");
    }
}
