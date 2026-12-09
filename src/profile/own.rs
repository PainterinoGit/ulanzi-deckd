//! deckd's own profile: `profile.json` plus `icons/` in one folder, readable and editable by hand.
use super::{ClockCfg, Extra, KeyDef, Page, Profile, Screen};
use anyhow::Context;
use crate::key::{KeyId, SCREEN};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

pub const FILE: &str = "profile.json";
/// Copy of the last file that loaded, used when a start finds a broken `profile.json`.
pub(crate) const LAST_GOOD: &str = "profile.last-good.json";
const VERSION: u64 = 1;

#[derive(Serialize, Deserialize)]
struct File {
    version: u64,
    name: String,
    /// Where the profile came from; only for humans.
    #[serde(default)]
    source: String,
    start_page: String,
    #[serde(default = "default_brightness")]
    brightness: u8,
    #[serde(default)]
    clock: ClockCfg,
    #[serde(default)]
    standby_minutes: u16,
    #[serde(default)]
    standby_picture: String,
    #[serde(default)]
    clock_background: String,
    #[serde(default)]
    clock_folder: String,
    #[serde(default, deserialize_with = "crate::widgets::lenient_list")]
    widgets: Vec<crate::widgets::Item>,
    #[serde(default)]
    page_press: bool,
    font: Value,
    pages: BTreeMap<String, FilePage>,
}

#[derive(Serialize, Deserialize)]
struct FilePage {
    #[serde(default)]
    name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    apps: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at: Option<[i32; 2]>,
    #[serde(default)]
    keys: BTreeMap<String, FileKey>,
}

#[derive(Serialize, Deserialize)]
struct FileKey {
    action: String,
    #[serde(default)]
    param: Value,
    #[serde(default)]
    title: String,
    #[serde(default)]
    font: Value,
    /// One per state, relative to the profile folder; "" = that state has no icon.
    #[serde(default)]
    icons: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    double: Option<Extra>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    long: Option<Extra>,
}

fn default_brightness() -> u8 {
    80
}

/// How the file names a picture: relative to the profile folder, "" = none.
fn relative(dir: &Path, picture: &Path) -> anyhow::Result<String> {
    match picture.as_os_str().is_empty() {
        true => Ok(String::new()),
        false => picture.strip_prefix(dir).map(|r| r.to_string_lossy().replace('\\', "/"))
            .map_err(|_| anyhow::anyhow!("icon {} is outside the profile folder", picture.display())),
    }
}

/// Writes `dir/profile.json`. Icon paths in `p` are empty or inside `dir`.
pub fn save(dir: &Path, p: &Profile, source: &str) -> anyhow::Result<()> {
    let mut pages = BTreeMap::new();
    for (id, page) in &p.pages {
        let mut keys = BTreeMap::new();
        for (k, d) in &page.keys {
            let icons = d.icons.iter().map(|i| relative(dir, i)).collect::<anyhow::Result<_>>()?;
            keys.insert(k.to_string(), FileKey { action: d.action.clone(), param: d.param.clone(), title: d.title.clone(), font: d.font.clone(), icons, double: d.double.clone(), long: d.long.clone() });
        }
        pages.insert(id.clone(), FilePage { name: page.name.clone(), apps: page.apps.clone(), at: page.at, keys });
    }
    let file = File { version: VERSION, name: p.name.clone(), source: source.into(), start_page: p.start_page.clone(),
        brightness: p.brightness, clock: p.clock, standby_minutes: p.screen.standby_minutes,
        standby_picture: relative(dir, &p.screen.standby_picture)?, clock_background: relative(dir, &p.screen.background)?, clock_folder: p.screen.clock_folder.clone(), widgets: p.screen.widgets.clone(), page_press: p.screen.page_press,
        font: p.font.clone(), pages };
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(FILE), serde_json::to_string_pretty(&file)?)?;
    Ok(())
}

/// Name of the profile folder below `%APPDATA%\deckd`.
pub const DIR: &str = "profile";
const BACKUP: &str = "profile-backup-";
const BACKUPS_KEPT: usize = 5;

pub struct ImportReport {
    pub pages: usize,
    pub keys: usize,
    pub icons: usize,
    /// "page name/slot" of keys that lost an icon (file gone, not a file).
    pub missing: Vec<String>,
    /// Where the previous deckd profile went.
    pub backup: Option<PathBuf>,
    /// The same keys as "page id/slot": for the log, where page names (the user's text) do not belong.
    pub missing_ids: Vec<String>,
}

impl ImportReport {
    /// One line for the tray notice and the CLI.
    pub fn summary(&self) -> String {
        format!("Taken over: {} pages, {} icons ({} missing)", self.pages, self.icons, self.missing.len())
    }
}

/// Takes the active Ulanzi profile over into `deckd_dir/profile`; an existing one is backed up first.
/// Ulanzi's files are only read. Built aside and swapped in by renames, so no half profile can remain.
pub fn import(ulanzi_root: &Path, deckd_dir: &Path) -> anyhow::Result<ImportReport> {
    // Tray and setup page run in the same process and would share the temp folder.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let profile = super::ulanzi::load_active(ulanzi_root)?;
    std::fs::create_dir_all(deckd_dir)?;
    remove_leftovers(deckd_dir, LEFTOVER_AGE);
    let tmp = deckd_dir.join(format!("{DIR}.tmp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let done = build(&tmp, profile).and_then(|mut report| {
        report.backup = swap(&tmp, deckd_dir, &rename_patiently)?;
        Ok(report)
    });
    if done.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    let report = done?;
    prune_backups(deckd_dir);
    tracing::info!("profile taken over: {} pages, {} keys, {} icons", report.pages, report.keys, report.icons);
    if !report.missing.is_empty() {
        tracing::warn!("profile taken over without some icons: {}", report.missing_ids.join(", "));
    }
    Ok(report)
}

/// A temp folder this old belongs to no running import (one takes seconds).
const LEFTOVER_AGE: std::time::Duration = std::time::Duration::from_secs(3600);

/// Deletes temp folders of imports that were killed halfway.
fn remove_leftovers(deckd_dir: &Path, older_than: std::time::Duration) {
    let prefix = format!("{DIR}.tmp-");
    for e in std::fs::read_dir(deckd_dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let ours = name.strip_prefix(&prefix).is_some_and(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()));
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > older_than);
        if ours && old && e.path().is_dir()
            && let Err(err) = std::fs::remove_dir_all(e.path()) {
                tracing::warn!("leftover {} not deleted: {err}", e.path().display());
            }
    }
}

fn build(dir: &Path, mut p: Profile) -> anyhow::Result<ImportReport> {
    let icon_dir = dir.join("icons");
    std::fs::create_dir_all(&icon_dir)?;
    let mut stored = std::collections::HashSet::new();
    let (mut missing, mut missing_ids) = (Vec::new(), Vec::new());
    for (id, page) in p.pages.iter_mut() {
        for (slot, key) in &mut page.keys {
            let mut lost = false;
            for icon in &mut key.icons {
                // The device needs the extension to know the picture type.
                let ext = icon.extension().map(|e| e.to_string_lossy().to_lowercase());
                let (Some(ext), Ok(bytes)) = (ext, std::fs::read(&icon)) else {
                    *icon = PathBuf::new();
                    lost = true;
                    continue;
                };
                let name = format!("{}.{ext}", hash16(&bytes));
                *icon = icon_dir.join(&name);
                if stored.insert(name) {
                    std::fs::write(&icon, bytes)?;
                }
            }
            if lost {
                missing.push(format!("{}/{slot}", page.name));
                missing_ids.push(format!("{id}/{slot}"));
            }
        }
    }
    missing.sort();
    missing_ids.sort();
    let date = &crate::report::stamp()[..8];
    save(dir, &p, &format!("Ulanzi Studio profile {:?}, taken over {}-{}-{}", p.name, &date[..4], &date[4..6], &date[6..]))?;
    // Never swap in something deckd itself cannot read.
    let keys = load(dir)?.pages.values().map(|pg| pg.keys.len()).sum();
    Ok(ImportReport { pages: p.pages.len(), keys, icons: stored.len(), missing, backup: None, missing_ids })
}

pub(crate) fn hash16(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// A rename of a folder fails while anything holds a file in it open for a moment (a key redraw, a virus
/// scanner on the freshly written icons), so it is tried for a second.
pub(crate) fn rename_patiently(from: &Path, to: &Path) -> std::io::Result<()> {
    for _ in 0..10 {
        match std::fs::rename(from, to) {
            // 5 = access denied, 32 = sharing violation.
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) => std::thread::sleep(std::time::Duration::from_millis(100)),
            done => return done,
        }
    }
    std::fs::rename(from, to)
}

type Rename<'a> = &'a dyn Fn(&Path, &Path) -> std::io::Result<()>;

fn backup_place(deckd_dir: &Path) -> PathBuf {
    let stamp = format!("{BACKUP}{}", crate::report::stamp());
    // Same second again: one number above the highest, so the order by name stays the order in time.
    let taken = backup_dirs(deckd_dir).into_iter().filter(|(k, _)| format!("{BACKUP}{}", k.0) == stamp).map(|(k, _)| k.1).max();
    deckd_dir.join(match taken {
        Some(n) => format!("{stamp}-{}", n + 1),
        None => stamp,
    })
}

/// Moves a profile folder to the backups; only the newest ones are kept.
pub(crate) fn to_backup(deckd_dir: &Path, dir: &Path) -> anyhow::Result<()> {
    rename_patiently(dir, &backup_place(deckd_dir))?;
    prune_backups(deckd_dir);
    Ok(())
}

/// Moves the old profile to a backup and `tmp` into its place.
fn swap(tmp: &Path, deckd_dir: &Path, rename: Rename) -> anyhow::Result<Option<PathBuf>> {
    let target = deckd_dir.join(DIR);
    let backup = target.exists().then(|| backup_place(deckd_dir));
    if let Some(b) = &backup {
        rename(&target, b).map_err(|e| anyhow::anyhow!("old profile not moved away ({e}); close programs that show {}", target.display()))?;
    }
    if let Err(e) = rename(tmp, &target) {
        if let Some(b) = &backup
            && let Err(back) = rename(b, &target) {
                anyhow::bail!("new profile not moved into place ({e}) and the old one not moved back ({back}); it is in {} – rename that folder to {DIR}", b.display());
            }
        anyhow::bail!("new profile not moved into place: {e}");
    }
    Ok(backup)
}

/// (date-time, number) of a backup folder name deckd made; None for anything else.
fn backup_key(name: &str) -> Option<(String, u32)> {
    let rest = name.strip_prefix(BACKUP)?;
    let (stamp, tail) = rest.split_at_checked(15)?;
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let (date, time) = stamp.split_once('-')?;
    if date.len() != 8 || !digits(date) || !digits(time) {
        return None;
    }
    let n = match tail {
        "" => 1,
        t => t.strip_prefix('-').filter(|n| digits(n))?.parse().ok()?,
    };
    Some((stamp.to_string(), n))
}

fn backup_dirs(deckd_dir: &Path) -> Vec<((String, u32), PathBuf)> {
    let mut v: Vec<_> = std::fs::read_dir(deckd_dir).into_iter().flatten().flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| Some((backup_key(&e.file_name().to_string_lossy())?, e.path())))
        .collect();
    v.sort();
    v
}

/// Keeps the newest backups; only folders named like deckd names them are ever deleted.
fn prune_backups(deckd_dir: &Path) {
    let all = backup_dirs(deckd_dir);
    for (_, dir) in &all[..all.len().saturating_sub(BACKUPS_KEPT)] {
        if let Err(e) = std::fs::remove_dir_all(dir) {
            tracing::warn!("old profile backup {} not deleted: {e}", dir.display());
        }
    }
}

/// Writes the settings plugins saved into their keys, in one go. A key that is gone, has another action or
/// has these settings already is left alone. False: nothing to write.
pub fn set_params(dir: &Path, saves: &[crate::plugins::host::Save]) -> anyhow::Result<bool> {
    let _writing = writing();
    let path = dir.join(FILE);
    let text = std::fs::read_to_string(&path)?;
    let mut doc: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
    let mut changed = false;
    for save in saves {
        let slot = save.key.to_string();
        let found = doc.get_mut("pages").and_then(|p| p.get_mut(&save.page)).and_then(|p| p.get_mut("keys")).and_then(|k| k.get_mut(&slot));
        if let Some(found) = found.filter(|k| k["action"] == save.action.as_str() && k["param"] != save.param) {
            found["param"] = save.param.clone();
            changed = true;
        }
    }
    if !changed {
        return Ok(false);
    }
    let new = serde_json::to_string_pretty(&doc)?;
    check(&new)?;
    // Aside and renamed, as the editor does: the deck never reads half a file.
    let tmp = dir.join(format!("{FILE}.param.tmp"));
    std::fs::write(&tmp, new)?;
    rename_patiently(&tmp, &path)?;
    Ok(true)
}

/// Held while `profile.json` is read and replaced: the editor and the plugins both write it.
pub(crate) fn writing() -> std::sync::MutexGuard<'static, ()> {
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    WRITING.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn load(dir: &Path) -> anyhow::Result<Profile> {
    load_file(dir, &dir.join(FILE)).map(|(p, _)| p)
}

/// A good `profile.json` is also kept as the last good copy; a broken one returns that copy plus the error.
pub fn load_with_fallback(dir: &Path) -> anyhow::Result<(Profile, Option<anyhow::Error>)> {
    match load_file(dir, &dir.join(FILE)) {
        Ok((p, text)) => {
            let copy = dir.join(LAST_GOOD);
            if std::fs::read_to_string(&copy).ok().as_deref() != Some(text.as_str())
                && let Err(e) = std::fs::write(copy, text) {
                    tracing::warn!("last good profile not saved: {e}");
                }
            Ok((p, None))
        }
        Err(e) => match load_file(dir, &dir.join(LAST_GOOD)) {
            Ok((p, _)) => Ok((p, Some(e))),
            Err(_) => Err(e),
        },
    }
}

fn load_file(dir: &Path, path: &Path) -> anyhow::Result<(Profile, String)> {
    // The path is context only: a tray notice shows the root cause (line and column) without it.
    let at = || path.display().to_string();
    let text = std::fs::read_to_string(path).with_context(at)?;
    let p = parse(dir, text.trim_start_matches('\u{feff}')).with_context(at)?;
    Ok((p, text))
}

/// Version, shape and start page: what every profile document must satisfy.
fn read(text: &str) -> anyhow::Result<(Value, File)> {
    let raw: Value = serde_json::from_str(text)?;
    anyhow::ensure!(raw["version"].as_u64() == Some(VERSION), "unsupported version {} (this deckd reads version {VERSION})", raw["version"]);
    // From the text, not from `raw`: errors then name line and column.
    let file: File = serde_json::from_str(text)?;
    anyhow::ensure!(file.pages.contains_key(&file.start_page), "start_page {:?} is not one of the pages", file.start_page);
    Ok((raw, file))
}

/// Strict check of a document the editor wants to write: nothing `load` would have to skip.
pub fn check(text: &str) -> anyhow::Result<()> {
    let (_, file) = read(text)?;
    for (slot, key) in file.pages.values().flat_map(|p| &p.keys) {
        KeyId::parse(slot)?;
        if let Some(bad) = key.icons.iter().find(|i| !i.is_empty() && !is_inside(i)) {
            anyhow::bail!("icon {bad:?} is outside the profile folder");
        }
    }
    Ok(())
}

fn parse(dir: &Path, text: &str) -> anyhow::Result<Profile> {
    let (raw, file) = read(text)?;
    let unknown = unknown_fields(&raw, &serde_json::to_value(&file)?, "");
    if !unknown.is_empty() {
        tracing::warn!("profile.json: unknown fields ignored: {}", unknown.join(", "));
    }
    let mut pages = std::collections::HashMap::new();
    for (id, page) in file.pages {
        let mut keys = BTreeMap::new();
        for (slot, k) in page.keys {
            let Ok(key) = KeyId::parse(&slot) else {
                tracing::warn!("profile.json: skipping key {slot:?} on page {id}");
                continue;
            };
            if key == SCREEN {
                continue;
            }
            let icons = k.icons.iter().map(|i| inside(dir, i)).collect();
            let font = if k.font.is_null() { file.font.clone() } else { k.font };
            keys.insert(key, KeyDef { action: k.action, param: k.param, title: k.title, font, icons, double: k.double, long: k.long });
        }
        pages.insert(id, Page { name: page.name, keys, apps: page.apps, at: page.at });
    }
    Ok(Profile { name: file.name, start_page: file.start_page, pages, brightness: file.brightness.min(100), clock: file.clock,
        screen: Screen { standby_minutes: file.standby_minutes, standby_picture: inside(dir, &file.standby_picture),
            background: inside(dir, &file.clock_background), clock_folder: file.clock_folder, widgets: file.widgets, page_press: file.page_press },
        font: file.font })
}

/// A relative path that stays below the profile folder.
pub(crate) fn is_inside(rel: &str) -> bool {
    Path::new(rel).components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// The icon path inside the profile folder; empty (= no icon) for "" and for anything pointing outside.
fn inside(dir: &Path, rel: &str) -> PathBuf {
    if rel.is_empty() {
        return PathBuf::new();
    }
    if is_inside(rel) {
        dir.join(rel)
    } else {
        tracing::warn!("profile.json: icon {rel:?} is outside the profile folder, not used");
        PathBuf::new()
    }
}

/// Paths in `input` that did not survive reading and writing again, i.e. fields deckd does not know.
fn unknown_fields(input: &Value, known: &Value, at: &str) -> Vec<String> {
    let (Some(i), Some(k)) = (input.as_object(), known.as_object()) else { return Vec::new() };
    i.iter()
        .flat_map(|(name, v)| {
            let path = if at.is_empty() { name.clone() } else { format!("{at}.{name}") };
            match k.get(name) {
                Some(other) => unknown_fields(v, other, &path),
                None => vec![path],
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::ClockView;
    use crate::profile::testutil::temp;
    use std::path::PathBuf;

    const JSON: &str = r#"{
      "version": 1, "name": "Hand", "start_page": "a", "font": {},
      "pages": { "a": { "name": "Main", "keys": {
        "0_0": { "action": "x", "icons": ["C:\\x.png","../y.png", "icons/ok.png"] },
        "3_2": { "action": "screen" },
        "9_9": { "action": "odd" }
      } } }
    }"#;

    #[test]
    fn extras_round_trip() {
        use crate::profile::Extra;
        let d = write("extras", JSON);
        let mut p = load(&d).unwrap();
        let slot = KeyId::parse("0_0").unwrap();
        let key = p.pages.get_mut("a").unwrap().keys.get_mut(&slot).unwrap();
        key.icons.clear();
        key.double = Some(Extra { action: "com.ulanzi.ulanzideck.page.back".into(), param: serde_json::json!({}) });
        save(&d, &p, "t").unwrap();
        let text = std::fs::read_to_string(d.join(FILE)).unwrap();
        assert!(text.contains("\"double\"") && !text.contains("\"long\""), "{text}");
        assert_eq!(load(&d).unwrap().pages["a"].keys[&slot], p.pages["a"].keys[&slot]);
    }

    fn write(tag: &str, text: &str) -> PathBuf {
        let d = temp(tag);
        std::fs::write(d.join(FILE), text).unwrap();
        d
    }

    #[test]
    fn apps_survive_a_save_and_are_absent_without_a_rule() {
        let dir = temp("own-apps");
        std::fs::write(dir.join(FILE), JSON).unwrap();
        let mut p = load(&dir).unwrap();
        for k in p.pages.values_mut().flat_map(|pg| pg.keys.values_mut()) {
            k.icons.clear();
        }
        save(&dir, &p, "test").unwrap();
        assert!(!std::fs::read_to_string(dir.join(FILE)).unwrap().contains("\"apps\""));
        p.pages.get_mut("a").unwrap().apps = vec!["Photoshop.exe".into()];
        save(&dir, &p, "test").unwrap();
        assert_eq!(load(&dir).unwrap().pages["a"].apps, ["Photoshop.exe"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_card_place_survives_a_save_and_is_absent_without_one() {
        let dir = temp("own-at");
        std::fs::write(dir.join(FILE), JSON).unwrap();
        let mut p = load(&dir).unwrap();
        for k in p.pages.values_mut().flat_map(|pg| pg.keys.values_mut()) {
            k.icons.clear();
        }
        save(&dir, &p, "test").unwrap();
        assert!(!std::fs::read_to_string(dir.join(FILE)).unwrap().contains("\"at\""));
        p.pages.get_mut("a").unwrap().at = Some([10, -4]);
        save(&dir, &p, "test").unwrap();
        assert_eq!(load(&dir).unwrap().pages["a"].at, Some([10, -4]));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn round_trip() {
        let dir = temp("own-round");
        let mut p = crate::profile::ulanzi::load_active(Path::new("tests/fixtures/ulanzi")).unwrap();
        std::fs::create_dir_all(dir.join("icons")).unwrap();
        let mut n = 0;
        for k in p.pages.values_mut().flat_map(|pg| pg.keys.values_mut()) {
            for i in &mut k.icons {
                n += 1;
                *i = dir.join("icons").join(format!("{n}.svg"));
            }
        }
        assert!(n > 0, "fixture has icons");
        save(&dir, &p, "test").unwrap();
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(text.contains("\"icons/1.svg\"") && !text.contains("own-round"), "icon paths stored relative:\n{text}");
        let q = load(&dir).unwrap();
        assert_eq!((&q.name, &q.start_page, q.brightness, &q.font), (&p.name, &p.start_page, p.brightness, &p.font));
        assert_eq!(q.pages.len(), p.pages.len());
        for (id, page) in &p.pages {
            let other = &q.pages[id];
            assert_eq!(other.name, page.name);
            assert_eq!(other.keys.len(), page.keys.len());
            for (key, d) in &page.keys {
                let e = &other.keys[key];
                assert_eq!((&e.action, &e.param, &e.title, &e.font, &e.icons), (&d.action, &d.param, &d.title, &d.font, &d.icons), "{id} {key}");
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_outside_icons() {
        let dir = write("own-outside", JSON);
        let p = load(&dir).unwrap();
        let keys = &p.pages["a"].keys;
        assert_eq!(keys.len(), 1, "screen slot and unknown slot are skipped");
        // Refused entries stay as empty slots, so the icons keep their state positions.
        assert_eq!(keys.values().next().unwrap().icons, [PathBuf::new(), PathBuf::new(), dir.join("icons/ok.png")]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn hand_written_defaults() {
        let dir = write("own-defaults", "\u{feff}{\"version\":1,\"name\":\"n\",\"start_page\":\"a\",\"font\":{\"Align\":\"top\"},\"pages\":{\"a\":{\"keys\":{\"0_0\":{\"action\":\"x\"}}}}}");
        let p = load(&dir).unwrap();
        assert_eq!(p.brightness, 80);
        assert_eq!(p.pages["a"].keys.values().next().unwrap().font["Align"], "top", "key without font uses the profile's");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn device_settings_are_read_and_kept() {
        let text = r#"{"version":1,"name":"n","start_page":"a","font":{},"clock":{"view":"date"},"standby_minutes":15,
            "standby_picture":"icons/a.jpg","clock_background":"../outside.png","clock_folder":"Stats","pages":{"a":{}}}"#;
        let dir = write("own-clock", text);
        let p = load(&dir).unwrap();
        assert_eq!((p.clock.view, p.screen.standby_minutes), (ClockView::Date, 15));
        assert_eq!(p.screen.standby_picture, dir.join("icons/a.jpg"));
        assert_eq!(p.screen.background, PathBuf::new(), "nothing outside the profile");
        assert_eq!(p.screen.clock_folder, "Stats");
        save(&dir, &p, "").unwrap();
        assert_eq!(load(&dir).unwrap().screen, p.screen);
        let plain = write("own-noclock", r#"{"version":1,"name":"n","start_page":"a","font":{},"pages":{"a":{}}}"#);
        let p = load(&plain).unwrap();
        assert_eq!((p.clock, p.screen), Default::default());
        for d in [dir, plain] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn unknown_fields_are_listed() {
        let text = r#"{"version":1,"name":"n","start_page":"a","colour":1,"font":{"Any":1},
            "pages":{"a":{"keys":{"0_0":{"action":"x","titel":"y","param":{"free":1}}}}}}"#;
        let v: Value = serde_json::from_str(text).unwrap();
        let file: File = serde_json::from_str(text).unwrap();
        assert_eq!(unknown_fields(&v, &serde_json::to_value(file).unwrap(), ""), ["colour", "pages.a.keys.0_0.titel"]);
    }

    #[test]
    fn missing_start_page_is_error() {
        let dir = write("own-start", r#"{"version":1,"name":"n","start_page":"gone","font":{},"pages":{"a":{}}}"#);
        assert!(format!("{:#}", load(&dir).unwrap_err()).contains("start_page"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn broken_file_uses_last_good() {
        let dir = write("own-broken", JSON);
        assert!(load_with_fallback(&dir).unwrap().1.is_none());
        std::fs::write(dir.join(FILE), "{ broken").unwrap();
        let (p, err) = load_with_fallback(&dir).unwrap();
        assert_eq!(p.name, "Hand");
        let err = format!("{:#}", err.unwrap());
        assert!(err.contains("line"), "{err}");
        std::fs::remove_file(dir.join(LAST_GOOD)).unwrap();
        assert!(load_with_fallback(&dir).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn wrong_version_is_error() {
        let dir = write("own-version", &JSON.replace("\"version\": 1", "\"version\": 2"));
        assert!(format!("{:#}", load(&dir).unwrap_err()).contains("version"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn setup(tag: &str) -> (PathBuf, PathBuf) {
        (crate::profile::testutil::ulanzi_copy(&format!("{tag}-u")), temp(&format!("{tag}-d")))
    }

    fn clean(dirs: [PathBuf; 2]) {
        for d in dirs {
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    fn backups(deckd: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(deckd).unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.starts_with("profile-backup-")).collect();
        v.sort();
        v
    }

    #[test]
    fn import_copies_and_dedups_icons() {
        let (u, d) = setup("imp-copy");
        // The same picture under two names, used by two keys: stored once.
        let page = u.join("ProfilesV2/x.ulanziProfile/Profiles/dup");
        std::fs::create_dir_all(&page).unwrap();
        for f in ["a.PNG", "b.png"] {
            std::fs::write(page.join(f), b"same picture").unwrap();
        }
        std::fs::write(page.join("manifest.json"), r#"{"Controllers":[{"Type":"Keypad","Actions":{
            "0_0":{"Action":"x","ViewParam":[{"IconRel":"a.PNG"}]},
            "1_0":{"Action":"x","ViewParam":[{"IconRel":"b.png"}]}}}]}"#).unwrap();
        let r = import(&u, &d).unwrap();
        assert_eq!((r.pages, r.backup.is_none()), (8, true));
        let p = load(&d.join(DIR)).unwrap();
        assert_eq!(r.keys, p.pages.values().map(|pg| pg.keys.len()).sum::<usize>());
        let files = crate::profile::testutil::walk(&d.join(DIR).join("icons"));
        let contents: std::collections::HashSet<Vec<u8>> = files.iter().map(|f| std::fs::read(f).unwrap()).collect();
        assert_eq!((r.icons, files.len()), (contents.len(), contents.len()));
        for f in &files {
            let (stem, ext) = (f.file_stem().unwrap().to_str().unwrap(), f.extension().unwrap().to_str().unwrap());
            assert!(stem.len() == 16 && stem.chars().all(|c| c.is_ascii_hexdigit()) && ext == ext.to_lowercase(), "{f:?}");
        }
        let dup = &p.pages["dup"];
        let icons: Vec<_> = dup.keys.values().map(|k| k.icons[0].clone()).collect();
        assert_eq!(icons[0], icons[1]);
        assert_eq!(std::fs::read(&icons[0]).unwrap(), b"same picture");
        assert!(std::fs::read_to_string(d.join(DIR).join(FILE)).unwrap().contains("taken over"));
        clean([u, d]);
    }

    #[test]
    fn report_summary() {
        let r = ImportReport { pages: 7, keys: 40, icons: 12, missing: vec!["Main/0_0".into()], backup: None, missing_ids: vec![] };
        assert_eq!(r.summary(), "Taken over: 7 pages, 12 icons (1 missing)");
    }

    #[test]
    fn missing_icon_is_reported() {
        let (u, d) = setup("imp-missing");
        let page = u.join("ProfilesV2/x.ulanziProfile/Profiles/gap");
        std::fs::create_dir_all(&page).unwrap();
        std::fs::write(page.join("on.png"), b"on").unwrap();
        std::fs::write(page.join("manifest.json"), r#"{"Controllers":[{"Type":"Keypad","Actions":{
            "2_1":{"Action":"x","ViewParam":[{"IconRel":"gone.png"},{"IconRel":"on.png"}]}}}]}"#).unwrap();
        let r = import(&u, &d).unwrap();
        assert!(r.missing.iter().any(|m| m.starts_with("Page ") && m.ends_with("/2_1")), "{:?}", r.missing);
        let p = load(&d.join(DIR)).unwrap();
        let k = p.pages["gap"].keys.values().next().unwrap();
        assert_eq!(k.icons.len(), 2, "state positions kept");
        assert_eq!(k.icons[0], PathBuf::new());
        assert_eq!(std::fs::read(&k.icons[1]).unwrap(), b"on");
        clean([u, d]);
    }

    #[test]
    fn retake_backs_up() {
        let (u, d) = setup("imp-retake");
        import(&u, &d).unwrap();
        std::fs::write(d.join(DIR).join("mine.txt"), "first").unwrap();
        std::fs::create_dir_all(d.join("profile-backup-mine")).unwrap();
        let b = import(&u, &d).unwrap().backup.expect("backup");
        assert!(b.join(FILE).is_file());
        assert_eq!(std::fs::read_to_string(b.join("mine.txt")).unwrap(), "first");
        let mut last = b;
        for _ in 0..8 {
            std::fs::write(d.join(DIR).join("mine.txt"), "newer").unwrap();
            last = import(&u, &d).unwrap().backup.unwrap();
        }
        let left = backups(&d);
        assert_eq!(left.len(), 6, "5 newest plus the folder deckd did not make: {left:?}");
        assert!(left.contains(&"profile-backup-mine".to_string()));
        assert!(last.is_dir(), "the newest backup survives: {last:?} {left:?}");
        assert!(!std::fs::read_dir(&d).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains(".tmp-")));
        clean([u, d]);
    }

    #[test]
    fn backup_order_is_by_time_then_number() {
        let k = |n| backup_key(n);
        assert!(k("profile-backup-20261203-101010") < k("profile-backup-20261203-101010-2"));
        assert!(k("profile-backup-20261203-101010-2") < k("profile-backup-20261203-101010-10"));
        assert!(k("profile-backup-20261203-101010-10") < k("profile-backup-20261203-101011"));
        assert_eq!(k("profile-backup-mine"), None);
    }

    #[test]
    fn retake_while_profile_loaded() {
        let (u, d) = setup("imp-loaded");
        import(&u, &d).unwrap();
        let held = load(&d.join(DIR)).unwrap();
        import(&u, &d).unwrap();
        assert!(!held.pages.is_empty());
        clean([u, d]);
    }

    #[test]
    fn failed_import_keeps_the_old_profile() {
        let (u, d) = setup("imp-fail");
        import(&u, &d).unwrap();
        std::fs::remove_dir_all(u.join("ProfilesV2")).unwrap();
        assert!(import(&u, &d).is_err());
        assert!(load(&d.join(DIR)).is_ok());
        assert!(backups(&d).is_empty());
        clean([u, d]);
    }

    #[test]
    fn retake_waits_for_a_briefly_open_file() {
        let (u, d) = setup("imp-open");
        import(&u, &d).unwrap();
        // What a key redraw or a virus scanner does: Windows refuses to rename the folder meanwhile.
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(d.join(DIR).join(FILE)).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(250));
            drop(held);
        });
        assert!(import(&u, &d).unwrap().backup.is_some());
        release.join().unwrap();
        clean([u, d]);
    }

    #[test]
    fn failed_rollback_names_the_backup() {
        let d = temp("imp-rollback");
        std::fs::create_dir_all(d.join(DIR)).unwrap();
        let calls = std::cell::Cell::new(0);
        // Moving the old profile away works, everything after that fails.
        let rename = |from: &Path, to: &Path| {
            calls.set(calls.get() + 1);
            if calls.get() == 1 { std::fs::rename(from, to) } else { Err(std::io::Error::other("locked")) }
        };
        let err = swap(&d.join("tmp"), &d, &rename).unwrap_err().to_string();
        assert!(err.contains("profile-backup-"), "{err}");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn log_has_no_page_names() {
        #[derive(Clone, Default)]
        struct Buf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
        impl std::io::Write for Buf {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let (u, d) = setup("imp-names");
        let pages = u.join("ProfilesV2/x.ulanziProfile/Profiles");
        for (id, json) in [
            ("home", r#"{"Controllers":[{"Type":"Keypad","Actions":{"0_0":{"Action":"com.ulanzi.ulanzideck.page.folder","ActionParam":{"ProfileUUID":"gap"},"ViewParam":[{"Text":"SecretServer"}]}}}]}"#),
            ("gap", r#"{"Controllers":[{"Type":"Keypad","Actions":{"2_1":{"Action":"x","ViewParam":[{"IconRel":"gone.png"}]}}}]}"#),
        ] {
            std::fs::create_dir_all(pages.join(id)).unwrap();
            std::fs::write(pages.join(id).join("manifest.json"), json).unwrap();
        }
        let buf = Buf::default();
        let b2 = buf.clone();
        let sub = tracing_subscriber::fmt().with_writer(move || b2.clone()).with_ansi(false).finish();
        // With only one dispatcher alive, a parallel test without one can cache "never" for these lines.
        let _second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
        let report = tracing::subscriber::with_default(sub, || {
            let r = import(&u, &d).unwrap();
            let file = d.join(DIR).join(FILE);
            let text = std::fs::read_to_string(&file).unwrap().replace(r#""2_1""#, r#""9_9""#);
            std::fs::write(file, text).unwrap();
            load(&d.join(DIR)).unwrap();
            r
        });
        assert!(report.missing.contains(&"SecretServer/2_1".to_string()), "the user sees page names: {:?}", report.missing);
        let log = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
        assert!(log.contains("gap/2_1") && log.contains("9_9"), "{log}");
        assert!(!log.contains("SecretServer"), "page names are user text: {log}");
        clean([u, d]);
    }

    #[test]
    fn leftover_temp_folders_are_removed_once_old() {
        let d = temp("imp-tmp");
        for n in ["profile.tmp-1", "profile.tmp-mine", "profile-backup-mine"] {
            std::fs::create_dir_all(d.join(n)).unwrap();
        }
        remove_leftovers(&d, std::time::Duration::from_secs(3600));
        assert!(d.join("profile.tmp-1").exists(), "a fresh one may belong to an import still running");
        std::thread::sleep(std::time::Duration::from_millis(30));
        remove_leftovers(&d, std::time::Duration::from_millis(10));
        assert!(!d.join("profile.tmp-1").exists());
        assert!(d.join("profile.tmp-mine").exists() && d.join("profile-backup-mine").exists(), "only folders deckd named");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn ulanzi_files_untouched() {
        let (u, d) = setup("imp-readonly");
        let snapshot = || crate::profile::testutil::walk(&u).into_iter().map(|f| (f.clone(), std::fs::read(f).unwrap())).collect::<Vec<_>>();
        let before = snapshot();
        import(&u, &d).unwrap();
        import(&u, &d).unwrap();
        assert!(before == snapshot(), "files under the Ulanzi folder changed");
        clean([u, d]);
    }

    fn set_param(dir: &Path, page: &str, key: KeyId, action: &str, param: &Value) -> anyhow::Result<bool> {
        set_params(dir, &[crate::plugins::host::Save { page: page.into(), key, action: action.into(), param: param.clone() }])
    }

    #[test]
    fn set_params_writes_all_it_can() {
        let dir = temp("own-set-params");
        let key = |c| KeyId { col: c, row: 0 };
        std::fs::write(dir.join(FILE), r#"{"version":1,"name":"p","start_page":"p","font":{},"pages":{"p":{"name":"m","keys":{"0_0":{"action":"a.one","title":"","param":{},"font":{},"icons":[]},"1_0":{"action":"a.one","title":"","param":{},"font":{},"icons":[]}}}}}"#).unwrap();
        let save = |k, n: u64| crate::plugins::host::Save { page: "p".into(), key: key(k), action: "a.one".into(), param: serde_json::json!({"n": n}) };
        assert!(set_params(&dir, &[save(0, 1), save(4, 9), save(1, 2)]).unwrap());
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).unwrap()).unwrap();
        assert_eq!([&doc["pages"]["p"]["keys"]["0_0"]["param"]["n"], &doc["pages"]["p"]["keys"]["1_0"]["param"]["n"]], [1, 2]);
    }

    #[test]
    fn set_param_writes_only_the_matching_key() {
        let dir = crate::profile::testutil::temp("own-param");
        let doc = r#"{"version":1,"name":"n","start_page":"p","font":{},"extra":true,"pages":{"p":{"keys":{"0_1":{"action":"a.one","param":{"n":1}},"1_0":{"action":"a.two","param":{}}}}}}"#;
        std::fs::write(dir.join(FILE), doc).unwrap();
        let key = KeyId::parse("0_1").unwrap();
        let new = serde_json::json!({"n": 2});
        for (page, key, action) in [("p", key, "a.other"), ("q", key, "a.one"), ("p", KeyId::parse("2_2").unwrap(), "a.one")] {
            assert!(!set_param(&dir, page, key, action, &new).unwrap());
        }
        assert!(!set_param(&dir, "p", key, "a.one", &serde_json::json!({"n": 1})).unwrap(), "unchanged");
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), doc);
        assert!(set_param(&dir, "p", key, "a.one", &new).unwrap());
        let after: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).unwrap()).unwrap();
        assert_eq!(after["pages"]["p"]["keys"]["0_1"]["param"], new);
        assert_eq!((after["extra"].as_bool(), after["pages"]["p"]["keys"]["1_0"]["action"].as_str()), (Some(true), Some("a.two")), "the rest stays");
        load(&dir).unwrap();
    }
}
