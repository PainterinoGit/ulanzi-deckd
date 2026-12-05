//! The audio devices the voice changer needs, and the Windows default microphone.
use crate::config::VoiceCfg;

pub trait Devices: Send {
    /// Active recording devices as (id, name).
    fn capture(&self) -> Vec<(String, String)>;
    /// Active playback devices as (id, name).
    fn render(&self) -> Vec<(String, String)>;
    fn default_capture(&self) -> Option<String>;
    fn default_render(&self) -> Option<String>;
    fn set_default(&self, id: &str) -> anyhow::Result<()>;
    fn capture_comms(&self) -> Option<String> {
        None
    }
    fn render_comms(&self) -> Option<String> {
        None
    }
    /// The communications default alone; `set_default` takes every role.
    fn set_comms(&self, _id: &str) -> anyhow::Result<()> {
        Ok(())
    }
    /// 0.0 to 1.0; also unmutes.
    fn set_volume(&self, id: &str, level: f32) -> anyhow::Result<()>;
}

pub struct WinDevices;

impl Devices for WinDevices {
    fn capture(&self) -> Vec<(String, String)> {
        crate::actions::audio::capture_devices().unwrap_or_default()
    }
    fn render(&self) -> Vec<(String, String)> {
        crate::actions::audio::render_devices().unwrap_or_default()
    }
    fn default_capture(&self) -> Option<String> {
        crate::actions::audio::default_capture_id().ok()
    }
    fn default_render(&self) -> Option<String> {
        crate::actions::audio::default_render_id().ok()
    }
    fn set_default(&self, id: &str) -> anyhow::Result<()> {
        crate::actions::audio::set_default(id)
    }
    fn capture_comms(&self) -> Option<String> {
        crate::actions::audio::comms_capture_id().ok()
    }
    fn render_comms(&self) -> Option<String> {
        crate::actions::audio::comms_render_id().ok()
    }
    fn set_comms(&self, id: &str) -> anyhow::Result<()> {
        crate::actions::audio::set_comms(id)
    }
    fn set_volume(&self, id: &str, level: f32) -> anyhow::Result<()> {
        crate::actions::audio::set_volume(id, level)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cable {
    /// Playback side: deckd plays into it.
    pub input: String,
    /// Recording side: what programs hear as a microphone.
    pub output: String,
}

fn cable_end(list: Vec<(String, String)>, start: &str) -> Option<String> {
    list.into_iter().find(|(_, n)| n.starts_with(start) && n.contains("VB-Audio")).map(|(id, _)| id)
}

pub fn find_cable(d: &dyn Devices) -> Option<Cable> {
    Some(Cable { input: cable_end(d.render(), "CABLE Input")?, output: cable_end(d.capture(), "CABLE Output")? })
}

fn told(done: anyhow::Result<()>, id: &str) {
    if let Err(e) = done {
        // The error names the device id; ids stay out of the log.
        tracing::warn!("voice changer: default device not changed: {}", e.to_string().replace(id, "<device>"));
    }
}

fn set(d: &dyn Devices, id: &str) {
    told(d.set_default(id), id);
}

pub fn is_cable(list: &[(String, String)], id: &str) -> bool {
    list.iter().any(|(i, name)| i == id && name.starts_with("CABLE") && name.contains("VB-Audio"))
}

/// Takes the cable out of one direction's defaults (`list`, `main`, `comms`): `wanted` comes back. `set_default`
/// takes the communications role along, so a device of its own gets it again: the one picked meanwhile, else
/// `wanted_comms` from before.
pub(super) fn restore_role(d: &dyn Devices, list: &[(String, String)], main: Option<String>, comms: Option<String>, wanted: &str, wanted_comms: &str) {
    let cable = |id: &Option<String>| id.as_deref().is_some_and(|id| is_cable(list, id));
    let before = list.iter().any(|(id, _)| id == wanted_comms).then(|| wanted_comms.to_string());
    let (taken, comms_taken) = (cable(&main), cable(&comms));
    if taken {
        set(d, wanted);
    }
    let own = match (taken, comms_taken) {
        (true, true) => before,
        (true, false) => comms,
        (false, true) => Some(before.unwrap_or_else(|| wanted.to_string())),
        (false, false) => None,
    };
    if let Some(id) = own.filter(|id| !taken || id != wanted) {
        told(d.set_comms(&id), &id);
    }
}

/// Makes the cable the default microphone, if there is a cable and the chosen microphone; else gives back.
pub fn take_default(d: &dyn Devices, cfg: &VoiceCfg) {
    let present = d.capture().iter().any(|(id, _)| *id == cfg.microphone);
    match find_cable(d) {
        Some(cable) if present && cable.output != cfg.microphone => {
            if d.default_capture().as_deref() != Some(cable.output.as_str()) {
                set(d, &cable.output);
            }
        }
        _ => give_back_default(d, cfg),
    }
}

/// Back to the chosen microphone, only while the cable is still the default.
pub fn give_back_default(d: &dyn Devices, cfg: &VoiceCfg) {
    let capture = d.capture();
    // Also without the playback side: a half-removed cable must not stay the microphone.
    if !cfg.microphone.is_empty() && !is_cable(&capture, &cfg.microphone) {
        restore_role(d, &capture, d.default_capture(), d.capture_comms(), &cfg.microphone, &cfg.communications);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::Mutex;

    pub const CABLE_IN: (&str, &str) = ("{0.0.0.00000000}.{ci}", "CABLE Input (VB-Audio Virtual Cable)");
    pub const CABLE_OUT: (&str, &str) = ("{0.0.1.00000000}.{co}", "CABLE Output (VB-Audio Virtual Cable)");
    pub const MIC: (&str, &str) = ("{0.0.1.00000000}.{mic}", "Mikrofon (VM70)");

    pub struct Fake {
        pub capture: Vec<(&'static str, &'static str)>,
        pub render: Vec<(&'static str, &'static str)>,
        /// The default recording device.
        pub default: Mutex<String>,
        pub playback: Mutex<String>,
        /// The communications defaults.
        pub comms: Mutex<String>,
        pub playback_comms: Mutex<String>,
        pub volumes: Mutex<Vec<(String, f32)>>,
        pub set: Mutex<Vec<String>>,
    }

    impl Fake {
        pub fn with(default: &str) -> Self {
            Fake {
                capture: vec![MIC, CABLE_OUT],
                render: vec![("{0.0.0.00000000}.{sp}", "Lautsprecher (Realtek)"), CABLE_IN],
                default: Mutex::new(default.into()),
                playback: Mutex::new("{0.0.0.00000000}.{sp}".into()),
                comms: Mutex::new(default.into()),
                playback_comms: Mutex::new("{0.0.0.00000000}.{sp}".into()),
                volumes: Mutex::default(),
                set: Mutex::default(),
            }
        }
    }

    fn owned(a: &[(&str, &str)]) -> Vec<(String, String)> {
        a.iter().map(|(i, n)| (i.to_string(), n.to_string())).collect()
    }

    impl Devices for Fake {
        fn capture(&self) -> Vec<(String, String)> { owned(&self.capture) }
        fn render(&self) -> Vec<(String, String)> { owned(&self.render) }
        fn default_capture(&self) -> Option<String> { Some(self.default.lock().unwrap().clone()) }
        fn default_render(&self) -> Option<String> { Some(self.playback.lock().unwrap().clone()) }
        fn capture_comms(&self) -> Option<String> { Some(self.comms.lock().unwrap().clone()) }
        fn render_comms(&self) -> Option<String> { Some(self.playback_comms.lock().unwrap().clone()) }
        fn set_comms(&self, id: &str) -> anyhow::Result<()> {
            let playback = self.render.iter().any(|(i, _)| *i == id);
            *if playback { &self.playback_comms } else { &self.comms }.lock().unwrap() = id.into();
            Ok(())
        }
        fn set_volume(&self, id: &str, level: f32) -> anyhow::Result<()> {
            self.volumes.lock().unwrap().push((id.into(), level));
            Ok(())
        }
        fn set_default(&self, id: &str) -> anyhow::Result<()> {
            let playback = self.render.iter().any(|(i, _)| *i == id);
            *if playback { &self.playback } else { &self.default }.lock().unwrap() = id.into();
            *if playback { &self.playback_comms } else { &self.comms }.lock().unwrap() = id.into();
            self.set.lock().unwrap().push(id.into());
            Ok(())
        }
    }

    fn cfg(microphone: &str) -> VoiceCfg {
        VoiceCfg { enabled: true, microphone: microphone.into(), ..Default::default() }
    }

    pub const HEADSET: (&str, &str) = ("{0.0.1.00000000}.{head}", "Headset (USB)");

    fn split() -> Fake {
        let mut d = Fake::with(MIC.0);
        d.capture.push(HEADSET);
        d.set_comms(HEADSET.0).unwrap();
        d
    }

    fn noted(d: &Fake, tag: &str) -> VoiceCfg {
        let path = crate::profile::testutil::temp(tag).join("deckd.toml");
        let mut c = crate::config::Config::default();
        c.voice = cfg(MIC.0);
        c.save(&path).unwrap();
        crate::voice::note_communications(d, &path);
        crate::config::load(&path).voice
    }

    #[test]
    fn a_separate_communications_microphone_comes_back() {
        let d = split();
        let c = noted(&d, "voice-comms");
        take_default(&d, &c);
        assert_eq!((d.default.lock().unwrap().as_str(), d.comms.lock().unwrap().as_str()), (CABLE_OUT.0, CABLE_OUT.0));
        give_back_default(&d, &c);
        assert_eq!((d.default.lock().unwrap().as_str(), d.comms.lock().unwrap().as_str()), (MIC.0, HEADSET.0));
    }

    #[test]
    fn a_communications_device_picked_meanwhile_stays() {
        let d = split();
        let c = noted(&Fake::with(MIC.0), "voice-comms-picked");
        assert_eq!(c.communications, "", "no split, nothing to remember");
        take_default(&d, &c);
        d.set_comms(HEADSET.0).unwrap();
        give_back_default(&d, &c);
        assert_eq!((d.default.lock().unwrap().as_str(), d.comms.lock().unwrap().as_str()), (MIC.0, HEADSET.0));
    }

    #[test]
    fn finds_the_cable_by_name() {
        let mut d = Fake::with(MIC.0);
        assert_eq!(find_cable(&d), Some(Cable { input: CABLE_IN.0.into(), output: CABLE_OUT.0.into() }));
        d.render = vec![("x", "CABLE In 16ch (VB-Audio Virtual Cable)"), ("y", "CABLE Input (Some Other)")];
        assert_eq!(find_cable(&d), None);
    }

    #[test]
    fn takes_default_only_with_cable_and_microphone() {
        let d = Fake::with(MIC.0);
        take_default(&d, &cfg(MIC.0));
        assert_eq!(*d.default.lock().unwrap(), CABLE_OUT.0);
        for (mic, cable) in [("{gone}", true), ("", true), (MIC.0, false)] {
            let mut d = Fake::with(MIC.0);
            if !cable {
                d.capture = vec![MIC];
            }
            take_default(&d, &cfg(mic));
            assert!(d.set.lock().unwrap().is_empty(), "{mic} {cable}");
        }
    }

    #[test]
    fn gives_back_only_while_cable_is_default() {
        let d = Fake::with(CABLE_OUT.0);
        give_back_default(&d, &cfg(MIC.0));
        assert_eq!(*d.default.lock().unwrap(), MIC.0);
        let d = Fake::with("{other}");
        give_back_default(&d, &cfg(MIC.0));
        assert!(d.set.lock().unwrap().is_empty(), "a device the user picked stays");
    }

    #[test]
    fn a_missing_cable_returns_a_left_over_default() {
        // The microphone is gone from the list but the cable is still default: nothing to take, give back.
        let d = Fake::with(CABLE_OUT.0);
        take_default(&d, &cfg("{gone}"));
        assert_eq!(*d.set.lock().unwrap(), ["{gone}"]);
    }

    #[test]
    fn cable_is_never_accepted_as_microphone() {
        let d = Fake::with(MIC.0);
        take_default(&d, &cfg(CABLE_OUT.0));
        assert!(d.set.lock().unwrap().is_empty());
        let d = Fake::with(CABLE_OUT.0);
        give_back_default(&d, &cfg(CABLE_OUT.0));
        assert!(d.set.lock().unwrap().is_empty());
    }
}
