//! The service's side of the window process: start it once, bring it to the front, notice when it is gone.

use std::io::{BufRead, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Duration;

/// A running window process (faked in tests).
pub trait Proc: Send {
    /// One order line; false when the process no longer takes it.
    fn send(&mut self, line: &str) -> bool;
    /// Waits until the window says it is up.
    fn ready(&mut self, wait: Duration) -> bool;
    fn exited(&mut self) -> bool;
    fn kill(&mut self);
}

#[derive(Default)]
pub struct Window {
    open: Option<(Box<dyn Proc>, String)>,
    /// Address the window failed to start for: asking again would only wait again.
    failed: Option<String>,
    /// Counts started processes, so each one gets its own watcher.
    generation: u32,
}

impl Window {
    pub const fn new() -> Self {
        Window { open: None, failed: None, generation: 0 }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn generation(&self) -> u32 {
        self.generation
    }

    /// Shows `view` of the page at `url` in the window: the living one, else a new one. False: no window, use
    /// the browser.
    pub fn show(&mut self, url: &str, view: &str, spawn: &dyn Fn() -> std::io::Result<Box<dyn Proc>>, wait: Duration) -> bool {
        if let Some((p, shown)) = &mut self.open {
            if shown == url && !p.exited() && p.send(&format!("show {view}")) {
                return true;
            }
        }
        // Dead, or showing the address of a server that no longer exists: gone at once, never two windows.
        if let Some((mut p, _)) = self.open.take() {
            p.kill();
            tracing::info!("setup window closed");
        }
        if self.failed.as_deref() == Some(url) {
            return false;
        }
        let mut p = match spawn() {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!("setup window failed, using the browser: {e}");
                self.failed = Some(url.to_string());
                return false;
            }
        };
        if !(p.send(&format!("url {url}#{view}")) && p.ready(wait)) {
            p.kill();
            tracing::warn!("setup window failed, using the browser (WebView2 missing or broken?)");
            self.failed = Some(url.to_string());
            return false;
        }
        tracing::info!("setup window opened");
        self.open = Some((p, url.to_string()));
        self.generation += 1;
        true
    }

    /// True once after the window process ended.
    pub fn gone(&mut self) -> bool {
        let ended = self.open.as_mut().is_some_and(|(p, _)| p.exited());
        if ended {
            self.open = None;
            tracing::info!("setup window closed");
        }
        ended
    }

    /// Asks the window to close and lets go of it.
    pub fn close(&mut self) {
        if let Some((mut p, _)) = self.open.take() {
            if !p.exited() {
                p.send("close");
            }
            tracing::info!("setup window closed");
        }
    }
}

struct Process {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: Option<ChildStdout>,
}

/// Starts `deckd --editor` from this exe.
pub fn spawn() -> std::io::Result<Box<dyn Proc>> {
    let mut child = Command::new(std::env::current_exe()?).arg("--editor").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
    allow_foreground(&child);
    Ok(Box::new(Process { child, stdin, stdout }))
}

/// Only the process that got the click may bring a window to the front; hand that right on.
fn allow_foreground(child: &Child) {
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(child.id()) };
}

impl Proc for Process {
    fn send(&mut self, line: &str) -> bool {
        if line.starts_with("show") {
            allow_foreground(&self.child);
        }
        self.stdin.as_mut().is_some_and(|s| writeln!(s, "{line}").and_then(|_| s.flush()).is_ok())
    }

    fn ready(&mut self, wait: Duration) -> bool {
        let Some(out) = self.stdout.take() else { return false };
        let (tx, rx) = std::sync::mpsc::channel();
        // A pipe read has no timeout of its own; the thread ends with the process (kill closes the pipe).
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = std::io::BufReader::new(out).read_line(&mut line);
            let _ = tx.send(line.trim() == "ready");
        });
        rx.recv_timeout(wait).unwrap_or(false)
    }

    fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct State {
        spawns: u32,
        lines: Vec<String>,
        never_ready: bool,
        exited: bool,
        killed: u32,
    }

    struct Fake(Arc<Mutex<State>>);
    impl Proc for Fake {
        fn send(&mut self, line: &str) -> bool {
            self.0.lock().unwrap().lines.push(line.into());
            true
        }
        fn ready(&mut self, _wait: Duration) -> bool {
            !self.0.lock().unwrap().never_ready
        }
        fn exited(&mut self) -> bool {
            self.0.lock().unwrap().exited
        }
        fn kill(&mut self) {
            self.0.lock().unwrap().killed += 1;
        }
    }

    fn show(w: &mut Window, s: &Arc<Mutex<State>>, url: &str) -> bool {
        let spawn = || -> std::io::Result<Box<dyn Proc>> {
            s.lock().unwrap().spawns += 1;
            Ok(Box::new(Fake(s.clone())))
        };
        w.show(url, "keys", &spawn, Duration::from_millis(1))
    }

    #[test]
    fn first_show_spawns_and_sends_url() {
        let (mut w, s) = (Window::new(), Arc::default());
        assert!(show(&mut w, &s, "http://x"));
        assert_eq!(s.lock().unwrap().lines, ["url http://x#keys"]);
        assert_eq!(w.generation(), 1);
    }

    #[test]
    fn second_show_reuses_the_window() {
        let (mut w, s) = (Window::new(), Arc::default());
        show(&mut w, &s, "http://x");
        assert!(show(&mut w, &s, "http://x"));
        let s = s.lock().unwrap();
        assert_eq!((s.spawns, s.lines.last().unwrap().as_str()), (1, "show keys"));
    }

    #[test]
    fn a_new_server_address_gets_a_new_window() {
        let (mut w, s) = (Window::new(), Arc::default());
        show(&mut w, &s, "http://x");
        show(&mut w, &s, "http://y");
        let s = s.lock().unwrap();
        assert_eq!((s.spawns, s.killed), (2, 1), "the stale one goes at once: never two windows");
        assert_eq!(s.lines, ["url http://x#keys", "url http://y#keys"]);
    }

    #[test]
    fn not_ready_means_false_and_killed() {
        let (mut w, s): (Window, Arc<Mutex<State>>) = (Window::new(), Arc::default());
        s.lock().unwrap().never_ready = true;
        assert!(!show(&mut w, &s, "http://x"));
        assert_eq!(s.lock().unwrap().killed, 1);
        assert!(!w.is_open());
        // A click that waited behind the failed start goes straight to the browser.
        assert!(!show(&mut w, &s, "http://x"));
        assert_eq!(s.lock().unwrap().spawns, 1);
        // A new server (new address) is a new chance.
        show(&mut w, &s, "http://y");
        assert_eq!(s.lock().unwrap().spawns, 2);
    }

    #[test]
    fn spawn_error_means_false() {
        let mut w = Window::new();
        assert!(!w.show("http://x", "keys", &|| Err(std::io::Error::other("no")), Duration::ZERO));
    }

    #[test]
    fn dead_window_is_replaced() {
        let (mut w, s): (Window, Arc<Mutex<State>>) = (Window::new(), Arc::default());
        show(&mut w, &s, "http://x");
        assert!(!w.gone());
        s.lock().unwrap().exited = true;
        assert!(w.gone(), "once");
        assert!(!w.gone());
        s.lock().unwrap().exited = false;
        show(&mut w, &s, "http://x");
        assert_eq!(s.lock().unwrap().spawns, 2);
    }

    #[derive(Clone, Default)]
    struct Buf(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn every_opened_window_is_logged_closed_once() {
        let buf = Buf::default();
        let b2 = buf.clone();
        let sub = tracing_subscriber::fmt().with_writer(move || b2.clone()).with_ansi(false).finish();
        // With only one dispatcher alive, a parallel test without one can cache "never" for these lines.
        let _second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
        tracing::subscriber::with_default(sub, || {
            let (mut w, s): (Window, Arc<Mutex<State>>) = (Window::new(), Arc::default());
            show(&mut w, &s, "http://x");
            show(&mut w, &s, "http://y"); // replaced
            w.close(); // "Done"
            w.close();
            show(&mut w, &s, "http://y");
            s.lock().unwrap().exited = true; // closed by the user
            w.gone();
            w.gone();
        });
        let log = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
        assert_eq!((log.matches("setup window opened").count(), log.matches("setup window closed").count()), (3, 3), "{log}");
        assert!(!log.contains("http://"), "the address carries the token: {log}");
    }

    #[test]
    fn close_sends_close_and_forgets() {
        let (mut w, s) = (Window::new(), Arc::default());
        show(&mut w, &s, "http://x");
        w.close();
        assert_eq!(s.lock().unwrap().lines.last().unwrap(), "close");
        assert!(!w.is_open() && !w.gone());
    }
}
