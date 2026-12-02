//! Twitch Helix: stream marker + clip for the Clip key, device-code login. Blocking HTTP on a worker thread.
use super::store::{self, Tokens};
use serde_json::Value;
use std::path::PathBuf;

pub const SCOPES: &str = "channel:manage:broadcast clips:edit";

pub struct Twitch {
    pub api: String, // https://api.twitch.tv/helix
    pub id: String,  // https://id.twitch.tv/oauth2
    pub client_id: String,
    pub tokens: Tokens,
    pub token_path: PathBuf,
    user_id: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct Device {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub interval: u64,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false) // 401 must reach us for the refresh
        .timeout_global(Some(std::time::Duration::from_secs(10)))
        .build()
        .into()
}

/// (status, JSON body) of a response.
fn answer(r: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> anyhow::Result<(u16, Value)> {
    let mut r = r?;
    let status = r.status().as_u16();
    Ok((status, r.body_mut().read_json::<Value>().unwrap_or(Value::Null)))
}

fn tokens_from(v: &Value) -> Option<Tokens> {
    Some(Tokens { access: v["access_token"].as_str()?.into(), refresh: v["refresh_token"].as_str()?.into() })
}

impl Twitch {
    pub fn new(api: &str, id: &str, client_id: &str, tokens: Tokens, token_path: PathBuf) -> Self {
        Twitch { api: api.into(), id: id.into(), client_id: client_id.into(), tokens, token_path, user_id: None }
    }

    /// Helix call with the user token; one refresh + retry on 401.
    fn helix(&mut self, method: &str, path: &str, body: Option<Value>) -> anyhow::Result<Value> {
        for attempt in 0..2 {
            let url = format!("{}{path}", self.api);
            let auth = format!("Bearer {}", self.tokens.access);
            let a = agent();
            let r = match (method, &body) {
                ("GET", _) => a.get(&url).header("Authorization", &auth).header("Client-Id", &self.client_id).call(),
                (_, Some(b)) => a.post(&url).header("Authorization", &auth).header("Client-Id", &self.client_id).send_json(b),
                _ => a.post(&url).header("Authorization", &auth).header("Client-Id", &self.client_id).send_empty(),
            };
            let (status, v) = answer(r)?;
            match status {
                200..=299 => return Ok(v),
                401 if attempt == 0 => self.refresh()?,
                // Path without the query: it holds the user's Twitch ID, and this text reaches the log.
                _ => anyhow::bail!("Twitch {method} {}: {status} {}", path.split('?').next().unwrap_or(path), v["message"]),
            }
        }
        anyhow::bail!("Twitch: still unauthorized after refresh, log in again (deckd --twitch-login)")
    }

    fn refresh(&mut self) -> anyhow::Result<()> {
        let r = agent().post(format!("{}/token", self.id)).send_form([
            ("grant_type", "refresh_token"), ("refresh_token", self.tokens.refresh.as_str()), ("client_id", self.client_id.as_str()),
        ]);
        let (status, v) = answer(r)?;
        self.tokens = tokens_from(&v).ok_or_else(|| anyhow::anyhow!("Twitch refresh failed ({status}): log in again (deckd --twitch-login)"))?;
        store::save(&self.token_path, &self.tokens)
    }

    /// Marker at the current stream position + a clip of the live stream. Refreshes the token once on 401.
    pub fn clip_and_marker(&mut self) -> anyhow::Result<()> {
        if self.user_id.is_none() {
            let v = self.helix("GET", "/users", None)?;
            self.user_id = Some(v["data"][0]["id"].as_str().ok_or_else(|| anyhow::anyhow!("Twitch: no user id"))?.into());
        }
        let uid = self.user_id.clone().expect("set above");
        // Clip first: it is the valuable part, and markers fail when past broadcasts are turned off.
        self.helix("POST", &format!("/clips?broadcaster_id={uid}"), None)?;
        if let Err(e) = self.helix("POST", "/streams/markers", Some(serde_json::json!({"user_id": uid, "description": "deckd clip"}))) {
            tracing::warn!("Twitch marker: {e:#}");
        }
        Ok(())
    }
}

pub fn device_start(id: &str, client_id: &str) -> anyhow::Result<Device> {
    let (status, v) = answer(agent().post(format!("{id}/device")).send_form([("client_id", client_id), ("scopes", SCOPES)]))?;
    let s = |k: &str| v[k].as_str().map(str::to_string).ok_or_else(|| anyhow::anyhow!("Twitch device login failed ({status}): {}", v["message"]));
    Ok(Device { device_code: s("device_code")?, user_code: s("user_code")?, verification_uri: s("verification_uri")?, interval: v["interval"].as_u64().unwrap_or(5) })
}

/// Ok(None) while the user has not confirmed yet ("authorization_pending").
pub fn device_poll(id: &str, client_id: &str, device_code: &str) -> anyhow::Result<Option<Tokens>> {
    let (status, v) = answer(agent().post(format!("{id}/token")).send_form([
        ("client_id", client_id), ("scopes", SCOPES), ("device_code", device_code),
        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
    ]))?;
    if v["message"] == "authorization_pending" {
        return Ok(None);
    }
    tokens_from(&v).map(Some).ok_or_else(|| anyhow::anyhow!("Twitch login failed ({status}): {}", v["message"]))
}

/// Clip requests go to a thread: a slow Twitch must never block the deck.
pub struct TwitchWorker {
    tx: std::sync::mpsc::Sender<()>,
}

impl TwitchWorker {
    pub fn start(twitch: Option<Twitch>) -> TwitchWorker {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            let Some(mut t) = twitch else {
                for () in rx {
                    tracing::info!("Twitch: not logged in, clip only in OBS (deckd --twitch-login)");
                }
                return;
            };
            for () in rx {
                match t.clip_and_marker() {
                    Ok(()) => tracing::info!("Twitch: marker and clip created"),
                    Err(e) => tracing::warn!("Twitch: {e:#}"),
                }
            }
        });
        TwitchWorker { tx }
    }

    pub fn request_clip(&self) {
        let _ = self.tx.send(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::Receiver;
    use std::time::{Duration, Instant};

    /// Tiny HTTP server: answers each request with the next (status, body, delay) and reports "METHOD path\nheaders\n\nbody".
    fn serve(answers: Vec<(u16, &'static str, u64)>) -> (String, Receiver<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for (status, body, delay) in answers {
                let (mut s, _) = l.accept().unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut head = String::new();
                let mut len = 0;
                loop {
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    if line == "\r\n" { break; }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") { len = v.trim().parse().unwrap(); }
                    head.push_str(&line);
                }
                let mut b = vec![0; len];
                r.read_exact(&mut b).unwrap();
                tx.send(format!("{head}\n{}", String::from_utf8_lossy(&b))).unwrap();
                std::thread::sleep(Duration::from_millis(delay));
                let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        (base, rx)
    }

    fn twitch(base: &str, path: PathBuf) -> Twitch {
        Twitch::new(&format!("{base}/helix"), &format!("{base}/oauth2"), "cid",
                    Tokens { access: "acc".into(), refresh: "ref".into() }, path)
    }

    fn tmp(n: &str) -> PathBuf { std::env::temp_dir().join(format!("deckd-tw-{n}-{}.bin", std::process::id())) }

    #[test]
    fn marker_and_clip_requests() {
        let (base, rx) = serve(vec![(200, r#"{"data":[{"id":"42"}]}"#, 0), (200, r#"{"data":[{}]}"#, 0), (202, r#"{"data":[{"id":"c1"}]}"#, 0)]);
        twitch(&base, tmp("mc")).clip_and_marker().unwrap();
        let users = rx.recv().unwrap();
        assert!(users.starts_with("GET /helix/users "), "{users}");
        assert!(users.contains("authorization: Bearer acc") || users.contains("Authorization: Bearer acc"), "{users}");
        assert!(users.to_ascii_lowercase().contains("client-id: cid"));
        let clip = rx.recv().unwrap();
        assert!(clip.starts_with("POST /helix/clips?broadcaster_id=42 "), "{clip}");
        let marker = rx.recv().unwrap();
        assert!(marker.starts_with("POST /helix/streams/markers "), "{marker}");
        let body: Value = serde_json::from_str(marker.split("\n\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["user_id"], "42", "{marker}");
    }

    #[test]
    fn error_text_has_no_channel_id() {
        // The error goes to the log and into bug reports: the query holds the user's Twitch ID.
        let (base, _rx) = serve(vec![(200, r#"{"data":[{"id":"89825955"}]}"#, 0), (404, r#"{"message":"Channel offline."}"#, 0), (200, r#"{"data":[{}]}"#, 0)]);
        let e = format!("{:#}", twitch(&base, tmp("off")).clip_and_marker().unwrap_err());
        assert!(e.contains("Channel offline") && !e.contains("89825955"), "{e}");
    }

    #[test]
    fn failed_marker_does_not_block_clip() {
        // Twitch refuses markers when past broadcasts are off; the clip must still be made.
        let (base, rx) = serve(vec![(200, r#"{"data":[{"id":"42"}]}"#, 0), (202, r#"{"data":[{"id":"c1"}]}"#, 0), (400, r#"{"message":"vod off"}"#, 0)]);
        assert!(twitch(&base, tmp("mk")).clip_and_marker().is_ok());
        rx.recv().unwrap();
        assert!(rx.recv().unwrap().starts_with("POST /helix/clips?broadcaster_id=42 "));
        assert!(rx.recv().unwrap().starts_with("POST /helix/streams/markers "));
    }

    #[test]
    fn refresh_on_401_and_store_new_tokens() {
        let path = tmp("rf");
        let (base, rx) = serve(vec![(401, r#"{"status":401}"#, 0), (200, r#"{"access_token":"new","refresh_token":"r2"}"#, 0),
                                    (200, r#"{"data":[{"id":"42"}]}"#, 0), (200, r#"{"data":[{}]}"#, 0), (202, r#"{"data":[{}]}"#, 0)]);
        twitch(&base, path.clone()).clip_and_marker().unwrap();
        rx.recv().unwrap();
        let refresh = rx.recv().unwrap();
        assert!(refresh.starts_with("POST /oauth2/token ") && refresh.contains("grant_type=refresh_token"), "{refresh}");
        assert_eq!(store::load(&path), Some(Tokens { access: "new".into(), refresh: "r2".into() }));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn device_flow() {
        let (base, rx) = serve(vec![
            (200, r#"{"device_code":"dc","user_code":"ABCD-EFGH","verification_uri":"https://www.twitch.tv/activate?device-code=ABCD","interval":5,"expires_in":1800}"#, 0),
            (400, r#"{"status":400,"message":"authorization_pending"}"#, 0),
            (200, r#"{"access_token":"a","refresh_token":"r","scope":["clips:edit"]}"#, 0)]);
        let id = format!("{base}/oauth2");
        let d = device_start(&id, "cid").unwrap();
        assert_eq!(d.user_code, "ABCD-EFGH");
        assert!(rx.recv().unwrap().contains("scopes=channel%3Amanage%3Abroadcast+clips%3Aedit"));
        assert_eq!(device_poll(&id, "cid", &d.device_code).unwrap(), None);
        assert_eq!(device_poll(&id, "cid", &d.device_code).unwrap(), Some(Tokens { access: "a".into(), refresh: "r".into() }));
    }

    #[test]
    fn worker_does_not_block() {
        let (base, _rx) = serve(vec![(200, r#"{"data":[{"id":"42"}]}"#, 2000)]);
        let w = TwitchWorker::start(Some(twitch(&base, tmp("wk"))));
        let t = Instant::now();
        w.request_clip();
        assert!(t.elapsed() < Duration::from_millis(100));
    }
}

#[cfg(test)]
mod twitch_live {
    /// Manual check of the saved login (prints login, scopes, expiry; never the token):
    ///   cargo test twitch_live -- --ignored --nocapture
    #[test]
    #[ignore]
    fn twitch_live_validate() {
        let path = std::path::PathBuf::from(std::env::var("APPDATA").unwrap()).join(r"deckd\twitch.bin");
        let t: super::Tokens = crate::twitch::store::load(&path).expect("twitch.bin");
        let (status, v) = super::answer(super::agent().get("https://id.twitch.tv/oauth2/validate")
            .header("Authorization", &format!("OAuth {}", t.access)).call()).unwrap();
        println!("status {status}: login {} scopes {} expires_in {}", v["login"], v["scopes"], v["expires_in"]);
    }
}
