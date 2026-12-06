//! Own mods: a list of blocks, built from the DSP pieces of the built-in mods.
use super::dsp::{drive, levelled, Echo, Effect, Filter, Reverb, Vocoder, Wobble};
use super::spectral::{Robot, Shifter};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FilterKind {
    Low,
    High,
    Band,
}

/// One step of an own mod. Values outside their range are brought back by `clamped`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Block {
    /// Pitch in semitones; `character` shifts the voice's colour (below 1 deeper, above 1 smaller).
    Pitch { semitones: f32, character: f32 },
    Robot,
    Vocoder,
    /// Repeats after `time` seconds, each `repeats` times as loud.
    Echo { time: f32, repeats: f32 },
    Reverb { size: f32, mix: f32 },
    Filter { kind: FilterKind, freq: f32 },
    Drive { amount: f32 },
    Wobble { speed: f32, depth: f32 },
}

/// NaN becomes the middle, infinity the end of the range.
fn within(x: f32, lo: f32, hi: f32) -> f32 {
    if x.is_nan() { (lo + hi) / 2.0 } else { x.clamp(lo, hi) }
}

impl Block {
    pub fn clamped(self) -> Block {
        match self {
            Block::Pitch { semitones, character } => Block::Pitch { semitones: within(semitones, -12.0, 12.0), character: within(character, 0.7, 1.5) },
            Block::Echo { time, repeats } => Block::Echo { time: within(time, 0.05, 0.8), repeats: within(repeats, 0.0, 0.8) },
            Block::Reverb { size, mix } => Block::Reverb { size: within(size, 0.3, 4.0), mix: within(mix, 0.0, 0.8) },
            Block::Filter { kind, freq } => Block::Filter { kind, freq: within(freq, 100.0, 8000.0) },
            Block::Drive { amount } => Block::Drive { amount: within(amount, 1.0, 8.0) },
            Block::Wobble { speed, depth } => Block::Wobble { speed: within(speed, 0.5, 12.0), depth: within(depth, 0.0005, 0.006) },
            plain => plain,
        }
    }

    /// The type word as written in the file; for logs, never the user's names.
    pub fn name(&self) -> &'static str {
        match self {
            Block::Pitch { .. } => "pitch",
            Block::Robot => "robot",
            Block::Vocoder => "vocoder",
            Block::Echo { .. } => "echo",
            Block::Reverb { .. } => "reverb",
            Block::Filter { .. } => "filter",
            Block::Drive { .. } => "drive",
            Block::Wobble { .. } => "wobble",
        }
    }
}

struct Filtered(Filter);

impl Effect for Filtered {
    fn process(&mut self, block: &mut [f32]) {
        for x in block {
            *x = self.0.run(*x);
        }
    }
}

struct Driven(f32);

impl Effect for Driven {
    fn process(&mut self, block: &mut [f32]) {
        // The voice arrives levelled to about 0.12: twice that brings the peaks to where `drive` bends them.
        for x in block {
            *x = drive(2.0 * *x, self.0);
        }
    }
}

struct Wobbled(Wobble);

impl Effect for Wobbled {
    fn process(&mut self, block: &mut [f32]) {
        for x in block {
            *x = self.0.run(*x);
        }
    }
}

struct Series(Vec<Box<dyn Effect>>);

impl Effect for Series {
    fn process(&mut self, block: &mut [f32]) {
        for e in &mut self.0 {
            e.process(block);
        }
    }
}

fn one(block: &Block, rate: u32) -> Box<dyn Effect> {
    match block.clone().clamped() {
        Block::Pitch { semitones, character } => Box::new(Shifter::new(rate, semitones, character)),
        Block::Robot => Box::new(Robot::new()),
        Block::Vocoder => Box::new(Vocoder::new(rate)),
        Block::Echo { time, repeats } => Box::new(Echo::new(rate, time, repeats)),
        Block::Reverb { size, mix } => Box::new(Reverb::new(rate, size, mix)),
        Block::Filter { kind, freq } => Box::new(Filtered(match kind {
            FilterKind::Low => Filter::low(rate, freq, 2),
            FilterKind::High => Filter::high(rate, freq, 2),
            FilterKind::Band => Filter::band(rate, freq / 1.6, freq * 1.6, 2),
        })),
        Block::Drive { amount } => Box::new(Driven(amount)),
        Block::Wobble { speed, depth } => Box::new(Wobbled(Wobble::new(rate, speed, depth))),
    }
}

/// The blocks one after the other, levelled like the built-in mods; no blocks is the plain voice.
pub fn build(blocks: &[Block], rate: u32) -> Box<dyn Effect> {
    levelled(Box::new(Series(blocks.iter().map(|b| one(b, rate)).collect())), rate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::dsp::tests::{rms, run, voice, RATE};

    fn every_kind() -> Vec<Block> {
        vec![
            Block::Pitch { semitones: 5.0, character: 1.2 },
            Block::Robot,
            Block::Vocoder,
            Block::Echo { time: 0.2, repeats: 0.4 },
            Block::Reverb { size: 1.5, mix: 0.3 },
            Block::Filter { kind: FilterKind::Low, freq: 2000.0 },
            Block::Filter { kind: FilterKind::High, freq: 800.0 },
            Block::Filter { kind: FilterKind::Band, freq: 1500.0 },
            Block::Drive { amount: 3.0 },
            Block::Wobble { speed: 6.0, depth: 0.002 },
        ]
    }

    #[test]
    fn every_block_stays_finite_and_audible() {
        let input = voice(3 * RATE as usize);
        let mut chains: Vec<Vec<Block>> = every_kind().into_iter().map(|b| vec![b]).collect();
        chains.push(every_kind());
        for chain in chains {
            for size in [480, 37] {
                let out = run(build(&chain, RATE).as_mut(), &input, size);
                assert!(out.iter().all(|x| x.is_finite() && x.abs() <= 1.0), "{chain:?} {size}");
                let loud = rms(&out[RATE as usize..]);
                assert!((0.04..0.4).contains(&loud), "{chain:?} {size}: rms {loud}");
            }
        }
    }

    #[test]
    fn values_are_clamped() {
        assert_eq!(Block::Echo { time: 1000.0, repeats: 9.0 }.clamped(), Block::Echo { time: 0.8, repeats: 0.8 });
        assert_eq!(Block::Reverb { size: 1e9, mix: -5.0 }.clamped(), Block::Reverb { size: 4.0, mix: 0.0 });
        assert_eq!(Block::Pitch { semitones: -99.0, character: 9.0 }.clamped(), Block::Pitch { semitones: -12.0, character: 1.5 });
        let Block::Drive { amount } = (Block::Drive { amount: f32::NAN }).clamped() else { panic!() };
        assert!((1.0..=8.0).contains(&amount), "{amount}");
        let Block::Filter { freq, .. } = (Block::Filter { kind: FilterKind::Low, freq: f32::INFINITY }).clamped() else { panic!() };
        assert!((100.0..=8000.0).contains(&freq), "{freq}");
    }

    #[test]
    fn hostile_values_build_in_bounded_memory() {
        // Out of range on purpose: the build clamps, so this must neither allocate gigabytes nor panic.
        let mut e = build(&[Block::Echo { time: 1e6, repeats: 1e6 }, Block::Reverb { size: 1e9, mix: 1e9 }], RATE);
        let mut block = vec![0.1; 480];
        e.process(&mut block);
        assert!(block.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn unknown_block_type_is_an_error_not_a_panic() {
        assert!(serde_json::from_str::<Block>(r#"{"type":"nope"}"#).is_err());
        assert_eq!(serde_json::from_str::<Block>(r#"{"type":"robot"}"#).unwrap(), Block::Robot);
        let b: Block = serde_json::from_str(r#"{"type":"filter","kind":"band","freq":1500}"#).unwrap();
        assert_eq!(b, Block::Filter { kind: FilterKind::Band, freq: 1500.0 });
    }

    #[test]
    fn empty_chain_is_the_plain_voice() {
        let input = voice(3 * RATE as usize);
        let out = run(build(&[], RATE).as_mut(), &input, 480);
        let ratio = rms(&out[RATE as usize..]) / rms(&input[RATE as usize..]);
        assert!((0.5..2.0).contains(&ratio), "{ratio}");
    }
}
