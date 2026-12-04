//! Voice changer: the microphone through one effect into a virtual cable.
#![allow(dead_code)] // until the engine uses it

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_name_every_mod_once() {
        for m in Mod::ALL {
            assert_eq!(Mod::from_id(m.id()), Some(m));
        }
        assert_eq!(Mod::from_id("normal"), None);
    }
}
