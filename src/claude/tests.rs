use super::*;
use serde_json::json;
use std::time::Duration;

fn ev(name: &str, session: &str) -> serde_json::Value {
    json!({"hook_event_name": name, "session_id": session, "cwd": format!("C:\\work\\{session}")})
}

fn request(session: &str, command: &str) -> serde_json::Value {
    let mut v = ev("PermissionRequest", session);
    v["tool_name"] = json!("Bash");
    v["tool_input"] = json!({"command": command});
    v
}

fn state(h: &Hub, now: Instant) -> Vec<(String, State)> {
    h.view(now, 0).sessions.into_iter().map(|s| (s.name, s.state)).collect()
}

fn is(s: State) -> Vec<(String, State)> {
    vec![("a".to_string(), s)]
}

#[test]
fn states_follow_the_events() {
    let (h, t) = (Hub::default(), Instant::now());
    h.event(&ev("SessionStart", "a"), t);
    assert_eq!(state(&h, t), is(State::Done));
    h.event(&ev("UserPromptSubmit", "a"), t);
    assert_eq!(state(&h, t), is(State::Working));
    let (_, rx) = h.ask(&request("a", "ls"), t).unwrap();
    assert_eq!(state(&h, t), is(State::Waiting));
    let mut done = request("a", "ls");
    done["hook_event_name"] = json!("PostToolUse");
    h.event(&done, t);
    assert_eq!(state(&h, t), is(State::Working));
    assert!(rx.recv().is_err(), "answered in the terminal: no decision");
    h.event(&ev("Stop", "a"), t);
    assert_eq!(state(&h, t), is(State::Done));
    h.event(&ev("SessionEnd", "a"), t);
    assert_eq!(state(&h, t), vec![]);
}

#[test]
fn press_answers_the_shown_request_only() {
    let (h, t) = (Hub::default(), Instant::now());
    let (_, first) = h.ask(&request("a", "one"), t).unwrap();
    let (_, second) = h.ask(&request("b", "two"), t).unwrap();
    let shown = h.view(t, 0).request.unwrap();
    assert_eq!((shown.tool.as_str(), shown.detail.as_str(), shown.waiting), ("Bash", "one", 2));
    assert!(!h.decide(true, t + Duration::from_millis(699)));
    assert!(h.decide(true, t + Duration::from_millis(700)));
    assert_eq!(first.try_recv(), Ok(true));
    assert!(second.try_recv().is_err());
}

#[test]
fn a_new_front_request_needs_700ms_again() {
    let (h, t) = (Hub::default(), Instant::now());
    let (one, _a) = h.ask(&request("a", "one"), t).unwrap();
    let (_, second) = h.ask(&request("b", "two"), t).unwrap();
    h.view(t, 0);
    h.gone(one);
    let later = t + Duration::from_secs(1);
    assert!(!h.decide(true, later), "the key still shows the request that is gone");
    h.view(later, 0);
    assert!(!h.decide(false, later + Duration::from_millis(100)));
    assert!(h.decide(false, later + Duration::from_millis(800)));
    assert_eq!(second.try_recv(), Ok(false));
}

#[test]
fn coming_back_to_the_page_needs_700ms_again() {
    let (h, t) = (Hub::default(), Instant::now());
    let _rx = h.ask(&request("a", "one"), t).unwrap();
    h.view(t, 0);
    let back = t + Duration::from_secs(30);
    h.view(back, 0);
    assert!(!h.decide(true, back + Duration::from_millis(100)));
}

#[test]
fn questions_are_not_offered() {
    let (h, t) = (Hub::default(), Instant::now());
    for tool in ["AskUserQuestion", "ExitPlanMode"] {
        let mut v = request("a", "x");
        v["tool_name"] = json!(tool);
        assert!(h.ask(&v, t).is_none(), "{tool}");
    }
    assert_eq!(state(&h, t), is(State::Waiting));
}

#[test]
fn silent_sessions_are_dropped() {
    let (h, t) = (Hub::default(), Instant::now());
    h.event(&ev("Stop", "a"), t);
    assert_eq!(state(&h, t + Duration::from_secs(13 * 3600)), vec![]);
}

#[test]
fn usage_reads_the_status_line() {
    let (h, t) = (Hub::default(), Instant::now());
    h.usage(&json!({"rate_limits": {"five_hour": {"used_percentage": 42.4, "resets_at": 10_000 + 3600}}}));
    h.usage(&json!({"model": {}}));
    let v = h.view(t, 10_000);
    assert_eq!(v.five_hour, Some(Usage { percent: 42, minutes_left: 60 }));
    assert_eq!(v.seven_day, None);
    assert_eq!(h.view(t, 20_000).five_hour, None, "past the reset the old number is wrong");
}

#[test]
fn a_tool_of_a_subagent_does_not_answer_the_same_request() {
    let (h, t) = (Hub::default(), Instant::now());
    let (_, rx) = h.ask(&request("a", "ls"), t).unwrap();
    let mut done = request("a", "ls");
    done["hook_event_name"] = json!("PostToolUse");
    done["agent_id"] = json!("sub");
    h.event(&done, t);
    assert_eq!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty), "still waiting");
}
