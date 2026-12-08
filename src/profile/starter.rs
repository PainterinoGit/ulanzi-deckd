//! The profile a new user starts with: layout, icons and sounds built into deckd (`assets/default-profile`).
use super::own::{rename_patiently, DIR, FILE};
use anyhow::Context;
use std::path::Path;

/// Writes the default profile when there is neither a deckd profile nor Ulanzi Studio; false = left alone.
pub fn write(deckd_dir: &Path, ulanzi_root: &Path) -> anyhow::Result<bool> {
    let target = deckd_dir.join(DIR);
    if target.exists() || ulanzi_root.exists() {
        return Ok(false);
    }
    // Built beside the target and renamed, so a half written profile is never read.
    let tmp = deckd_dir.join(format!("{DIR}.tmp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let done = build(deckd_dir, &tmp)
        .and_then(|()| rename_patiently(&tmp, &target).with_context(|| format!("cannot create {}", target.display())));
    if done.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    done.map(|()| true)
}

fn build(deckd_dir: &Path, tmp: &Path) -> anyhow::Result<()> {
    let sounds = deckd_dir.join("sounds");
    // JSON-escaped, without the quotes: the folder name is put inside a string of the template.
    let escaped = serde_json::to_string(&sounds.to_string_lossy().replace('\\', "/"))?;
    for (name, bytes) in FILES {
        let path = match name.strip_prefix("sounds/") {
            Some(file) => sounds.join(file),
            None => tmp.join(name),
        };
        std::fs::create_dir_all(path.parent().context("no parent folder")?)?;
        if *name == FILE {
            let text = std::str::from_utf8(bytes)?.replace("{sounds}", &escaped[1..escaped.len() - 1]);
            std::fs::write(&path, text)?;
        } else if !name.starts_with("sounds/") {
            std::fs::write(&path, bytes)?;
        } else if !path.exists() {
            // A sound that is there is kept, so it must never be there half written.
            let part = path.with_extension("part");
            std::fs::write(&part, bytes)?;
            rename_patiently(&part, &path)?;
        }
    }
    Ok(())
}

const FILES: &[(&str, &[u8])] = &[
    ("profile.json", include_bytes!("../../assets/default-profile/profile.json")),
    ("icons/apps-browser.svg", include_bytes!("../../assets/default-profile/icons/apps-browser.svg")),
    ("icons/apps-calculator.svg", include_bytes!("../../assets/default-profile/icons/apps-calculator.svg")),
    ("icons/apps-explorer.svg", include_bytes!("../../assets/default-profile/icons/apps-explorer.svg")),
    ("icons/apps-notepad.svg", include_bytes!("../../assets/default-profile/icons/apps-notepad.svg")),
    ("icons/apps-paint.svg", include_bytes!("../../assets/default-profile/icons/apps-paint.svg")),
    ("icons/apps-settings.svg", include_bytes!("../../assets/default-profile/icons/apps-settings.svg")),
    ("icons/apps-tasks.svg", include_bytes!("../../assets/default-profile/icons/apps-tasks.svg")),
    ("icons/apps-window.svg", include_bytes!("../../assets/default-profile/icons/apps-window.svg")),
    ("icons/discord-camera-off.svg", include_bytes!("../../assets/default-profile/icons/discord-camera-off.svg")),
    ("icons/discord-camera-on.svg", include_bytes!("../../assets/default-profile/icons/discord-camera-on.svg")),
    ("icons/discord-deafen-off.svg", include_bytes!("../../assets/default-profile/icons/discord-deafen-off.svg")),
    ("icons/discord-deafen-on.svg", include_bytes!("../../assets/default-profile/icons/discord-deafen-on.svg")),
    ("icons/discord-device.svg", include_bytes!("../../assets/default-profile/icons/discord-device.svg")),
    ("icons/discord-mode-off.svg", include_bytes!("../../assets/default-profile/icons/discord-mode-off.svg")),
    ("icons/discord-mode-on.svg", include_bytes!("../../assets/default-profile/icons/discord-mode-on.svg")),
    ("icons/discord-mute-off.svg", include_bytes!("../../assets/default-profile/icons/discord-mute-off.svg")),
    ("icons/discord-mute-on.svg", include_bytes!("../../assets/default-profile/icons/discord-mute-on.svg")),
    ("icons/discord-open.svg", include_bytes!("../../assets/default-profile/icons/discord-open.svg")),
    ("icons/discord-pings-off.svg", include_bytes!("../../assets/default-profile/icons/discord-pings-off.svg")),
    ("icons/discord-pings-on.svg", include_bytes!("../../assets/default-profile/icons/discord-pings-on.svg")),
    ("icons/discord-ptt-off.svg", include_bytes!("../../assets/default-profile/icons/discord-ptt-off.svg")),
    ("icons/discord-ptt-on.svg", include_bytes!("../../assets/default-profile/icons/discord-ptt-on.svg")),
    ("icons/discord-screen-off.svg", include_bytes!("../../assets/default-profile/icons/discord-screen-off.svg")),
    ("icons/discord-screen-on.svg", include_bytes!("../../assets/default-profile/icons/discord-screen-on.svg")),
    ("icons/discord-stats.svg", include_bytes!("../../assets/default-profile/icons/discord-stats.svg")),
    ("icons/discord-volume.svg", include_bytes!("../../assets/default-profile/icons/discord-volume.svg")),
    ("icons/folder-ai.svg", include_bytes!("../../assets/default-profile/icons/folder-ai.svg")),
    ("icons/folder-apps.svg", include_bytes!("../../assets/default-profile/icons/folder-apps.svg")),
    ("icons/folder-discord.svg", include_bytes!("../../assets/default-profile/icons/folder-discord.svg")),
    ("icons/folder-more-sounds.svg", include_bytes!("../../assets/default-profile/icons/folder-more-sounds.svg")),
    ("icons/folder-more-voices.svg", include_bytes!("../../assets/default-profile/icons/folder-more-voices.svg")),
    ("icons/folder-sounds.svg", include_bytes!("../../assets/default-profile/icons/folder-sounds.svg")),
    ("icons/folder-stream.svg", include_bytes!("../../assets/default-profile/icons/folder-stream.svg")),
    ("icons/folder-system.svg", include_bytes!("../../assets/default-profile/icons/folder-system.svg")),
    ("icons/folder-voice.svg", include_bytes!("../../assets/default-profile/icons/folder-voice.svg")),
    ("icons/nav-back.svg", include_bytes!("../../assets/default-profile/icons/nav-back.svg")),
    ("icons/obs-chapter.svg", include_bytes!("../../assets/default-profile/icons/obs-chapter.svg")),
    ("icons/obs-clip-off.svg", include_bytes!("../../assets/default-profile/icons/obs-clip-off.svg")),
    ("icons/obs-clip-on.svg", include_bytes!("../../assets/default-profile/icons/obs-clip-on.svg")),
    ("icons/obs-open.svg", include_bytes!("../../assets/default-profile/icons/obs-open.svg")),
    ("icons/obs-pause-off.svg", include_bytes!("../../assets/default-profile/icons/obs-pause-off.svg")),
    ("icons/obs-pause-on.svg", include_bytes!("../../assets/default-profile/icons/obs-pause-on.svg")),
    ("icons/obs-record-off.svg", include_bytes!("../../assets/default-profile/icons/obs-record-off.svg")),
    ("icons/obs-record-on.svg", include_bytes!("../../assets/default-profile/icons/obs-record-on.svg")),
    ("icons/obs-scene.svg", include_bytes!("../../assets/default-profile/icons/obs-scene.svg")),
    ("icons/obs-stream-off.svg", include_bytes!("../../assets/default-profile/icons/obs-stream-off.svg")),
    ("icons/obs-stream-on.svg", include_bytes!("../../assets/default-profile/icons/obs-stream-on.svg")),
    ("icons/sound-8bit.svg", include_bytes!("../../assets/default-profile/icons/sound-8bit.svg")),
    ("icons/sound-erfolg.svg", include_bytes!("../../assets/default-profile/icons/sound-erfolg.svg")),
    ("icons/sound-fehler.svg", include_bytes!("../../assets/default-profile/icons/sound-fehler.svg")),
    ("icons/sound-pizzicato.svg", include_bytes!("../../assets/default-profile/icons/sound-pizzicato.svg")),
    ("icons/sound-plopp.svg", include_bytes!("../../assets/default-profile/icons/sound-plopp.svg")),
    ("icons/sound-saxofon.svg", include_bytes!("../../assets/default-profile/icons/sound-saxofon.svg")),
    ("icons/sound-stop.svg", include_bytes!("../../assets/default-profile/icons/sound-stop.svg")),
    ("icons/sound-treffer.svg", include_bytes!("../../assets/default-profile/icons/sound-treffer.svg")),
    ("icons/sound-tusch.svg", include_bytes!("../../assets/default-profile/icons/sound-tusch.svg")),
    ("icons/system-clipboard.svg", include_bytes!("../../assets/default-profile/icons/system-clipboard.svg")),
    ("icons/system-desktop.svg", include_bytes!("../../assets/default-profile/icons/system-desktop.svg")),
    ("icons/system-explorer.svg", include_bytes!("../../assets/default-profile/icons/system-explorer.svg")),
    ("icons/system-headphones.svg", include_bytes!("../../assets/default-profile/icons/system-headphones.svg")),
    ("icons/system-lock.svg", include_bytes!("../../assets/default-profile/icons/system-lock.svg")),
    ("icons/system-play.svg", include_bytes!("../../assets/default-profile/icons/system-play.svg")),
    ("icons/system-screenshot.svg", include_bytes!("../../assets/default-profile/icons/system-screenshot.svg")),
    ("icons/system-settings.svg", include_bytes!("../../assets/default-profile/icons/system-settings.svg")),
    ("icons/system-speakers.svg", include_bytes!("../../assets/default-profile/icons/system-speakers.svg")),
    ("icons/system-volume-down.svg", include_bytes!("../../assets/default-profile/icons/system-volume-down.svg")),
    ("icons/system-volume-up.svg", include_bytes!("../../assets/default-profile/icons/system-volume-up.svg")),
    ("sounds/8bit.ogg", include_bytes!("../../assets/default-profile/sounds/8bit.ogg")),
    ("sounds/erfolg.ogg", include_bytes!("../../assets/default-profile/sounds/erfolg.ogg")),
    ("sounds/fehler.ogg", include_bytes!("../../assets/default-profile/sounds/fehler.ogg")),
    ("sounds/pizzicato.ogg", include_bytes!("../../assets/default-profile/sounds/pizzicato.ogg")),
    ("sounds/plopp.ogg", include_bytes!("../../assets/default-profile/sounds/plopp.ogg")),
    ("sounds/saxofon.ogg", include_bytes!("../../assets/default-profile/sounds/saxofon.ogg")),
    ("sounds/treffer.ogg", include_bytes!("../../assets/default-profile/sounds/treffer.ogg")),
    ("sounds/tusch.ogg", include_bytes!("../../assets/default-profile/sounds/tusch.ogg")),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("deckd-starter-{name}-{} ä b", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn writes_a_loadable_default() {
        let d = temp("new");
        assert!(write(&d, &d.join("no-ulanzi")).unwrap());
        let p = crate::profile::own::load(&d.join(DIR)).unwrap();
        assert_eq!((p.pages.len(), p.screen.clock_folder.as_str()), (10, "Dashboard"));
        for k in p.pages.values().flat_map(|pg| pg.keys.values()) {
            assert!(crate::catalog::catalog().iter().any(|a| a.id == k.action), "{}", k.action);
            assert!(k.icons.iter().all(|i| i.is_file()), "{} {:?}", k.title, k.icons);
            if k.action.ends_with("sound.play") {
                assert!(Path::new(k.param["Path"].as_str().unwrap()).is_file(), "{}", k.param);
            }
            if k.action.ends_with("page.folder") {
                assert!(p.pages.contains_key(k.param["ProfileUUID"].as_str().unwrap()), "{}", k.title);
            }
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn keeps_an_existing_profile_folder() {
        let d = temp("own");
        std::fs::create_dir_all(d.join(DIR)).unwrap();
        std::fs::write(d.join(DIR).join(FILE), "broken").unwrap();
        assert!(!write(&d, &d.join("no-ulanzi")).unwrap());
        assert_eq!(std::fs::read(d.join(DIR).join(FILE)).unwrap(), b"broken");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_failed_attempt_leaves_nothing_and_the_next_one_works() {
        let d = temp("fail");
        std::fs::write(d.join("sounds"), "in the way").unwrap();
        assert!(write(&d, &d.join("no-ulanzi")).is_err());
        let left: Vec<_> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["sounds"]);
        std::fs::remove_file(d.join("sounds")).unwrap();
        assert!(write(&d, &d.join("no-ulanzi")).unwrap());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn waits_when_ulanzi_is_there() {
        let d = temp("ulanzi");
        std::fs::create_dir_all(d.join("UlanziDeck")).unwrap();
        assert!(!write(&d, &d.join("UlanziDeck")).unwrap());
        assert!(!d.join(DIR).exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn all_assets_are_embedded_and_nothing_personal() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/default-profile");
        let embedded = |name: String| assert!(FILES.iter().any(|(f, _)| *f == name), "{name} not embedded");
        for dir in ["icons", "sounds"] {
            for e in std::fs::read_dir(root.join(dir)).unwrap() {
                embedded(format!("{dir}/{}", e.unwrap().file_name().to_string_lossy()));
            }
        }
        let template = std::fs::read_to_string(root.join(FILE)).unwrap();
        assert!(!template.contains(":/Users") && !template.contains("Users\\"));
    }
}
