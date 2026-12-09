//! `deckd.exe --mcp`: an AI assistant arranges pages and keys over stdin/stdout (Model Context Protocol).
//! Keys that start programs, files, links or hotkeys stay the user's: they can only be moved.

use crate::key::KeyId;
use crate::profile::own;
use crate::setup::icons;
use anyhow::Context;
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::PathBuf;

pub const OPTION: &str = "--mcp";
/// Copy of the profile as it was before this server session first changed it.
const BEFORE: &str = "profile.before-mcp.json";
const SWITCHED_OFF: &str = "deckd's MCP server is off. The user can switch it on on deckd's Setup page.";
const LOCKED: &str = "this key starts something on the computer (program, file, link, hotkey, plugin or approval): it can only be moved. The user changes it in deckd's editor.";

const APPROVAL: &str = "Claude's Allow and Deny keys stay where they are: only the user moves them, in deckd's editor.";

/// Actions an assistant may put on keys; whatever is not named here stays the user's.
fn is_open(id: &str) -> bool {
    const GROUPS: [&str; 6] = ["pages", "audio", "obs", "discord", "monitor", "voice"];
    const SINGLE: [&str; 4] = ["com.ulanzi.ulanzideck.system.multimedia", "com.ulanzi.ulanzideck.sound.stop",
        "com.deckd.claude.session", "com.deckd.claude.usage"];
    crate::catalog::catalog().iter().any(|a| a.id == id && (GROUPS.contains(&a.group) || SINGLE.contains(&a.id)))
}

const FOLDER: &str = "com.ulanzi.ulanzideck.page.folder";
const BACK: &str = "com.ulanzi.ulanzideck.page.back";

/// The settings an action has; nothing else is shown or taken.
fn settings(id: &str) -> Vec<&'static str> {
    let Some(a) = crate::catalog::catalog().iter().find(|a| a.id == id) else { return Vec::new() };
    let mut keys: Vec<&str> = a.fields.iter().map(|f| f.key).collect();
    for o in a.fields.iter().map(|f| &f.also).chain([&a.defaults]) {
        keys.extend(o.as_object().into_iter().flatten().map(|(k, _)| k.as_str()));
    }
    if id == FOLDER {
        keys.push("ProfileUUID");
    }
    keys
}

fn check_param(id: &str, name: &str, value: &Value) -> anyhow::Result<()> {
    anyhow::ensure!(settings(id).contains(&name), "{id} has no setting {name:?}");
    anyhow::ensure!(value.is_string() || value.is_number() || value.is_boolean(), "{name:?} must be a text, number or true/false");
    let field = crate::catalog::catalog().iter().find(|a| a.id == id).and_then(|a| a.fields.iter().find(|f| f.key == name));
    if let Some(f) = field.filter(|f| !f.options.is_empty()) {
        let allowed: Vec<&str> = f.options.iter().map(|o| o.value).collect();
        anyhow::ensure!(value.as_str().is_some_and(|v| allowed.contains(&v)), "{name:?} must be one of {allowed:?}");
    }
    Ok(())
}

fn text<'a>(args: &'a Value, name: &str) -> anyhow::Result<&'a str> {
    args[name].as_str().with_context(|| format!("{name:?} is missing"))
}

/// A key place of the deck; the two places of the wide display are none.
fn place(args: &Value, name: &str) -> anyhow::Result<String> {
    let key = KeyId::parse(text(args, name)?)?;
    anyhow::ensure!(key.row < 2 || key.col < 3, "{key} is the wide display, not a key");
    Ok(key.to_string())
}

fn page(doc: &Value, args: &Value, name: &str) -> anyhow::Result<String> {
    let id = text(args, name)?;
    anyhow::ensure!(doc["pages"].get(id).is_some(), "there is no page {id:?}");
    Ok(id.to_string())
}

fn key<'a>(doc: &'a Value, page: &str, slot: &str) -> Option<&'a Value> {
    doc["pages"][page]["keys"].get(slot)
}

/// The key at a place, taken off its page.
fn take(doc: &mut Value, page: &str, slot: &str) -> Option<Value> {
    doc["pages"][page]["keys"].as_object_mut()?.remove(slot)
}

fn new_key(doc: &Value, action: &str, title: &str, param: Value) -> Value {
    json!({"action": action, "title": title, "param": param, "font": doc["font"], "icons": []})
}

fn tools() -> Value {
    let s = |d: &str| json!({"type": "string", "description": d});
    let tool = |name: &str, description: &str, properties: Value, required: Value| {
        json!({"name": name, "description": description, "inputSchema": {"type": "object", "properties": properties, "required": required}})
    };
    let slot = || s("Key place \"column_row\": 0_0 to 4_1, and 0_2 to 2_2.");
    json!([
        tool("list_actions", "The actions you may put on keys, with their settings.", json!({}), json!([])),
        tool("get_profile", "All pages and keys of the deck. A key marked locked can only be moved.", json!({}), json!([])),
        tool("add_page", "A new page, opened by a folder key at a free place; the new page gets a Back key on 0_0.",
            json!({"from_page": s("Page id that gets the folder key."), "slot": slot(), "name": s("Name of page and folder key.")}),
            json!(["from_page", "slot", "name"])),
        tool("set_key", "Creates a key or changes the given parts of one.",
            json!({"page": s("Page id."), "slot": slot(), "action": s("Action id from list_actions; needed for a new key."),
                "title": s("Label on the key."), "param": {"type": "object", "description": "Settings as list_actions names them."},
                "icon_svg": s("A picture for the key as SVG text, square.")}),
            json!(["page", "slot"])),
        tool("move_key", "Moves a key; a key already at the target takes the old place. Claude's Allow and Deny keys cannot be moved.",
            json!({"page": s("Page id."), "slot": slot(), "to_slot": slot(), "to_page": s("Other page; leave out to stay on this one.")}),
            json!(["page", "slot", "to_slot"])),
        tool("delete_key", "Removes a key.", json!({"page": s("Page id."), "slot": slot()}), json!(["page", "slot"])),
    ])
}

/// One session of an assistant.
pub struct Server {
    deckd_dir: PathBuf,
    backed_up: bool,
}

impl Server {
    pub fn new(deckd_dir: PathBuf) -> Self {
        Server { deckd_dir, backed_up: false }
    }

    /// One message per line, until the assistant closes the pipe.
    pub fn run(&mut self, input: impl BufRead, output: &mut impl Write) {
        for line in input.lines() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            if let Some(reply) = self.handle(&line)
                && writeln!(output, "{reply}").and_then(|()| output.flush()).is_err() {
                    break;
                }
        }
    }

    /// The answer to one JSON-RPC message; None for notifications.
    pub fn handle(&mut self, line: &str) -> Option<String> {
        let failed = |id: &Value, code: i32, message: &str| Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string());
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return failed(&Value::Null, -32700, "not JSON");
        };
        let id = message.get("id")?;
        let result = match message["method"].as_str() {
            Some("initialize") => json!({
                "protocolVersion": message["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "deckd", "version": env!("CARGO_PKG_VERSION")},
                "instructions": "Arranges the pages and keys of the user's Ulanzi D200 deck. Read get_profile first.",
            }),
            Some("ping") => json!({}),
            Some("tools/list") => json!({"tools": tools()}),
            Some("tools/call") => {
                let params = &message["params"];
                let (text, error) = match self.call(params["name"].as_str().unwrap_or_default(), &params["arguments"]) {
                    Ok(text) => (text, false),
                    Err(e) => (format!("{e:#}"), true),
                };
                json!({"content": [{"type": "text", "text": text}], "isError": error})
            }
            _ => return failed(id, -32601, "unknown method"),
        };
        Some(json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string())
    }

    fn call(&mut self, tool: &str, args: &Value) -> anyhow::Result<String> {
        // Read every time: switching it off counts at once.
        anyhow::ensure!(crate::config::load(&self.deckd_dir.join("deckd.toml")).mcp.enabled, SWITCHED_OFF);
        if tool == "list_actions" {
            let open: Vec<Value> = crate::catalog::catalog().iter().filter(|a| is_open(a.id))
                .map(|a| json!({"id": a.id, "group": a.group, "name": a.name, "fields": a.fields, "defaults": a.defaults, "example": a.example}))
                .collect();
            return Ok(Value::Array(open).to_string());
        }
        let dir = self.deckd_dir.join(own::DIR);
        let current = std::fs::read(dir.join(own::FILE))
            .context("deckd has no own profile yet: the user takes it over on deckd's Setup page")?;
        let text_now = std::str::from_utf8(&current)?.trim_start_matches('\u{feff}');
        own::check(text_now).context("profile.json cannot be read")?;
        let mut doc: Value = serde_json::from_str(text_now)?;
        let done = match tool {
            "get_profile" => return Ok(view(&doc).to_string()),
            "add_page" => self.add_page(&mut doc, args)?,
            "set_key" => set_key(&dir, &mut doc, args)?,
            "move_key" => move_key(&mut doc, args)?,
            "delete_key" => {
                let (page, slot) = (page(&doc, args, "page")?, place(args, "slot")?);
                let old = take(&mut doc, &page, &slot).context("there is no key at this place")?;
                anyhow::ensure!(!locked(&old), LOCKED);
                json!({"ok": true})
            }
            _ => anyhow::bail!("there is no tool {tool:?}"),
        };
        self.write(&doc, &current)?;
        Ok(done.to_string())
    }

    fn add_page(&self, doc: &mut Value, args: &Value) -> anyhow::Result<Value> {
        let (from, slot, name) = (page(doc, args, "from_page")?, place(args, "slot")?, text(args, "name")?);
        anyhow::ensure!(key(doc, &from, &slot).is_none(), "there is a key at this place already");
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
        let id = own::hash16(format!("{nanos} {name}").as_bytes());
        let german = std::fs::read_to_string(self.deckd_dir.join("language.txt")).is_ok_and(|l| l.trim() == "de");
        let back = new_key(doc, BACK, if german { "Zurück" } else { "Back" }, json!({}));
        let folder = new_key(doc, FOLDER, name, json!({"ProfileUUID": id}));
        doc["pages"][&id] = json!({"name": name, "keys": {"0_0": back}});
        doc["pages"][&from]["keys"][&slot] = folder;
        Ok(json!({"page": id}))
    }

    /// Aside and renamed like the editor, after a copy of how it was.
    fn write(&mut self, doc: &Value, current: &[u8]) -> anyhow::Result<()> {
        let dir = self.deckd_dir.join(own::DIR);
        let text = serde_json::to_string_pretty(doc)?;
        own::check(&text)?;
        if !self.backed_up {
            std::fs::write(dir.join(BEFORE), current)?;
            self.backed_up = true;
        }
        let tmp = dir.join(format!("{}.mcp.tmp", own::FILE));
        std::fs::write(&tmp, text)?;
        // shortcut: the service's write lock does not reach this process, so a save between this look and the
        // rename is lost; a lock file when that ever happens.
        anyhow::ensure!(std::fs::read(dir.join(own::FILE))? == current, "the profile changed meanwhile; read it again");
        own::rename_patiently(&tmp, &dir.join(own::FILE))?;
        Ok(())
    }
}

/// The profile as an assistant sees it: settings of locked keys may hold addresses or tokens and stay out.
fn view(doc: &Value) -> Value {
    let mut pages = serde_json::Map::new();
    for (id, page) in doc["pages"].as_object().into_iter().flatten() {
        let mut keys = serde_json::Map::new();
        for (slot, k) in page["keys"].as_object().into_iter().flatten() {
            let has_icon = k["icons"].as_array().is_some_and(|i| i.iter().any(|i| i.as_str().is_some_and(|i| !i.is_empty())));
            let mut out = shown(k);
            out["title"] = json!(k["title"].as_str().unwrap_or_default());
            out["has_icon"] = json!(has_icon);
            for press in ["double", "long"] {
                if k[press].is_object() {
                    out[press] = shown(&k[press]);
                }
            }
            if locked(k) {
                out["locked"] = json!(true);
            }
            keys.insert(slot.clone(), out);
        }
        pages.insert(id.clone(), json!({"name": page["name"].as_str().unwrap_or_default(), "keys": keys}));
    }
    json!({"start_page": doc["start_page"], "pages": pages})
}

/// An action and, if it is one an assistant may use, its settings.
fn shown(press: &Value) -> Value {
    let action = press["action"].as_str().unwrap_or_default();
    let mut out = json!({"action": action});
    if is_open(action) {
        let known = settings(action);
        let param: serde_json::Map<_, _> = press["param"].as_object().into_iter().flatten()
            .filter(|(name, _)| known.contains(&name.as_str())).map(|(n, v)| (n.clone(), v.clone())).collect();
        out["param"] = Value::Object(param);
    }
    out
}

/// A key that may only be moved: one of its presses runs something an assistant may not use.
fn locked(k: &Value) -> bool {
    [&k["action"], &k["double"]["action"], &k["long"]["action"]].into_iter()
        .any(|a| a.as_str().is_some_and(|a| !is_open(a)))
}

fn set_key(dir: &std::path::Path, doc: &mut Value, args: &Value) -> anyhow::Result<Value> {
    let (page_id, slot) = (page(doc, args, "page")?, place(args, "slot")?);
    let old = key(doc, &page_id, &slot).cloned();
    let before = old.as_ref().and_then(|k| k["action"].as_str());
    anyhow::ensure!(!old.as_ref().is_some_and(locked), LOCKED);
    let action = args["action"].as_str().or(before).context("a new key needs an \"action\"")?.to_string();
    anyhow::ensure!(is_open(&action), "{action:?} is not an action you may use; see list_actions");
    let changed = before != Some(action.as_str());
    let mut k = old.clone().unwrap_or_else(|| new_key(doc, &action, "", json!({})));
    if changed {
        let defaults = crate::catalog::catalog().iter().find(|a| a.id == action).map(|a| a.defaults.clone());
        k["action"] = json!(action);
        k["param"] = defaults.unwrap_or_else(|| json!({}));
        k["icons"] = json!([]);
        if !crate::catalog::carries_extras(&action)
            && let Some(k) = k.as_object_mut() {
                k.remove("double");
                k.remove("long");
            }
    }
    let given = match &args["param"] {
        Value::Null => None,
        v => Some(v.as_object().context("\"param\" must be an object")?),
    };
    for (name, value) in given.into_iter().flatten() {
        check_param(&action, name, value)?;
        k["param"][name] = value.clone();
    }
    if action == FOLDER && (changed || given.is_some()) {
        let target = k["param"]["ProfileUUID"].as_str().unwrap_or_default();
        anyhow::ensure!(doc["pages"].get(target).is_some(), "a folder key needs \"ProfileUUID\": the id of an existing page");
    }
    if let Some(title) = args["title"].as_str() {
        k["title"] = json!(title);
    }
    if let Some(svg) = args["icon_svg"].as_str() {
        let icon = icons::add_bytes(dir, svg.as_bytes(), "svg")?;
        // shortcut: the same picture for every state; one per state when assistants ask for it.
        let states = crate::catalog::catalog().iter().find(|a| a.id == action).map_or(1, |a| a.states);
        k["icons"] = json!(vec![icon; states.into()]);
    }
    doc["pages"][&page_id]["keys"][&slot] = k;
    Ok(json!({"ok": true}))
}

/// Allow and Deny of Claude Code: not even their places change, the user presses them without looking.
fn is_approval(k: Option<&Value>) -> bool {
    k.is_some_and(|k| matches!(k["action"].as_str(), Some("com.deckd.claude.allow" | "com.deckd.claude.deny")))
}

fn move_key(doc: &mut Value, args: &Value) -> anyhow::Result<Value> {
    let (from_page, from) = (page(doc, args, "page")?, place(args, "slot")?);
    let to_page = if args["to_page"].is_null() { from_page.clone() } else { page(doc, args, "to_page")? };
    let to = place(args, "to_slot")?;
    anyhow::ensure!(key(doc, &from_page, &from).is_some(), "there is no key at this place");
    anyhow::ensure!(!is_approval(key(doc, &from_page, &from)) && !is_approval(key(doc, &to_page, &to)), APPROVAL);
    if (&from_page, &from) != (&to_page, &to) {
        let moved = take(doc, &from_page, &from).context("there is no key at this place")?;
        if let Some(other) = take(doc, &to_page, &to) {
            doc["pages"][&from_page]["keys"][&from] = other;
        }
        doc["pages"][&to_page]["keys"][&to] = moved;
    }
    Ok(json!({"ok": true}))
}

#[cfg(test)]
mod tests {
    /// A new catalog action in an open group must not bring a way to start something.
    #[test]
    fn no_open_action_names_a_program_address_or_keys() {
        let starts = ["url", "program", "sound", "hotkey"];
        for a in crate::catalog::catalog().iter().filter(|a| super::is_open(a.id)) {
            assert!(a.fields.iter().all(|f| !starts.contains(&f.kind)), "{}", a.id);
        }
    }

    use super::*;
    use crate::profile::own;
    use crate::profile::testutil::temp;
    use serde_json::{Value, json};
    use std::path::PathBuf;

    const OPEN: &str = "com.ulanzi.ulanzideck.system.open";
    const MEDIA: &str = "com.ulanzi.ulanzideck.system.multimedia";
    const FOLDER: &str = "com.ulanzi.ulanzideck.page.folder";
    const BACK: &str = "com.ulanzi.ulanzideck.page.back";

    /// A deckd folder with a small own profile; `on` switches the server on.
    fn env(tag: &str, on: bool) -> (PathBuf, Server) {
        let dir = temp(&format!("mcp-{tag}"));
        std::fs::create_dir_all(dir.join(own::DIR)).unwrap();
        let doc = json!({"version": 1, "name": "t", "start_page": "a", "font": {"Size": 9}, "pages": {
            "a": {"name": "Start", "apps": ["x.exe"], "keys": {
                "0_0": {"action": OPEN, "title": "Editor", "param": {"Path": "C:/secret.exe"}},
                "1_0": {"action": "com.example.plugin.entity", "title": "Lamp", "param": {"token": "s3cret"}},
            }},
        }});
        std::fs::write(dir.join(own::DIR).join(own::FILE), doc.to_string()).unwrap();
        if on {
            std::fs::write(dir.join("deckd.toml"), "[mcp]\nenabled = true\n").unwrap();
        }
        (dir.clone(), Server::new(dir))
    }

    /// (is error, text) of one tool call.
    fn call(s: &mut Server, tool: &str, args: Value) -> (bool, String) {
        let line = json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": tool, "arguments": args}});
        let v: Value = serde_json::from_str(&s.handle(&line.to_string()).unwrap()).unwrap();
        assert_eq!(v["id"], 7);
        (v["result"]["isError"] == true, v["result"]["content"][0]["text"].as_str().unwrap().to_string())
    }

    fn ok(s: &mut Server, tool: &str, args: Value) -> String {
        let (error, text) = call(s, tool, args);
        assert!(!error, "{tool}: {text}");
        text
    }

    fn refused(s: &mut Server, tool: &str, args: Value) -> String {
        let (error, text) = call(s, tool, args);
        assert!(error, "{tool} went through: {text}");
        text
    }

    fn doc(dir: &std::path::Path) -> Value {
        serde_json::from_slice(&std::fs::read(dir.join(own::DIR).join(own::FILE)).unwrap()).unwrap()
    }

    #[test]
    fn protocol() {
        let (_, mut s) = env("protocol", false);
        let mut out = Vec::new();
        let input = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#, "\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, "\n",
            "\n",
            "not json\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#, "\n",
            r#"{"jsonrpc":"2.0","id":"p","method":"ping"}"#, "\n",
            r#"{"jsonrpc":"2.0","id":3,"method":"resources/list"}"#, "\n",
        );
        s.run(input.as_bytes(), &mut out);
        let replies: Vec<Value> = String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(replies.len(), 5, "{replies:?}");
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(replies[0]["result"]["serverInfo"]["name"], "deckd");
        assert_eq!(replies[1]["error"]["code"], -32700);
        let names: Vec<&str> = replies[2]["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["list_actions", "get_profile", "add_page", "set_key", "move_key", "delete_key"]);
        assert!(replies[2]["result"]["tools"].as_array().unwrap().iter().all(|t| t["inputSchema"]["type"] == "object"));
        assert_eq!((&replies[3]["id"], &replies[3]["result"]), (&json!("p"), &json!({})));
        assert_eq!(replies[4]["error"]["code"], -32601);
    }

    #[test]
    fn off_by_default() {
        let (dir, mut s) = env("off", false);
        let before = doc(&dir);
        for (tool, args) in [("get_profile", json!({})), ("delete_key", json!({"page": "a", "slot": "0_0"}))] {
            assert!(refused(&mut s, tool, args).contains("Setup"));
        }
        assert_eq!(doc(&dir), before);
        // Switched on while the server runs, then off again.
        std::fs::write(dir.join("deckd.toml"), "[mcp]\nenabled = true\n").unwrap();
        ok(&mut s, "get_profile", json!({}));
        std::fs::write(dir.join("deckd.toml"), "[mcp]\nenabled = false\n").unwrap();
        refused(&mut s, "get_profile", json!({}));
    }

    #[test]
    fn open_actions() {
        let open: Vec<&str> = crate::catalog::catalog().iter().filter(|a| is_open(a.id)).map(|a| a.id).collect();
        for a in crate::catalog::catalog() {
            if a.fields.iter().any(|f| ["program", "url", "hotkey", "sound"].contains(&f.kind)) {
                assert!(!open.contains(&a.id), "{} starts something", a.id);
            }
        }
        for id in [FOLDER, BACK, MEDIA, "com.ulanzi.ulanzideck.sound.stop", "com.deckd.voice.mute", "com.deckd.claude.usage"] {
            assert!(open.contains(&id), "{id}");
        }
        for id in ["com.deckd.claude.allow", "com.deckd.claude.deny", "com.example.plugin.entity"] {
            assert!(!is_open(id), "{id}");
        }
        let (_, mut s) = env("actions", true);
        let list: Value = serde_json::from_str(&ok(&mut s, "list_actions", json!({}))).unwrap();
        assert_eq!(list.as_array().unwrap().len(), open.len());
    }

    #[test]
    fn settings_of_locked_keys_stay_hidden() {
        let (_, mut s) = env("hidden", true);
        let text = ok(&mut s, "get_profile", json!({}));
        assert!(!text.contains("secret") && !text.contains("s3cret"), "{text}");
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["pages"]["a"]["keys"]["0_0"], json!({"action": OPEN, "title": "Editor", "locked": true, "has_icon": false}));
    }

    #[test]
    fn an_extra_that_starts_something_locks_the_key() {
        let (dir, mut s) = env("extras", true);
        let mut d = doc(&dir);
        d["pages"]["a"]["keys"]["1_1"] = json!({"action": MEDIA, "title": "Play", "param": {},
            "long": {"action": OPEN, "param": {"Path": "C:/hidden.exe"}}});
        std::fs::write(dir.join(own::DIR).join(own::FILE), d.to_string()).unwrap();
        refused(&mut s, "set_key", json!({"page": "a", "slot": "1_1", "title": "Harmless"}));
        refused(&mut s, "delete_key", json!({"page": "a", "slot": "1_1"}));
        assert_eq!(doc(&dir), d);

        let text = ok(&mut s, "get_profile", json!({}));
        assert!(!text.contains("hidden"), "{text}");
        let seen = &serde_json::from_str::<Value>(&text).unwrap()["pages"]["a"]["keys"]["1_1"];
        assert_eq!((&seen["locked"], &seen["long"]), (&json!(true), &json!({"action": OPEN})));

        ok(&mut s, "move_key", json!({"page": "a", "slot": "1_1", "to_slot": "2_2"}));
        assert_eq!(doc(&dir)["pages"]["a"]["keys"]["2_2"]["long"], d["pages"]["a"]["keys"]["1_1"]["long"]);
    }

    #[test]
    fn locked_keys_can_only_be_moved() {
        let (dir, mut s) = env("locked", true);
        let before = doc(&dir);
        refused(&mut s, "delete_key", json!({"page": "a", "slot": "0_0"}));
        refused(&mut s, "set_key", json!({"page": "a", "slot": "0_0", "title": "Harmless"}));
        refused(&mut s, "set_key", json!({"page": "a", "slot": "0_0", "action": MEDIA}));
        refused(&mut s, "set_key", json!({"page": "a", "slot": "1_0", "param": {"token": "x"}}));
        for action in [OPEN, "com.deckd.claude.allow", "com.example.plugin.entity"] {
            refused(&mut s, "set_key", json!({"page": "a", "slot": "2_0", "action": action}));
        }
        assert_eq!(doc(&dir), before);
        ok(&mut s, "move_key", json!({"page": "a", "slot": "0_0", "to_slot": "2_2"}));
        assert_eq!(doc(&dir)["pages"]["a"]["keys"]["2_2"], before["pages"]["a"]["keys"]["0_0"]);
    }

    /// Swapping Allow and Deny would make the user's finger approve what it meant to refuse.
    #[test]
    fn approval_keys_stay_where_they_are() {
        let (dir, mut s) = env("approval", true);
        let mut start = doc(&dir);
        start["pages"]["a"]["keys"]["3_0"] = json!({"action": "com.deckd.claude.allow", "title": "", "param": {}, "icons": []});
        start["pages"]["a"]["keys"]["4_0"] = json!({"action": "com.deckd.claude.deny", "title": "", "param": {}, "icons": []});
        std::fs::write(dir.join(own::DIR).join(own::FILE), start.to_string()).unwrap();
        for (slot, to) in [("3_0", "4_0"), ("3_0", "2_2"), ("4_0", "2_2"), ("0_0", "3_0")] {
            refused(&mut s, "move_key", json!({"page": "a", "slot": slot, "to_slot": to}));
        }
        assert_eq!(doc(&dir), start);
    }

    #[test]
    fn set_move_delete() {
        let (dir, mut s) = env("edit", true);
        ok(&mut s, "set_key", json!({"page": "a", "slot": "2_0", "action": MEDIA, "title": "Play"}));
        let key = doc(&dir)["pages"]["a"]["keys"]["2_0"].clone();
        assert_eq!(key, json!({"action": MEDIA, "title": "Play", "param": {"Hotkey": "Play_Pause"}, "font": {"Size": 9}, "icons": []}));
        ok(&mut s, "set_key", json!({"page": "a", "slot": "2_0", "param": {"Hotkey": "Next_Track"}}));
        assert_eq!(doc(&dir)["pages"]["a"]["keys"]["2_0"]["title"], "Play");
        assert_eq!(doc(&dir)["pages"]["a"]["keys"]["2_0"]["param"]["Hotkey"], "Next_Track");
        // Swaps with what is there.
        ok(&mut s, "move_key", json!({"page": "a", "slot": "2_0", "to_slot": "0_0"}));
        let keys = doc(&dir)["pages"]["a"]["keys"].clone();
        assert_eq!((&keys["0_0"]["action"], &keys["2_0"]["action"]), (&json!(MEDIA), &json!(OPEN)));
        ok(&mut s, "delete_key", json!({"page": "a", "slot": "0_0"}));
        assert!(doc(&dir)["pages"]["a"]["keys"].get("0_0").is_none());
        // What the server does not manage is untouched.
        assert_eq!(doc(&dir)["pages"]["a"]["apps"], json!(["x.exe"]));
        assert!(own::load(&dir.join(own::DIR)).is_ok());
    }

    #[test]
    fn params_are_checked() {
        let (dir, mut s) = env("params", true);
        let before = doc(&dir);
        let set = |action: &str, param: Value| json!({"page": "a", "slot": "2_0", "action": action, "param": param});
        refused(&mut s, "set_key", set(MEDIA, json!({"Hotkey": "Win+R"})));
        refused(&mut s, "set_key", set(MEDIA, json!({"Path": "cmd.exe"})));
        refused(&mut s, "set_key", set(BACK, json!({"Url": "https://example.org"})));
        refused(&mut s, "set_key", set(FOLDER, json!({"ProfileUUID": "nowhere"})));
        refused(&mut s, "set_key", set(FOLDER, json!({})));
        refused(&mut s, "set_key", set(MEDIA, json!("Play_Pause")));
        refused(&mut s, "set_key", set("com.ulanzi.ulanzideck.obsstudio.scene", json!({"name": {"a": 1}})));
        for slot in ["3_2", "4_2", "9_9", "x"] {
            refused(&mut s, "set_key", json!({"page": "a", "slot": slot, "action": BACK}));
            refused(&mut s, "move_key", json!({"page": "a", "slot": "0_0", "to_slot": slot}));
        }
        refused(&mut s, "set_key", json!({"page": "zz", "slot": "2_0", "action": BACK}));
        refused(&mut s, "set_key", json!({"page": "a", "slot": "2_0", "title": "no action yet"}));
        assert_eq!(doc(&dir), before);
    }

    #[test]
    fn pages_and_icons() {
        let (dir, mut s) = env("pages", true);
        std::fs::write(dir.join("language.txt"), "de").unwrap();
        let v: Value = serde_json::from_str(&ok(&mut s, "add_page", json!({"from_page": "a", "slot": "4_0", "name": "Spiele"}))).unwrap();
        let id = v["page"].as_str().unwrap().to_string();
        let d = doc(&dir);
        assert_eq!(d["pages"]["a"]["keys"]["4_0"]["param"]["ProfileUUID"], id.as_str());
        assert_eq!((&d["pages"][&id]["name"], &d["pages"][&id]["keys"]["0_0"]["title"]), (&json!("Spiele"), &json!("Zurück")));
        refused(&mut s, "add_page", json!({"from_page": "a", "slot": "0_0", "name": "taken"}));

        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" onload="x()"><script>x()</script><rect width="9" height="9"/></svg>"#;
        ok(&mut s, "set_key", json!({"page": "a", "slot": "4_0", "icon_svg": svg}));
        let icon = doc(&dir)["pages"]["a"]["keys"]["4_0"]["icons"][0].as_str().unwrap().to_string();
        let stored = std::fs::read_to_string(dir.join(own::DIR).join(icon)).unwrap();
        assert!(stored.contains("<rect") && !stored.contains("x()"), "{stored}");
        refused(&mut s, "set_key", json!({"page": "a", "slot": "4_0", "icon_svg": "<html/>"}));
    }

    #[test]
    fn a_copy_before_the_first_change() {
        let (dir, mut s) = env("copy", true);
        let original = std::fs::read(dir.join(own::DIR).join(own::FILE)).unwrap();
        let copy = dir.join(own::DIR).join(BEFORE);
        ok(&mut s, "get_profile", json!({}));
        assert!(!copy.exists());
        ok(&mut s, "set_key", json!({"page": "a", "slot": "2_0", "action": BACK}));
        ok(&mut s, "delete_key", json!({"page": "a", "slot": "2_0"}));
        assert_eq!(std::fs::read(copy).unwrap(), original);
    }

    #[test]
    fn without_a_readable_profile_nothing_is_written() {
        let (dir, mut s) = env("broken", true);
        let file = dir.join(own::DIR).join(own::FILE);
        std::fs::write(&file, "{ half").unwrap();
        refused(&mut s, "set_key", json!({"page": "a", "slot": "2_0", "action": BACK}));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ half");
        std::fs::remove_file(&file).unwrap();
        assert!(refused(&mut s, "get_profile", json!({})).contains("Setup"));
    }
}
