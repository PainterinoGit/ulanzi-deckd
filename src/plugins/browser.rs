//! The shared browser of HTML plugins: a helper process (`deckd --plugin-browser`) with one hidden view per plugin.
//! It starts with the first tab and ends with the last. deckd tells it over stdin, one JSON line each:
//! `{"open": id, "url": address}` or `{"close": id}`; the end of the input ends it.
use super::host::Child;
use super::pages::PageServer;
use super::process::Process;
use super::server::Web;
use super::Plugin;
use crate::window::{close_when_page_dies, prune_data_dir, DATA_LIMIT};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{BasicAuthenticationRequestedEventHandler, ClientCertificateRequestedEventHandler, LaunchingExternalUriSchemeEventHandler};
use webview_core::Interface;

pub const OPTION: &str = "--plugin-browser";
/// wry's own list plus: no graphics process work, and pages nobody sees keep their timers.
const LEAN: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --disable-gpu --disable-background-timer-throttling --disable-renderer-backgrounding --renderer-process-limit=1";

/// The helper process (faked in tests).
pub trait Helping {
    fn send(&mut self, line: &str);
    fn exited(&mut self) -> bool;
    fn pid(&self) -> u32;
    /// Private bytes of it and the browser processes under it.
    fn memory(&self) -> u64;
    /// Tells whether a process is one of them.
    fn member(&self) -> Arc<dyn Fn(u32) -> bool + Send + Sync>;
}

type Shared = Rc<RefCell<Box<dyn Helping>>>;

pub struct Browser {
    start: Box<dyn FnMut() -> anyhow::Result<Box<dyn Helping>>>,
    /// Held by the tabs: the last one to go ends the process.
    running: Weak<RefCell<Box<dyn Helping>>>,
}

/// One plugin's page in the helper.
pub struct Tab {
    id: String,
    helper: Shared,
    pages: PageServer,
}

impl Browser {
    pub fn with(start: impl FnMut() -> anyhow::Result<Box<dyn Helping>> + 'static) -> Browser {
        Browser { start: Box::new(start), running: Weak::new() }
    }

    /// Runs `exe --plugin-browser <data>`.
    pub fn new(exe: PathBuf, data: PathBuf) -> Browser {
        Browser::with(move || {
            // Every start has a new origin, so what pages stored piles up.
            prune_data_dir(&data, DATA_LIMIT);
            anyhow::ensure!(wry::webview_version().is_ok(), "the WebView2 runtime is missing");
            let mut command = std::process::Command::new(&exe);
            command.arg(OPTION).arg(&data).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            let mut process = Process::command(command)?;
            let stdin = process.take_stdin().ok_or_else(|| anyhow::anyhow!("no pipe to the plugin browser"))?;
            Ok(Box::new(Real { process, stdin }) as Box<dyn Helping>)
        })
    }

    pub fn open(&mut self, plugin: &Plugin, port: u16) -> anyhow::Result<Tab> {
        let name = plugin.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let pages = PageServer::run(&plugin.dir, name.strip_suffix(".ulanziPlugin").unwrap_or(&name))?;
        let relative = plugin.code.strip_prefix(&plugin.dir)?.to_string_lossy().into_owned();
        let url = pages.url(&relative, &[("address", "127.0.0.1"), ("port", &port.to_string()), ("language", "de")])
            .ok_or_else(|| anyhow::anyhow!("the plugin's page is missing"))?;
        let helper = match self.running.upgrade().filter(|h| !h.borrow_mut().exited()) {
            Some(helper) => helper,
            None => {
                let helper: Shared = Rc::new(RefCell::new((self.start)()?));
                self.running = Rc::downgrade(&helper);
                helper
            }
        };
        helper.borrow_mut().send(&json!({"open": plugin.id, "url": url}).to_string());
        Ok(Tab { id: plugin.id.clone(), helper, pages })
    }
}

impl Child for Tab {
    fn pid(&self) -> u32 {
        self.helper.borrow().pid()
    }
    fn exited(&mut self) -> bool {
        self.helper.borrow_mut().exited()
    }
    fn web(&self) -> Option<Web> {
        Some(Web { origin: self.pages.origin(), member: self.helper.borrow().member() })
    }
    fn shared_memory(&self) -> Option<u64> {
        Some(self.helper.borrow().memory())
    }
}

impl Drop for Tab {
    fn drop(&mut self) {
        self.helper.borrow_mut().send(&json!({"close": self.id}).to_string());
    }
}

struct Real {
    process: Process,
    stdin: std::process::ChildStdin,
}

impl Helping for Real {
    fn send(&mut self, line: &str) {
        // A helper that no longer takes orders has ended, and `exited` says so.
        let _ = writeln!(self.stdin, "{line}").and_then(|_| self.stdin.flush());
    }
    fn exited(&mut self) -> bool {
        self.process.exited()
    }
    fn pid(&self) -> u32 {
        self.process.pid()
    }
    fn memory(&self) -> u64 {
        self.process.memory()
    }
    fn member(&self) -> Arc<dyn Fn(u32) -> bool + Send + Sync> {
        self.process.member()
    }
}

/// The helper process itself: hidden views, no log, ends with its input.
pub fn run(data: &str) -> ! {
    use tao::event::Event;
    use tao::event_loop::{ControlFlow, EventLoopBuilder};

    let events = EventLoopBuilder::<Option<String>>::with_user_event().build();
    let Ok(window) = tao::window::WindowBuilder::new().with_visible(false).build(&events) else { std::process::exit(1) };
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
                    match view(&window, &mut context, url) {
                        Ok(v) => {
                            views.insert(id.to_string(), v);
                        }
                        // deckd sees the end, waits a little and tries again.
                        Err(_) => std::process::exit(1),
                    }
                }
            }
            Event::UserEvent(None) => *flow = ControlFlow::Exit,
            _ => {}
        }
    })
}

/// A hidden view that stays on its own origin and never puts anything on the screen.
fn view(window: &tao::window::Window, context: &mut wry::WebContext, url: &str) -> anyhow::Result<wry::WebView> {
    use wry::{WebViewBuilderExtWindows, WebViewExtWindows};
    let origin = url.splitn(4, '/').take(3).collect::<Vec<_>>().join("/") + "/";
    let view = wry::WebViewBuilder::new_with_web_context(context)
        .with_additional_browser_args(LEAN)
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
        assert!(url.starts_with(&web.origin) && url.ends_with("/a.b.c.a.ulanziPlugin/plugin/app.html?address=127.0.0.1&port=5&language=de"), "{url}");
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

    #[test]
    fn a_grown_browser_profile_is_cleared_before_the_next_start() {
        let root = temp("browser-prune");
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::File::create(data.join("big")).unwrap().set_len(DATA_LIMIT + 1).unwrap();
        let plugin = plugin(&root, "a.b.c.a", "");
        assert!(Browser::new(root.join("no-such.exe"), data.clone()).open(&plugin, 5).is_err());
        assert!(!data.exists());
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
        host.spawn = Box::new(move |p, port| {
            let tab = browser.open(p, port)?;
            seen.set(tab.pid());
            Ok(Box::new(tab) as Box<dyn Child>)
        });
        let actions: Vec<String> = ids.iter().map(|id| format!("{id}.one")).collect();
        let keys: Vec<_> = actions.iter().enumerate().map(|(i, a)| (KeyId { col: i as u8, row: 0 }, "page".to_string(), KeyDef { action: a.clone(), param: Value::Null, title: String::new(), font: Value::Null, icons: vec![] })).collect();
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
    }
}
