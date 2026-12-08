//! The mods that work on short spectra: pitch and formant shifting, the robot.
use super::dsp::Effect;
use std::f32::consts::{PI, TAU};

const N: usize = 1024;
const HOP: usize = 256;
const HALF: usize = N / 2;
/// Cepstrum coefficients that describe the shape of the throat, not the pitch.
const LIFTER: usize = 20;

/// Radix-2 FFT in place; the length is a power of two.
pub fn fft(re: &mut [f32], im: &mut [f32], inverse: bool) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = if inverse { TAU } else { -TAU } / len as f32;
        for k in 0..len / 2 {
            let (sin, cos) = (angle * k as f32).sin_cos();
            for a in (k..n).step_by(len) {
                let b = a + len / 2;
                let (r, i) = (re[b] * cos - im[b] * sin, re[b] * sin + im[b] * cos);
                (re[b], im[b]) = (re[a] - r, im[a] - i);
                re[a] += r;
                im[a] += i;
            }
        }
        len *= 2;
    }
    if inverse {
        let scale = 1.0 / n as f32;
        re.iter_mut().chain(im.iter_mut()).for_each(|x| *x *= scale);
    }
}

/// Overlapping windows: a sample comes out one window (N) later.
struct Stft {
    window: Vec<f32>,
    input: Vec<f32>,
    sum: Vec<f32>,
    ready: Vec<f32>,
    fill: usize,
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Stft {
    fn new() -> Self {
        Stft {
            window: (0..N).map(|i| 0.5 - 0.5 * (TAU * i as f32 / N as f32).cos()).collect(),
            input: vec![0.0; N],
            sum: vec![0.0; N],
            ready: vec![0.0; HOP],
            fill: 0,
            re: vec![0.0; N],
            im: vec![0.0; N],
        }
    }

    /// `change` gets the spectrum (bins 0 ..= N/2 matter; the rest is mirrored afterwards).
    fn process(&mut self, block: &mut [f32], change: &mut dyn FnMut(&mut [f32], &mut [f32])) {
        for x in block {
            self.input[N - HOP + self.fill] = *x;
            *x = self.ready[self.fill];
            self.fill += 1;
            if self.fill < HOP {
                continue;
            }
            self.fill = 0;
            for i in 0..N {
                self.re[i] = self.input[i] * self.window[i];
                self.im[i] = 0.0;
            }
            fft(&mut self.re, &mut self.im, false);
            change(&mut self.re, &mut self.im);
            for k in 1..HALF {
                self.re[N - k] = self.re[k];
                self.im[N - k] = -self.im[k];
            }
            (self.im[0], self.im[HALF]) = (0.0, 0.0);
            fft(&mut self.re, &mut self.im, true);
            for i in 0..N {
                // Hann squared at four overlaps adds up to 1.5.
                self.sum[i] += self.re[i] * self.window[i] / 1.5;
            }
            self.ready.copy_from_slice(&self.sum[..HOP]);
            self.sum.copy_within(HOP.., 0);
            self.sum[N - HOP..].fill(0.0);
            self.input.copy_within(HOP.., 0);
        }
    }
}

/// Moves the pitch by semitones; the formants (size of the speaker) are scaled on their own.
pub struct Shifter {
    stft: Stft,
    bins: Bins,
}

struct Bins {
    ratio: f32,
    formant: f32,
    last: Vec<f32>,
    turned: Vec<f32>,
    mag: Vec<f32>,
    pitch: Vec<f32>,
    moved: Vec<f32>,
    loudest: Vec<f32>,
    shape: Vec<f32>,
    ceps: (Vec<f32>, Vec<f32>),
}

impl Shifter {
    pub fn new(_rate: u32, semitones: f32, formant: f32) -> Self {
        let zero = || vec![0.0; HALF + 1];
        let bins = Bins {
            ratio: 2f32.powf(semitones / 12.0),
            formant,
            last: zero(),
            turned: zero(),
            mag: zero(),
            pitch: zero(),
            moved: zero(),
            loudest: zero(),
            shape: zero(),
            ceps: (vec![0.0; N], vec![0.0; N]),
        };
        Shifter { stft: Stft::new(), bins }
    }
}

impl Bins {
    /// The smooth outline of the spectrum, from the low part of its cepstrum.
    fn outline(&mut self) {
        let (re, im) = (&mut self.ceps.0, &mut self.ceps.1);
        for k in 0..N {
            re[k] = (self.mag[k.min(N - k)] + 1e-7).ln();
            im[k] = 0.0;
        }
        fft(re, im, true);
        re[LIFTER..=N - LIFTER].fill(0.0);
        im.fill(0.0);
        fft(re, im, false);
        for (shape, x) in self.shape.iter_mut().zip(&re[..=HALF]) {
            *shape = x.exp();
        }
    }

    fn shift(&mut self, re: &mut [f32], im: &mut [f32]) {
        let expected = TAU * HOP as f32 / N as f32;
        for k in 0..=HALF {
            self.mag[k] = re[k].hypot(im[k]);
            let phase = im[k].atan2(re[k]);
            let mut off = phase - self.last[k] - k as f32 * expected;
            off -= TAU * (off / TAU).round();
            self.last[k] = phase;
            // The true frequency, in bins.
            self.pitch[k] = k as f32 + off / expected;
        }
        self.outline();
        self.moved.fill(0.0);
        self.loudest.fill(0.0);
        let mut to_pitch = [0.0f32; HALF + 1];
        for k in 0..=HALF {
            let j = (k as f32 * self.ratio).round() as usize;
            if j > HALF {
                break;
            }
            let bare = self.mag[k] / self.shape[k];
            self.moved[j] += bare;
            if bare >= self.loudest[j] {
                self.loudest[j] = bare;
                to_pitch[j] = self.pitch[k] * self.ratio;
            }
        }
        for j in 0..=HALF {
            let from = (j as f32 / self.formant).min(HALF as f32);
            let (low, part) = (from as usize, from.fract());
            let shape = self.shape[low] + (self.shape[(low + 1).min(HALF)] - self.shape[low]) * part;
            let mag = self.moved[j] * shape;
            self.turned[j] = (self.turned[j] + to_pitch[j] * expected) % TAU;
            re[j] = mag * self.turned[j].cos();
            im[j] = mag * self.turned[j].sin();
        }
    }
}

impl Effect for Shifter {
    fn process(&mut self, block: &mut [f32]) {
        let bins = &mut self.bins;
        self.stft.process(block, &mut |re, im| bins.shift(re, im));
    }
}

/// Every window starts its waves at the same point: the pitch is the window rate.
pub struct Robot(Stft);

impl Robot {
    pub fn new() -> Self {
        Robot(Stft::new())
    }
}

impl Effect for Robot {
    fn process(&mut self, block: &mut [f32]) {
        self.0.process(block, &mut |re, im| {
            for k in 0..=HALF {
                // Zero phase, moved to the middle of the window (where it is not faded out).
                re[k] = re[k].hypot(im[k]) * (PI * k as f32).cos();
                im[k] = 0.0;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::dsp::tests::{run, sine, RATE};
    use std::f32::consts::TAU;

    #[test]
    fn fft_matches_the_dft_and_inverts() {
        let input: Vec<f32> = (0..16).map(|i| (i as f32 * 0.7).sin() + 0.2 * i as f32).collect();
        let (mut re, mut im) = (input.clone(), vec![0.0; 16]);
        fft(&mut re, &mut im, false);
        for k in 0..16 {
            let (mut r, mut i) = (0.0, 0.0);
            for (n, x) in input.iter().enumerate() {
                let (sin, cos) = (-TAU * (k * n) as f32 / 16.0).sin_cos();
                r += x * cos;
                i += x * sin;
            }
            assert!((re[k] - r).abs() < 1e-3 && (im[k] - i).abs() < 1e-3, "{k}: {} {r}, {} {i}", re[k], im[k]);
        }
        fft(&mut re, &mut im, true);
        assert!(re.iter().zip(&input).all(|(a, b)| (a - b).abs() < 1e-4));
    }

    /// Strongest frequency of the last 32768 samples.
    fn pitch(a: &[f32]) -> f32 {
        const N: usize = 32768;
        let tail = &a[a.len() - N..];
        let mut re: Vec<f32> = tail.iter().enumerate().map(|(i, x)| x * (0.5 - 0.5 * (TAU * i as f32 / N as f32).cos())).collect();
        let mut im = vec![0.0; N];
        fft(&mut re, &mut im, false);
        let power = |k: usize| re[k] * re[k] + im[k] * im[k];
        let k = (1..N / 2).max_by(|&a, &b| power(a).total_cmp(&power(b))).unwrap();
        k as f32 * RATE as f32 / N as f32
    }

    #[test]
    fn shifter_moves_a_tone() {
        for (semitones, want) in [(12.0, 440.0), (-7.0, 146.8), (0.0, 220.0)] {
            let out = run(&mut Shifter::new(RATE, semitones, 1.0), &sine(220.0, 0.3, RATE as usize), 480);
            let got = pitch(&out);
            assert!((got / want - 1.0).abs() < 0.03, "{semitones}: {got}");
        }
    }

    #[test]
    fn delay_of_the_shifter_is_one_window() {
        let mut input = vec![0.0; 8192];
        input[3000] = 0.9;
        let out = run(&mut Shifter::new(RATE, 0.0, 1.0), &input, 480);
        let at = (0..out.len()).max_by(|&a, &b| out[a].abs().total_cmp(&out[b].abs())).unwrap();
        assert!((3000 + 768..=3000 + 1280).contains(&at), "{}", at as isize - 3000);
    }

    #[test]
    fn robot_has_a_fixed_pitch() {
        let saw = |f: f32| (0..RATE as usize).map(|i| 0.3 * (2.0 * (f * i as f32 / RATE as f32).fract() - 1.0)).collect::<Vec<_>>();
        let (a, b) = (pitch(&run(&mut Robot::new(), &saw(180.0), 480)), pitch(&run(&mut Robot::new(), &saw(230.0), 480)));
        let step = RATE as f32 / 256.0;
        for p in [a, b] {
            assert!((p / step - (p / step).round()).abs() * step < 3.0, "{p} is no multiple of {step}");
        }
        assert!((a - b).abs() < 3.0, "{a} {b}");
    }
}
