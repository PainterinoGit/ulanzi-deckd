//! Connect and Disconnect: deckd's own entries in Claude Code's settings.json. Everything else stays as it is.

use std::path::{Path, PathBuf};

use anyhow::Context;
use serde_json::{json, Map, Value};

use super::channel::{HOOK, STATUSLINE};

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;

const EVENTS: [&str; 6] = ["SessionStart", "UserPromptSubmit", "PostToolUse", "Stop", "SessionEnd", "PermissionRequest"];

/// `settings.json` of Claude Code: `%CLAUDE_CONFIG_DIR%` or `%USERPROFILE%\.claude`.
pub fn path() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(".claude"))
        .join("settings.json")
}

fn load(path: &Path) -> anyhow::Result<Map<String, Value>> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(e).context("settings.json"),
    };
    serde_json::from_str(text.trim_start_matches('\u{feff}')).context("settings.json is not a JSON object")
}

fn ours(hook: &Value) -> bool {
    hook["args"].as_array().is_some_and(|a| a.iter().any(|v| v == HOOK))
}

fn has_hooks(settings: &Map<String, Value>) -> bool {
    settings.get("hooks").and_then(Value::as_object).is_some_and(|events| {
        events.values().filter_map(Value::as_array).flatten()
            .filter_map(|group| group["hooks"].as_array()).flatten().any(ours)
    })
}

pub fn connected(path: &Path) -> bool {
    load(path).is_ok_and(|s| has_hooks(&s))
}

/// Takes out what [`connect`] put in; groups, events and keys go only if that left them empty.
fn strip(settings: &mut Map<String, Value>) {
    if let Some(events) = settings.get_mut("hooks").and_then(Value::as_object_mut) {
        let mut emptied = Vec::new();
        for (event, groups) in events.iter_mut() {
            let Some(groups) = groups.as_array_mut() else { continue };
            let mut touched = false;
            groups.retain_mut(|group| {
                let Some(hooks) = group["hooks"].as_array_mut() else { return true };
                let before = hooks.len();
                hooks.retain(|h| !ours(h));
                touched |= hooks.len() != before;
                !(hooks.is_empty() && before > 0)
            });
            if touched && groups.is_empty() {
                emptied.push(event.clone());
            }
        }
        for event in &emptied {
            events.shift_remove(event);
        }
        if !emptied.is_empty() && events.is_empty() {
            settings.shift_remove("hooks");
        }
    }
    let Some(command) = settings.get("statusLine").and_then(|s| s["command"].as_str()) else { return };
    let piped = format!(" {STATUSLINE} | ");
    if command.ends_with(&format!(" {STATUSLINE} --quiet")) {
        settings.shift_remove("statusLine");
    } else if let Some((_, previous)) = command.split_once(&piped) {
        let previous = previous.strip_prefix("{ ").and_then(|p| p.strip_suffix("\n}")).unwrap_or(previous).to_string();
        settings["statusLine"]["command"] = previous.into();
    }
}

/// `strip` cannot know which empty `hooks` entries the user had before Connect; the backup does.
fn restore_empty(settings: &mut Map<String, Value>, backup: &Map<String, Value>) {
    let Some(old) = backup.get("hooks").and_then(Value::as_object) else { return };
    let Some(hooks) = settings.entry("hooks").or_insert_with(|| json!({})).as_object_mut() else { return };
    for (event, groups) in old {
        if groups.as_array().is_some_and(Vec::is_empty) && !hooks.contains_key(event) {
            hooks.insert(event.clone(), groups.clone());
        }
    }
}

fn save(path: &Path, settings: &Map<String, Value>) -> anyhow::Result<()> {
    // A linked settings.json (synced between PCs) stays a link: write its target.
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let temp = target.with_extension("json.deckd-tmp");
    std::fs::write(&temp, serde_json::to_string_pretty(settings)? + "\n")?;
    std::fs::rename(&temp, &target).context("settings.json")
}

pub fn connect(path: &Path, exe: &Path) -> anyhow::Result<()> {
    let mut settings = load(path)?;
    // The backup is the file without deckd, also after a second Connect.
    let backup = path.exists() && !has_hooks(&settings);
    strip(&mut settings);
    let exe = exe.to_string_lossy().replace('\\', "/");

    let events = settings.entry("hooks").or_insert_with(|| json!({}))
        .as_object_mut().context("settings.json: \"hooks\" is not an object")?;
    for event in EVENTS {
        let mut hook = json!({"type": "command", "command": exe, "args": [HOOK]});
        match event {
            "PermissionRequest" => hook["timeout"] = 600.into(),
            "SessionEnd" => {}
            _ => hook["async"] = true.into(),
        }
        events.entry(event).or_insert_with(|| json!([]))
            .as_array_mut().with_context(|| format!("settings.json: hooks.{event} is not a list"))?
            .push(json!({"hooks": [hook]}));
    }

    // shortcut: pipe syntax assumes Git Bash, which Claude Code on Windows normally uses.
    let show = format!("\"{exe}\" {STATUSLINE}");
    match settings.get("statusLine").map(|s| s["command"].as_str().map(str::to_string)) {
        None => {
            settings.insert("statusLine".into(), json!({"type": "command", "command": format!("{show} --quiet")}));
        }
        Some(Some(previous)) => {
            let several = [";", "&", "||", "\n"].iter().any(|s| previous.contains(s));
            let previous = if several { format!("{{ {previous}\n}}") } else { previous };
            settings["statusLine"]["command"] = format!("{show} | {previous}").into();
        }
        // A status line deckd does not understand stays; only the usage keys stay empty then.
        Some(None) => {}
    }

    if backup {
        std::fs::copy(path, path.with_extension("json.deckd-backup")).context("backup of settings.json")?;
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    save(path, &settings)
}

pub fn disconnect(path: &Path) -> anyhow::Result<()> {
    let before = load(path)?;
    let mut settings = before.clone();
    strip(&mut settings);
    if settings == before {
        return Ok(());
    }
    restore_empty(&mut settings, &load(&path.with_extension("json.deckd-backup")).unwrap_or_default());
    save(path, &settings)
}
