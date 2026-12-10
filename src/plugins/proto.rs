//! Messages of Ulanzi's plugin protocol (as in its plugin-common-node): JSON text over a loopback WebSocket.
use serde_json::{json, Value};

/// One key as a plugin knows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Ctx {
    pub action: String,
    pub key: String,
    pub actionid: String,
}

#[derive(Debug, PartialEq)]
pub enum Picture {
    State(usize),
    Data(String),
    Path(String),
}

#[derive(Debug, PartialEq)]
pub struct Entry {
    pub ctx: Ctx,
    pub picture: Picture,
    pub text: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum Msg {
    Connected { uuid: String },
    State(Vec<Entry>),
    /// A key's text alone; empty: the key's own again.
    Title { actionid: String, text: String },
    /// An Elgato key's picture alone; None: the one of its state again.
    Image { actionid: String, picture: Option<Picture> },
    SetState { actionid: String, state: usize },
    Settings { ctx: Ctx, settings: Value },
    /// The older way to save the same (`paramfromplugin`).
    Param { ctx: Ctx, param: Value },
    /// `id`: Elgato's name for the request, said again in the answer; else null.
    GetSettings { ctx: Ctx, id: Value },
    Global { settings: Value },
    GetGlobal { id: Value },
    OpenUrl { url: String },
    Hotkey { keys: String },
    Toast { text: String },
    Alert { ctx: Ctx },
    Log { text: String },
    /// From a settings page for its plugin, and the other way round.
    ToPlugin { ctx: Ctx, payload: Value },
    ToPage { ctx: Ctx, payload: Value },
}

/// Stable per key place, so a plugin recognises a key again.
pub fn actionid(page: &str, slot: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(format!("{page}/{slot}")).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

pub fn add(ctx: &Ctx, param: &Value) -> String {
    event("add", ctx, param)
}

pub fn event(cmd: &str, ctx: &Ctx, param: &Value) -> String {
    json!({"cmd": cmd, "uuid": ctx.action, "key": ctx.key, "actionid": ctx.actionid, "param": param}).to_string()
}

pub fn clear(keys: &[Ctx]) -> String {
    let list: Vec<_> = keys.iter().map(|c| json!({"uuid": c.action, "key": c.key, "actionid": c.actionid})).collect();
    json!({"cmd": "clear", "param": list}).to_string()
}

pub fn to_plugin(ctx: &Ctx, payload: &Value) -> String {
    pass("sendToPlugin", ctx, payload)
}

pub fn to_page(ctx: &Ctx, payload: &Value) -> String {
    pass("sendToPropertyInspector", ctx, payload)
}

fn pass(cmd: &str, ctx: &Ctx, payload: &Value) -> String {
    json!({"cmd": cmd, "uuid": ctx.action, "key": ctx.key, "actionid": ctx.actionid, "payload": payload}).to_string()
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

impl Ctx {
    /// A settings page speaks for the one key it was opened for: what it names of it must be right, and
    /// pages built with some of Ulanzi's kits name nothing but the action.
    pub fn fits(&self, opened: &Ctx) -> bool {
        [(&self.action, &opened.action), (&self.key, &opened.key), (&self.actionid, &opened.actionid)].iter().all(|(said, is)| said.is_empty() || said == is)
    }
}

/// The key a message speaks about.
pub fn context(raw: &str) -> Option<Ctx> {
    serde_json::from_str::<Value>(raw).ok().map(|v| if v["event"].is_string() { super::elgato::context(&v) } else { ctx(&v) })
}

fn ctx(v: &Value) -> Ctx {
    Ctx { action: text(&v["uuid"]), key: text(&v["key"]), actionid: text(&v["actionid"]) }
}

fn entry(v: &Value) -> Option<Entry> {
    let picture = match v["type"].as_u64()? {
        0 => Picture::State(v["state"].as_u64().unwrap_or(0) as usize),
        1 => Picture::Data(text(&v["data"])),
        2 => Picture::Path(text(&v["path"])),
        3 => Picture::Data(text(&v["gifdata"])),
        4 => Picture::Path(text(&v["gifpath"])),
        _ => return None,
    };
    let shown = v["showtext"] == true;
    Some(Entry { ctx: ctx(v), picture, text: shown.then(|| text(&v["textData"])) })
}

/// None for acknowledgements (the SDK echoes what it receives with a `code`), unknown and broken messages.
pub fn parse(raw: &str) -> Option<Msg> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let Some(cmd) = v["cmd"].as_str() else { return super::elgato::parse(&v) };
    if cmd == "connected" {
        return Some(Msg::Connected { uuid: text(&v["uuid"]) });
    }
    if !v["code"].is_null() {
        return None;
    }
    Some(match cmd {
        "state" => Msg::State(v["param"]["statelist"].as_array()?.iter().filter_map(entry).collect()),
        "setSettings" => Msg::Settings { ctx: ctx(&v), settings: v["settings"].clone() },
        "paramfromplugin" => Msg::Param { ctx: ctx(&v), param: v["param"].clone() },
        "getSettings" => Msg::GetSettings { ctx: ctx(&v), id: Value::Null },
        "setGlobalSettings" => Msg::Global { settings: v["settings"].clone() },
        "getGlobalSettings" => Msg::GetGlobal { id: Value::Null },
        "openurl" => Msg::OpenUrl { url: text(&v["url"]) },
        "hotkey" => Msg::Hotkey { keys: text(&v["keylist"]) },
        "toast" => Msg::Toast { text: text(&v["msg"]) },
        "showAlert" => Msg::Alert { ctx: ctx(&v) },
        // The key is named inside `param`.
        "setTitle" => Msg::Title { actionid: text(&v["param"]["actionid"]), text: text(&v["param"]["text"]) },
        "logMessage" => Msg::Log { text: text(&v["message"]) },
        "sendToPlugin" => Msg::ToPlugin { ctx: ctx(&v), payload: v["payload"].clone() },
        "sendToPropertyInspector" => Msg::ToPage { ctx: ctx(&v), payload: v["payload"].clone() },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c() -> Ctx {
        Ctx { action: "a.b.c.d.one".into(), key: "0_0".into(), actionid: "id1".into() }
    }
    fn v(s: String) -> Value {
        serde_json::from_str(&s).unwrap()
    }

    #[test]
    fn add_has_uuid_key_actionid_param() {
        assert_eq!(v(add(&c(), &json!({"x": 1}))), json!({"cmd": "add", "uuid": "a.b.c.d.one", "key": "0_0", "actionid": "id1", "param": {"x": 1}}));
        assert_eq!(v(event("run", &c(), &Value::Null))["cmd"], "run");
        let id = actionid("page", "0_0");
        assert_eq!(id.len(), 16);
        assert_eq!(id, actionid("page", "0_0"));
        assert_ne!(id, actionid("page2", "0_0"));
    }

    #[test]
    fn clear_lists_contexts() {
        assert_eq!(v(clear(&[c()])), json!({"cmd": "clear", "param": [{"uuid": "a.b.c.d.one", "key": "0_0", "actionid": "id1"}]}));
    }

    #[test]
    fn parses_state_types() {
        let item = |extra: Value| {
            let mut i = json!({"uuid": "a.b.c.d.one", "key": "0_0", "actionid": "id1"});
            i.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            i
        };
        let list = [
            item(json!({"type": 0, "state": 1})), item(json!({"type": 1, "data": "D", "textData": "t", "showtext": true})),
            item(json!({"type": 2, "path": "P", "textData": "hidden", "showtext": false})), item(json!({"type": 3, "gifdata": "G"})),
            item(json!({"type": 4, "gifpath": "Q"})), item(json!({"type": 99})),
        ];
        let Some(Msg::State(e)) = parse(&json!({"cmd": "state", "uuid": "a.b.c.d", "param": {"statelist": list}}).to_string()) else { panic!() };
        assert_eq!(e.iter().map(|e| (&e.picture, e.text.as_deref())).collect::<Vec<_>>(), [
            (&Picture::State(1), None), (&Picture::Data("D".into()), Some("t")), (&Picture::Path("P".into()), None),
            (&Picture::Data("G".into()), None), (&Picture::Path("Q".into()), None),
        ]);
        assert_eq!(e[0].ctx, c());
    }

    #[test]
    fn parses_the_other_commands() {
        let p = |v: Value| parse(&v.to_string());
        let with = |cmd: &str, extra: Value| {
            let mut m = json!({"cmd": cmd, "uuid": "a.b.c.d.one", "key": "0_0", "actionid": "id1"});
            m.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            p(m)
        };
        assert_eq!(with("setSettings", json!({"settings": {"n": 2}})), Some(Msg::Settings { ctx: c(), settings: json!({"n": 2}) }));
        assert_eq!(with("paramfromplugin", json!({"param": {"n": 2}})), Some(Msg::Param { ctx: c(), param: json!({"n": 2}) }));
        assert_eq!(with("getSettings", json!({})), Some(Msg::GetSettings { ctx: c(), id: Value::Null }));
        assert_eq!(with("setGlobalSettings", json!({"settings": 1})), Some(Msg::Global { settings: json!(1) }));
        assert_eq!(with("getGlobalSettings", json!({})), Some(Msg::GetGlobal { id: Value::Null }));
        assert_eq!(with("openurl", json!({"url": "u"})), Some(Msg::OpenUrl { url: "u".into() }));
        assert_eq!(with("hotkey", json!({"keylist": "k"})), Some(Msg::Hotkey { keys: "k".into() }));
        assert_eq!(with("toast", json!({"msg": "m"})), Some(Msg::Toast { text: "m".into() }));
        assert_eq!(with("showAlert", json!({})), Some(Msg::Alert { ctx: c() }));
        assert_eq!(with("logMessage", json!({"message": "l"})), Some(Msg::Log { text: "l".into() }));
    }

    #[test]
    fn pages_and_plugins_pass_things_on() {
        let sent = |s: String| (v(s.clone()), parse(&s));
        let (m, back) = sent(to_plugin(&c(), &json!([1])));
        assert_eq!((m["cmd"].as_str(), &m["payload"]), (Some("sendToPlugin"), &json!([1])));
        assert_eq!(back, Some(Msg::ToPlugin { ctx: c(), payload: json!([1]) }));
        let (m, back) = sent(to_page(&c(), &json!({"a": 1})));
        assert_eq!(m["cmd"], "sendToPropertyInspector");
        assert_eq!(back, Some(Msg::ToPage { ctx: c(), payload: json!({"a": 1}) }));
    }

    #[test]
    fn ignores_acknowledgements() {
        assert_eq!(parse(r#"{"cmd":"run","code":0,"uuid":"a.b.c.d"}"#), None);
        assert_eq!(parse(r#"{"cmd":"connected","code":0,"uuid":"a.b.c.d"}"#), Some(Msg::Connected { uuid: "a.b.c.d".into() }));
    }

    #[test]
    fn ignores_unknown_and_broken() {
        for bad in ["", "[1]", "{", r#"{"cmd":"nope"}"#, r#"{"cmd":"state"}"#, r#"{"x":1}"#] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
