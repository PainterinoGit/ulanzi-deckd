//! The running voice changer: microphone, effect, virtual cable. The cpal callbacks do the audio on their own
//! threads; one more thread opens the devices and reopens them when they go away.
use super::devices::{find_cable, give_back_default, take_default, Devices, WinDevices};
use super::dsp::{Chain, Fault};
use super::guard::Guard;
use super::{Cmd, Mod, State};
use crate::config::VoiceCfg;
use anyhow::Context;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Samples between exactly one writer and one reader.
pub struct Ring {
    data: Box<[AtomicU32]>,
    read: AtomicUsize,
    written: AtomicUsize,
}

impl Ring {
    pub fn new(capacity: usize) -> Self {
        Ring { data: (0..capacity).map(|_| AtomicU32::new(0)).collect(), read: AtomicUsize::new(0), written: AtomicUsize::new(0) }
    }

    pub fn len(&self) -> usize {
        self.written.load(Ordering::Acquire).wrapping_sub(self.read.load(Ordering::Acquire))
    }

    /// What does not fit is dropped.
    pub fn push(&self, samples: &[f32]) {
        let at = self.written.load(Ordering::Relaxed);
        let n = samples.len().min(self.data.len() - self.len());
        for (i, x) in samples[..n].iter().enumerate() {
            self.data[at.wrapping_add(i) % self.data.len()].store(x.to_bits(), Ordering::Relaxed);
        }
        self.written.store(at.wrapping_add(n), Ordering::Release);
    }

    pub fn pop(&self) -> Option<f32> {
        if self.len() == 0 {
            return None;
        }
        let at = self.read.load(Ordering::Relaxed);
        let x = f32::from_bits(self.data[at % self.data.len()].load(Ordering::Relaxed));
        self.read.store(at.wrapping_add(1), Ordering::Release);
        Some(x)
    }
}

/// Reads a ring at another sample rate, nudging the speed so that about 15 ms stay waiting: two devices never
/// have exactly the same clock.
pub struct Matcher {
    step: f64,
    target: usize,
    at: f64,
    held: (f32, f32),
    primed: bool,
}

impl Matcher {
    pub fn new(in_rate: u32, out_rate: u32) -> Self {
        Matcher { step: in_rate as f64 / out_rate as f64, target: in_rate as usize * 15 / 1000, at: 0.0, held: (0.0, 0.0), primed: false }
    }

    pub fn pull(&mut self, ring: &Ring, out: &mut [f32]) {
        // After a stall the old sound is skipped, or it would stay as delay.
        while ring.len() > self.target * 6 {
            ring.pop();
        }
        self.primed |= ring.len() >= self.target;
        let off = (ring.len() as f64 - self.target as f64) / self.target as f64;
        let step = self.step * (1.0 + (off * 0.01).clamp(-0.005, 0.005));
        for x in out {
            if !self.primed {
                *x = 0.0;
                continue;
            }
            self.at += step;
            while self.at >= 1.0 {
                self.at -= 1.0;
                match ring.pop() {
                    Some(next) => self.held = (self.held.1, next),
                    None => {
                        self.primed = false;
                        self.held = (0.0, 0.0);
                        self.at = 0.0;
                    }
                }
            }
            *x = self.held.0 + (self.held.1 - self.held.0) * self.at as f32;
        }
    }
}

pub fn downmix(frames: &[f32], channels: usize, mono: &mut Vec<f32>) {
    mono.clear();
    mono.extend(frames.chunks_exact(channels).map(|f| f.iter().sum::<f32>() / channels as f32));
}

pub fn fan_out(mono: &[f32], channels: usize, frames: &mut [f32]) {
    for (frame, x) in frames.chunks_exact_mut(channels).zip(mono) {
        frame.fill(*x);
    }
}

/// One block of the microphone on its way to the cable.
pub fn speak(chain: &mut Chain, muted: bool, block: &mut [f32]) -> Option<Fault> {
    if muted {
        block.fill(0.0);
    }
    chain.process(block)
}

/// What keys, editor, supervisor and audio callbacks share.
#[derive(Default)]
pub struct Shared {
    state: Mutex<State>,
    /// 0: normal voice, 1 + index in `Mod::ALL`, or 11 + the place of an own mod.
    wanted: AtomicU8,
    muted: AtomicBool,
    monitor: AtomicBool,
    fault: Mutex<Option<Fault>>,
    cable: Mutex<Option<String>>,
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    pub fn state(&self) -> State {
        *locked(&self.state)
    }

    pub fn send(&self, c: Cmd) {
        let mut s = locked(&self.state);
        s.apply(c);
        self.publish(&s);
    }

    fn publish(&self, s: &State) {
        let wanted = match s.active {
            None => 0,
            Some(Mod::Custom(i)) => 11 + i.min(200),
            Some(m) => Mod::ALL.iter().position(|a| *a == m).map_or(0, |i| i as u8 + 1),
        };
        self.wanted.store(wanted, Ordering::SeqCst);
        self.muted.store(s.muted, Ordering::SeqCst);
        self.monitor.store(s.monitor, Ordering::SeqCst);
    }

    pub fn wanted(&self) -> Option<Mod> {
        match self.wanted.load(Ordering::SeqCst) {
            0 => None,
            n @ 1..=10 => Mod::ALL.get(n as usize - 1).copied(),
            n => Some(Mod::Custom(n - 11)),
        }
    }

    /// From the audio callback: the effect was given up.
    pub fn fail(&self, f: Fault) {
        self.wanted.store(0, Ordering::SeqCst);
        *locked(&self.fault) = Some(f);
    }

    /// Where sounds go besides the speakers.
    pub fn chat_device(&self) -> Option<String> {
        let s = self.state();
        (s.chat && s.available).then(|| locked(&self.cable).clone()).flatten()
    }
}

/// Opens the audio path; faked in tests.
pub trait Audio: Send {
    /// Starts the streams; returns them and the cable's playback device.
    fn open(&mut self, shared: &Arc<Shared>) -> anyhow::Result<(Box<dyn Running>, String)>;
}

pub trait Running {
    /// False once a stream failed or stopped delivering.
    fn healthy(&mut self) -> bool;
    /// Starts or stops "Mich hören".
    fn monitor(&mut self, on: bool);
}

const TICK: Duration = Duration::from_millis(250);
const RETRY: Duration = Duration::from_secs(2);
/// A reopened path counts as working after this many healthy looks, longer than a silent stream takes to be noticed.
const PROVEN: u32 = 20;

struct Supervisor {
    cfg: VoiceCfg,
    devices: Box<dyn Devices>,
    audio: Box<dyn Audio>,
    shared: Arc<Shared>,
    running: Option<Box<dyn Running>>,
    /// The cable was made the default once; later reopenings leave a device the user picked.
    taken: bool,
    told: bool,
    /// Healthy looks since the last opening.
    good: u32,
}

impl Supervisor {
    fn new(cfg: VoiceCfg, devices: Box<dyn Devices>, audio: Box<dyn Audio>, shared: Arc<Shared>) -> Self {
        locked(&shared.state).enabled = true;
        Supervisor { cfg, devices, audio, shared, running: None, taken: false, told: false, good: 0 }
    }

    /// One look at the audio path; true when it is time to wait longer before the next.
    fn tick(&mut self) -> bool {
        if let Some(f) = locked(&self.shared.fault).take() {
            let mut s = locked(&self.shared.state);
            s.active = None;
            self.shared.publish(&s);
            tracing::warn!("voice changer: effect given up ({f:?}), back to the normal voice");
        }
        if let Some(running) = &mut self.running {
            if running.healthy() {
                running.monitor(self.shared.monitor.load(Ordering::SeqCst));
                self.good = self.good.saturating_add(1);
                if self.good == PROVEN && std::mem::take(&mut self.told) {
                    tracing::info!("voice changer: running again");
                }
                return false;
            }
            self.running = None;
            self.lost("audio device lost");
            return true;
        }
        match self.audio.open(&self.shared) {
            Ok((running, cable)) => {
                self.running = Some(running);
                *locked(&self.shared.cable) = Some(cable);
                locked(&self.shared.state).available = true;
                if !std::mem::replace(&mut self.taken, true) {
                    take_default(self.devices.as_ref(), &self.cfg);
                }
                self.good = 0;
                // After a loss "running again" waits until the path has proven itself: a device that opens and
                // stays silent would otherwise fill the log.
                if !self.told {
                    tracing::info!("voice changer: running");
                }
                false
            }
            Err(e) => {
                if !self.taken {
                    give_back_default(self.devices.as_ref(), &self.cfg);
                }
                self.lost(&e.to_string());
                true
            }
        }
    }

    /// One line until it works again.
    fn lost(&mut self, why: &str) {
        locked(&self.shared.state).available = false;
        if !std::mem::replace(&mut self.told, true) {
            let why = if self.cfg.microphone.is_empty() { why.to_string() } else { why.replace(&self.cfg.microphone, "<microphone>") };
            tracing::warn!("voice changer not available: {why}; trying again");
        }
    }

    fn run(mut self, stop: Receiver<()>) {
        loop {
            let wait = if self.tick() { RETRY } else { TICK };
            if stop.recv_timeout(wait) != Err(RecvTimeoutError::Timeout) {
                break;
            }
        }
        self.running = None;
        give_back_default(self.devices.as_ref(), &self.cfg);
    }
}

/// The voice changer while deckd runs; dropping it gives the default microphone back.
pub struct Voice {
    shared: Arc<Shared>,
    stop: Option<Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Runs once the default microphone is given back.
    after: Option<Box<dyn FnOnce()>>,
}

impl Voice {
    pub fn start(cfg: VoiceCfg, devices: Box<dyn Devices>, audio: Box<dyn Audio>) -> Voice {
        let shared = Arc::new(Shared::default());
        let supervisor_shared = shared.clone();
        let (stop, stopped) = std::sync::mpsc::channel();
        locked(&shared.state).enabled = true;
        // The audio streams are made and dropped on this thread only.
        let (give, take) = std::sync::mpsc::channel::<(VoiceCfg, Box<dyn Devices>, Box<dyn Audio>)>();
        let thread = std::thread::Builder::new().name("voice".into()).spawn(move || {
            if let Ok((cfg, devices, audio)) = take.recv() {
                Supervisor::new(cfg, devices, audio, supervisor_shared).run(stopped);
            }
        });
        let _ = give.send((cfg, devices, audio));
        Voice { shared, stop: Some(stop), thread: thread.map_err(|e| tracing::warn!("voice changer not started: {e}")).ok(), after: None }
    }

    pub fn then(mut self, after: impl FnOnce() + 'static) -> Voice {
        self.after = Some(Box::new(after));
        self
    }

    /// The real devices, watched by the guard (started first: it must exist before the cable becomes the default).
    pub fn windows(cfg: VoiceCfg) -> Voice {
        let guard = std::env::current_exe().and_then(|exe| Guard::start(&exe))
            .map_err(|e| tracing::warn!("voice changer: no guard for the default microphone: {e}")).ok();
        let audio = WinAudio { microphone: cfg.microphone.clone() };
        Voice::start(cfg, Box::new(WinDevices), Box::new(audio)).then(move || {
            if let Some(g) = guard {
                g.release();
            }
        })
    }

    pub fn send(&self, c: Cmd) {
        self.shared.send(c);
    }

    pub fn state(&self) -> State {
        self.shared.state()
    }

    pub fn chat_device(&self) -> Option<String> {
        self.shared.chat_device()
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.stop = None;
        let died = self.thread.take().is_some_and(|t| t.join().is_err());
        // A thread that died never gave the default back: dropping the guard without "done" makes it do that.
        if !died && let Some(after) = self.after.take() {
            after();
        }
    }
}

struct WinAudio {
    microphone: String,
}

fn device(id: &str) -> Option<cpal::Device> {
    cpal::default_host().device_by_id(&cpal::DeviceId::new(cpal::HostId::Wasapi, id))
}

/// Errors that end a stream; a late buffer or a changed route does not.
fn broken_by(flag: Arc<AtomicBool>) -> impl FnMut(cpal::Error) + Send + 'static {
    move |e| {
        use cpal::ErrorKind::*;
        if matches!(e.kind(), DeviceNotAvailable | StreamInvalidated | HostUnavailable) {
            flag.store(true, Ordering::SeqCst);
        }
    }
}

/// A stream reading the device in whatever sample format it has, handed over as f32.
fn listen<T>(d: &cpal::Device, config: cpal::StreamConfig, broken: Arc<AtomicBool>, mut take: impl FnMut(&[f32]) + Send + 'static)
    -> anyhow::Result<cpal::Stream>
where
    T: cpal::SizedSample,
    f32: cpal::FromSample<T>,
{
    let mut buffer = Vec::new();
    Ok(d.build_input_stream(config, move |data: &[T], _: &_| {
        buffer.clear();
        buffer.extend(data.iter().map(|&x| <f32 as cpal::FromSample<T>>::from_sample_(x)));
        take(&buffer);
    }, broken_by(broken), None)?)
}

fn play<T>(d: &cpal::Device, config: cpal::StreamConfig, broken: Arc<AtomicBool>, mut fill: impl FnMut(&mut [f32]) + Send + 'static)
    -> anyhow::Result<cpal::Stream>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    let mut buffer = Vec::new();
    Ok(d.build_output_stream(config, move |data: &mut [T], _: &_| {
        buffer.resize(data.len(), 0.0);
        fill(&mut buffer);
        for (out, x) in data.iter_mut().zip(&buffer) {
            *out = T::from_sample_(*x);
        }
    }, broken_by(broken), None)?)
}

macro_rules! by_format {
    ($function:ident, $format:expr, $($argument:expr),*) => {
        match $format {
            cpal::SampleFormat::F32 => $function::<f32>($($argument),*),
            cpal::SampleFormat::I16 => $function::<i16>($($argument),*),
            cpal::SampleFormat::I32 => $function::<i32>($($argument),*),
            other => Err(anyhow::anyhow!("sample format {other} not supported")),
        }
    };
}

/// An output fed from a ring of mono samples.
fn feed(d: &cpal::Device, from: Arc<Ring>, from_rate: u32, broken: Arc<AtomicBool>) -> anyhow::Result<cpal::Stream> {
    let found = d.default_output_config()?;
    let (config, channels) = (found.config(), found.channels() as usize);
    let mut matcher = Matcher::new(from_rate, found.sample_rate());
    let mut mono = Vec::new();
    let stream = by_format!(play, found.sample_format(), d, config, broken, move |frames: &mut [f32]| {
        mono.resize(frames.len() / channels, 0.0);
        matcher.pull(&from, &mut mono);
        fan_out(&mono, channels, frames);
    })?;
    stream.play()?;
    Ok(stream)
}

impl Audio for WinAudio {
    fn open(&mut self, shared: &Arc<Shared>) -> anyhow::Result<(Box<dyn Running>, String)> {
        let cable = find_cable(&WinDevices).context("VB-CABLE not found")?;
        anyhow::ensure!(cable.output != self.microphone, "the cable cannot be the microphone");
        let mic = device(&self.microphone).context("microphone not found")?;
        let out = device(&cable.input).context("VB-CABLE not found")?;
        let broken = Arc::new(AtomicBool::new(false));
        let (heard, played) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));

        let found = mic.default_input_config()?;
        let (config, channels, in_rate) = (found.config(), found.channels() as usize, found.sample_rate());
        let spoken = Arc::new(Ring::new(in_rate as usize));
        let (ring, count, mut mono) = (spoken.clone(), heard.clone(), Vec::new());
        let input = by_format!(listen, found.sample_format(), &mic, config, broken.clone(), move |frames: &[f32]| {
            downmix(frames, channels, &mut mono);
            ring.push(&mono);
            count.fetch_add(1, Ordering::Relaxed);
        })?;

        let found = out.default_output_config()?;
        let (config, channels, rate) = (found.config(), found.channels() as usize, found.sample_rate());
        let own = Arc::new(Ring::new(rate as usize));
        let (shared, own_ring, sent) = (shared.clone(), own.clone(), played.clone());
        let mut matcher = Matcher::new(in_rate, rate);
        let (mut chain, mut current, mut mono) = (Chain::new(rate), None, Vec::new());
        let output = by_format!(play, found.sample_format(), &out, config, broken.clone(), move |frames: &mut [f32]| {
            mono.resize(frames.len() / channels, 0.0);
            matcher.pull(&spoken, &mut mono);
            let wanted = shared.wanted();
            if wanted != current {
                chain.set(wanted);
                current = wanted;
            }
            if let Some(fault) = speak(&mut chain, shared.muted.load(Ordering::SeqCst), &mut mono) {
                current = None;
                shared.fail(fault);
            }
            if shared.monitor.load(Ordering::SeqCst) {
                own_ring.push(&mono);
            }
            fan_out(&mono, channels, frames);
            sent.fetch_add(1, Ordering::Relaxed);
        })?;
        input.play()?;
        output.play()?;
        let running = WinRunning { _streams: (input, output), broken, pulses: [Pulse::new(heard, Instant::now()), Pulse::new(played, Instant::now())], own, rate, cable: cable.input.clone(), monitor: None, monitor_failed: false };
        Ok((Box::new(running), cable.input))
    }
}

/// A stream's block counter, and when it last moved.
struct Pulse {
    count: Arc<AtomicUsize>,
    seen: (usize, Instant),
}

impl Pulse {
    fn new(count: Arc<AtomicUsize>, now: Instant) -> Self {
        Pulse { count, seen: (0, now) }
    }
}

/// Every stream called within the last three seconds.
fn alive(pulses: &mut [Pulse], now: Instant) -> bool {
    pulses.iter_mut().fold(true, |all, p| {
        let n = p.count.load(Ordering::Relaxed);
        if n != p.seen.0 {
            p.seen = (n, now);
        }
        all && now.saturating_duration_since(p.seen.1) < Duration::from_secs(3)
    })
}

struct WinRunning {
    _streams: (cpal::Stream, cpal::Stream),
    broken: Arc<AtomicBool>,
    /// Blocks the microphone delivered and the cable took.
    pulses: [Pulse; 2],
    own: Arc<Ring>,
    rate: u32,
    cable: String,
    /// "Mich hören": the playback device it runs on.
    monitor: Option<(String, cpal::Stream, Arc<AtomicBool>)>,
    monitor_failed: bool,
}

impl Running for WinRunning {
    fn healthy(&mut self) -> bool {
        // After sleep a stream may be silent without saying so.
        let moving = alive(&mut self.pulses, Instant::now());
        moving && !self.broken.load(Ordering::SeqCst)
    }

    fn monitor(&mut self, on: bool) {
        let default = on.then(|| crate::actions::audio::default_render_id().ok()).flatten().filter(|id| *id != self.cable);
        let current = self.monitor.as_ref().filter(|m| !m.2.load(Ordering::SeqCst)).map(|m| m.0.clone());
        if current == default && (default.is_some() || self.monitor.is_none()) {
            return;
        }
        self.monitor = None;
        let Some(id) = default else {
            self.monitor_failed = false;
            return;
        };
        let broken = Arc::new(AtomicBool::new(false));
        while self.own.pop().is_some() {}
        match device(&id).context("playback device not found").and_then(|d| feed(&d, self.own.clone(), self.rate, broken.clone())) {
            Ok(stream) => {
                self.monitor = Some((id, stream, broken));
                self.monitor_failed = false;
            }
            Err(e) => {
                if !std::mem::replace(&mut self.monitor_failed, true) {
                    tracing::warn!("voice changer: cannot play the microphone back: {}", e.to_string().replace(&id, "<device>"));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::devices::tests::{Fake, CABLE_IN, CABLE_OUT, MIC};
    use crate::voice::dsp::tests::sine;
    use std::sync::atomic::Ordering::SeqCst;

    #[test]
    fn ring_keeps_order_and_drops_when_full() {
        let r = Ring::new(4);
        r.push(&[1.0, 2.0, 3.0]);
        assert_eq!((r.pop(), r.len()), (Some(1.0), 2));
        r.push(&[4.0, 5.0, 6.0, 7.0]);
        assert_eq!(std::iter::from_fn(|| r.pop()).collect::<Vec<_>>(), [2.0, 3.0, 4.0, 5.0]);
    }

    /// Feeds `seconds` of a tone through ring and matcher in 10 ms steps; `drift` makes the producer fast or slow.
    fn through(in_rate: u32, out_rate: u32, drift: f64, seconds: usize, mut see: impl FnMut(usize, usize, &[f32])) {
        let ring = Ring::new(in_rate as usize);
        let mut m = Matcher::new(in_rate, out_rate);
        let (mut owed, mut at) = (0.0f64, 0usize);
        let mut out = vec![0.0; out_rate as usize / 100];
        for step in 0..seconds * 100 {
            owed += in_rate as f64 / 100.0 * (1.0 + drift);
            let n = owed as usize;
            owed -= n as f64;
            let chunk: Vec<f32> = (at..at + n).map(|i| (std::f32::consts::TAU * 1000.0 * i as f32 / in_rate as f32).sin()).collect();
            at += n;
            ring.push(&chunk);
            let fill = ring.len();
            m.pull(&ring, &mut out);
            see(step, fill, &out);
        }
    }

    #[test]
    fn matcher_converts_44100_to_48000() {
        let mut all = Vec::new();
        through(44_100, 48_000, 0.0, 3, |step, _, out| if step >= 100 { all.extend_from_slice(out) });
        let ups = all.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        let hz = ups as f32 / (all.len() as f32 / 48_000.0);
        assert!((995.0..1005.0).contains(&hz), "{hz}");
    }

    #[test]
    fn matcher_holds_the_delay_under_clock_drift() {
        for drift in [0.002, -0.002] {
            let target = 48_000 * 15 / 1000;
            through(48_000, 48_000, drift, 600, |step, fill, _| {
                assert!(step < 200 || (target / 2..=target * 3 / 2).contains(&fill), "{drift} step {step}: {fill}");
            });
        }
    }

    #[test]
    fn underrun_gives_silence() {
        let ring = Ring::new(1000);
        let mut out = [1.0; 64];
        Matcher::new(48_000, 48_000).pull(&ring, &mut out);
        assert_eq!(out, [0.0; 64]);
    }

    #[test]
    fn downmix_and_fan_out() {
        let mut mono = Vec::new();
        downmix(&[1.0, 0.0, 0.5, 0.5], 2, &mut mono);
        assert_eq!(mono, [0.5, 0.5]);
        let mut frames = [0.0; 4];
        fan_out(&[0.25, -0.25], 2, &mut frames);
        assert_eq!(frames, [0.25, 0.25, -0.25, -0.25]);
    }

    struct Loud;
    impl crate::voice::dsp::Effect for Loud {
        fn process(&mut self, block: &mut [f32]) {
            block.iter_mut().for_each(|x| *x += 0.5);
        }
    }

    #[test]
    fn mute_silences_before_the_effect() {
        let mut chain = Chain::new(48_000);
        chain.set_effect(Box::new(Loud));
        let mut block = sine(200.0, 0.3, 480);
        assert_eq!(speak(&mut chain, true, &mut block), None);
        assert!(block.iter().all(|x| *x == 0.5), "the microphone is gone, the effect still runs");
    }

    #[derive(Clone, Default)]
    struct FakeAudio {
        refuse: Arc<AtomicUsize>,
        opened: Arc<AtomicUsize>,
        healthy: Arc<AtomicBool>,
    }
    struct FakeRunning(FakeAudio);
    impl Running for FakeRunning {
        fn healthy(&mut self) -> bool { self.0.healthy.load(SeqCst) }
        fn monitor(&mut self, _: bool) {}
    }
    impl Audio for FakeAudio {
        fn open(&mut self, _: &Arc<Shared>) -> anyhow::Result<(Box<dyn Running>, String)> {
            if self.refuse.fetch_update(SeqCst, SeqCst, |n| n.checked_sub(1)).is_ok() {
                anyhow::bail!("no microphone");
            }
            self.opened.fetch_add(1, SeqCst);
            self.healthy.store(true, SeqCst);
            Ok((Box::new(FakeRunning(self.clone())), CABLE_IN.0.into()))
        }
    }

    fn cfg() -> VoiceCfg {
        VoiceCfg { enabled: true, microphone: MIC.0.into(), ..Default::default() }
    }

    #[test]
    fn a_device_that_opens_and_goes_silent_is_not_reported_again_and_again() {
        let audio = FakeAudio::default();
        let mut s = Supervisor::new(cfg(), Box::new(Fake::with(MIC.0)), Box::new(audio.clone()), Arc::new(Shared::default()));
        s.tick();
        for _ in 0..3 {
            audio.healthy.store(false, SeqCst);
            assert!(s.tick(), "wait longer before the next try");
            s.tick();
            assert!(s.told, "opening alone is no recovery");
        }
        for _ in 0..PROVEN {
            s.tick();
        }
        assert!(!s.told, "it works again");
    }

    #[test]
    fn a_silent_side_makes_the_path_unhealthy() {
        let start = Instant::now();
        let (microphone, cable) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let mut pulses = [Pulse::new(microphone.clone(), start), Pulse::new(cable.clone(), start)];
        for second in 1..=3 {
            microphone.fetch_add(1, SeqCst);
            cable.fetch_add(1, SeqCst);
            assert!(alive(&mut pulses, start + Duration::from_secs(second)));
        }
        // The cable stops calling, the microphone goes on.
        for second in 4..=7 {
            microphone.fetch_add(1, SeqCst);
            assert_eq!(alive(&mut pulses, start + Duration::from_secs(second)), second < 6, "{second}");
        }
    }

    #[test]
    fn a_dead_voice_thread_leaves_the_guard_to_restore() {
        struct Broken;
        impl Audio for Broken {
            fn open(&mut self, _: &Arc<Shared>) -> anyhow::Result<(Box<dyn Running>, String)> {
                panic!("the audio library fell over")
            }
        }
        let released = Arc::new(AtomicBool::new(false));
        let seen = released.clone();
        let voice = Voice::start(cfg(), Box::new(Fake::with(MIC.0)), Box::new(Broken)).then(move || seen.store(true, SeqCst));
        drop(voice);
        assert!(!released.load(SeqCst), "without \"done\" the guard gives the microphone back");
    }

    #[test]
    fn lost_device_marks_unavailable_and_recovers() {
        let audio = FakeAudio::default();
        audio.refuse.store(2, SeqCst);
        let shared = Arc::new(Shared::default());
        let mut s = Supervisor::new(cfg(), Box::new(Fake::with(MIC.0)), Box::new(audio.clone()), shared.clone());
        s.tick();
        assert!(!shared.state().available);
        s.tick();
        s.tick();
        assert!(shared.state().available);
        assert_eq!(shared.chat_device(), None, "sounds only go in when asked");
        shared.send(Cmd::ToggleChat);
        assert_eq!(shared.chat_device().as_deref(), Some(CABLE_IN.0));
        audio.healthy.store(false, SeqCst);
        s.tick();
        assert!(!shared.state().available);
        assert_eq!(shared.chat_device(), None);
        s.tick();
        assert!(shared.state().available);
        assert_eq!(audio.opened.load(SeqCst), 2);
    }

    #[test]
    fn a_fault_ends_the_mod() {
        let shared = Arc::new(Shared::default());
        let mut s = Supervisor::new(cfg(), Box::new(Fake::with(MIC.0)), Box::new(FakeAudio::default()), shared.clone());
        s.tick();
        shared.send(Cmd::Toggle(Mod::Echo));
        shared.fail(Fault::NotFinite);
        s.tick();
        assert_eq!((shared.state().active, shared.wanted()), (None, None));
    }

    #[test]
    fn drop_gives_back_before_releasing_the_guard() {
        struct Noting(Fake, Arc<std::sync::Mutex<Vec<String>>>);
        impl Devices for Noting {
            fn capture(&self) -> Vec<(String, String)> { self.0.capture() }
            fn render(&self) -> Vec<(String, String)> { self.0.render() }
            fn default_capture(&self) -> Option<String> { self.0.default_capture() }
            fn default_render(&self) -> Option<String> { self.0.default_render() }
            fn set_default(&self, id: &str) -> anyhow::Result<()> {
                self.1.lock().unwrap().push(id.to_string());
                self.0.set_default(id)
            }
            fn set_volume(&self, id: &str, level: f32) -> anyhow::Result<()> { self.0.set_volume(id, level) }
        }
        let order = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = order.clone();
        let voice = Voice::start(cfg(), Box::new(Noting(Fake::with(MIC.0), order.clone())), Box::new(FakeAudio::default()))
            .then(move || seen.lock().unwrap().push("guard released".into()));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while !voice.state().available && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        drop(voice);
        assert_eq!(*order.lock().unwrap(), [CABLE_OUT.0, MIC.0, "guard released"]);
    }

    #[test]
    fn dropping_voice_gives_the_default_back() {
        struct Both(Arc<Fake>);
        impl Devices for Both {
            fn capture(&self) -> Vec<(String, String)> { self.0.capture() }
            fn render(&self) -> Vec<(String, String)> { self.0.render() }
            fn default_capture(&self) -> Option<String> { self.0.default_capture() }
            fn default_render(&self) -> Option<String> { self.0.default_render() }
            fn set_default(&self, id: &str) -> anyhow::Result<()> { self.0.set_default(id) }
            fn set_volume(&self, id: &str, level: f32) -> anyhow::Result<()> { self.0.set_volume(id, level) }
        }
        let fake = Arc::new(Fake::with(MIC.0));
        let voice = Voice::start(cfg(), Box::new(Both(fake.clone())), Box::new(FakeAudio::default()));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while !voice.state().available && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(*fake.default.lock().unwrap(), CABLE_OUT.0);
        assert!(voice.state().enabled && !voice.state().muted);
        drop(voice);
        assert_eq!(*fake.default.lock().unwrap(), MIC.0);
    }
}
