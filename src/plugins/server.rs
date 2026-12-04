//! The loopback WebSocket server plugins connect to. The SDK has no authentication: only plugins deckd
//! started are let in, one connection each, and never a web page.
use super::proto::{self, Msg};
use std::collections::HashMap;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};

const MESSAGE_MAX: usize = 2 << 20;
const CONNECTIONS: usize = 16;
const HELLO: Duration = Duration::from_secs(5);
/// How often a connection looks for something to send.
const TURN: Duration = Duration::from_millis(50);

/// An allowed plugin and, once connected, the way to it. Dropping the sender ends that connection.
type Plugins = HashMap<String, Option<(usize, Sender<String>)>>;

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    open: AtomicUsize,
    serial: AtomicUsize,
    plugins: Mutex<Plugins>,
}

impl Shared {
    fn plugins(&self) -> MutexGuard<'_, Plugins> {
        self.plugins.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct Server {
    port: u16,
    shared: Arc<Shared>,
    /// Bounded: a flooding plugin waits instead of filling memory.
    incoming: Option<Receiver<(String, Msg)>>,
    accept: Option<std::thread::JoinHandle<()>>,
}

impl Server {
    pub fn start(allowed: &[String]) -> std::io::Result<Server> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Shared::default());
        shared.plugins().extend(allowed.iter().map(|id| (id.clone(), None)));
        let (tx, rx) = std::sync::mpsc::sync_channel(1000);
        let s = shared.clone();
        let accept = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if s.stop.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(stream) = stream else { continue };
                if s.open.fetch_add(1, Ordering::SeqCst) >= CONNECTIONS {
                    s.open.fetch_sub(1, Ordering::SeqCst);
                    continue;
                }
                let (s, tx) = (s.clone(), tx.clone());
                std::thread::spawn(move || {
                    connection(stream, &s, &tx);
                    s.open.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        Ok(Server { port, shared, incoming: Some(rx), accept: Some(accept) })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Lets this plugin connect (again).
    pub fn allow(&self, id: &str) {
        self.shared.plugins().insert(id.to_string(), None);
    }

    pub fn forget(&self, id: &str) {
        self.shared.plugins().remove(id);
    }

    pub fn send(&self, id: &str, message: String) {
        if let Some(Some((_, to))) = self.shared.plugins().get(id) {
            let _ = to.send(message);
        }
    }

    /// Messages since the last call, non-blocking.
    pub fn poll(&self) -> Vec<(String, Msg)> {
        self.incoming.iter().flat_map(|r| r.try_iter().take(1000)).collect()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.plugins().clear();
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
fn no_web_pages(request: &Request, response: Response) -> Result<Response, ErrorResponse> {
    if request.headers().contains_key("origin") {
        let mut refused = ErrorResponse::new(None);
        *refused.status_mut() = tungstenite::http::StatusCode::FORBIDDEN;
        return Err(refused);
    }
    Ok(response)
}

fn connection(stream: TcpStream, shared: &Shared, incoming: &SyncSender<(String, Msg)>) {
    let _ = stream.set_read_timeout(Some(HELLO));
    let _ = stream.set_write_timeout(Some(HELLO));
    let config = tungstenite::protocol::WebSocketConfig::default().max_message_size(Some(MESSAGE_MAX)).max_frame_size(Some(MESSAGE_MAX));
    let Ok(mut ws) = tungstenite::accept_hdr_with_config(stream, no_web_pages, Some(config)) else { return };
    let since = Instant::now();
    let id = loop {
        if since.elapsed() > HELLO || shared.stop.load(Ordering::SeqCst) {
            return;
        }
        match ws.read() {
            Ok(m) => match m.to_text().ok().and_then(proto::parse) {
                Some(Msg::Connected { uuid }) => break uuid,
                _ if m.is_ping() || m.is_pong() => {}
                _ => return,
            },
            Err(_) => return,
        }
    };
    let (to, outgoing) = std::sync::mpsc::channel();
    let serial = shared.serial.fetch_add(1, Ordering::SeqCst);
    match shared.plugins().get_mut(&id) {
        Some(free @ None) => *free = Some((serial, to)),
        _ => return,
    }
    if incoming.send((id.clone(), Msg::Connected { uuid: id.clone() })).is_ok() {
        let _ = ws.get_mut().set_read_timeout(Some(TURN));
        exchange(&mut ws, &id, &outgoing, incoming);
    }
    if let Some(entry) = shared.plugins().get_mut(&id) {
        if entry.as_ref().is_some_and(|(s, _)| *s == serial) {
            *entry = None;
        }
    }
}

fn exchange(ws: &mut tungstenite::WebSocket<TcpStream>, id: &str, outgoing: &Receiver<String>, incoming: &SyncSender<(String, Msg)>) {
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
                if let Some(msg) = m.to_text().ok().and_then(proto::parse) {
                    if incoming.send((id.to_string(), msg)).is_err() {
                        return;
                    }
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
    use tungstenite::client::IntoClientRequest;
    use tungstenite::Message;

    type Client = tungstenite::WebSocket<TcpStream>;
    const ID: &str = "a.b.c.d";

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
    fn wait(s: &Server, n: usize) -> Vec<(String, Msg)> {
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
        let s = Server::start(&[ID.into()]).unwrap();
        let mut c = hello(s.port(), ID);
        assert_eq!(wait(&s, 1), [(ID.to_string(), Msg::Connected { uuid: ID.into() })]);
        s.send(ID, "to plugin".into());
        assert_eq!(c.read().unwrap().to_text().unwrap(), "to plugin");
        c.send(Message::text(r#"{"cmd":"getGlobalSettings"}"#)).unwrap();
        assert_eq!(wait(&s, 1), [(ID.to_string(), Msg::GetGlobal)]);
        s.forget(ID);
        assert!(closed(&mut c));
    }

    #[test]
    fn refuses_unknown_uuid() {
        let s = Server::start(&[ID.into()]).unwrap();
        assert!(closed(&mut hello(s.port(), "x.y.z.w")));
        assert!(s.poll().is_empty());
    }

    #[test]
    fn refuses_second_connection() {
        let s = Server::start(&[ID.into()]).unwrap();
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
        let s = Server::start(&[ID.into()]).unwrap();
        assert!(connect(s.port(), Some("http://evil.example")).is_none());
        assert!(connect(s.port(), None).is_some());
    }

    #[test]
    fn drops_oversized_message() {
        let s = Server::start(&[ID.into()]).unwrap();
        let mut c = hello(s.port(), ID);
        wait(&s, 1);
        let _ = c.send(Message::text(" ".repeat((2 << 20) + 1)));
        assert!(closed(&mut c));
    }

    #[test]
    fn silent_client_does_not_block_others() {
        let s = Server::start(&[ID.into()]).unwrap();
        let _silent = TcpStream::connect(("127.0.0.1", s.port())).unwrap();
        let _c = hello(s.port(), ID);
        assert_eq!(wait(&s, 1).len(), 1);
    }

    #[test]
    fn drop_frees_the_port() {
        let s = Server::start(&[ID.into()]).unwrap();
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
