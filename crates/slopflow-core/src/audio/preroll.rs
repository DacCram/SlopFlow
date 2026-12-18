//! Fixed-capacity sample ring buffer for the warm-stream pre-roll.

use super::SAMPLE_RATE;

/// Ring of the most recent `capacity` samples.
#[derive(Debug, Clone)]
pub struct Ring {
    buf: Vec<f32>,
    /// Next write position.
    head: usize,
    len: usize,
}

impl Ring {
    /// Ring holding `capacity` samples (min 1).
    pub fn new(capacity: usize) -> Self {
        Ring {
            buf: vec![0.0; capacity.max(1)],
            head: 0,
            len: 0,
        }
    }

    /// Ring sized for `ms` milliseconds at 16 kHz.
    pub fn from_ms(ms: u32) -> Self {
        Self::new((ms as usize * SAMPLE_RATE as usize) / 1000)
    }

    pub fn capacity(&self) -> usize {
        self.buf.len()
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Append samples, overwriting the oldest when full. No allocation.
    pub fn push(&mut self, samples: &[f32]) {
        let cap = self.buf.len();
        // Only the last `cap` samples can survive.
        let samples = if samples.len() > cap {
            &samples[samples.len() - cap..]
        } else {
            samples
        };
        for &s in samples {
            self.buf[self.head] = s;
            self.head += 1;
            if self.head == cap {
                self.head = 0;
            }
        }
        self.len = (self.len + samples.len()).min(cap);
    }

    /// Copy the contents oldest-first into `out` (appended).
    pub fn snapshot_into(&self, out: &mut Vec<f32>) {
        let cap = self.buf.len();
        let start = (self.head + cap - self.len) % cap;
        out.reserve(self.len);
        if start + self.len <= cap {
            out.extend_from_slice(&self.buf[start..start + self.len]);
        } else {
            out.extend_from_slice(&self.buf[start..]);
            out.extend_from_slice(&self.buf[..self.len - (cap - start)]);
        }
    }

    /// Contents oldest-first.
    pub fn snapshot(&self) -> Vec<f32> {
        let mut v = Vec::with_capacity(self.len);
        self.snapshot_into(&mut v);
        v
    }

    pub fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_ms_capacity() {
        assert_eq!(Ring::from_ms(450).capacity(), 7200);
    }

    #[test]
    fn partial_fill_in_order() {
        let mut r = Ring::new(8);
        r.push(&[1.0, 2.0, 3.0]);
        assert_eq!(r.snapshot(), vec![1.0, 2.0, 3.0]);
        assert_eq!(r.len(), 3);
    }

    #[test]
    fn wraps_and_keeps_newest() {
        let mut r = Ring::new(4);
        r.push(&[1.0, 2.0, 3.0]);
        r.push(&[4.0, 5.0, 6.0]);
        assert_eq!(r.snapshot(), vec![3.0, 4.0, 5.0, 6.0]);
    }

    #[test]
    fn oversized_push_keeps_tail() {
        let mut r = Ring::new(3);
        r.push(&[1.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!(r.snapshot(), vec![3.0, 4.0, 5.0]);
    }

    #[test]
    fn clear_empties() {
        let mut r = Ring::new(3);
        r.push(&[1.0, 2.0]);
        r.clear();
        assert!(r.is_empty());
        assert!(r.snapshot().is_empty());
        r.push(&[9.0]);
        assert_eq!(r.snapshot(), vec![9.0]);
    }

    #[test]
    fn many_small_pushes_stay_ordered() {
        let mut r = Ring::new(5);
        for i in 0..23 {
            r.push(&[i as f32]);
        }
        assert_eq!(r.snapshot(), vec![18.0, 19.0, 20.0, 21.0, 22.0]);
    }
}
