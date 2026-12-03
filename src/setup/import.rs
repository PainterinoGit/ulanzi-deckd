//! Icon packs from outside: a pack file (.streamDeckIconPack or .zip) or a GitHub repository, unpacked into the
//! library as a pack of deckd's own.

use super::icons;
use super::library::OWN;
use anyhow::Context;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// A hostile or huge archive stays harmless: entries looked at, pictures taken, bytes per picture and in all.
const ENTRIES_MAX: usize = 20_000;
const PICTURES_MAX: usize = 3000;
const PICTURE_MAX: u64 = 2 * 1024 * 1024;
const TOTAL_MAX: u64 = 200 * 1024 * 1024;
const DOWNLOAD_MAX: u64 = 100 * 1024 * 1024;

/// A pack name that is a safe folder name.
fn folder_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).take(60).collect();
    let clean = clean.trim().trim_end_matches('.').trim();
    if clean.is_empty() || clean.chars().all(|c| c == '.') {
        return "Icons".into();
    }
    let reserved = ["con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "lpt1", "lpt2", "lpt3"];
    if reserved.contains(&clean.split('.').next().unwrap_or_default().to_ascii_lowercase().as_str()) {
        return format!("{clean} pack");
    }
    clean.to_string()
}

/// "name.ext" of an archive entry, made harmless; None for what is not an icon.
fn picture_name(entry: &str) -> Option<(String, String)> {
    if entry.split(['/', '\\']).any(|p| p == "__MACOSX") {
        return None;
    }
    let file = entry.rsplit(['/', '\\']).next()?;
    let (stem, ext) = file.rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    if file.starts_with('.') || !icons::is_picture(Path::new(file)) {
        return None;
    }
    Some((folder_name(stem), ext))
}

fn read_limited(r: impl Read, max: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    // One more than allowed: what the archive claims about sizes is not trusted.
    r.take(max + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= max).then_some(bytes)
}

/// Unpacks the pictures of an archive into a new pack under `deckd_dir`; returns its library id.
pub fn unpack(archive: impl Read + Seek, fallback: &str, deckd_dir: &Path) -> anyhow::Result<String> {
    let mut zip = zip::ZipArchive::new(archive).context("not a zip file")?;
    let all: Vec<String> = zip.file_names().take(ENTRIES_MAX).filter_map(|n| n.ok().map(|n| n.into_owned())).collect();
    // The shallowest manifest names the pack.
    let manifest = all.iter().filter(|n| n.rsplit('/').next() == Some("manifest.json")).min_by_key(|n| n.matches('/').count());
    let name = manifest.and_then(|m| read_limited(zip.by_name(m).ok()?, 64 * 1024))
        .and_then(|b| serde_json::from_slice::<Value>(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b)).ok())
        .and_then(|v| v["Name"].as_str().map(str::to_string));
    let name = folder_name(name.as_deref().unwrap_or(fallback));
    // A Stream Deck pack keeps its icons in …sdIconPack/icons/; previews and logos beside it are not icons.
    let stream_deck = |n: &String| n.contains(".sdIconPack/icons/");
    let only_icons = all.iter().any(stream_deck);
    let mut wanted: Vec<&String> = all.iter().filter(|n| !only_icons || stream_deck(n)).collect();
    wanted.sort();

    let own_dir = deckd_dir.join(OWN);
    let target = own_dir.join(&name);
    anyhow::ensure!(!target.exists(), "a pack named {name:?} is already there - delete it first");
    // Beside the packs, not among them: a half pack is never listed.
    let part = deckd_dir.join(format!("{OWN}.part"));
    let _ = std::fs::remove_dir_all(&part);
    std::fs::create_dir_all(&part)?;
    let result = (|| -> anyhow::Result<()> {
        let (mut taken, mut total) = (HashSet::new(), 0u64);
        for entry in wanted {
            if taken.len() >= PICTURES_MAX {
                break;
            }
            let Some((stem, ext)) = picture_name(entry) else { continue };
            let Some(bytes) = zip.by_name(entry).ok().and_then(|f| read_limited(f, PICTURE_MAX)) else { continue };
            let Ok(bytes) = icons::clean(&bytes, &ext) else { continue };
            total += bytes.len() as u64;
            anyhow::ensure!(total <= TOTAL_MAX, "the pack is larger than 200 MB");
            let mut file = format!("{stem}.{ext}");
            let mut n = 1;
            while !taken.insert(file.to_lowercase()) {
                n += 1;
                file = format!("{stem}-{n}.{ext}");
            }
            std::fs::write(part.join(&file), bytes)?;
        }
        anyhow::ensure!(!taken.is_empty(), "no usable pictures in it");
        std::fs::write(part.join("manifest.json"), json!({"Name": name}).to_string())?;
        std::fs::create_dir_all(&own_dir)?;
        Ok(crate::profile::own::rename_patiently(&part, &target)?)
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&part);
    }
    std::fs::create_dir_all(&own_dir)?;
    result.map(|()| format!("o:{name}"))
}

/// A pack file chosen by the user.
pub fn file(path: &Path, deckd_dir: &Path) -> anyhow::Result<String> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    unpack(std::io::BufReader::new(std::fs::File::open(path).context("the file cannot be read")?), &stem, deckd_dir)
}

/// (owner, repository) of a GitHub address.
fn repository(url: &str) -> anyhow::Result<(String, String)> {
    let rest = url.trim().strip_prefix("https://github.com/").context("expected an address like https://github.com/name/repository")?;
    let mut parts = rest.split(['/', '?', '#']);
    let good = |s: &str| !s.is_empty() && s != "." && s != ".." && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    let (owner, repo) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    anyhow::ensure!(good(owner) && good(repo), "expected an address like https://github.com/name/repository");
    Ok((owner.into(), repo.into()))
}

#[derive(Default)]
struct State {
    running: bool,
    bytes: u64,
    error: Option<String>,
    added: Option<String>,
}

fn locked(s: &Mutex<State>) -> MutexGuard<'_, State> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

fn fetch(url: &str, to: &Path, state: &Mutex<State>, cancel: &AtomicBool) -> anyhow::Result<()> {
    let https = url.starts_with("https:");
    let agent: ureq::Agent = ureq::Agent::config_builder().max_redirects(0).https_only(https).timeout_global(Some(Duration::from_secs(180))).build().into();
    let mut r = match agent.get(url).call() {
        Ok(r) => r,
        Err(ureq::Error::StatusCode(code)) => anyhow::bail!("GitHub answered {code}"),
        Err(e) => return Err(e.into()),
    };
    anyhow::ensure!(r.status().as_u16() == 200, "GitHub answered {}", r.status().as_u16());
    let mut body = r.body_mut().with_config().limit(DOWNLOAD_MAX).reader();
    let mut out = std::fs::File::create(to)?;
    let mut chunk = [0u8; 64 * 1024];
    loop {
        anyhow::ensure!(!cancel.load(Ordering::SeqCst), "cancelled");
        let n = body.read(&mut chunk).context("the download broke off (packs up to 100 MB)")?;
        if n == 0 {
            return Ok(());
        }
        out.write_all(&chunk[..n])?;
        locked(state).bytes += n as u64;
    }
}

/// One repository download at a time, in the background.
pub struct Job {
    base: String,
    state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
}

impl Job {
    pub fn new() -> Self {
        Self::with("https://codeload.github.com/".into())
    }

    pub(super) fn with(base: String) -> Self {
        Job { base, state: Default::default(), cancel: Default::default() }
    }

    pub fn start(&mut self, address: &str, deckd_dir: &Path) -> anyhow::Result<()> {
        let (owner, repo) = repository(address)?;
        {
            let mut s = locked(&self.state);
            anyhow::ensure!(!s.running, "a download is already running");
            *s = State { running: true, ..Default::default() };
        }
        self.cancel = Arc::default();
        let url = format!("{}{owner}/{repo}/zip/HEAD", self.base);
        let (state, cancel, dir) = (self.state.clone(), self.cancel.clone(), deckd_dir.to_path_buf());
        std::thread::spawn(move || {
            let to: PathBuf = dir.join("icon-download.zip");
            let r = std::fs::create_dir_all(&dir).map_err(anyhow::Error::from)
                .and_then(|()| fetch(&url, &to, &state, &cancel))
                .and_then(|()| unpack(std::io::BufReader::new(std::fs::File::open(&to)?), &repo, &dir));
            let _ = std::fs::remove_file(&to);
            let mut s = locked(&state);
            s.running = false;
            match r {
                Ok(id) => s.added = Some(id),
                Err(_) if cancel.load(Ordering::SeqCst) => {}
                Err(e) => {
                    tracing::warn!("icon pack not downloaded: {e:#}");
                    s.error = Some(format!("{e:#}"));
                }
            }
        });
        Ok(())
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn state(&self) -> Value {
        let s = locked(&self.state);
        json!({"running": s.running, "bytes": s.bytes, "error": s.error, "added": s.added})
    }
}

impl Drop for Job {
    /// The window is closed: nothing keeps downloading.
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testutil::temp;
    use std::io::{Cursor, Write};

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n1";

    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in files {
            w.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(bytes).unwrap();
        }
        w.finish().unwrap().into_inner()
    }
    fn names(dir: &Path) -> Vec<String> {
        let mut n: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        n.sort();
        n
    }
    fn run(tag: &str, files: &[(&str, &[u8])]) -> (anyhow::Result<String>, PathBuf) {
        let d = temp(&format!("imp-pack-{tag}"));
        let r = unpack(Cursor::new(zip(files)), "Fallback", &d);
        (r, d)
    }

    #[test]
    fn stream_deck_pack_takes_its_icons_and_name() {
        let (r, d) = run("sd", &[
            ("com.x.sdIconPack/manifest.json", br#"{"Name":"Nice: Pack"}"#),
            ("com.x.sdIconPack/preview.png", PNG),
            ("com.x.sdIconPack/icons/a.png", PNG),
            ("com.x.sdIconPack/icons/sub/a.png", PNG),
        ]);
        assert_eq!(r.unwrap(), "o:Nice_ Pack");
        assert_eq!(names(&d.join(OWN).join("Nice_ Pack")), ["a-2.png", "a.png", "manifest.json"]);
    }

    #[test]
    fn any_zip_takes_every_good_picture_and_nothing_else() {
        let (r, d) = run("any", &[
            ("repo-main/art/one.png", PNG),
            ("repo-main/two.svg", br#"<svg><script>x</script><path d="M0"/></svg>"#),
            ("repo-main/fake.png", b"MZ not a picture"),
            ("repo-main/run.exe", b"MZ"),
            ("repo-main/.hidden.png", PNG),
            ("__MACOSX/one.png", PNG),
            ("../../escape.png", PNG),
        ]);
        r.unwrap();
        let pack = d.join(OWN).join("Fallback");
        assert_eq!(names(&pack), ["escape.png", "manifest.json", "one.png", "two.svg"]);
        assert!(!std::fs::read_to_string(pack.join("two.svg")).unwrap().contains("script"));
        assert!(!d.parent().unwrap().join("escape.png").exists());
    }

    #[test]
    fn too_large_pictures_are_left_out() {
        let big = [PNG, &vec![0; 3 * 1024 * 1024]].concat();
        let (r, d) = run("big", &[("big.png", &big), ("ok.png", PNG)]);
        r.unwrap();
        assert_eq!(names(&d.join(OWN).join("Fallback")), ["manifest.json", "ok.png"]);
    }

    #[test]
    fn nothing_usable_or_taken_name_leaves_nothing() {
        let (r, d) = run("none", &[("readme.txt", b"x")]);
        assert!(r.is_err());
        assert!(names(&d).iter().all(|n| n == OWN) && names(&d.join(OWN)).is_empty(), "{:?}", names(&d));
        unpack(Cursor::new(zip(&[("a.png", PNG)])), "P", &d).unwrap();
        assert!(unpack(Cursor::new(zip(&[("b.png", PNG)])), "P", &d).unwrap_err().to_string().contains("already"));
        assert_eq!(names(&d.join(OWN).join("P")), ["a.png", "manifest.json"]);
        assert!(unpack(Cursor::new(b"no zip".to_vec()), "Q", &d).is_err());
    }

    #[test]
    fn pack_names_stay_folder_names() {
        for (given, name) in [("..", "Icons"), ("a/b\\c:d", "a_b_c_d"), ("  ", "Icons"), ("CON", "CON pack"), ("x.", "x")] {
            assert_eq!(folder_name(given), name, "{given:?}");
        }
    }

    #[test]
    fn only_github_repositories() {
        assert_eq!(repository("https://github.com/Own-er/re.po").unwrap(), ("Own-er".into(), "re.po".into()));
        assert_eq!(repository(" https://github.com/o/r.git/tree/main/x ").unwrap(), ("o".into(), "r".into()));
        for bad in ["http://github.com/o/r", "https://evil.com/o/r", "https://github.com.evil.com/o/r", "https://github.com/o", "https://github.com/../r", "https://github.com/o/%2e%2e", "o/r"] {
            assert!(repository(bad).is_err(), "{bad}");
        }
    }

    fn wait(j: &Job) -> Value {
        for _ in 0..500 {
            let s = j.state();
            if s["running"] == false {
                return s;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("download did not end");
    }

    #[test]
    #[ignore = "needs the internet: cargo test real_repository -- --ignored"]
    fn real_repository_installs() {
        let d = temp("imp-pack-real");
        let mut job = Job::new();
        job.start("https://github.com/Lovely-Sim-Racing/lovely-streamdeck-icons", &d).unwrap();
        for _ in 0..1800 {
            let s = job.state();
            if s["running"] == false {
                println!("{s}");
                assert!(s["added"].is_string(), "{s}");
                println!("{} files", names(&d.join(OWN).join(&s["added"].as_str().unwrap()[2..])).len());
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("too slow");
    }

    #[test]
    fn repository_download_installs_a_pack() {
        let srv = std::sync::Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let base = format!("http://{}/", srv.server_addr().to_ip().unwrap());
        let s = srv.clone();
        std::thread::spawn(move || {
            for req in s.incoming_requests() {
                let (code, body) = if req.url() == "/o/icons/zip/HEAD" { (200, zip(&[("icons-main/a.png", PNG)])) } else { (404, vec![]) };
                let _ = req.respond(tiny_http::Response::from_data(body).with_status_code(code));
            }
        });
        let d = temp("imp-pack-repo");
        let mut job = Job::with(base);
        job.start("https://github.com/o/icons", &d).unwrap();
        let done = wait(&job);
        assert_eq!((&done["added"], &done["error"]), (&json!("o:icons"), &Value::Null), "{done}");
        job.start("https://github.com/o/missing", &d).unwrap();
        let failed = wait(&job);
        assert!(failed["error"].as_str().unwrap().contains("404") && failed["added"].is_null(), "{failed}");
        assert_eq!(names(&d), [OWN], "no download is left behind");
        srv.unblock();
    }
}
