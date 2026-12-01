//! Soundboard: one rodio player per file, so sounds overlap and each key stops only its own.
use std::collections::HashMap;

#[derive(Default)]
pub struct SoundBoard {
    // Opened on first use: deckd must start even without an audio device.
    sink: Option<rodio::MixerDeviceSink>,
    /// Device the output was opened on; the Kopfhörer/Boxen keys change the Windows default.
    sink_id: Option<String>,
    playing: HashMap<String, rodio::Player>,
}

impl SoundBoard {
    /// Drops the output if Windows now plays on another device; the next sound reopens it there.
    pub fn follow_default_device(&mut self, default_id: &str) {
        if self.sink_id.as_deref().is_some_and(|id| id != default_id) {
            self.stop_all();
            self.sink = None;
            self.sink_id = None;
        }
    }

    pub fn toggle(&mut self, path: &str) -> anyhow::Result<()> {
        self.playing.retain(|_, p| !p.empty()); // forget finished sounds
        if let Some(p) = self.playing.remove(path) {
            p.stop();
            return Ok(());
        }
        let file = std::io::BufReader::new(std::fs::File::open(path).map_err(|e| anyhow::anyhow!("{path}: {e}"))?);
        let default_id = super::audio::default_render_id().unwrap_or_default();
        if self.playing.is_empty() {
            // Switching mid-sound would cut it off; with nothing playing, follow the new default.
            self.follow_default_device(&default_id);
        }
        if self.sink.is_none() {
            self.sink = Some(rodio::DeviceSinkBuilder::open_default_sink()?);
            self.sink_id = Some(default_id);
        }
        let player = rodio::play(self.sink.as_ref().expect("opened").mixer(), file).map_err(|e| anyhow::anyhow!("{path}: {e}"))?;
        self.playing.insert(path.to_string(), player);
        Ok(())
    }

    pub fn stop_all(&mut self) {
        for (_, p) in self.playing.drain() {
            p.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_is_dropped_when_default_device_changes() {
        let mut s = SoundBoard { sink_id: Some("{old}".into()), ..Default::default() };
        s.follow_default_device("{old}");
        assert_eq!(s.sink_id.as_deref(), Some("{old}"));
        s.follow_default_device("{new}");
        assert_eq!(s.sink_id, None, "must reopen on the new default device");
    }

    #[test]
    fn missing_file_is_an_error() {
        let mut s = SoundBoard::default();
        assert!(s.toggle("C:/does/not/exist.mp3").is_err());
        s.stop_all();
    }

    #[test]
    fn non_audio_file_is_an_error() {
        let mut s = SoundBoard::default();
        assert!(s.toggle("Cargo.toml").is_err());
    }
}
