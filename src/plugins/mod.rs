//! Host for Ulanzi and Elgato plugins. Nothing of it runs unless a switched-on plugin has a key.
pub mod browser;
pub mod elgato;
pub mod host;
pub mod icon;
pub mod install;
pub mod market;
pub mod node;
pub mod pages;
pub mod process;
pub mod proto;
pub mod server;
pub mod store;

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Plugin {
    pub id: String,
    pub name: String,
    pub version: String,
    pub dir: PathBuf,
    /// Program file; inside `dir` unless `problem` says otherwise.
    pub code: PathBuf,
    pub actions: Vec<Action>,
    /// A web page instead of a Node program: runs in the shared browser.
    pub html: bool,
    /// Speaks Elgato's protocol (a `.sdPlugin` folder).
    pub elgato: bool,
    /// Why deckd cannot run it.
    pub problem: Option<String>,
}

impl Plugin {
    /// A Windows program, started as it is: needs no Node.js. Only Elgato folders have these.
    pub fn exe(&self) -> bool {
        self.elgato && self.code.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    }
}

#[derive(Debug, Clone)]
pub struct Action {
    pub uuid: String,
    pub name: String,
    /// The settings page, relative to the plugin folder; "" = none.
    pub page: String,
    /// One picture per state; an empty path where there is none.
    pub states: Vec<PathBuf>,
    /// A press switches to the next state by itself.
    pub toggles: bool,
}

/// The endings of plugin folders: Ulanzi's and Elgato's.
pub const ULANZI: &str = ".ulanziPlugin";
pub const ELGATO: &str = ".sdPlugin";

pub fn plugin_folder(name: &str) -> bool {
    name.ends_with(ULANZI) || name.ends_with(ELGATO)
}

/// Elgato names pictures without their ending; the larger one fits the deck's keys better.
pub fn picture_file(dir: &Path, name: &str) -> Option<PathBuf> {
    ["", "@2x.png", ".png", ".svg", ".jpg"].iter().filter_map(|end| inside(dir, &format!("{name}{end}"))).find(|p| p.is_file())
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
    if !any {
        return None;
    }
    // A junction or symlink on the way must not lead out of the folder.
    match std::fs::canonicalize(&out) {
        Ok(real) => real.starts_with(std::fs::canonicalize(dir).ok()?).then_some(out),
        Err(e) => (e.kind() == std::io::ErrorKind::NotFound).then_some(out),
    }
}

/// What `f` writes to the log (info and above). One subscriber for all tests: one per thread
/// would race with the other threads for tracing's cache of what is wanted.
#[cfg(test)]
pub fn logged(f: impl FnOnce()) -> String {
    use std::cell::RefCell;
    thread_local! { static LOG: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) }; }
    struct Mine;
    impl std::io::Write for Mine {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            LOG.with_borrow_mut(|l| if let Some(l) = l { l.extend_from_slice(b) });
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| tracing_subscriber::fmt().with_writer(|| Mine).with_max_level(tracing::Level::INFO).init());
    LOG.set(Some(Vec::new()));
    f();
    String::from_utf8_lossy(&LOG.take().unwrap_or_default()).into_owned()
}

/// Actions deckd does itself stay with deckd.
pub(crate) fn native(action: &str) -> bool {
    crate::catalog::catalog().iter().any(|a| a.id == action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inside_refuses_a_link_that_leads_out() {
        let root = crate::profile::testutil::temp("plug-link");
        let (dir, away) = (root.join("plugin"), root.join("away"));
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::create_dir_all(&away).unwrap();
        std::fs::write(away.join("secret.png"), "x").unwrap();
        std::fs::write(dir.join("assets/own.png"), "x").unwrap();
        for (link, to) in [("out", away.clone()), ("in", dir.join("assets"))] {
            // A junction needs no special rights.
            let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(dir.join(link)).arg(to).output().unwrap();
            assert!(made.status.success());
        }
        assert_eq!(inside(&dir, "out/secret.png"), None);
        assert_eq!(inside(&dir, "out"), None);
        assert!(inside(&dir, "in/own.png").is_some(), "a link within the folder is fine");
        assert!(inside(&dir, "assets/not-there.png").is_some());
    }
}
