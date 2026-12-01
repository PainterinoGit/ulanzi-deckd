//! Discord RPC over the local named pipe: frame = op (u32 LE), length (u32 LE), JSON.
use serde_json::{json, Value};

pub const OP_HANDSHAKE: u32 = 0;
pub const OP_FRAME: u32 = 1;
pub const OP_CLOSE: u32 = 2;

pub fn encode(op: u32, body: &Value) -> Vec<u8> {
    let json = serde_json::to_vec(body).expect("Value serializes");
    let mut out = Vec::with_capacity(8 + json.len());
    out.extend_from_slice(&op.to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&json);
    out
}

/// One frame from the start of `buf`: (op, body, bytes used). None until the frame is complete.
pub fn decode(buf: &[u8]) -> Option<(u32, Value, usize)> {
    let head: [u8; 8] = buf.get(..8)?.try_into().ok()?;
    let op = u32::from_le_bytes(head[..4].try_into().ok()?);
    let len = u32::from_le_bytes(head[4..].try_into().ok()?) as usize;
    let body = buf.get(8..8 + len)?;
    // A broken body must not stall the stream: skip it as Null.
    Some((op, serde_json::from_slice(body).unwrap_or(Value::Null), 8 + len))
}

pub fn command(cmd: &str, args: Value, nonce: u64) -> Value {
    json!({"cmd": cmd, "args": args, "nonce": nonce.to_string()})
}

pub fn subscribe(evt: &str, args: Value, nonce: u64) -> Value {
    json!({"cmd": "SUBSCRIBE", "evt": evt, "args": args, "nonce": nonce.to_string()})
}

#[derive(Debug, PartialEq)]
pub enum Msg {
    /// Answer to our command with this nonce; `error` set when Discord refused it.
    Reply { nonce: u64, data: Value, error: Option<String> },
    /// Something happened (READY, VOICE_SETTINGS_UPDATE, ...).
    Event { evt: String, data: Value },
    /// Discord closed the connection (bad client id, ...).
    Close(String),
}

pub fn parse(op: u32, body: Value) -> Option<Msg> {
    if op == OP_CLOSE {
        return Some(Msg::Close(body["message"].as_str().unwrap_or("closed").to_string()));
    }
    let nonce = body["nonce"].as_str().and_then(|n| n.parse().ok());
    let evt = body["evt"].as_str();
    match (nonce, evt) {
        (Some(nonce), Some("ERROR")) => Some(Msg::Reply {
            nonce,
            error: Some(format!("{} ({})", body["data"]["message"].as_str().unwrap_or("error"), body["data"]["code"])),
            data: Value::Null,
        }),
        (Some(nonce), _) => Some(Msg::Reply { nonce, data: body["data"].clone(), error: None }),
        (None, Some(evt)) => Some(Msg::Event { evt: evt.to_string(), data: body["data"].clone() }),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_roundtrip_and_partial() {
        let f = encode(OP_FRAME, &json!({"a": 1}));
        assert_eq!(decode(&f), Some((OP_FRAME, json!({"a": 1}), f.len())));
        assert_eq!(decode(&f[..f.len() - 1]), None);
        assert_eq!(decode(&f[..5]), None);
    }

    #[test]
    fn two_frames_back_to_back() {
        let mut buf = encode(OP_FRAME, &json!({"n": 1}));
        let first = buf.len();
        buf.extend(encode(OP_FRAME, &json!({"n": 2})));
        let (_, a, used) = decode(&buf).unwrap();
        assert_eq!((a, used), (json!({"n": 1}), first));
        assert_eq!(decode(&buf[used..]).unwrap().1, json!({"n": 2}));
    }

    #[test]
    fn reply_error_event_close() {
        assert_eq!(parse(OP_FRAME, json!({"cmd": "GET_VOICE_SETTINGS", "nonce": "7", "data": {"mute": true}})),
            Some(Msg::Reply { nonce: 7, data: json!({"mute": true}), error: None }));
        let Some(Msg::Reply { nonce: 8, error: Some(e), .. }) =
            parse(OP_FRAME, json!({"cmd": "TOGGLE_VIDEO", "evt": "ERROR", "nonce": "8", "data": {"code": 4006, "message": "Not authenticated"}}))
        else { panic!() };
        assert!(e.contains("Not authenticated") && e.contains("4006"));
        assert_eq!(parse(OP_FRAME, json!({"cmd": "DISPATCH", "evt": "VIDEO_STATE_UPDATE", "nonce": null, "data": {"active": true}})),
            Some(Msg::Event { evt: "VIDEO_STATE_UPDATE".into(), data: json!({"active": true}) }));
        assert_eq!(parse(OP_CLOSE, json!({"code": 4000, "message": "Invalid Client ID"})), Some(Msg::Close("Invalid Client ID".into())));
    }

    #[test]
    fn command_has_string_nonce() {
        assert_eq!(command("TOGGLE_VIDEO", json!({}), 3)["nonce"], "3");
        assert_eq!(subscribe("VOICE_SETTINGS_UPDATE", json!({}), 4)["evt"], "VOICE_SETTINGS_UPDATE");
    }
}
