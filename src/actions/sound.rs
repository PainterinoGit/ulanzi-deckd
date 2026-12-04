//! Soundboard: one rodio player per file, so sounds overlap and each key stops only its own.
use std::collections::HashMap;

#[derive(Default)]
pub struct SoundBoard {
    // Opened on first use: deckd must start even without an audio device.
    sink: Option<rodio::MixerDeviceSink>,
    /// Device the output was opened on; the Kopfhörer/Boxen keys change the Windows default.
    sink_id: Option<String>,
    playing: HashMap<String, rodio::Player>,
    /// While sounds also go into the voice chat: the cable's playback device and its copies.
    chat_id: Option<String>,
    chat_sink: Option<rodio::MixerDeviceSink>,
    chat_playing: HashMap<String, rodio::Player>,
    chat_failed: bool,
}

fn open_file(path: &str) -> anyhow::Result<std::io::BufReader<std::fs::File>> {
    Ok(std::io::BufReader::new(std::fs::File::open(path).map_err(|e| anyhow::anyhow!("{path}: {e}"))?))
}

fn open_device(id: &str) -> anyhow::Result<rodio::MixerDeviceSink> {
    use cpal::traits::HostTrait;
    let id = cpal::DeviceId::new(cpal::HostId::Wasapi, id);
    let device = cpal::default_host().device_by_id(&id).ok_or_else(|| anyhow::anyhow!("device not found"))?;
    Ok(rodio::DeviceSinkBuilder::from_device(device)?.open_stream()?)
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

    /// The cable's playback device while sounds shall also reach the voice chat, else None.
    pub fn set_chat(&mut self, device: Option<String>) {
        if self.chat_id != device {
            self.chat_playing.drain().for_each(|(_, p)| p.stop());
            self.chat_sink = None;
            self.chat_failed = false;
            self.chat_id = device;
        }
    }

    /// The copy for the voice chat; the sound on the speakers does not depend on it.
    fn play_in_chat(&mut self, path: &str) {
        let Some(id) = &self.chat_id else { return };
        let played = (|| -> anyhow::Result<rodio::Player> {
            if self.chat_sink.is_none() {
                self.chat_sink = Some(open_device(id)?);
            }
            Ok(rodio::play(self.chat_sink.as_ref().expect("opened").mixer(), open_file(path)?)?)
        })();
        match played {
            Ok(p) => {
                self.chat_playing.insert(path.to_string(), p);
                self.chat_failed = false;
            }
            Err(e) => {
                self.chat_sink = None;
                if !std::mem::replace(&mut self.chat_failed, true) {
                    tracing::warn!("sound not played into the voice chat: {}", e.to_string().replace(path, "<file>"));
                }
            }
        }
    }

    pub fn toggle(&mut self, path: &str) -> anyhow::Result<()> {
        self.playing.retain(|_, p| !p.empty()); // forget finished sounds
        self.chat_playing.retain(|_, p| !p.empty());
        let in_chat = self.chat_playing.remove(path);
        if let Some(p) = &in_chat {
            p.stop();
        }
        if let Some(p) = self.playing.remove(path) {
            p.stop();
            return Ok(());
        }
        if in_chat.is_some() {
            return Ok(());
        }
        let file = open_file(path)?;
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
        self.play_in_chat(path);
        Ok(())
    }

    pub fn stop_all(&mut self) {
        for (_, p) in self.playing.drain().chain(self.chat_playing.drain()) {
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
    fn chat_device_change_forgets_the_old_output() {
        let mut s = SoundBoard { chat_id: Some("{a}".into()), chat_failed: true, ..Default::default() };
        s.set_chat(Some("{a}".into()));
        assert!(s.chat_failed, "same device: nothing to retry");
        s.set_chat(None);
        assert_eq!((s.chat_id.as_deref(), s.chat_failed), (None, false));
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
