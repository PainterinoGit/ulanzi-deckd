//! The HTTP request key: one request in a thread, the outcome (2xx or not) comes back for the key to show.
//! Header lines ("Name: value", often a token) live in a DPAPI file next to the profile, never in it.
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

pub const ACTION: &str = "com.deckd.http.request";
const TIMEOUT: Duration = Duration::from_secs(10);

pub struct Request {
    /// Names the key in the answer: its secret id, else the URL.
    pub tag: String,
    pub method: String,
    pub url: String,
    pub body: String,
    /// "Name: value" per line.
    pub headers: String,
}

pub struct Client {
    tx: mpsc::Sender<(String, bool)>,
    rx: mpsc::Receiver<(String, bool)>,
    running: std::collections::HashSet<String>,
    /// A failing key is logged once until it works again.
    failed: std::collections::HashSet<String>,
}

impl Default for Client {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Client { tx, rx, running: Default::default(), failed: Default::default() }
    }
}

/// Only letters and digits: the id becomes part of a file name.
pub fn valid_id(id: &str) -> bool {
    (1..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

pub fn secret_path(dir: &Path, id: &str) -> Option<PathBuf> {
    valid_id(id).then(|| dir.join(format!("http-{id}.bin")))
}

pub fn save_secret(dir: &Path, id: &str, headers: &str) -> anyhow::Result<()> {
    let path = secret_path(dir, id).ok_or_else(|| anyhow::anyhow!("bad secret id"))?;
    if headers.trim().is_empty() {
        let _ = std::fs::remove_file(path);
        return Ok(());
    }
    crate::twitch::store::save(&path, &headers.to_string())
}

pub fn load_secret(dir: &Path, id: &str) -> Option<String> {
    crate::twitch::store::load::<String>(&secret_path(dir, id)?)
}

/// Runs the request; true for a 2xx answer. Never logs headers, body or the query.
fn send(r: &Request) -> Result<u16, String> {
    let uri: ureq::http::Uri = r.url.parse().map_err(|_| "bad URL".to_string())?;
    if !matches!(uri.scheme_str(), Some("http" | "https")) {
        return Err("only http and https".into());
    }
    let mut req = ureq::http::Request::builder().method(r.method.as_str()).uri(uri);
    for line in r.headers.lines() {
        if let Some((n, v)) = line.split_once(':') {
            req = req.header(n.trim(), v.trim());
        }
    }
    if !r.body.is_empty() && !r.headers.lines().any(|l| l.to_lowercase().starts_with("content-type:")) {
        req = req.header("Content-Type", "application/json");
    }
    let req = req.body(r.body.clone()).map_err(|_| "bad request".to_string())?;
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(TIMEOUT)).http_status_as_error(false).build().into();
    agent.run(req).map(|a| a.status().as_u16()).map_err(|e| e.to_string())
}

impl Client {
    /// Starts the request unless this key still waits for the last one.
    pub fn start(&mut self, r: Request) {
        if !self.running.insert(r.tag.clone()) {
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            // Host only: the raw URL may hold a password or token (user:pass@, ?key=).
            let host = r.url.parse::<ureq::http::Uri>().ok().and_then(|u| u.host().map(str::to_string)).unwrap_or_default();
            let (ok, note) = match send(&r) {
                Ok(code) => ((200..300).contains(&code), code.to_string()),
                Err(_) => (false, "failed".to_string()),
            };
            tracing::debug!("http {} {host}: {note}", r.method);
            let _ = tx.send((r.tag, ok));
        });
    }

    /// Answers since the last call: (tag, success).
    pub fn results(&mut self) -> Vec<(String, bool)> {
        let out: Vec<_> = self.rx.try_iter().collect();
        for (tag, ok) in &out {
            self.running.remove(tag);
            if *ok {
                self.failed.remove(tag);
            } else if self.failed.insert(tag.clone()) {
                tracing::info!("an HTTP key failed (details at debug level)");
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn serve(code: u16) -> (String, std::thread::JoinHandle<(String, String)>) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x?k=1", server.server_addr().to_ip().unwrap());
        let h = std::thread::spawn(move || {
            let mut req = server.recv().unwrap();
            let mut body = String::new();
            std::io::Read::read_to_string(req.as_reader(), &mut body).unwrap();
            let auth = req.headers().iter().find(|h| h.field.equiv("Authorization")).map(|h| h.value.to_string()).unwrap_or_default();
            req.respond(tiny_http::Response::empty(code)).unwrap();
            (body, auth)
        });
        (url, h)
    }

    fn req(url: String, method: &str) -> Request {
        Request { tag: "t".into(), method: method.into(), url, body: "{\"a\":1}".into(), headers: "Authorization: Bearer abc".into() }
    }

    #[test]
    fn two_hundred_is_ok_and_body_and_header_arrive() {
        let (url, h) = serve(200);
        assert_eq!(send(&req(url, "POST")), Ok(200));
        assert_eq!(h.join().unwrap(), ("{\"a\":1}".to_string(), "Bearer abc".to_string()));
    }

    #[test]
    fn server_error_is_a_status_not_a_failure() {
        let (url, h) = serve(500);
        assert_eq!(send(&req(url, "GET")), Ok(500));
        h.join().unwrap();
    }

    #[test]
    fn closed_port_bad_scheme_and_bad_url_fail() {
        assert!(send(&req("http://127.0.0.1:1/".into(), "GET")).is_err());
        assert!(send(&req("file:///c:/x".into(), "GET")).is_err());
        assert!(send(&req("nonsense".into(), "GET")).is_err());
    }

    #[test]
    fn client_reports_once_and_ignores_a_second_start_while_running() {
        let (url, h) = serve(204);
        let mut c = Client::default();
        c.start(req(url.clone(), "GET"));
        c.start(req(url, "GET"));
        let mut got = vec![];
        for _ in 0..100 {
            got.extend(c.results());
            if !got.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        h.join().unwrap();
        assert_eq!(got, vec![("t".to_string(), true)]);
    }

    #[test]
    fn secret_ids_cannot_leave_the_folder() {
        assert!(secret_path(Path::new("d"), "../x").is_none());
        assert!(secret_path(Path::new("d"), "").is_none());
        assert!(secret_path(Path::new("d"), "ab12").is_some());
    }

    #[test]
    fn secret_round_trip_is_not_plain_text() {
        let dir = std::env::temp_dir().join(format!("deckd-http-{}", std::process::id()));
        save_secret(&dir, "k1", "Authorization: Bearer topsecret").unwrap();
        assert_eq!(load_secret(&dir, "k1").as_deref(), Some("Authorization: Bearer topsecret"));
        let raw = std::fs::read(dir.join("http-k1.bin")).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("topsecret"));
        save_secret(&dir, "k1", "").unwrap();
        assert!(load_secret(&dir, "k1").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
