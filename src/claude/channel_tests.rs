use super::*;
use serde_json::json;

fn dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("deckd-claude-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn request() -> String {
    json!({"hook_event_name": "PermissionRequest", "session_id": "a", "cwd": "C:\\x", "tool_name": "Bash", "tool_input": {"command": "ls"}}).to_string()
}

fn wait_for(mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < until, "timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn allow_reaches_the_hook() {
    let d = dir("allow");
    let hub = Arc::new(Hub::default());
    serve(&d, hub.clone()).unwrap();
    let d2 = d.clone();
    let hook = std::thread::spawn(move || {
        let mut out = Vec::new();
        run_hook(&d2, request().as_bytes(), &mut out);
        out
    });
    wait_for(|| hub.view(Instant::now(), 0).request.is_some());
    assert!(hub.decide(true, Instant::now() + Duration::from_secs(1)));
    let out: serde_json::Value = serde_json::from_slice(&hook.join().unwrap()).unwrap();
    assert_eq!(out, json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {"behavior": "allow"}}}));
}

#[test]
fn nothing_listening_is_silent_and_quick() {
    let d = dir("stale");
    // A port that was free a moment ago: nobody listens.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    std::fs::write(d.join(PORT_FILE), format!("{port} abc")).unwrap();
    let (mut out, t) = (Vec::new(), Instant::now());
    run_hook(&d, request().as_bytes(), &mut out);
    assert!(out.is_empty());
    assert!(t.elapsed() < Duration::from_millis(500), "{:?}", t.elapsed());
}

#[test]
fn a_wrong_server_gets_no_payload() {
    let d = dir("foreign");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    // Not hex: the nonce the client sends is random hex and could contain a hex token by chance.
    std::fs::write(d.join(PORT_FILE), format!("{} token-xyz", listener.local_addr().unwrap().port())).unwrap();
    let foreign = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        s.write_all(b"not-the-proof nonce\n").unwrap();
        let mut got = String::new();
        let _ = s.read_to_string(&mut got);
        got
    });
    assert_eq!(send(&d, "hook", &json!({"secret": 1})), None);
    let got = foreign.join().unwrap();
    assert!(!got.contains("secret") && !got.contains("token-xyz"), "{got}");
}

#[test]
fn a_closed_hook_drops_the_request() {
    let d = dir("closed");
    let hub = Arc::new(Hub::default());
    serve(&d, hub.clone()).unwrap();
    let mut s = connect(&d).unwrap();
    writeln!(s, "{}", json!({"kind": "hook", "input": serde_json::from_str::<serde_json::Value>(&request()).unwrap()})).unwrap();
    wait_for(|| hub.view(Instant::now(), 0).request.is_some());
    drop(s);
    wait_for(|| hub.view(Instant::now(), 0).request.is_none());
}

#[test]
fn statusline_passes_input_through() {
    let d = dir("status");
    let hub = Arc::new(Hub::default());
    serve(&d, hub.clone()).unwrap();
    let input = "{\"rate_limits\":{\"five_hour\":{\"used_percentage\":10,\"resets_at\":999}},\r\n \"x\":\"ü\"}";
    let mut out = Vec::new();
    run_statusline(Some(&d), input.as_bytes(), &mut out, false);
    assert_eq!(out, input.as_bytes());
    wait_for(|| hub.view(Instant::now(), 0).five_hour.is_some());
    let mut quiet = Vec::new();
    run_statusline(Some(&d), input.as_bytes(), &mut quiet, true);
    assert!(quiet.is_empty());
}
