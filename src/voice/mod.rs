//! Voice changer: the microphone through one effect into a virtual cable.
#![allow(dead_code)] // until the engine uses it

pub mod devices;
pub mod dsp;
pub mod spectral;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mod {
    Demon,
    Chipmunk,
    High,
    Robot,
    Vocoder,
    Alien,
    Megaphone,
    Underwater,
    Stadium,
    Echo,
}

impl Mod {
    pub const ALL: [Mod; 10] = [Mod::Demon, Mod::Chipmunk, Mod::High, Mod::Robot, Mod::Vocoder, Mod::Alien, Mod::Megaphone, Mod::Underwater, Mod::Stadium, Mod::Echo];

    fn texts(self) -> (&'static str, &'static str) {
        match self {
            Mod::Demon => ("demon", "Dämon"),
            Mod::Chipmunk => ("chipmunk", "Chipmunk"),
            Mod::High => ("high", "Hohe Stimme"),
            Mod::Robot => ("robot", "Roboter"),
            Mod::Vocoder => ("vocoder", "Vocoder"),
            Mod::Alien => ("alien", "Alien"),
            Mod::Megaphone => ("megaphone", "Megafon"),
            Mod::Underwater => ("underwater", "Unterwasser"),
            Mod::Stadium => ("stadium", "Stadion"),
            Mod::Echo => ("echo", "Echo"),
        }
    }

    pub fn id(self) -> &'static str {
        self.texts().0
    }

    pub fn name(self) -> &'static str {
        self.texts().1
    }

    pub fn from_id(id: &str) -> Option<Mod> {
        Mod::ALL.into_iter().find(|m| m.id() == id)
    }
}

/// Start of every voice changer key's action.
pub const ACTION: &str = "com.deckd.voice.";

/// The keys besides the mods: id and name.
pub const SWITCHES: [(&str, &str); 4] = [("normal", "Normal"), ("mute", "Mikro stumm"), ("monitor", "Mich hören"), ("chat", "Sounds in Voicechat")];

/// What the keys ask of the voice changer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cmd {
    Toggle(Mod),
    Normal,
    ToggleMute,
    ToggleMonitor,
    ToggleChat,
}

/// What the keys and the editor see.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct State {
    pub enabled: bool,
    /// Microphone and cable are open.
    pub available: bool,
    pub muted: bool,
    /// "Mich hören"
    pub monitor: bool,
    /// Sounds also go into the voice chat.
    pub chat: bool,
    pub active: Option<Mod>,
}

impl Cmd {
    /// From the end of a key's action ("echo", "mute").
    pub fn from_kind(kind: &str) -> Option<Cmd> {
        Some(match kind {
            "normal" => Cmd::Normal,
            "mute" => Cmd::ToggleMute,
            "monitor" => Cmd::ToggleMonitor,
            "chat" => Cmd::ToggleChat,
            other => Cmd::Toggle(Mod::from_id(other)?),
        })
    }
}

impl State {
    pub fn apply(&mut self, c: Cmd) {
        match c {
            Cmd::Toggle(m) => self.active = (self.active != Some(m)).then_some(m),
            Cmd::Normal => self.active = None,
            Cmd::ToggleMute => self.muted = !self.muted,
            Cmd::ToggleMonitor => self.monitor = !self.monitor,
            Cmd::ToggleChat => self.chat = !self.chat,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_same_mod_returns_to_normal() {
        let mut s = State::default();
        s.apply(Cmd::Toggle(Mod::Echo));
        assert_eq!(s.active, Some(Mod::Echo));
        s.apply(Cmd::Toggle(Mod::Echo));
        assert_eq!(s.active, None);
    }

    #[test]
    fn other_mod_replaces() {
        let mut s = State::default();
        for c in [Cmd::Toggle(Mod::Echo), Cmd::Toggle(Mod::Alien), Cmd::ToggleMute, Cmd::ToggleChat, Cmd::ToggleMonitor] {
            s.apply(c);
        }
        assert_eq!((s.active, s.muted, s.chat, s.monitor), (Some(Mod::Alien), true, true, true));
        s.apply(Cmd::Normal);
        assert_eq!((s.active, s.muted), (None, true), "normal voice keeps the microphone muted");
    }

    #[test]
    fn ids_name_every_mod_once() {
        for m in Mod::ALL {
            assert_eq!(Mod::from_id(m.id()), Some(m));
        }
        assert_eq!(Mod::from_id("normal"), None);
    }
}
