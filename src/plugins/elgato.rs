//! Elgato's plugin protocol (`.sdPlugin`), translated to and from the messages the host speaks.
//! A key's `context` is deckd's `actionid`.
use super::proto::{Ctx, Msg, Picture};
use super::Plugin;
use crate::key::KeyId;
use serde_json::{json, Value};

const DEVICE: &str = "deckd";

fn device() -> Value {
    json!({"name": "Ulanzi D200", "size": {"columns": 5, "rows": 3}, "type": 0})
}

/// Stream Deck says this after a plugin registered, before any key; the SDK counts the device as away until then.
pub fn device_connected() -> String {
    json!({"event": "deviceDidConnect", "device": DEVICE, "deviceInfo": device()}).to_string()
}

/// What Stream Deck says about itself when it starts a plugin or its settings page.
pub fn info(plugin: &Plugin) -> String {
    // 7.1: the current SDK quits at once with anything older.
    let mut listed = device();
    listed["id"] = DEVICE.into();
    json!({
        "application": {"font": "Segoe UI", "language": crate::config::tr("de", "en"), "platform": "windows", "platformVersion": "10.0", "version": "7.1.0"},
        "colors": {},
        "devicePixelRatio": 1,
        "devices": [listed],
        "plugin": {"uuid": plugin.id, "version": plugin.version},
    }).to_string()
}

/// The command line a plugin is started with.
pub fn args(plugin: &Plugin, port: u16) -> [String; 8] {
    ["-port".into(), port.to_string(), "-pluginUUID".into(), plugin.id.clone(), "-registerEvent".into(), "registerPlugin".into(), "-info".into(), info(plugin)]
}

fn object(v: &Value) -> Value {
    if v.is_object() { v.clone() } else { json!({}) }
}

fn key_event(event: &str, key: &Value, settings: &Value, state: usize) -> Value {
    let at = KeyId::parse(key["key"].as_str().unwrap_or_default()).ok();
    let (column, row) = at.map_or((0, 0), |k| (k.col, k.row));
    json!({"event": event, "action": key["uuid"], "context": key["actionid"], "device": DEVICE, "payload": {
        "settings": object(settings), "coordinates": {"column": column, "row": row}, "controller": "Keypad", "isInMultiAction": false, "state": state,
    }})
}

/// One of the host's messages as the Elgato messages that say the same. `state`: of the key with that `actionid`.
pub fn outgoing(message: &str, state: impl Fn(&str) -> usize) -> Vec<String> {
    let Ok(m) = serde_json::from_str::<Value>(message) else { return Vec::new() };
    let now = state(m["actionid"].as_str().unwrap_or_default());
    let about = |event: &str| json!({"event": event, "action": m["uuid"], "context": m["actionid"], "device": DEVICE});
    let with = |event: &str, payload: Value| {
        let mut v = about(event);
        v["payload"] = payload;
        v
    };
    let out = match m["cmd"].as_str().unwrap_or_default() {
        "add" => vec![key_event("willAppear", &m, &m["param"], now)],
        "clear" => m["param"].as_array().into_iter().flatten().map(|k| key_event("willDisappear", k, &Value::Null, state(k["actionid"].as_str().unwrap_or_default()))).collect(),
        "keydown" => vec![key_event("keyDown", &m, &m["param"], now)],
        "keyup" => vec![key_event("keyUp", &m, &m["param"], now)],
        "didReceiveSettings" => vec![key_event("didReceiveSettings", &m, &m["settings"], now)],
        "paramfromplugin" => vec![key_event("didReceiveSettings", &m, &m["param"], now)],
        "didReceiveGlobalSettings" => vec![json!({"event": "didReceiveGlobalSettings", "payload": {"settings": object(&m["settings"])}})],
        "sendToPlugin" => vec![with("sendToPlugin", m["payload"].clone())],
        "sendToPropertyInspector" => vec![with("sendToPropertyInspector", m["payload"].clone())],
        "pageShown" => vec![about("propertyInspectorDidAppear")],
        "pageGone" => vec![about("propertyInspectorDidDisappear")],
        // "run" is Ulanzi's second word for a key press.
        _ => Vec::new(),
    };
    out.into_iter()
        .map(|mut v| {
            // Only an answer to a request has one; the SDK then knows it is no change.
            if !m["id"].is_null() {
                v["id"] = m["id"].clone();
            }
            v.to_string()
        })
        .collect()
}

/// What a settings page learns about its key.
pub fn action_info(action: &str, slot: &str, actionid: &str, settings: &Value) -> String {
    let mut v = key_event("", &json!({"uuid": action, "key": slot, "actionid": actionid}), settings, 0);
    v.as_object_mut().map(|o| o.remove("event"));
    v.to_string()
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

fn picture(image: &str) -> Option<Picture> {
    if image.is_empty() {
        None
    } else if image.starts_with("data:") || image.trim_start().starts_with('<') {
        Some(Picture::Data(image.to_string()))
    } else {
        Some(Picture::Path(image.to_string()))
    }
}

/// The key a message speaks about. A settings page names only its own `uuid`, which is the key's context.
pub fn context(v: &Value) -> Ctx {
    let id = if v["event"] == "registerPropertyInspector" { &v["uuid"] } else { &v["context"] };
    Ctx { action: String::new(), key: String::new(), actionid: text(id) }
}

pub fn parse(v: &Value) -> Option<Msg> {
    let payload = &v["payload"];
    let actionid = || text(&v["context"]);
    Some(match v["event"].as_str()? {
        "registerPlugin" | "registerPropertyInspector" => Msg::Connected { uuid: text(&v["uuid"]) },
        "setImage" => Msg::Image { actionid: actionid(), picture: picture(payload["image"].as_str().unwrap_or_default()) },
        "setTitle" => Msg::Title { actionid: actionid(), text: text(&payload["title"]) },
        "setState" => Msg::SetState { actionid: actionid(), state: payload["state"].as_u64()? as usize },
        "setSettings" => Msg::Settings { ctx: context(v), settings: payload.clone() },
        "getSettings" => Msg::GetSettings { ctx: context(v), id: v["id"].clone() },
        "setGlobalSettings" => Msg::Global { settings: payload.clone() },
        "getGlobalSettings" => Msg::GetGlobal { id: v["id"].clone() },
        "openUrl" => Msg::OpenUrl { url: text(&payload["url"]) },
        "logMessage" => Msg::Log { text: text(&payload["message"]) },
        "showAlert" => Msg::Alert { ctx: context(v) },
        "sendToPlugin" => Msg::ToPlugin { ctx: context(v), payload: payload.clone() },
        "sendToPropertyInspector" => Msg::ToPage { ctx: context(v), payload: payload.clone() },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::super::proto;
    use super::*;

    fn c() -> Ctx {
        Ctx { action: "a.b.one".into(), key: "4_1".into(), actionid: "id1".into() }
    }
    fn out(m: String) -> Vec<Value> {
        outgoing(&m, |_| 1).iter().map(|s| serde_json::from_str(s).unwrap()).collect()
    }

    #[test]
    fn keys_appear_and_are_pressed() {
        let appear = out(proto::add(&c(), &Value::Null));
        assert_eq!(appear, [json!({"event": "willAppear", "action": "a.b.one", "context": "id1", "device": "deckd", "payload": {
            "settings": {}, "coordinates": {"column": 4, "row": 1}, "controller": "Keypad", "isInMultiAction": false, "state": 1}})]);
        assert_eq!(out(proto::event("keydown", &c(), &json!({"n": 1})))[0]["payload"]["settings"], json!({"n": 1}));
        assert_eq!(out(proto::event("keyup", &c(), &Value::Null))[0]["event"], "keyUp");
        assert!(out(proto::event("run", &c(), &Value::Null)).is_empty(), "one press, one keyDown");
        let gone = out(proto::clear(&[c(), c()]));
        assert_eq!((gone.len(), gone[0]["event"].as_str(), gone[1]["context"].as_str()), (2, Some("willDisappear"), Some("id1")));
    }

    #[test]
    fn plugin_messages_are_understood() {
        let p = |v: Value| proto::parse(&v.to_string());
        let say = |event: &str, payload: Value| p(json!({"event": event, "context": "id1", "payload": payload}));
        let ctx = Ctx { action: String::new(), key: String::new(), actionid: "id1".into() };
        assert_eq!(p(json!({"event": "registerPlugin", "uuid": "a.b"})), Some(Msg::Connected { uuid: "a.b".into() }));
        assert_eq!(say("setImage", json!({"image": "imgs/on"})), Some(Msg::Image { actionid: "id1".into(), picture: Some(Picture::Path("imgs/on".into())) }));
        assert_eq!(say("setImage", json!({"image": "<svg/>"})), Some(Msg::Image { actionid: "id1".into(), picture: Some(Picture::Data("<svg/>".into())) }));
        assert_eq!(say("setImage", json!({})), Some(Msg::Image { actionid: "id1".into(), picture: None }));
        assert_eq!(say("setTitle", json!({"title": "t"})), Some(Msg::Title { actionid: "id1".into(), text: "t".into() }));
        assert_eq!(say("setState", json!({"state": 1})), Some(Msg::SetState { actionid: "id1".into(), state: 1 }));
        assert_eq!(say("setSettings", json!({"n": 2})), Some(Msg::Settings { ctx: ctx.clone(), settings: json!({"n": 2}) }));
        assert_eq!(say("openUrl", json!({"url": "u"})), Some(Msg::OpenUrl { url: "u".into() }));
        assert_eq!(say("sendToPropertyInspector", json!([1])), Some(Msg::ToPage { ctx, payload: json!([1]) }));
        assert_eq!(say("setFeedback", json!({})), None);
        let hello = json!({"event": "registerPropertyInspector", "uuid": "id1"}).to_string();
        assert_eq!(proto::context(&hello).unwrap().actionid, "id1");
    }
}
