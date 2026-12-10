//! The shared browser of HTML plugins: a helper process (`deckd --plugin-browser`) with one hidden view per plugin.
//! It starts with the first tab and ends with the last. deckd tells it over stdin, one JSON line each:
//! `{"open": id, "url": address}` or `{"close": id}`; the end of the input ends it.
use super::elgato;
use super::host::Child;
use super::pages::PageServer;
use super::process::Process;
use super::server::Web;
use super::{inside, Plugin};
use crate::window::{close_when_page_dies, prune_data_dir, size, DATA_LIMIT};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{BasicAuthenticationRequestedEventHandler, ClientCertificateRequestedEventHandler, LaunchingExternalUriSchemeEventHandler};
use webview_core::Interface;

pub const OPTION: &str = "--plugin-browser";
/// Every plugin has a browser profile of its own, several MB each.
const DATA: u64 = 4 * DATA_LIMIT;
/// wry's own list plus: no graphics process work, and pages nobody sees keep their timers.
const LEAN: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --disable-gpu --disable-background-timer-throttling --disable-renderer-backgrounding";

/// How long a helper may take to write what its pages stored and close its browser.
const GOODBYE: Duration = Duration::from_secs(2);

/// The helper process (faked in tests).
pub trait Helping {
    fn send(&mut self, line: &str);
    fn exited(&mut self) -> bool;
    fn pid(&self) -> u32;
    /// Private bytes of it and the browser processes under it.
    fn memory(&self) -> u64;
    /// Tells whether a process is one of them.
    fn member(&self) -> Arc<dyn Fn(u32) -> bool + Send + Sync>;
    /// Why it ended, once it has.
    fn reason(&mut self) -> Option<String> {
        None
    }
}

/// A helper and the page servers of its tabs.
struct Running {
    helper: RefCell<Box<dyn Helping>>,
    /// Per plugin, kept as long as the browser: it holds connections open, and a new server on the same port
    /// would leave them to the old one, which no longer answers.
    pages: RefCell<HashMap<String, Rc<PageServer>>>,
}

pub struct Browser {
    start: Box<dyn FnMut() -> anyhow::Result<Box<dyn Helping>>>,
    /// Held by the tabs: the last one to go ends the process.
    running: Weak<Running>,
    /// The browser's data folder.
    data: Option<PathBuf>,
}

/// One plugin's page in the helper.
pub struct Tab {
    id: String,
    running: Rc<Running>,
    pages: Rc<PageServer>,
}

impl Browser {
    pub fn with(start: impl FnMut() -> anyhow::Result<Box<dyn Helping>> + 'static) -> Browser {
        Browser { start: Box::new(start), running: Weak::new(), data: None }
    }

    /// Runs `exe --plugin-browser <data>`.
    pub fn new(exe: PathBuf, data: PathBuf) -> Browser {
        let ending = Rc::new(Ending::default());
        let kept = Some(data.clone());
        let browser = Browser::with(move || {
            // A browser still closing would serve the next helper from outside its job, and be refused.
            wait(&ending);
            // What plugins stored, also removed ones, piles up. Caches go first: losing them costs nothing.
            if size(&data) > DATA {
                clear_caches(&data);
                prune_data_dir(&data, DATA);
            }
            anyhow::ensure!(wry::webview_version().is_ok(), "the WebView2 runtime is missing");
            let mut command = std::process::Command::new(&exe);
            command.arg(OPTION).arg(&data);
            Ok(Box::new(Real::start(command, ending.clone())?) as Box<dyn Helping>)
        });
        Browser { data: kept, ..browser }
    }

    pub fn open(&mut self, plugin: &Plugin, port: u16) -> anyhow::Result<Tab> {
        let relative = plugin.code.strip_prefix(&plugin.dir)?.to_string_lossy().into_owned();
        // Before the browser: starting one for nothing would happen on every retry.
        anyhow::ensure!(inside(&plugin.dir, &relative).is_some_and(|f| f.is_file()), "the plugin's page is missing");
        let running = match self.running.upgrade().filter(|r| !r.helper.borrow_mut().exited()) {
            Some(running) => running,
            None => {
                let running = Rc::new(Running { helper: RefCell::new((self.start)()?), pages: Default::default() });
                self.running = Rc::downgrade(&running);
                running
            }
        };
        let keep = origin_file(plugin.dir.parent().unwrap_or(&plugin.dir), &plugin.id);
        let kept = running.pages.borrow_mut().remove(&plugin.id).filter(|p| p.is_for(&plugin.dir, &keep));
        let pages = match kept {
            Some(pages) => pages,
            None => {
                // Empty: a plugin with this ID was removed, and the next one gets nothing of what it stored.
                if let Some(data) = self.data.as_ref().filter(|_| std::fs::metadata(&keep).is_ok_and(|m| m.len() == 0)) {
                    // shortcut: files the running browser still holds stay; its storage is out of reach anyway
                    // under the new origin, cookies for other sites may survive.
                    let _ = std::fs::remove_dir_all(profile_dir(data, &plugin.id));
                }
                Rc::new(PageServer::run_at(&plugin.dir, &keep)?)
            }
        };
        running.pages.borrow_mut().insert(plugin.id.clone(), pages.clone());
        let (port, info) = (port.to_string(), elgato::info(plugin));
        let mut query = vec![("address", "127.0.0.1"), ("port", port.as_str()), ("language", crate::config::tr("de", "en"))];
        if plugin.elgato {
            query.extend([("uuid", plugin.id.as_str()), ("info", info.as_str())]);
        }
        let url = pages.url(&relative, &query)
            .ok_or_else(|| anyhow::anyhow!("the plugin's page is missing"))?;
        running.helper.borrow_mut().send(&json!({"open": plugin.id, "url": url}).to_string());
        Ok(Tab { id: plugin.id.clone(), running, pages })
    }
}

impl Child for Tab {
    fn pid(&self) -> u32 {
        self.running.helper.borrow().pid()
    }
    fn exited(&mut self) -> bool {
        self.running.helper.borrow_mut().exited()
    }
    fn web(&self) -> Option<Web> {
        Some(Web { origin: self.pages.origin(), member: self.running.helper.borrow().member() })
    }
    fn shared_memory(&self) -> Option<u64> {
        Some(self.running.helper.borrow().memory())
    }
    fn reason(&mut self) -> Option<String> {
        self.running.helper.borrow_mut().reason()
    }
}

impl Drop for Tab {
    fn drop(&mut self) {
        self.running.helper.borrow_mut().send(&json!({"close": self.id}).to_string());
    }
}

/// A helper that was told to end and may still be closing. Whoever lets go of it last waits for it, so that
/// deckd quitting does not cut the browser off.
#[derive(Default)]
struct Ending(RefCell<Option<std::thread::JoinHandle<()>>>);

fn wait(ending: &Ending) {
    if let Some(thread) = ending.0.borrow_mut().take() {
        let _ = thread.join();
    }
}

impl Drop for Ending {
    fn drop(&mut self) {
        wait(self);
    }
}

struct Real {
    /// Only `Drop` takes it.
    process: Option<Process>,
    /// Dropping it closes the pipe once everything is written.
    lines: Option<Sender<String>>,
    /// The first line it wrote about itself, then the answer once asked.
    said: Receiver<String>,
    reason: Option<Option<String>>,
    ending: Rc<Ending>,
}

impl Real {
    fn start(mut command: std::process::Command, ending: Rc<Ending>) -> anyhow::Result<Real> {
        use std::process::Stdio;
        command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut process = Process::command(command)?;
        let mut stdin = process.take_stdin().ok_or_else(|| anyhow::anyhow!("no pipe to the plugin browser"))?;
        let stderr = process.take_stderr().ok_or_else(|| anyhow::anyhow!("no pipe from the plugin browser"))?;
        let (lines, queue) = std::sync::mpsc::channel::<String>();
        // A helper that is slow to read must not stop the deck's keys.
        std::thread::spawn(move || {
            for line in queue {
                // A helper that no longer takes orders has ended, and `exited` says so.
                if writeln!(stdin, "{line}").and_then(|_| stdin.flush()).is_err() {
                    break;
                }
            }
        });
        let (say, said) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut from = std::io::BufReader::new(stderr);
            let mut line = String::new();
            if from.read_line(&mut line).is_ok_and(|n| n > 0) {
                let _ = say.send(line.trim().chars().take(200).collect());
            }
            // Whatever else comes must not fill the pipe.
            let _ = std::io::copy(&mut from, &mut std::io::sink());
        });
        Ok(Real { process: Some(process), lines: Some(lines), said, reason: None, ending })
    }
}

impl Helping for Real {
    fn send(&mut self, line: &str) {
        if let Some(lines) = &self.lines {
            let _ = lines.send(line.to_string());
        }
    }
    fn exited(&mut self) -> bool {
        self.process.as_mut().is_none_or(|p| p.exited())
    }
    fn pid(&self) -> u32 {
        self.process.as_ref().map_or(0, |p| p.pid())
    }
    fn memory(&self) -> u64 {
        self.process.as_ref().map_or(0, |p| p.memory())
    }
    fn member(&self) -> Arc<dyn Fn(u32) -> bool + Send + Sync> {
        self.process.as_ref().map_or_else(|| Arc::new(|_| false) as Arc<dyn Fn(u32) -> bool + Send + Sync>, |p| p.member())
    }
    fn reason(&mut self) -> Option<String> {
        if self.reason.is_none() {
            let code = self.process.as_mut()?.code()?;
            // Its last words are already in the pipe; a browser process may still hold the other end open.
            let said = self.said.recv_timeout(Duration::from_millis(200)).ok();
            self.reason = Some(said.or_else(|| match code {
                0 => None,
                2 => Some("a plugin's page or the browser behind it crashed".into()),
                code => Some(format!("the plugin browser ended with code {code}")),
            }));
        }
        self.reason.clone().flatten()
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        self.lines = None;
        let Some(process) = self.process.take() else { return };
        wait(&self.ending);
        *self.ending.0.borrow_mut() = Some(std::thread::spawn(move || {
            let since = Instant::now();
            while process.busy() && since.elapsed() < GOODBYE {
                std::thread::sleep(Duration::from_millis(20));
            }
            // Dropping it ends whatever is left.
        }));
    }
}

/// The browser profile of one plugin: cookies and storage that no other plugin sees. The ID itself may be
/// longer than a profile name may be, or hold characters it may not.
fn profile(id: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(id.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect()
}

fn profile_dir(data: &Path, id: &str) -> PathBuf {
    data.join("EBWebView").join(format!("WV2Profile_{}", profile(id)))
}

/// Where a plugin's origin is remembered: beside the plugins, so that clearing the browser's data keeps it.
fn origin_file(plugins: &Path, id: &str) -> PathBuf {
    plugins.join(".web-origins").join(profile(id))
}

/// For a removed plugin: whatever comes under its ID next starts empty.
pub fn forget(plugins: &Path, id: &str) -> std::io::Result<()> {
    let file = origin_file(plugins, id);
    std::fs::create_dir_all(plugins.join(".web-origins"))?;
    std::fs::write(file, "")
}

/// Removes the browser's caches (`Cache`, `Code Cache`, `ShaderCache`, ...), not what pages stored.
fn clear_caches(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        // Not through links.
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with("Cache") || name.ends_with("_cache") {
            let _ = std::fs::remove_dir_all(entry.path());
        } else {
            clear_caches(&entry.path());
        }
    }
}

/// The helper process itself: hidden views, no log, ends with its input.
pub fn run(data: &str) -> ! {
    use tao::event::Event;
    use tao::event_loop::{ControlFlow, EventLoopBuilder};

    let events = EventLoopBuilder::<Option<String>>::with_user_event().build();
    // deckd reads the first line of stderr as the reason.
    let fail = |why: &dyn std::fmt::Display| -> ! {
        eprintln!("{why}");
        std::process::exit(1)
    };
    let window = match tao::window::WindowBuilder::new().with_visible(false).build(&events) {
        Ok(w) => w,
        Err(e) => fail(&e),
    };
    let proxy = events.create_proxy();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let _ = proxy.send_event(Some(line));
        }
        let _ = proxy.send_event(None);
    });
    let mut context = wry::WebContext::new(Some(PathBuf::from(data)));
    let mut views = std::collections::HashMap::<String, wry::WebView>::new();
    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(Some(line)) => {
                let order: Value = serde_json::from_str(&line).unwrap_or_default();
                if let Some(id) = order["close"].as_str() {
                    views.remove(id);
                } else if let (Some(id), Some(url)) = (order["open"].as_str(), order["url"].as_str()) {
                    match view(&window, &mut context, id, url) {
                        Ok(v) => {
                            views.insert(id.to_string(), v);
                        }
                        // deckd sees the end, waits a little and tries again.
                        Err(e) => fail(&format_args!("{e:#}")),
                    }
                }
            }
            Event::UserEvent(None) => {
                // Closed views let the browser write its cookies; leaving the loop alone would not close them.
                views.clear();
                *flow = ControlFlow::Exit;
            }
            _ => {}
        }
    })
}

/// A hidden view that stays on its own origin and never puts anything on the screen.
fn view(window: &tao::window::Window, context: &mut wry::WebContext, id: &str, url: &str) -> anyhow::Result<wry::WebView> {
    use wry::{WebViewBuilderExtWindows, WebViewExtWindows};
    let origin = url.splitn(4, '/').take(3).collect::<Vec<_>>().join("/") + "/";
    let view = wry::WebViewBuilder::new_with_web_context(context)
        .with_additional_browser_args(LEAN)
        .with_profile_name(profile(id))
        .with_visible(false)
        .with_navigation_handler(move |to| to.starts_with(&origin) || to == "about:blank")
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false)
        // Sound stays as it is; every other question is answered with no instead of being shown.
        .with_permission_handler(|kind| match kind {
            wry::PermissionKind::Autoplay => wry::PermissionResponse::Default,
            _ => wry::PermissionResponse::Deny,
        })
        .with_url(url)
        .build_as_child(window)?;
    unsafe { keep_quiet(&view.controller().CoreWebView2()?)? };
    // A dead page would otherwise count as running for ever.
    close_when_page_dies(&view)?;
    Ok(view)
}

/// Turns off the dialogs wry leaves on.
unsafe fn keep_quiet(web: &ICoreWebView2) -> anyhow::Result<()> {
    let mut token = 0;
    unsafe {
        // alert() and friends would open a window of their own.
        web.Settings()?.SetAreDefaultScriptDialogsEnabled(false)?;
        // mailto: and other links that would start a program.
        web.cast::<ICoreWebView2_18>()?.add_LaunchingExternalUriScheme(
            &LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| match args {
                Some(args) => args.SetCancel(true),
                None => Ok(()),
            })),
            &mut token,
        )?;
        web.cast::<ICoreWebView2_10>()?.add_BasicAuthenticationRequested(
            &BasicAuthenticationRequestedEventHandler::create(Box::new(|_, args| match args {
                Some(args) => args.SetCancel(true),
                None => Ok(()),
            })),
            &mut token,
        )?;
        web.cast::<ICoreWebView2_5>()?.add_ClientCertificateRequested(
            &ClientCertificateRequestedEventHandler::create(Box::new(|_, args| match args {
                // Handled without a chosen certificate: none is sent and nothing is asked.
                Some(args) => args.SetHandled(true),
                None => Ok(()),
            })),
            &mut token,
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testutil::temp;
    use std::cell::Cell;

    #[derive(Default)]
    struct Seen {
        started: Cell<usize>,
        ended: Cell<usize>,
        dead: Cell<bool>,
        lines: RefCell<Vec<Value>>,
    }
    struct Fake(Rc<Seen>);
    impl Helping for Fake {
        fn send(&mut self, line: &str) {
            self.0.lines.borrow_mut().push(serde_json::from_str(line).unwrap());
        }
        fn exited(&mut self) -> bool {
            self.0.dead.get()
        }
        fn pid(&self) -> u32 {
            7
        }
        fn memory(&self) -> u64 {
            99
        }
        fn member(&self) -> Arc<dyn Fn(u32) -> bool + Send + Sync> {
            Arc::new(|pid| pid == 7)
        }
    }
    impl Drop for Fake {
        fn drop(&mut self) {
            self.0.ended.set(self.0.ended.get() + 1);
        }
    }

    pub(super) fn plugin(root: &std::path::Path, id: &str, page: &str) -> Plugin {
        let dir = root.join(format!("{id}.ulanziPlugin"));
        std::fs::create_dir_all(dir.join("plugin")).unwrap();
        std::fs::write(dir.join("plugin/app.html"), page).unwrap();
        std::fs::write(dir.join("manifest.json"), json!({"UUID": id, "Type": "JavaScript", "CodePath": "plugin/app.html", "Actions": [{"UUID": format!("{id}.one")}]}).to_string()).unwrap();
        crate::plugins::store::scan(root, &mut Default::default()).into_iter().find(|p| p.id == id).unwrap()
    }

    #[test]
    fn tabs_share_one_helper_and_the_last_ends_it() {
        let root = temp("browser-share");
        let (a, b) = (plugin(&root, "a.b.c.a", ""), plugin(&root, "a.b.c.b", ""));
        let seen = Rc::new(Seen::default());
        let s = seen.clone();
        let mut browser = Browser::with(move || {
            s.started.set(s.started.get() + 1);
            s.dead.set(false);
            Ok(Box::new(Fake(s.clone())) as Box<dyn Helping>)
        });
        let first = browser.open(&a, 5).unwrap();
        let second = browser.open(&b, 5).unwrap();
        assert_eq!(seen.started.get(), 1);
        let url = seen.lines.borrow()[0]["url"].as_str().unwrap().to_string();
        let web = first.web().unwrap();
        assert!(url.starts_with(&web.origin) && url.ends_with("/a.b.c.a.ulanziPlugin/plugin/app.html?address=127.0.0.1&port=5&language=en"), "{url}");
        let sd = Plugin { elgato: true, ..plugin(&root, "a.b.c.sd", "") };
        let _sd = browser.open(&sd, 5).unwrap();
        let elgato_url = seen.lines.borrow().last().unwrap()["url"].as_str().unwrap().to_string();
        assert!(elgato_url.contains("&port=5&") && elgato_url.contains("&uuid=a.b.c.sd&info=%7B%22application"), "{elgato_url}");
        drop(_sd);
        assert!(web.origin.contains(".localhost:") && web.origin != second.web().unwrap().origin, "one origin per plugin");
        assert!((web.member)(7) && !(web.member)(8));
        assert_eq!((first.pid(), first.shared_memory(), first.memory()), (7, Some(99), 0));
        drop(first);
        assert_eq!(seen.lines.borrow().last().unwrap()["close"], "a.b.c.a");
        assert_eq!(seen.ended.get(), 0);
        drop(second);
        assert_eq!(seen.ended.get(), 1, "nobody left: the process goes");
        let mut third = browser.open(&a, 5).unwrap();
        assert_eq!(seen.started.get(), 2);
        seen.dead.set(true);
        assert!(third.exited());
        let _after = browser.open(&b, 5).unwrap();
        assert_eq!(seen.started.get(), 3, "a dead helper is not used again");
    }

    fn fake_browser(data: Option<PathBuf>) -> Browser {
        let seen = Rc::new(Seen::default());
        let mut browser = Browser::with(move || Ok(Box::new(Fake(seen.clone())) as Box<dyn Helping>));
        browser.data = data;
        browser
    }

    #[test]
    fn a_missing_page_starts_no_browser() {
        let root = temp("browser-missing");
        let a = plugin(&root, "a.b.c.a", "");
        std::fs::remove_file(&a.code).unwrap();
        let mut browser = Browser::with(|| panic!("started for nothing"));
        let why = browser.open(&a, 5).err().unwrap();
        assert!(why.to_string().contains("missing"), "{why}");
    }

    #[test]
    fn a_removed_plugin_leaves_nothing_to_the_next_one() {
        let root = temp("browser-forget");
        let a = plugin(&root, "a.b.c.a", "");
        let data = root.join("data");
        let stored = profile_dir(&data, &a.id).join("stored");
        std::fs::create_dir_all(&stored).unwrap();
        let mut browser = fake_browser(Some(data));
        let first = browser.open(&a, 5).unwrap();
        let origin = first.web().unwrap().origin;
        assert!(stored.exists(), "a plugin that was never removed keeps its data");
        forget(&root, &a.id).unwrap();
        drop(first);
        let _other = browser.open(&plugin(&root, "a.b.c.b", ""), 5).unwrap();
        let next = browser.open(&a, 5).unwrap();
        assert_ne!(next.web().unwrap().origin.split('.').next(), origin.split('.').next());
        assert!(!stored.exists());
    }

    #[test]
    fn a_connection_the_browser_kept_open_still_works_after_off_and_on() {
        use std::io::{Read, Write};
        let root = temp("browser-reopen");
        let (a, b) = (plugin(&root, "a.b.c.a", "<p>hi</p>"), plugin(&root, "a.b.c.b", ""));
        let mut browser = fake_browser(None);
        let first = browser.open(&a, 5).unwrap();
        let _other = browser.open(&b, 5).unwrap();
        let origin = first.web().unwrap().origin;
        let host = origin.trim_start_matches("http://").to_string();
        let mut kept = std::net::TcpStream::connect(("127.0.0.1", host.rsplit(':').next().unwrap().parse::<u16>().unwrap())).unwrap();
        kept.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut ask = || {
            write!(kept, "GET /plugin/app.html HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
            let mut answer = Vec::new();
            let mut part = [0; 1024];
            while !answer.ends_with(b"<p>hi</p>") {
                let n = kept.read(&mut part).expect("no answer");
                assert!(n > 0, "closed");
                answer.extend_from_slice(&part[..n]);
            }
        };
        ask();
        drop(first);
        let again = browser.open(&a, 5).unwrap();
        assert_eq!(again.web().unwrap().origin, origin);
        ask();
    }

    fn powershell(script: &str) -> std::process::Command {
        let mut command = std::process::Command::new("powershell");
        command.args(["-NoProfile", "-Command", script]);
        command
    }

    #[test]
    fn a_helper_that_takes_no_orders_does_not_hold_deckd_up() {
        let since = std::time::Instant::now();
        let mut real = Real::start(powershell("Start-Sleep 20"), Default::default()).unwrap();
        for _ in 0..64 {
            real.send(&"x".repeat(64 * 1024));
        }
        drop(real);
        assert!(since.elapsed() < std::time::Duration::from_secs(5), "{:?}", since.elapsed());
    }

    #[test]
    fn the_helper_may_finish_when_its_last_tab_goes() {
        let done = temp("browser-bye").join("done");
        let ending = Rc::<Ending>::default();
        // Not PowerShell: with all tests running it can take longer to start than a helper gets to end.
        let mut command = std::process::Command::new("cmd");
        std::os::windows::process::CommandExt::raw_arg(&mut command, format!(r#"/C "sort >nul & echo bye>"{}"""#, done.display()));
        let real = Real::start(command, ending.clone()).unwrap();
        drop(real);
        wait(&ending);
        assert!(done.exists());
    }

    #[test]
    fn the_helper_says_why_it_ended() {
        let ended = |script: &str| {
            let mut real = Real::start(powershell(script), Default::default()).unwrap();
            while !real.exited() {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            real.reason()
        };
        assert_eq!(ended("[Console]::Error.WriteLine('no view'); exit 1").as_deref(), Some("no view"));
        assert_eq!(ended("exit 2").as_deref(), Some("a plugin's page or the browser behind it crashed"));
        assert_eq!(ended("exit 7").as_deref(), Some("the plugin browser ended with code 7"));
    }

    #[test]
    fn a_grown_browser_profile_is_cleared_before_the_next_start() {
        let root = temp("browser-prune");
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::File::create(data.join("big")).unwrap().set_len(DATA + 1).unwrap();
        let plugin = plugin(&root, "a.b.c.a", "");
        assert!(Browser::new(root.join("no-such.exe"), data.clone()).open(&plugin, 5).is_err());
        assert!(!data.exists());
        // Six plugins with a profile each already take 42 MB.
        std::fs::create_dir_all(&data).unwrap();
        std::fs::File::create(data.join("big")).unwrap().set_len(150 << 20).unwrap();
        assert!(Browser::new(root.join("no-such.exe"), data.clone()).open(&plugin, 5).is_err());
        assert!(data.exists());
        // Caches go first; what pages stored stays when that is enough.
        let (cache, stored) = (data.join("EBWebView/p/Cache"), data.join("EBWebView/p/Local Storage"));
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::create_dir_all(&stored).unwrap();
        std::fs::File::create(cache.join("big")).unwrap().set_len(DATA).unwrap();
        assert!(Browser::new(root.join("no-such.exe"), data.clone()).open(&plugin, 5).is_err());
        assert!(!cache.exists() && stored.exists());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    #[ignore = "needs WebView2 and a built deckd.exe: cargo build && cargo test a_real_elgato_web_plugin -- --ignored"]
    fn a_real_elgato_web_plugin_connects_and_draws() {
        use crate::key::KeyId;
        use crate::plugins::host::Host;
        use crate::profile::KeyDef;
        use std::time::{Duration, Instant};
        let root = temp("browser-real-sd");
        let dir = root.join("a.b.c.sd.sdPlugin");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("manifest.json"), json!({"CodePath": "app.html", "Actions": [{"UUID": "a.b.c.sd.one"}]}).to_string()).unwrap();
        // A strict policy of the page's own: deckd's connect script has to pass it.
        std::fs::write(dir.join("app.html"), r#"<!doctype html><meta http-equiv="Content-Security-Policy" content="script-src 'self'; connect-src ws:; img-src data:"><script src="app.js"></script>"#).unwrap();
        std::fs::write(dir.join("app.js"), r#"
            function connectElgatoStreamDeckSocket(port, uuid, register, info) {
                if (JSON.parse(info).plugin.uuid !== uuid) return;
                const ws = new WebSocket(`ws://127.0.0.1:${port}`);
                ws.onopen = () => ws.send(JSON.stringify({event: register, uuid}));
                ws.onmessage = (e) => {
                    const m = JSON.parse(e.data);
                    if (m.event !== "willAppear") return;
                    const c = document.createElement("canvas"); c.width = c.height = 144;
                    c.getContext("2d").fillRect(0, 0, 144, 144);
                    ws.send(JSON.stringify({event: "setImage", context: m.context, payload: {image: c.toDataURL()}}));
                };
            }
        "#).unwrap();
        std::fs::write(root.join("state.json"), json!({"enabled": ["a.b.c.sd"]}).to_string()).unwrap();
        let mut browser = Browser::new(std::env::current_dir().unwrap().join("target/debug/deckd.exe"), root.join("data"));
        let mut host = Host::new(root.clone(), String::new());
        host.spawn = Box::new(move |p, port| Ok(Box::new(browser.open(p, port)?) as Box<dyn Child>));
        let actions = vec!["a.b.c.sd.one".to_string()];
        let keys = [(KeyId { col: 0, row: 0 }, "page".to_string(), KeyDef { action: actions[0].clone(), param: Value::Null, title: String::new(), font: Value::Null, icons: vec![], double: None, long: None })];
        host.show(&actions, &keys, Instant::now());
        let since = Instant::now();
        let mut drawn = false;
        while !drawn && since.elapsed() < Duration::from_secs(40) {
            drawn = host.poll(Instant::now()).views.iter().any(|v| v.2.icon.is_some());
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(drawn, "{:?}", host.report());
    }

    #[test]
    #[ignore = "needs WebView2 and a built deckd.exe: cargo build && cargo test a_real_html_plugin -- --ignored"]
    fn a_real_html_plugin_connects_and_draws() {
        use crate::key::KeyId;
        use crate::plugins::host::Host;
        use crate::profile::KeyDef;
        use std::time::{Duration, Instant};
        let root = temp("browser-real");
        // One red and one green state; the page asks for the one it can: an alert or a new window would hang or show.
        let page = r#"<!doctype html><script>
            const q = new URLSearchParams(location.search);
            const ws = new WebSocket(`ws://${q.get("address")}:${q.get("port")}`);
            ws.onopen = () => ws.send(JSON.stringify({cmd: "connected", code: 0, uuid: "ID"}));
            ws.onmessage = async (e) => {
                const m = JSON.parse(e.data);
                if (m.cmd !== "add") return;
                alert("never seen");
                window.open("https://example.com");
                // A question nobody can see must be answered with no, not left open.
                const answer = await navigator.mediaDevices.getUserMedia({audio: true}).then(() => "yes", (no) => no.name);
                if (answer !== "NotAllowedError") return;
                const c = document.createElement("canvas"); c.width = c.height = 196;
                const g = c.getContext("2d"); g.fillStyle = "red"; g.fillRect(0, 0, 196, 196);
                ws.send(JSON.stringify({cmd: "state", uuid: "ID", param: {statelist: [{uuid: m.uuid, key: m.key, actionid: m.actionid, type: 1, data: c.toDataURL()}]}}));
            };
        </script>"#;
        let ids = ["a.b.c.a", "a.b.c.b"];
        for id in ids {
            plugin(&root, id, &page.replace("ID", id));
        }
        std::fs::write(root.join("state.json"), json!({"enabled": ids}).to_string()).unwrap();
        let exe = std::env::current_dir().unwrap().join("target/debug/deckd.exe");
        let mut browser = Browser::new(exe, root.join("data"));
        let mut host = Host::new(root.clone(), String::new());
        let helper = Rc::new(Cell::new(0));
        let seen = helper.clone();
        let origins = Rc::new(RefCell::new(Vec::<(String, String)>::new()));
        let opened = origins.clone();
        host.spawn = Box::new(move |p, port| {
            let tab = browser.open(p, port)?;
            seen.set(tab.pid());
            opened.borrow_mut().push((p.id.clone(), tab.web().unwrap().origin));
            Ok(Box::new(tab) as Box<dyn Child>)
        });
        let actions: Vec<String> = ids.iter().map(|id| format!("{id}.one")).collect();
        let keys: Vec<_> = actions.iter().enumerate().map(|(i, a)| (KeyId { col: i as u8, row: 0 }, "page".to_string(), KeyDef { action: a.clone(), param: Value::Null, title: String::new(), font: Value::Null, icons: vec![], double: None, long: None })).collect();
        host.show(&actions, &keys, Instant::now());
        let since = Instant::now();
        let mut drawn = std::collections::BTreeSet::new();
        while drawn.len() < 2 && since.elapsed() < Duration::from_secs(40) {
            drawn.extend(host.poll(Instant::now()).views.into_iter().map(|(_, action, _)| action));
            std::thread::sleep(Duration::from_millis(50));
        }
        let report = host.report();
        println!("{report:?} after {:?}", since.elapsed());
        assert_eq!(drawn.into_iter().collect::<Vec<_>>(), actions);
        assert!(report.iter().any(|r| r.1 == "browser" && r.2 > 20 << 20), "{report:?}");
        assert_eq!(report.iter().filter(|r| r.1 == "running").count(), 2);
        // Each plugin has its own cookies and storage.
        for id in ids {
            assert!(profile_dir(&root.join("data"), id).is_dir(), "{id}");
        }

        // The browser under a living helper dies: the helper has to go too, so that deckd starts afresh.
        let first = helper.get();
        let kill = format!("Get-CimInstance Win32_Process -Filter 'ParentProcessId={first}' | Where-Object Name -eq msedgewebview2.exe | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force }}");
        assert!(std::process::Command::new("powershell").args(["-NoProfile", "-Command", &kill]).status().unwrap().success());
        let since = Instant::now();
        while helper.get() == first && since.elapsed() < Duration::from_secs(40) {
            host.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_ne!(helper.get(), first, "a dead browser behind a living helper");
        // A page opened again keeps its origin, and with it what it stored.
        let since = Instant::now();
        while origins.borrow().len() < 4 && since.elapsed() < Duration::from_secs(40) {
            host.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut seen = origins.borrow().clone();
        assert!(seen.len() >= 4, "{seen:?}");
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), ids.len(), "{seen:?}");
    }
}
