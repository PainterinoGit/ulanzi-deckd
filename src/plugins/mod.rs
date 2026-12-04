//! Host for Ulanzi plugins. Nothing of it runs unless a switched-on plugin has a key.
pub mod host;
pub mod icon;
pub mod process;
pub mod proto;
pub mod server;
pub mod store;

use std::path::{Path, PathBuf};

/// Name, version and `private_api` are for the Plugins view (slice 3).
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct Plugin {
    pub id: String,
    pub name: String,
    pub version: String,
    pub dir: PathBuf,
    /// Program file; inside `dir` unless `problem` says otherwise.
    pub code: PathBuf,
    pub actions: Vec<Action>,
    /// Uses Ulanzi's private interface: may not work here.
    pub private_api: bool,
    /// Why deckd cannot run it.
    pub problem: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct Action {
    pub uuid: String,
    pub name: String,
    /// One picture per state; an empty path where there is none.
    pub states: Vec<PathBuf>,
}

/// A relative path that stays below `dir`; None for anything else.
pub fn inside(dir: &Path, relative: &str) -> Option<PathBuf> {
    use std::path::Component;
    // Separators first: a leading "/" or "\" is a root, not an empty part.
    let mut out = dir.to_path_buf();
    let mut any = false;
    for part in Path::new(relative).components() {
        match part {
            // A ":" would name a drive or a file stream.
            Component::Normal(n) if !n.to_string_lossy().contains(':') => (out.push(n), any = true).1,
            Component::CurDir => {}
            _ => return None,
        }
    }
    any.then_some(out)
}

/// Actions deckd does itself stay with deckd.
fn native(action: &str) -> bool {
    crate::catalog::catalog().iter().any(|a| a.id == action)
}
