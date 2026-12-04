//! Local web server for the setup page: 127.0.0.1 only, random port, a token per start,
//! Host/Origin checks so no other website or program can drive it.
use std::sync::{Arc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// API handler: (method, path without query, body) -> (status, JSON). Status 299 = "done": reply 200,
/// stop the server, then run `after_done` (so the page sees the reply before deckd restarts).
pub type ApiFn = Box<dyn FnMut(&str, &str, &[u8]) -> (u16, String) + Send>;

pub struct Server {
    pub url: String,
    alive: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    /// Weak: the serving thread owns the listener, so the port closes when that thread ends.
    srv: Weak<tiny_http::Server>,
}

impl Server {
    pub fn running(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// Ends the server without "Done": the port closes shortly after.
    pub fn stop(&self) {
        self.alive.store(false, Ordering::SeqCst);
        self.stop.store(true, Ordering::SeqCst);
        if let Some(srv) = self.srv.upgrade() {
            srv.unblock();
        }
    }
}

/// 128 random bits as 32 hex characters.
pub fn new_token() -> String {
    use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
    let mut b = [0u8; 16];
    let st = unsafe { BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    assert!(st.is_ok(), "BCryptGenRandom failed: {st:?}"); // no weak fallback for a security token
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Same length and content, compared without an early exit.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim())
}

/// Request gate; Err(status) to answer with instead of handling the request.
pub fn check(method: &str, url: &str, headers: &[(String, String)], port: u16, token: &str) -> Result<(), u16> {
    // Host and Origin: blocks DNS rebinding and requests made by other websites.
    if header(headers, "Host") != Some(&format!("127.0.0.1:{port}")) {
        return Err(403);
    }
    if header(headers, "Origin").is_some_and(|o| o != format!("http://127.0.0.1:{port}")) {
        return Err(403);
    }
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    if path.starts_with("/api/") {
        if !header(headers, "X-Deckd-Token").is_some_and(|t| same(t, token)) {
            return Err(403);
        }
        if method != "GET" && !header(headers, "Content-Type").is_some_and(|c| c.starts_with("application/json")) {
            return Err(415);
        }
        return Ok(());
    }
    if path == "/" {
        let in_query = query.split('&').filter_map(|kv| kv.strip_prefix("t=")).any(|t| same(t, token));
        let in_cookie = header(headers, "Cookie").is_some_and(|c| {
            c.split(';').filter_map(|kv| kv.trim().strip_prefix("deckd=")).any(|t| same(t, token))
        });
        return if in_query || in_cookie { Ok(()) } else { Err(403) };
    }
    Ok(()) // anything else: 404 from the router
}

/// Largest request body: small orders, except the editor's whole profile document and pictures for the deck.
fn body_limit(path: &str) -> u64 {
    if ["/api/editor/profile", "/api/editor/screen-picture"].contains(&path) { 4 * 1024 * 1024 } else { 64 * 1024 }
}

/// The page is one file: nothing from elsewhere, nothing to elsewhere, never inside another page.
const PAGE_POLICY: &str = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; connect-src 'self'; frame-src http://*.localhost:*; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

pub fn start(mut api: ApiFn, page: &'static str, idle: Duration, after_done: Box<dyn FnOnce() + Send>) -> anyhow::Result<Server> {
    use tiny_http::{Header, Response};
    let srv = tiny_http::Server::http("127.0.0.1:0").map_err(|e| anyhow::anyhow!("setup server: {e}"))?;
    let port = srv.server_addr().to_ip().map(|a| a.port()).ok_or_else(|| anyhow::anyhow!("setup server: no port"))?;
    let srv = Arc::new(srv);
    let weak = Arc::downgrade(&srv);
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let token = new_token();
    let url = format!("http://127.0.0.1:{port}/?t={token}");
    let alive = Arc::new(AtomicBool::new(true));
    let flag = alive.clone();
    let h = |k: &str, v: &str| Header::from_bytes(k.as_bytes(), v.as_bytes()).expect("static header");
    std::thread::spawn(move || {
        let mut after_done = Some(after_done);
        let mut last = std::time::Instant::now();
        while !stopped.load(Ordering::SeqCst) {
            let left = idle.saturating_sub(last.elapsed());
            let req = match srv.recv_timeout(left) {
                Ok(Some(r)) => r,
                Ok(None) if last.elapsed() >= idle => break, // no page polled for `idle`
                Ok(None) => continue,
                Err(e) => {
                    tracing::warn!("setup server: {e}");
                    break;
                }
            };
            last = std::time::Instant::now();
            let method = req.method().as_str().to_string();
            let full = req.url().to_string();
            let headers: Vec<(String, String)> =
                req.headers().iter().map(|x| (x.field.as_str().to_string(), x.value.as_str().to_string())).collect();
            let path = full.split('?').next().unwrap_or("/").to_string();
            // Never the query (token) or the body (secrets).
            tracing::debug!("setup {method} {path}");
            let resp = match check(&method, &full, &headers, port, &token) {
                Err(code) => Response::from_string(r#"{"error":"forbidden"}"#).with_status_code(code),
                Ok(()) if path == "/" && method == "GET" => Response::from_string(page)
                    .with_header(h("Content-Type", "text/html; charset=utf-8"))
                    .with_header(h("Content-Security-Policy", PAGE_POLICY))
                    .with_header(h("Set-Cookie", &format!("deckd={token}; HttpOnly; SameSite=Strict; Path=/"))),
                Ok(()) if path.starts_with("/api/") => {
                    let mut req = req;
                    let mut body = Vec::new();
                    let _ = std::io::Read::read_to_end(&mut std::io::Read::take(req.as_reader(), body_limit(&path)), &mut body);
                    let (code, json) = api(&method, &path, &body);
                    let done = code == 299;
                    let resp = Response::from_string(json)
                        .with_status_code(if done { 200 } else { code })
                        .with_header(h("Content-Type", "application/json"))
                        .with_header(h("Cache-Control", "no-store"));
                    let _ = req.respond(resp);
                    if done {
                        flag.store(false, Ordering::SeqCst);
                        drop(srv); // port closes before deckd restarts
                        if let Some(f) = after_done.take() {
                            f();
                        }
                        return;
                    }
                    continue;
                }
                Ok(()) => Response::from_string("not found").with_status_code(404),
            };
            let _ = req.respond(resp.with_header(h("Cache-Control", "no-store")));
        }
        flag.store(false, Ordering::SeqCst);
        // `srv` drops here: the port closes.
    });
    Ok(Server { url, alive, stop, srv: weak })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    const T: &str = "0123456789abcdef0123456789abcdef";

    fn h(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }
    fn host() -> (&'static str, &'static str) {
        ("Host", "127.0.0.1:5000")
    }

    #[test]
    fn get_page_needs_token() {
        assert_eq!(check("GET", &format!("/?t={T}"), &h(&[host()]), 5000, T), Ok(()));
        assert_eq!(check("GET", "/?t=bad", &h(&[host()]), 5000, T), Err(403));
        assert_eq!(check("GET", "/", &h(&[host()]), 5000, T), Err(403));
        assert_eq!(check("GET", "/", &h(&[host(), ("Cookie", &format!("x=1; deckd={T}"))]), 5000, T), Ok(()));
    }

    #[test]
    fn the_editor_may_frame_plugin_pages_only() {
        let frames = PAGE_POLICY.split(';').map(str::trim).find_map(|d| d.strip_prefix("frame-src "));
        assert_eq!(frames, Some("http://*.localhost:*"));
    }

    #[test]
    fn api_needs_header_token() {
        assert_eq!(check("GET", "/api/status", &h(&[host()]), 5000, T), Err(403));
        assert_eq!(check("GET", "/api/status", &h(&[host(), ("X-Deckd-Token", "nope")]), 5000, T), Err(403));
        assert_eq!(check("GET", "/api/status", &h(&[host(), ("x-deckd-token", T)]), 5000, T), Ok(()));
        // The page cookie alone is not enough for the API (a cross-site form could send it).
        assert_eq!(check("GET", "/api/status", &h(&[host(), ("Cookie", &format!("deckd={T}"))]), 5000, T), Err(403));
    }

    #[test]
    fn wrong_host_rejected() {
        for bad in ["evil.example:5000", "localhost:5000", "127.0.0.1:5001", ""] {
            assert_eq!(check("GET", &format!("/?t={T}"), &h(&[("Host", bad)]), 5000, T), Err(403), "{bad}");
        }
        assert_eq!(check("GET", &format!("/?t={T}"), &[], 5000, T), Err(403), "no Host");
    }

    #[test]
    fn foreign_origin_rejected() {
        let hs = h(&[host(), ("X-Deckd-Token", T), ("Origin", "http://evil.example"), ("Content-Type", "application/json")]);
        assert_eq!(check("POST", "/api/done", &hs, 5000, T), Err(403));
        let ok = h(&[host(), ("X-Deckd-Token", T), ("Origin", "http://127.0.0.1:5000"), ("Content-Type", "application/json")]);
        assert_eq!(check("POST", "/api/done", &ok, 5000, T), Ok(()));
    }

    #[test]
    fn post_needs_json() {
        let hs = h(&[host(), ("X-Deckd-Token", T), ("Content-Type", "text/plain")]);
        assert_eq!(check("POST", "/api/done", &hs, 5000, T), Err(415));
        let hs = h(&[host(), ("X-Deckd-Token", T), ("Content-Type", "application/json; charset=utf-8")]);
        assert_eq!(check("POST", "/api/done", &hs, 5000, T), Ok(()));
    }

    #[test]
    fn token_is_32_hex_and_random() {
        let (a, b) = (new_token(), new_token());
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    /// Raw HTTP so the test sends exactly the headers it means to.
    pub(crate) fn http(port: u16, req: &str) -> String {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    fn port_of(url: &str) -> u16 {
        url.trim_start_matches("http://127.0.0.1:").split('/').next().unwrap().parse().unwrap()
    }

    #[test]
    fn server_serves_page_and_rejects_without_token() {
        let api: ApiFn = Box::new(|_, path, _| (200, format!(r#"{{"path":"{path}"}}"#)));
        let s = start(api, "<html>hello</html>", Duration::from_millis(400), Box::new(|| {})).unwrap();
        let port = port_of(&s.url);
        let token = s.url.split("?t=").nth(1).unwrap().to_string();
        let page = http(port, &format!("GET /?t={token} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"));
        assert!(page.starts_with("HTTP/1.1 200") && page.contains("hello"), "{page}");
        assert!(page.to_lowercase().contains("set-cookie: deckd="), "{page}");
        assert!(page.to_lowercase().contains("httponly"));
        assert!(page.contains("default-src 'none'") && page.contains("frame-ancestors 'none'") && page.contains("connect-src 'self'"), "{page}");
        let denied = http(port, &format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"));
        assert!(denied.starts_with("HTTP/1.1 403"), "{denied}");
        let api_ok = http(port, &format!("GET /api/status?x=1 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Deckd-Token: {token}\r\nConnection: close\r\n\r\n"));
        assert!(api_ok.contains(r#"{"path":"/api/status"}"#), "{api_ok}");
        std::thread::sleep(Duration::from_millis(900));
        assert!(!s.running(), "idle server stops");
        assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err(), "port closed");
    }

    #[test]
    fn idle_only_without_polls() {
        let api: ApiFn = Box::new(|_, _, _| (200, "{}".into()));
        let s = start(api, "x", Duration::from_millis(300), Box::new(|| {})).unwrap();
        let port = port_of(&s.url);
        let token = s.url.split("?t=").nth(1).unwrap().to_string();
        for _ in 0..10 {
            http(port, &format!("GET /api/status HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Deckd-Token: {token}\r\nConnection: close\r\n\r\n"));
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(s.running(), "polled every 100 ms: still alive after 1 s");
        std::thread::sleep(Duration::from_millis(700));
        assert!(!s.running());
    }

    #[test]
    fn stop_closes_the_port() {
        let api: ApiFn = Box::new(|_, _, _| (200, "{}".into()));
        let called = Arc::new(AtomicBool::new(false));
        let c2 = called.clone();
        let s = start(api, "x", Duration::from_secs(60), Box::new(move || c2.store(true, Ordering::SeqCst))).unwrap();
        let port = port_of(&s.url);
        s.stop();
        assert!(!s.running(), "not offered for reuse any more");
        std::thread::sleep(Duration::from_millis(500));
        assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err(), "port closed");
        assert!(!called.load(Ordering::SeqCst), "stopping is not \"Done\"");
    }

    #[test]
    fn large_profile_body_is_accepted() {
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let s2 = seen.clone();
        let api: ApiFn = Box::new(move |_, _, body| {
            s2.lock().unwrap().push(body.len());
            (200, "{}".into())
        });
        let s = start(api, "x", Duration::from_secs(5), Box::new(|| {})).unwrap();
        let port = port_of(&s.url);
        let token = s.url.split("?t=").nth(1).unwrap().to_string();
        let body = "x".repeat(200 * 1024);
        for path in ["/api/editor/profile", "/api/done"] {
            let r = http(port, &format!("PUT {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Deckd-Token: {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()));
            assert!(r.is_empty() || r.starts_with("HTTP/1.1 200"), "{}", &r[..r.len().min(80)]);
        }
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(*seen.lock().unwrap(), [200 * 1024, 64 * 1024]);
        let hs = h(&[host(), ("X-Deckd-Token", T), ("Content-Type", "text/plain")]);
        assert_eq!(check("PUT", "/api/editor/profile", &hs, 5000, T), Err(415), "PUT needs JSON like POST");
    }

    #[test]
    fn done_stops_the_server() {
        let api: ApiFn = Box::new(|_, _, _| (299, r#"{"ok":true}"#.into()));
        let called = Arc::new(AtomicBool::new(false));
        let c2 = called.clone();
        // A slow after_done must not delay the reply: the page has to see "saved" before deckd restarts.
        let after: Box<dyn FnOnce() + Send> = Box::new(move || {
            std::thread::sleep(Duration::from_millis(600));
            c2.store(true, Ordering::SeqCst);
        });
        let s = start(api, "x", Duration::from_secs(60), after).unwrap();
        let t0 = std::time::Instant::now();
        let port = port_of(&s.url);
        let token = s.url.split("?t=").nth(1).unwrap().to_string();
        let r = http(port, &format!("POST /api/done HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Deckd-Token: {token}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"));
        assert!(r.starts_with("HTTP/1.1 200"), "{r}");
        assert!(t0.elapsed() < Duration::from_millis(500), "reply waited for after_done: {:?}", t0.elapsed());
        std::thread::sleep(Duration::from_millis(900));
        assert!(called.load(Ordering::SeqCst));
        assert!(!s.running());
    }
}
