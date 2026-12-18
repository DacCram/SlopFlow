//! Deterministic Bluetooth-headset degradation for tests and benchmarks.
//!
//! Input and output are 16 kHz mono `f32`; output has the same length as the input. A tiny
//! xorshift PRNG (fixed seed) provides quantization noise so the same input always yields the
//! same output.

use super::conditioning::Biquad;
use super::{db_to_lin, SAMPLE_RATE};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HfpSim {
    /// Narrowband CVSD: low-pass ~3.4 kHz, 8 kHz sampling, coarse quantization + noise.
    Cvsd8k,
    /// Wideband mSBC: low-pass ~7 kHz, mild quantization.
    Msbc16k,
    /// Plain gain change (typically negative), e.g. a distant/quiet talker.
    Quiet { db: f32 },
    /// Mumbled speech: low-pass ~2.5 kHz and -12 dB.
    Mumble,
}

struct XorShift(u32);

impl XorShift {
    /// Uniform in [-1, 1).
    fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// 4th-order Butterworth low-pass (two RBJ sections).
fn lowpass4(fs: f32, fc: f32, buf: &mut [f32]) {
    // Butterworth section Qs for order 4.
    let mut a = Biquad::lowpass_q(fs, fc, 0.5412);
    let mut b = Biquad::lowpass_q(fs, fc, 1.3066);
    for s in buf {
        *s = b.tick(a.tick(*s));
    }
}

fn quantize(buf: &mut [f32], step: f32, noise_amp: f32, rng: &mut XorShift) {
    for s in buf {
        let n = if noise_amp > 0.0 {
            rng.next() * noise_amp
        } else {
            0.0
        };
        *s = ((*s + n) / step).round() * step;
    }
}

pub fn degrade(input: &[f32], sim: HfpSim) -> Vec<f32> {
    let fs = SAMPLE_RATE as f32;
    let mut rng = XorShift(0x2545_F491);
    let mut out = input.to_vec();
    match sim {
        HfpSim::Cvsd8k => {
            lowpass4(fs, 3400.0, &mut out);
            // Down to 8 kHz.
            let mut lo: Vec<f32> = out.iter().step_by(2).copied().collect();
            quantize(&mut lo, 1.0 / 256.0, 0.002, &mut rng);
            // Back to 16 kHz: linear interpolation, then remove imaging.
            for (i, o) in out.iter_mut().enumerate() {
                let k = i / 2;
                *o = if i % 2 == 0 {
                    lo[k]
                } else {
                    0.5 * (lo[k] + lo.get(k + 1).copied().unwrap_or(lo[k]))
                };
            }
            lowpass4(fs, 3400.0, &mut out);
        }
        HfpSim::Msbc16k => {
            lowpass4(fs, 7000.0, &mut out);
            quantize(&mut out, 1.0 / 2048.0, 0.0003, &mut rng);
        }
        HfpSim::Quiet { db } => {
            let g = db_to_lin(db);
            for s in &mut out {
                *s *= g;
            }
        }
        HfpSim::Mumble => {
            lowpass4(fs, 2500.0, &mut out);
            let g = db_to_lin(-12.0);
            for s in &mut out {
                *s *= g;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{rms, to_dbfs};

    fn tone(f: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| 0.3 * (2.0 * std::f32::consts::PI * f * i as f32 / 16000.0).sin())
            .collect()
    }

    fn level(sim: HfpSim, f: f32) -> f32 {
        let out = degrade(&tone(f, 16000), sim);
        to_dbfs(rms(&out[4000..12000]))
    }

    #[test]
    fn deterministic() {
        let x = tone(500.0, 4000);
        for sim in [
            HfpSim::Cvsd8k,
            HfpSim::Msbc16k,
            HfpSim::Quiet { db: -20.0 },
            HfpSim::Mumble,
        ] {
            assert_eq!(degrade(&x, sim), degrade(&x, sim));
            assert_eq!(degrade(&x, sim).len(), x.len());
        }
    }

    #[test]
    fn cvsd_band_limits() {
        let pass = level(HfpSim::Cvsd8k, 1000.0);
        assert!(pass > -16.0, "1k {pass}");
        assert!(pass - level(HfpSim::Cvsd8k, 5000.0) > 25.0);
        assert!(pass - level(HfpSim::Cvsd8k, 7000.0) > 25.0);
    }

    #[test]
    fn msbc_band_limits() {
        let pass = level(HfpSim::Msbc16k, 1000.0);
        assert!((pass + 13.5).abs() < 1.0, "1k {pass}");
        assert!(level(HfpSim::Msbc16k, 5000.0) > pass - 2.0);
        assert!(pass - level(HfpSim::Msbc16k, 7800.0) > 6.0);
    }

    #[test]
    fn quiet_applies_gain() {
        let a = to_dbfs(rms(&tone(500.0, 8000)));
        let b = to_dbfs(rms(&degrade(
            &tone(500.0, 8000),
            HfpSim::Quiet { db: -20.0 },
        )));
        assert!((a - b - 20.0).abs() < 0.01);
    }

    #[test]
    fn mumble_lowpass_and_attenuation() {
        let low = level(HfpSim::Mumble, 500.0);
        assert!((low + 13.5 + 12.0).abs() < 1.0, "{low}");
        assert!(low - level(HfpSim::Mumble, 5000.0) > 20.0);
    }

    #[test]
    fn empty_input() {
        assert!(degrade(&[], HfpSim::Cvsd8k).is_empty());
    }
}
