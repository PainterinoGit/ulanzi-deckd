//! Plugin folders under `%APPDATA%\deckd\plugins\<name>.ulanziPlugin` (or `.sdPlugin`) and which of them are switched on.
use super::{inside, picture_file, Action, Plugin};
use serde_json::Value;
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

const MANIFEST_MAX: u64 = 1 << 20;

fn json(path: &Path) -> anyhow::Result<Value> {
    let mut text = String::new();
    std::fs::File::open(path)?.take(MANIFEST_MAX + 1).read_to_string(&mut text)?;
    anyhow::ensure!(text.len() as u64 <= MANIFEST_MAX, "too large");
    Ok(serde_json::from_str(text.trim_start_matches('\u{feff}'))?)
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

fn read(dir: PathBuf) -> anyhow::Result<Plugin> {
    let m = json(&dir.join("manifest.json"))?;
    let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if let Some(stem) = folder.strip_suffix(super::ELGATO) {
        let id = Some(text(&m["UUID"])).filter(|id| !id.is_empty()).unwrap_or_else(|| stem.to_string());
        return elgato(dir, &m, id);
    }
    let id = text(&m["UUID"]);
    anyhow::ensure!(!id.is_empty(), "manifest has no UUID");
    let actions = m["Actions"].as_array().into_iter().flatten().filter_map(|a| {
        let uuid = text(&a["UUID"]);
        if uuid.is_empty() {
            return None;
        }
        // A missing or hostile picture keeps its place: states are numbered.
        let states = a["States"].as_array().into_iter().flatten()
            .map(|s| inside(&dir, s["Image"].as_str().unwrap_or_default()).unwrap_or_default()).collect();
        Some(Action { uuid, name: text(&a["Name"]), page: text(&a["PropertyInspectorPath"]), states, toggles: false })
    }).collect();
    let code = inside(&dir, m["CodePath"].as_str().unwrap_or_default());
    let program = |kinds: &[&str]| code.as_ref().is_some_and(|c| c.extension().is_some_and(|e| kinds.iter().any(|k| e.eq_ignore_ascii_case(k))) && c.is_file());
    // Ulanzi calls both kinds "JavaScript": the program file says which it is.
    let html = m["Type"] == "JavaScript" && program(&["html", "htm"]);
    let problem = if m["Type"] != "JavaScript" {
        Some("only JavaScript plugins are supported")
    } else if !html && !program(&["js", "mjs", "cjs"]) {
        Some("the plugin's program file is missing or not a JavaScript file or web page inside its folder")
    } else {
        None
    };
    Ok(Plugin {
        name: text(&m["Name"]),
        version: text(&m["Version"]),
        code: code.unwrap_or_default(),
        actions,
        problem: problem.map(str::to_string),
        html,
        elgato: false,
        id,
        dir,
    })
}

/// An Elgato manifest: no `Type`, pictures without endings, dials among the actions.
fn elgato(dir: PathBuf, m: &Value, id: String) -> anyhow::Result<Plugin> {
    anyhow::ensure!(!id.is_empty(), "manifest has no UUID");
    let on_keys = |a: &&Value| a["Controllers"].as_array().is_none_or(|c| c.iter().any(|c| c == "Keypad"));
    let actions = m["Actions"].as_array().into_iter().flatten().filter(on_keys).filter_map(|a| {
        let uuid = text(&a["UUID"]);
        if uuid.is_empty() {
            return None;
        }
        let states: Vec<PathBuf> = a["States"].as_array().into_iter().flatten()
            .map(|s| picture_file(&dir, s["Image"].as_str().unwrap_or_default()).unwrap_or_default()).collect();
        let page = Some(text(&a["PropertyInspectorPath"])).filter(|p| !p.is_empty()).unwrap_or_else(|| text(&m["PropertyInspectorPath"]));
        let toggles = states.len() > 1 && a["DisableAutomaticStates"] != true;
        Some(Action { uuid, name: text(&a["Name"]), page, states, toggles })
    }).collect();
    let program = m["CodePathWin"].as_str().or(m["CodePath"].as_str()).unwrap_or_default();
    let mut code = inside(&dir, program);
    // Stream Deck lets a Windows program leave out ".exe". Appended: "com.x.demo" has no extension to replace.
    if let Some(c) = code.as_mut().filter(|c| !c.is_file()) {
        let mut exe = c.clone().into_os_string();
        exe.push(".exe");
        if Path::new(&exe).is_file() {
            *c = exe.into();
        }
    }
    let kind = code.as_ref().and_then(|c| c.extension()).map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let problem = match kind.as_str() {
        "js" | "mjs" | "cjs" | "exe" | "html" | "htm" if code.as_ref().is_some_and(|c| c.is_file()) => None,
        _ => Some("the plugin's program file is missing or not a JavaScript file, web page or Windows program inside its folder"),
    };
    let html = problem.is_none() && kind.starts_with("htm");
    Ok(Plugin {
        name: text(&m["Name"]),
        version: text(&m["Version"]),
        code: code.unwrap_or_default(),
        actions,
        problem: problem.map(str::to_string),
        html,
        elgato: true,
        id,
        dir,
    })
}

/// Every plugin folder with a readable manifest; of two with one ID the first by folder name counts.
/// `warned`: broken folders already named in the log.
pub fn scan(root: &Path, warned: &mut BTreeSet<PathBuf>) -> Vec<Plugin> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|p| p.is_dir() && p.file_name().is_some_and(|n| super::plugin_folder(&n.to_string_lossy()))).collect();
    dirs.sort();
    let mut seen = BTreeSet::new();
    dirs.into_iter().filter_map(|dir| match read(dir.clone()) {
        Ok(p) => {
            warned.remove(&dir);
            seen.insert(p.id.clone()).then_some(p)
        }
        Err(e) => {
            if warned.insert(dir) {
                tracing::warn!("a plugin folder is skipped: {e}");
            }
            None
        }
    }).collect()
}

/// IDs switched on in `state.json`.
pub fn enabled(root: &Path, warned: &mut BTreeSet<PathBuf>) -> BTreeSet<String> {
    let path = root.join("state.json");
    if !path.exists() {
        return BTreeSet::new();
    }
    match json(&path) {
        Ok(v) => {
            warned.remove(&path);
            v["enabled"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_string)).collect()
        }
        Err(e) => {
            if warned.insert(path) {
                tracing::warn!("plugins/state.json unreadable, all plugins stay off: {e}");
            }
            BTreeSet::new()
        }
    }
}

/// Global settings per plugin ID, from `state.json`.
pub fn global(root: &Path) -> std::collections::HashMap<String, Value> {
    json(&root.join("state.json")).ok().and_then(|v| v["global"].as_object().cloned()).into_iter().flatten().collect()
}

/// Keeps what else is in `state.json`; a file that does not read is left alone.
fn change(root: &Path, f: impl FnOnce(&mut Value)) -> anyhow::Result<()> {
    // The deck loop saves global settings while the Plugins view switches: one at a time.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let path = root.join("state.json");
    let mut doc = if path.exists() { json(&path)? } else { Value::Object(Default::default()) };
    anyhow::ensure!(doc.is_object(), "state.json is not an object");
    f(&mut doc);
    let text = serde_json::to_string_pretty(&doc)?;
    // A larger file would not be read again, and every plugin would stay off.
    anyhow::ensure!(text.len() as u64 <= MANIFEST_MAX, "the global settings are too large");
    let tmp = root.join("state.json.tmp");
    std::fs::write(&tmp, text)?;
    crate::profile::own::rename_patiently(&tmp, &path)?;
    Ok(())
}

pub fn set_global(root: &Path, id: &str, settings: &Value) -> anyhow::Result<()> {
    change(root, |doc| {
        if !doc["global"].is_object() {
            doc["global"] = Value::Object(Default::default());
        }
        doc["global"][id] = settings.clone();
    })
}

pub fn set_enabled(root: &Path, id: &str, on: bool) -> anyhow::Result<()> {
    change(root, |doc| {
        let mut ids: BTreeSet<String> = doc["enabled"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_string)).collect();
        if on {
            ids.insert(id.to_string());
        } else {
            ids.remove(id);
        }
        doc["enabled"] = ids.into_iter().collect();
    })
}

/// Switch and global settings of a removed plugin.
pub fn forget(root: &Path, id: &str) -> anyhow::Result<()> {
    set_enabled(root, id, false)?;
    change(root, |doc| {
        if let Some(global) = doc["global"].as_object_mut() {
            global.remove(id);
        }
    })
}

/// Enabled, working plugins with at least one key; actions deckd does itself do not count.
pub fn used<'a>(plugins: &'a [Plugin], enabled: &BTreeSet<String>, actions: &[String]) -> Vec<&'a Plugin> {
    plugins.iter().filter(|p| {
        p.problem.is_none() && enabled.contains(&p.id)
            && actions.iter().any(|k| p.actions.iter().any(|a| &a.uuid == k) && !super::native(k))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testutil::temp;

    const FIXTURES: &str = "tests/fixtures/plugins";

    fn plugin_dir(root: &Path, name: &str, manifest: &str) {
        let dir = root.join(format!("{name}.ulanziPlugin"));
        std::fs::create_dir_all(dir.join("plugin")).unwrap();
        std::fs::write(dir.join("manifest.json"), manifest).unwrap();
        std::fs::write(dir.join("plugin/app.js"), "").unwrap();
    }

    fn profile(action: &str) -> Vec<String> {
        vec![action.to_string()]
    }

    #[test]
    fn reads_manifest() {
        let all = scan(Path::new(FIXTURES), &mut Default::default());
        assert_eq!(all.len(), 1);
        let p = &all[0];
        assert_eq!((p.id.as_str(), p.name.as_str(), p.version.as_str()), ("dev.deckd.test.demo", "Demo", "1.0.0"));
        assert_eq!(p.problem, None);
        assert!(p.code.ends_with("plugin/app.js") && p.code.is_file());
        assert_eq!(p.actions[0].uuid, "dev.deckd.test.demo.one");
        assert!(p.actions[0].states[1].is_file(), "state images are paths in the folder");
        assert_eq!(p.actions[0].page, "ui/one.html");
    }

    #[test]
    fn bad_plugins_carry_a_problem() {
        let root = temp("plug-bad");
        plugin_dir(&root, "a", r#"{"UUID":"a.b.c.a","Type":"JavaScript","CodePath":"plugin/gone.js"}"#);
        plugin_dir(&root, "b", r#"{"UUID":"a.b.c.b","Type":"HTML","CodePath":"plugin/app.js"}"#);
        std::fs::write(root.join("x.js"), "").unwrap();
        plugin_dir(&root, "c", r#"{"UUID":"a.b.c.c","Type":"JavaScript","CodePath":"../x.js"}"#);
        plugin_dir(&root, "d", "\u{feff}{\"UUID\":\"a.b.c.d\",\"Type\":\"JavaScript\",\"CodePath\":\"plugin/app.js\",\"PrivateAPI\":true}");
        plugin_dir(&root, "e", "broken");
        plugin_dir(&root, "f", r#"{"UUID":"a.b.c.d","Type":"JavaScript","CodePath":"plugin/app.js"}"#);
        let all = scan(&root, &mut Default::default());
        assert_eq!(all.iter().map(|p| (p.id.as_str(), p.problem.is_some())).collect::<Vec<_>>(),
            [("a.b.c.a", true), ("a.b.c.b", true), ("a.b.c.c", true), ("a.b.c.d", false)]);
    }

    #[test]
    fn elgato_manifest() {
        let root = temp("plug-elgato");
        let dir = root.join("com.x.demo.sdPlugin");
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::create_dir_all(dir.join("imgs")).unwrap();
        for f in ["bin/plugin.js", "imgs/off.png", "imgs/off@2x.png", "imgs/on.svg"] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        std::fs::write(dir.join("manifest.json"), r#"{"Name":"X","Version":"1.0.0.0","CodePath":"bin/plugin.js","PropertyInspectorPath":"ui/all.html","Actions":[
            {"UUID":"com.x.demo.toggle","States":[{"Image":"imgs/off"},{"Image":"imgs/on"}]},
            {"UUID":"com.x.demo.dial","Controllers":["Encoder"]},
            {"UUID":"com.x.demo.own","PropertyInspectorPath":"ui/own.html","DisableAutomaticStates":true,"States":[{"Image":"imgs/off"},{"Image":"imgs/on"}]}]}"#).unwrap();
        let p = scan(&root, &mut Default::default()).remove(0);
        assert_eq!((p.id.as_str(), p.elgato, p.problem.as_deref()), ("com.x.demo", true, None), "the folder names it");
        assert_eq!(p.actions.iter().map(|a| (a.uuid.as_str(), a.page.as_str(), a.toggles)).collect::<Vec<_>>(),
            [("com.x.demo.toggle", "ui/all.html", true), ("com.x.demo.own", "ui/own.html", false)], "no dials");
        assert!(p.actions[0].states[0].ends_with("off@2x.png") && p.actions[0].states[1].ends_with("on.svg"));
        std::fs::write(dir.join("bin/x.exe"), "").unwrap();
        std::fs::write(root.join("out.exe"), "").unwrap();
        std::fs::write(dir.join("bin/com.x.demo.exe"), "").unwrap();
        for (program, runs) in [("bin/com.x.demo", true), ("bin/x.exe", true), ("bin/gone.exe", false), ("../out.exe", false)] {
            std::fs::write(dir.join("manifest.json"), format!(r#"{{"CodePath":"bin/plugin.js","CodePathWin":"{program}"}}"#)).unwrap();
            let p = scan(&root, &mut Default::default()).remove(0);
            assert_eq!(p.problem.is_none(), runs, "{program}");
            assert!(!runs || p.exe());
        }
    }

    #[test]
    fn elgato_web_plugins_are_recognised() {
        let root = temp("plug-sd-html");
        for (name, code) in [("a", "app.html"), ("b", "gone.html"), ("c", "app.py")] {
            let dir = root.join(format!("com.x.{name}.sdPlugin"));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("app.html"), "").unwrap();
            std::fs::write(dir.join("app.py"), "").unwrap();
            std::fs::write(dir.join("manifest.json"), format!(r#"{{"CodePath":"{code}"}}"#)).unwrap();
        }
        let all = scan(&root, &mut Default::default());
        assert_eq!(all.iter().map(|p| (p.html, p.problem.is_some())).collect::<Vec<_>>(), [(true, false), (false, true), (false, true)]);
    }

    #[test]
    fn html_plugins_are_recognised() {
        let root = temp("plug-html");
        for (name, code) in [("a", "plugin/app.html"), ("b", "plugin/gone.html"), ("c", "plugin/app.js")] {
            plugin_dir(&root, name, &format!(r#"{{"UUID":"a.b.c.{name}","Type":"JavaScript","CodePath":"{code}"}}"#));
            std::fs::write(root.join(format!("{name}.ulanziPlugin")).join("plugin/app.html"), "").unwrap();
        }
        let all = scan(&root, &mut Default::default());
        assert_eq!(all.iter().map(|p| (p.html, p.problem.is_some())).collect::<Vec<_>>(), [(true, false), (false, true), (false, false)]);
    }

    #[test]
    fn a_broken_folder_warns_once() {
        let root = temp("plug-warn");
        plugin_dir(&root, "e", "broken");
        std::fs::write(root.join("state.json"), "broken").unwrap();
        let mut warned = BTreeSet::new();
        let log = crate::plugins::logged(|| {
            for _ in 0..3 {
                scan(&root, &mut warned);
                enabled(&root, &mut warned);
            }
        });
        assert_eq!(log.lines().count(), 2, "folder and state file: {log}");
    }

    #[test]
    fn inside_refuses_outside() {
        let dir = Path::new(r"C:\plugins\x");
        for bad in [r"..\a", "a/../../b", r"C:\a", r"\\host\a", "/a", r"\a", "c:a", ""] {
            assert_eq!(inside(dir, bad), None, "{bad:?}");
        }
        assert_eq!(inside(dir, "./assets/a.png"), Some(dir.join("assets").join("a.png")));
    }

    #[test]
    fn used_needs_enabled_and_a_key() {
        let all = scan(Path::new(FIXTURES), &mut Default::default());
        let on: BTreeSet<String> = [all[0].id.clone()].into();
        assert_eq!(used(&all, &on, &profile("dev.deckd.test.demo.one")).len(), 1);
        assert_eq!(used(&all, &BTreeSet::new(), &profile("dev.deckd.test.demo.one")).len(), 0, "switched off");
        assert_eq!(used(&all, &on, &profile("other.action")).len(), 0, "no key");
        let mut native = all.clone();
        native[0].actions[0].uuid = "com.ulanzi.ulanzistudio.sysmon.cpu".into();
        assert_eq!(used(&native, &on, &profile("com.ulanzi.ulanzistudio.sysmon.cpu")).len(), 0, "deckd does that itself");
    }

    #[test]
    fn set_global_keeps_the_rest() {
        let root = temp("plug-global");
        std::fs::write(root.join("state.json"), r#"{"enabled":["a.b.c.d"],"global":{"x":1}}"#).unwrap();
        set_global(&root, "a.b.c.d", &serde_json::json!({"t": 2})).unwrap();
        assert!(enabled(&root, &mut Default::default()).contains("a.b.c.d"));
        assert_eq!((global(&root).get("x").cloned(), global(&root).get("a.b.c.d").cloned()), (Some(serde_json::json!(1)), Some(serde_json::json!({"t": 2}))));
        std::fs::write(root.join("state.json"), "broken").unwrap();
        assert!(set_global(&root, "a.b.c.d", &Value::Null).is_err(), "a file the user broke is not overwritten");
        assert_eq!(std::fs::read_to_string(root.join("state.json")).unwrap(), "broken");
    }

    #[test]
    fn enabled_reads_the_state_file() {
        let root = temp("plug-state");
        assert!(enabled(&root, &mut Default::default()).is_empty());
        std::fs::write(root.join("state.json"), r#"{"enabled":["a.b.c.d"]}"#).unwrap();
        assert!(enabled(&root, &mut Default::default()).contains("a.b.c.d"));
    }
}
