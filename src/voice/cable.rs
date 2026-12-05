//! VB-CABLE is installed by the user, never by deckd (deckd starts nothing as administrator). deckd notices the cable,
//! sets it up and gives Windows back the default devices the installer takes.

use super::devices::{find_cable, is_cable, restore_role, Cable, Devices};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) fn change(config: &Path, change: impl FnOnce(&mut crate::config::VoiceCfg)) -> anyhow::Result<()> {
    let mut c = crate::config::load_checked(config).map_err(anyhow::Error::msg)?;
    let before = c.voice.clone();
    change(&mut c.voice);
    if c.voice != before {
        c.save(config)?;
    }
    Ok(())
}

/// The default devices before the cable came; a cable device is not worth remembering.
#[derive(Debug, Clone, Default)]
pub struct Defaults {
    playback: Option<String>,
    recording: Option<String>,
    /// Communications devices that are not the main ones.
    playback_comms: Option<String>,
    recording_comms: Option<String>,
}

impl Defaults {
    pub fn of(d: &dyn Devices) -> Self {
        let (render, capture) = (d.render(), d.capture());
        let real = |list: &[(String, String)], id: Option<String>| id.filter(|id| !is_cable(list, id));
        let playback = real(&render, d.default_render());
        let recording = real(&capture, d.default_capture());
        Defaults {
            playback_comms: real(&render, d.render_comms()).filter(|c| playback.as_ref() != Some(c)),
            recording_comms: real(&capture, d.capture_comms()).filter(|c| recording.as_ref() != Some(c)),
            playback,
            recording,
        }
    }
}

/// Written while there is no cable yet, so a restart of Windows in the middle of the install loses nothing.
pub fn remember(config: &Path, before: &Defaults) -> anyhow::Result<()> {
    change(config, |v| {
        if v.microphone.is_empty() {
            v.microphone = before.recording.clone().unwrap_or_default();
        }
        if let Some(p) = &before.playback {
            v.playback_before = p.clone();
            v.playback_communications_before = before.playback_comms.clone().unwrap_or_default();
        }
        if before.recording.is_some() {
            v.communications = before.recording_comms.clone().unwrap_or_default();
        }
    })
}

/// Gives back the defaults that the cable took.
fn restore(d: &dyn Devices, before: &Defaults) {
    let other = |c: &Option<String>| c.clone().unwrap_or_default();
    if let Some(wanted) = &before.playback {
        restore_role(d, &d.render(), d.default_render(), d.render_comms(), wanted, &other(&before.playback_comms));
    }
    if let Some(wanted) = &before.recording {
        restore_role(d, &d.capture(), d.default_capture(), d.capture_comms(), wanted, &other(&before.recording_comms));
    }
}

/// Both ends of the cable at full volume.
pub fn configure(d: &dyn Devices, cable: &Cable) {
    for end in [&cable.input, &cable.output] {
        if let Err(e) = d.set_volume(end, 1.0) {
            tracing::warn!("voice changer: cable volume not set: {}", e.to_string().replace(end.as_str(), "<device>"));
        }
    }
}

/// The cable is there for the first time: defaults back, volume up. Does nothing without a cable.
fn settle(d: &dyn Devices, config: &Path, before: &Defaults) -> bool {
    let Some(cable) = find_cable(d) else { return false };
    restore(d, before);
    configure(d, &cable);
    let done = |v: &mut crate::config::VoiceCfg| {
        v.playback_before.clear();
        v.playback_communications_before.clear();
    };
    if let Err(e) = change(config, done) {
        tracing::warn!("voice changer: settings not written: {e:#}");
    }
    tracing::info!("voice changer: VB-CABLE found and set up");
    true
}

/// Gives back what was remembered once the cable is there. True when nothing is left to do.
pub fn repair_playback(d: &dyn Devices, config: &Path) -> bool {
    let c = crate::config::load(config).voice;
    if c.playback_before.is_empty() {
        return true;
    }
    let some = |s: String| (!s.is_empty()).then_some(s);
    // With the voice changer on, the default microphone is its business.
    let recording = some(c.microphone).filter(|_| !c.enabled);
    settle(d, config, &Defaults { playback: Some(c.playback_before), recording, playback_comms: some(c.playback_communications_before), recording_comms: some(c.communications) })
}

/// `repair_playback`, again until the cable is there or `tries` are used up.
pub fn repair_until(d: &dyn Devices, config: &Path, tries: u32, pause: Duration) {
    for _ in 0..tries {
        if repair_playback(d, config) {
            return;
        }
        std::thread::sleep(pause);
    }
}

/// At deckd's start: at once, and if the cable is not up yet, for two more minutes in the background.
pub fn repair_at_start(deckd_toml: PathBuf) {
    if !repair_playback(&super::devices::WinDevices, &deckd_toml) {
        std::thread::spawn(move || repair_until(&super::devices::WinDevices, &deckd_toml, 24, Duration::from_secs(5)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testutil::temp;
    use crate::voice::devices::tests::{Fake, CABLE_IN, CABLE_OUT, MIC};

    const SPEAKER: &str = "{0.0.0.00000000}.{sp}";

    #[test]
    fn a_separate_communications_speaker_survives_the_install() {
        const PHONES: (&str, &str) = ("{0.0.0.00000000}.{hp}", "Kopfhörer (USB)");
        let mut d = Fake::with(MIC.0);
        d.render.push(PHONES);
        d.set_comms(PHONES.0).unwrap();
        let config = temp("cable-comms").join("deckd.toml");
        remember(&config, &Defaults::of(&d)).unwrap();
        d.set_default(CABLE_IN.0).unwrap();
        assert!(repair_playback(&d, &config));
        assert_eq!((d.playback.lock().unwrap().as_str(), d.playback_comms.lock().unwrap().as_str()), (SPEAKER, PHONES.0));
        assert_eq!(crate::config::load(&config).voice.playback_communications_before, "");
    }

    #[test]
    fn configure_sets_cable_volume_and_keeps_the_microphone() {
        let d = Fake::with(MIC.0);
        let config = temp("cable-conf").join("deckd.toml");
        assert!(settle(&d, &config, &Defaults::of(&d)));
        assert_eq!(*d.volumes.lock().unwrap(), [(CABLE_IN.0.to_string(), 1.0), (CABLE_OUT.0.to_string(), 1.0)]);
        remember(&config, &Defaults::of(&d)).unwrap();
        assert_eq!(crate::config::load(&config).voice.microphone, MIC.0);
        let mut c = crate::config::load(&config);
        c.voice.microphone = "{chosen}".into();
        c.save(&config).unwrap();
        remember(&config, &Defaults::of(&d)).unwrap();
        assert_eq!(crate::config::load(&config).voice.microphone, "{chosen}");
    }

    #[test]
    fn playback_default_is_restored_after_a_windows_restart() {
        let d = Fake::with(MIC.0);
        d.set_default(CABLE_IN.0).unwrap();
        let config = temp("cable-boot").join("deckd.toml");
        let mut c = crate::config::Config::default();
        c.voice.playback_before = SPEAKER.into();
        c.save(&config).unwrap();
        assert!(repair_playback(&d, &config));
        assert_eq!(d.playback.lock().unwrap().as_str(), SPEAKER);
        assert_eq!(crate::config::load(&config).voice.playback_before, "");
    }

    #[test]
    fn the_recording_default_comes_back_after_a_windows_restart() {
        let config = temp("cable-boot-mic").join("deckd.toml");
        let mut c = crate::config::Config::default();
        (c.voice.playback_before, c.voice.microphone) = (SPEAKER.into(), MIC.0.into());
        c.save(&config).unwrap();
        let d = Fake::with(CABLE_OUT.0);
        assert!(repair_playback(&d, &config));
        assert_eq!(d.default.lock().unwrap().as_str(), MIC.0);
    }

    #[test]
    fn a_cable_that_is_late_after_the_restart_is_repaired_on_a_later_try() {
        struct Late(Fake, std::sync::atomic::AtomicUsize);
        impl Devices for Late {
            fn capture(&self) -> Vec<(String, String)> {
                if self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 3 { Vec::new() } else { self.0.capture() }
            }
            fn render(&self) -> Vec<(String, String)> { self.0.render() }
            fn default_capture(&self) -> Option<String> { self.0.default_capture() }
            fn default_render(&self) -> Option<String> { self.0.default_render() }
            fn set_default(&self, id: &str) -> anyhow::Result<()> { self.0.set_default(id) }
            fn set_volume(&self, id: &str, level: f32) -> anyhow::Result<()> { self.0.set_volume(id, level) }
        }
        let config = temp("cable-late").join("deckd.toml");
        let mut c = crate::config::Config::default();
        c.voice.playback_before = SPEAKER.into();
        c.save(&config).unwrap();
        let d = Late(Fake::with(MIC.0), Default::default());
        d.0.set_default(CABLE_IN.0).unwrap();
        repair_until(&d, &config, 10, Duration::from_millis(1));
        assert_eq!(d.0.playback.lock().unwrap().as_str(), SPEAKER);
    }
}
