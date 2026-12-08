//! Between `deckd.exe --claude-hook` / `--claude-statusline` and the running deckd: loopback TCP.
//! Both sides prove they know the token in `claude.port` (only this Windows user can read it) without sending it,
//! so a foreign program on a left over port learns nothing and cannot answer "allow".

use super::Hub;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

#[cfg(test)]
#[path = "channel_tests.rs"]
mod tests;

pub const HOOK: &str = "--claude-hook";
pub const STATUSLINE: &str = "--claude-statusline";
const PORT_FILE: &str = "claude.port";
const LIMIT: u64 = 1 << 20;
/// Just under the hook's own timeout of 600 s.
const WAIT: Duration = Duration::from_secs(590);
const STEP: Duration = Duration::from_millis(200);
/// deckd answers at once; a foreign program on a left over port must not hold Claude Code up.
const HELLO: Duration = Duration::from_millis(300);

fn proof(token: &str, nonce: &str, side: &str) -> String {
    Sha256::digest(format!("{token} {nonce} {side}")).iter().map(|b| format!("{b:02x}")).collect()
}

/// One line without the newline; None at the end, on a timeout or past the limit.
fn line(from: &mut impl BufRead) -> Option<String> {
    let mut s = String::new();
    from.take(LIMIT).read_line(&mut s).ok()?;
    s.ends_with('\n').then(|| s.trim_end().to_string())
}

pub fn serve(dir: &Path, hub: Arc<Hub>) -> anyhow::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let token = crate::setup::server::new_token();
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(PORT_FILE), format!("{} {token}", listener.local_addr()?.port()))?;
    std::thread::Builder::new().name("claude".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let (hub, token) = (hub.clone(), token.clone());
            std::thread::spawn(move || talk(stream, &hub, &token));
        }
    })?;
    Ok(())
}

fn talk(mut stream: TcpStream, hub: &Hub, token: &str) -> Option<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    stream.set_write_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut from = BufReader::new(stream.try_clone().ok()?);
    let theirs = line(&mut from)?;
    let mine = crate::setup::server::new_token();
    writeln!(stream, "{} {mine}", proof(token, &theirs, "server")).ok()?;
    if line(&mut from)? != proof(token, &mine, "client") {
        return None;
    }
    let message: Value = serde_json::from_str(&line(&mut from)?).ok()?;
    let input = &message["input"];
    if message["kind"] == "statusline" {
        hub.usage(input);
    } else if input["hook_event_name"] == "PermissionRequest" {
        let (id, answer) = hub.ask(input, Instant::now())?;
        let until = Instant::now() + WAIT;
        loop {
            match answer.recv_timeout(STEP) {
                Ok(allow) => {
                    let mut decision = json!({"behavior": if allow { "allow" } else { "deny" }});
                    if !allow {
                        decision["message"] = json!("Denied on the deck.");
                    }
                    let reply = json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": decision}});
                    write!(stream, "{reply}").ok()?;
                    // Let the hook close first: closing at once can reset the connection on Windows
                    // before the hook has read the answer.
                    let _ = stream.shutdown(Shutdown::Write);
                    let _ = from.read_to_end(&mut Vec::new());
                    break;
                }
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) if Instant::now() < until && open(&stream) => {}
                Err(RecvTimeoutError::Timeout) => {
                    hub.gone(id);
                    break;
                }
            }
        }
    } else {
        hub.event(input, Instant::now());
    }
    Some(())
}

/// The hook sends nothing while it waits, so anything but "nothing yet" means it is gone.
fn open(stream: &TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return false;
    }
    let waiting = matches!(stream.peek(&mut [0]), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock);
    waiting && stream.set_nonblocking(false).is_ok()
}

/// A connection to the running deckd with both sides proven.
fn connect(dir: &Path) -> Option<TcpStream> {
    let file = std::fs::read_to_string(dir.join(PORT_FILE)).ok()?;
    let (port, token) = file.trim().split_once(' ')?;
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port.parse::<u16>().ok()?));
    let mut stream = TcpStream::connect_timeout(&addr, STEP).ok()?;
    stream.set_read_timeout(Some(HELLO)).ok()?;
    stream.set_write_timeout(Some(Duration::from_secs(1))).ok()?;
    let mine = crate::setup::server::new_token();
    writeln!(stream, "{mine}").ok()?;
    let mut from = BufReader::new(stream.try_clone().ok()?);
    let reply = line(&mut from)?;
    let (their_proof, theirs) = reply.split_once(' ')?;
    if their_proof != proof(token, &mine, "server") {
        return None;
    }
    writeln!(stream, "{}", proof(token, theirs, "client")).ok()?;
    Some(stream)
}

/// Sends one message and returns deckd's reply; None when deckd is not there or has nothing to say.
fn send(dir: &Path, kind: &str, input: &Value) -> Option<String> {
    let mut stream = connect(dir)?;
    writeln!(stream, "{}", json!({"kind": kind, "input": input})).ok()?;
    // Only a permission request has an answer worth waiting for.
    let wait = if input["hook_event_name"] == "PermissionRequest" { WAIT + Duration::from_secs(5) } else { HELLO };
    stream.set_read_timeout(Some(wait)).ok()?;
    let mut reply = String::new();
    // A reset after the answer is still an answer, but only a complete one counts.
    let _ = stream.take(LIMIT).read_to_string(&mut reply);
    serde_json::from_str::<Value>(&reply).is_ok().then_some(reply)
}

pub fn run_hook(dir: &Path, stdin: impl Read, stdout: &mut impl Write) {
    let Ok(input) = serde_json::from_reader::<_, Value>(stdin.take(LIMIT)) else { return };
    if let Some(reply) = send(dir, "hook", &input) {
        let _ = stdout.write_all(reply.as_bytes());
    }
}

/// In front of the user's own status line: passes the input on untouched (`quiet`: there is no other).
pub fn run_statusline(dir: Option<&Path>, mut stdin: impl Read, stdout: &mut impl Write, quiet: bool) {
    let mut input = Vec::new();
    if stdin.read_to_end(&mut input).is_err() {
        return;
    }
    if !quiet {
        let _ = stdout.write_all(&input).and_then(|()| stdout.flush());
    }
    if let (Some(dir), Ok(v)) = (dir, serde_json::from_slice::<Value>(&input)) {
        // Only what deckd needs leaves this process.
        send(dir, "statusline", &json!({"rate_limits": v["rate_limits"]}));
    }
}
