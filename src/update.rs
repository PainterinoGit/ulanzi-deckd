//! New versions of deckd from its GitHub releases: look, download, check the digest, swap the exe.
//! The repository is private for now, so a read-only token can be stored (DPAPI); a public one needs none.

use anyhow::Context;
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const REPOSITORY: &str = "PainterinoGit/ulanzi-deckd";
const API: &str = "https://api.github.com";
const EXE_MAX: u64 = 50 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Release {
    pub version: String,
    /// API address of deckd.exe.
    asset: String,
    size: u64,
    sha256: String,
}

#[derive(Debug, Clone)]
pub struct Updater {
    base: String,
    token_file: PathBuf,
    current: &'static str,
    job: Arc<Mutex<Job>>,
}

/// The download running in the background, and what became of it.
#[derive(Debug, Default)]
struct Job {
    running: bool,
    done: u64,
    total: u64,
    since: Option<Instant>,
    speed: u64,
    installed: Option<String>,
    error: Option<String>,
}

fn locked(job: &Mutex<Job>) -> MutexGuard<'_, Job> {
    job.lock().unwrap_or_else(|e| e.into_inner())
}

fn numbers(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.trim_start_matches('v').split('.').map(|p| p.parse().ok());
    let all = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(all)
}

impl Updater {
    pub fn new(deckd_dir: &Path) -> Self {
        Self::with(API.into(), deckd_dir.join("update.bin"), env!("CARGO_PKG_VERSION"))
    }

    pub(crate) fn with(base: String, token_file: PathBuf, current: &'static str) -> Self {
        Updater { base, token_file, current, job: Default::default() }
    }

    pub fn current(&self) -> &str {
        self.current
    }

    pub fn has_token(&self) -> bool {
        self.token().is_some()
    }

    fn token(&self) -> Option<String> {
        crate::twitch::store::load(&self.token_file)
    }

    /// "" removes the stored token.
    pub fn set_token(&self, token: &str) -> anyhow::Result<()> {
        let token = token.trim();
        if token.is_empty() {
            return match std::fs::remove_file(&self.token_file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            };
        }
        anyhow::ensure!(token.len() <= 300 && token.bytes().all(|b| b.is_ascii_graphic()), "that is not a token");
        crate::twitch::store::save(&self.token_file, &token)
    }

    /// GET with the token; GitHub's redirect to the file host does not get it (ureq drops it there).
    fn get(&self, url: &str, accept: &str, timeout: Duration) -> anyhow::Result<ureq::http::Response<ureq::Body>> {
        let https = self.base.starts_with("https:");
        let agent: ureq::Agent = ureq::Agent::config_builder().https_only(https).max_redirects(3).timeout_global(Some(timeout)).build().into();
        let mut request = agent.get(url).header("User-Agent", "deckd").header("Accept", accept);
        let token = self.token();
        if let Some(t) = &token {
            request = request.header("Authorization", &format!("Bearer {t}"));
        }
        match request.call() {
            Ok(r) => Ok(r),
            Err(ureq::Error::StatusCode(401 | 403 | 404)) if token.is_none() => anyhow::bail!("GitHub shows nothing without a token (the repository is private)"),
            Err(ureq::Error::StatusCode(code)) => anyhow::bail!("GitHub answered {code}: is the token still valid for the repository?"),
            // Not the error itself: it may name the signed download address.
            Err(_) => anyhow::bail!("GitHub cannot be reached"),
        }
    }

    /// The newest release, when it is newer than this deckd.
    pub fn check(&self) -> anyhow::Result<Option<Release>> {
        let url = format!("{}/repos/{REPOSITORY}/releases/latest", self.base);
        let mut r = self.get(&url, "application/vnd.github+json", Duration::from_secs(15))?;
        let v: Value = serde_json::from_reader(r.body_mut().with_config().limit(1024 * 1024).reader()).context("unreadable answer")?;
        let tag = v["tag_name"].as_str().unwrap_or_default();
        let newer = matches!((numbers(tag), numbers(self.current)), (Some(new), Some(old)) if new > old);
        if !newer {
            return Ok(None);
        }
        let exe = v["assets"].as_array().into_iter().flatten().find(|a| a["name"] == "deckd.exe").context("the release has no deckd.exe")?;
        let sha256 = exe["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).context("the release states no checksum")?;
        Ok(Some(Release {
            version: tag.trim_start_matches('v').to_string(),
            asset: exe["url"].as_str().context("the release has no address for deckd.exe")?.to_string(),
            sha256: sha256.to_ascii_lowercase(),
            size: exe["size"].as_u64().unwrap_or_default(),
        }))
    }

    /// Downloads and installs the newest release in the background; `progress` tells how far it is.
    pub fn start(&self, exe: &Path) -> anyhow::Result<()> {
        {
            let mut j = locked(&self.job);
            anyhow::ensure!(!j.running, "a download is already running");
            anyhow::ensure!(j.installed.is_none(), "an update is installed and waits for the restart");
            *j = Job { running: true, ..Default::default() };
        }
        let (me, exe) = (self.clone(), exe.to_path_buf());
        std::thread::spawn(move || {
            let done = me.check().and_then(|r| {
                let r = r.context("there is no newer version")?;
                {
                    let mut j = locked(&me.job);
                    (j.total, j.since) = (r.size, Some(Instant::now()));
                }
                me.install(&r, &exe, &|n| {
                    let mut j = locked(&me.job);
                    j.done = n;
                    let secs = j.since.map(|s| s.elapsed().as_secs_f64()).unwrap_or_default();
                    j.speed = (n as f64 / secs.max(0.1)) as u64;
                })?;
                Ok(r.version)
            });
            let mut j = locked(&me.job);
            j.running = false;
            match done {
                Ok(version) => {
                    tracing::info!("deckd {version} installed");
                    j.installed = Some(version);
                }
                Err(e) => {
                    tracing::warn!("update not installed: {e:#}");
                    j.error = Some(format!("{e:#}"));
                }
            }
        });
        Ok(())
    }

    /// `{running, done, total, speed (bytes/s), installed, error}`.
    pub fn progress(&self) -> Value {
        let j = locked(&self.job);
        serde_json::json!({"running": j.running, "done": j.done, "total": j.total, "speed": j.speed, "installed": j.installed, "error": j.error})
    }

    pub fn installed(&self) -> bool {
        locked(&self.job).installed.is_some()
    }

    /// Puts the release in `exe`'s place; the old one stays beside it as `deckd.prev.exe`. A running exe can be
    /// renamed, so this works on ourselves; it takes effect with the next start.
    pub fn install(&self, release: &Release, exe: &Path, progress: &dyn Fn(u64)) -> anyhow::Result<()> {
        use sha2::{Digest, Sha256};
        let mut r = self.get(&release.asset, "application/octet-stream", Duration::from_secs(600))?;
        let mut body = r.body_mut().with_config().limit(EXE_MAX).reader();
        let (mut bytes, mut chunk) = (Vec::new(), [0u8; 64 * 1024]);
        loop {
            let n = body.read(&mut chunk).context("the download broke off")?;
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..n]);
            progress(bytes.len() as u64);
        }
        let sum: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        anyhow::ensure!(sum == release.sha256 && bytes.starts_with(b"MZ"), "the download does not match the release's checksum");
        let (new, old) = (exe.with_extension("new.exe"), exe.with_extension("prev.exe"));
        std::fs::write(&new, &bytes).context("the new exe cannot be written")?;
        let swapped = (|| -> std::io::Result<()> {
            match std::fs::remove_file(&old) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
            std::fs::rename(exe, &old)?;
            std::fs::rename(&new, exe).inspect_err(|_| {
                let _ = std::fs::rename(&old, exe);
            })
        })();
        if swapped.is_err() {
            let _ = std::fs::remove_file(&new);
        }
        swapped.context("the exe cannot be replaced")
    }
}

/// Looks after the start and once a day; each new version is told once.
pub fn watch(updater: Updater, tell: impl Fn(&str) + Send + 'static) {
    std::thread::spawn(move || {
        let mut told = String::new();
        loop {
            std::thread::sleep(Duration::from_secs(30));
            match updater.check() {
                Ok(Some(r)) if r.version != told => {
                    tracing::info!("deckd {} is available", r.version);
                    tell(&r.version);
                    told = r.version;
                }
                Ok(_) => {}
                Err(e) => tracing::debug!("update check: {e:#}"),
            }
            std::thread::sleep(Duration::from_secs(24 * 60 * 60));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testutil::temp;
    use std::sync::{Arc, Mutex};

    const NEW: &[u8] = b"MZ new deckd";

    fn digest(bytes: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }

    type Seen = Arc<Mutex<Vec<(String, Option<String>)>>>;

    /// A GitHub stand-in: one release with `tag`, whose asset claims `sha`.
    fn github(tag: &'static str, sha: String) -> (String, Seen) {
        let srv = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", srv.server_addr().to_ip().unwrap());
        let (seen, b) = (Seen::default(), base.clone());
        let s = seen.clone();
        std::thread::spawn(move || {
            for req in srv.incoming_requests() {
                let auth = req.headers().iter().find(|h| h.field.equiv("authorization")).map(|h| h.value.to_string());
                s.lock().unwrap().push((req.url().to_string(), auth));
                let body = match req.url() {
                    "/repos/PainterinoGit/ulanzi-deckd/releases/latest" => serde_json::json!({"tag_name": tag, "assets": [
                        {"name": "notes.txt", "url": "x", "digest": "sha256:00"},
                        {"name": "deckd.exe", "url": format!("{b}/asset"), "size": NEW.len(), "digest": format!("sha256:{sha}")}]}).to_string().into_bytes(),
                    "/asset" => NEW.to_vec(),
                    _ => b"{}".to_vec(),
                };
                let _ = req.respond(tiny_http::Response::from_data(body));
            }
        });
        (base, seen)
    }

    fn updater(tag: &str, base: &str) -> Updater {
        Updater::with(base.into(), temp(tag).join("update.bin"), "0.1.0")
    }

    #[test]
    fn only_a_newer_version_is_offered() {
        for (tag, expected) in [("v0.2.0", Some("0.2.0")), ("v0.1.1", Some("0.1.1")), ("v0.1.0", None), ("v0.0.9", None), ("nightly", None)] {
            let (base, _) = github(tag, digest(NEW));
            let found = updater("up-ver", &base).check().unwrap();
            assert_eq!(found.map(|r| r.version).as_deref(), expected, "{tag}");
        }
    }

    #[test]
    fn token_is_stored_encrypted_and_sent() {
        let (base, seen) = github("v0.2.0", digest(NEW));
        let u = updater("up-token", &base);
        assert!(!u.has_token());
        u.set_token(" github_pat_secret ").unwrap();
        assert!(u.has_token());
        u.check().unwrap();
        assert_eq!(seen.lock().unwrap().last().unwrap().1.as_deref(), Some("Bearer github_pat_secret"));
        assert!(u.set_token("two words").is_err());
        u.set_token("").unwrap();
        assert!(!u.has_token());
    }

    #[test]
    fn install_swaps_the_exe_and_keeps_the_old_one() {
        let (base, _) = github("v0.2.0", digest(NEW));
        let u = updater("up-swap", &base);
        let dir = temp("up-swap-exe");
        let exe = dir.join("deckd.exe");
        std::fs::write(&exe, b"MZ old").unwrap();
        std::fs::write(dir.join("deckd.prev.exe"), b"MZ older").unwrap();
        u.install(&u.check().unwrap().unwrap(), &exe, &|_| {}).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), NEW);
        assert_eq!(std::fs::read(dir.join("deckd.prev.exe")).unwrap(), b"MZ old");
        assert!(!dir.join("deckd.new.exe").exists());
    }

    fn wait(u: &Updater) -> Value {
        for _ in 0..500 {
            let p = u.progress();
            if p["running"] == false {
                return p;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("download did not end");
    }

    #[test]
    fn background_install_tells_its_progress() {
        let (base, _) = github("v0.2.0", digest(NEW));
        let u = updater("up-job", &base);
        let exe = temp("up-job-exe").join("deckd.exe");
        std::fs::write(&exe, b"MZ old").unwrap();
        assert_eq!(u.progress()["installed"], Value::Null);
        u.start(&exe).unwrap();
        let p = wait(&u);
        let n = NEW.len() as u64;
        assert_eq!((&p["installed"], p["done"].as_u64(), p["total"].as_u64(), &p["error"]), (&Value::from("0.2.0"), Some(n), Some(n), &Value::Null), "{p}");
        assert!(p["speed"].as_u64().is_some());
        assert!(u.start(&exe).is_err(), "installed already: nothing to swap again");
    }

    #[test]
    fn wrong_digest_changes_nothing() {
        let (base, _) = github("v0.2.0", digest(b"something else"));
        let u = updater("up-bad", &base);
        let dir = temp("up-bad-exe");
        let exe = dir.join("deckd.exe");
        std::fs::write(&exe, b"MZ old").unwrap();
        let e = u.install(&u.check().unwrap().unwrap(), &exe, &|_| {}).unwrap_err();
        assert!(e.to_string().contains("checksum"), "{e}");
        assert_eq!(std::fs::read(&exe).unwrap(), b"MZ old");
        assert!(!dir.join("deckd.new.exe").exists() && !dir.join("deckd.prev.exe").exists());
    }
}
