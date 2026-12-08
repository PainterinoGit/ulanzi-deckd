//! Claude Code on the deck: what its sessions do, which permission requests wait, how much of the plan is used.

use serde_json::Value;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

pub mod channel;
pub mod settings;

pub const ACTION: &str = "com.deckd.claude.";

/// A press this soon after a request appeared was meant for something else.
const SETTLE: Duration = Duration::from_millis(700);
/// The deck reads at least twice a second; a longer gap means the keys were not on screen.
const HIDDEN: Duration = Duration::from_secs(2);
/// A session that ended without saying so.
const SILENT: Duration = Duration::from_secs(12 * 3600);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Working,
    Waiting,
    Done,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub name: String,
    pub state: State,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub tool: String,
    pub detail: String,
    pub waiting: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Usage {
    pub percent: u8,
    pub minutes_left: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub sessions: Vec<Session>,
    pub request: Option<Request>,
    pub five_hour: Option<Usage>,
    pub seven_day: Option<Usage>,
}

struct Known {
    id: String,
    name: String,
    state: State,
    seen: Instant,
}

struct Pending {
    id: u64,
    session: String,
    tool: String,
    /// The subagent that asked; null for the session itself.
    agent: Value,
    input: Value,
    answer: SyncSender<bool>,
}

#[derive(Default)]
struct Inner {
    sessions: Vec<Known>,
    requests: Vec<Pending>,
    next: u64,
    /// The request on the keys: id, since when, last drawn.
    shown: Option<(u64, Instant, Instant)>,
    /// Percent and reset time (Unix seconds).
    five_hour: Option<(u8, u64)>,
    seven_day: Option<(u8, u64)>,
}

impl Inner {
    fn session(&mut self, input: &Value, now: Instant) -> Option<&mut Known> {
        let id = input["session_id"].as_str()?;
        let i = match self.sessions.iter().position(|s| s.id == id) {
            Some(i) => i,
            None => {
                let cwd = input["cwd"].as_str().unwrap_or_default();
                let name = cwd.rsplit(['/', '\\']).find(|p| !p.is_empty()).unwrap_or("?").to_string();
                self.sessions.push(Known { id: id.into(), name, state: State::Done, seen: now });
                self.sessions.len() - 1
            }
        };
        self.sessions[i].seen = now;
        Some(&mut self.sessions[i])
    }

    fn drop_requests(&mut self, session: &str) {
        self.requests.retain(|r| r.session != session);
    }
}

fn detail(input: &Value) -> String {
    let text = |k: &str| input[k].as_str().filter(|s| !s.is_empty());
    text("command")
        .or_else(|| text("file_path").and_then(|p| p.rsplit(['/', '\\']).next()))
        .or_else(|| text("url"))
        .unwrap_or_default()
        .to_string()
}

#[derive(Default)]
pub struct Hub {
    inner: Mutex<Inner>,
}

impl Hub {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().expect("claude lock")
    }

    /// Every hook but PermissionRequest.
    pub fn event(&self, input: &Value, now: Instant) {
        let mut inner = self.lock();
        let state = match input["hook_event_name"].as_str() {
            Some("SessionStart" | "Stop") => Some(State::Done),
            Some("UserPromptSubmit" | "PostToolUse") => Some(State::Working),
            Some("SessionEnd") => None,
            _ => return,
        };
        let Some(session) = inner.session(input, now) else { return };
        let id = session.id.clone();
        match state {
            Some(s) => session.state = s,
            None => inner.sessions.retain(|s| s.id != id),
        }
        if input["hook_event_name"] == "PostToolUse" {
            // One tool ran: only its own request is answered, others of this session may still wait.
            let same = |r: &Pending| r.session == id && r.tool == input["tool_name"].as_str().unwrap_or("?")
                && r.agent == input["agent_id"] && r.input == input["tool_input"];
            if let Some(i) = inner.requests.iter().position(same) {
                inner.requests.remove(i);
            }
        } else {
            inner.drop_requests(&id);
        }
    }

    /// A permission request: the answer arrives on the channel, which closes if there will be none.
    pub fn ask(&self, input: &Value, now: Instant) -> Option<(u64, Receiver<bool>)> {
        let mut inner = self.lock();
        let session = inner.session(input, now)?;
        session.state = State::Waiting;
        let session = session.id.clone();
        let tool = input["tool_name"].as_str().unwrap_or("?").to_string();
        // These two are questions; "allow" alone does not answer them.
        if tool == "AskUserQuestion" || tool == "ExitPlanMode" {
            return None;
        }
        // From here on the waiting request says "waiting"; without it the session works again.
        if let Some(s) = inner.sessions.iter_mut().find(|s| s.id == session) {
            s.state = State::Working;
        }
        let (answer, rx) = sync_channel(1);
        inner.next += 1;
        let id = inner.next;
        inner.requests.push(Pending { id, session, tool, agent: input["agent_id"].clone(), input: input["tool_input"].clone(), answer });
        Some((id, rx))
    }

    /// The hook that asked is gone.
    pub fn gone(&self, id: u64) {
        self.lock().requests.retain(|r| r.id != id);
    }

    pub fn usage(&self, statusline: &Value) {
        let read = |window: &str| {
            let w = &statusline["rate_limits"][window];
            let percent = w["used_percentage"].as_f64()?.clamp(0.0, 100.0).round() as u8;
            Some((percent, w["resets_at"].as_f64()? as u64))
        };
        let mut inner = self.lock();
        inner.five_hour = read("five_hour").or(inner.five_hour);
        inner.seven_day = read("seven_day").or(inner.seven_day);
    }

    /// What the keys show now. A press answers the request of the last view.
    pub fn view(&self, now: Instant, unix_now: u64) -> View {
        let mut inner = self.lock();
        inner.sessions.retain(|s| now.saturating_duration_since(s.seen) < SILENT);
        let front = inner.requests.first().map(|r| r.id);
        inner.shown = front.map(|id| {
            let since = match inner.shown {
                Some((old, since, drawn)) if old == id && now.saturating_duration_since(drawn) < HIDDEN => since,
                _ => now,
            };
            (id, since, now)
        });
        let usage = |w: Option<(u8, u64)>| {
            w.filter(|&(_, reset)| reset > unix_now)
                .map(|(percent, reset)| Usage { percent, minutes_left: (reset - unix_now).div_ceil(60) })
        };
        View {
            sessions: inner.sessions.iter().map(|s| Session {
                name: s.name.clone(),
                state: if inner.requests.iter().any(|r| r.session == s.id) { State::Waiting } else { s.state },
            }).collect(),
            request: inner.requests.first().map(|r| Request { tool: r.tool.clone(), detail: detail(&r.input), waiting: inner.requests.len() }),
            five_hour: usage(inner.five_hour),
            seven_day: usage(inner.seven_day),
        }
    }

    /// The page changed: the next view counts as the first sight of the request.
    pub fn hidden(&self) {
        self.lock().shown = None;
    }

    /// Answers the request on the keys; false if there is none or it only just appeared.
    pub fn decide(&self, allow: bool, now: Instant) -> bool {
        let mut inner = self.lock();
        let Some((id, since, _)) = inner.shown else { return false };
        if now.saturating_duration_since(since) < SETTLE {
            return false;
        }
        let Some(i) = inner.requests.iter().position(|r| r.id == id) else { return false };
        let request = inner.requests.remove(i);
        request.answer.send(allow).is_ok()
    }
}
