//! Serves one plugin's folder for its settings page, under a name only the editor learns.
use super::inside;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const FILE_MAX: u64 = 5 << 20;
/// The page is foreign code: itself, its plugin on this PC (`ports`) and pictures over https; nothing else.
fn policy(ports: &[u16]) -> String {
    let (mut pictures, mut talk) = (String::new(), String::new());
    for p in ports {
        for host in ["127.0.0.1", "localhost"] {
            pictures += &format!(" http://{host}:{p}");
            talk += &format!(" http://{host}:{p} ws://{host}:{p}");
        }
    }
    // shortcut: CSP does not govern WebRTC; block it here once WebView2 knows the `webrtc` directive.
    format!("default-src 'self' 'unsafe-inline' 'unsafe-eval' data: blob:; img-src 'self' data: blob: https:{pictures}; connect-src 'self'{talk}; frame-ancestors http://127.0.0.1:*; form-action 'self'; base-uri 'self'")
}

/// Added to a Stream Deck page twice, as a file and inline: a page's own content policy may forbid either one.
/// The full address: a `<base>` of the page must not send it elsewhere.
fn elgato_tags(host: &str, script: &str) -> String {
    format!(r#"<script src="http://{host}{ELGATO_PATH}"></script><script>{script}</script>"#)
}
const ELGATO_PATH: &str = "/deckd-elgato.js";

/// Stream Deck calls this function of a settings page once it is loaded; the values come in the page's address.
const ELGATO_CONNECT: &str = r#"addEventListener("load", () => {
  const q = new URLSearchParams(location.search);
  if (!window.deckdConnected && q.has("info") && typeof connectElgatoStreamDeckSocket === "function") {
    window.deckdConnected = true;
    connectElgatoStreamDeckSocket(q.get("port"), q.get("actionid"), "registerPropertyInspector", q.get("info"), q.get("actionInfo"));
  }
});"#;

/// The same for the page a web plugin runs in.
const ELGATO_RUN: &str = r#"addEventListener("load", () => {
  const q = new URLSearchParams(location.search);
  if (!window.deckdConnected && q.has("info") && typeof connectElgatoStreamDeckSocket === "function") {
    window.deckdConnected = true;
    connectElgatoStreamDeckSocket(q.get("port"), q.get("uuid"), "registerPlugin", q.get("info"));
  }
});"#;

/// The editor asks for its page every 10 s; one nobody asks for is gone (a closed browser tab).
const KEPT: Duration = Duration::from_secs(30);

struct Live {
    ports: Vec<u16>,
    asked: Instant,
    kept: Duration,
}

pub struct PageServer {
    /// `<random>.localhost:<port>`: also the secret that lets the page connect to the plugin server.
    host: String,
    dir: PathBuf,
    /// The plugin folder's name: Ulanzi's page code looks for it in its own address.
    folder: String,
    server: Arc<tiny_http::Server>,
    stop: Arc<AtomicBool>,
    live: Arc<Mutex<Live>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl PageServer {
    pub fn start(dir: &Path) -> anyhow::Result<PageServer> {
        PageServer::serve(dir, false, None)
    }

    /// For the page a plugin runs in: no content policy (a Node plugin has the internet too), and it stays.
    #[cfg(test)]
    pub fn run(dir: &Path) -> anyhow::Result<PageServer> {
        PageServer::serve(dir, true, None)
    }

    /// `run` under the same origin every time, remembered in `keep`: the page finds what it stored again.
    pub fn run_at(dir: &Path, keep: &Path) -> anyhow::Result<PageServer> {
        PageServer::serve(dir, true, Some(keep))
    }

    fn serve(dir: &Path, run: bool, keep: Option<&Path>) -> anyhow::Result<PageServer> {
        let saved = keep.and_then(saved);
        // The old port may be taken: this run then has another origin, and a later one the old one again.
        // A port Windows has reserved does not come back: the new one replaces it.
        let mut lost = false;
        let old = saved.as_ref().and_then(|(_, port)| tiny_http::Server::http(("127.0.0.1", *port))
            .map_err(|e| lost = e.downcast_ref::<std::io::Error>().is_some_and(reserved)).ok());
        let server = match old {
            Some(server) => server,
            None => tiny_http::Server::http("127.0.0.1:0").map_err(|e| anyhow::anyhow!("settings page server: {e}"))?,
        };
        let server = Arc::new(server);
        let port = server.server_addr().to_ip().map(|a| a.port()).ok_or_else(|| anyhow::anyhow!("settings page server: no port"))?;
        let new = saved.is_none() || lost;
        let name = saved.map_or_else(crate::setup::server::new_token, |(name, _)| name);
        if let Some(f) = keep.filter(|_| new) {
            // Not written: the next start has a new origin, nothing worse.
            let _ = f.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(f, format!("{name}:{port}"));
        }
        let host = format!("{name}.localhost:{port}");
        let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let stop = Arc::new(AtomicBool::new(false));
        let live = Arc::new(Mutex::new(Live { ports: Vec::new(), asked: Instant::now(), kept: KEPT }));
        let (srv, stopped, dir_of, folder_of, host_of, live_of) = (server.clone(), stop.clone(), dir.to_path_buf(), folder.clone(), host.clone(), live.clone());
        let thread = std::thread::spawn(move || {
            while !stopped.load(Ordering::SeqCst) {
                let Ok(request) = srv.recv() else { continue };
                let ports = {
                    let l = lock(&live_of);
                    (run || l.asked.elapsed() <= l.kept).then(|| l.ports.clone())
                };
                answer(request, &dir_of, &folder_of, &host_of, ports, run);
            }
        });
        Ok(PageServer { host, dir: dir.to_path_buf(), folder, server, stop, live, thread: Some(thread) })
    }

    #[cfg(test)]
    pub fn expire_after(&self, kept: Duration) {
        let mut l = lock(&self.live);
        (l.kept, l.asked) = (kept, Instant::now());
    }

    /// The ports on this PC the page may talk to.
    pub fn allow(&self, ports: &[u16]) {
        lock(&self.live).ports = ports.to_vec();
    }

    /// Whether it serves this folder under the name `keep` still holds.
    pub fn is_for(&self, dir: &Path, keep: &Path) -> bool {
        self.dir == dir && saved(keep).is_some_and(|(name, _)| self.host.starts_with(&name))
    }

    pub fn origin(&self) -> String {
        format!("http://{}", self.host)
    }

    /// The address of a file in the plugin folder; None if it is none.
    pub fn url(&self, relative: &str, query: &[(&str, &str)]) -> Option<String> {
        lock(&self.live).asked = Instant::now();
        let file = inside(&self.dir, relative).filter(|f| f.is_file())?;
        let path = file.strip_prefix(&self.dir).ok()?.components().map(|c| encode(&c.as_os_str().to_string_lossy())).collect::<Vec<_>>().join("/");
        let query = query.iter().map(|(k, v)| format!("{k}={}", encode(v))).collect::<Vec<_>>().join("&");
        let mark = if query.is_empty() { "" } else { "?" };
        Some(format!("{}/{}/{path}{mark}{query}", self.origin(), encode(&self.folder)))
    }
}

impl Drop for PageServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.server.unblock();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The name and port written into `keep`.
fn saved(keep: &Path) -> Option<(String, u16)> {
    let text = std::fs::read_to_string(keep).ok()?;
    let (name, port) = text.split_once(':')?;
    (name.len() == 32 && name.bytes().all(|b| b.is_ascii_hexdigit())).then_some((name.to_string(), port.parse().ok()?))
}

/// Windows says "access denied" for a port in a range it has reserved (they move with Hyper-V and restarts).
fn reserved(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::PermissionDenied
}

fn lock(live: &Mutex<Live>) -> MutexGuard<'_, Live> {
    live.lock().unwrap_or_else(|e| e.into_inner())
}

/// `ports`: None once nobody asks for the page anymore.
fn answer(request: tiny_http::Request, dir: &Path, folder: &str, host: &str, ports: Option<Vec<u16>>, run: bool) {
    use tiny_http::{Header, Method, Response};
    let named = request.headers().iter().any(|h| h.field.equiv("Host") && h.value.as_str().eq_ignore_ascii_case(host));
    let Some(ports) = ports.filter(|_| named && *request.method() == Method::Get) else {
        let _ = request.respond(Response::empty(403));
        return;
    };
    let policy = policy(&ports);
    let elgato = folder.ends_with(super::ELGATO);
    let found = if elgato && request.url() == ELGATO_PATH {
        Some((if run { ELGATO_RUN } else { ELGATO_CONNECT }.as_bytes().to_vec(), "text/javascript; charset=utf-8"))
    } else {
        file(request.url(), dir, folder)
    };
    let Some((mut bytes, kind)) = found else {
        let _ = request.respond(Response::empty(404));
        return;
    };
    if elgato && kind.starts_with("text/html") {
        bytes.extend_from_slice(elgato_tags(host, if run { ELGATO_RUN } else { ELGATO_CONNECT }).as_bytes());
    }
    let mut response = Response::from_data(bytes);
    for (name, value) in [("Content-Type", kind), ("Cache-Control", "no-store"), ("Referrer-Policy", "no-referrer"), ("X-Content-Type-Options", "nosniff")] {
        response.add_header(Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("static header"));
    }
    if !run {
        response.add_header(Header::from_bytes("Content-Security-Policy".as_bytes(), policy.as_bytes()).expect("static header"));
    }
    let _ = request.respond(response);
}

fn file(url: &str, dir: &Path, folder: &str) -> Option<(Vec<u8>, &'static str)> {
    let path = decode(url.split(['?', '#']).next()?)?;
    let path = path.strip_prefix('/')?;
    // Ulanzi's page code looks for the folder in its address; built pages take the origin for it.
    let relative = path.strip_prefix(folder).and_then(|p| p.strip_prefix('/')).unwrap_or(path);
    let file = inside(dir, relative).filter(|f| f.is_file())?;
    let mut bytes = Vec::new();
    std::fs::File::open(&file).ok()?.take(FILE_MAX + 1).read_to_end(&mut bytes).ok()?;
    let kind = match file.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        _ => "application/octet-stream",
    };
    (bytes.len() as u64 <= FILE_MAX).then_some((bytes, kind))
}

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

pub(super) fn decode(s: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        if b != b'%' {
            out.push(b);
            continue;
        }
        let hex = [bytes.next()?, bytes.next()?];
        out.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testutil::temp;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    fn server(tag: &str) -> (PageServer, PathBuf) {
        let root = temp(tag);
        let dir = root.join("demo.ulanziPlugin");
        std::fs::create_dir_all(dir.join("ui/my page")).unwrap();
        std::fs::write(dir.join("ui/index.html"), "<p>hi</p>").unwrap();
        std::fs::write(dir.join("ui/my page/a.js"), "1").unwrap();
        std::fs::write(root.join("secret.txt"), "secret").unwrap();
        (PageServer::start(&dir).unwrap(), dir)
    }

    fn port(s: &PageServer) -> u16 {
        s.origin().rsplit(':').next().unwrap().parse().unwrap()
    }
    fn host(s: &PageServer) -> String {
        s.origin().trim_start_matches("http://").to_string()
    }
    /// The whole answer to one request.
    fn ask(s: &PageServer, method: &str, path: &str, host: &str) -> String {
        let mut c = TcpStream::connect(("127.0.0.1", port(s))).unwrap();
        c.set_read_timeout(Some(std::time::Duration::from_secs(3))).unwrap();
        write!(c, "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").unwrap();
        let mut out = Vec::new();
        let _ = c.read_to_end(&mut out);
        String::from_utf8_lossy(&out).into_owned()
    }
    fn get(s: &PageServer, path: &str) -> String {
        ask(s, "GET", path, &host(s))
    }

    #[test]
    fn serves_files_of_the_plugin_folder() {
        let (s, _) = server("pages-serve");
        let r = get(&s, "/demo.ulanziPlugin/ui/index.html?port=1");
        assert!(r.starts_with("HTTP/1.1 200") && r.ends_with("<p>hi</p>"), "{r}");
        assert!(r.contains("text/html"));
        // Built pages (Vite) take the origin for the plugin folder.
        assert!(get(&s, "/ui/index.html").ends_with("<p>hi</p>"));
        let r = get(&s, "/demo.ulanziPlugin/ui/my%20page/a.js");
        assert!(r.starts_with("HTTP/1.1 200") && r.contains("text/javascript"), "{r}");
    }

    #[test]
    fn address_names_the_page_and_its_key() {
        let (s, _) = server("pages-url");
        let url = s.url("ui/index.html", &[("port", "5"), ("uuid", "a.b c&d")]).unwrap();
        assert_eq!(url, format!("{}/demo.ulanziPlugin/ui/index.html?port=5&uuid=a.b%20c%26d", s.origin()));
        let url = s.url("ui/my page/a.js", &[]).unwrap();
        assert!(url.ends_with("/demo.ulanziPlugin/ui/my%20page/a.js"), "{url}");
        for bad in ["ui/none.html", "../secret.txt", "", "ui"] {
            assert_eq!(s.url(bad, &[]), None, "{bad}");
        }
    }

    #[test]
    fn every_page_has_its_own_secret_name() {
        let (a, dir) = server("pages-name");
        let b = PageServer::start(&dir).unwrap();
        let name = |s: &PageServer| s.origin().trim_start_matches("http://").split('.').next().unwrap().to_string();
        assert_eq!(name(&a).len(), 32);
        assert_ne!(name(&a), name(&b));
        assert!(a.origin().contains(".localhost:"));
    }

    #[test]
    fn elgato_pages_are_told_to_connect() {
        let dir = temp("pages-elgato").join("demo.sdPlugin");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.html"), "<p></p>").unwrap();
        std::fs::write(dir.join("a.js"), "1").unwrap();
        let s = PageServer::start(&dir).unwrap();
        assert!(get(&s, "/demo.sdPlugin/a.html").ends_with(&elgato_tags(&host(&s), ELGATO_CONNECT)));
        let tags = elgato_tags("x.localhost:1", "1");
        assert_eq!(tags, r#"<script src="http://x.localhost:1/deckd-elgato.js"></script><script>1</script>"#);
        assert!(get(&s, "/demo.sdPlugin/a.js").ends_with("\r\n\r\n1"));
        let r = get(&s, ELGATO_PATH);
        assert!(r.contains("text/javascript") && r.ends_with(ELGATO_CONNECT), "{r}");
        assert!(ask(&s, "GET", ELGATO_PATH, "localhost").starts_with("HTTP/1.1 403"));
        let run = PageServer::run(&dir).unwrap();
        assert!(get(&run, "/demo.sdPlugin/a.html").ends_with(&elgato_tags(&host(&run), ELGATO_RUN)));
        assert!(get(&run, ELGATO_PATH).ends_with(ELGATO_RUN));
        let ulanzi = dir.with_file_name("demo.ulanziPlugin");
        std::fs::create_dir_all(&ulanzi).unwrap();
        std::fs::write(ulanzi.join("a.html"), "<p></p>").unwrap();
        assert!(get(&PageServer::run(&ulanzi).unwrap(), "/demo.ulanziPlugin/a.html").ends_with("<p></p>"));
    }

    #[test]
    fn refuses_paths_outside() {
        let (s, dir) = server("pages-out");
        let link = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(dir.join("up")).arg(dir.parent().unwrap()).output().unwrap();
        assert!(link.status.success());
        for bad in [
            "/demo.ulanziPlugin/../secret.txt", "/demo.ulanziPlugin/%2e%2e/secret.txt", "/demo.ulanziPlugin/ui%5c..%5c..%5csecret.txt",
            "/demo.ulanziPlugin/up/secret.txt", "/demo.ulanziPlugin//secret.txt", "/secret.txt", "/other.ulanziPlugin/ui/index.html",
            "/demo.ulanziPlugin/C:/Windows/win.ini", "/demo.ulanziPlugin/ui", "/demo.ulanziPlugin/%ff", "/demo.ulanziPlugin/NUL",
        ] {
            let r = get(&s, bad);
            assert!(r.starts_with("HTTP/1.1 404") && !r.contains("secret\r") && !r.ends_with("secret"), "{bad}: {r}");
        }
    }

    #[test]
    fn refuses_other_hosts_and_methods() {
        let (s, _) = server("pages-host");
        let path = "/demo.ulanziPlugin/ui/index.html";
        for other in [format!("127.0.0.1:{}", port(&s)), format!("localhost:{}", port(&s)), format!("x.localhost:{}", port(&s))] {
            assert!(ask(&s, "GET", path, &other).starts_with("HTTP/1.1 403"), "{other}");
        }
        assert!(ask(&s, "POST", path, &host(&s)).starts_with("HTTP/1.1 403"));
    }

    #[test]
    fn sends_the_policy() {
        let (s, _) = server("pages-policy");
        let r = get(&s, "/demo.ulanziPlugin/ui/index.html");
        let policy = r.lines().find_map(|l| l.strip_prefix("Content-Security-Policy: ")).expect("a policy");
        let of = |name: &str| policy.split(';').map(str::trim).find_map(|d| d.strip_prefix(name)).unwrap_or_default().to_string();
        // Pictures over https, nothing else from outside.
        assert!(of("img-src ").contains("https:"));
        assert!(!of("default-src ").contains("http") && !of("connect-src ").contains("https"), "{policy}");
        assert!(r.contains("Referrer-Policy: no-referrer"), "the secret name stays here");
        assert!(r.contains("Cache-Control: no-store"));
    }

    #[test]
    fn a_page_nobody_asks_for_anymore_is_not_served() {
        let (s, _) = server("pages-old");
        let path = "/demo.ulanziPlugin/ui/index.html";
        s.expire_after(std::time::Duration::from_secs(2)); // room for a slow first request when all tests run at once
        assert!(get(&s, path).starts_with("HTTP/1.1 200"));
        std::thread::sleep(std::time::Duration::from_millis(2500));
        assert!(get(&s, path).starts_with("HTTP/1.1 403"));
        s.url("ui/index.html", &[]).unwrap();
        assert!(get(&s, path).starts_with("HTTP/1.1 200"), "asked for again");
    }

    #[test]
    fn the_page_reaches_only_the_ports_it_needs() {
        let (s, _) = server("pages-ports");
        s.allow(&[5000, 5001]);
        let r = get(&s, "/demo.ulanziPlugin/ui/index.html");
        let policy = r.lines().find_map(|l| l.strip_prefix("Content-Security-Policy: ")).unwrap();
        for part in ["ws://127.0.0.1:5000", "http://127.0.0.1:5001", "http://localhost:5001"] {
            assert!(policy.contains(part), "{part}: {policy}");
        }
        assert!(!policy.split("frame-ancestors").next().unwrap().contains(":*"), "{policy}");
    }

    #[test]
    fn a_run_page_is_served_without_policy_and_does_not_expire() {
        let (_old, dir) = server("pages-run");
        let s = PageServer::run(&dir).unwrap();
        s.expire_after(std::time::Duration::from_millis(50));
        std::thread::sleep(std::time::Duration::from_millis(100));
        let r = get(&s, "/demo.ulanziPlugin/ui/index.html");
        assert!(r.starts_with("HTTP/1.1 200") && r.ends_with("<p>hi</p>"), "{r}");
        assert!(!r.contains("Content-Security-Policy"), "it may use the internet, as a Node plugin can");
        assert!(r.contains("Referrer-Policy: no-referrer"));
        assert!(ask(&s, "GET", "/ui/index.html", "localhost").starts_with("HTTP/1.1 403"), "only under its secret name");
    }

    #[test]
    fn a_kept_page_has_the_same_origin_again() {
        let (_old, dir) = server("pages-keep");
        let keep = dir.with_file_name("origins").join("demo");
        let first = PageServer::run_at(&dir, &keep).unwrap();
        let origin = first.origin();
        // Port taken: still served, and the remembered origin stays.
        assert_ne!(PageServer::run_at(&dir, &keep).unwrap().origin(), origin);
        drop(first);
        // The port is free a moment later.
        let since = std::time::Instant::now();
        let again = loop {
            let again = PageServer::run_at(&dir, &keep).unwrap();
            if again.origin() == origin {
                break again;
            }
            assert!(since.elapsed() < std::time::Duration::from_secs(2));
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert!(get(&again, "/ui/index.html").starts_with("HTTP/1.1 200"));
    }

    #[test]
    fn only_a_reserved_port_is_given_up() {
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let e = tiny_http::Server::http(taken.local_addr().unwrap()).err().unwrap();
        // `serve` finds the system's error inside the library's.
        let e = e.downcast_ref::<std::io::Error>().expect("an io error");
        assert_eq!(e.kind(), std::io::ErrorKind::AddrInUse);
        assert!(!reserved(e));
        assert!(reserved(&std::io::ErrorKind::PermissionDenied.into()));
    }

    #[test]
    fn drop_frees_the_port() {
        let (s, _) = server("pages-drop");
        let port = port(&s);
        drop(s);
        let since = std::time::Instant::now();
        while std::net::TcpListener::bind(("127.0.0.1", port)).is_err() {
            assert!(since.elapsed() < std::time::Duration::from_secs(2));
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}
