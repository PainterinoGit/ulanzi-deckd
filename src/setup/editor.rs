//! The editor's view of `profile.json`: the window gets the document and its revision and writes the whole
//! document back. The service is the only writer, and never over a change it has not seen.

use anyhow::Context;
use crate::profile::own;
use super::icons;
use super::library::Library;
use serde_json::{Value, json};
use std::path::PathBuf;

/// Copy of the file as it was before this editor session first changed it.
const BEFORE: &str = "profile.before-edit.json";

/// One editor session of the setup server.
pub struct Editor {
    /// The own profile folder.
    dir: PathBuf,
    backed_up: bool,
    pub library: Library,
    /// The running repository download.
    pub job: super::import::Job,
    /// Unused icons are removed once, before this session changes anything.
    cleaned: bool,
}

fn rev(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn reply(code: u16, v: Value) -> (u16, String) {
    (code, v.to_string())
}

impl Editor {
    pub fn new(profile_dir: PathBuf, packs: PathBuf) -> Self {
        // The library's own files sit beside the profile folder.
        let library = Library::new(packs, profile_dir.parent().unwrap_or(&profile_dir));
        Editor { dir: profile_dir, backed_up: false, library, job: super::import::Job::new(), cleaned: false }
    }

    pub fn packs(&self) -> (u16, String) {
        reply(200, self.library.list())
    }

    pub fn has_profile(&self) -> bool {
        self.dir.join(own::FILE).is_file()
    }

    /// Takes a coloured online icon into the profile.
    pub fn add_picture(&self, svg: &[u8]) -> (u16, String) {
        match icons::add_bytes(&self.dir, svg, "svg") {
            Ok(icon) => reply(200, json!({"icon": icon})),
            Err(e) => reply(400, json!({"error": format!("{e:#}")})),
        }
    }

    /// `{"kind": "standby"|"background", "data"}`: a picture the window has already brought to the deck's size.
    pub fn add_screen_picture(&self, body: &[u8]) -> (u16, String) {
        use base64::Engine;
        let v: Value = serde_json::from_slice(body).unwrap_or_default();
        if !self.has_profile() {
            return reply(409, json!({"error": "take the profile over first"}));
        }
        // The background may also be an animation, kept as it came.
        let kinds: &[(&str, &str)] = match v["kind"].as_str() {
            Some("standby") => &[("data:image/jpeg;base64,", "jpg")],
            Some("background") => &[("data:image/png;base64,", "png"), ("data:image/gif;base64,", "gif"), ("data:image/webp;base64,", "webp")],
            _ => return reply(400, json!({"error": "unknown kind of picture"})),
        };
        let data = v["data"].as_str().unwrap_or_default();
        let added = kinds.iter().find_map(|(prefix, ext)| data.strip_prefix(prefix).map(|d| (d, *ext))).context("expected a picture")
            .and_then(|(d, ext)| Ok((base64::engine::general_purpose::STANDARD.decode(d)?, ext)))
            .and_then(|(bytes, ext)| icons::add_bytes(&self.dir, &bytes, ext));
        match added {
            Ok(icon) => reply(200, json!({"icon": icon})),
            Err(e) => reply(400, json!({"error": format!("{e:#}")})),
        }
    }

    /// `{"file": path}` or `{"pack", "id"}`: takes the picture into the profile.
    pub fn add_icon(&self, body: &[u8]) -> (u16, String) {
        let v: Value = serde_json::from_slice(body).unwrap_or_default();
        if !self.dir.join(own::FILE).is_file() {
            return reply(409, json!({"error": "take the profile over first"}));
        }
        let added = match (v["file"].as_str(), v["pack"].as_str(), v["id"].as_str()) {
            (Some(file), ..) => icons::add_file(&self.dir, std::path::Path::new(file)),
            (None, Some(pack), Some(id)) => self.library.file(pack, id).and_then(|f| icons::add_file(&self.dir, &f)),
            _ => Err(anyhow::anyhow!("expected a file or a pack icon")),
        };
        match added {
            Ok(icon) => reply(200, json!({"icon": icon})),
            Err(e) => reply(400, json!({"error": format!("{e:#}")})),
        }
    }

    /// `{"icons": [...]}` (profile) or `{"pack", "ids": [...]}`: pictures as data addresses.
    pub fn icon_data(&self, body: &[u8]) -> (u16, String) {
        let v: Value = serde_json::from_slice(body).unwrap_or_default();
        let strings = |k: &str| v[k].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_string)).collect::<Vec<_>>();
        reply(200, match v["pack"].as_str() {
            Some(pack) => json!(self.library.data(pack, &strings("ids"))),
            None => json!(icons::data(&self.dir, &strings("icons"))),
        })
    }

    /// `ulanzi`: deckd runs on the Ulanzi profile (there is nothing to edit yet).
    pub fn get(&mut self, ulanzi: bool) -> (u16, String) {
        if !std::mem::replace(&mut self.cleaned, true) {
            icons::remove_unused(&self.dir);
        }
        let Ok(bytes) = std::fs::read(self.dir.join(own::FILE)) else {
            return reply(200, json!({"source": ulanzi.then_some("ulanzi")}));
        };
        match serde_json::from_slice::<Value>(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)) {
            Ok(doc) => reply(200, json!({"source": "own", "rev": rev(&bytes), "doc": doc})),
            Err(e) => reply(200, json!({"source": "own", "rev": rev(&bytes), "error": e.to_string()})),
        }
    }

    /// The action of the key at `page`/`slot` in the saved profile.
    pub fn action_at(&self, page: &str, slot: &str) -> Option<String> {
        let bytes = std::fs::read(self.dir.join(own::FILE)).ok()?;
        let doc: Value = serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).ok()?;
        doc["pages"][page]["keys"][slot]["action"].as_str().map(str::to_string)
    }

    pub fn put(&mut self, body: &[u8]) -> (u16, String) {
        let Ok(v) = serde_json::from_slice::<Value>(body) else {
            return reply(400, json!({"error": "expected a JSON object"}));
        };
        let file = self.dir.join(own::FILE);
        let _writing = own::writing();
        let current = std::fs::read(&file).ok();
        let current_rev = current.as_deref().map(rev);
        let Some(current) = current.filter(|_| current_rev.as_deref() == v["rev"].as_str()) else {
            return reply(409, json!({"rev": current_rev}));
        };
        match self.write(&v["doc"], &current) {
            Ok(new) => reply(200, json!({"rev": new})),
            Err((code, e)) => {
                if code == 500 {
                    tracing::warn!("profile not saved: {e:#}");
                }
                reply(code, json!({"error": format!("{e:#}")}))
            }
        }
    }

    fn write(&mut self, doc: &Value, current: &[u8]) -> Result<String, (u16, anyhow::Error)> {
        let text = serde_json::to_string_pretty(doc).map_err(|e| (400, e.into()))?;
        own::check(&text).map_err(|e| (400, e))?;
        let io = |e: std::io::Error| (500, e.into());
        if !self.backed_up {
            std::fs::write(self.dir.join(BEFORE), current).map_err(io)?;
            self.backed_up = true;
        }
        // Aside and renamed: the deck never reads half a file.
        let tmp = self.dir.join(format!("{}.tmp", own::FILE));
        std::fs::write(&tmp, &text).map_err(io)?;
        own::rename_patiently(&tmp, &self.dir.join(own::FILE)).map_err(io)?;
        tracing::debug!("profile saved by the editor");
        Ok(rev(text.as_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testutil::{temp, ulanzi_copy};

    struct Env {
        dir: PathBuf,
        ulanzi: PathBuf,
        editor: Editor,
    }
    impl Env {
        fn new(tag: &str) -> Self {
            let (ulanzi, base) = (ulanzi_copy(&format!("ed-{tag}-u")), temp(&format!("ed-{tag}-d")));
            crate::profile::own::import(&ulanzi, &base).unwrap();
            let dir = base.join(crate::profile::own::DIR);
            Env { editor: Editor::new(dir.clone(), PathBuf::new()), dir, ulanzi }
        }
        fn get(&mut self) -> (u16, Value) {
            let r = self.editor.get(false);
            (r.0, serde_json::from_str(&r.1).unwrap())
        }
        fn put(&mut self, rev: &Value, doc: &Value) -> (u16, Value) {
            let r = self.editor.put(json!({"rev": rev, "doc": doc}).to_string().as_bytes());
            (r.0, serde_json::from_str(&r.1).unwrap())
        }
        fn file(&self) -> String {
            std::fs::read_to_string(self.dir.join("profile.json")).unwrap()
        }
    }
    impl Drop for Env {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.dir.parent().unwrap());
            let _ = std::fs::remove_dir_all(&self.ulanzi);
        }
    }

    fn start_key(doc: &mut Value) -> &mut Value {
        let start = doc["start_page"].as_str().unwrap().to_string();
        &mut doc["pages"][start.as_str()]["keys"]["0_0"]
    }

    #[test]
    fn get_returns_doc_and_rev() {
        let mut e = Env::new("get");
        let (code, v) = e.get();
        assert_eq!((code, &v["source"]), (200, &json!("own")));
        assert_eq!(v["doc"]["version"], 1);
        assert_eq!(v["rev"].as_str().unwrap().len(), 64);
    }

    #[test]
    fn without_own_profile_there_is_no_document() {
        let mut ed = Editor::new(temp("ed-none").join("profile"), PathBuf::new());
        let v: Value = serde_json::from_str(&ed.get(true).1).unwrap();
        assert_eq!((&v["source"], v.get("doc")), (&json!("ulanzi"), None));
        let v: Value = serde_json::from_str(&ed.get(false).1).unwrap();
        assert!(v["source"].is_null());
    }

    #[test]
    fn put_writes_and_returns_new_rev() {
        let mut e = Env::new("put");
        let (_, v) = e.get();
        let mut doc = v["doc"].clone();
        start_key(&mut doc)["title"] = json!("Neu");
        let (code, r) = e.put(&v["rev"], &doc);
        assert_eq!(code, 200, "{r}");
        assert_ne!(r["rev"], v["rev"]);
        assert_eq!(e.get().1["rev"], r["rev"]);
        assert!(e.file().contains("Neu"));
        assert!(crate::profile::own::load(&e.dir).is_ok());
        assert!(!e.dir.join("profile.json.tmp").exists());
    }

    #[test]
    fn put_with_old_rev_is_409_and_writes_nothing() {
        let mut e = Env::new("conflict");
        let (_, v) = e.get();
        let hand = e.file().replace("My Deck", "Hand edit");
        std::fs::write(e.dir.join("profile.json"), &hand).unwrap();
        let (code, r) = e.put(&v["rev"], &v["doc"]);
        assert_eq!(code, 409);
        assert_ne!(r["rev"], v["rev"]);
        assert_eq!(e.file(), hand);
        assert!(!e.dir.join(BEFORE).exists(), "nothing was changed");
    }

    #[test]
    fn unknown_fields_survive() {
        let mut e = Env::new("unknown");
        let (_, v) = e.get();
        let mut doc = v["doc"].clone();
        start_key(&mut doc)["colour"] = json!(1);
        doc["later"] = json!({"x": [1, 2]});
        assert_eq!(e.put(&v["rev"], &doc).0, 200);
        let mut back = e.get().1["doc"].clone();
        assert_eq!(back["later"]["x"], json!([1, 2]));
        assert_eq!(start_key(&mut back)["colour"], 1);
    }

    #[test]
    fn saving_keeps_the_order_of_the_file() {
        let mut e = Env::new("order");
        std::fs::write(e.dir.join("profile.json"), r#"{"version":1,"name":"n","start_page":"a","zeta":1,"font":{},"alpha":2,"pages":{"a":{}}}"#).unwrap();
        let (_, v) = e.get();
        assert_eq!(e.put(&v["rev"], &v["doc"]).0, 200);
        let text = e.file();
        let at = |k: &str| text.find(&format!("\"{k}\"")).unwrap();
        assert!(at("version") < at("name") && at("zeta") < at("font") && at("font") < at("alpha"), "{text}");
    }

    #[test]
    fn invalid_document_is_400() {
        let mut e = Env::new("invalid");
        let (_, v) = e.get();
        let before = e.file();
        let mut gone = v["doc"].clone();
        gone["start_page"] = json!("nowhere");
        let mut slot = v["doc"].clone();
        let start = slot["start_page"].as_str().unwrap().to_string();
        slot["pages"][start.as_str()]["keys"]["9_9"] = json!({"action": "x"});
        for (doc, word) in [(gone, "start_page"), (slot, "9_9"), (json!(5), "version")] {
            let (code, r) = e.put(&v["rev"], &doc);
            assert_eq!(code, 400, "{r}");
            assert!(r["error"].as_str().unwrap().contains(word), "{r}");
        }
        assert_eq!(e.editor.put(b"not json").0, 400);
        assert_eq!(e.file(), before);
    }

    #[test]
    fn first_read_removes_unused_icons() {
        let mut e = Env::new("gc");
        let stray = e.dir.join("icons").join("0123456789abcdef.png");
        std::fs::write(&stray, "x").unwrap();
        e.get();
        assert!(!stray.exists());
        std::fs::write(&stray, "x").unwrap();
        e.get();
        assert!(stray.exists(), "never during a session: undo may still need it");
    }

    #[test]
    fn first_put_keeps_before_edit_copy() {
        let mut e = Env::new("backup");
        let original = e.file();
        let (_, v) = e.get();
        let mut doc = v["doc"].clone();
        start_key(&mut doc)["title"] = json!("one");
        let (_, r) = e.put(&v["rev"], &doc);
        start_key(&mut doc)["title"] = json!("two");
        e.put(&r["rev"], &doc);
        assert_eq!(std::fs::read_to_string(e.dir.join(BEFORE)).unwrap(), original);
    }
}
