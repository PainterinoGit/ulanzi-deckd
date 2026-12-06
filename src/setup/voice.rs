//! The voice changer's section of the setup page: what is there, what is chosen, and the wishes for the deck loop.
use crate::voice::State;
use crate::voice::cable::{self, Defaults};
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
    /// Try a mod, or back to the normal voice.
    Mod(Option<crate::voice::Mod>),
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

    /// Without a cable: writes down what Windows plays and records on, because VB-CABLE's installer takes that over.
    /// deckd's watcher gives it back once the cable is there.
    fn note_defaults(&self, config: &Path) {
        if find_cable(self.devices.as_ref()).is_none() {
            // A broken settings file is reported when it is read for deckd, not every two seconds from here.
            let _ = cable::remember(config, &Defaults::of(self.devices.as_ref()));
        }
    }

    pub fn view(&mut self, config: &Path) -> Value {
        self.note_defaults(config);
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
            "active": state.active.map(|m| m.id()),
            "mods": crate::voice::Mod::ALL.iter().map(|m| json!({"id": m.id(), "name": m.name()}))
                .chain(crate::voice::library::get().mods.iter().map(|m| json!({"id": m.id, "name": m.name, "custom": true}))).collect::<Vec<_>>(),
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
            if on && let Some(cable) = find_cable(self.devices.as_ref()) {
                cable::configure(self.devices.as_ref(), &cable);
            }
            c.voice.enabled = on;
        }
        c.save(config)?;
        (self.ask)(Ask::Reload);
        Ok(Ok(()))
    }
}

/// Own mods, their templates and what was left out of the file, for the editor.
pub fn mods_view() -> Value {
    use crate::voice::library;
    let lib = library::get();
    json!({
        "mods": lib.mods,
        "templates": library::templates(),
        "skipped": lib.skipped,
        "limits": {"mods": library::MAX_MODS, "blocks": library::MAX_BLOCKS, "name": library::MAX_NAME},
    })
}

/// The mods of a `PUT /api/mods` body; Err is the German reason for a 400. Nothing is left out silently here: a
/// request with one bad mod is refused as a whole.
pub fn mods_from_request(body: &Value) -> Result<Vec<crate::voice::library::CustomMod>, String> {
    let lib = crate::voice::library::parse(&body.to_string());
    if lib.skipped.is_empty() { Ok(lib.mods) } else { Err(lib.skipped.join(" ")) }
}
