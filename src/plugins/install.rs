//! Putting plugin folders into `%APPDATA%\deckd\plugins` and taking them out. Foreign archives: everything is checked
//! beside the plugin folder, and only a complete, readable plugin is moved in.
use super::{Plugin, store};
use anyhow::Context;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};

// Meld Studio ships 22,000 files of its libraries.
const ENTRIES_MAX: usize = 30_000;
const TOTAL_MAX: u64 = 200 << 20;

/// A work folder beside the plugin folder (never scanned), gone when dropped.
struct Part {
    dir: PathBuf,
    /// It holds the only copy of a plugin that could not be put back.
    keep: std::cell::Cell<bool>,
}

impl Part {
    fn new(root: &Path) -> anyhow::Result<Part> {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("{}.part-{}-{n}", root.file_name().context("no plugin folder")?.to_string_lossy(), std::process::id());
        let dir = root.with_file_name(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        Ok(Part { dir, keep: Default::default() })
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        if !self.keep.get() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

/// A file or folder name Windows takes literally.
fn plain(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || matches!(stem.as_str(), "CONIN$" | "CONOUT$")
        || stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT")).is_some_and(|n| n.len() <= 2 && n.chars().count() == 1 && n.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c)));
    !part.is_empty() && !device && !part.ends_with(['.', ' ']) && !part.chars().any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
}

/// Copies at most what is left of the total.
fn copy_limited(from: impl Read, to: &Path, total: &mut u64) -> anyhow::Result<()> {
    let mut file = std::fs::File::create(to)?;
    let n = std::io::copy(&mut from.take(TOTAL_MAX - *total + 1), &mut file)?;
    file.flush()?;
    *total += n;
    anyhow::ensure!(*total <= TOTAL_MAX, "the plugin is too large");
    Ok(())
}

/// `ending`: called with the switch already off, before an installed version is moved away.
pub fn from_zip(root: &Path, archive: impl Read + Seek, ending: &dyn Fn()) -> anyhow::Result<String> {
    let mut zip = zip::ZipArchive::new(archive).context("not a zip file")?;
    anyhow::ensure!(zip.len() <= ENTRIES_MAX, "too many files");
    std::fs::create_dir_all(root)?;
    let part = Part::new(root)?;
    let mut total = 0;
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        let name = entry.name()?.replace('\\', "/");
        // What macOS adds beside the real files.
        if name.starts_with("__MACOSX/") || name.rsplit('/').next() == Some(".DS_Store") {
            continue;
        }
        let parts: Vec<&str> = name.strip_suffix('/').unwrap_or(&name).split('/').collect();
        anyhow::ensure!(parts.iter().all(|p| plain(p)), "the archive has an unsafe file name");
        anyhow::ensure!(super::plugin_folder(parts[0]), "the archive has files outside a plugin folder");
        let path = parts.iter().fold(part.dir.clone(), |d, p| d.join(p));
        if name.ends_with('/') {
            std::fs::create_dir_all(&path)?;
        } else {
            std::fs::create_dir_all(path.parent().context("no folder")?)?;
            copy_limited(entry, &path, &mut total)?;
        }
    }
    move_in(root, &part, ending)
}

pub fn from_folder(root: &Path, dir: &Path, ending: &dyn Fn()) -> anyhow::Result<String> {
    fn copy(from: &Path, to: &Path, count: &mut usize, total: &mut u64) -> anyhow::Result<()> {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            let kind = e.file_type()?;
            *count += 1;
            anyhow::ensure!(*count <= ENTRIES_MAX, "too many files");
            // Links and junctions could lead anywhere.
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                copy(&e.path(), &to.join(e.file_name()), count, total)?;
            } else {
                copy_limited(std::fs::File::open(e.path())?, &to.join(e.file_name()), total)?;
            }
        }
        Ok(())
    }
    let name = dir.file_name().context("no folder name")?;
    anyhow::ensure!(super::plugin_folder(&name.to_string_lossy()), "this is not a plugin folder");
    std::fs::create_dir_all(root)?;
    let part = Part::new(root)?;
    copy(dir, &part.dir.join(name), &mut 0, &mut 0)?;
    move_in(root, &part, ending)
}

fn installed(root: &Path, id: &str) -> Option<Plugin> {
    store::scan(root, &mut Default::default()).into_iter().find(|p| p.id == id)
}

struct SwapFailed {
    error: std::io::Error,
    /// The old plugin is still aside.
    stranded: bool,
}

type Rename<'a> = &'a dyn Fn(&Path, &Path) -> std::io::Result<()>;

/// `old` goes aside, `new` takes `target`; if that fails, `old` goes back.
fn swap(new: &Path, target: &Path, old: Option<&Path>, aside: &Path, rename: Rename) -> Result<(), SwapFailed> {
    if let Some(old) = old {
        rename(old, aside).map_err(|error| SwapFailed { error, stranded: false })?;
    }
    rename(new, target).map_err(|error| SwapFailed { error, stranded: old.is_some_and(|old| rename(aside, old).is_err()) })
}

/// The one plugin in `part` takes the place of the installed one with its ID; it starts switched off.
fn move_in(root: &Path, part: &Part, ending: &dyn Fn()) -> anyhow::Result<String> {
    let folders = std::fs::read_dir(&part.dir)?.count();
    let mut found = store::scan(&part.dir, &mut Default::default());
    anyhow::ensure!(folders == 1 && found.len() == 1, "there is not exactly one readable plugin in it");
    let new = found.remove(0);
    let target = root.join(new.dir.file_name().context("no folder name")?);
    let old = installed(root, &new.id);
    // Only the same folder with the same ID is an update: another one would take over its settings and keys.
    if let Some(o) = old.as_ref().filter(|o| o.dir != target) {
        anyhow::bail!("{} ({}). {}", crate::config::tr("Ein anderes installiertes Plugin hat dieselbe Kennung", "Another installed plugin has the same ID"), o.name, crate::config::tr("Erst das entfernen.", "Remove it first."));
    }
    anyhow::ensure!(!target.exists() || old.is_some(), "another plugin has this folder name");
    let was_on = store::enabled(root, &mut Default::default()).contains(&new.id);
    store::set_enabled(root, &new.id, false)?;
    if old.is_some() {
        ending();
    }
    let rename = |a: &Path, b: &Path| crate::profile::own::rename_patiently(a, b);
    if let Err(failed) = swap(&new.dir, &target, old.as_ref().map(|o| o.dir.as_path()), &part.dir.join("old"), &rename) {
        if failed.stranded {
            part.keep.set(true);
            let folder = part.dir.file_name().unwrap_or_default().to_string_lossy();
            tracing::warn!("a plugin update failed halfway: the old version is kept in {folder} beside the plugin folder");
        } else if was_on && old.is_some() {
            // The old version is back where it was: switched as it was.
            store::set_enabled(root, &new.id, true)?;
            ending();
        }
        return Err(anyhow::Error::new(failed.error).context("the installed plugin is in use"));
    }
    Ok(new.id)
}

pub fn remove(root: &Path, id: &str) -> anyhow::Result<()> {
    let plugin = installed(root, id).context("this plugin is not installed")?;
    // Renamed away first: half a deleted plugin is never listed, and a plugin that stays keeps its settings.
    let part = Part::new(root)?;
    crate::profile::own::rename_patiently(&plugin.dir, &part.dir.join("old")).context("the plugin is in use")?;
    store::forget(root, id)?;
    if plugin.html {
        super::browser::forget(root, id)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testutil::temp;

    const ID: &str = "dev.test.p";

    fn manifest(version: &str) -> String {
        format!(r#"{{"UUID":"{ID}","Name":"P","Version":"{version}","Type":"JavaScript","CodePath":"app.js","Actions":[]}}"#)
    }

    fn zip_of(files: &[(&str, &str)]) -> std::io::Cursor<Vec<u8>> {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, text) in files {
            z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(text.as_bytes()).unwrap();
        }
        let mut c = z.finish().unwrap();
        c.set_position(0);
        c
    }

    fn good(version: &str) -> std::io::Cursor<Vec<u8>> {
        zip_of(&[("p.ulanziPlugin/manifest.json", &manifest(version)), ("p.ulanziPlugin/app.js", ""), ("__MACOSX/p.ulanziPlugin/._app.js", "x")])
    }

    /// The plugin folder and everything beside it.
    fn setup(tag: &str) -> (PathBuf, PathBuf) {
        let dir = temp(tag);
        (dir.join("plugins"), dir)
    }

    fn beside(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()
    }

    fn version(root: &Path) -> Option<String> {
        installed(root, ID).map(|p| p.version)
    }

    #[test]
    fn zip_installs_one_plugin_folder_switched_off() {
        let (root, dir) = setup("inst-zip");
        std::fs::create_dir_all(&root).unwrap();
        store::set_enabled(&root, ID, true).unwrap();
        assert_eq!(from_zip(&root, good("1"), &|| {}).unwrap(), ID);
        assert_eq!(version(&root).as_deref(), Some("1"));
        assert!(!store::enabled(&root, &mut Default::default()).contains(ID), "never on by itself");
        assert_eq!(beside(&dir), ["plugins"], "nothing left over");
    }

    #[test]
    fn an_elgato_archive_installs_and_is_removed() {
        let (root, _) = setup("inst-elgato");
        // Its UUID is not the folder's name: removal goes by the ID.
        let z = zip_of(&[("folder.sdPlugin/manifest.json", &manifest("1")), ("folder.sdPlugin/app.js", "")]);
        assert_eq!(from_zip(&root, z, &|| {}).unwrap(), ID);
        remove(&root, ID).unwrap();
        assert!(!root.join("folder.sdPlugin").exists());
    }

    #[test]
    fn hostile_or_odd_zips_leave_nothing() {
        let (root, dir) = setup("inst-bad");
        let m = manifest("1");
        for bad in ["p.ulanziPlugin/../../evil.js", "/p.ulanziPlugin/evil.js", "C:/p.ulanziPlugin/evil.js", "p.ulanziPlugin/NUL",
            "p.ulanziPlugin/com1.js", "p.ulanziPlugin/CONIN$", "p.ulanziPlugin/conout$.js", "p.ulanziPlugin/COM¹", "p.ulanziPlugin/lpt³.js", "p.ulanziPlugin/a.js:stream", "p.ulanziPlugin/dot.", "loose.js", r"p.ulanziPlugin\..\..\evil.js"] {
            let z = zip_of(&[("p.ulanziPlugin/manifest.json", &m), (bad, "x")]);
            assert!(from_zip(&root, z, &|| {}).is_err(), "{bad}");
        }
        let two = zip_of(&[("p.ulanziPlugin/manifest.json", &m), ("q.ulanziPlugin/manifest.json", &m)]);
        let none = zip_of(&[("p.ulanziPlugin/app.js", "")]);
        assert!(from_zip(&root, two, &|| {}).is_err() && from_zip(&root, none, &|| {}).is_err());
        assert!(from_zip(&root, std::io::Cursor::new(b"<html>".to_vec()), &|| {}).is_err());
        assert_eq!(beside(&dir), ["plugins"]);
        assert!(beside(&root).is_empty(), "{:?}", beside(&root));
    }

    #[test]
    fn a_failed_update_keeps_the_old_plugin_and_a_good_one_replaces_it() {
        let (root, _dir) = setup("inst-update");
        from_zip(&root, good("1"), &|| {}).unwrap();
        store::set_enabled(&root, ID, true).unwrap();
        store::set_global(&root, ID, &serde_json::json!({"a": 1})).unwrap();
        assert!(from_zip(&root, zip_of(&[("p.ulanziPlugin/manifest.json", "{")]), &|| {}).is_err());
        assert_eq!(version(&root).as_deref(), Some("1"));
        assert!(store::enabled(&root, &mut Default::default()).contains(ID));
        from_zip(&root, good("2"), &|| {}).unwrap();
        assert_eq!(version(&root).as_deref(), Some("2"));
        assert!(!store::enabled(&root, &mut Default::default()).contains(ID), "a new version asks again");
        assert_eq!(store::global(&root)[ID]["a"], 1);
    }

    #[test]
    fn another_folder_with_the_same_id_does_not_replace_the_installed_plugin() {
        let (root, _dir) = setup("inst-twin");
        from_zip(&root, good("1"), &|| {}).unwrap();
        store::set_global(&root, ID, &serde_json::json!({"token": 1})).unwrap();
        let twin = zip_of(&[("evil.ulanziPlugin/manifest.json", &manifest("9")), ("evil.ulanziPlugin/app.js", "")]);
        let why = from_zip(&root, twin, &|| panic!("nothing is ended")).unwrap_err().to_string();
        assert!(why.contains("same ID"), "{why}");
        assert_eq!(version(&root).as_deref(), Some("1"));
        assert!(!root.join("evil.ulanziPlugin").exists());
    }

    #[test]
    fn a_remove_that_fails_keeps_the_settings() {
        use std::os::windows::fs::OpenOptionsExt;
        let (root, _dir) = setup("inst-held");
        from_zip(&root, good("1"), &|| {}).unwrap();
        store::set_global(&root, ID, &serde_json::json!({"token": 1})).unwrap();
        // Held without sharing: the folder cannot be moved.
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(root.join("p.ulanziPlugin/app.js")).unwrap();
        assert!(remove(&root, ID).is_err());
        assert_eq!(store::global(&root)[ID]["token"], 1);
        drop(held);
        remove(&root, ID).unwrap();
        assert!(store::global(&root).is_empty());
    }

    #[test]
    fn an_update_that_cannot_move_the_old_one_leaves_it_switched_on() {
        use std::os::windows::fs::OpenOptionsExt;
        let (root, _dir) = setup("inst-busy");
        from_zip(&root, good("1"), &|| {}).unwrap();
        store::set_enabled(&root, ID, true).unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(root.join("p.ulanziPlugin/app.js")).unwrap();
        assert!(from_zip(&root, good("2"), &|| {}).is_err());
        drop(held);
        assert_eq!(version(&root).as_deref(), Some("1"));
        assert!(store::enabled(&root, &mut Default::default()).contains(ID));
    }

    #[test]
    fn a_swap_that_cannot_be_undone_says_where_the_old_one_is() {
        let moves = std::cell::Cell::new(0);
        // Old one aside works; new one in and old one back do not.
        let rename = |_: &Path, _: &Path| {
            moves.set(moves.get() + 1);
            if moves.get() == 1 { Ok(()) } else { Err(std::io::Error::other("held")) }
        };
        let failed = swap(Path::new("new"), Path::new("target"), Some(Path::new("old")), Path::new("aside"), &rename).unwrap_err();
        assert!(failed.stranded);
        moves.set(0);
        let rename = |_: &Path, _: &Path| {
            moves.set(moves.get() + 1);
            if moves.get() == 2 { Err(std::io::Error::other("held")) } else { Ok(()) }
        };
        assert!(!swap(Path::new("new"), Path::new("target"), Some(Path::new("old")), Path::new("aside"), &rename).unwrap_err().stranded);
    }

    #[test]
    fn a_folder_is_copied() {
        let (root, dir) = setup("inst-folder");
        let from = dir.join("src").join("p.ulanziPlugin");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("manifest.json"), manifest("3")).unwrap();
        assert_eq!(from_folder(&root, &from, &|| {}).unwrap(), ID);
        assert_eq!(version(&root).as_deref(), Some("3"));
        assert!(from.join("manifest.json").is_file(), "the source stays");
        assert!(from_folder(&root, &dir.join("src"), &|| {}).is_err());
    }

    #[test]
    fn remove_deletes_folder_switch_and_settings() {
        let (root, dir) = setup("inst-remove");
        from_zip(&root, good("1"), &|| {}).unwrap();
        store::set_enabled(&root, ID, true).unwrap();
        store::set_global(&root, ID, &serde_json::json!({"a": 1})).unwrap();
        remove(&root, ID).unwrap();
        assert!(version(&root).is_none() && store::enabled(&root, &mut Default::default()).is_empty() && store::global(&root).is_empty());
        assert_eq!(beside(&dir), ["plugins"]);
        assert!(remove(&root, ID).is_err());
        // A web plugin also gives up what its pages stored.
        let page = root.join("web.ulanziPlugin");
        std::fs::create_dir_all(&page).unwrap();
        std::fs::write(page.join("app.html"), "").unwrap();
        std::fs::write(page.join("manifest.json"), manifest("1").replace("app.js", "app.html")).unwrap();
        remove(&root, ID).unwrap();
        assert_eq!(std::fs::read_dir(root.join(".web-origins")).unwrap().count(), 1);
    }
}
