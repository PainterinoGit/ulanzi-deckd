//! Online icon sets (Lucide, Tabler, Simple Icons): fetched from jsDelivr at pinned versions, kept in a bounded cache
//! or downloaded as a whole set, and coloured into the pictures the deck draws.

use super::icons;
use crate::profile::own;
use anyhow::Context;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

pub struct Set {
    pub id: &'static str,
    pub name: &'static str,
    pub licence: &'static str,
    package: &'static str,
}

pub const SETS: [Set; 3] = [
    Set { id: "lucide", name: "Lucide", licence: "ISC", package: "lucide-static@1.87.0" },
    Set { id: "tabler", name: "Tabler", licence: "MIT", package: "@tabler/icons@3.55.0" },
    Set { id: "simple", name: "Simple Icons", licence: "CC0", package: "simple-icons@16.39.0" },
];

/// Largest cache.
const CAP: u64 = 50 * 1024 * 1024;
const FILE_MAX: u64 = 128 * 1024;
const LIST_MAX: u64 = 4 * 1024 * 1024;
/// Previews per request, and files downloaded side by side.
const BATCH: usize = 8;
const INDEX: &str = "index.json";
/// No request from the window for this long: it is gone. Background tabs may only ask once a minute.
const QUIET: Duration = Duration::from_secs(90);

/// Name of a set on disk: a newer pinned version never reads older files.
fn folder(set: &Set) -> String {
    format!("{}-{}", set.id, set.package.rsplit('@').next().unwrap_or_default())
}

fn set(id: &str) -> anyhow::Result<&'static Set> {
    SETS.iter().find(|s| s.id == id).context("no such icon set")
}

/// Only names that cannot leave a folder or change an address.
fn valid(set: &Set, id: &str) -> bool {
    let name = match set.id {
        "tabler" => match id.strip_prefix("outline/").or_else(|| id.strip_prefix("filled/")) {
            Some(n) => n,
            None => return false,
        },
        _ => id,
    };
    !name.is_empty() && name.len() <= 80 && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-".contains(&b))
}

fn file_name(id: &str) -> String {
    format!("{}.svg", id.replace('/', "_"))
}

#[derive(Clone)]
struct Net {
    agent: ureq::Agent,
    list_base: String,
    file_base: String,
}

impl Net {
    fn new(list_base: String, file_base: String) -> Self {
        let https = list_base.starts_with("https:");
        // Fixed addresses: no redirect leads anywhere else.
        let agent = ureq::Agent::config_builder().max_redirects(0).https_only(https).build().into();
        Net { agent, list_base, file_base }
    }

    fn get(&self, url: &str, max: u64, timeout: u64) -> anyhow::Result<Vec<u8>> {
        let mut r = self.agent.get(url).config().timeout_global(Some(Duration::from_secs(timeout))).build().call()?;
        anyhow::ensure!(r.status().as_u16() == 200, "the server answered {}", r.status().as_u16());
        Ok(r.body_mut().with_config().limit(max).read_to_vec()?)
    }

    /// The ids of a set, sorted.
    fn list(&self, set: &Set) -> anyhow::Result<Vec<String>> {
        let body = self.get(&format!("{}{}?structure=flat", self.list_base, set.package), LIST_MAX, 8)?;
        let v: Value = serde_json::from_slice(&body).context("not a file list")?;
        let mut ids: Vec<String> = v["files"].as_array().into_iter().flatten()
            .filter_map(|f| f["name"].as_str()?.strip_prefix("/icons/")?.strip_suffix(".svg"))
            .filter(|id| valid(set, id))
            .map(str::to_string)
            .collect();
        ids.sort();
        anyhow::ensure!(!ids.is_empty(), "the file list has no icons");
        Ok(ids)
    }

    fn file(&self, set: &Set, id: &str) -> anyhow::Result<Vec<u8>> {
        let bytes = self.get(&format!("{}{}/icons/{id}.svg", self.file_base, set.package), FILE_MAX, 4)?;
        icons::clean(&bytes, "svg")?;
        Ok(bytes)
    }
}

/// Aside and renamed: never half a file.
fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // A name of its own: a download that is still stopping may write the same file.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let tmp = path.with_extension(format!("{}-{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&tmp, bytes)?;
    own::rename_patiently(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

fn read_index(path: &Path) -> Option<Vec<String>> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

#[derive(Default)]
struct Progress {
    /// The set of the running or last download.
    set: &'static str,
    running: bool,
    done: usize,
    total: usize,
    error: Option<String>,
}

fn locked(p: &Mutex<Progress>) -> MutexGuard<'_, Progress> {
    p.lock().unwrap_or_else(|e| e.into_inner())
}

/// Every version of `set` in `packs`, finished or not, except `keep`.
fn remove_folders(packs: &Path, set: &Set, keep: Option<&str>) -> std::io::Result<()> {
    let prefix = format!("{}-", set.id);
    for entry in std::fs::read_dir(packs).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(&prefix) && Some(name.as_str()) != keep {
            match std::fs::remove_dir_all(entry.path()) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
    }
    Ok(())
}

/// Every file of `set` into `packs/…part`, which then becomes the set's folder. Files already there are kept.
fn download(net: &Net, set: &Set, packs: &Path, progress: &Mutex<Progress>, cancel: &AtomicBool, gone: &(dyn Fn() -> bool + Sync)) -> anyhow::Result<()> {
    let name = folder(set);
    let (part, target) = (packs.join(format!("{name}.part")), packs.join(&name));
    let ids = net.list(set)?;
    locked(progress).total = ids.len();
    std::fs::create_dir_all(&part)?;
    let next = AtomicUsize::new(0);
    let failed: Mutex<Option<anyhow::Error>> = Mutex::new(None);
    let one = |id: &str| -> anyhow::Result<()> {
        let path = part.join(file_name(id));
        if !path.is_file() {
            let bytes = net.file(set, id).or_else(|_| net.file(set, id)).with_context(|| format!("{id}.svg"))?;
            write(&path, &bytes)?;
        }
        Ok(())
    };
    std::thread::scope(|s| {
        for _ in 0..BATCH {
            s.spawn(|| loop {
                if gone() {
                    cancel.store(true, Ordering::SeqCst);
                }
                if cancel.load(Ordering::SeqCst) || failed.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
                    return;
                }
                let Some(id) = ids.get(next.fetch_add(1, Ordering::SeqCst)) else { return };
                match one(id) {
                    Ok(()) => locked(progress).done += 1,
                    Err(e) => *failed.lock().unwrap_or_else(|e| e.into_inner()) = Some(e),
                }
            });
        }
    });
    if let Some(e) = failed.into_inner().unwrap_or_else(|e| e.into_inner()) {
        return Err(e);
    }
    if !cancel.load(Ordering::SeqCst) {
        // A killed download may have left half files.
        for entry in std::fs::read_dir(&part)?.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "tmp")) {
            let _ = std::fs::remove_file(entry.path());
        }
        write(&part.join(INDEX), &serde_json::to_vec(&ids)?)?;
        if target.exists() {
            std::fs::remove_dir_all(&target).context("the old set cannot be removed")?;
        }
        own::rename_patiently(&part, &target)?;
        // Older versions go; one held open by another program goes with the next download.
        let _ = remove_folders(packs, set, Some(&name));
    }
    Ok(())
}

/// The online sets as one editor session sees them.
pub struct Online {
    net: Net,
    cache: PathBuf,
    /// Downloaded sets, one folder each.
    packs: PathBuf,
    cap: u64,
    /// A failure was logged and nothing has worked since.
    failed: bool,
    progress: Arc<Mutex<Progress>>,
    cancel: Arc<AtomicBool>,
    /// When the window last asked anything.
    seen: Arc<Mutex<Instant>>,
    quiet: Duration,
}

impl Online {
    pub fn new(cache: PathBuf, packs: PathBuf) -> Self {
        Self::with(cache, packs, "https://data.jsdelivr.com/v1/packages/npm/".into(), "https://cdn.jsdelivr.net/npm/".into(), CAP)
    }

    pub(super) fn with(cache: PathBuf, packs: PathBuf, list_base: String, file_base: String, cap: u64) -> Self {
        Online { net: Net::new(list_base, file_base), cache, packs, cap, failed: false, progress: Default::default(), cancel: Default::default(), seen: Arc::new(Mutex::new(Instant::now())), quiet: QUIET }
    }

    /// The window is still there.
    pub fn touch(&self) {
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
    }

    fn note(&mut self, error: Option<&anyhow::Error>) {
        if let Some(e) = error.filter(|_| !self.failed) {
            tracing::warn!("online icons: {e:#}");
        }
        self.failed = error.is_some();
    }

    pub fn index(&mut self, id: &str) -> anyhow::Result<Vec<String>> {
        let set = set(id)?;
        let cached = self.cache.join(format!("{}-{INDEX}", folder(set)));
        if let Some(ids) = read_index(&self.packs.join(folder(set)).join(INDEX)).or_else(|| read_index(&cached)) {
            return Ok(ids);
        }
        let ids = self.net.list(set);
        self.note(ids.as_ref().err());
        let ids = ids?;
        if write(&cached, &serde_json::to_vec(&ids)?).is_ok() {
            self.evict();
        }
        Ok(ids)
    }

    /// Raw SVGs of up to eight icons; the ones that cannot be had are left out.
    pub fn fetch(&mut self, id: &str, ids: &[String]) -> BTreeMap<String, Vec<u8>> {
        let mut found = BTreeMap::new();
        let Ok(set) = set(id) else { return found };
        let mut missing = Vec::new();
        for icon in ids.iter().filter(|i| valid(set, i)).take(BATCH) {
            if let Ok(bytes) = std::fs::read(self.packs.join(folder(set)).join(file_name(icon))) {
                found.insert(icon.clone(), bytes);
                continue;
            }
            let path = self.cache.join(format!("{}-{}", folder(set), file_name(icon)));
            match std::fs::read(&path) {
                Ok(bytes) => {
                    // Used now: it stays longer.
                    let _ = std::fs::File::options().write(true).open(&path).and_then(|f| f.set_modified(SystemTime::now()));
                    found.insert(icon.clone(), bytes);
                }
                Err(_) => missing.push((icon, path)),
            }
        }
        if missing.is_empty() {
            return found;
        }
        // shortcut: downloads hold up the server thread; a worker thread if saves ever feel held up.
        let net = &self.net;
        let got: Vec<_> = std::thread::scope(|s| {
            let running: Vec<_> = missing.iter().map(|(icon, _)| s.spawn(move || net.file(set, icon))).collect();
            running.into_iter().map(|t| t.join().unwrap_or_else(|_| Err(anyhow::anyhow!("download stopped")))).collect()
        });
        let (mut error, mut any) = (None, false);
        for ((icon, path), bytes) in missing.into_iter().zip(got) {
            match bytes {
                Ok(bytes) => {
                    any = true;
                    let _ = write(&path, &bytes);
                    found.insert(icon.clone(), bytes);
                }
                Err(e) => error = Some(e),
            }
        }
        self.note(error.as_ref().filter(|_| !any));
        self.evict();
        found
    }

    /// Oldest unused cache files go until the cache fits.
    fn evict(&self) {
        let mut files: Vec<_> = std::fs::read_dir(&self.cache).into_iter().flatten().flatten()
            .filter_map(|e| e.metadata().ok().filter(|m| m.is_file()).map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), e.path())))
            .collect();
        let mut size: u64 = files.iter().map(|f| f.1).sum();
        files.sort();
        for (_, len, path) in files {
            if size <= self.cap {
                break;
            }
            if std::fs::remove_file(path).is_ok() {
                size -= len;
            }
        }
    }

    /// Downloads a whole set in the background; one at a time.
    pub fn start(&mut self, id: &str) -> anyhow::Result<()> {
        let set = set(id)?;
        {
            let mut p = locked(&self.progress);
            anyhow::ensure!(!p.running, "a download is already running");
            *p = Progress { set: set.id, running: true, ..Default::default() };
        }
        self.cancel = Arc::default();
        let (net, progress, cancel) = (self.net.clone(), self.progress.clone(), self.cancel.clone());
        self.touch();
        let (packs, seen, quiet) = (self.packs.clone(), self.seen.clone(), self.quiet);
        std::thread::spawn(move || {
            let gone = || seen.lock().unwrap_or_else(|e| e.into_inner()).elapsed() > quiet;
            let r = download(&net, set, &packs, &progress, &cancel, &gone);
            let mut p = locked(&progress);
            p.running = false;
            if let Some(e) = r.err().filter(|_| !cancel.load(Ordering::SeqCst)) {
                tracing::warn!("icon set not downloaded: {e:#}");
                p.error = Some(format!("{e:#}"));
            }
        });
        Ok(())
    }

    /// The download stops after the requests it has under way.
    pub fn cancel(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// Removes a downloaded set; icons already in the profile are copies and stay.
    pub fn remove(&mut self, id: &str) -> anyhow::Result<()> {
        let set = set(id)?;
        {
            let p = locked(&self.progress);
            anyhow::ensure!(!(p.running && p.set == set.id), "the download is still running");
        }
        Ok(remove_folders(&self.packs, set, None)?)
    }

    pub fn state(&self) -> Value {
        let p = locked(&self.progress);
        json!(SETS.iter().map(|s| {
            let mine = p.set == s.id;
            json!({"id": s.id, "name": s.name, "licence": s.licence,
                "installed": self.packs.join(folder(s)).join(INDEX).is_file(),
                "running": mine && p.running, "done": if mine { p.done } else { 0 }, "total": if mine { p.total } else { 0 },
                "error": if mine { p.error.clone() } else { None }})
        }).collect::<Vec<_>>())
    }
}

impl Drop for Online {
    /// The window is closed: nothing keeps downloading.
    fn drop(&mut self) {
        self.cancel();
    }
}

fn is_colour(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn is_colours(fg: &str, bg: &str) -> bool {
    is_colour(fg) && (bg.is_empty() || is_colour(bg))
}

/// A 24×24 icon as the picture of a key: 196×196, symbol in `fg`, background `bg` ("" = transparent).
pub fn colour(svg: &[u8], fg: &str, bg: &str) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(is_colours(fg, bg), "not a colour");
    let clean = String::from_utf8(icons::clean(svg, "svg")?)?;
    let (_, attributes, closed, used) = icons::tag(clean.strip_prefix('<').context("not an SVG picture")?).context("not an SVG picture")?;
    let get = |name: &str| attributes.iter().find(|(k, _)| k == name).map(|(_, v)| v.replace('"', "&quot;"));
    anyhow::ensure!(get("viewBox").as_deref() == Some("0 0 24 24"), "not a 24×24 icon");
    let inner = if closed { "" } else { &clean[1 + used..clean.rfind("</").context("not an SVG picture")?] };
    let mut group = format!(" fill=\"{}\"", get("fill").unwrap_or_else(|| fg.into()));
    for name in ["stroke", "stroke-width", "stroke-linecap", "stroke-linejoin"] {
        if let Some(v) = get(name) {
            group.push_str(&format!(" {name}=\"{v}\""));
        }
    }
    let paint = |s: &str| s.replace("currentColor", fg);
    let back = if bg.is_empty() { String::new() } else { format!("<rect width=\"196\" height=\"196\" fill=\"{bg}\"/>") };
    Ok(format!(
        "<svg width=\"196\" height=\"196\" viewBox=\"0 0 196 196\" xmlns=\"http://www.w3.org/2000/svg\">{back}<g transform=\"translate(38 38) scale(5)\"{}>{}</g></svg>",
        paint(&group), paint(inner)
    )
    .into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testutil::temp;
    use std::sync::atomic::AtomicUsize;

    const LUCIDE: &str = "<!-- @license lucide-static - ISC -->\n<svg\n class=\"lucide\"\n xmlns=\"http://www.w3.org/2000/svg\"\n width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\">\n <path d=\"M5 17H4\" />\n</svg>\n";
    const FILLED: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="currentColor"><path stroke="none" d="M0 0h24v24H0z" fill="none" /><path d="M8 7z" /></svg>"#;
    const BRAND: &str = r#"<svg role="img" viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg"><title>GitHub</title><path d="M12 .297z"/></svg>"#;

    fn text(svg: &str, fg: &str, bg: &str) -> String {
        String::from_utf8(colour(svg.as_bytes(), fg, bg).unwrap()).unwrap()
    }

    #[test]
    fn colour_wraps_into_196() {
        for s in [LUCIDE, FILLED, BRAND] {
            let out = text(s, "#ffffff", "");
            assert!(out.contains(r#"viewBox="0 0 196 196""#) && out.contains(r#"<g transform="translate(38 38) scale(5)""#), "{out}");
            assert_eq!(out.matches("<svg").count(), 1, "{out}");
        }
    }

    #[test]
    fn colour_replaces_current_colour() {
        let out = text(LUCIDE, "#ff0000", "");
        for part in [r##"stroke="#ff0000""##, r#"fill="none""#, r#"stroke-width="2""#, r#"stroke-linecap="round""#, "M5 17H4"] {
            assert!(out.contains(part), "{part}: {out}");
        }
        assert!(!out.contains("currentColor"), "{out}");
    }

    #[test]
    fn colour_fills_brand_icon() {
        assert!(text(BRAND, "#ff0000", "").contains(r##"scale(5)" fill="#ff0000""##));
        let out = text(FILLED, "#ff0000", "");
        assert!(out.contains(r##"scale(5)" fill="#ff0000""##) && out.contains(r#"fill="none""#), "{out}");
    }

    #[test]
    fn background_only_when_set() {
        assert!(text(BRAND, "#ffffff", "#000000").contains(r##"<rect width="196" height="196" fill="#000000"/>"##));
        assert!(!text(BRAND, "#ffffff", "").contains("<rect"));
    }

    #[test]
    fn bad_colour_or_picture_refused() {
        assert!(colour(BRAND.as_bytes(), "red", "").is_err());
        assert!(colour(BRAND.as_bytes(), "#12345\"", "").is_err());
        assert!(colour(BRAND.as_bytes(), "#ffffff", "blue").is_err());
        assert!(colour(b"<html></html>", "#ffffff", "").is_err());
        assert!(colour(br#"<svg viewBox="0 0 512 512"/>"#, "#ffffff", "").is_err());
    }

    /// A jsDelivr stand-in: lists for every package, `/files/…/{name}.svg` answers by name.
    struct Fake {
        base: String,
        hits: Arc<AtomicUsize>,
        /// While set, the icon "two" is not found.
        broken: Arc<AtomicBool>,
        srv: Arc<tiny_http::Server>,
    }
    impl Fake {
        fn new() -> Self {
            let srv = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
            let base = format!("http://{}", srv.server_addr().to_ip().unwrap());
            let (hits, broken) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
            let (s, h, b) = (srv.clone(), hits.clone(), broken.clone());
            std::thread::spawn(move || {
                for req in s.incoming_requests() {
                    h.fetch_add(1, Ordering::SeqCst);
                    let url = req.url().to_string();
                    let (code, body) = if url.starts_with("/list/") {
                        let names = ["/icons/two.svg", "/icons/one.svg", "/icons/Bad Name.svg", "/font/lucide.svg", "/icons/outline/star.svg", "/icons/filled/star.svg", "/categories/outline/x/y.svg", "/package.json"];
                        (200, json!({"files": names.map(|n| json!({"name": n}))}).to_string())
                    } else if url.ends_with("/html.svg") {
                        (200, "<html>error</html>".to_string())
                    } else if url.ends_with("/big.svg") {
                        (200, format!("<svg viewBox=\"0 0 24 24\">{}</svg>", " ".repeat(200_000)))
                    } else if url.ends_with("/gone.svg") || (url.ends_with("/two.svg") && b.load(Ordering::SeqCst)) {
                        (404, "no".to_string())
                    } else {
                        (200, BRAND.to_string())
                    };
                    let _ = req.respond(tiny_http::Response::from_string(body).with_status_code(code));
                }
            });
            Fake { base, hits, broken, srv }
        }
        fn hits(&self) -> usize {
            self.hits.load(Ordering::SeqCst)
        }
        fn online(&self, tag: &str, cap: u64) -> Online {
            let d = temp(&format!("online-{tag}"));
            Online::with(d.join("cache"), d.join("packs"), format!("{}/list/", self.base), format!("{}/files/", self.base), cap)
        }
    }
    impl Drop for Fake {
        fn drop(&mut self) {
            self.srv.unblock();
        }
    }
    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }
    fn files(dir: &Path) -> usize {
        std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0)
    }

    #[test]
    fn index_lists_icons_of_the_set() {
        let f = Fake::new();
        let mut o = f.online("index", CAP);
        assert_eq!(o.index("lucide").unwrap(), ["one", "two"]);
        assert_eq!(o.index("tabler").unwrap(), ["filled/star", "outline/star"]);
        assert!(o.index("nope").is_err());
    }

    #[test]
    fn second_fetch_comes_from_the_cache() {
        let f = Fake::new();
        let mut o = f.online("cached", CAP);
        o.index("lucide").unwrap();
        assert_eq!(o.fetch("lucide", &ids(&["one"])).len(), 1);
        let before = f.hits();
        assert_eq!(o.fetch("lucide", &ids(&["one"]))["one"], BRAND.as_bytes());
        assert_eq!((o.index("lucide").unwrap().len(), f.hits()), (2, before));
    }

    #[test]
    fn bad_ids_never_requested() {
        let f = Fake::new();
        let mut o = f.online("ids", CAP);
        assert!(o.fetch("lucide", &ids(&["..", "../x", "a/b", "%2e", "A", ""])).is_empty());
        assert!(o.fetch("tabler", &ids(&["star", "outline/../x", "other/x", "outline/a/b"])).is_empty());
        assert!(o.fetch("nope", &ids(&["one"])).is_empty());
        assert_eq!(f.hits(), 0);
    }

    #[test]
    fn wrong_answer_not_cached() {
        let f = Fake::new();
        let mut o = f.online("wrong", CAP);
        assert!(o.fetch("lucide", &ids(&["gone", "html", "big"])).is_empty());
        assert_eq!(files(&o.cache), 0);
    }

    #[test]
    fn cache_stays_under_cap_oldest_unused_first() {
        let f = Fake::new();
        let mut o = f.online("cap", 2 * BRAND.len() as u64 + 10);
        let age = |o: &Online, name: &str, secs: u64| {
            let file = std::fs::File::options().write(true).open(o.cache.join(name)).unwrap();
            file.set_modified(std::time::SystemTime::now() - Duration::from_secs(secs)).unwrap();
        };
        o.fetch("lucide", &ids(&["a"]));
        o.fetch("lucide", &ids(&["b"]));
        age(&o, "lucide-1.87.0-a.svg", 100);
        age(&o, "lucide-1.87.0-b.svg", 50);
        o.fetch("lucide", &ids(&["a"])); // read again: used just now
        o.fetch("lucide", &ids(&["c"]));
        assert!(o.cache.join("lucide-1.87.0-a.svg").exists() && o.cache.join("lucide-1.87.0-c.svg").exists());
        assert!(!o.cache.join("lucide-1.87.0-b.svg").exists());
    }

    #[test]
    fn offline_is_logged_once() {
        let f = Fake::new();
        let mut o = f.online("log", CAP);
        o.fetch("lucide", &ids(&["gone"]));
        assert!(o.failed);
        o.fetch("lucide", &ids(&["one"]));
        assert!(!o.failed);
    }

    fn wait(o: &Online, set: &str) -> Value {
        for _ in 0..500 {
            let s = o.state().as_array().unwrap().iter().find(|s| s["id"] == set).unwrap().clone();
            if s["running"] == false {
                return s;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("download did not end");
    }

    #[test]
    fn download_installs_set_and_reports_progress() {
        let f = Fake::new();
        let mut o = f.online("dl", CAP);
        o.start("lucide").unwrap();
        let s = wait(&o, "lucide");
        assert_eq!((&s["installed"], &s["done"], &s["total"], &s["error"]), (&json!(true), &json!(2), &json!(2), &Value::Null), "{s}");
        assert_eq!(o.state()[1]["installed"], false);
        assert_eq!(files(&o.packs.join("lucide-1.87.0")), 3);
        assert!(!o.packs.join("lucide-1.87.0.part").exists());
    }

    #[test]
    fn installed_set_needs_no_network() {
        let f = Fake::new();
        let mut o = f.online("local", CAP);
        o.start("lucide").unwrap();
        wait(&o, "lucide");
        std::fs::remove_dir_all(&o.cache).ok();
        let before = f.hits();
        assert_eq!(o.index("lucide").unwrap(), ["one", "two"]);
        assert_eq!(o.fetch("lucide", &ids(&["one", "two"])).len(), 2);
        assert_eq!(f.hits(), before);
    }

    #[test]
    fn failed_download_installs_nothing_and_resumes() {
        let f = Fake::new();
        let mut o = f.online("resume", CAP);
        f.broken.store(true, Ordering::SeqCst);
        o.start("lucide").unwrap();
        let s = wait(&o, "lucide");
        assert!(s["installed"] == false && s["error"].as_str().unwrap().contains("404"), "{s}");
        assert!(!o.packs.join("lucide-1.87.0").exists());
        f.broken.store(false, Ordering::SeqCst);
        o.start("lucide").unwrap();
        assert_eq!(wait(&o, "lucide")["installed"], true);
    }

    #[test]
    fn cancel_stops_and_second_download_is_refused() {
        // A listener that never answers keeps the download running.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/", silent.local_addr().unwrap());
        let d = temp("online-cancel");
        let mut o = Online::with(d.join("cache"), d.join("packs"), base.clone(), base, CAP);
        o.start("lucide").unwrap();
        assert!(o.start("tabler").is_err());
        o.cancel();
        drop(silent);
        wait(&o, "lucide");
        assert_eq!(o.state()[0]["installed"], false);
        assert!(o.state()[0]["error"].is_null(), "a cancel is not an error");
    }

    #[test]
    #[ignore = "needs the internet: cargo test real_sets -- --ignored"]
    fn real_sets_answer() {
        let d = temp("online-real");
        let mut o = Online::new(d.join("cache"), d.join("packs"));
        for s in &SETS {
            let all = o.index(s.id).unwrap();
            let some: Vec<String> = all.iter().take(8).cloned().collect();
            let got = o.fetch(s.id, &some);
            assert_eq!(got.len(), 8, "{}", s.id);
            for svg in got.values() {
                colour(svg, "#ffffff", "#000000").unwrap();
            }
        }
        for (i, s) in SETS.iter().enumerate() {
            o.start(s.id).unwrap();
            let mut state = o.state()[i].clone();
            for _ in 0..6000 {
                if state["running"] == false {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
                state = o.state()[i].clone();
            }
            println!("{state}");
            assert_eq!(state["installed"], true, "{state}");
        }
    }

    #[test]
    fn writes_side_by_side_do_not_collide() {
        let path = temp("online-write").join("a.svg");
        std::thread::scope(|s| {
            let running: Vec<_> = (0..8).map(|_| s.spawn(|| (0..30).try_for_each(|_| write(&path, b"x")))).collect();
            for t in running {
                t.join().unwrap().unwrap();
            }
        });
        assert_eq!(files(path.parent().unwrap()), 1);
    }

    #[test]
    fn versions_do_not_mix_and_leftovers_stay_out() {
        let f = Fake::new();
        let mut o = f.online("version", CAP);
        let set = &SETS[0];
        assert_eq!(folder(set), "lucide-1.87.0");
        std::fs::create_dir_all(o.packs.join("lucide-0.1.0")).unwrap();
        std::fs::create_dir_all(o.packs.join("lucide-1.87.0.part")).unwrap();
        std::fs::write(o.packs.join("lucide-1.87.0.part/one.7.tmp"), b"half").unwrap();
        o.start("lucide").unwrap();
        wait(&o, "lucide");
        assert_eq!((files(&o.packs.join(folder(set))), files(&o.packs)), (3, 1));
        o.index("tabler").unwrap();
        assert!(o.cache.join("tabler-3.55.0-index.json").exists());
    }

    #[test]
    fn download_stops_when_the_page_is_silent() {
        let f = Fake::new();
        let mut o = f.online("silent", CAP);
        o.quiet = Duration::ZERO;
        o.start("lucide").unwrap();
        let s = wait(&o, "lucide");
        assert_eq!((&s["installed"], &s["error"]), (&json!(false), &Value::Null), "{s}");
    }

    #[test]
    fn remove_deletes_set() {
        let f = Fake::new();
        let mut o = f.online("remove", CAP);
        o.start("lucide").unwrap();
        wait(&o, "lucide");
        o.remove("lucide").unwrap();
        assert!(!o.packs.join("lucide-1.87.0").exists());
        assert_eq!(o.state()[0]["installed"], false);
        assert!(o.remove("..").is_err());
    }
}
