//! Live input level meter (`slopflow://level`, ~20 Hz).

use super::{peak, rms, to_dbfs, SAMPLE_RATE};
use crate::contracts::LevelMeter;

/// Noise floor rises by at most this many dB per second (slow), falls instantly.
const FLOOR_RISE_DB_PER_S: f32 = 2.0;
/// A block counts as speech this far above the noise floor...
const SPEECH_MARGIN_DB: f32 = 9.0;
/// ...and above this absolute level.
const SPEECH_ABS_DBFS: f32 = -55.0;

#[derive(Debug, Clone)]
pub struct Meter {
    floor_dbfs: f32,
}

impl Default for Meter {
    fn default() -> Self {
        Self::new()
    }
}

impl Meter {
    pub fn new() -> Self {
        Meter { floor_dbfs: -60.0 }
    }

    pub fn noise_floor_dbfs(&self) -> f32 {
        self.floor_dbfs
    }

    pub fn reset(&mut self) {
        self.floor_dbfs = -60.0;
    }

    /// Measure one block (any length > 0) and update the noise-floor tracker.
    pub fn process(&mut self, block: &[f32]) -> LevelMeter {
        if block.is_empty() {
            return LevelMeter {
                rms_dbfs: super::DB_FLOOR,
                peak_dbfs: super::DB_FLOOR,
                snr_db: 0.0,
                speech: false,
            };
        }
        let rms_db = to_dbfs(rms(block));
        let peak_db = to_dbfs(peak(block));
        let secs = block.len() as f32 / SAMPLE_RATE as f32;
        if rms_db < self.floor_dbfs {
            self.floor_dbfs = rms_db;
        } else {
            self.floor_dbfs = (self.floor_dbfs + FLOOR_RISE_DB_PER_S * secs).min(rms_db);
        }
        let snr = (rms_db - self.floor_dbfs).max(0.0);
        LevelMeter {
            rms_dbfs: rms_db,
            peak_dbfs: peak_db,
            snr_db: snr,
            speech: rms_db > SPEECH_ABS_DBFS && snr >= SPEECH_MARGIN_DB,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (2.0 * std::f32::consts::PI * 300.0 * i as f32 / 16000.0).sin())
            .collect()
    }

    #[test]
    fn silence_reports_floor() {
        let mut m = Meter::new();
        let r = m.process(&vec![0.0; 800]);
        assert_eq!(r.rms_dbfs, super::super::DB_FLOOR);
        assert!(!r.speech);
    }

    #[test]
    fn tone_levels_correct() {
        let mut m = Meter::new();
        let r = m.process(&tone(0.1, 800));
        assert!((r.peak_dbfs + 20.0).abs() < 0.5);
        assert!((r.rms_dbfs + 23.0).abs() < 0.5);
    }

    #[test]
    fn speech_after_noise_has_high_snr() {
        let mut m = Meter::new();
        for _ in 0..20 {
            m.process(&tone(0.0005, 800));
        }
        let r = m.process(&tone(0.1, 800));
        assert!(r.speech);
        assert!(r.snr_db > 30.0, "snr {}", r.snr_db);
    }

    #[test]
    fn steady_noise_is_not_speech() {
        let mut m = Meter::new();
        let mut last = m.process(&tone(0.002, 800));
        for _ in 0..40 {
            last = m.process(&tone(0.002, 800));
        }
        assert!(!last.speech);
        assert!(last.snr_db < 1.0);
    }

    #[test]
    fn floor_rises_slowly_and_falls_fast() {
        let mut m = Meter::new();
        m.process(&tone(0.0001, 800));
        let low = m.noise_floor_dbfs();
        m.process(&tone(0.1, 800)); // 50 ms of loud
        assert!(m.noise_floor_dbfs() - low < 1.0);
        m.process(&tone(0.00001, 800));
        assert!(m.noise_floor_dbfs() < low);
    }

    #[test]
    fn empty_block_is_safe() {
        let mut m = Meter::new();
        assert!(!m.process(&[]).speech);
    }
}
