//! More than one profile: the one in use lives in `profile/` (what the deck, the editor and the watcher read),
//! the others in `profiles/<id>/`. Switching moves folders; the names are inside the files, so no name is ever a path.

use super::own::{self, ImportReport, rename_patiently, writing};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const SHELF: &str = "profiles";
const NAME_MAX: usize = 60;

#[derive(Debug, PartialEq, serde::Serialize)]
pub struct Entry {
    /// "" for the profile in use.
    pub id: String,
    pub name: String,
}

fn read(dir: &Path) -> anyhow::Result<Value> {
    let text = std::fs::read_to_string(dir.join(own::FILE))?;
    Ok(serde_json::from_str(text.trim_start_matches('\u{feff}'))?)
}

fn name_of(dir: &Path) -> String {
    read(dir).ok().and_then(|v| v["name"].as_str().map(str::to_string)).unwrap_or_default()
}

fn write_name(dir: &Path, name: &str) -> anyhow::Result<()> {
    let mut doc = read(dir)?;
    doc["name"] = name.into();
    let temp = dir.join("profile.json.new");
    std::fs::write(&temp, serde_json::to_string_pretty(&doc)?)?;
    Ok(rename_patiently(&temp, &dir.join(own::FILE))?)
}

/// (number, folder) of the profiles that are not in use.
fn shelved(deckd_dir: &Path) -> Vec<(u32, PathBuf)> {
    let mut all: Vec<_> = std::fs::read_dir(deckd_dir.join(SHELF)).into_iter().flatten().flatten()
        .filter_map(|e| Some((e.file_name().to_str()?.parse().ok()?, e.path())))
        .filter(|(_, p): &(u32, PathBuf)| p.join(own::FILE).is_file())
        .collect();
    all.sort();
    all
}

fn find(deckd_dir: &Path, id: &str) -> anyhow::Result<PathBuf> {
    shelved(deckd_dir).into_iter().find(|(n, _)| n.to_string() == id).map(|(_, p)| p)
        .ok_or_else(|| anyhow::anyhow!("no such profile"))
}

fn free_place(deckd_dir: &Path) -> anyhow::Result<PathBuf> {
    let shelf = deckd_dir.join(SHELF);
    std::fs::create_dir_all(&shelf)?;
    Ok((1u32..).map(|n| shelf.join(n.to_string())).find(|p| !p.exists()).expect("a free number"))
}

/// The one in use first, then the others by name.
pub fn list(deckd_dir: &Path) -> Vec<Entry> {
    let mut rest: Vec<Entry> = shelved(deckd_dir).into_iter().map(|(n, p)| Entry { id: n.to_string(), name: name_of(&p) }).collect();
    rest.sort_by_key(|e| e.name.to_lowercase());
    if super::own_file(deckd_dir).is_file() {
        rest.insert(0, Entry { id: String::new(), name: name_of(&deckd_dir.join(own::DIR)) });
    }
    rest
}

/// A usable name that no other profile has; `except` is the profile that is being renamed.
fn checked_name(deckd_dir: &Path, name: &str, except: Option<&str>) -> anyhow::Result<String> {
    let name = name.trim();
    anyhow::ensure!(!name.is_empty() && name.chars().count() <= NAME_MAX, "a profile name has 1 to {NAME_MAX} characters");
    let taken = list(deckd_dir).iter().any(|e| Some(e.id.as_str()) != except && e.name.to_lowercase() == name.to_lowercase());
    anyhow::ensure!(!taken, "there is already a profile with this name");
    Ok(name.to_string())
}

/// The watcher goes by time and size, and a moved folder keeps both.
fn touch(deckd_dir: &Path) {
    let touched = std::fs::File::options().write(true).open(super::own_file(deckd_dir)).and_then(|f| f.set_modified(SystemTime::now()));
    if let Err(e) = touched {
        tracing::warn!("profile switched but not marked as changed: {e}");
    }
}

pub fn switch(deckd_dir: &Path, id: &str) -> anyhow::Result<()> {
    let _writing = writing();
    let next = find(deckd_dir, id)?;
    let used = deckd_dir.join(own::DIR);
    let away = used.exists().then(|| free_place(deckd_dir)).transpose()?;
    if let Some(away) = &away {
        rename_patiently(&used, away).map_err(|e| anyhow::anyhow!("profile not moved ({e}); close programs that show {}", used.display()))?;
    }
    if let Err(e) = rename_patiently(&next, &used) {
        if let Some(away) = &away {
            rename_patiently(away, &used)?;
        }
        anyhow::bail!("profile not moved into place: {e}");
    }
    touch(deckd_dir);
    Ok(())
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let target = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_dir(&e.path(), &target)?;
        } else {
            std::fs::copy(e.path(), target)?;
        }
    }
    Ok(())
}

/// A copy of the profile in use becomes the one in use; the old one keeps its name and goes to the others.
pub fn add(deckd_dir: &Path, name: &str) -> anyhow::Result<()> {
    let _writing = writing();
    let name = checked_name(deckd_dir, name, None)?;
    let used = deckd_dir.join(own::DIR);
    read(&used)?;
    let keep = free_place(deckd_dir)?;
    // Copied aside first: a half copy must never be listed as a profile.
    let temp = keep.with_extension("tmp");
    let _ = std::fs::remove_dir_all(&temp);
    if let Err(e) = copy_dir(&used, &temp).and_then(|()| rename_patiently(&temp, &keep)) {
        let _ = std::fs::remove_dir_all(&temp);
        return Err(e.into());
    }
    write_name(&used, &name)
}

pub fn rename(deckd_dir: &Path, id: &str, name: &str) -> anyhow::Result<()> {
    let _writing = writing();
    let name = checked_name(deckd_dir, name, Some(id))?;
    let dir = if id.is_empty() { deckd_dir.join(own::DIR) } else { find(deckd_dir, id)? };
    write_name(&dir, &name)
}

/// Only a profile that is not in use. It becomes a backup folder (the newest ones are kept), so it is not lost at once.
pub fn delete(deckd_dir: &Path, id: &str) -> anyhow::Result<()> {
    let _writing = writing();
    let dir = find(deckd_dir, id)?;
    own::to_backup(deckd_dir, &dir)
}

/// Takes the Ulanzi profile over as a new one; the profile in use before goes to the others, unchanged.
pub fn import(ulanzi_root: &Path, deckd_dir: &Path) -> anyhow::Result<ImportReport> {
    let mut report = own::import(ulanzi_root, deckd_dir)?;
    let _writing = writing();
    if let Some(backup) = report.backup.take() {
        let keep = free_place(deckd_dir)?;
        match rename_patiently(&backup, &keep) {
            Ok(()) => report.backup = Some(keep),
            Err(e) => {
                tracing::warn!("previous profile stays in the backup folder: {e}");
                report.backup = Some(backup);
            }
        }
        // Two profiles of the same name could not be told apart.
        let used = deckd_dir.join(own::DIR);
        let name = name_of(&used);
        let free = std::iter::once(name.clone()).chain((2..).map(|n| format!("{name} {n}")))
            .find(|n| list(deckd_dir).iter().all(|e| e.id.is_empty() || e.name.to_lowercase() != n.to_lowercase()))
            .expect("a free name");
        if free != name {
            write_name(&used, &free)?;
        }
    }
    touch(deckd_dir);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("deckd-library-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join(own::DIR).join("icons")).unwrap();
        std::fs::write(d.join(own::DIR).join(own::FILE), r#"{"name":"Main","extra":1}"#).unwrap();
        std::fs::write(d.join(own::DIR).join("icons").join("a.png"), "picture").unwrap();
        d
    }

    fn names(d: &Path) -> Vec<String> {
        list(d).into_iter().map(|e| e.name).collect()
    }

    #[test]
    fn add_switch_rename_delete() {
        let d = dir("all");
        add(&d, " Stream ").unwrap();
        assert_eq!(names(&d), ["Stream", "Main"]);
        assert_eq!(list(&d)[0].id, "");
        let used = d.join(own::DIR);
        assert_eq!(read(&used).unwrap()["extra"], 1, "the copy keeps everything");
        assert!(used.join("icons").join("a.png").is_file());

        let other = list(&d)[1].id.clone();
        let mut watch = crate::profile::Watch::new(crate::profile::own_file(&d));
        switch(&d, &other).unwrap();
        assert!(watch.changed(), "the deck must notice");
        assert_eq!(names(&d), ["Main", "Stream"]);
        assert!(d.join(own::DIR).join("icons").join("a.png").is_file());

        let stream = list(&d)[1].id.clone();
        rename(&d, &stream, "Gaming").unwrap();
        rename(&d, "", "main").unwrap();
        assert_eq!(names(&d), ["main", "Gaming"], "its own name in other case is free");

        delete(&d, &list(&d)[1].id).unwrap();
        assert_eq!(names(&d), ["main"]);
        let backups = std::fs::read_dir(&d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("profile-backup-")).count();
        assert_eq!(backups, 1, "deleted is not lost at once");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn refuses_bad_names_and_ids() {
        let d = dir("bad");
        add(&d, "Two").unwrap();
        assert!(add(&d, "  ").is_err());
        assert!(add(&d, "main").is_err(), "taken");
        assert!(add(&d, &"x".repeat(61)).is_err());
        let main = list(&d)[1].id.clone();
        assert!(rename(&d, &main, "Two").is_err());
        for id in ["", "9", "..", r"..\profile"] {
            assert!(switch(&d, id).is_err(), "{id:?}");
            assert!(delete(&d, id).is_err(), "{id:?}");
        }
        assert_eq!(names(&d), ["Two", "Main"]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn import_keeps_the_profile_before() {
        let d = dir("import");
        let ulanzi = Path::new("tests/fixtures/ulanzi");
        import(ulanzi, &d).unwrap();
        let first = names(&d)[0].clone();
        assert_eq!(names(&d)[1], "Main");
        let report = import(ulanzi, &d).unwrap();
        assert_eq!(names(&d).len(), 3);
        assert_eq!(names(&d)[0], format!("{first} 2"));
        assert!(report.backup.unwrap().join(own::FILE).is_file());
        std::fs::remove_dir_all(d).unwrap();
    }
}
