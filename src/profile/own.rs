//! deckd's own profile: `profile.json` plus `icons/` in one folder, readable and editable by hand.
use super::{KeyDef, Page, Profile};
use crate::key::{KeyId, SCREEN};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

pub const FILE: &str = "profile.json";
/// Copy of the last file that loaded, used when a start finds a broken `profile.json`.
const LAST_GOOD: &str = "profile.last-good.json";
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
    font: Value,
    pages: BTreeMap<String, FilePage>,
}

#[derive(Serialize, Deserialize)]
struct FilePage {
    #[serde(default)]
    name: String,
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
}

fn default_brightness() -> u8 {
    80
}

/// Writes `dir/profile.json`. Icon paths in `p` are empty or inside `dir`.
pub fn save(dir: &Path, p: &Profile, source: &str) -> anyhow::Result<()> {
    let mut pages = BTreeMap::new();
    for (id, page) in &p.pages {
        let mut keys = BTreeMap::new();
        for (k, d) in &page.keys {
            let icons = d.icons.iter()
                .map(|i| match i.as_os_str().is_empty() {
                    true => Ok(String::new()),
                    false => i.strip_prefix(dir).map(|r| r.to_string_lossy().replace('\\', "/"))
                        .map_err(|_| anyhow::anyhow!("icon {} is outside the profile folder", i.display())),
                })
                .collect::<anyhow::Result<_>>()?;
            keys.insert(k.to_string(), FileKey { action: d.action.clone(), param: d.param.clone(), title: d.title.clone(), font: d.font.clone(), icons });
        }
        pages.insert(id.clone(), FilePage { name: page.name.clone(), keys });
    }
    let file = File { version: VERSION, name: p.name.clone(), source: source.into(), start_page: p.start_page.clone(),
        brightness: p.brightness, font: p.font.clone(), pages };
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(FILE), serde_json::to_string_pretty(&file)?)?;
    Ok(())
}

pub fn load(dir: &Path) -> anyhow::Result<Profile> {
    load_file(dir, &dir.join(FILE)).map(|(p, _)| p)
}

/// A good `profile.json` is also kept as the last good copy; a broken one returns that copy plus the error.
pub fn load_with_fallback(dir: &Path) -> anyhow::Result<(Profile, Option<anyhow::Error>)> {
    match load_file(dir, &dir.join(FILE)) {
        Ok((p, text)) => {
            if let Err(e) = std::fs::write(dir.join(LAST_GOOD), text) {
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
    let text = std::fs::read_to_string(path).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
    let p = parse(dir, text.trim_start_matches('\u{feff}')).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
    Ok((p, text))
}

fn parse(dir: &Path, text: &str) -> anyhow::Result<Profile> {
    let raw: Value = serde_json::from_str(text)?;
    anyhow::ensure!(raw["version"].as_u64() == Some(VERSION), "unsupported version {} (this deckd reads version {VERSION})", raw["version"]);
    // From the text, not from `raw`: errors then name line and column.
    let file: File = serde_json::from_str(text)?;
    anyhow::ensure!(file.pages.contains_key(&file.start_page), "start_page {:?} is not one of the pages", file.start_page);
    let unknown = unknown_fields(&raw, &serde_json::to_value(&file)?, "");
    if !unknown.is_empty() {
        tracing::warn!("profile.json: unknown fields ignored: {}", unknown.join(", "));
    }
    let mut pages = std::collections::HashMap::new();
    for (id, page) in file.pages {
        let mut keys = BTreeMap::new();
        for (slot, k) in page.keys {
            let Ok(key) = KeyId::parse(&slot) else {
                tracing::warn!("profile.json: skipping key {slot:?} on page {:?}", page.name);
                continue;
            };
            if key == SCREEN {
                continue;
            }
            let icons = k.icons.iter().map(|i| inside(dir, i)).collect();
            let font = if k.font.is_null() { file.font.clone() } else { k.font };
            keys.insert(key, KeyDef { action: k.action, param: k.param, title: k.title, font, icons });
        }
        pages.insert(id, Page { name: page.name, keys });
    }
    Ok(Profile { name: file.name, start_page: file.start_page, pages, brightness: file.brightness.min(100), font: file.font })
}

/// The icon path inside the profile folder; empty (= no icon) for "" and for anything pointing outside.
fn inside(dir: &Path, rel: &str) -> PathBuf {
    if rel.is_empty() {
        return PathBuf::new();
    }
    if Path::new(rel).components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) {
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

    fn write(tag: &str, text: &str) -> PathBuf {
        let d = temp(tag);
        std::fs::write(d.join(FILE), text).unwrap();
        d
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
        assert!(load(&dir).unwrap_err().to_string().contains("start_page"));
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
        assert!(load(&dir).unwrap_err().to_string().contains("version"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
