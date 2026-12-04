//! The voice changer's section of the setup page: what is there, what is chosen, and the wishes for the deck loop.
use crate::voice::State;
use crate::voice::devices::{Devices, find_cable};
use serde_json::{Value, json};
use std::path::Path;

/// For the deck loop, which holds the running voice changer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ask {
    /// `deckd.toml` changed: build the voice changer anew.
    Reload,
    /// "Mich hören" on or off.
    Monitor(bool),
}

pub struct VoicePanel {
    pub devices: Box<dyn Devices>,
    pub ask: Box<dyn FnMut(Ask) + Send>,
    /// The voice changer as the deck loop last saw it.
    pub state: Box<dyn FnMut() -> State + Send>,
}

impl VoicePanel {
    /// Everything but the cable: (id, name).
    fn microphones(&self) -> Vec<(String, String)> {
        let cable = |name: &str| name.starts_with("CABLE Output") && name.contains("VB-Audio");
        self.devices.capture().into_iter().filter(|(_, name)| !cable(name)).collect()
    }

    pub fn view(&mut self, config: &Path) -> Value {
        let c = crate::config::load(config).voice;
        let microphones = self.microphones();
        let default = self.devices.default_capture().filter(|d| microphones.iter().any(|(id, _)| id == d)).unwrap_or_default();
        let state = (self.state)();
        json!({
            "enabled": c.enabled,
            "microphone": c.microphone,
            "default_microphone": default,
            "microphones": microphones.iter().map(|(id, name)| json!({"value": id, "label": name})).collect::<Vec<_>>(),
            "cable": find_cable(self.devices.as_ref()).is_some(),
            "available": state.available,
            "monitor": state.monitor,
            "install": {"state": "idle", "error": ""},
        })
    }

    /// `{enabled?, microphone?}`; Err holds the reason for a 400, in German.
    pub fn change(&mut self, config: &Path, v: &Value) -> anyhow::Result<Result<(), &'static str>> {
        let mut c = crate::config::load_checked(config).map_err(anyhow::Error::msg)?;
        let known = self.microphones();
        let is_known = |m: &str| known.iter().any(|(id, _)| id == m);
        if let Some(m) = v["microphone"].as_str() {
            if !is_known(m) {
                return Ok(Err("Dieses Mikrofon gibt es nicht (oder es ist das virtuelle Kabel)."));
            }
            c.voice.microphone = m.to_string();
        }
        if let Some(on) = v["enabled"].as_bool() {
            if on && !is_known(&c.voice.microphone) {
                return Ok(Err("Erst ein Mikrofon wählen."));
            }
            if on && find_cable(self.devices.as_ref()).is_none() {
                return Ok(Err("VB-CABLE ist nicht installiert."));
            }
            c.voice.enabled = on;
        }
        c.save(config)?;
        (self.ask)(Ask::Reload);
        Ok(Ok(()))
    }
}
