//! Streaming resampler to 16 kHz mono: a windowed-sinc low-pass evaluated at each output instant.

const OUT: u64 = 16_000;
const ZEROS: f64 = 16.0; // zero crossings of the sinc on each side

pub struct Resampler {
    rate: u64,
    /// Filter taps for each of the `OUT / gcd` output phases, `width` each.
    phases: Vec<Vec<f32>>,
    step: u64,
    width: usize,
    buf: Vec<f32>,
    /// Next output sample, counted from the first sample of `buf`, in 1 / phases.len() input samples.
    phase: u64,
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl Resampler {
    pub fn new(rate: u32) -> Resampler {
        let rate = u64::from(rate.max(1));
        let g = gcd(rate, OUT);
        let (up, step) = (OUT / g, rate / g);
        // Cut off just under the lower of the two Nyquist frequencies.
        let cutoff = (OUT as f64 / rate as f64).min(1.0) * 0.95;
        let half = (ZEROS / cutoff).ceil() as usize;
        let width = 2 * half;
        let phases = (0..up)
            .map(|p| {
                let frac = p as f64 / up as f64;
                let taps: Vec<f64> = (0..width)
                    .map(|i| {
                        let t = i as f64 - (half as f64 - 1.0) - frac;
                        if t.abs() >= half as f64 {
                            return 0.0;
                        }
                        let x = t * cutoff * std::f64::consts::PI;
                        let sinc = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
                        sinc * (t / half as f64 * std::f64::consts::FRAC_PI_2).cos().powi(2)
                    })
                    .collect();
                let sum: f64 = taps.iter().sum();
                taps.iter().map(|t| (t / sum) as f32).collect()
            })
            .collect();
        Resampler { rate, phases, step, width, buf: vec![0.0; half - 1], phase: 0 }
    }

    pub fn push(&mut self, x: &[f32]) -> Vec<f32> {
        if self.rate == OUT {
            return x.to_vec();
        }
        self.buf.extend_from_slice(x);
        let up = self.phases.len() as u64;
        let mut out = Vec::with_capacity(x.len() * OUT as usize / self.rate as usize + 1);
        loop {
            let at = (self.phase / up) as usize;
            let Some(window) = self.buf.get(at..at + self.width) else { break };
            let taps = &self.phases[(self.phase % up) as usize];
            out.push(window.iter().zip(taps).map(|(a, b)| a * b).sum());
            self.phase += self.step;
        }
        let used = ((self.phase / up) as usize).min(self.buf.len());
        self.buf.drain(..used);
        self.phase -= used as u64 * up;
        out
    }

    /// The last samples, still inside the filter.
    pub fn finish(&mut self) -> Vec<f32> {
        if self.rate == OUT { Vec::new() } else { self.push(&vec![0.0; self.width / 2]) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(rate: u32, freq: f64) -> Vec<f32> {
        let tau = std::f64::consts::TAU;
        let x: Vec<f32> = (0..rate * 2).map(|i| (f64::from(i) * freq * tau / f64::from(rate)).sin() as f32).collect();
        let mut r = Resampler::new(rate);
        let mut out: Vec<f32> = x.chunks(777).flat_map(|c| r.push(c)).collect();
        out.extend(r.finish());
        out
    }

    #[test]
    fn keeps_speech_and_length() {
        for rate in [8_000, 11_025, 16_000, 22_050, 44_100, 48_000, 96_000] {
            let out = run(rate, 440.0);
            assert!(out.len().abs_diff(32_000) <= 2, "{rate}: {}", out.len());
            for (i, y) in out.iter().enumerate().skip(400).take(31_000) {
                let want = (i as f64 * 440.0 * std::f64::consts::TAU / 16_000.0).sin() as f32;
                assert!((y - want).abs() < 0.02, "{rate} at {i}: {y} {want}");
            }
        }
    }

    #[test]
    fn removes_what_would_alias() {
        let peak = run(48_000, 11_000.0)[400..31_000].iter().fold(0f32, |a, b| a.max(b.abs()));
        assert!(peak < 0.01, "{peak}");
    }
}
