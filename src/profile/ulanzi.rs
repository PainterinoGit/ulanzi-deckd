//! Reads the active Ulanzi profile from disk. Read-only: Ulanzi files are never written.
use super::{KeyDef, Page, Profile};
use crate::key::{KeyId, SCREEN};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn read_json(path: &Path) -> anyhow::Result<serde_json::Value> {
    let bytes = std::fs::read(path).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(serde_json::from_str(text.trim_start_matches('\u{feff}'))?)
}

/// Start page "Main", else the title of the folder key that opens the page, else "Page N" (sorted by ID).
fn name_pages(pages: &mut HashMap<String, Page>, start: &str) {
    let mut ids: Vec<String> = pages.keys().cloned().collect();
    ids.sort();
    let mut titles = HashMap::new();
    for k in ids.iter().flat_map(|id| pages[id].keys.values()) {
        if k.action == "com.ulanzi.ulanzideck.page.folder" && !k.title.is_empty()
            && let Some(target) = k.param["ProfileUUID"].as_str() {
                titles.entry(target.to_string()).or_insert_with(|| k.title.clone());
            }
    }
    titles.insert(start.to_string(), "Main".to_string());
    let mut unnamed = 0;
    for id in ids {
        let name = titles.remove(&id).unwrap_or_else(|| {
            unnamed += 1;
            format!("Page {unnamed}")
        });
        pages.get_mut(&id).expect("listed above").name = name;
    }
}

pub fn load_active(ulanzi_root: &Path) -> anyhow::Result<Profile> {
    let setting = read_json(&ulanzi_root.join("Config/setting.json"))?;
    let name = setting["CurrentProfile"].as_str().unwrap_or_default().to_string();
    let profiles = ulanzi_root.join("ProfilesV2");
    let (dir, manifest) = std::fs::read_dir(&profiles)?
        .filter_map(|e| e.ok())
        .filter_map(|e| read_json(&e.path().join("manifest.json")).ok().map(|m| (e.path(), m)))
        .find(|(_, m)| m["Name"] == name.as_str())
        .ok_or_else(|| anyhow::anyhow!("profile {name:?} not found in {}", profiles.display()))?;

    let mut pages = HashMap::new();
    for entry in std::fs::read_dir(dir.join("Profiles"))? {
        let page_dir = entry?.path();
        // One broken page or key must not stop the whole deck.
        let m = match read_json(&page_dir.join("manifest.json")) {
            Ok(m) => m,
            Err(e) => {
                tracing::warn!("skipping page {}: {e:#}", page_dir.display());
                continue;
            }
        };
        let mut page = Page::default();
        let keypad = m["Controllers"].as_array().into_iter().flatten().find(|c| c["Type"] == "Keypad");
        for (k, a) in keypad.and_then(|c| c["Actions"].as_object()).into_iter().flatten() {
            let Ok(id) = KeyId::parse(k) else {
                tracing::warn!("skipping key {k:?} on page {}", page_dir.display());
                continue;
            };
            if id == SCREEN {
                continue;
            }
            let views = a["ViewParam"].as_array().cloned().unwrap_or_default();
            let icons = views
                .iter()
                .filter_map(|v| match (v["Icon"].as_str(), v["IconRel"].as_str()) {
                    (Some(i), _) if !i.is_empty() => Some(PathBuf::from(i)),
                    (_, Some(r)) if !r.is_empty() => Some(page_dir.join(r)),
                    _ => None,
                })
                .collect();
            let first = views.first().cloned().unwrap_or_default();
            page.keys.insert(id, KeyDef {
                action: a["Action"].as_str().unwrap_or_default().to_string(),
                param: a["ActionParam"].clone(),
                title: first["Text"].as_str().unwrap_or_default().to_string(),
                font: if first["Font"].is_null() { setting["Font"].clone() } else { first["Font"].clone() },
                icons,
                double: None,
                long: None,
            });
        }
        pages.insert(page_dir.file_name().unwrap().to_string_lossy().into_owned(), page);
    }

    let start_page = manifest["Pages"]["Current"].as_str().unwrap_or_default().to_string();
    name_pages(&mut pages, &start_page);

    Ok(Profile {
        name,
        start_page,
        pages,
        brightness: setting["Brightness"].as_u64().unwrap_or(80).min(100) as u8,
        clock: Default::default(),
        screen: Default::default(),
        font: setting["Font"].clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: &str = "35bc5c37-7fbc-5b81-91a6-f4fe84f122d9";

    fn load() -> Profile {
        load_active(Path::new("tests/fixtures/ulanzi")).unwrap()
    }

    #[test]
    fn page_names() {
        let root = crate::profile::testutil::ulanzi_copy("names");
        let pages = root.join("ProfilesV2/x.ulanziProfile/Profiles");
        for id in ["zzz-orphan", "000-orphan"] {
            std::fs::create_dir_all(pages.join(id)).unwrap();
            std::fs::write(pages.join(id).join("manifest.json"), "{}").unwrap();
        }
        let p = load_active(&root).unwrap();
        assert_eq!(p.pages[MAIN].name, "Main");
        assert_eq!(p.pages["cf0c90d8-c0ac-5a6e-bca8-8e8dc344d352"].name, "System");
        assert_eq!(p.pages["000-orphan"].name, "Page 1");
        assert_eq!(p.pages["zzz-orphan"].name, "Page 2");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn reads_active_profile() {
        let p = load();
        assert_eq!(p.name, "My Deck");
        assert_eq!(p.start_page, MAIN);
        assert_eq!(p.brightness, 86);
        assert_eq!(p.pages.len(), 7);
        assert_eq!(p.font["FontName"], "Source Han Sans SC");
    }

    #[test]
    fn start_page_keys() {
        let p = load();
        let main = &p.pages[MAIN];
        assert_eq!(main.keys.len(), 13, "screen slot 3_2 must be skipped");
        assert!(!main.keys.contains_key(&SCREEN));
        let system = &main.keys[&KeyId::parse("4_0").unwrap()];
        assert_eq!(system.action, "com.ulanzi.ulanzideck.page.folder");
        assert_eq!(system.title, "System");
        assert_eq!(system.font["Align"], "top");
        let target = system.param["ProfileUUID"].as_str().unwrap();
        assert!(p.pages.contains_key(target));
    }

    #[test]
    fn broken_page_and_key_are_skipped() {
        let root = crate::profile::testutil::ulanzi_copy("broken");
        let pages = root.join("ProfilesV2/x.ulanziProfile/Profiles");
        std::fs::create_dir_all(pages.join("broken")).unwrap();
        std::fs::write(pages.join("broken/manifest.json"), "{ not json").unwrap();
        std::fs::create_dir_all(pages.join("oddkey")).unwrap();
        std::fs::write(pages.join("oddkey/manifest.json"),
            r#"{"Controllers":[{"Type":"Keypad","Actions":{"9_9":{"Action":"x"},"0_0":{"Action":"y"}}}]}"#).unwrap();
        let p = load_active(&root).unwrap();
        assert_eq!(p.pages.len(), 8, "broken page skipped, oddkey page kept");
        assert_eq!(p.pages["oddkey"].keys.len(), 1);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn stateful_key_has_icon_per_state() {
        let p = load();
        let mic = &p.pages[MAIN].keys[&KeyId::parse("3_1").unwrap()];
        assert_eq!(mic.action, "com.buzs.ulanzideck.discord.mute");
        assert_eq!(mic.icons.len(), 2);
    }
}
