//! `deckd --editor`: the window process. It shows the page the service serves on 127.0.0.1 and takes
//! its orders over stdin, so address and token never appear on a command line. It never opens deckd.log.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long "Saved" stays readable after the service asks the window to close.
const CLOSE_DELAY: Duration = Duration::from_millis(1500);
/// The web view's own folder (cache, cookies) is thrown away when it grows past this.
const DATA_LIMIT: u64 = 50 * 1024 * 1024;

#[derive(Debug, PartialEq)]
pub enum Line {
    Url(String),
    Show,
    Close,
}

/// One order from the service; None = stdin ended, so the service is gone.
pub fn parse_line(line: Option<&str>) -> Option<Line> {
    let Some(line) = line else { return Some(Line::Close) };
    match line.trim() {
        "show" => Some(Line::Show),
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

fn size(dir: &Path) -> u64 {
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
    let window = tao::window::WindowBuilder::new()
        .with_title("deckd")
        .with_inner_size(tao::dpi::LogicalSize::new(900.0, 800.0))
        .build(&events)?;
    let mut context = WebContext::new(Some(data));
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
        .with_navigation_handler(move |u| route(&u, &inside))
        // Links with target=_blank: never a second web view window.
        .with_new_window_req_handler(move |u, _| {
            route(&u, &popup);
            NewWindowResponse::Deny
        })
        .build(&window)?;

    let proxy = events.create_proxy();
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
    events.run(move |event, _, flow| {
        let _alive = &view;
        *flow = close_at.map_or(ControlFlow::Wait, ControlFlow::WaitUntil);
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *flow = ControlFlow::Exit,
            Event::UserEvent(Line::Show) => {
                window.set_minimized(false);
                window.set_focus();
            }
            Event::UserEvent(Line::Close) => {
                let at = *close_at.get_or_insert_with(|| Instant::now() + CLOSE_DELAY);
                *flow = ControlFlow::WaitUntil(at);
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => *flow = ControlFlow::Exit,
            _ => {}
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines() {
        assert_eq!(parse_line(Some("url http://127.0.0.1:5/?t=a\r\n")), Some(Line::Url("http://127.0.0.1:5/?t=a".into())));
        assert_eq!(parse_line(Some("show\n")), Some(Line::Show));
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
