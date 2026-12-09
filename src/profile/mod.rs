//! The deck profile in memory, and where it comes from.
pub mod library;
pub mod own;
pub mod starter;
pub mod ulanzi;

use crate::key::KeyId;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Which file the deck's keys come from.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Own,
    Ulanzi,
}

pub fn own_file(deckd_dir: &Path) -> PathBuf {
    deckd_dir.join(own::DIR).join(own::FILE)
}

/// deckd's own profile when there is one (Ulanzi's files are then not read), else the active Ulanzi profile.
/// The error says why the last good copy is returned instead of `profile.json`.
pub fn load_current(deckd_dir: &Path, ulanzi_root: &Path) -> anyhow::Result<(Profile, Source, Option<anyhow::Error>)> {
    if own_file(deckd_dir).is_file() {
        let (p, error) = own::load_with_fallback(&deckd_dir.join(own::DIR))?;
        Ok((p, Source::Own, error))
    } else {
        Ok((ulanzi::load_active(ulanzi_root)?, Source::Ulanzi, None))
    }
}

/// Why a changed profile did not load, and whether `profile.json` itself is gone.
pub fn explain(deckd_dir: &Path, error: &anyhow::Error) -> (String, bool) {
    if own_file(deckd_dir).is_file() {
        (error.root_cause().to_string(), false)
    } else {
        // The error would only name a missing Ulanzi file, which is not what the user did.
        ("profile.json is gone and there is no Ulanzi Studio profile".into(), true)
    }
}

/// Tray notice for a profile that did not load; `running`: the deck still shows an earlier one.
pub fn error_notice(error: &str, running: bool) -> String {
    if running {
        format!("Profile not loaded, deckd keeps the last good one: {error}")
    } else {
        format!("Profile not loaded, deckd waits until it is fixed: {error}")
    }
}

/// Notices changes of one file by modification time and size; asked now and then, no watcher thread.
pub struct Watch {
    file: PathBuf,
    seen: Option<(SystemTime, u64)>,
}

impl Watch {
    pub fn new(file: PathBuf) -> Self {
        let seen = Self::stat(&file);
        Watch { file, seen }
    }

    fn stat(file: &Path) -> Option<(SystemTime, u64)> {
        std::fs::metadata(file).ok().and_then(|m| Some((m.modified().ok()?, m.len())))
    }

    /// True once after the file changed, appeared or disappeared.
    pub fn changed(&mut self) -> bool {
        let now = Self::stat(&self.file);
        std::mem::replace(&mut self.seen, now) != now
    }
}

/// Decides when a broken file is worth a notice: an editor may be halfway through saving, so only
/// an error that is still there one look later.
#[derive(Default)]
pub struct Broken {
    untold: Option<String>,
}

impl Broken {
    /// One look at the file. `load`: None = unchanged, Some(None) = loaded, Some(Some(e)) = broken.
    /// Returns the error to tell the user about.
    pub fn look(&mut self, load: Option<Option<String>>) -> Option<String> {
        match load {
            Some(None) => {
                self.untold = None;
                None
            }
            // The second error in a row is told; a first one waits for the next look.
            Some(Some(e)) => match self.untold.take() {
                Some(_) => Some(e),
                None => {
                    self.untold = Some(e);
                    None
                }
            },
            None => self.untold.take(),
        }
    }
}

pub use crate::device::proto::{ClockCfg, ClockView};

/// Standby and the picture behind the wide display; empty paths = none.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Screen {
    pub standby_minutes: u16,
    pub standby_picture: PathBuf,
    pub background: PathBuf,
    /// Title of the folder key the display opens; "" = the one deckd.toml names.
    pub clock_folder: String,
    /// What the display shows in the widget view; a press goes on to the next.
    pub widgets: Vec<crate::widgets::Widget>,
    /// Widget view: a press opens the folder instead of showing the next widget.
    pub page_press: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub name: String,
    pub start_page: String,
    pub pages: HashMap<String, Page>,
    pub brightness: u8,
    pub clock: ClockCfg,
    pub screen: Screen,
    /// Global font from setting.json (label style + screen entry).
    pub font: serde_json::Value,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    /// Only for humans (and the later editor); references use the page IDs.
    pub name: String,
    pub keys: BTreeMap<KeyId, KeyDef>,
    /// Programs (exe names) in front of which the deck shows this page.
    pub apps: Vec<String>,
    /// Where the editor's page canvas shows this page; only the editor reads it.
    pub at: Option<[i32; 2]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeyDef {
    pub action: String,
    pub param: serde_json::Value,
    pub title: String,
    pub font: serde_json::Value,
    /// One entry per state (Discord mute/unmute, OBS record on/off ...); may point to missing files.
    pub icons: Vec<PathBuf>,
    /// Second action, for a double press.
    pub double: Option<Extra>,
    /// Third action, for a long press.
    pub long: Option<Extra>,
}

/// What a double or long press runs; picture and title stay the key's.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Extra {
    pub action: String,
    #[serde(default)]
    pub param: serde_json::Value,
}

impl KeyDef {
    /// Action and settings of all three presses.
    pub fn actions(&self) -> impl Iterator<Item = (&str, &serde_json::Value)> {
        let extras = [&self.double, &self.long].into_iter().flatten().map(|x| (x.action.as_str(), &x.param));
        std::iter::once((self.action.as_str(), &self.param)).chain(extras)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use testutil::{temp, ulanzi_copy};

    #[test]
    fn own_wins() {
        let (u, d) = (ulanzi_copy("src-u"), temp("src-d"));
        assert_eq!(load_current(&d, &u).unwrap().1, Source::Ulanzi);
        own::import(&u, &d).unwrap();
        let (_, source, error) = load_current(&d, &u).unwrap();
        assert_eq!((source, error.is_none()), (Source::Own, true));
        // The folder stays, the file is gone: no own profile.
        std::fs::remove_file(d.join(own::DIR).join(own::FILE)).unwrap();
        assert_eq!(load_current(&d, &u).unwrap().1, Source::Ulanzi);
        std::fs::remove_dir_all(u).unwrap();
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn watch_sees_changes() {
        let d = temp("watch");
        let f = d.join("f");
        let mut w = Watch::new(f.clone());
        assert!(!w.changed());
        std::fs::write(&f, "a").unwrap();
        assert!(w.changed());
        assert!(!w.changed());
        std::fs::write(&f, "longer").unwrap();
        assert!(w.changed());
        std::fs::remove_file(&f).unwrap();
        assert!(w.changed());
        assert!(!w.changed());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn notice_only_when_the_error_is_still_there() {
        let mut b = Broken::default();
        let bad = || Some(Some("bad".to_string()));
        assert_eq!(b.look(bad()), None, "may be half saved");
        assert_eq!(b.look(None), Some("bad".into()), "unchanged and still broken");
        assert_eq!(b.look(None), None, "told once");
        assert_eq!(b.look(Some(None)), None);
        assert_eq!(b.look(bad()), None, "a good load starts over");
        assert_eq!(b.look(Some(None)), None, "fixed before the next look: never told");
        assert_eq!(b.look(None), None);
        assert_eq!(b.look(bad()), None);
        assert_eq!(b.look(Some(Some("worse".into()))), Some("worse".into()), "second error in a row");
        assert_eq!(b.look(Some(Some("next".into()))), None, "after a notice the next save may be halfway again");
        assert_eq!(b.look(None), Some("next".into()));
    }

    #[test]
    fn deleted_own_file_without_ulanzi_is_explained() {
        let d = temp("gone");
        let err = load_current(&d, &d.join("no-ulanzi")).unwrap_err();
        let (why, gone) = explain(&d, &err);
        assert!(gone && why.contains("profile.json is gone") && !why.contains("no-ulanzi"), "{why}");
        std::fs::create_dir_all(own_file(&d).parent().unwrap()).unwrap();
        std::fs::write(own_file(&d), "{ broken").unwrap();
        let err = load_current(&d, &d.join("no-ulanzi")).unwrap_err();
        let (why, gone) = explain(&d, &err);
        assert!(!gone && why.contains("line"), "{why}");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn notice_text_says_what_the_deck_does() {
        let kept = error_notice("line 3", true);
        assert!(kept.contains("keeps") && kept.contains("line 3"), "{kept}");
        let waiting = error_notice("line 3", false);
        assert!(waiting.contains("waits") && !waiting.contains("keeps") && waiting.contains("line 3"), "{waiting}");
    }
}

#[cfg(test)]
pub mod testutil {
    use std::path::{Path, PathBuf};

    /// A fresh, empty temp folder for one test.
    pub fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("deckd-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Every file below `dir`, sorted.
    pub fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().flat_map(|e| {
            let p = e.unwrap().path();
            if p.is_dir() { walk(&p) } else { vec![p] }
        }).collect();
        out.sort();
        out
    }

    /// A writable copy of the Ulanzi fixture.
    pub fn ulanzi_copy(tag: &str) -> PathBuf {
        let root = temp(tag);
        let from = Path::new("tests/fixtures/ulanzi");
        for e in walk(from) {
            let dst = root.join(e.strip_prefix(from).unwrap());
            std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
            std::fs::copy(&e, dst).unwrap();
        }
        root
    }
}
