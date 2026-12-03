//! The deck profile in memory, and where it comes from.
pub mod own;
pub mod ulanzi;

use crate::key::KeyId;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

#[derive(Debug)]
pub struct Profile {
    pub name: String,
    pub start_page: String,
    pub pages: HashMap<String, Page>,
    pub brightness: u8,
    /// Global font from setting.json (label style + screen entry).
    pub font: serde_json::Value,
}

#[derive(Debug, Default)]
pub struct Page {
    /// Only for humans (and the later editor); references use the page IDs.
    pub name: String,
    pub keys: BTreeMap<KeyId, KeyDef>,
}

#[derive(Debug, Clone)]
pub struct KeyDef {
    pub action: String,
    pub param: serde_json::Value,
    pub title: String,
    pub font: serde_json::Value,
    /// One entry per state (Discord mute/unmute, OBS record on/off ...); may point to missing files.
    pub icons: Vec<PathBuf>,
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
