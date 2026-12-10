//! `deckd --editor`: the window process. It shows the page the service serves on 127.0.0.1 and takes
//! its orders over stdin, so address and token never appear on a command line. It never opens deckd.log.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long "Saved" stays readable after the service asks the window to close.
const CLOSE_DELAY: Duration = Duration::from_millis(1500);
/// The web view's own folder (cache, cookies) is thrown away when it grows past this.
pub const DATA_LIMIT: u64 = 50 * 1024 * 1024;

/// Resource ID of deckd's logo in the exe (see build.rs).
const ICON: u16 = 1;

/// A closing window waits this long at most for the page to answer or to finish saving.
const CLOSE_LIMIT: Duration = Duration::from_secs(3);

#[derive(Debug, PartialEq)]
enum Close {
    Exit,
    /// Ask the page again shortly.
    Again,
    /// The page is asking the user about unsaved changes.
    Stay,
}

/// `answer`: what `window.__deckdClose()` last said (as JSON), None while there is nothing.
fn after_answer(answer: Option<&str>, waited: Duration) -> Close {
    match answer {
        Some("\"ask\"") => Close::Stay,
        Some("\"wait\"") | None if waited < CLOSE_LIMIT => Close::Again,
        _ => Close::Exit,
    }
}

/// WebView2 failure kinds after which the window can only show a dead page: the browser (0) or the
/// page's render process (1) ended. Others recover by themselves.
fn fatal(kind: i32) -> bool {
    kind == 0 || kind == 1
}

#[derive(Debug, PartialEq)]
pub enum Line {
    Url(String),
    /// To the front, on this view if one is named.
    Show(Option<&'static str>),
    Close,
    /// Not an order: the page's answer to "may the window close?".
    Answer(String),
    /// Not an order: the page says the user is done with it.
    Leave,
}

/// One order from the service; None = stdin ended, so the service is gone.
pub fn parse_line(line: Option<&str>) -> Option<Line> {
    let Some(line) = line else { return Some(Line::Close) };
    match line.trim() {
        "show" => Some(Line::Show(None)),
        "show keys" => Some(Line::Show(Some("keys"))),
        "show setup" => Some(Line::Show(Some("setup"))),
        "close" => Some(Line::Close),
        l => l.strip_prefix("url ").filter(|u| u.starts_with("http://127.0.0.1:")).map(|u| Line::Url(u.into())),
    }
}

#[derive(Debug, PartialEq)]
pub enum Nav {
    /// The local page.
    Inside,
    /// A web address: the user's browser.
    Browser,
    Block,
}

/// `origin` is `http://127.0.0.1:<port>`.
pub fn navigation(url: &str, origin: &str) -> Nav {
    if url.strip_prefix(origin).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')) {
        Nav::Inside
    } else if url.starts_with("https://") || url.starts_with("http://") {
        Nav::Browser
    } else {
        Nav::Block
    }
}

pub fn size(dir: &Path) -> u64 {
    std::fs::read_dir(dir).into_iter().flatten().flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => size(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

pub fn prune_data_dir(dir: &Path, max_bytes: u64) {
    if size(dir) > max_bytes {
        // Files a still-closing web view holds stay until the next start.
        let _ = std::fs::remove_dir_all(dir);
    }
}

fn stdin_line(input: &mut impl BufRead) -> Option<String> {
    let mut line = String::new();
    matches!(input.read_line(&mut line), Ok(n) if n > 0).then_some(line)
}

/// A crashed web view would stay as a blank window: end the process, the next "Set up …" starts a new one.
/// The plugin browser uses it too: deckd sees the helper end and starts a new one.
pub fn close_when_page_dies(view: &wry::WebView) -> anyhow::Result<()> {
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_PROCESS_FAILED_KIND;
    use wry::WebViewExtWindows;
    let handler = webview2_com::ProcessFailedEventHandler::create(Box::new(|_, args| {
        if let Some(args) = args {
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            unsafe { args.ProcessFailedKind(&mut kind)? };
            if fatal(kind.0) {
                std::process::exit(2);
            }
        }
        Ok(())
    }));
    let mut token = 0;
    unsafe { view.webview().add_ProcessFailed(&handler, &mut token)? };
    Ok(())
}

/// Page list, canvas and inspector side by side; smaller screens keep a rim and room for the taskbar.
fn window_size(screen: (f64, f64)) -> (f64, f64) {
    ((screen.0 * 0.95).min(1600.0).round(), (screen.1 * 0.9).min(1000.0).round())
}

/// Runs the window until it is closed. Exit code 2: no window or no WebView2, the service uses the browser.
pub fn run() -> ! {
    let code = open().map_or_else(|_| 2, |never| match never {});
    std::process::exit(code)
}

fn open() -> anyhow::Result<std::convert::Infallible> {
    use tao::event::{Event, StartCause, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use wry::{NewWindowResponse, WebContext, WebViewBuilder};

    let mut input = std::io::stdin().lock();
    let url = match stdin_line(&mut input).and_then(|l| parse_line(Some(&l))) {
        Some(Line::Url(u)) => u,
        _ => anyhow::bail!("expected the address first"),
    };
    drop(input);
    let origin: String = url.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
    let data = PathBuf::from(std::env::var("LOCALAPPDATA")?).join(r"deckd\webview");
    prune_data_dir(&data, DATA_LIMIT);

    let events = EventLoopBuilder::<Line>::with_user_event().build();
    use tao::platform::windows::{IconExtWindows, WindowBuilderExtWindows};
    let icon = |px| tao::window::Icon::from_resource(ICON, Some(tao::dpi::PhysicalSize::new(px, px))).ok();
    let screen = events.primary_monitor();
    let room = screen.as_ref().map_or((1920.0, 1080.0), |m| {
        let size = m.size().to_logical::<f64>(m.scale_factor());
        (size.width, size.height)
    });
    let size = window_size(room);
    // Hidden until the web view stands: without WebView2 no empty window flashes before the browser opens.
    let window = tao::window::WindowBuilder::new()
        .with_title("deckd")
        .with_inner_size(tao::dpi::LogicalSize::new(size.0, size.1))
        .with_visible(false)
        .with_window_icon(icon(32))
        .with_taskbar_icon(icon(256))
        .build(&events)?;
    // A window this large would hang off the screen at Windows' default place.
    if let Some(m) = screen {
        let (all, own) = (m.size(), window.outer_size());
        let middle = |all: u32, own: u32| all.saturating_sub(own) as i32 / 2;
        window.set_outer_position(tao::dpi::PhysicalPosition::new(m.position().x + middle(all.width, own.width), m.position().y + middle(all.height, own.height)));
    }
    let mut context = WebContext::new(Some(data));
    let from_page = events.create_proxy();
    let (inside, popup) = (origin.clone(), origin);
    let route = |url: &str, origin: &str| {
        let nav = navigation(url, origin);
        if nav == Nav::Browser {
            crate::setup::browser(url);
        }
        nav == Nav::Inside
    };
    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(&url)
        .with_ipc_handler(move |message| {
            if message.body() == "close" {
                let _ = from_page.send_event(Line::Leave);
            }
        })
        // InPrivate: neither the page's token nor a growing cache stays on disk.
        .with_incognito(true)
        .with_navigation_handler(move |u| route(&u, &inside))
        // Links with target=_blank: never a second web view window.
        .with_new_window_req_handler(move |u, _| {
            route(&u, &popup);
            NewWindowResponse::Deny
        })
        .build(&window)?;
    close_when_page_dies(&view)?;
    window.set_visible(true);

    let proxy = events.create_proxy();
    let ask = events.create_proxy();
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        loop {
            let line = stdin_line(&mut input);
            let ended = line.is_none();
            if let Some(order) = parse_line(line.as_deref()) {
                let _ = proxy.send_event(order);
            }
            if ended {
                return;
            }
        }
    });
    println!("ready");
    std::io::stdout().flush()?;

    let mut close_at: Option<Instant> = None;
    // Since when the page is being asked, and what it said last.
    let mut closing: Option<Instant> = None;
    let mut answer: Option<String> = None;
    let answers = ask;
    events.run(move |event, _, flow| {
        const LOOK: Duration = Duration::from_millis(100);
        match event {
            // Leaving a text field first, so what was typed counts; then the page is asked until it knows.
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                if closing.is_none() {
                    (closing, answer) = (Some(Instant::now()), None);
                    let _ = view.evaluate_script("document.activeElement?.blur()");
                }
            }
            Event::UserEvent(Line::Show(to)) => {
                if let Some(to) = to {
                    let _ = view.evaluate_script(&format!("document.activeElement?.blur(); location.hash='{to}'"));
                }
                window.set_minimized(false);
                window.set_focus();
            }
            // The service is done with the window (after "Done", or it quits): no question can be answered then.
            Event::UserEvent(Line::Close) => {
                close_at.get_or_insert_with(|| Instant::now() + CLOSE_DELAY);
            }
            Event::UserEvent(Line::Leave) => {
                *flow = ControlFlow::Exit;
                return;
            }
            Event::UserEvent(Line::Answer(a)) => answer = Some(a),
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                if close_at.is_some_and(|at| at <= Instant::now()) {
                    *flow = ControlFlow::Exit;
                    return;
                }
                if let Some(since) = closing {
                    match after_answer(answer.as_deref(), since.elapsed()) {
                        Close::Exit => {
                            *flow = ControlFlow::Exit;
                            return;
                        }
                        Close::Stay => closing = None,
                        Close::Again => {
                            answer = None;
                            let answers = answers.clone();
                            let _ = view.evaluate_script_with_callback("window.__deckdClose ? window.__deckdClose() : 'close'", move |a| {
                                let _ = answers.send_event(Line::Answer(a));
                            });
                        }
                    }
                }
            }
            _ => {}
        }
        let next = closing.map(|_| Instant::now() + LOOK);
        *flow = match next.into_iter().chain(close_at).min() {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        };
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_is_large_but_fits_the_screen() {
        assert_eq!(window_size((2560.0, 1440.0)), (1600.0, 1000.0));
        assert_eq!(window_size((1920.0, 1080.0)), (1600.0, 972.0));
        assert_eq!(window_size((1280.0, 720.0)), (1216.0, 648.0));
    }

    #[test]
    fn lines() {
        assert_eq!(parse_line(Some("url http://127.0.0.1:5/?t=a\r\n")), Some(Line::Url("http://127.0.0.1:5/?t=a".into())));
        assert_eq!(parse_line(Some("show\n")), Some(Line::Show(None)));
        assert_eq!(parse_line(Some("show keys\n")), Some(Line::Show(Some("keys"))));
        assert_eq!(parse_line(Some("show setup")), Some(Line::Show(Some("setup"))));
        assert_eq!(parse_line(Some("show x');alert(1)//")), None, "only the two views reach the page");
        assert_eq!(parse_line(Some("close")), Some(Line::Close));
        assert_eq!(parse_line(None), Some(Line::Close), "the service is gone");
        assert_eq!(parse_line(Some("rm -rf")), None);
        assert_eq!(parse_line(Some("url https://evil.example/")), None, "only the local server is shown");
    }

    #[test]
    fn navigation_rules() {
        let nav = |u: &str| navigation(u, "http://127.0.0.1:5");
        assert_eq!(nav("http://127.0.0.1:5/?t=a"), Nav::Inside);
        assert_eq!(nav("https://discord.com/developers/applications"), Nav::Browser);
        assert_eq!(nav("https://dev.twitch.tv/console/apps"), Nav::Browser);
        for other in ["http://127.0.0.1:6/", "http://127.0.0.1:55/", "http://127.0.0.1:5.evil.example/", "http://127.0.0.1:5@evil.example/"] {
            assert_ne!(nav(other), Nav::Inside, "{other}");
        }
        for bad in ["file:///c:/x", "javascript:alert(1)", "steam://run/1"] {
            assert_eq!(nav(bad), Nav::Block, "{bad}");
        }
    }

    #[test]
    fn the_logo_is_built_into_the_exe() {
        use tao::platform::windows::IconExtWindows;
        assert!(tao::window::Icon::from_resource(ICON, None).is_ok(), "no icon resource {ICON}");
    }

    #[test]
    fn only_a_dead_page_ends_the_window() {
        assert!(fatal(0), "browser process exited");
        assert!(fatal(1), "render process exited");
        assert!(!fatal(2), "unresponsive: it may come back");
        assert!(!fatal(6), "GPU process: WebView2 restarts it itself");
    }

    #[test]
    fn closing_follows_the_pages_answer() {
        let s = Duration::from_millis;
        // evaluate_script answers in JSON.
        assert_eq!(after_answer(Some("\"close\""), s(0)), Close::Exit, "nothing unsaved");
        assert_eq!(after_answer(Some("\"ask\""), s(0)), Close::Stay, "the page asks the user");
        assert_eq!(after_answer(Some("\"wait\""), s(100)), Close::Again, "a save is on its way");
        assert_eq!(after_answer(None, s(100)), Close::Again, "no answer yet");
        assert_eq!(after_answer(Some("null"), s(0)), Close::Exit, "a page without an editor");
        assert_eq!(after_answer(None, CLOSE_LIMIT), Close::Exit, "a dead page never keeps the window");
        assert_eq!(after_answer(Some("\"wait\""), CLOSE_LIMIT), Close::Exit);
    }

    #[test]
    fn data_dir_is_pruned_over_the_limit() {
        let d = crate::profile::testutil::temp("webview");
        std::fs::create_dir_all(d.join("a/b")).unwrap();
        std::fs::write(d.join("a/b/f"), [0u8; 2048]).unwrap();
        prune_data_dir(&d, 4096);
        assert!(d.join("a/b/f").exists());
        prune_data_dir(&d, 1024);
        assert!(!d.exists());
        prune_data_dir(&d, 1024);
    }
}
