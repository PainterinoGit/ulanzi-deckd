//! Discord OAuth for local RPC: our own Discord app (client id + secret), tokens kept with DPAPI.
use serde_json::Value;

pub const API: &str = "https://discord.com/api";
/// Must match a redirect registered in the Discord app (the Ulanzi plugin used this one).
pub const REDIRECT: &str = "http://localhost:30910";
pub const SCOPES: [&str; 9] = ["identify", "rpc", "rpc.notifications.read", "rpc.screenshare.read", "rpc.screenshare.write",
    "rpc.video.read", "rpc.video.write", "rpc.voice.read", "rpc.voice.write"];

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Creds {
    pub client_id: String,
    pub secret: String,
    pub access: String,
    pub refresh: String,
}

// No Debug derive: a {:?} must never print the secret or tokens.
impl std::fmt::Debug for Creds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Creds {{ client_id: {}, .. }}", self.client_id)
    }
}

/// Token endpoint call; Ok((access, refresh)). Errors carry Discord's error text, never the secret.
fn token(api: &str, form: &[(&str, &str)]) -> anyhow::Result<(String, String)> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(10)))
        .build()
        .into();
    let mut r = agent.post(format!("{api}/oauth2/token")).send_form(form.iter().copied())?;
    let status = r.status().as_u16();
    let v: Value = r.body_mut().read_json().unwrap_or(Value::Null);
    match (v["access_token"].as_str(), v["refresh_token"].as_str()) {
        (Some(a), Some(rf)) if status == 200 => Ok((a.to_string(), rf.to_string())),
        _ => anyhow::bail!("Discord token request failed ({status}): {} {}", v["error"].as_str().unwrap_or("?"),
            v["error_description"].as_str().unwrap_or("")),
    }
}

/// Code from RPC AUTHORIZE -> tokens.
pub fn exchange(api: &str, client_id: &str, secret: &str, code: &str) -> anyhow::Result<(String, String)> {
    token(api, &[("client_id", client_id), ("client_secret", secret), ("grant_type", "authorization_code"),
        ("code", code), ("redirect_uri", REDIRECT)])
}

pub fn refresh(api: &str, c: &Creds) -> anyhow::Result<(String, String)> {
    token(api, &[("client_id", &c.client_id), ("client_secret", &c.secret), ("grant_type", "refresh_token"),
        ("refresh_token", &c.refresh)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// One-shot HTTP server: returns (base url, receiver of the raw request).
    fn server(status: u16, body: &'static str) -> (String, std::sync::mpsc::Receiver<String>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            s.set_read_timeout(Some(std::time::Duration::from_millis(300))).unwrap();
            let mut req = Vec::new();
            let mut buf = [0u8; 4096];
            while let Ok(n) = s.read(&mut buf) {
                if n == 0 { break; }
                req.extend_from_slice(&buf[..n]);
            }
            write!(s, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            tx.send(String::from_utf8_lossy(&req).into_owned()).unwrap();
        });
        (base, rx)
    }

    #[test]
    fn exchange_sends_form_and_returns_tokens() {
        let (api, rx) = server(200, r#"{"access_token":"A1","refresh_token":"R1","expires_in":604800}"#);
        assert_eq!(exchange(&api, "123", "s3cret", "CODE").unwrap(), ("A1".into(), "R1".into()));
        let req = rx.recv().unwrap();
        assert!(req.starts_with("POST /oauth2/token"));
        for f in ["client_id=123", "client_secret=s3cret", "grant_type=authorization_code", "code=CODE", "redirect_uri=http%3A%2F%2Flocalhost%3A30910"] {
            assert!(req.contains(f), "{f} missing in {req}");
        }
    }

    #[test]
    fn error_names_discord_error_not_secret() {
        let (api, _rx) = server(400, r#"{"error":"invalid_grant","error_description":"Invalid refresh token"}"#);
        let c = Creds { client_id: "1".into(), secret: "TOPSECRET".into(), access: "a".into(), refresh: "r".into() };
        let e = format!("{:#}", refresh(&api, &c).unwrap_err());
        assert!(e.contains("invalid_grant") && !e.contains("TOPSECRET"), "{e}");
        assert!(!format!("{c:?}").contains("TOPSECRET"));
    }

    #[test]
    fn creds_stored_encrypted() {
        let p = std::env::temp_dir().join(format!("deckd-discord-{}.bin", std::process::id()));
        let c = Creds { client_id: "1".into(), secret: "TOPSECRET".into(), access: "ACC".into(), refresh: "REF".into() };
        crate::twitch::store::save(&p, &c).unwrap();
        let raw = String::from_utf8_lossy(&std::fs::read(&p).unwrap()).into_owned();
        assert!(!raw.contains("TOPSECRET") && !raw.contains("ACC"));
        assert_eq!(crate::twitch::store::load::<Creds>(&p), Some(c));
        std::fs::remove_file(p).unwrap();
    }
}
