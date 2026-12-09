//! obs-websocket client on its own thread: reconnects every 5 s, commands in, events out.
use super::proto::{self, ObsEvent};
use serde_json::Value;
use std::sync::mpsc::{Receiver, Sender};

pub struct ObsClient {
    commands: Sender<(String, Value)>,
    events: Receiver<ObsEvent>,
}

/// Where to connect: ("ws://127.0.0.1:4455", password). None = OBS WebSocket off or not configured.
pub type ConnectInfo = Box<dyn Fn() -> Option<(String, Option<String>)> + Send>;

impl ObsClient {
    /// `mute_inputs`: input uuids of the Mic keys, queried right after connecting.
    pub fn start(connect: ConnectInfo, mute_inputs: Vec<String>) -> ObsClient {
        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();
        let (ev_tx, ev_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || run(connect, mute_inputs, cmd_rx, ev_tx));
        ObsClient { commands: cmd_tx, events: ev_rx }
    }

    /// Request (`kind` = obs-websocket request type). "SetScene" picks program or preview by studio mode.
    pub fn send(&self, kind: &str, data: Value) {
        let _ = self.commands.send((kind.to_string(), data));
    }

    /// Events since the last call, non-blocking.
    pub fn events(&self) -> Vec<ObsEvent> {
        self.events.try_iter().collect()
    }
}

/// Reads port and password from OBS's own config, at every connect (never stored or logged).
pub fn obs_config() -> Option<(String, Option<String>)> {
    let path = std::path::PathBuf::from(std::env::var("APPDATA").ok()?).join(r"obs-studio\plugin_config\obs-websocket\config.json");
    let c: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    if c["server_enabled"] == false {
        return None;
    }
    let port = c["server_port"].as_u64().unwrap_or(4455);
    let pw = if c["auth_required"] == true { c["server_password"].as_str().map(str::to_string) } else { None };
    Some((format!("ws://127.0.0.1:{port}"), pw))
}

#[derive(PartialEq, Clone, Copy, Debug)]
enum Status {
    Offline,
    Connected,
    AuthFailed,
}

fn run(connect: ConnectInfo, mute_inputs: Vec<String>, commands: Receiver<(String, Value)>, events: Sender<ObsEvent>) {
    let mut last = Status::Offline;
    loop {
        let status = match connect() {
            Some((url, pw)) => session(&url, pw.as_deref(), &mute_inputs, &commands, &events),
            None => Status::Offline,
        };
        // A session that ran ends as "Connected"; report every end of a session, but other states only on change.
        if status == Status::Connected || status != last {
            tracing::info!("OBS: {}", match status { Status::Connected => "disconnected", Status::Offline => "not reachable", Status::AuthFailed => "authentication rejected" });
            let ev = if status == Status::AuthFailed { ObsEvent::AuthFailed } else { ObsEvent::Disconnected };
            if events.send(ev).is_err() {
                return; // deckd is shutting down
            }
        }
        last = status;
        while commands.try_recv().is_ok() {} // presses while OBS was away are dropped, not replayed later
        std::thread::sleep(std::time::Duration::from_secs(5));
    }
}

type Ws = tungstenite::WebSocket<std::net::TcpStream>;

/// Handshake limit: a port that accepts but never answers must not hang the client.
const HANDSHAKE: std::time::Duration = std::time::Duration::from_secs(2);

fn open(url: &str) -> Option<Ws> {
    use std::net::ToSocketAddrs;
    let addr = url.strip_prefix("ws://")?.to_socket_addrs().ok()?.next()?;
    let tcp = std::net::TcpStream::connect_timeout(&addr, HANDSHAKE).ok()?;
    tcp.set_read_timeout(Some(HANDSHAKE)).ok()?;
    tcp.set_write_timeout(Some(HANDSHAKE)).ok()?;
    tungstenite::client(url, tcp).ok().map(|(ws, _)| ws)
}

/// One connection; returns why it ended.
fn session(url: &str, pw: Option<&str>, mute_inputs: &[String], commands: &Receiver<(String, Value)>,
           events: &Sender<ObsEvent>) -> Status {
    let Some(mut ws) = open(url) else { return Status::Offline };
    let send = |ws: &mut Ws, v: Value| ws.send(tungstenite::Message::text(v.to_string())).is_ok();
    let Some(hello) = read(&mut ws).ok().flatten() else { return Status::Offline };
    if !send(&mut ws, proto::identify(&hello, pw)) {
        return Status::Offline;
    }
    match read(&mut ws) {
        Ok(Some(m)) if m["op"] == 2 => {}
        Err(Some(code)) if code == proto::CLOSE_AUTH_FAILED => return Status::AuthFailed,
        _ => return Status::Offline,
    }
    // Identified: from now on short reads so queued commands go out quickly.
    let _ = ws.get_mut().set_read_timeout(Some(std::time::Duration::from_millis(100)));
    let _ = events.send(ObsEvent::Connected);
    let mut startup = vec![("s".to_string(), "GetStreamStatus", serde_json::json!({})),
                           ("r".to_string(), "GetRecordStatus", serde_json::json!({})),
                           ("m".to_string(), "GetStudioModeEnabled", serde_json::json!({})),
                           ("c".to_string(), "GetCurrentProgramScene", serde_json::json!({}))];
    startup.extend(mute_inputs.iter().map(|u| (format!("mute:{u}"), "GetInputMute", serde_json::json!({"inputUuid": u}))));
    for (id, kind, data) in &startup {
        send(&mut ws, proto::request(id, kind, data.clone()));
    }

    let (mut studio, mut next_id) = (false, 0u64);
    // Start-up queries OBS answered "not ready" (207, still loading): asked again after a second.
    let mut retry: Vec<String> = Vec::new();
    let mut retry_at = std::time::Instant::now();
    loop {
        if !retry.is_empty() && std::time::Instant::now() >= retry_at {
            for (id, kind, data) in startup.iter().filter(|(id, ..)| retry.contains(id)) {
                send(&mut ws, proto::request(id, kind, data.clone()));
            }
            retry.clear();
        }
        while let Ok((kind, mut data)) = commands.try_recv() {
            let kind = match kind.as_str() {
                "SetScene" => {
                    let preview = studio && data["target"] == "preview";
                    data.as_object_mut().map(|o| o.remove("target"));
                    if preview { "SetCurrentPreviewScene".to_string() } else { "SetCurrentProgramScene".to_string() }
                }
                _ => kind,
            };
            next_id += 1;
            let id = match kind.as_str() {
                "GetSceneItemEnabled" => proto::item_id(data["sceneName"].as_str().unwrap_or_default(), data["sceneItemId"].as_u64().unwrap_or_default()),
                "GetSourceFilter" => proto::filter_id(data["sourceName"].as_str().unwrap_or_default(), data["filterName"].as_str().unwrap_or_default()),
                _ => next_id.to_string(),
            };
            if !send(&mut ws, proto::request(&id, &kind, data)) {
                return Status::Connected;
            }
        }
        match read(&mut ws) {
            Ok(Some(m)) if proto::not_ready(&m) => {
                if let Some(id) = m["d"]["requestId"].as_str().filter(|id| startup.iter().any(|(s, ..)| s == id)) {
                    retry.push(id.to_string());
                    retry_at = std::time::Instant::now() + std::time::Duration::from_secs(1);
                }
            }
            Ok(Some(m)) => {
                if m["op"] == 7 && m["d"]["requestStatus"]["result"] == false {
                    tracing::warn!("OBS {} failed (code {}): {}", m["d"]["requestType"], m["d"]["requestStatus"]["code"], m["d"]["requestStatus"]["comment"]);
                }
                if let Some(e) = proto::parse(&m) {
                    if let ObsEvent::StudioMode(s) = e {
                        studio = s;
                    }
                    if events.send(e).is_err() {
                        return Status::Connected;
                    }
                }
            }
            Ok(None) => {} // read timeout: go check commands
            Err(_) => return Status::Connected, // closed: report Disconnected, reconnect
        }
    }
}

/// The editor's server thread waits for a list: all of it within this.
const QUERY_LIMIT: std::time::Duration = std::time::Duration::from_millis(2500);

/// One short connection for the editor: the `responseData` of each request, in order.
pub fn query(connect: &ConnectInfo, requests: &[&str]) -> anyhow::Result<Vec<Value>> {
    query_with(connect, &requests.iter().map(|k| (*k, serde_json::json!({}))).collect::<Vec<_>>())
}

/// Like `query`, with request data.
pub fn query_with(connect: &ConnectInfo, requests: &[(&str, Value)]) -> anyhow::Result<Vec<Value>> {
    let (url, pw) = connect().ok_or_else(|| anyhow::anyhow!("OBS WebSocket is off"))?;
    let end = std::time::Instant::now() + QUERY_LIMIT;
    let mut ws = open(&url).ok_or_else(|| anyhow::anyhow!("OBS not reachable"))?;
    let send = |ws: &mut Ws, v: Value| ws.send(tungstenite::Message::text(v.to_string()));
    let next = |ws: &mut Ws| {
        let left = end.saturating_duration_since(std::time::Instant::now());
        anyhow::ensure!(!left.is_zero(), "OBS did not answer in time");
        ws.get_mut().set_read_timeout(Some(left))?;
        read(ws).ok().flatten().ok_or_else(|| anyhow::anyhow!("OBS did not answer"))
    };
    let hello = next(&mut ws)?;
    send(&mut ws, proto::identify(&hello, pw.as_deref()))?;
    anyhow::ensure!(next(&mut ws)?["op"] == 2, "OBS rejected the connection");
    requests.iter().enumerate().map(|(i, (kind, data))| {
        let id = format!("q{i}");
        send(&mut ws, proto::request(&id, kind, data.clone()))?;
        loop {
            let m = next(&mut ws)?;
            if m["op"] == 7 && m["d"]["requestId"] == id.as_str() {
                anyhow::ensure!(m["d"]["requestStatus"]["result"] == true, "OBS refused {kind}");
                return Ok(m["d"]["responseData"].clone());
            }
        }
    }).collect()
}

/// Next JSON text message. Ok(None) = read timeout; Err(close code) = connection closed.
fn read(ws: &mut Ws) -> Result<Option<Value>, Option<u16>> {
    use tungstenite::{Error, Message};
    loop {
        match ws.read() {
            Ok(Message::Text(t)) => return Ok(serde_json::from_str(&t).ok()),
            Ok(Message::Close(frame)) => return Err(frame.map(|f| f.code.into())),
            Ok(_) => continue,
            Err(Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => return Ok(None),
            Err(_) => return Err(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::net::TcpListener;
    use std::time::{Duration, Instant};
    use tungstenite::Message;

    fn wait_for(c: &ObsClient, want: impl Fn(&ObsEvent) -> bool) -> Vec<ObsEvent> {
        let (mut all, end) = (Vec::new(), Instant::now() + Duration::from_secs(5));
        while Instant::now() < end {
            all.extend(c.events());
            if all.iter().any(&want) {
                return all;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("event not seen, got {all:?}");
    }

    fn server() -> (TcpListener, String) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}", l.local_addr().unwrap());
        (l, url)
    }

    fn read_json(ws: &mut tungstenite::WebSocket<std::net::TcpStream>) -> Value {
        loop {
            if let Message::Text(t) = ws.read().unwrap() {
                return serde_json::from_str(&t).unwrap();
            }
        }
    }

    #[test]
    fn identifies_queries_relays_and_sends() {
        let (l, url) = server();
        let srv = std::thread::spawn(move || {
            let mut ws = tungstenite::accept(l.accept().unwrap().0).unwrap();
            ws.send(Message::text(json!({"op": 0, "d": {"rpcVersion": 1}}).to_string())).unwrap();
            assert_eq!(read_json(&mut ws)["op"], 1);
            ws.send(Message::text(json!({"op": 2, "d": {"negotiatedRpcVersion": 1}}).to_string())).unwrap();
            let mut kinds = Vec::new();
            while !kinds.contains(&"GetInputMute".to_string()) {
                let r = read_json(&mut ws);
                kinds.push(r["d"]["requestType"].as_str().unwrap().to_string());
                if r["d"]["requestType"] == "GetInputMute" {
                    assert_eq!(r["d"]["requestData"]["inputUuid"], "fc448a95");
                    assert_eq!(r["d"]["requestId"], "mute:fc448a95");
                }
            }
            assert!(kinds.contains(&"GetStreamStatus".to_string()) && kinds.contains(&"GetRecordStatus".to_string()));
            ws.send(Message::text(json!({"op": 5, "d": {"eventType": "StreamStateChanged", "eventIntent": 64, "eventData": {"outputActive": true}}}).to_string())).unwrap();
            loop {
                let r = read_json(&mut ws);
                if r["d"]["requestType"] == "ToggleRecord" {
                    return;
                }
            }
        });
        let c = ObsClient::start(Box::new(move || Some((url.clone(), None))), vec!["fc448a95".into()]);
        let ev = wait_for(&c, |e| *e == ObsEvent::Stream(true));
        assert!(ev.contains(&ObsEvent::Connected));
        c.send("ToggleRecord", json!({}));
        srv.join().unwrap();
    }

    #[test]
    fn query_returns_scene_list() {
        let (l, url) = server();
        let srv = std::thread::spawn(move || {
            let mut ws = tungstenite::accept(l.accept().unwrap().0).unwrap();
            ws.send(Message::text(json!({"op": 0, "d": {"rpcVersion": 1}}).to_string())).unwrap();
            read_json(&mut ws);
            ws.send(Message::text(json!({"op": 2, "d": {}}).to_string())).unwrap();
            let r = read_json(&mut ws);
            assert_eq!(r["d"]["requestType"], "GetSceneList");
            // An event in between must not be taken for the answer.
            ws.send(Message::text(json!({"op": 5, "d": {"eventType": "CurrentProgramSceneChanged", "eventData": {}}}).to_string())).unwrap();
            ws.send(Message::text(json!({"op": 7, "d": {"requestType": "GetSceneList", "requestId": r["d"]["requestId"],
                "requestStatus": {"result": true, "code": 100}, "responseData": {"scenes": [{"sceneName": "Intro"}]}}}).to_string())).unwrap();
            let _ = ws.read();
        });
        let connect: ConnectInfo = Box::new(move || Some((url.clone(), None)));
        let r = query(&connect, &["GetSceneList"]).unwrap();
        assert_eq!(r[0]["scenes"][0]["sceneName"], "Intro");
        srv.join().unwrap();
    }

    #[test]
    fn query_without_obs_is_error_quickly() {
        let t = Instant::now();
        let off: ConnectInfo = Box::new(|| None);
        assert!(query(&off, &["GetSceneList"]).is_err());
        let (l, url) = server(); // accepts, never answers
        let silent: ConnectInfo = Box::new(move || Some((url.clone(), None)));
        assert!(query(&silent, &["GetSceneList"]).is_err());
        assert!(t.elapsed() < Duration::from_secs(6), "{:?}", t.elapsed());
        drop(l);
    }

    #[test]
    fn a_sluggish_obs_does_not_hold_the_editor() {
        let (l, url) = server();
        let _srv = std::thread::spawn(move || {
            let mut ws = tungstenite::accept(l.accept().unwrap().0).unwrap();
            std::thread::sleep(Duration::from_millis(1500));
            let _ = ws.send(Message::text(json!({"op": 0, "d": {}}).to_string()));
            let _ = ws.read();
            std::thread::sleep(Duration::from_millis(1500));
            let _ = ws.send(Message::text(json!({"op": 2, "d": {}}).to_string()));
            let _ = ws.read();
        });
        let t = Instant::now();
        let connect: ConnectInfo = Box::new(move || Some((url.clone(), None)));
        assert!(query(&connect, &["GetSceneList"]).is_err());
        assert!(t.elapsed() < Duration::from_millis(2900), "{:?}", t.elapsed());
    }

    #[test]
    fn startup_queries_are_retried_while_obs_is_loading() {
        let (l, url) = server();
        let srv = std::thread::spawn(move || {
            let mut ws = tungstenite::accept(l.accept().unwrap().0).unwrap();
            ws.send(Message::text(json!({"op": 0, "d": {"rpcVersion": 1}}).to_string())).unwrap();
            read_json(&mut ws);
            ws.send(Message::text(json!({"op": 2, "d": {}}).to_string())).unwrap();
            let mut asked = 0;
            loop {
                let r = read_json(&mut ws);
                let (kind, id) = (r["d"]["requestType"].clone(), r["d"]["requestId"].clone());
                if kind == "GetCurrentProgramScene" {
                    asked += 1;
                    let answer = if asked == 1 {
                        json!({"op": 7, "d": {"requestType": kind, "requestId": id, "requestStatus": {"result": false, "code": 207}}})
                    } else {
                        json!({"op": 7, "d": {"requestType": kind, "requestId": id, "requestStatus": {"result": true, "code": 100}, "responseData": {"currentProgramSceneName": "BRB"}}})
                    };
                    ws.send(Message::text(answer.to_string())).unwrap();
                    if asked == 2 {
                        let _ = ws.read();
                        return;
                    }
                }
            }
        });
        let c = ObsClient::start(Box::new(move || Some((url.clone(), None))), vec![]);
        wait_for(&c, |e| *e == ObsEvent::Scene("BRB".into()));
        drop(c);
        let _ = srv;
    }

    #[test]
    fn wrong_password_reports_auth_failed() {
        let (l, url) = server();
        std::thread::spawn(move || {
            let mut ws = tungstenite::accept(l.accept().unwrap().0).unwrap();
            ws.send(Message::text(json!({"op": 0, "d": {"rpcVersion": 1, "authentication": {"salt": "c2FsdA==", "challenge": "Y2hhbGxlbmdl"}}}).to_string())).unwrap();
            let id = read_json(&mut ws);
            assert!(id["d"]["authentication"].is_string());
            ws.close(Some(tungstenite::protocol::CloseFrame { code: proto::CLOSE_AUTH_FAILED.into(), reason: "Authentication failed.".into() })).unwrap();
            let _ = ws.read();
        });
        let c = ObsClient::start(Box::new(move || Some((url.clone(), Some("wrong".into())))), vec![]);
        wait_for(&c, |e| *e == ObsEvent::AuthFailed);
    }

    #[test]
    fn silent_server_does_not_hang_the_client() {
        // Port accepts TCP but never speaks WebSocket (e.g. OBS still starting): the session must give up.
        let (l, url) = server();
        let _hold = std::thread::spawn(move || {
            let s = l.accept().unwrap().0;
            std::thread::sleep(Duration::from_secs(10));
            drop(s);
        });
        let (_tx, rx) = std::sync::mpsc::channel();
        let (ev_tx, _ev_rx) = std::sync::mpsc::channel();
        let start = Instant::now();
        assert_eq!(session(&url, None, &[], &rx, &ev_tx), Status::Offline);
        assert!(start.elapsed() < Duration::from_secs(4), "took {:?}", start.elapsed());
    }

    #[test]
    fn no_obs_means_no_events() {
        let c = ObsClient::start(Box::new(|| None), vec![]);
        std::thread::sleep(Duration::from_millis(100));
        assert!(c.events().is_empty());
    }
}

/// Manual checks against the running OBS; never print the stream key.
///   cargo test obs_live -- --ignored --nocapture
#[cfg(test)]
mod obs_live {
    use super::*;

    fn call(ws: &mut Ws, kind: &str, data: Value) -> Value {
        ws.send(tungstenite::Message::text(proto::request("x", kind, data).to_string())).unwrap();
        loop {
            if let Ok(Some(m)) = read(ws)
                && m["op"] == 7 {
                    return m["d"].clone();
                }
        }
    }

    fn connect() -> Ws {
        let (url, pw) = obs_config().expect("obs-websocket config");
        let mut ws = open(&url).expect("OBS reachable");
        let hello = read(&mut ws).unwrap().unwrap();
        ws.send(tungstenite::Message::text(proto::identify(&hello, pw.as_deref()).to_string())).unwrap();
        assert_eq!(read(&mut ws).unwrap().unwrap()["op"], 2, "identified");
        ws
    }

    /// Bandwidth test mode on (true) or off (false): Twitch receives the stream but does not publish it.
    fn bwtest(on: bool) {
        let mut ws = connect();
        let r = call(&mut ws, "GetStreamServiceSettings", serde_json::json!({}));
        let kind = r["responseData"]["streamServiceType"].clone();
        let mut s = r["responseData"]["streamServiceSettings"].clone();
        let keys: Vec<&String> = s.as_object().unwrap().keys().collect();
        println!("service {kind}, settings fields {keys:?}, service {:?}, bwtest before {:?}", s["service"], s["bwtest"]);
        s["bwtest"] = Value::Bool(on);
        let r = call(&mut ws, "SetStreamServiceSettings", serde_json::json!({"streamServiceType": kind, "streamServiceSettings": s}));
        println!("set: {}", r["requestStatus"]);
        let r = call(&mut ws, "GetStreamServiceSettings", serde_json::json!({}));
        println!("bwtest now {:?}", r["responseData"]["streamServiceSettings"]["bwtest"]);
    }

    #[test]
    #[ignore]
    fn obs_live_bwtest_on() { bwtest(true) }

    #[test]
    #[ignore]
    fn obs_live_bwtest_off() { bwtest(false) }
}
