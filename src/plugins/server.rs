//! The loopback WebSocket server plugins connect to. The SDK has no authentication: plugins deckd started
//! are let in by the process behind the connection (no web origin), one connection each; of web pages only
//! the one settings page deckd opened, by its origin and key, and the run pages of HTML plugins, each by its
//! secret origin and only from the browser deckd started.
use super::proto::{self, Ctx, Msg};
use std::collections::HashMap;
use std::net::{SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use windows_sys::Win32::NetworkManagement::IpHelper::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};

const MESSAGE_MAX: usize = 2 << 20;
const CONNECTIONS: usize = 48;
/// Of one process: its plugin and one attempt to come back.
const PER_PROCESS: usize = 2;
/// Messages not yet fetched: with MESSAGE_MAX this bounds the memory while nobody fetches (deck unplugged).
const QUEUE: usize = 32;
const HELLO: Duration = Duration::from_secs(5);
/// How often a connection looks for something to send.
const TURN: Duration = Duration::from_millis(15);

/// `http://<32 random hex digits>.localhost:<port>`: ports are public to every local program, so the host
/// name is the secret that proves a connection comes from the page deckd opened.
fn secret_origin(origin: &str) -> bool {
    let name = origin.strip_prefix("http://").and_then(|o| o.split_once(".localhost:"));
    name.is_some_and(|(name, port)| name.len() == 32 && name.bytes().all(|b| b.is_ascii_hexdigit()) && port.parse::<u16>().is_ok())
}

/// The settings page that may connect: one at a time, from one web origin, for one key.
#[derive(Debug, Clone)]
pub struct Page {
    pub origin: String,
    pub ctx: Ctx,
}

/// Who a message came from.
#[derive(Debug, Clone, PartialEq)]
pub enum From {
    Plugin(String),
    Page,
}

/// A plugin that is a web page: where it is served from, and which processes are the browser showing it.
#[derive(Clone)]
pub struct Web {
    pub origin: String,
    pub member: Arc<dyn Fn(u32) -> bool + Send + Sync>,
}

impl Web {
    fn is(&self, origin: &[u8], pid: u32) -> bool {
        self.origin.as_bytes() == origin && (self.member)(pid)
    }
}

/// An expected plugin: its process or web page and, once connected, the way to it. Dropping the sender ends that
/// connection.
struct Slot {
    /// 0 for a web plugin.
    pid: u32,
    web: Option<Web>,
    link: Option<(usize, Sender<String>)>,
}
type Plugins = HashMap<String, Slot>;

struct PageSlot {
    page: Page,
    /// The connection that last got in; stays after it ends, so that its last words still count.
    serial: Option<usize>,
    link: Option<(usize, Sender<String>)>,
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    /// Process of every open connection.
    open: Mutex<Vec<u32>>,
    serial: AtomicUsize,
    plugins: Mutex<Plugins>,
    page: Mutex<Option<PageSlot>>,
    /// Origins of web pages that connected and have not said who they are.
    quiet: Mutex<Vec<Vec<u8>>>,
    /// Per plugin, the last thing it logged without registering. Outlives its restarts.
    said: Mutex<HashMap<String, String>>,
}

impl Shared {
    fn open(&self) -> MutexGuard<'_, Vec<u32>> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn page(&self) -> MutexGuard<'_, Option<PageSlot>> {
        self.page.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn plugins(&self) -> MutexGuard<'_, Plugins> {
        self.plugins.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether this is news: a plugin restarted over and over says the same every time.
    fn note(&self, id: &str, text: &str) -> bool {
        let mut said = self.said.lock().unwrap_or_else(|e| e.into_inner());
        said.insert(id.to_string(), text.to_string()).as_deref() != Some(text)
    }

    fn quiet(&self) -> MutexGuard<'_, Vec<Vec<u8>>> {
        self.quiet.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// One of the few connections a page may hold before saying hello: all pages share one process, so without
/// this one page could take every place.
struct Quiet<'a>(&'a Shared, Vec<u8>);

impl<'a> Quiet<'a> {
    fn take(shared: &'a Shared, origin: &[u8]) -> Option<Quiet<'a>> {
        let mut quiet = shared.quiet();
        if quiet.iter().filter(|o| *o == origin).count() >= PER_PROCESS {
            return None;
        }
        quiet.push(origin.to_vec());
        Some(Quiet(shared, origin.to_vec()))
    }
}

impl Drop for Quiet<'_> {
    fn drop(&mut self) {
        let mut quiet = self.0.quiet();
        if let Some(i) = quiet.iter().position(|o| *o == self.1) {
            quiet.swap_remove(i);
        }
    }
}

pub struct Server {
    port: u16,
    shared: Arc<Shared>,
    /// Bounded: a flooding plugin waits instead of filling memory.
    incoming: Option<Receiver<(From, usize, Msg)>>,
    accept: Option<std::thread::JoinHandle<()>>,
}

impl Server {
    pub fn start() -> std::io::Result<Server> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Shared::default());
        let (tx, rx) = std::sync::mpsc::sync_channel(QUEUE);
        let s = shared.clone();
        let accept = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if s.stop.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(stream) = stream else { continue };
                // Only processes deckd started get as far as a thread, and while a settings page is open
                // whoever sends its origin: others cannot occupy anything.
                let pid = stream.peer_addr().ok().zip(stream.local_addr().ok()).and_then(|(peer, local)| owner(peer, local));
                let plugin = pid.is_some_and(|pid| s.plugins().values().any(|slot| slot.web.is_none() && slot.pid == pid));
                // One browser process makes the connections of all web plugins.
                let pages = pid.map_or(0, |pid| s.plugins().values().filter(|slot| slot.web.as_ref().is_some_and(|w| (w.member)(pid))).count());
                if !plugin && pages == 0 && s.page().is_none() {
                    continue;
                }
                let pid = pid.unwrap_or(0);
                {
                    let mut open = s.open();
                    if open.len() >= CONNECTIONS || open.iter().filter(|p| **p == pid).count() >= PER_PROCESS * pages.max(1) {
                        continue;
                    }
                    open.push(pid);
                }
                let (s, tx) = (s.clone(), tx.clone());
                std::thread::spawn(move || {
                    connection(stream, pid, &s, &tx);
                    let mut open = s.open();
                    if let Some(i) = open.iter().position(|p| *p == pid) {
                        open.swap_remove(i);
                    }
                });
            }
        });
        Ok(Server { port, shared, incoming: Some(rx), accept: Some(accept) })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Lets the plugin process `pid` connect as `id`.
    pub fn allow(&self, id: &str, pid: u32) {
        self.shared.plugins().insert(id.to_string(), Slot { pid, web: None, link: None });
    }

    /// Lets the web page of plugin `id` connect.
    pub fn allow_web(&self, id: &str, web: Web) {
        let web = secret_origin(&web.origin).then_some(web);
        if web.is_some() {
            self.shared.plugins().insert(id.to_string(), Slot { pid: 0, web, link: None });
        }
    }

    /// Lets one settings page connect; an earlier one is cut off.
    pub fn open_page(&self, page: Page) {
        *self.shared.page() = secret_origin(&page.origin).then_some(PageSlot { page, serial: None, link: None });
    }

    pub fn close_page(&self) {
        *self.shared.page() = None;
    }

    pub fn send_page(&self, message: String) {
        if let Some(PageSlot { link: Some((_, to)), .. }) = self.shared.page().as_ref() {
            let _ = to.send(message);
        }
    }

    pub fn forget(&self, id: &str) {
        self.shared.plugins().remove(id);
    }

    pub fn send(&self, id: &str, message: String) {
        if let Some(Slot { link: Some((_, to)), .. }) = self.shared.plugins().get(id) {
            let _ = to.send(message);
        }
    }

    /// Messages since the last call, non-blocking.
    pub fn poll(&self) -> Vec<(From, Msg)> {
        let current = self.shared.page().as_ref().and_then(|p| p.serial);
        // What an earlier page still had on its way would hit the key of this one.
        let counts = |(from, serial, msg): (From, usize, Msg)| (from != From::Page || Some(serial) == current).then_some((from, msg));
        self.incoming.iter().flat_map(|r| r.try_iter().take(1000)).filter_map(counts).collect()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.plugins().clear();
        self.close_page();
        // Frees a connection thread that waits for room.
        self.incoming = None;
        // Wakes the accept call.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(t) = self.accept.take() {
            let _ = t.join();
        }
    }
}

// The signature is tungstenite's.
#[allow(clippy::result_large_err)]
fn refuse() -> Result<Response, ErrorResponse> {
    let mut refused = ErrorResponse::new(None);
    *refused.status_mut() = tungstenite::http::StatusCode::FORBIDDEN;
    Err(refused)
}

/// The one established connection from `peer` to `server`: addresses and ports must all match.
fn pick(rows: &[MIB_TCPROW_OWNER_PID], peer: SocketAddrV4, server: SocketAddrV4) -> Option<u32> {
    let is = |addr: u32, port: u32, want: SocketAddrV4| addr.to_ne_bytes() == want.ip().octets() && u16::from_be(port as u16) == want.port();
    let mut hits = rows.iter().filter(|r| r.dwState == MIB_TCP_STATE_ESTAB as u32 && is(r.dwLocalAddr, r.dwLocalPort, peer) && is(r.dwRemoteAddr, r.dwRemotePort, server));
    let first = hits.next()?;
    hits.next().is_none().then_some(first.dwOwningPid)
}

/// The process holding the other end of a loopback connection to `server_port`.
fn owner(peer: SocketAddr, server: SocketAddr) -> Option<u32> {
    let (SocketAddr::V4(peer), SocketAddr::V4(server)) = (peer, server) else { return None };
    let mut size = 0u32;
    let mut table: Vec<u32> = Vec::new();
    // The table may grow between asking for its size and reading it.
    for _ in 0..5 {
        let into = if table.is_empty() { std::ptr::null_mut() } else { table.as_mut_ptr() as _ };
        // 2 = AF_INET
        match unsafe { GetExtendedTcpTable(into, &mut size, 0, 2, TCP_TABLE_OWNER_PID_CONNECTIONS, 0) } {
            0 if !table.is_empty() => {
                let all = table.as_ptr() as *const MIB_TCPTABLE_OWNER_PID;
                let rows = unsafe { std::slice::from_raw_parts((*all).table.as_ptr(), (*all).dwNumEntries as usize) };
                return pick(rows, peer, server);
            }
            // ERROR_INSUFFICIENT_BUFFER
            122 => table = vec![0u32; size as usize / 4 + 64],
            _ => return None,
        }
        size = (table.len() * 4) as u32;
    }
    None
}

/// Without a web origin it is a plugin, known by its process; with one it is the settings page.
fn connection(stream: TcpStream, pid: u32, shared: &Shared, incoming: &SyncSender<(From, usize, Msg)>) {
    let _ = stream.set_read_timeout(Some(HELLO));
    let _ = stream.set_write_timeout(Some(HELLO));
    let config = tungstenite::protocol::WebSocketConfig::default().max_message_size(Some(MESSAGE_MAX)).max_frame_size(Some(MESSAGE_MAX));
    let web = std::cell::Cell::new(false);
    // The origin of a web plugin's page.
    let hosted = std::cell::RefCell::new(None::<Vec<u8>>);
    let quiet = std::cell::RefCell::new(None);
    // The plugin it should be; looked up now, as one that ends is forgotten before its connection is read out.
    let who = std::cell::RefCell::new(None::<String>);
    #[allow(clippy::result_large_err)]
    let gate = |request: &Request, response: Response| {
        let welcome = match request.headers().get("origin") {
            None => {
                *who.borrow_mut() = shared.plugins().iter().find(|(_, slot)| slot.web.is_none() && slot.pid == pid).map(|(id, _)| id.clone());
                who.borrow().is_some()
            }
            Some(o) if shared.plugins().values().any(|slot| slot.web.as_ref().is_some_and(|w| w.is(o.as_bytes(), pid))) => {
                *who.borrow_mut() = shared.plugins().iter().find(|(_, slot)| slot.web.as_ref().is_some_and(|w| w.is(o.as_bytes(), pid))).map(|(id, _)| id.clone());
                *hosted.borrow_mut() = Some(o.as_bytes().to_vec());
                *quiet.borrow_mut() = Quiet::take(shared, o.as_bytes());
                quiet.borrow().is_some()
            }
            Some(o) => {
                web.set(true);
                shared.page().as_ref().is_some_and(|p| o.as_bytes() == p.page.origin.as_bytes())
            }
        };
        if welcome { Ok(response) } else { refuse() }
    };
    let Ok(mut ws) = tungstenite::accept_hdr_with_config(stream, gate, Some(config)) else { return };
    let since = Instant::now();
    // Often why the plugin cannot work; passed on once it has a name. Only the first.
    let mut early = None;
    let hello = loop {
        if since.elapsed() > HELLO || shared.stop.load(Ordering::SeqCst) {
            break None;
        }
        // Not zero: that is an error, and the old timeout would stay.
        let _ = ws.get_mut().set_read_timeout(Some(HELLO.saturating_sub(since.elapsed()).max(TURN)));
        match ws.read() {
            Ok(m) => match m.to_text().ok().and_then(|t| Some((proto::parse(t)?, proto::context(t)?))) {
                Some((Msg::Connected { uuid }, key)) => break Some((uuid, key)),
                Some((log @ Msg::Log { .. }, _)) => {
                    early.get_or_insert(log);
                }
                _ if m.is_ping() || m.is_pong() => {}
                _ => break None,
            },
            Err(_) => break None,
        }
    };
    let Some((uuid, key)) = hello else {
        if let (Some(id), Some(Msg::Log { text })) = (who.take(), early) {
            let text: String = text.chars().take(200).collect();
            if shared.note(&id, &text) {
                tracing::warn!("plugin {id} did not register; it said: {text}");
            }
        }
        return;
    };
    drop(quiet.take());
    let (to, outgoing) = std::sync::mpsc::channel();
    let serial = shared.serial.fetch_add(1, Ordering::SeqCst);
    let from = match web.get() {
        false => match shared.plugins().get_mut(&uuid) {
            Some(slot) if slot.link.is_none() && match &*hosted.borrow() {
                None => slot.web.is_none() && slot.pid == pid,
                Some(o) => slot.web.as_ref().is_some_and(|w| w.is(o, pid)),
            } => {
                slot.link = Some((serial, to));
                From::Plugin(uuid.clone())
            }
            _ => return,
        },
        true => match shared.page().as_mut() {
            // An Elgato page names only its key's context.
            Some(slot) if (!key.action.is_empty() || (key.key.is_empty() && !key.actionid.is_empty() && uuid == key.actionid)) && key.fits(&slot.page.ctx) && slot.link.is_none() => {
                slot.link = Some((serial, to));
                slot.serial = Some(serial);
                From::Page
            }
            _ => return,
        },
    };
    if incoming.send((from.clone(), serial, Msg::Connected { uuid: uuid.clone() })).is_ok()
        && early.is_none_or(|log| incoming.send((from.clone(), serial, log)).is_ok())
    {
        let _ = ws.get_mut().set_read_timeout(Some(TURN));
        exchange(&mut ws, &from, serial, &outgoing, incoming);
    }
    let mine = |link: &Option<(usize, Sender<String>)>| link.as_ref().is_some_and(|(s, _)| *s == serial);
    match &from {
        From::Plugin(id) => {
            if let Some(slot) = shared.plugins().get_mut(id)
                && mine(&slot.link) {
                    slot.link = None;
                }
        }
        From::Page => {
            if let Some(slot) = shared.page().as_mut()
                && mine(&slot.link) {
                    slot.link = None;
                }
        }
    }
}

fn exchange(ws: &mut tungstenite::WebSocket<TcpStream>, from: &From, serial: usize, outgoing: &Receiver<String>, incoming: &SyncSender<(From, usize, Msg)>) {
    use std::io::ErrorKind::{TimedOut, WouldBlock};
    loop {
        loop {
            match outgoing.try_recv() {
                Ok(m) => {
                    if ws.send(tungstenite::Message::text(m)).is_err() {
                        return;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        match ws.read() {
            Ok(m) => {
                if let Some(msg) = m.to_text().ok().and_then(proto::parse)
                    && incoming.send((from.clone(), serial, msg)).is_err() {
                        return;
                    }
            }
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), WouldBlock | TimedOut) => {}
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;
    use tungstenite::client::IntoClientRequest;
    use tungstenite::Message;

    type Client = tungstenite::WebSocket<TcpStream>;
    const ID: &str = "a.b.c.d";

    /// A server expecting `ID` from this test process.
    fn server() -> Server {
        let s = Server::start().unwrap();
        s.allow(ID, std::process::id());
        s
    }

    fn connect(port: u16, origin: Option<&str>) -> Option<Client> {
        let tcp = TcpStream::connect(("127.0.0.1", port)).ok()?;
        tcp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut r = format!("ws://127.0.0.1:{port}").into_client_request().unwrap();
        if let Some(o) = origin {
            r.headers_mut().insert("origin", o.parse().unwrap());
        }
        tungstenite::client(r, tcp).ok().map(|(ws, _)| ws)
    }
    fn hello(port: u16, id: &str) -> Client {
        let mut c = connect(port, None).unwrap();
        c.send(Message::text(format!(r#"{{"cmd":"connected","code":0,"uuid":"{id}"}}"#))).unwrap();
        c
    }
    fn wait(s: &Server, n: usize) -> Vec<(From, Msg)> {
        let mut all = Vec::new();
        let since = Instant::now();
        while all.len() < n && since.elapsed() < Duration::from_secs(3) {
            all.extend(s.poll());
            std::thread::sleep(Duration::from_millis(5));
        }
        all
    }
    /// The server hung up.
    fn closed(c: &mut Client) -> bool {
        match c.read() {
            Err(tungstenite::Error::Io(e)) => !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut),
            Err(_) => true,
            Ok(m) => m.is_close(),
        }
    }

    #[test]
    fn accepts_allowed_plugin_and_exchanges() {
        let s = server();
        let mut c = hello(s.port(), ID);
        assert_eq!(wait(&s, 1), [(From::Plugin(ID.into()), Msg::Connected { uuid: ID.into() })]);
        s.send(ID, "to plugin".into());
        assert_eq!(c.read().unwrap().to_text().unwrap(), "to plugin");
        c.send(Message::text(r#"{"cmd":"getGlobalSettings"}"#)).unwrap();
        assert_eq!(wait(&s, 1), [(From::Plugin(ID.into()), Msg::GetGlobal { id: serde_json::Value::Null })]);
        s.forget(ID);
        assert!(closed(&mut c));
    }

    /// Real Elgato plugins report a missing program before they register.
    #[test]
    fn the_first_log_line_before_registering_comes_after_it() {
        let s = server();
        let mut c = connect(s.port(), None).unwrap();
        c.send(Message::text(r#"{"event":"logMessage","payload":{"message":"early"}}"#)).unwrap();
        c.send(Message::text(r#"{"event":"logMessage","payload":{"message":"second"}}"#)).unwrap();
        c.send(Message::text(format!(r#"{{"event":"registerPlugin","uuid":"{ID}"}}"#))).unwrap();
        let from = From::Plugin(ID.into());
        assert_eq!(wait(&s, 2), [(from.clone(), Msg::Connected { uuid: ID.into() }), (from, Msg::Log { text: "early".into() })]);
    }

    #[test]
    fn a_plugin_that_logs_and_never_registers_is_noted() {
        let s = server();
        let mut c = connect(s.port(), None).unwrap();
        c.send(Message::text(r#"{"event":"logMessage","payload":{"message":"no program"}}"#)).unwrap();
        c.close(None).unwrap();
        c.flush().unwrap();
        let since = std::time::Instant::now();
        while !s.shared.said.lock().unwrap().contains_key(ID) {
            assert!(since.elapsed() < Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(5));
        }
        s.forget(ID);
        assert!(!s.shared.note(ID, "no program"), "the same again after a restart is not news");
        assert!(s.shared.note(ID, "something else"));
    }

    #[test]
    fn owner_needs_the_whole_connection() {
        let me = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 50000);
        let server = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 50001);
        let row = |state: u32, local: [u8; 4], remote: [u8; 4], pid: u32| MIB_TCPROW_OWNER_PID {
            dwState: state, dwLocalAddr: u32::from_ne_bytes(local), dwLocalPort: me.port().to_be() as u32,
            dwRemoteAddr: u32::from_ne_bytes(remote), dwRemotePort: server.port().to_be() as u32, dwOwningPid: pid,
        };
        let here = [127, 0, 0, 1];
        let good = row(5, here, here, 7);
        let same_ports = [row(5, [127, 0, 0, 2], here, 8), row(5, here, [192, 168, 0, 1], 9), row(11, here, here, 10), good];
        assert_eq!(pick(&same_ports, me, server), Some(7));
        assert_eq!(pick(&same_ports[..3], me, server), None);
        assert_eq!(pick(&[good, row(5, here, here, 11)], me, server), None, "two answers are none");
    }

    #[test]
    fn refuses_other_processes() {
        let s = Server::start().unwrap();
        assert!(connect(s.port(), None).is_none(), "nothing expected yet");
        // 4 is the Windows System process: never this one.
        s.allow(ID, 4);
        assert!(connect(s.port(), None).is_none());
        s.allow("e.f.g.h", std::process::id());
        assert!(closed(&mut hello(s.port(), ID)), "a plugin cannot take another plugin's place");
        assert!(s.poll().is_empty());
    }

    #[test]
    fn refuses_unknown_uuid() {
        let s = server();
        assert!(closed(&mut hello(s.port(), "x.y.z.w")));
        assert!(s.poll().is_empty());
    }

    #[test]
    fn refuses_second_connection() {
        let s = server();
        let first = hello(s.port(), ID);
        wait(&s, 1);
        assert!(closed(&mut hello(s.port(), ID)));
        drop(first);
        std::thread::sleep(Duration::from_millis(300));
        let _again = hello(s.port(), ID);
        assert_eq!(wait(&s, 1).len(), 1, "free again once the first one is gone");
    }

    #[test]
    fn refuses_origin_header() {
        let s = server();
        assert!(connect(s.port(), Some("http://evil.example")).is_none());
        assert!(connect(s.port(), None).is_some());
    }

    #[test]
    fn drops_oversized_message() {
        let s = server();
        let mut c = hello(s.port(), ID);
        wait(&s, 1);
        let _ = c.send(Message::text(" ".repeat((2 << 20) + 1)));
        assert!(closed(&mut c));
    }

    #[test]
    fn unread_messages_are_few() {
        let s = server();
        let mut c = hello(s.port(), ID);
        wait(&s, 1);
        for _ in 0..200 {
            c.send(Message::text(r#"{"cmd":"getGlobalSettings"}"#)).unwrap();
        }
        std::thread::sleep(Duration::from_millis(500));
        let held = s.poll().len();
        assert!(held <= 40, "{held}");
    }

    #[test]
    fn one_process_cannot_take_every_place() {
        let s = server();
        let _silent: Vec<_> = (0..2).map(|_| TcpStream::connect(("127.0.0.1", s.port())).unwrap()).collect();
        std::thread::sleep(Duration::from_millis(200));
        assert!(connect(s.port(), None).is_none());
    }

    const ORIGIN: &str = "http://0123456789abcdef0123456789abcdef.localhost:5000";

    fn page() -> Page {
        Page { origin: ORIGIN.into(), ctx: Ctx { action: "a.b.c.d.one".into(), key: "0_0".into(), actionid: "id1".into() } }
    }
    fn hello_with(port: u16, origin: &str, uuid: &str) -> Client {
        let mut c = connect(port, Some(origin)).unwrap();
        c.send(Message::text(format!(r#"{{"cmd":"connected","code":0,"uuid":"{uuid}"}}"#))).unwrap();
        c
    }
    fn page_hello(port: u16, origin: &str, key: &str) -> Option<Client> {
        let mut c = connect(port, Some(origin))?;
        c.send(Message::text(format!(r#"{{"cmd":"connected","code":0,"uuid":"a.b.c.d.one","key":"{key}","actionid":"id1"}}"#))).ok()?;
        Some(c)
    }

    #[test]
    fn page_with_the_right_origin_connects() {
        let s = Server::start().unwrap();
        s.open_page(page());
        let mut c = page_hello(s.port(), ORIGIN, "0_0").unwrap();
        assert_eq!(wait(&s, 1), [(From::Page, Msg::Connected { uuid: "a.b.c.d.one".into() })]);
        s.send_page("to page".into());
        assert_eq!(c.read().unwrap().to_text().unwrap(), "to page");
        c.send(Message::text(r#"{"cmd":"getGlobalSettings"}"#)).unwrap();
        assert_eq!(wait(&s, 1), [(From::Page, Msg::GetGlobal { id: serde_json::Value::Null })]);
        assert!(closed(&mut page_hello(s.port(), ORIGIN, "0_0").unwrap()), "one connection");
    }

    #[test]
    fn other_origins_stay_out() {
        let s = Server::start().unwrap();
        assert!(connect(s.port(), Some(ORIGIN)).is_none(), "no page open");
        s.open_page(page());
        assert!(connect(s.port(), Some("http://127.0.0.2:5001")).is_none());
        assert!(connect(s.port(), None).is_none(), "an unknown process without an origin");
        assert!(s.poll().is_empty());
    }

    #[test]
    fn page_may_name_only_its_action() {
        let s = Server::start().unwrap();
        for (hello, welcome) in [(r#""uuid":"a.b.c.d.two""#, false), (r#""uuid":"a.b.c.d.one","actionid":"id2""#, false), (r#""key":"0_0","actionid":"id1""#, false), (r#""uuid":"a.b.c.d.one""#, true)] {
            s.open_page(page());
            let mut c = connect(s.port(), Some(ORIGIN)).unwrap();
            c.send(Message::text(format!(r#"{{"cmd":"connected","code":0,{hello}}}"#))).unwrap();
            if welcome {
                assert_eq!(wait(&s, 1).len(), 1, "{hello}");
            } else {
                assert!(closed(&mut c), "{hello}");
            }
        }
    }

    #[test]
    fn page_for_another_key_is_closed() {
        let s = Server::start().unwrap();
        s.open_page(page());
        assert!(closed(&mut page_hello(s.port(), ORIGIN, "1_0").unwrap()));
        assert!(s.poll().is_empty());
    }

    #[test]
    fn closing_or_replacing_the_page_disconnects_it() {
        let s = Server::start().unwrap();
        s.open_page(page());
        let mut first = page_hello(s.port(), ORIGIN, "0_0").unwrap();
        wait(&s, 1);
        s.open_page(page());
        assert!(closed(&mut first));
        let mut second = page_hello(s.port(), ORIGIN, "0_0").unwrap();
        assert_eq!(wait(&s, 1).len(), 1);
        s.close_page();
        assert!(closed(&mut second));
        assert!(connect(s.port(), Some(ORIGIN)).is_none());
    }

    #[test]
    fn an_origin_that_could_be_guessed_is_not_accepted() {
        let s = Server::start().unwrap();
        for origin in ["http://127.0.0.2:5000", "http://localhost:5000", "http://short.localhost:5000", "http://0123456789abcdef0123456789abcdef.example:5000"] {
            s.open_page(Page { origin: origin.into(), ..page() });
            assert!(connect(s.port(), Some(origin)).is_none(), "{origin}");
        }
    }

    #[test]
    fn web_origins_and_plugin_processes_do_not_mix() {
        let s = server();
        assert!(connect(s.port(), Some(ORIGIN)).is_none(), "no page open");
        s.open_page(page());
        assert!(connect(s.port(), Some("http://evil.example")).is_none());
        // A connection with the page's origin is the page, whichever process it is: it cannot take a plugin's place.
        assert!(closed(&mut hello_with(s.port(), ORIGIN, ID)));
        assert!(s.poll().is_empty());
    }

    fn web(origin: &str, member: u32) -> Web {
        Web { origin: origin.into(), member: Arc::new(move |pid| pid == member) }
    }
    const OTHER: &str = "http://fedcba9876543210fedcba9876543210.localhost:5001";

    #[test]
    fn a_web_plugin_needs_its_origin_and_its_process() {
        let s = Server::start().unwrap();
        s.allow_web(ID, web(ORIGIN, 4));
        assert!(connect(s.port(), Some(ORIGIN)).is_none(), "right origin, process outside the browser");
        s.allow_web(ID, web(ORIGIN, std::process::id()));
        s.allow_web("e.f.g.h", web(OTHER, std::process::id()));
        assert!(connect(s.port(), Some("http://evil.example")).is_none());
        assert!(connect(s.port(), None).is_none(), "a web plugin's process is not a Node plugin");
        assert!(closed(&mut hello_with(s.port(), OTHER, ID)), "one plugin's page cannot be another plugin");
        assert!(s.poll().is_empty());
        let mut c = hello_with(s.port(), ORIGIN, ID);
        assert_eq!(wait(&s, 1), [(From::Plugin(ID.into()), Msg::Connected { uuid: ID.into() })]);
        s.send(ID, "to plugin".into());
        assert_eq!(c.read().unwrap().to_text().unwrap(), "to plugin");
        s.forget(ID);
        assert!(closed(&mut c));
        assert!(connect(s.port(), Some(ORIGIN)).is_none(), "forgotten");
    }

    #[test]
    fn many_web_plugins_share_one_process() {
        let s = Server::start().unwrap();
        let origins: Vec<String> = (0..6).map(|i| format!("http://{i:032}.localhost:5000")).collect();
        for (i, o) in origins.iter().enumerate() {
            s.allow_web(&format!("p.{i}"), web(o, std::process::id()));
        }
        let _all: Vec<Client> = origins.iter().enumerate().map(|(i, o)| hello_with(s.port(), o, &format!("p.{i}"))).collect();
        assert_eq!(wait(&s, 6).len(), 6);
    }

    #[test]
    fn a_page_that_never_says_hello_holds_two_connections_at_most() {
        let s = Server::start().unwrap();
        s.allow_web(ID, web(ORIGIN, std::process::id()));
        s.allow_web("e.f.g.h", web(OTHER, std::process::id()));
        s.allow_web("i.j.k.l", web("http://11111111111111111111111111111111.localhost:5000", std::process::id()));
        let _silent: Vec<Client> = (0..2).map(|_| connect(s.port(), Some(ORIGIN)).unwrap()).collect();
        assert!(connect(s.port(), Some(ORIGIN)).is_none());
        let _other = hello_with(s.port(), OTHER, "e.f.g.h");
        assert_eq!(wait(&s, 1).len(), 1);
    }

    #[test]
    fn silent_client_does_not_block_others() {
        let s = server();
        let _silent = TcpStream::connect(("127.0.0.1", s.port())).unwrap();
        let _c = hello(s.port(), ID);
        assert_eq!(wait(&s, 1).len(), 1);
    }

    #[test]
    fn drop_frees_the_port() {
        let s = server();
        let port = s.port();
        let mut c = hello(port, ID);
        wait(&s, 1);
        let since = Instant::now();
        drop(s);
        assert!(since.elapsed() < Duration::from_secs(2));
        assert!(closed(&mut c));
        TcpListener::bind(("127.0.0.1", port)).unwrap();
    }
}
