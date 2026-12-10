//! The Plugins view: what is installed, the catalogue, and the wishes for the deck loop.
use crate::plugins::{self, Plugin, install, market, process, store};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// One started plugin: ID, state, memory in bytes, why it failed.
pub type Running = (String, &'static str, u64, Option<String>);
/// Asks the deck loop for the running plugins; true: look at the plugin folder again first.
/// None: nobody answered.
pub type AskFn = Arc<dyn Fn(bool) -> Option<Vec<Running>> + Send + Sync>;

#[derive(Default)]
struct List {
    loading: bool,
    loaded: bool,
    entries: Vec<market::Entry>,
    failed: Vec<&'static str>,
}

#[derive(Default)]
struct Job {
    source: String,
    id: String,
    running: bool,
    error: Option<String>,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Store pictures by their address: None while one is loading, "" when it cannot be had.
type Pictures = std::collections::HashMap<String, Option<String>>;
/// shortcut: memory only, emptied when full; a disk cache if opening the store ever feels slow.
const PICTURES_MAX: usize = 32 << 20;
const PICTURES_AT_ONCE: usize = 24;

pub struct PluginPanel {
    pictures: Arc<Mutex<Pictures>>,
    root: PathBuf,
    /// Ulanzi Studio's plugin folder: only read.
    ulanzi: PathBuf,
    deckd_dir: PathBuf,
    ask: AskFn,
    market: market::Market,
    list: Arc<Mutex<List>>,
    job: Arc<Mutex<Job>>,
    /// The deck loop's last answer, and whether the next one is on its way.
    running: Arc<Mutex<(Vec<Running>, bool)>>,
}

fn found(root: &Path) -> Vec<Plugin> {
    store::scan(root, &mut Default::default())
}

fn folder(p: &Plugin) -> String {
    p.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

impl PluginPanel {
    pub fn new(deckd_dir: PathBuf, ulanzi: PathBuf, ask: AskFn, market: market::Market) -> PluginPanel {
        PluginPanel { root: deckd_dir.join("plugins"), ulanzi, deckd_dir, ask, market, list: Default::default(), job: Default::default(), running: Default::default(), pictures: Default::default() }
    }

    fn node(&self) -> bool {
        let configured = crate::config::load(&self.deckd_dir.join("deckd.toml")).plugins.node;
        process::find_node(&configured, &std::env::var("PATH").unwrap_or_default(), &process::ulanzi_nodes()).is_some()
    }

    /// What runs, as last heard: the view is asked every two seconds and must never wait for the deck loop.
    fn running(&self) -> Vec<Running> {
        let mut last = locked(&self.running);
        if !last.1 {
            last.1 = true;
            let (ask, into) = (self.ask.clone(), self.running.clone());
            std::thread::spawn(move || {
                let heard = ask(false).unwrap_or_default();
                *locked(&into) = (heard, false);
            });
        }
        last.0.clone()
    }

    pub fn view(&self) -> Value {
        let installed = found(&self.root);
        let on = store::enabled(&self.root, &mut Default::default());
        let running = self.running();
        let installed: Vec<Value> = installed.iter().map(|p| {
            let now = running.iter().find(|r| r.0 == p.id);
            json!({
                "id": p.id, "folder": folder(p), "name": p.name, "version": p.version, "enabled": on.contains(&p.id),
                "state": now.map(|r| r.1), "memory": now.map(|r| r.2), "reason": now.and_then(|r| r.3.as_deref()), "problem": p.problem, "html": p.html, "exe": p.exe(),
                "actions": p.actions.iter().filter(|a| !plugins::native(&a.uuid)).count(),
            })
        }).collect();
        let theirs: Vec<Value> = found(&self.ulanzi).iter().map(|p| json!({"id": p.id, "name": p.name, "version": p.version})).collect();
        let job = locked(&self.job);
        json!({
            "installed": installed, "ulanzi": theirs, "node": self.node(),
            // The entry without an ID is the browser the HTML plugins share.
            "browser": running.iter().find(|r| r.0.is_empty()).map(|r| r.2), "webview": wry::webview_version().is_ok(),
            "job": {"source": job.source, "id": job.id, "running": job.running, "error": job.error},
        })
    }

    /// What switched-on plugins add to the action list, shaped like deckd's own actions.
    pub fn actions(&self) -> Vec<Value> {
        let on = store::enabled(&self.root, &mut Default::default());
        found(&self.root).iter().filter(|p| p.problem.is_none() && on.contains(&p.id)).flat_map(|p| {
            let group = format!("plugin:{}", if p.name.is_empty() { &p.id } else { &p.name });
            p.actions.iter().filter(|a| !plugins::native(&a.uuid)).map(move |a| json!({
                "id": a.uuid, "group": group, "name": if a.name.is_empty() { &a.uuid } else { &a.name },
                "states": a.states.len().max(1), "fields": [], "defaults": {}, "example": {}, "display": false,
            }))
        }).collect()
    }

    fn known(&self, id: &str) -> bool {
        found(&self.root).iter().any(|p| p.id == id)
    }

    /// Err holds the reason for a 400.
    pub fn enable(&self, id: &str, on: bool) -> anyhow::Result<Result<(), &'static str>> {
        if !self.known(id) {
            return Ok(Err(crate::config::tr("Dieses Plugin ist nicht installiert.", "This plugin is not installed.")));
        }
        store::set_enabled(&self.root, id, on)?;
        (self.ask)(true);
        Ok(Ok(()))
    }

    pub fn remove(&self, id: &str) -> anyhow::Result<Result<(), &'static str>> {
        if !self.known(id) {
            return Ok(Err(crate::config::tr("Dieses Plugin ist nicht installiert.", "This plugin is not installed.")));
        }
        // Off and ended first: a running plugin holds its folder.
        store::set_enabled(&self.root, id, false)?;
        (self.ask)(true);
        install::remove(&self.root, id)?;
        Ok(Ok(()))
    }

    fn ending(ask: &AskFn) -> impl Fn() + '_ {
        move || {
            ask(true);
        }
    }

    /// A `.zip` the user chose.
    pub fn add_file(&self, path: &Path) -> anyhow::Result<String> {
        let file = std::fs::File::open(path)?;
        let id = install::from_zip(&self.root, std::io::BufReader::new(file), &Self::ending(&self.ask))?;
        (self.ask)(true);
        Ok(id)
    }

    /// Copies one plugin of Ulanzi Studio.
    pub fn copy(&self, id: &str) -> anyhow::Result<Result<(), &'static str>> {
        let Some(theirs) = found(&self.ulanzi).into_iter().find(|p| p.id == id) else {
            return Ok(Err(crate::config::tr("Dieses Plugin gibt es in Ulanzi Studio nicht.", "Ulanzi Studio does not have this plugin.")));
        };
        install::from_folder(&self.root, &theirs.dir, &Self::ending(&self.ask))?;
        (self.ask)(true);
        Ok(Ok(()))
    }

    /// The catalogue as far as it is; the first look (or `again`) fetches it in the background.
    pub fn catalogue(&self, again: bool) -> Value {
        let mut list = locked(&self.list);
        if !list.loading && (again || !list.loaded) {
            list.loading = true;
            let (market, into) = (self.market.clone(), self.list.clone());
            std::thread::spawn(move || {
                let (entries, failed) = market.list();
                *locked(&into) = List { loading: false, loaded: true, entries, failed };
            });
        }
        json!({"loading": list.loading, "entries": list.entries, "failed": list.failed})
    }

    /// The pictures asked for as far as they are here, keyed "source id which"; missing ones are fetched in the
    /// background and left out until then.
    pub fn pictures(&self, want: &[(String, String, String)]) -> Value {
        let mut found = serde_json::Map::new();
        let mut missing = Vec::new();
        {
            let list = locked(&self.list);
            let mut have = locked(&self.pictures);
            if have.values().flatten().map(String::len).sum::<usize>() > PICTURES_MAX {
                have.retain(|_, data| data.is_none());
            }
            for (source, id, which) in want.iter().take(200) {
                let key = format!("{source} {id} {which}");
                let url = list.entries.iter().find(|e| e.source == source && &e.id == id).and_then(|e| e.picture_url(which));
                match url.map(|url| (url, have.get(url))) {
                    None => { found.insert(key, "".into()); }
                    Some((_, Some(Some(data)))) => { found.insert(key, data.as_str().into()); }
                    Some((_, Some(None))) => {}
                    Some((url, None)) if missing.len() < PICTURES_AT_ONCE => {
                        have.insert(url.to_string(), None);
                        missing.push(url.to_string());
                    }
                    Some(_) => {}
                }
            }
        }
        if !missing.is_empty() {
            let (market, into) = (self.market.clone(), self.pictures.clone());
            std::thread::spawn(move || {
                std::thread::scope(|s| {
                    for url in &missing {
                        let (market, into) = (&market, &into);
                        s.spawn(move || {
                            let data = market.picture(url).unwrap_or_default();
                            locked(into).insert(url.clone(), Some(data));
                        });
                    }
                });
            });
        }
        Value::Object(found)
    }

    /// Downloads Node.js in the background, shown like an installation.
    pub fn node_download(&self) -> Result<(), &'static str> {
        {
            let mut job = locked(&self.job);
            if job.running {
                return Err(crate::config::tr("Es wird schon etwas heruntergeladen.", "A download is already running."));
            }
            *job = Job { source: "node".into(), id: "node".into(), running: true, error: None };
        }
        let (ask, job) = (self.ask.clone(), self.job.clone());
        std::thread::spawn(move || {
            let done = plugins::node::fetch();
            if done.is_ok() {
                ask(true);
            }
            let mut job = locked(&job);
            job.running = false;
            job.error = done.err().map(|e| format!("{e:#}"));
        });
        Ok(())
    }

    /// Installs an entry of the list just shown; nothing else can be asked for.
    pub fn install(&self, source: &str, id: &str) -> Result<(), &'static str> {
        let entry = locked(&self.list).entries.iter().find(|e| e.source == source && e.id == id).cloned()
            .ok_or(crate::config::tr("Das steht nicht im Katalog.", "That is not in the catalog."))?;
        {
            let mut job = locked(&self.job);
            if job.running {
                return Err(crate::config::tr("Es wird schon etwas heruntergeladen.", "A download is already running."));
            }
            *job = Job { source: source.to_string(), id: id.to_string(), running: true, error: None };
        }
        let (market, root, ask, job) = (self.market.clone(), self.root.clone(), self.ask.clone(), self.job.clone());
        std::thread::spawn(move || {
            let done = market.download(&entry)
                .and_then(|bytes| install::from_zip(&root, std::io::Cursor::new(bytes), &Self::ending(&ask)))
                .inspect(|_| { ask(true); })
                // The Stream Deck lists do not tell what runs here: say so at once.
                .and_then(|id| match found(&root).into_iter().find(|p| p.id == id).and_then(|p| p.problem) {
                    Some(problem) => Err(anyhow::anyhow!("installed, but it cannot run: {problem}")),
                    None => Ok(()),
                });
            let mut job = locked(&job);
            job.running = false;
            job.error = done.err().map(|e| format!("{e:#}"));
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testutil::temp;
    use std::io::{Read, Write};

    const ID: &str = "dev.test.p";

    fn plugin_at(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("manifest.json"), format!(r#"{{"UUID":"{ID}","Name":"P","Version":"1","Type":"JavaScript","CodePath":"app.js","Actions":[{{"UUID":"{ID}.a"}}]}}"#)).unwrap();
        std::fs::write(dir.join("app.js"), "").unwrap();
    }

    type Asked = Arc<Mutex<Vec<(bool, bool)>>>;

    /// A panel whose deck loop notes (rescan, switched on at that moment).
    fn panel(tag: &str, market: market::Market) -> (PluginPanel, Asked) {
        let dir = temp(tag);
        let asked: Asked = Default::default();
        let (log, root) = (asked.clone(), dir.join("plugins"));
        let ask: AskFn = Arc::new(move |rescan| {
            log.lock().unwrap().push((rescan, store::enabled(&root, &mut Default::default()).contains(ID)));
            Some(vec![(ID.to_string(), "running", 7, None)])
        });
        (PluginPanel::new(dir.clone(), dir.join("ulanzi"), ask, market), asked)
    }

    fn offline() -> market::Market {
        market::Market::with("http://127.0.0.1:9/u".into(), "http://127.0.0.1:9/c".into(), |_| false)
    }

    #[test]
    fn the_view_does_not_wait_for_a_silent_deck_loop() {
        let dir = temp("panel-slow");
        let ask: AskFn = Arc::new(|_| {
            std::thread::sleep(std::time::Duration::from_secs(2));
            None
        });
        let p = PluginPanel::new(dir.clone(), dir.join("ulanzi"), ask, offline());
        let began = std::time::Instant::now();
        p.view();
        p.view();
        assert!(began.elapsed() < std::time::Duration::from_secs(1), "{:?}", began.elapsed());
    }

    /// The view once the deck loop's answer has arrived.
    fn answered(p: &PluginPanel) -> Value {
        for _ in 0..500 {
            let v = p.view();
            if !v["installed"][0]["memory"].is_null() {
                return v;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("no answer");
    }

    #[test]
    fn html_plugins_and_their_browser_are_shown() {
        let dir = temp("panel-html");
        let ask: AskFn = Arc::new(|_| Some(vec![(ID.to_string(), "failed", 0, Some("kaputt".to_string())), (String::new(), "browser", 99, None)]));
        let p = PluginPanel::new(dir.clone(), dir.join("ulanzi"), ask, offline());
        assert_eq!(p.view()["installed"], json!([]));
        let folder = dir.join("plugins").join("h.ulanziPlugin");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("app.html"), "").unwrap();
        std::fs::write(folder.join("manifest.json"), json!({"UUID": ID, "Name": "H", "Type": "JavaScript", "CodePath": "app.html", "Actions": []}).to_string()).unwrap();
        let v = answered(&p);
        assert_eq!((&v["installed"][0]["html"], &v["installed"][0]["problem"], &v["browser"]), (&json!(true), &Value::Null, &json!(99)));
        assert!(v["webview"].is_boolean());
        assert_eq!(v["installed"][0]["reason"], json!("kaputt"));
    }

    #[test]
    fn view_copy_switch_and_remove() {
        let (p, asked) = panel("panel", offline());
        plugin_at(&p.ulanzi.join("p.ulanziPlugin"));
        assert_eq!(p.view()["ulanzi"][0]["id"], ID);
        assert_eq!(p.copy("other").unwrap(), Err("Ulanzi Studio does not have this plugin."));
        p.copy(ID).unwrap().unwrap();
        let v = answered(&p);
        assert_eq!((&v["installed"][0]["enabled"], &v["installed"][0]["memory"], &v["installed"][0]["actions"]), (&json!(false), &json!(7), &json!(1)));
        assert!(p.actions().is_empty(), "off: nothing to put on a key");
        assert!(p.enable("other", true).unwrap().is_err());
        asked.lock().unwrap().clear();
        p.enable(ID, true).unwrap().unwrap();
        // The view's own questions arrive when they like: only the rescans count.
        let rescans = || asked.lock().unwrap().iter().copied().filter(|a| a.0).collect::<Vec<_>>();
        assert_eq!(rescans(), [(true, true)], "the deck loop looks again after the switch");
        let added = p.actions();
        assert_eq!((added.len(), &added[0]["id"], &added[0]["group"]), (1, &json!(format!("{ID}.a")), &json!("plugin:P")));
        asked.lock().unwrap().clear();
        p.remove(ID).unwrap().unwrap();
        assert_eq!(rescans(), [(true, false)], "off and ended before the folder goes");
        assert_eq!(p.view()["installed"], json!([]));
    }

    fn finished(p: &PluginPanel) -> Value {
        for _ in 0..500 {
            let v = p.view()["job"].clone();
            if v["running"] == false {
                return v;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("job does not end");
    }

    #[test]
    fn only_listed_entries_are_installed() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let mut buf = [0; 2048];
                let _ = s.read(&mut buf);
                let body = "<html>not a zip</html>";
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        let (p, _) = panel("panel-install", market::Market::with(format!("{base}/u"), format!("{base}/c"), |u| u.starts_with("http://127.0.0.1:")));
        assert_eq!(p.install("ulanzi", "x"), Err("That is not in the catalog."));
        locked(&p.list).entries = vec![market::Entry { source: "ulanzi", id: "x".into(), folder: None, name: "X".into(), author: String::new(),
            category: String::new(), downloads: 0, updated: String::new(), long: String::new(), changes: String::new(), link: String::new(), security: String::new(), icon: false, cover: false, shots: 0, pictures: Default::default(),
            description: String::new(), version: String::new(), size: String::new(), url: format!("{base}/x.zip") }];
        p.install("ulanzi", "x").unwrap();
        let job = finished(&p);
        assert!(job["error"].as_str().unwrap().contains("zip"), "{job}");
        assert_eq!(p.view()["installed"], json!([]));
    }

    #[test]
    fn an_install_that_cannot_run_says_so_and_stays() {
        for (program, runs) in [("app.js", true), ("app.html", false)] {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            for (name, text) in [("manifest.json", format!(r#"{{"CodePath":"{program}"}}"#)), (program, String::new())] {
                zip.start_file(format!("{ID}.sdPlugin/{name}"), zip::write::SimpleFileOptions::default()).unwrap();
                zip.write_all(text.as_bytes()).unwrap();
            }
            let body = zip.finish().unwrap().into_inner();
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            std::thread::spawn(move || {
                for mut s in listener.incoming().flatten() {
                    let mut buf = [0; 2048];
                    let _ = s.read(&mut buf);
                    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = s.write_all(&body);
                }
            });
            let (p, asked) = panel(&format!("panel-sd-{runs}"), market::Market::with(String::new(), String::new(), |u| u.starts_with("http://127.0.0.1:")));
            locked(&p.list).entries = vec![market::Entry { source: "elgato", id: ID.into(), url: format!("{base}/x.zip"), ..Default::default() }];
            p.install("elgato", ID).unwrap();
            let job = finished(&p);
            match runs {
                true => assert!(job["error"].is_null(), "{job}"),
                false => assert!(job["error"].as_str().unwrap().contains("cannot run"), "{job}"),
            }
            assert_eq!(p.view()["installed"][0]["id"], ID, "it stays: an update must not destroy what was there");
            assert!(asked.lock().unwrap().iter().any(|a| a.0), "the deck loop looks again");
        }
    }

    #[test]
    fn pictures_come_in_the_background_by_entry() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let mut buf = [0; 2048];
                let _ = s.read(&mut buf);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\n\x89PNG\r\n\x1a\n");
            }
        });
        let (p, _) = panel("panel-pictures", market::Market::with(format!("{base}/u"), format!("{base}/c"), |u| u.starts_with("http://127.0.0.1:")));
        let mut entries = market::parse_community(br#"{"plugins":[{"id":"a","name":"a","downloadUrl":"https://github.com/a.zip","icon":"https://github.com/i.png"}]}"#).unwrap();
        entries[0].set_icon(&format!("{base}/i.png"));
        locked(&p.list).entries = entries;
        let want = [("community".to_string(), "a".to_string(), "icon".to_string()), ("community".into(), "a".into(), "cover".into()), ("ulanzi".into(), "nope".into(), "icon".into())];
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let v = p.pictures(&want);
            // What is not there is answered at once, so the page stops asking.
            assert_eq!((v["community a cover"].as_str(), v["ulanzi nope icon"].as_str()), (Some(""), Some("")));
            if let Some(data) = v["community a icon"].as_str() {
                assert!(data.starts_with("data:image/png;base64,"), "{data}");
                return;
            }
            assert!(std::time::Instant::now() < end, "never came");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn catalogue_loads_in_the_background() {
        let (p, _) = panel("panel-list", offline());
        assert_eq!(p.catalogue(false)["loading"], true);
        for _ in 0..500 {
            let v = p.catalogue(false);
            if v["loading"] == false {
                assert_eq!(v["failed"], json!(["ulanzi", "community"]));
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("never loaded");
    }
}
