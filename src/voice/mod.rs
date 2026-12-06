//! Voice changer: the microphone through one effect into a virtual cable.

pub mod blocks;
pub mod cable;
pub mod devices;
pub mod dsp;
pub mod engine;
pub mod guard;
pub mod library;
pub mod spectral;

pub use engine::Voice;

/// The microphone of `deckd.toml` becomes the default again if the cable still is; for the guard and the end of
/// the Windows session, which cannot reach the running voice changer.
pub fn restore_default(devices: &dyn devices::Devices, deckd_toml: &std::path::Path) {
    devices::give_back_default(devices, &crate::config::load(deckd_toml).voice);
}

/// Before the cable takes the defaults: a communications microphone of its own is written down, to give it back.
pub fn note_communications(d: &dyn devices::Devices, deckd_toml: &std::path::Path) {
    let capture = d.capture();
    let main = d.default_capture();
    // The cable left over from last time: what is written down still holds.
    if main.as_deref().is_some_and(|id| devices::is_cable(&capture, id)) {
        return;
    }
    let own = d.capture_comms().filter(|c| main.as_ref() != Some(c) && !devices::is_cable(&capture, c)).unwrap_or_default();
    if let Err(e) = cable::change(deckd_toml, |v| v.communications = own) {
        tracing::warn!("voice changer: settings not written: {e:#}");
    }
}

/// Windows is ending the session. With the voice changer switched off the microphone is the user's business.
pub fn end_of_session() {
    if deckd_toml().is_some_and(|p| crate::config::load(&p).voice.enabled) {
        restore_windows_default();
    }
}

fn deckd_toml() -> Option<std::path::PathBuf> {
    Some(std::path::Path::new(&std::env::var("APPDATA").ok()?).join(r"deckd\deckd.toml"))
}

/// `restore_default` with the real devices and settings.
pub fn restore_windows_default() {
    if let Some(path) = deckd_toml() {
        restore_default(&devices::WinDevices, &path);
    }
}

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
    /// The user's own mod at this place of `library::get()`.
    Custom(u8),
}

impl Mod {
    pub const ALL: [Mod; 10] = [Mod::Demon, Mod::Chipmunk, Mod::High, Mod::Robot, Mod::Vocoder, Mod::Alien, Mod::Megaphone, Mod::Underwater, Mod::Stadium, Mod::Echo];

    fn texts(self) -> (&'static str, &'static str) {
        match self {
            Mod::Custom(_) => ("", ""),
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

    pub fn id(self) -> std::borrow::Cow<'static, str> {
        match self {
            Mod::Custom(i) => library::get().mods.get(i as usize).map(|m| m.id.clone()).unwrap_or_default().into(),
            built_in => built_in.texts().0.into(),
        }
    }

    pub fn name(self) -> std::borrow::Cow<'static, str> {
        match self {
            Mod::Custom(i) => library::get().mods.get(i as usize).map(|m| m.name.clone()).unwrap_or_default().into(),
            built_in => built_in.texts().1.into(),
        }
    }

    pub fn from_id(id: &str) -> Option<Mod> {
        Mod::ALL.into_iter().find(|m| m.id() == id).or_else(|| {
            let at = library::get().mods.iter().position(|m| m.id == id)?;
            u8::try_from(at).ok().map(Mod::Custom)
        })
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
    fn end_of_session_gives_the_default_back() {
        use devices::tests::{Fake, CABLE_OUT, MIC};
        let path = std::env::temp_dir().join(format!("deckd-voice-end-{}.toml", std::process::id()));
        let mut c = crate::config::Config::default();
        c.voice.microphone = MIC.0.into();
        c.save(&path).unwrap();
        let fake = Fake::with(CABLE_OUT.0);
        restore_default(&fake, &path);
        assert_eq!(*fake.default.lock().unwrap(), MIC.0);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn ids_name_every_mod_once() {
        for m in Mod::ALL {
            assert_eq!(Mod::from_id(&m.id()), Some(m));
        }
        assert_eq!(Mod::from_id("normal"), None);
    }
}
