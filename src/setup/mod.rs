//! Setup page: a local web page that guides through the first start (see docs/superpowers/specs).
pub mod api;
pub mod editor;
pub mod icons;
pub mod import;
pub mod library;
pub mod lists;
pub mod login;
pub mod online;
pub mod plugin_page;
pub mod plugins;
pub mod server;
pub mod voice;
pub mod window;

use std::time::Duration;

#[derive(Debug, PartialEq)]
pub enum Opened {
    /// The browser was asked to open this URL.
    Browser(String),
    /// No browser: show this text to the user (the URL is also on the clipboard).
    Notice(String),
}

/// Keeps the running setup server, so a second "Set up …" reopens the same page (same token).
#[derive(Default)]
pub struct Setup {
    server: Option<server::Server>,
}

impl Setup {
    pub const fn new() -> Self {
        Setup { server: None }
    }

    /// Stops the server; the next `open` starts a new one with a new token.
    pub fn close(&mut self) {
        if let Some(s) = self.server.take() {
            s.stop();
        }
    }

    pub fn open(&mut self, make_api: impl FnOnce() -> server::ApiFn, page: &'static str, idle: Duration,
                opener: &dyn Fn(&str) -> bool, after_done: impl FnOnce() + Send + 'static) -> anyhow::Result<Opened> {
        if !self.server.as_ref().is_some_and(|s| s.running()) {
            self.server = Some(server::start(make_api(), page, idle, Box::new(after_done))?);
        }
        let url = self.server.as_ref().expect("started above").url.clone();
        Ok(if opener(&url) { Opened::Browser(url) } else { Opened::Notice(fallback_notice(&url)) })
    }
}

pub fn fallback_notice(url: &str) -> String {
    format!("Could not open a browser. Open this address (copied to the clipboard): {url}")
}

/// The interface (editor/), built into one file with inline CSS/JS and English/German texts; nothing is loaded
/// from the internet.
pub const PAGE: &str = include_str!("../../editor/dist/index.html");

/// The page stays reachable while it polls; 10 minutes without any request closes it.
pub const IDLE: Duration = Duration::from_secs(600);

/// Server and window of the setup page. Lock order: SETUP before WINDOW.
static SETUP: std::sync::Mutex<Setup> = std::sync::Mutex::new(Setup::new());
static WINDOW: std::sync::Mutex<window::Window> = std::sync::Mutex::new(window::Window::new());

/// How long the window may take to appear before the browser is used.
const WINDOW_WAIT: Duration = Duration::from_secs(10);

fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Opens a view ("keys" or "setup": tray, first start) in deckd's window, else in the browser, else as a
/// notification with the address on the clipboard. Returns at once: a starting window must not pause the keys.
/// `after_done` runs once "Done" was answered (deckd restarts there).
pub fn open_page(view: &'static str, make_api: impl FnOnce() -> server::ApiFn + Send + 'static,
                 after_done: impl FnOnce() + Send + 'static) {
    open_page_with(move |url| in_window_or_browser(url, view), make_api, move || {
        lock(&WINDOW).close();
        after_done();
    });
}

fn open_page_with(opener: impl Fn(&str) -> bool + Send + 'static, make_api: impl FnOnce() -> server::ApiFn + Send + 'static,
                  after_done: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        // ShellExecute (browser fallback) may need an STA on this thread.
        unsafe {
            use windows_sys::Win32::System::Com::*;
            CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
        }
        match lock(&SETUP).open(make_api, PAGE, IDLE, &opener, after_done) {
            Ok(Opened::Browser(_)) => {}
            Ok(Opened::Notice(text)) => {
                if let Some(url) = text.split_whitespace().last() {
                    to_clipboard(url);
                }
                crate::tray::notify("deckd setup", &text);
            }
            Err(e) => {
                tracing::warn!("setup page: {e:#}");
                crate::tray::notify("deckd setup", &format!("{e:#}"));
            }
        }
    });
}

fn in_window_or_browser(url: &str, view: &str) -> bool {
    let (shown, started) = {
        let mut w = lock(&WINDOW);
        let before = w.generation();
        let shown = w.show(url, view, &window::spawn, WINDOW_WAIT);
        (shown, (w.generation() != before).then(|| w.generation()))
    };
    if let Some(generation) = started {
        std::thread::spawn(move || watch(generation));
    }
    shown || browser(&format!("{url}#{view}"))
}

/// Lives as long as one window: when its process ends, the server goes too.
fn watch(generation: u32) {
    loop {
        std::thread::sleep(Duration::from_millis(500));
        let mut setup = lock(&SETUP);
        let mut w = lock(&WINDOW);
        if w.generation() != generation || !w.is_open() {
            return;
        }
        if w.gone() {
            setup.close();
            return;
        }
    }
}

/// Written by "Done" on the setup page (in the deckd config folder): the first start is finished.
pub const SETUP_DONE: &str = "setup-done";

/// First start (setup never finished with "Done") and started by hand: open the setup page.
/// Never for `--autostart` (Windows start) or `--restarted` (after "Done").
pub fn opens_setup(deckd_dir: &std::path::Path, args: &[String]) -> bool {
    !args.iter().any(|a| a == "--autostart" || a == "--restarted") && !deckd_dir.join(SETUP_DONE).exists()
}

/// Which view a start of deckd opens by itself: "keys" after "Done", "setup" on a first start by hand.
pub fn first_view(deckd_dir: &std::path::Path, args: &[String]) -> Option<&'static str> {
    if args.iter().any(|a| a == "--open-keys") {
        Some("keys")
    } else {
        opens_setup(deckd_dir, args).then_some("setup")
    }
}

/// Opens the URL in the default browser.
pub fn browser(url: &str) -> bool {
    use crate::actions::Os;
    crate::actions::WinOs::default().shell_open(url).is_ok()
}

/// Puts text on the Windows clipboard (fallback when no browser opens).
pub fn to_clipboard(text: &str) -> bool {
    use windows_sys::Win32::System::DataExchange::*;
    use windows_sys::Win32::System::Memory::*;
    const CF_UNICODETEXT: u32 = 13;
    let w: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        // Owner window: with a NULL owner, EmptyClipboard leaves no owner and SetClipboardData may fail.
        if OpenClipboard(crate::tray::hwnd()) == 0 {
            return false;
        }
        EmptyClipboard();
        let mem = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2);
        let mut ok = false;
        if !mem.is_null() {
            let p = GlobalLock(mem) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
                GlobalUnlock(mem);
                // On success the clipboard owns the memory.
                ok = !SetClipboardData(CF_UNICODETEXT, mem).is_null();
            }
            if !ok {
                windows_sys::Win32::Foundation::GlobalFree(mem);
            }
        }
        CloseClipboard();
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api() -> server::ApiFn {
        Box::new(|_, _, _| (200, "{}".into()))
    }

    #[test]
    fn page_has_bug_report_button() {
        assert!(PAGE.contains("/api/bugreport"));
        assert!(PAGE.contains("Fehlerbericht erstellen"));
    }

    #[test]
    fn page_has_log_switch() {
        assert!(PAGE.contains("/api/log"));
        assert!(PAGE.contains("Ausführliches Log"));
    }

    #[test]
    fn open_twice_same_url() {
        let mut s = Setup::default();
        let opened = std::cell::RefCell::new(Vec::new());
        let opener = |u: &str| {
            opened.borrow_mut().push(u.to_string());
            true
        };
        let a = s.open(api, "x", Duration::from_secs(5), &opener, || {}).unwrap();
        let b = s.open(api, "x", Duration::from_secs(5), &opener, || {}).unwrap();
        assert_eq!(a, b);
        assert!(matches!(a, Opened::Browser(ref u) if u.starts_with("http://127.0.0.1:") && u.contains("?t=")));
        assert_eq!(opened.borrow().len(), 2, "the browser is asked both times");
    }

    #[test]
    fn first_start_view_is_setup() {
        let dir = crate::profile::testutil::temp("first-view");
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(first_view(&dir, &args(&[])), Some("setup"));
        assert_eq!(first_view(&dir, &args(&["--autostart"])), None);
        assert_eq!(first_view(&dir, &args(&["--restarted", "--open-keys"])), Some("keys"), "after Done");
        assert_eq!(first_view(&dir, &args(&["--restarted"])), None, "a restart that nobody asked a window for");
        std::fs::write(dir.join(SETUP_DONE), "").unwrap();
        assert_eq!(first_view(&dir, &args(&[])), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn first_start_only_without_config() {
        let dir = std::env::temp_dir().join(format!("deckd-first-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let none: Vec<String> = vec![];
        assert!(opens_setup(&dir, &none));
        assert!(!opens_setup(&dir, &["--autostart".to_string()]));
        assert!(!opens_setup(&dir, &["--restarted".to_string()]));
        std::fs::write(dir.join("deckd.toml"), "").unwrap();
        assert!(opens_setup(&dir, &none), "deckd.toml alone (e.g. written by a Twitch login) does not finish the setup");
        std::fs::write(dir.join(SETUP_DONE), "").unwrap();
        assert!(!opens_setup(&dir, &none));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Every file below `dir`, as (path relative to editor/ with forward slashes, text).
    fn sources(dir: &std::path::Path) -> Vec<(String, String)> {
        let mut files = crate::profile::testutil::walk(&dir.join("src"));
        files.extend([dir.join("index.html"), dir.join("vite.config.ts")]);
        let mut all: Vec<(String, String)> = files.iter()
            .map(|f| (f.strip_prefix(dir).unwrap().to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"),
                      std::fs::read_to_string(f).unwrap().replace("\r\n", "\n")))
            .collect();
        all.sort();
        all
    }

    /// `cargo build` embeds `editor/dist` as committed: changed sources need `npm run build`.
    #[test]
    fn built_interface_matches_sources() {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        for (name, text) in sources(std::path::Path::new("editor")) {
            h.update(format!("{name}\n{text}"));
        }
        let hash: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        let built = include_str!("../../editor/dist/sources.sha256");
        assert_eq!(built.trim(), hash, "run `npm run build` in editor/ and commit dist/");
    }

    #[test]
    fn interface_sources_never_insert_html() {
        for (name, text) in sources(std::path::Path::new("editor")) {
            assert!(!text.contains("{@html") && !text.contains("innerHTML"), "{name}: names from Discord/profile are set as text, never as HTML");
        }
    }

    #[test]
    fn page_loads_nothing_external() {
        let lower = PAGE.to_ascii_lowercase();
        for bad in ["src=\"http", "src='http", "@import", "url(http", "<link"] {
            assert!(!lower.contains(bad), "external resource: {bad}");
        }
        // Only plain links to the developer portals, icon stores and VB-CABLE's maker may point outside.
        for (i, _) in lower.match_indices("href=\"http") {
            let link = &lower[i + 6..i + 60];
            assert!(link.starts_with("https://discord.com/developers") || link.starts_with("https://dev.twitch.tv/") || link.starts_with("https://www.ulanzi.com") || link.starts_with("https://marketplace.elgato.com/") || link.starts_with("https://ugc.ulanzistudio.com/") || link.starts_with("https://github.com/settings/") || link.starts_with("https://www.vb-cable.com"), "{link}");
        }
    }

    #[test]
    fn page_has_import() {
        for s in ["/api/profile/import", "Profil übernehmen", "profile_source", "profileGone"] {
            assert!(PAGE.contains(s), "missing {s}");
        }
        assert!(!PAGE.contains("confirm("), "no blocking browser dialog");
    }

    #[test]
    fn done_text_fits_window_and_browser() {
        assert!(!PAGE.contains("close this tab") && !PAGE.contains("Tab schließen"), "in deckd's window there is no tab");
    }

    #[test]
    fn page_is_german_only() {
        for text in ["Anmelden", "Mit Windows starten", "Fertig", "Speichern", "Verwerfen"] {
            assert!(PAGE.contains(text), "missing {text}");
        }
        for english in ["Start with Windows", "Take over profile", "Log in again"] {
            assert!(!PAGE.contains(english), "{english} left over");
        }
    }

    #[test]
    fn page_never_puts_secret_in_url() {
        assert!(!PAGE.contains("?secret") && !PAGE.contains("&secret"));
        assert!(PAGE.contains("type=\"password\""), "secret field is a password field");
        assert!(PAGE.contains("X-Deckd-Token") && PAGE.contains("replaceState"), "token sent as header, removed from the address bar");
    }

    #[test]
    fn close_forgets_the_server() {
        let mut s = Setup::default();
        let urls = std::cell::RefCell::new(Vec::new());
        let opener = |u: &str| {
            urls.borrow_mut().push(u.to_string());
            true
        };
        s.open(api, "x", Duration::from_secs(60), &opener, || {}).unwrap();
        s.close();
        s.open(api, "x", Duration::from_secs(60), &opener, || {}).unwrap();
        assert_ne!(urls.borrow()[0], urls.borrow()[1], "new server, new token");
    }

    #[test]
    fn open_page_does_not_block() {
        let seen = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let s2 = seen.clone();
        let t = std::time::Instant::now();
        open_page_with(
            move |_| {
                std::thread::sleep(Duration::from_secs(2));
                s2.store(true, std::sync::atomic::Ordering::SeqCst);
                true
            },
            api,
            || {},
        );
        assert!(t.elapsed() < Duration::from_millis(200), "the deck loop waits for the window: {:?}", t.elapsed());
        std::thread::sleep(Duration::from_millis(2300));
        assert!(seen.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn open_falls_back_to_notice() {
        let mut s = Setup::default();
        match s.open(api, "x", Duration::from_secs(5), &|_| false, || {}).unwrap() {
            Opened::Notice(text) => assert!(text.contains("http://127.0.0.1:") && text.contains("?t="), "{text}"),
            other => panic!("{other:?}"),
        }
    }
}
