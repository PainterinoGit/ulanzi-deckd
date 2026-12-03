//! The icon library's local sources: Ulanzi Studio's packs (only read; deckd can copy or hide them), packs copied
//! into deckd, and folders linked by the user (only read).

use super::icons;
use crate::profile::own;
use anyhow::Context;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const SETTINGS: &str = "icon-library.json";
const OWN: &str = "icon-library";
/// A linked folder is read this deep, and this far: a whole drive chosen by mistake stays harmless.
const DEPTH: usize = 3;
const ICONS_MAX: usize = 3000;
const SEEN_MAX: usize = 20_000;

#[derive(Default, Serialize, Deserialize)]
struct Settings {
    #[serde(default)]
    folders: Vec<PathBuf>,
    /// Ulanzi packs not shown, by folder name.
    #[serde(default)]
    hidden: Vec<String>,
}

pub struct Library {
    ulanzi: PathBuf,
    /// deckd's settings folder.
    base: PathBuf,
}

fn folder_id(path: &Path) -> String {
    format!("f:{}", own::hash16(path.to_string_lossy().to_lowercase().as_bytes()))
}

fn icon(id: &str) -> Value {
    let name = Path::new(id).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    json!({"id": id, "name": name})
}

/// Pictures below `root` as "sub/name.png", sorted.
fn scan(root: &Path) -> Vec<String> {
    let (mut found, mut seen) = (Vec::new(), 0);
    let mut todo = vec![(root.to_path_buf(), String::new(), 0)];
    while let Some((dir, prefix, depth)) = todo.pop() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            seen += 1;
            if seen > SEEN_MAX || found.len() >= ICONS_MAX {
                todo.clear();
                break;
            }
            let (Ok(kind), name) = (e.file_type(), e.file_name().to_string_lossy().into_owned()) else { continue };
            if kind.is_dir() && depth < DEPTH {
                todo.push((e.path(), format!("{prefix}{name}/"), depth + 1));
            } else if kind.is_file() && icons::is_picture(&e.path()) {
                found.push(format!("{prefix}{name}"));
            }
        }
    }
    found.sort();
    found
}

impl Library {
    pub fn new(ulanzi_packs: PathBuf, deckd_dir: &Path) -> Self {
        Library { ulanzi: ulanzi_packs, base: deckd_dir.to_path_buf() }
    }

    fn settings(&self) -> anyhow::Result<Settings> {
        match std::fs::read(self.base.join(SETTINGS)) {
            Ok(bytes) => serde_json::from_slice(&bytes).context("icon-library.json cannot be read"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(e) => Err(e.into()),
        }
    }

    fn change(&self, f: impl FnOnce(&mut Settings)) -> anyhow::Result<()> {
        // A file that cannot be read is not overwritten.
        let mut s = self.settings()?;
        f(&mut s);
        std::fs::create_dir_all(&self.base)?;
        let tmp = self.base.join(format!("{SETTINGS}.tmp"));
        std::fs::write(&tmp, serde_json::to_string_pretty(&s)?)?;
        Ok(own::rename_patiently(&tmp, &self.base.join(SETTINGS))?)
    }

    /// `[{id, name, kind, hidden, icons: [{id, name}]}]`.
    pub fn list(&self) -> Value {
        let s = self.settings().unwrap_or_default();
        let mut all = Vec::new();
        for (kind, prefix, root) in [("ulanzi", "u:", self.ulanzi.clone()), ("own", "o:", self.base.join(OWN))] {
            for mut pack in icons::packs(&root).as_array().cloned().unwrap_or_default() {
                let name = pack["id"].as_str().unwrap_or_default().to_string();
                pack["hidden"] = json!(kind == "ulanzi" && s.hidden.contains(&name));
                pack["id"] = json!(format!("{prefix}{name}"));
                pack["kind"] = json!(kind);
                all.push(pack);
            }
        }
        for folder in &s.folders {
            let name = folder.file_name().map_or_else(|| folder.to_string_lossy(), |n| n.to_string_lossy());
            all.push(json!({"id": folder_id(folder), "name": name, "kind": "folder", "hidden": false,
                "path": folder, "icons": scan(folder).iter().map(|i| icon(i)).collect::<Vec<_>>()}));
        }
        json!(all)
    }

    fn linked(&self, pack: &str) -> anyhow::Result<PathBuf> {
        self.settings()?.folders.into_iter().find(|f| folder_id(f) == pack).context("no such icon pack")
    }

    /// The picture `name` of a source; never anything outside it.
    pub fn file(&self, pack: &str, name: &str) -> anyhow::Result<PathBuf> {
        match pack.split_once(':') {
            Some(("u", dir)) => icons::pack_file(&self.ulanzi, dir, name),
            Some(("o", dir)) => icons::pack_file(&self.base.join(OWN), dir, name),
            Some(("f", _)) => {
                let mut path = self.linked(pack)?;
                for part in name.split('/') {
                    anyhow::ensure!(icons::single(part) && !part.contains(['\\', ':']), "no such icon");
                    path.push(part);
                }
                Ok(path)
            }
            _ => anyhow::bail!("no such icon pack"),
        }
    }

    pub fn data(&self, pack: &str, ids: &[String]) -> BTreeMap<String, String> {
        ids.iter().filter_map(|id| Some((id.clone(), icons::data_url(&self.file(pack, id).ok()?)?))).collect()
    }

    pub fn add_folder(&self, path: &Path) -> anyhow::Result<String> {
        anyhow::ensure!(path.is_dir(), "not a folder");
        let id = folder_id(path);
        self.change(|s| {
            if !s.folders.iter().any(|f| folder_id(f) == id) {
                s.folders.push(path.to_path_buf());
            }
        })?;
        Ok(id)
    }

    fn ulanzi_name<'a>(&self, pack: &'a str) -> anyhow::Result<&'a str> {
        pack.strip_prefix("u:").filter(|n| icons::single(n)).context("not a pack of Ulanzi Studio")
    }

    pub fn hide(&self, pack: &str, hidden: bool) -> anyhow::Result<()> {
        let name = self.ulanzi_name(pack)?.to_string();
        self.change(|s| {
            s.hidden.retain(|h| *h != name);
            if hidden {
                s.hidden.push(name);
            }
        })
    }

    /// Copies a Ulanzi pack into deckd and hides the original.
    pub fn take(&self, pack: &str) -> anyhow::Result<()> {
        let name = self.ulanzi_name(pack)?;
        let (from, own_dir) = (self.ulanzi.join(name), self.base.join(OWN));
        let to = own_dir.join(name);
        anyhow::ensure!(from.is_dir(), "no such icon pack");
        anyhow::ensure!(!to.exists(), "deckd already has a pack of this name");
        // Beside the packs, not among them: a half copy is never listed.
        let part = self.base.join(format!("{OWN}.part"));
        let _ = std::fs::remove_dir_all(&part);
        std::fs::create_dir_all(&part)?;
        for e in std::fs::read_dir(&from)?.flatten() {
            if e.file_type()?.is_file() && (icons::is_picture(&e.path()) || e.file_name() == "manifest.json") {
                std::fs::copy(e.path(), part.join(e.file_name()))?;
            }
        }
        std::fs::create_dir_all(&own_dir)?;
        own::rename_patiently(&part, &to)?;
        self.hide(pack, true)
    }

    /// Deletes a pack of deckd's own, or unlinks a folder. Icons already on keys are copies and stay.
    pub fn remove(&self, pack: &str) -> anyhow::Result<()> {
        if let Some(name) = pack.strip_prefix("o:") {
            anyhow::ensure!(icons::single(name), "no such icon pack");
            return Ok(std::fs::remove_dir_all(self.base.join(OWN).join(name))?);
        }
        self.linked(pack)?;
        self.change(|s| s.folders.retain(|f| folder_id(f) != pack))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testutil::temp;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n1";

    fn put(path: PathBuf) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, PNG).unwrap();
    }
    fn library(tag: &str) -> (Library, PathBuf) {
        let d = temp(&format!("lib-{tag}"));
        put(d.join("ulanzi/Obs/one.png"));
        std::fs::write(d.join("ulanzi/Obs/manifest.json"), r#"{"Name":"OBS Pack"}"#).unwrap();
        (Library::new(d.join("ulanzi"), &d.join("deckd")), d)
    }
    fn find(list: &Value, id: &str) -> Value {
        list.as_array().unwrap().iter().find(|p| p["id"] == id).cloned().unwrap_or_default()
    }

    #[test]
    fn ulanzi_pack_is_listed_hidden_and_shown() {
        let (l, d) = library("hide");
        let p = find(&l.list(), "u:Obs");
        assert_eq!((&p["name"], &p["kind"], &p["hidden"]), (&json!("OBS Pack"), &json!("ulanzi"), &json!(false)));
        l.hide("u:Obs", true).unwrap();
        assert_eq!(find(&l.list(), "u:Obs")["hidden"], true);
        l.hide("u:Obs", false).unwrap();
        assert_eq!(find(&l.list(), "u:Obs")["hidden"], false);
        assert!(l.remove("u:Obs").is_err(), "Ulanzi's files are never deleted");
        assert!(d.join("ulanzi/Obs/one.png").is_file());
    }

    #[test]
    fn taken_pack_is_a_copy_that_can_be_deleted() {
        let (l, d) = library("take");
        l.take("u:Obs").unwrap();
        let list = l.list();
        let own = find(&list, "o:Obs");
        assert_eq!((&own["name"], &own["kind"]), (&json!("OBS Pack"), &json!("own")));
        assert_eq!(find(&list, "u:Obs")["hidden"], true);
        assert!(l.take("u:Obs").is_err(), "already taken");
        std::fs::remove_dir_all(d.join("ulanzi")).unwrap();
        assert!(l.file("o:Obs", "one.png").unwrap().is_file());
        l.remove("o:Obs").unwrap();
        assert!(find(&l.list(), "o:Obs").is_null());
    }

    #[test]
    fn linked_folder_includes_subfolders_and_is_only_unlinked() {
        let (l, d) = library("folder");
        put(d.join("my/a.png"));
        put(d.join("my/sub/b.png"));
        std::fs::write(d.join("my/notes.txt"), "x").unwrap();
        let id = l.add_folder(&d.join("my")).unwrap();
        assert_eq!(l.add_folder(&d.join("my")).unwrap(), id, "linked once");
        let p = find(&l.list(), &id);
        assert_eq!((&p["name"], &p["kind"]), (&json!("my"), &json!("folder")));
        assert_eq!(p["icons"], json!([{"id": "a.png", "name": "a"}, {"id": "sub/b.png", "name": "b"}]));
        assert!(l.file(&id, "sub/b.png").unwrap().is_file());
        assert_eq!(l.data(&id, &["a.png".into(), "../ulanzi/Obs/one.png".into()]).len(), 1);
        l.remove(&id).unwrap();
        assert!(find(&l.list(), &id).is_null() && d.join("my/a.png").is_file());
    }

    #[test]
    fn nothing_outside_a_source_can_be_named() {
        let (l, d) = library("outside");
        put(d.join("deckd/secret.png"));
        let id = l.add_folder(&d.join("ulanzi")).unwrap();
        for (pack, icon) in [("u:..", "one.png"), ("o:..", "secret.png"), ("u:Obs", "../Obs/one.png"), (id.as_str(), "../deckd/secret.png"), (id.as_str(), "C:/x.png"), ("f:nope", "a.png"), ("Obs", "one.png")] {
            assert!(l.file(pack, icon).is_err(), "{pack} / {icon}");
        }
        assert!(l.remove("o:..").is_err() && d.join("deckd/secret.png").is_file());
        assert!(l.add_folder(&d.join("missing")).is_err());
    }
}
