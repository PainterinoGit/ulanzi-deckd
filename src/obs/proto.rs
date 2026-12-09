//! obs-websocket v5 messages (pure). https://github.com/obsproject/obs-websocket/blob/master/docs/generated/protocol.md
use serde_json::{json, Value};

/// Scenes (4) | Outputs (64) | Inputs (8) | Ui (1024: studio mode) | Filters (32) | SceneItems (128).
pub const EVENT_SUBSCRIPTIONS: u64 = 4 | 64 | 8 | 1024 | 32 | 128;
/// WebSocket close code for a wrong password.
pub const CLOSE_AUTH_FAILED: u16 = 4009;

#[derive(Debug, Clone, PartialEq)]
pub enum ObsEvent {
    Stream(bool),
    Record { active: bool, paused: bool },
    /// Answer to GetStreamStatus: also how long the stream has been running.
    StreamStatus { active: bool, ms: u64 },
    /// Answer to GetRecordStatus: recorded time so far (pauses not counted).
    RecordStatus { active: bool, paused: bool, ms: u64 },
    InputMute { uuid: String, name: String, muted: bool },
    StudioMode(bool),
    /// Current program scene.
    Scene(String),
    SceneItem { scene: String, id: u64, enabled: bool },
    Filter { source: String, filter: String, enabled: bool },
    Connected,
    Disconnected,
    AuthFailed,
}

/// base64(sha256(base64(sha256(password + salt)) + challenge))
pub fn auth_string(password: &str, salt: &str, challenge: &str) -> String {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    let b64 = base64::engine::general_purpose::STANDARD;
    let secret = b64.encode(Sha256::digest(format!("{password}{salt}")));
    b64.encode(Sha256::digest(format!("{secret}{challenge}")))
}

/// Identify (op 1) answering Hello (op 0); adds authentication when OBS asks for it.
pub fn identify(hello: &Value, password: Option<&str>) -> Value {
    let mut d = json!({"rpcVersion": 1, "eventSubscriptions": EVENT_SUBSCRIPTIONS});
    let auth = &hello["d"]["authentication"];
    if let (Some(salt), Some(challenge)) = (auth["salt"].as_str(), auth["challenge"].as_str()) {
        d["authentication"] = json!(auth_string(password.unwrap_or_default(), salt, challenge));
    }
    json!({"op": 1, "d": d})
}

pub fn request(id: &str, kind: &str, data: Value) -> Value {
    json!({"op": 6, "d": {"requestType": kind, "requestId": id, "requestData": data}})
}

/// Request ids that carry the key an answer belongs to (answers do not repeat the request data).
pub fn item_id(scene: &str, id: u64) -> String {
    format!("item:{}", json!([scene, id]))
}

pub fn filter_id(source: &str, filter: &str) -> String {
    format!("filter:{}", json!([source, filter]))
}

/// Events (op 5) and answers to the start-up queries (op 7). `GetInputMute` carries the input uuid in its request id ("mute:<uuid>").
pub fn parse(msg: &Value) -> Option<ObsEvent> {
    let d = &msg["d"];
    let flag = |v: &Value, k: &str| v[k].as_bool().unwrap_or(false);
    match msg["op"].as_u64()? {
        5 => {
            let e = &d["eventData"];
            Some(match d["eventType"].as_str()? {
                "StreamStateChanged" => ObsEvent::Stream(flag(e, "outputActive")),
                "RecordStateChanged" => ObsEvent::Record {
                    active: flag(e, "outputActive"),
                    paused: e["outputState"] == "OBS_WEBSOCKET_OUTPUT_PAUSED",
                },
                "InputMuteStateChanged" => ObsEvent::InputMute {
                    uuid: e["inputUuid"].as_str().unwrap_or_default().into(),
                    name: e["inputName"].as_str().unwrap_or_default().into(),
                    muted: flag(e, "inputMuted"),
                },
                "SceneItemEnableStateChanged" => ObsEvent::SceneItem {
                    scene: e["sceneName"].as_str()?.into(),
                    id: e["sceneItemId"].as_u64()?,
                    enabled: flag(e, "sceneItemEnabled"),
                },
                "SourceFilterEnableStateChanged" => ObsEvent::Filter {
                    source: e["sourceName"].as_str()?.into(),
                    filter: e["filterName"].as_str()?.into(),
                    enabled: flag(e, "filterEnabled"),
                },
                "StudioModeStateChanged" => ObsEvent::StudioMode(flag(e, "studioModeEnabled")),
                "CurrentProgramSceneChanged" => ObsEvent::Scene(e["sceneName"].as_str()?.into()),
                _ => return None,
            })
        }
        7 if flag(&d["requestStatus"], "result") => {
            let r = &d["responseData"];
            Some(match d["requestType"].as_str()? {
                "GetStreamStatus" => ObsEvent::StreamStatus { active: flag(r, "outputActive"), ms: r["outputDuration"].as_u64().unwrap_or(0) },
                "GetRecordStatus" => ObsEvent::RecordStatus {
                    active: flag(r, "outputActive"),
                    paused: flag(r, "outputPaused"),
                    ms: r["outputDuration"].as_u64().unwrap_or(0),
                },
                "GetInputMute" => ObsEvent::InputMute {
                    uuid: d["requestId"].as_str()?.strip_prefix("mute:")?.into(),
                    name: String::new(),
                    muted: flag(r, "inputMuted"),
                },
                "GetSceneItemEnabled" => {
                    let key: Value = serde_json::from_str(d["requestId"].as_str()?.strip_prefix("item:")?).ok()?;
                    ObsEvent::SceneItem { scene: key[0].as_str()?.into(), id: key[1].as_u64()?, enabled: flag(r, "sceneItemEnabled") }
                }
                "GetSourceFilter" => {
                    let key: Value = serde_json::from_str(d["requestId"].as_str()?.strip_prefix("filter:")?).ok()?;
                    ObsEvent::Filter { source: key[0].as_str()?.into(), filter: key[1].as_str()?.into(), enabled: flag(r, "filterEnabled") }
                }
                "GetStudioModeEnabled" => ObsEvent::StudioMode(flag(r, "studioModeEnabled")),
                "GetCurrentProgramScene" => ObsEvent::Scene(r["currentProgramSceneName"].as_str().or(r["sceneName"].as_str())?.into()),
                _ => return None,
            })
        }
        _ => None,
    }
}

/// OBS answers 207 while it is still loading: the request must be sent again later.
pub fn not_ready(msg: &Value) -> bool {
    msg["op"] == 7 && msg["d"]["requestStatus"]["code"] == 207
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_matches_reference() {
        // Expected value computed independently with Python hashlib/base64 (plan 3, task 1).
        assert_eq!(auth_string("supersecretpassword", "c2FsdA==", "Y2hhbGxlbmdl"), "XYxXwbnmTC97sv4MQ/ctMJSfqozXAc1S3sXchkAKIyY=");
    }

    #[test]
    fn identify_with_and_without_auth() {
        let open = json!({"op": 0, "d": {"rpcVersion": 1}});
        let id = identify(&open, Some("pw"));
        assert_eq!(id["op"], 1);
        assert_eq!(id["d"]["rpcVersion"], 1);
        assert_eq!(id["d"]["eventSubscriptions"], EVENT_SUBSCRIPTIONS);
        assert!(id["d"].get("authentication").is_none());
        let locked = json!({"op": 0, "d": {"rpcVersion": 1, "authentication": {"salt": "c2FsdA==", "challenge": "Y2hhbGxlbmdl"}}});
        assert_eq!(identify(&locked, Some("supersecretpassword"))["d"]["authentication"], "XYxXwbnmTC97sv4MQ/ctMJSfqozXAc1S3sXchkAKIyY=");
    }

    #[test]
    fn item_and_filter_events_and_answers() {
        let ev = |t: &str, d: Value| json!({"op": 5, "d": {"eventType": t, "eventData": d}});
        assert_eq!(parse(&ev("SceneItemEnableStateChanged", json!({"sceneName": "A:b", "sceneItemId": 3, "sceneItemEnabled": true}))),
                   Some(ObsEvent::SceneItem { scene: "A:b".into(), id: 3, enabled: true }));
        assert_eq!(parse(&ev("SourceFilterEnableStateChanged", json!({"sourceName": "Cam", "filterName": "Blur", "filterEnabled": false}))),
                   Some(ObsEvent::Filter { source: "Cam".into(), filter: "Blur".into(), enabled: false }));
        let ans = |t: &str, id: String, r: Value| json!({"op": 7, "d": {"requestType": t, "requestId": id, "requestStatus": {"result": true}, "responseData": r}});
        assert_eq!(parse(&ans("GetSceneItemEnabled", item_id("A:b", 3), json!({"sceneItemEnabled": true}))),
                   Some(ObsEvent::SceneItem { scene: "A:b".into(), id: 3, enabled: true }));
        assert_eq!(parse(&ans("GetSourceFilter", filter_id("Cam", "Blur"), json!({"filterEnabled": true}))),
                   Some(ObsEvent::Filter { source: "Cam".into(), filter: "Blur".into(), enabled: true }));
    }

    #[test]
    fn request_shape() {
        let r = request("7", "SetCurrentProgramScene", json!({"sceneName": "Intro 2"}));
        assert_eq!(r, json!({"op": 6, "d": {"requestType": "SetCurrentProgramScene", "requestId": "7", "requestData": {"sceneName": "Intro 2"}}}));
    }

    #[test]
    fn parse_events() {
        let ev = |t: &str, d: Value| json!({"op": 5, "d": {"eventType": t, "eventIntent": 64, "eventData": d}});
        assert_eq!(parse(&ev("StreamStateChanged", json!({"outputActive": true, "outputState": "OBS_WEBSOCKET_OUTPUT_STARTED"}))), Some(ObsEvent::Stream(true)));
        assert_eq!(parse(&ev("RecordStateChanged", json!({"outputActive": true, "outputState": "OBS_WEBSOCKET_OUTPUT_PAUSED"}))),
                   Some(ObsEvent::Record { active: true, paused: true }));
        assert_eq!(parse(&ev("RecordStateChanged", json!({"outputActive": true, "outputState": "OBS_WEBSOCKET_OUTPUT_RESUMED"}))),
                   Some(ObsEvent::Record { active: true, paused: false }));
        assert_eq!(parse(&ev("InputMuteStateChanged", json!({"inputName": "Mic", "inputUuid": "u1", "inputMuted": true}))),
                   Some(ObsEvent::InputMute { uuid: "u1".into(), name: "Mic".into(), muted: true }));
        assert_eq!(parse(&ev("StudioModeStateChanged", json!({"studioModeEnabled": true}))), Some(ObsEvent::StudioMode(true)));
        assert_eq!(parse(&ev("SceneNameChanged", json!({}))), None);
    }

    #[test]
    fn parse_scene() {
        let ev = json!({"op": 5, "d": {"eventType": "CurrentProgramSceneChanged", "eventIntent": 4, "eventData": {"sceneName": "BRB", "sceneUuid": "u"}}});
        assert_eq!(parse(&ev), Some(ObsEvent::Scene("BRB".into())));
        let resp = json!({"op": 7, "d": {"requestType": "GetCurrentProgramScene", "requestId": "c", "requestStatus": {"result": true, "code": 100},
                                         "responseData": {"currentProgramSceneName": "Fullcam", "sceneName": "Fullcam"}}});
        assert_eq!(parse(&resp), Some(ObsEvent::Scene("Fullcam".into())));
        assert_ne!(EVENT_SUBSCRIPTIONS & 4, 0, "Scenes events must be subscribed");
    }

    #[test]
    fn not_ready_is_detected() {
        let r = json!({"op": 7, "d": {"requestType": "GetStreamStatus", "requestId": "s", "requestStatus": {"result": false, "code": 207, "comment": "OBS is not ready to perform the request."}}});
        assert!(not_ready(&r));
        let other = json!({"op": 7, "d": {"requestType": "X", "requestId": "1", "requestStatus": {"result": false, "code": 600}}});
        assert!(!not_ready(&other));
    }

    #[test]
    fn parse_startup_answers() {
        let resp = |t: &str, id: &str, d: Value| json!({"op": 7, "d": {"requestType": t, "requestId": id, "requestStatus": {"result": true, "code": 100}, "responseData": d}});
        assert_eq!(parse(&resp("GetStreamStatus", "s", json!({"outputActive": true, "outputDuration": 61000}))),
                   Some(ObsEvent::StreamStatus { active: true, ms: 61000 }));
        assert_eq!(parse(&resp("GetRecordStatus", "r", json!({"outputActive": true, "outputPaused": true, "outputDuration": 5000}))),
                   Some(ObsEvent::RecordStatus { active: true, paused: true, ms: 5000 }));
        assert_eq!(parse(&resp("GetInputMute", "mute:u1", json!({"inputMuted": false}))),
                   Some(ObsEvent::InputMute { uuid: "u1".into(), name: String::new(), muted: false }));
        assert_eq!(parse(&resp("GetStudioModeEnabled", "m", json!({"studioModeEnabled": false}))), Some(ObsEvent::StudioMode(false)));
        let failed = json!({"op": 7, "d": {"requestType": "GetInputMute", "requestId": "mute:x", "requestStatus": {"result": false, "code": 600}}});
        assert_eq!(parse(&failed), None);
    }
}
