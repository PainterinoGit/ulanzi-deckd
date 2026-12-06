//! Effects on blocks of mono samples, and the chain that falls back to the plain voice.
use super::spectral::{Robot, Shifter};
use super::Mod;
use std::f32::consts::{PI, TAU};

pub trait Effect: Send {
    fn process(&mut self, block: &mut [f32]);
}

/// A mod, levelled like speech before and after it.
#[cfg(test)]
pub fn effect(m: Mod, rate: u32) -> Box<dyn Effect> {
    effect_of(m, rate).unwrap_or_else(|| levelled(Box::new(Unchanged), rate))
}

/// None for an own mod that is not in the library (any more).
pub fn effect_of(m: Mod, rate: u32) -> Option<Box<dyn Effect>> {
    match m {
        Mod::Custom(i) => super::library::get().mods.get(i as usize).map(|c| super::blocks::build(&c.blocks, rate)),
        built_in => Some(levelled(raw(built_in, rate), rate)),
    }
}

struct Unchanged;

impl Effect for Unchanged {
    fn process(&mut self, _: &mut [f32]) {}
}

/// `inner` between two level controls.
pub fn levelled(inner: Box<dyn Effect>, rate: u32) -> Box<dyn Effect> {
    Box::new(Levelled { before: Level::new(rate, 0.01), inner, after: Level::new(rate, 0.002) })
}

/// The mod alone, without levelling.
fn raw(m: Mod, rate: u32) -> Box<dyn Effect> {
    match m {
        Mod::Megaphone => Box::new(Megaphone::new(rate)),
        Mod::Underwater => Box::new(Underwater::new(rate)),
        Mod::Stadium => Box::new(Stadium { reverb: Reverb::new(rate, 2.8, 0.35), echo: Echo::new(rate, 0.33, 0.35) }),
        Mod::Echo => Box::new(Echo::new(rate, 0.28, 0.5)),
        Mod::Vocoder => Box::new(Vocoder::new(rate)),
        Mod::High => Box::new(Shifter::new(rate, 5.0, 1.18)),
        Mod::Chipmunk => Box::new(Shifter::new(rate, 8.0, 1.35)),
        Mod::Robot => Box::new(Robot::new()),
        Mod::Demon => Box::new(Demon::new(rate)),
        Mod::Alien => Box::new(Alien::new(rate)),
        // Own mods are built by `effect_of`.
        Mod::Custom(_) => Box::new(Unchanged),
    }
}

/// Two deep voices at once, driven, in a hall.
struct Demon {
    low: Shifter,
    lower: Shifter,
    level: (Level, Level),
    under: Vec<f32>,
    room: Reverb,
}

impl Demon {
    fn new(rate: u32) -> Self {
        Demon {
            low: Shifter::new(rate, -7.0, 0.82),
            lower: Shifter::new(rate, -12.0, 0.75),
            level: (Level::new(rate, 0.002), Level::new(rate, 0.002)),
            under: Vec::new(),
            room: Reverb::new(rate, 1.4, 0.25),
        }
    }
}

impl Effect for Demon {
    fn process(&mut self, block: &mut [f32]) {
        self.under.clear();
        self.under.extend_from_slice(block);
        self.low.process(block);
        self.level.0.process(block);
        self.lower.process(&mut self.under);
        self.level.1.process(&mut self.under);
        for (x, under) in block.iter_mut().zip(&self.under) {
            *x = self.room.run(drive(*x + 0.6 * under, 2.5));
        }
    }
}

/// A raised voice that wavers, with a ringing second tone and a short flutter behind it.
struct Alien {
    up: Shifter,
    waver: Wobble,
    ring: f32,
    step: f32,
    flutter: Echo,
}

impl Alien {
    fn new(rate: u32) -> Self {
        Alien {
            up: Shifter::new(rate, 4.0, 1.15),
            waver: Wobble::new(rate, 7.0, 0.0018),
            ring: 0.0,
            step: 140.0 / rate as f32,
            flutter: Echo::new(rate, 0.045, 0.45),
        }
    }
}

impl Effect for Alien {
    fn process(&mut self, block: &mut [f32]) {
        self.up.process(block);
        for x in block {
            let y = self.waver.run(*x);
            self.ring = (self.ring + self.step).fract();
            *x = self.flutter.run(0.65 * y + 0.55 * y * (TAU * self.ring).sin());
        }
    }
}

pub struct Noise(u32);
impl Noise {
    pub fn new() -> Self {
        Noise(0x2545_f491)
    }

    /// -1 .. 1
    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

#[derive(Clone, Copy)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}

impl Biquad {
    /// RBJ cookbook low or high pass.
    fn new(rate: u32, f: f32, q: f32, high: bool) -> Self {
        let w = TAU * f.min(rate as f32 * 0.45) / rate as f32;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q);
        let k = if high { 1.0 + cos } else { 1.0 - cos };
        let b1 = if high { -k } else { k };
        let a0 = 1.0 + alpha;
        Biquad { b: [k / 2.0 / a0, b1 / a0, k / 2.0 / a0], a: [-2.0 * cos / a0, (1.0 - alpha) / a0], z: [0.0; 2] }
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// Butterworth sections of an even order.
#[derive(Clone)]
pub struct Filter(Vec<Biquad>);
impl Filter {
    fn sections(rate: u32, f: f32, order: usize, high: bool) -> impl Iterator<Item = Biquad> {
        (0..order / 2).map(move |i| {
            let q = 1.0 / (2.0 * (PI * (2 * i + 1) as f32 / (2 * order) as f32).cos());
            Biquad::new(rate, f, q, high)
        })
    }

    pub fn low(rate: u32, f: f32, order: usize) -> Self {
        Filter(Self::sections(rate, f, order, false).collect())
    }

    pub fn high(rate: u32, f: f32, order: usize) -> Self {
        Filter(Self::sections(rate, f, order, true).collect())
    }

    pub fn band(rate: u32, lo: f32, hi: f32, order: usize) -> Self {
        Filter(Self::sections(rate, lo, order, true).chain(Self::sections(rate, hi, order, false)).collect())
    }

    pub fn run(&mut self, x: f32) -> f32 {
        self.0.iter_mut().fold(x, |x, s| s.run(x))
    }
}

/// Slow automatic gain towards speech level, then a soft limiter (never above 0.91).
pub struct Level {
    power: f32,
    k: f32,
    gate: f32,
}

const TARGET: f32 = 0.12;

impl Level {
    pub fn new(rate: u32, gate: f32) -> Self {
        Level { power: TARGET * TARGET, k: 1.0 / (0.5 * rate as f32), gate }
    }
}

impl Effect for Level {
    fn process(&mut self, block: &mut [f32]) {
        for x in block {
            if x.abs() > self.gate {
                self.power += self.k * (*x * *x - self.power);
            }
            let gain = (TARGET / self.power.sqrt().max(1e-6)).min(8.0);
            *x = (*x * gain * 1.1).tanh() / 1.1;
        }
    }
}

struct Levelled {
    before: Level,
    inner: Box<dyn Effect>,
    after: Level,
}

impl Effect for Levelled {
    fn process(&mut self, block: &mut [f32]) {
        self.before.process(block);
        self.inner.process(block);
        self.after.process(block);
    }
}

/// Soft clipping of a levelled voice (peaks around 0.5).
pub fn drive(x: f32, amount: f32) -> f32 {
    0.5 * (x / 0.5 * amount).tanh() / amount.tanh()
}

/// A delay line read at a swinging distance: 0 .. 2 * depth.
pub struct Wobble {
    line: Vec<f32>,
    at: usize,
    phase: f32,
    step: f32,
    depth: f32,
}

impl Wobble {
    pub fn new(rate: u32, hz: f32, depth_s: f32) -> Self {
        let depth = depth_s * rate as f32;
        Wobble { line: vec![0.0; (2.0 * depth) as usize + 4], at: 0, phase: 0.0, step: TAU * hz / rate as f32, depth }
    }

    pub fn run(&mut self, x: f32) -> f32 {
        let len = self.line.len();
        self.line[self.at] = x;
        let back = self.depth * (1.0 + self.phase.sin());
        self.phase = (self.phase + self.step) % TAU;
        let (whole, part) = (back as usize, back.fract());
        let a = self.line[(self.at + len - whole) % len];
        let b = self.line[(self.at + len - whole - 1) % len];
        self.at = (self.at + 1) % len;
        a + (b - a) * part
    }
}

/// Schroeder reverb: four damped combs, two all-passes.
pub struct Reverb {
    combs: Vec<(Vec<f32>, usize, f32, f32)>,
    passes: Vec<(Vec<f32>, usize)>,
    wet: f32,
}

impl Reverb {
    pub fn new(rate: u32, seconds: f32, wet: f32) -> Self {
        let len = |s: f32| (s * rate as f32) as usize;
        let combs = [0.0297, 0.0371, 0.0411, 0.0437].map(|d| (vec![0.0; len(d)], 0, 10f32.powf(-3.0 * d / seconds), 0.0));
        let passes = [0.005, 0.0017].map(|d| (vec![0.0; len(d)], 0));
        Reverb { combs: combs.into(), passes: passes.into(), wet }
    }

    pub fn run(&mut self, x: f32) -> f32 {
        let mut tail = 0.0;
        for (line, at, feedback, damp) in &mut self.combs {
            let y = line[*at];
            *damp += 0.55 * (y - *damp);
            line[*at] = x + *damp * *feedback;
            *at = (*at + 1) % line.len();
            tail += y;
        }
        tail *= 0.25;
        for (line, at) in &mut self.passes {
            let held = line[*at];
            let y = held - 0.7 * tail;
            line[*at] = tail + 0.7 * y;
            *at = (*at + 1) % line.len();
            tail = y;
        }
        x * (1.0 - self.wet) + tail * 1.6 * self.wet
    }
}

impl Effect for Reverb {
    fn process(&mut self, block: &mut [f32]) {
        for x in block {
            *x = self.run(*x);
        }
    }
}

/// Repeats after `seconds`, each darker and `feedback` times as loud.
pub struct Echo {
    line: Vec<f32>,
    at: usize,
    feedback: f32,
    dark: Filter,
}

impl Echo {
    pub fn new(rate: u32, seconds: f32, feedback: f32) -> Self {
        Echo { line: vec![0.0; (seconds * rate as f32).round() as usize], at: 0, feedback, dark: Filter::low(rate, 3500.0, 2) }
    }

    pub fn run(&mut self, x: f32) -> f32 {
        let y = x + self.line[self.at];
        self.line[self.at] = self.feedback * self.dark.run(y);
        self.at = (self.at + 1) % self.line.len();
        y
    }
}

impl Effect for Echo {
    fn process(&mut self, block: &mut [f32]) {
        for x in block {
            *x = self.run(*x);
        }
    }
}

struct Stadium {
    reverb: Reverb,
    echo: Echo,
}

impl Effect for Stadium {
    fn process(&mut self, block: &mut [f32]) {
        for x in block {
            *x = self.echo.run(self.reverb.run(*x));
        }
    }
}

struct Megaphone {
    horn: Filter,
    mouth: Filter,
}

impl Megaphone {
    fn new(rate: u32) -> Self {
        Megaphone { horn: Filter::band(rate, 500.0, 3500.0, 4), mouth: Filter::band(rate, 600.0, 4000.0, 2) }
    }
}

impl Effect for Megaphone {
    fn process(&mut self, block: &mut [f32]) {
        for x in block {
            *x = self.mouth.run(drive(self.horn.run(*x), 9.0));
        }
    }
}

struct Underwater {
    slow: Wobble,
    quick: Wobble,
    deep: Filter,
    near: Filter,
    room: Reverb,
}

impl Underwater {
    fn new(rate: u32) -> Self {
        Underwater {
            slow: Wobble::new(rate, 2.2, 0.004),
            quick: Wobble::new(rate, 5.5, 0.002),
            deep: Filter::low(rate, 650.0, 6),
            near: Filter::low(rate, 900.0, 4),
            room: Reverb::new(rate, 0.8, 0.35),
        }
    }
}

impl Effect for Underwater {
    fn process(&mut self, block: &mut [f32]) {
        for x in block {
            let y = self.deep.run(self.slow.run(*x)) + 0.4 * self.near.run(self.quick.run(*x));
            *x = self.room.run(y);
        }
    }
}

/// The voice shapes a chord of saws, band by band.
pub(super) struct Vocoder {
    bands: Vec<(Filter, Filter, f32)>,
    saws: [(f32, f32); 3],
    noise: Noise,
    follow: f32,
}

impl Vocoder {
    pub(super) fn new(rate: u32) -> Self {
        const BANDS: i32 = 28;
        let edge = |i: i32| 100.0 * 80f32.powf(i as f32 / BANDS as f32);
        let bands = (0..BANDS).map(|i| {
            let band = Filter::band(rate, edge(i), edge(i + 1), 2);
            (band.clone(), band, 0.0)
        }).collect();
        let saws = [98.0, 147.0, 196.0].map(|f| (0.0, f / rate as f32));
        Vocoder { bands, saws, noise: Noise::new(), follow: 1.0 - (-TAU * 40.0 / rate as f32).exp() }
    }
}

impl Effect for Vocoder {
    fn process(&mut self, block: &mut [f32]) {
        for x in block {
            let mut carrier = 0.3 * self.noise.next();
            for (phase, step) in &mut self.saws {
                *phase = (*phase + *step).fract();
                carrier += 2.0 * *phase - 1.0;
            }
            let mut out = 0.0;
            for (hear, say, loud) in &mut self.bands {
                *loud += self.follow * (hear.run(*x).abs() - *loud);
                out += say.run(carrier) * *loud;
            }
            *x = out * 6.0;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fault {
    NotFinite,
    TooSlow,
    Panicked,
}

/// Blocks in a row slower than their own length before the mod is given up.
const SLOW_LIMIT: u32 = 20;

/// The active mod, if any. A fault leaves the plain voice and no mod.
pub struct Chain {
    rate: u32,
    effect: Option<Box<dyn Effect>>,
    plain: Vec<f32>,
    slow: u32,
}

impl Chain {
    pub fn new(rate: u32) -> Self {
        Chain { rate, effect: None, plain: Vec::new(), slow: 0 }
    }

    pub fn set(&mut self, m: Option<Mod>) {
        self.effect = m.and_then(|m| effect_of(m, self.rate));
        self.slow = 0;
    }

    #[cfg(test)]
    pub fn active(&self) -> bool {
        self.effect.is_some()
    }

    #[cfg(test)]
    pub fn set_effect(&mut self, e: Box<dyn Effect>) {
        self.effect = Some(e);
        self.slow = 0;
    }

    pub fn process(&mut self, block: &mut [f32]) -> Option<Fault> {
        let effect = self.effect.as_mut()?;
        self.plain.clear();
        self.plain.extend_from_slice(block);
        let start = std::time::Instant::now();
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| effect.process(block)));
        let long = start.elapsed().as_secs_f32() > block.len() as f32 / self.rate as f32;
        self.slow = if long { self.slow + 1 } else { 0 };
        let fault = match ran {
            Err(_) => Fault::Panicked,
            Ok(()) if !block.iter().all(|x| x.is_finite()) => Fault::NotFinite,
            Ok(()) if self.slow >= SLOW_LIMIT => Fault::TooSlow,
            Ok(()) => return None,
        };
        block.copy_from_slice(&self.plain);
        self.effect = None;
        Some(fault)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const RATE: u32 = 48_000;

    pub fn sine(f: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| amp * (std::f32::consts::TAU * f * i as f32 / RATE as f32).sin()).collect()
    }

    /// Something like a voice: a 150 Hz saw with a bit of noise.
    pub fn voice(n: usize) -> Vec<f32> {
        let mut noise = Noise::new();
        (0..n).map(|i| {
            let phase = (150.0 * i as f32 / RATE as f32).fract();
            0.25 * (2.0 * phase - 1.0) + 0.02 * noise.next()
        }).collect()
    }

    pub fn rms(a: &[f32]) -> f32 {
        (a.iter().map(|x| x * x).sum::<f32>() / a.len() as f32).sqrt()
    }

    pub fn run(e: &mut dyn Effect, input: &[f32], block: usize) -> Vec<f32> {
        let mut out = input.to_vec();
        for b in out.chunks_mut(block) {
            e.process(b);
        }
        out
    }

    #[test]
    fn every_mod_stays_finite_and_audible_below_full_scale() {
        let input = voice(3 * RATE as usize);
        for m in Mod::ALL {
            for block in [480, 37] {
                let out = run(effect(m, RATE).as_mut(), &input, block);
                assert!(out.iter().all(|x| x.is_finite() && x.abs() <= 1.0), "{m:?} {block}");
                let loud = rms(&out[RATE as usize..]);
                assert!((0.04..0.4).contains(&loud), "{m:?} {block}: rms {loud}");
            }
        }
    }

    #[test]
    #[ignore = "writes every mod of a recording: VOICE_WAV and VOICE_OUT"]
    fn render_the_recording() {
        use rodio::Source;
        let file = std::fs::File::open(std::env::var("VOICE_WAV").expect("VOICE_WAV")).unwrap();
        let source = rodio::Decoder::new(std::io::BufReader::new(file)).unwrap();
        let (rate, channels) = (source.sample_rate().get(), source.channels().get() as usize);
        let all: Vec<f32> = source.collect();
        let mono: Vec<f32> = all.chunks(channels).map(|f| f.iter().sum::<f32>() / f.len() as f32).collect();
        let out = std::path::PathBuf::from(std::env::var("VOICE_OUT").expect("VOICE_OUT"));
        std::fs::create_dir_all(&out).unwrap();
        for m in Mod::ALL {
            let mut input = mono.clone();
            input.resize(mono.len() + 2 * rate as usize, 0.0); // room for echoes
            let wav: Vec<u8> = run(effect(m, rate).as_mut(), &input, 480).iter()
                .flat_map(|x| ((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
            let mut f = b"RIFF".to_vec();
            f.extend((36 + wav.len() as u32).to_le_bytes());
            f.extend(b"WAVEfmt ");
            f.extend([16, 0, 0, 0, 1, 0, 1, 0]);
            f.extend(rate.to_le_bytes());
            f.extend((rate * 2).to_le_bytes());
            f.extend([2, 0, 16, 0]);
            f.extend(b"data");
            f.extend((wav.len() as u32).to_le_bytes());
            f.extend(wav);
            std::fs::write(out.join(format!("{}.wav", m.name())), f).unwrap();
        }
    }

    #[test]
    fn silence_stays_silent() {
        for m in Mod::ALL {
            let out = run(effect(m, RATE).as_mut(), &vec![0.0; 2 * RATE as usize], 480);
            assert!(rms(&out) < 0.001, "{m:?}");
        }
    }

    #[test]
    fn echo_repeats_after_280_ms() {
        let mut input = vec![0.0; RATE as usize / 2];
        input[0] = 0.8;
        let out = run(raw(Mod::Echo, RATE).as_mut(), &input, 480);
        let at = (480..out.len()).max_by(|&a, &b| out[a].abs().total_cmp(&out[b].abs())).unwrap();
        let ms = at as f32 * 1000.0 / RATE as f32;
        assert!((278.0..282.0).contains(&ms), "{ms}");
    }

    #[test]
    fn megaphone_cuts_lows_and_highs() {
        let through = |f| rms(&run(raw(Mod::Megaphone, RATE).as_mut(), &sine(f, 0.1, RATE as usize), 480)[RATE as usize / 2..]);
        let mid = through(1500.0);
        for f in [100.0, 9000.0] {
            let db = 20.0 * (through(f) / mid).log10();
            assert!(db < -12.0, "{f} Hz: {db} dB");
        }
    }

    #[test]
    fn chain_without_mod_changes_nothing() {
        let input = voice(960);
        let mut out = input.clone();
        assert_eq!(Chain::new(RATE).process(&mut out), None);
        assert_eq!(out, input);
    }

    struct Bad(bool);
    impl Effect for Bad {
        fn process(&mut self, block: &mut [f32]) {
            block.fill(f32::NAN);
            if self.0 {
                panic!("effect broke");
            }
        }
    }

    #[test]
    fn faulty_effect_falls_back_to_the_voice() {
        for (panics, fault) in [(false, Fault::NotFinite), (true, Fault::Panicked)] {
            let mut chain = Chain::new(RATE);
            chain.set_effect(Box::new(Bad(panics)));
            let input = voice(480);
            let mut out = input.clone();
            assert_eq!(chain.process(&mut out), Some(fault));
            assert_eq!(out, input);
            assert_eq!(chain.process(&mut out), None);
            assert_eq!(out, input);
        }
    }

    struct Slow;
    impl Effect for Slow {
        fn process(&mut self, block: &mut [f32]) {
            std::thread::sleep(std::time::Duration::from_millis(3));
            block.fill(0.0);
        }
    }

    #[test]
    fn too_slow_blocks_end_the_mod() {
        let mut chain = Chain::new(RATE);
        chain.set_effect(Box::new(Slow));
        let input = voice(48); // 1 ms
        for i in 0..19 {
            assert_eq!(chain.process(&mut input.clone()), None, "block {i}");
        }
        let mut out = input.clone();
        assert_eq!(chain.process(&mut out), Some(Fault::TooSlow));
        assert_eq!(out, input);
    }

    #[test]
    fn setting_no_mod_drops_the_effect() {
        let mut chain = Chain::new(RATE);
        chain.set(Some(Mod::Echo));
        assert!(chain.active());
        chain.set(None);
        assert!(!chain.active());
    }
}
