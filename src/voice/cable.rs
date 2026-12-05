//! VB-CABLE is installed by the user, never by deckd (deckd starts nothing as administrator). deckd notices the cable,
//! sets it up and gives Windows back the default devices the installer takes.

use super::devices::{find_cable, is_cable, restore_role, Cable, Devices};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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
    let one = |list: Vec<(String, String)>, main, comms, wanted: &Option<String>, wanted_comms: &Option<String>| {
        // A device that is gone cannot come back, and trying again and again would only fill the log.
        if let Some(wanted) = wanted.as_ref().filter(|w| list.iter().any(|(id, _)| id == *w)) {
            restore_role(d, &list, main, comms, wanted, wanted_comms.as_deref().unwrap_or_default());
        }
    };
    one(d.render(), d.default_render(), d.render_comms(), &before.playback, &before.playback_comms);
    one(d.capture(), d.default_capture(), d.capture_comms(), &before.recording, &before.recording_comms);
}

/// Both ends of the cable at full volume.
pub fn configure(d: &dyn Devices, cable: &Cable) {
    for end in [&cable.input, &cable.output] {
        if let Err(e) = d.set_volume(end, 1.0) {
            tracing::warn!("voice changer: cable volume not set: {}", e.to_string().replace(end.as_str(), "<device>"));
        }
    }
}

/// Windows hands a new cable its default roles one after another, also after the installer has ended: so long the
/// defaults are watched before the written-down ones are forgotten.
const CALM: Duration = Duration::from_secs(60);

/// One look while defaults are written down: with the cable there, gives them back; once it has been there for
/// `calm` (since `seen`), forgets them. True when nothing is left to do.
pub fn repair(d: &dyn Devices, config: &Path, seen: &mut Option<Instant>, calm: Duration) -> bool {
    let c = crate::config::load(config).voice;
    if c.playback_before.is_empty() {
        *seen = None;
        return true;
    }
    let Some(cable) = find_cable(d) else {
        *seen = None;
        return false;
    };
    let first = seen.is_none();
    let since = *seen.get_or_insert_with(Instant::now);
    let some = |s: String| (!s.is_empty()).then_some(s);
    // With the voice changer on, the default microphone is its business.
    let recording = some(c.microphone).filter(|_| !c.enabled);
    restore(d, &Defaults { playback: Some(c.playback_before), recording, playback_comms: some(c.playback_communications_before), recording_comms: some(c.communications) });
    if first {
        configure(d, &cable);
        tracing::info!("voice changer: VB-CABLE found and set up");
    }
    if since.elapsed() < calm {
        return false;
    }
    let done = |v: &mut crate::config::VoiceCfg| {
        v.playback_before.clear();
        v.playback_communications_before.clear();
    };
    if let Err(e) = change(config, done) {
        tracing::warn!("voice changer: settings not written: {e:#}");
    }
    *seen = None;
    true
}

/// `repair` for as long as deckd runs: the cable may come at any time, also only after a restart of Windows.
pub fn watch(deckd_toml: PathBuf) {
    std::thread::spawn(move || {
        let mut seen = None;
        loop {
            repair(&super::devices::WinDevices, &deckd_toml, &mut seen, CALM);
            std::thread::sleep(Duration::from_secs(3));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testutil::temp;
    use crate::voice::devices::tests::{Fake, CABLE_IN, CABLE_OUT, MIC};

    const SPEAKER: &str = "{0.0.0.00000000}.{sp}";

    /// One look with no calm time left to wait for.
    fn repaired(d: &dyn Devices, config: &Path) -> bool {
        repair(d, config, &mut None, Duration::ZERO)
    }

    #[test]
    fn a_role_windows_hands_over_late_is_given_back_too() {
        let d = Fake::with(MIC.0);
        let config = temp("cable-later").join("deckd.toml");
        remember(&config, &Defaults::of(&d)).unwrap();
        let mut seen = None;
        let hour = Duration::from_secs(3600);
        // The cable is there while the installer still runs.
        assert!(!repair(&d, &config, &mut seen, hour));
        d.set_comms(CABLE_IN.0).unwrap();
        assert!(!repair(&d, &config, &mut seen, hour));
        assert_eq!(d.playback_comms.lock().unwrap().as_str(), SPEAKER);
        assert_eq!(crate::config::load(&config).voice.playback_before, SPEAKER, "still watching");
        assert!(repair(&d, &config, &mut seen, Duration::ZERO));
        assert_eq!(crate::config::load(&config).voice.playback_before, "");
    }

    #[test]
    fn a_separate_communications_speaker_survives_the_install() {
        const PHONES: (&str, &str) = ("{0.0.0.00000000}.{hp}", "Kopfhörer (USB)");
        let mut d = Fake::with(MIC.0);
        d.render.push(PHONES);
        d.set_comms(PHONES.0).unwrap();
        let config = temp("cable-comms").join("deckd.toml");
        remember(&config, &Defaults::of(&d)).unwrap();
        d.set_default(CABLE_IN.0).unwrap();
        assert!(repaired(&d, &config));
        assert_eq!((d.playback.lock().unwrap().as_str(), d.playback_comms.lock().unwrap().as_str()), (SPEAKER, PHONES.0));
        assert_eq!(crate::config::load(&config).voice.playback_communications_before, "");
    }

    #[test]
    fn configure_sets_cable_volume_and_keeps_the_microphone() {
        let d = Fake::with(MIC.0);
        let config = temp("cable-conf").join("deckd.toml");
        remember(&config, &Defaults::of(&d)).unwrap();
        assert!(repaired(&d, &config));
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
        assert!(repaired(&d, &config));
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
        assert!(repaired(&d, &config));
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
        let mut seen = None;
        assert!((0..10).any(|_| repair(&d, &config, &mut seen, Duration::ZERO)));
        assert_eq!(d.0.playback.lock().unwrap().as_str(), SPEAKER);
    }
}
