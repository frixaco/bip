const DELAY: usize = 256;
const CEILING: f32 = 0.944;

pub fn gain(percent: u16) -> f32 {
    (f32::from(percent.min(200)) / 100.0).powi(2)
}

/// Stereo-linked peak limiter. Hold both the current and preceding block's
/// peaks: together they cover every sample still in the delay line, even on
/// the wrap frame. No allocation, locks or scans on the audio thread.
pub struct Limiter {
    frames: [[f32; 2]; DELAY],
    pos: usize,
    previous: f32,
    peak: f32,
    level: f32,
    release: f32,
}

impl Limiter {
    pub fn new(rate: f64) -> Self {
        Self {
            frames: [[0.0; 2]; DELAY],
            pos: 0,
            previous: 0.0,
            peak: 0.0,
            level: 1.0,
            release: (1.0 - (-1.0 / (rate * 0.160)).exp()) as f32,
        }
    }

    pub fn frame(&mut self, input: [f32; 2], gain: f32) -> [f32; 2] {
        let next = input.map(|s| s * gain);
        self.peak = self.peak.max(next[0].abs()).max(next[1].abs());
        let peak = self.previous.max(self.peak);
        let target = if peak > CEILING {
            (CEILING - f32::EPSILON) / peak
        } else {
            1.0
        };
        self.level = target.min(self.level + self.release * (1.0 - self.level));
        let delayed = std::mem::replace(&mut self.frames[self.pos], next);
        self.pos += 1;
        if self.pos == DELAY {
            self.pos = 0;
            self.previous = std::mem::take(&mut self.peak);
        }
        // Explicit mute zeroes output immediately rather than leaking the 256-sample
        // lookahead buffer (asserted by both dsp and tap mute tests).
        if gain == 0.0 {
            [0.0; 2]
        } else {
            delayed.map(|s| s * self.level)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_tone_has_expected_level_and_delay() {
        for (percent, db) in [(0, f32::NEG_INFINITY), (50, -12.0), (100, 0.0), (200, 12.0)] {
            let mut limiter = Limiter::new(48_000.0);
            let mut input_energy = 0.0;
            let mut output_energy = 0.0;
            for i in 0..(4800 + DELAY) {
                let s = if i < 4800 {
                    (i as f32 * 0.13).cos() * 0.02
                } else {
                    0.0
                };
                let out = limiter.frame([s, -s], gain(percent));
                if i < DELAY {
                    assert_eq!(out, [0.0; 2]);
                }
                assert_eq!(out[0], -out[1]);
                input_energy += s * s;
                output_energy += out[0] * out[0];
            }
            let measured = 10.0 * (output_energy / input_energy).log10();
            if percent == 0 {
                assert_eq!(measured, db);
            } else {
                assert!((measured - db).abs() < 0.05);
            }
        }
    }

    #[test]
    fn loud_transients_are_limited_on_both_sides_of_wrap_then_recover() {
        let mut limiter = Limiter::new(44_100.0);
        let mut out = [0.0; 2];
        for i in 0..88_200 {
            let s = if i < 4096 {
                (i as f32 * 0.12).sin()
            } else {
                0.01
            };
            out = limiter.frame([s, s / 2.0], gain(200));
            assert!(out[0].abs() <= CEILING);
            assert_eq!(out[1], out[0] / 2.0);
        }
        assert!((out[0] - 0.04).abs() < 0.0001);
        assert_eq!(limiter.frame([1.0; 2], gain(0)), [0.0; 2]);
    }
}
