//! The editor asks for a plugin's settings page: the folder is served from here, the deck loop is told.
use crate::key::KeyId;
use crate::plugins::{pages::PageServer, proto, store};
use serde_json::json;
use std::collections::BTreeSet;
use std::path::PathBuf;

/// What the deck loop has to do; it answers with the plugin server's port, or why not.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Open { page: String, key: KeyId, action: String, origin: String },
    Close,
}

pub type Answer = Result<Vec<u16>, &'static str>;
pub type AskFn = Box<dyn FnMut(Ask) -> Answer + Send>;

/// The page being shown and the server for its files.
struct Shown {
    page: String,
    key: KeyId,
    action: String,
    file: String,
    server: PageServer,
}

pub struct PluginPages {
    root: PathBuf,
    ask: AskFn,
    shown: Option<Shown>,
    warned: BTreeSet<PathBuf>,
}

impl PluginPages {
    pub fn new(root: PathBuf, ask: AskFn) -> PluginPages {
        PluginPages { root, ask, shown: None, warned: Default::default() }
    }

    /// Opens the page of the key, or says that it is still wanted. `200 {url}` or `200 {url: null, why}`.
    pub fn open(&mut self, page: &str, slot: &str, action: &str) -> (u16, String) {
        let Ok(key) = KeyId::parse(slot) else { return (400, json!({"error": "unknown key"}).to_string()) };
        match self.try_open(page, key, action) {
            Ok(url) => (200, json!({"url": url}).to_string()),
            Err(why) => {
                self.shown = None;
                (200, json!({"url": null, "why": why}).to_string())
            }
        }
    }

    fn try_open(&mut self, page: &str, key: KeyId, action: &str) -> Result<String, &'static str> {
        let shown = match self.shown.take().filter(|s| s.page == page && s.key == key && s.action == action) {
            Some(s) => s,
            None => self.serve(page, key, action)?,
        };
        // The plugin server first, then what the plugin itself listens on.
        let ports = (self.ask)(Ask::Open { page: page.to_string(), key, action: action.to_string(), origin: shown.server.origin() })?;
        let port = *ports.first().ok_or("notrunning")?;
        shown.server.allow(&ports);
        let slot = key.to_string();
        let query = [("address", "127.0.0.1"), ("port", &port.to_string()), ("uuid", action), ("key", &slot), ("actionid", &proto::actionid(page, &slot)), ("language", crate::config::tr("de", "en"))];
        let url = shown.server.url(&shown.file, &query).ok_or("nopage")?;
        self.shown = Some(shown);
        Ok(url)
    }

    fn serve(&mut self, page: &str, key: KeyId, action: &str) -> Result<Shown, &'static str> {
        let found = store::scan(&self.root, &mut self.warned);
        // Actions deckd does itself have deckd's own settings.
        let plugin = found.iter().find(|p| p.actions.iter().any(|a| a.uuid == action) && !crate::plugins::native(action)).ok_or("missing")?;
        if !store::enabled(&self.root, &mut self.warned).contains(&plugin.id) {
            return Err("off");
        }
        if plugin.problem.is_some() {
            return Err("notrunning");
        }
        let file = plugin.actions.iter().find(|a| a.uuid == action).map(|a| a.page.clone()).filter(|p| !p.is_empty()).ok_or("nopage")?;
        let folder = plugin.dir.file_name().map(|n| n.to_string_lossy().trim_end_matches(".ulanziPlugin").to_string()).unwrap_or_default();
        let server = PageServer::start(&plugin.dir, &folder).map_err(|e| {
            tracing::warn!("plugin settings page cannot be served: {e}");
            "notrunning"
        })?;
        server.url(&file, &[]).ok_or("nopage")?;
        Ok(Shown { page: page.to_string(), key, action: action.to_string(), file, server })
    }

    pub fn close(&mut self) -> (u16, String) {
        self.shown = None;
        let _ = (self.ask)(Ask::Close);
        (200, json!({}).to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testutil::temp;
    use serde_json::Value;
    use std::sync::{Arc, Mutex};

    const ONE: &str = "dev.deckd.test.demo.one";

    fn setup(tag: &str, answer: Answer) -> (PluginPages, PathBuf, Arc<Mutex<Vec<Ask>>>) {
        let root = temp(tag);
        let dir = root.join("demo.ulanziPlugin");
        std::fs::create_dir_all(dir.join("plugin")).unwrap();
        std::fs::create_dir_all(dir.join("ui")).unwrap();
        std::fs::write(dir.join("plugin/app.js"), "").unwrap();
        std::fs::write(dir.join("ui/one.html"), "<p></p>").unwrap();
        std::fs::write(dir.join("manifest.json"), r#"{"UUID":"dev.deckd.test.demo","Type":"JavaScript","CodePath":"plugin/app.js","Actions":[
            {"UUID":"dev.deckd.test.demo.one","PropertyInspectorPath":"ui/one.html"},{"UUID":"dev.deckd.test.demo.bare"}]}"#).unwrap();
        std::fs::write(root.join("state.json"), r#"{"enabled":["dev.deckd.test.demo"]}"#).unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        let pages = PluginPages::new(root.clone(), Box::new(move |a| { log.lock().unwrap().push(a); answer.clone() }));
        (pages, root, asked)
    }
    fn body(r: (u16, String)) -> Value {
        assert_eq!(r.0, 200, "{}", r.1);
        serde_json::from_str(&r.1).unwrap()
    }

    #[test]
    fn open_returns_the_page_address_and_keeps_it() {
        let (mut p, _, asked) = setup("pp-open", Ok(vec![4711, 4712]));
        let url = body(p.open("page", "0_0", ONE))["url"].as_str().unwrap().to_string();
        let origin = match &asked.lock().unwrap()[0] {
            Ask::Open { page, key, action, origin } => {
                assert_eq!((page.as_str(), key.to_string().as_str(), action.as_str()), ("page", "0_0", ONE));
                origin.clone()
            }
            other => panic!("{other:?}"),
        };
        let id = crate::plugins::proto::actionid("page", "0_0");
        assert_eq!(url, format!("{origin}/demo.ulanziPlugin/ui/one.html?address=127.0.0.1&port=4711&uuid={ONE}&key=0_0&actionid={id}&language=en"));
        assert_eq!(body(p.open("page", "0_0", ONE))["url"], url.as_str(), "asked again: the same page");
        assert_ne!(body(p.open("page", "1_0", ONE))["url"], url.as_str(), "another key, another page");
        p.close();
        assert_eq!(asked.lock().unwrap().last(), Some(&Ask::Close));
        assert_ne!(body(p.open("page", "1_0", ONE))["url"], url.as_str());
    }

    #[test]
    fn open_says_why_not() {
        let (mut p, root, asked) = setup("pp-why", Err("nodeck"));
        let why = |r: (u16, String)| { let v = body(r); assert!(v["url"].is_null()); v["why"].as_str().unwrap().to_string() };
        assert_eq!(why(p.open("page", "0_0", "other.plugin.x")), "missing");
        assert_eq!(why(p.open("page", "0_0", "com.ulanzi.ulanzistudio.sysmon.cpu")), "missing", "deckd's own action");
        assert_eq!(why(p.open("page", "0_0", "dev.deckd.test.demo.bare")), "nopage");
        assert!(asked.lock().unwrap().is_empty());
        assert_eq!(why(p.open("page", "0_0", ONE)), "nodeck");
        std::fs::write(root.join("state.json"), "{}").unwrap();
        assert_eq!(why(p.open("page", "0_0", ONE)), "off");
        assert_eq!(p.open("page", "9_9x", ONE).0, 400);
    }
}
