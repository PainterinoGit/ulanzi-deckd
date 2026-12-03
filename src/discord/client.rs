//! Discord RPC worker: connects to the local client, keeps the voice state, runs key commands.
use super::auth::{self, Creds};
use super::ipc::{self, Msg, OP_FRAME, OP_HANDSHAKE};
use crate::winio::OverlappedFile;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_secs(5);
const STATS_EVERY: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq)]
pub enum Cmd {
    ToggleMute,
    ToggleDeaf,
    /// Push to talk: true on key down, false on key up.
    Ptt(bool),
    ToggleVideo,
    ToggleScreen,
    /// `set` = absolute value, else `step` added (input 0..100, output 0..200).
    Volume { input: bool, set: Option<i64>, step: i64 },
    /// Next step of 50/100/150/200 (output) or 25/50/75/100 (input), after the last back to the first.
    VolumeCycle { input: bool },
    /// Output to the next device whose name contains one of these (in order).
    CycleOutput(Vec<String>),
    OpenLastPing,
    SetDevices { input: Option<String>, output: Option<String> },
    ToggleInputMode,
    Stats(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Voice {
    pub mute: bool,
    pub deaf: bool,
    pub ptt_mode: bool,
    pub out_volume: Option<i64>,
    pub in_volume: Option<i64>,
    /// Name of the output device Discord uses ("Kopfhörer (Realtek USB Audio)").
    pub out_device: Option<String>,
    /// All audio devices Discord offers, as (id, name); for the editor's lists.
    pub inputs: Vec<(String, String)>,
    pub outputs: Vec<(String, String)>,
}

/// Steps for VolumeCycle: the first one above `cur`, after the last back to the first.
pub fn next_step(cur: i64, steps: &[i64]) -> i64 {
    steps.iter().copied().find(|&s| s > cur).unwrap_or(steps[0])
}

#[derive(Debug, Clone, PartialEq)]
pub enum DiscordEvent {
    Connected,
    Disconnected,
    Voice(Voice),
    Video(bool),
    Screen(bool),
    /// Push to talk key active.
    Ptt(bool),
    Pings(u32),
    /// Voice users of a server; guild "" = the server the user is in (None: not in a voice channel).
    Stats { guild: String, users: Option<u32> },
}

pub enum Input {
    /// Frame from connection number `conn` (older connections are ignored).
    Msg(u64, Msg),
    Gone(u64),
    Cmd(Cmd),
}

/// Login data plus where to keep refreshed tokens.
pub struct Auth {
    pub creds: Creds,
    pub path: PathBuf,
    pub api: String,
}

fn devices(v: &Value, direction: &str) -> Vec<(String, String)> {
    v[direction]["available_devices"].as_array().into_iter().flatten()
        .filter_map(|d| Some((d["id"].as_str()?.to_string(), d["name"].as_str()?.to_string()))).collect()
}

fn voice_of(v: &Value) -> Voice {
    let vol = |d: &str| v[d]["volume"].as_f64().map(|x| x.round() as i64);
    Voice {
        mute: v["mute"].as_bool().unwrap_or(false),
        deaf: v["deaf"].as_bool().unwrap_or(false),
        ptt_mode: v["mode"]["type"] == "PUSH_TO_TALK",
        out_volume: vol("output"),
        in_volume: vol("input"),
        out_device: {
            let id = &v["output"]["device_id"];
            v["output"]["available_devices"].as_array().into_iter().flatten()
                .find(|d| &d["id"] == id).and_then(|d| d["name"].as_str()).map(str::to_string)
        },
        inputs: devices(v, "input"),
        outputs: devices(v, "output"),
    }
}

/// Video/screen events name the flag differently across Discord versions (the plugin checks the same list).
fn flag(v: &Value) -> bool {
    ["video", "self_video", "screenshare", "self_stream", "enabled", "active", "state"].iter()
        .find_map(|k| v[*k].as_bool()).unwrap_or(false)
}

/// Pushes every frame read from the pipe into `tx` until it closes.
pub fn read_frames(conn: u64, mut r: impl Read, tx: Sender<Input>) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        while let Some((op, body, used)) = ipc::decode(&buf) {
            buf.drain(..used);
            if let Some(m) = ipc::parse(op, body) {
                let _ = tx.send(Input::Msg(conn, m));
            }
        }
        match r.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let _ = tx.send(Input::Gone(conn));
}

enum PttUndo {
    Rpc,
    Mute(bool),
}

pub struct Session<'a, W: Write> {
    w: W,
    rx: &'a Receiver<Input>,
    out: &'a Sender<DiscordEvent>,
    conn: u64,
    nonce: u64,
    alive: bool,
    voice: Value,
    pings: u32,
    last_ping: Option<String>,
    ptt: Option<PttUndo>,
    queued: VecDeque<Cmd>,
}

impl<'a, W: Write> Session<'a, W> {
    pub fn new(w: W, rx: &'a Receiver<Input>, out: &'a Sender<DiscordEvent>, conn: u64) -> Self {
        Session { w, rx, out, conn, nonce: 0, alive: true, voice: Value::Null, pings: 0, last_ping: None, ptt: None, queued: VecDeque::new() }
    }

    fn send(&mut self, op: u32, body: &Value) -> anyhow::Result<()> {
        self.w.write_all(&ipc::encode(op, body))?;
        self.w.flush()?;
        Ok(())
    }

    /// Waits for the reply with `nonce` (or READY when None); events seen meanwhile are handled, commands queued.
    fn wait(&mut self, nonce: Option<u64>, timeout: Duration) -> anyhow::Result<Value> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(Input::Msg(g, m)) if g == self.conn => match m {
                    Msg::Reply { nonce: n, data, error } if Some(n) == nonce => {
                        return error.map_or(Ok(data), |e| Err(anyhow::anyhow!("Discord: {e}")));
                    }
                    Msg::Event { evt, data } if nonce.is_none() && evt == "READY" => return Ok(data),
                    Msg::Event { evt, data } => self.on_event(&evt, &data),
                    Msg::Close(why) => {
                        self.alive = false;
                        anyhow::bail!("Discord closed the connection: {why}");
                    }
                    Msg::Reply { .. } => {} // answer to a request we stopped waiting for
                },
                Ok(Input::Gone(g)) if g == self.conn => {
                    self.alive = false;
                    anyhow::bail!("Discord connection closed");
                }
                Ok(Input::Cmd(c)) => self.queued.push_back(c),
                Ok(_) => {} // stale connection
                Err(RecvTimeoutError::Timeout) => anyhow::bail!("Discord did not answer in time"),
                Err(RecvTimeoutError::Disconnected) => {
                    self.alive = false;
                    anyhow::bail!("deckd is shutting down");
                }
            }
        }
    }

    fn request_with(&mut self, cmd: &str, args: Value, timeout: Duration) -> anyhow::Result<Value> {
        self.nonce += 1;
        let n = self.nonce;
        self.send(OP_FRAME, &ipc::command(cmd, args, n))?;
        self.wait(Some(n), timeout)
    }

    fn request(&mut self, cmd: &str, args: Value) -> anyhow::Result<Value> {
        self.request_with(cmd, args, REPLY_TIMEOUT)
    }

    /// Ends the connection: Discord closes the pipe, so the reader thread ends too.
    pub fn close(&mut self) {
        let _ = self.send(ipc::OP_CLOSE, &json!({}));
    }

    /// Discord's audio settings, including the device lists.
    pub fn voice_settings(&mut self) -> anyhow::Result<Value> {
        self.request("GET_VOICE_SETTINGS", json!({}))
    }

    pub fn handshake(&mut self, client_id: &str) -> anyhow::Result<()> {
        self.send(OP_HANDSHAKE, &json!({"v": 1, "client_id": client_id}))?;
        self.wait(None, REPLY_TIMEOUT).map(|_| ())
    }

    /// Asks Discord for a code (prompt "consent" shows the Authorize dialog, "none" is silent).
    pub fn authorize(&mut self, client_id: &str, prompt: &str, timeout: Duration) -> anyhow::Result<String> {
        let v = self.request_with("AUTHORIZE", json!({"client_id": client_id, "scopes": auth::SCOPES, "prompt": prompt}), timeout)?;
        v["code"].as_str().map(str::to_string).ok_or_else(|| anyhow::anyhow!("Discord AUTHORIZE returned no code"))
    }

    /// Ok(user name).
    pub fn authenticate(&mut self, access: &str) -> anyhow::Result<String> {
        let v = self.request("AUTHENTICATE", json!({"access_token": access}))?;
        Ok(v["user"]["username"].as_str().unwrap_or("?").to_string())
    }

    /// Stored token, else refresh, else a silent re-authorize; refreshed tokens are saved.
    fn login(&mut self, a: &mut Auth) -> anyhow::Result<()> {
        self.handshake(&a.creds.client_id)?;
        if self.authenticate(&a.creds.access).is_ok() {
            return Ok(());
        }
        if !self.alive {
            anyhow::bail!("Discord connection closed during login");
        }
        let fresh = match auth::refresh(&a.api, &a.creds) {
            Ok(t) => t,
            Err(e) => {
                tracing::info!("Discord: refresh failed ({e:#}), trying silent authorize");
                let code = self.authorize(&a.creds.client_id, "none", REPLY_TIMEOUT)?;
                auth::exchange(&a.api, &a.creds.client_id, &a.creds.secret, &code)?
            }
        };
        (a.creds.access, a.creds.refresh) = fresh;
        crate::twitch::store::save(&a.path, &a.creds)?;
        self.authenticate(&a.creds.access).map(|_| ())
    }

    fn emit(&self, e: DiscordEvent) {
        let _ = self.out.send(e);
    }

    fn set_voice(&mut self, mut v: Value) {
        if v.is_object() {
            // Updates may omit the device lists: keep the last ones so the device name stays known.
            for dir in ["input", "output"] {
                if v[dir]["available_devices"].is_null() && !self.voice[dir]["available_devices"].is_null() && v[dir].is_object() {
                    v[dir]["available_devices"] = self.voice[dir]["available_devices"].clone();
                }
            }
            self.voice = v;
            self.emit(DiscordEvent::Voice(voice_of(&self.voice)));
        }
    }

    fn on_event(&mut self, evt: &str, data: &Value) {
        match evt {
            "VOICE_SETTINGS_UPDATE" => self.set_voice(data.clone()),
            // Joined or left a voice channel: the "current server" count changes.
            "VOICE_CHANNEL_SELECT" => self.queued.push_back(Cmd::Stats(String::new())),
            "VIDEO_STATE_UPDATE" => self.emit(DiscordEvent::Video(flag(data))),
            "SCREENSHARE_STATE_UPDATE" => self.emit(DiscordEvent::Screen(flag(data))),
            "NOTIFICATION_CREATE" => {
                self.last_ping = data["channel_id"].as_str().map(str::to_string).or(self.last_ping.take());
                self.pings += 1;
                self.emit(DiscordEvent::Pings(self.pings));
            }
            _ => {}
        }
    }

    fn set_voice_settings(&mut self, args: Value) -> anyhow::Result<()> {
        let v = self.request("SET_VOICE_SETTINGS", args)?;
        self.set_voice(v);
        Ok(())
    }

    fn run_cmd(&mut self, c: Cmd) -> anyhow::Result<()> {
        let now = voice_of(&self.voice);
        match c {
            Cmd::ToggleMute => self.set_voice_settings(json!({"mute": !now.mute})),
            Cmd::ToggleDeaf => self.set_voice_settings(json!({"deaf": !now.deaf})),
            Cmd::Ptt(true) if self.ptt.is_none() => {
                if self.request("PUSH_TO_TALK", json!({"active": true})).is_ok() {
                    self.ptt = Some(PttUndo::Rpc);
                } else {
                    self.set_voice_settings(json!({"mute": false}))?;
                    self.ptt = Some(PttUndo::Mute(now.mute));
                }
                self.emit(DiscordEvent::Ptt(true));
                Ok(())
            }
            Cmd::Ptt(true) => Ok(()),
            Cmd::Ptt(false) => {
                let r = match self.ptt.take() {
                    Some(PttUndo::Rpc) => self.request("PUSH_TO_TALK", json!({"active": false})).map(|_| ()),
                    Some(PttUndo::Mute(m)) => self.set_voice_settings(json!({"mute": m})),
                    None => Ok(()),
                };
                self.emit(DiscordEvent::Ptt(false));
                r
            }
            Cmd::ToggleVideo => self.request("TOGGLE_VIDEO", json!({})).map(|_| ()),
            Cmd::ToggleScreen => self.request("TOGGLE_SCREENSHARE", json!({})).map(|_| ()),
            Cmd::Volume { input, set, step } => {
                let (dev, max, base) = if input { ("input", 100, 50) } else { ("output", 200, 100) };
                let cur = if input { now.in_volume } else { now.out_volume };
                let v = set.unwrap_or(cur.unwrap_or(base) + step).clamp(0, max);
                self.set_voice_settings(json!({ dev: {"volume": v} }))
            }
            Cmd::OpenLastPing => {
                let Some(ch) = self.last_ping.clone() else {
                    tracing::info!("Discord: no recent notification");
                    return Ok(());
                };
                self.request("SELECT_TEXT_CHANNEL", json!({"channel_id": ch}))?;
                (self.pings, self.last_ping) = (0, None);
                self.emit(DiscordEvent::Pings(0));
                Ok(())
            }
            Cmd::SetDevices { input, output } => {
                let mut args = json!({});
                if let Some(d) = input { args["input"] = json!({"device_id": d}); }
                if let Some(d) = output { args["output"] = json!({"device_id": d}); }
                if args.as_object().is_some_and(|o| o.is_empty()) {
                    tracing::info!("Discord: no audio device chosen for this key (set it in Ulanzi Studio)");
                    return Ok(());
                }
                self.set_voice_settings(args)
            }
            Cmd::ToggleInputMode => {
                let t = if now.ptt_mode { "VOICE_ACTIVITY" } else { "PUSH_TO_TALK" };
                self.set_voice_settings(json!({"mode": {"type": t}}))
            }
            Cmd::VolumeCycle { input } => {
                let (dev, steps, cur) = if input { ("input", [25, 50, 75, 100], now.in_volume) } else { ("output", [50, 100, 150, 200], now.out_volume) };
                let v = next_step(cur.unwrap_or(0), &steps);
                self.set_voice_settings(json!({ dev: {"volume": v} }))
            }
            Cmd::CycleOutput(names) => {
                let devices = devices(&self.voice, "output");
                let wanted: Vec<&(String, String)> = names.iter()
                    .filter_map(|n| devices.iter().find(|(_, name)| name.contains(n.as_str()))).collect();
                anyhow::ensure!(!wanted.is_empty(), "none of {names:?} among Discord's output devices");
                let cur = self.voice["output"]["device_id"].as_str().unwrap_or_default().to_string();
                let next = wanted.iter().position(|(id, _)| *id == cur).map_or(0, |i| (i + 1) % wanted.len());
                self.set_voice_settings(json!({"output": {"device_id": wanted[next].0}}))
            }
            Cmd::Stats(guild) if guild.is_empty() => {
                // Server of the voice channel the user is in; not in voice: nothing to count.
                let ch = self.request("GET_SELECTED_VOICE_CHANNEL", json!({}))?;
                match ch["guild_id"].as_str().filter(|g| !g.is_empty()) {
                    Some(g) => {
                        let users = self.voice_users(g)?;
                        self.emit(DiscordEvent::Stats { guild: String::new(), users: Some(users) });
                    }
                    None => self.emit(DiscordEvent::Stats { guild: String::new(), users: None }),
                }
                Ok(())
            }
            Cmd::Stats(guild) => {
                let users = self.voice_users(&guild)?;
                self.emit(DiscordEvent::Stats { guild, users: Some(users) });
                Ok(())
            }
        }
    }

    /// People in the voice channels of this server.
    fn voice_users(&mut self, guild: &str) -> anyhow::Result<u32> {
        let chans = self.request("GET_CHANNELS", json!({"guild_id": guild}))?;
        let ids: Vec<String> = chans["channels"].as_array().into_iter().flatten()
            .filter(|c| matches!(c["type"].as_i64(), Some(2) | Some(13) | None))
            .filter_map(|c| c["id"].as_str().map(str::to_string)).collect();
        let mut users = std::collections::HashSet::new();
        for id in ids {
            if let Ok(ch) = self.request("GET_CHANNEL", json!({"channel_id": id})) {
                for s in ch["voice_states"].as_array().into_iter().flatten() {
                    if let Some(u) = s["user"]["id"].as_str().or(s["user_id"].as_str()) {
                        users.insert(u.to_string());
                    }
                }
            }
        }
        Ok(users.len() as u32)
    }

    /// Logged in: subscribe, read the state, then serve commands until the connection ends.
    pub fn serve(&mut self) -> anyhow::Result<()> {
        self.nonce += 1;
        let n = self.nonce;
        self.send(OP_FRAME, &ipc::subscribe("VOICE_SETTINGS_UPDATE", json!({}), n))?;
        self.wait(Some(n), REPLY_TIMEOUT)?;
        for evt in ["VIDEO_STATE_UPDATE", "SCREENSHARE_STATE_UPDATE", "NOTIFICATION_CREATE", "VOICE_CHANNEL_SELECT"] {
            self.nonce += 1;
            let n = self.nonce;
            self.send(OP_FRAME, &ipc::subscribe(evt, json!({}), n))?;
            if let Err(e) = self.wait(Some(n), REPLY_TIMEOUT) {
                tracing::info!("Discord: {evt} not available: {e:#}");
            }
        }
        let v = self.request("GET_VOICE_SETTINGS", json!({}))?;
        self.set_voice(v);
        self.emit(DiscordEvent::Connected);
        self.queued.push_back(Cmd::Stats(String::new()));
        while self.alive {
            let next = match self.queued.pop_front() {
                Some(c) => Input::Cmd(c),
                // Refresh the current-server count now and then: others join and leave too.
                None => match self.rx.recv_timeout(STATS_EVERY) {
                    Ok(i) => i,
                    Err(RecvTimeoutError::Timeout) => Input::Cmd(Cmd::Stats(String::new())),
                    Err(RecvTimeoutError::Disconnected) => return Ok(()),
                },
            };
            match next {
                Input::Cmd(c) => {
                    let name = format!("{c:?}");
                    if let Err(e) = self.run_cmd(c) {
                        tracing::warn!("Discord {name}: {e:#}");
                    }
                }
                Input::Msg(g, Msg::Event { evt, data }) if g == self.conn => self.on_event(&evt, &data),
                Input::Msg(g, Msg::Close(why)) if g == self.conn => anyhow::bail!("Discord closed the connection: {why}"),
                Input::Gone(g) if g == self.conn => return Ok(()),
                _ => {}
            }
        }
        Ok(())
    }
}

/// The local Discord client's pipe (`discord-ipc-0..9`), as (reader, writer).
/// Only a pipe served by Discord itself: any program can create these names, and we send the token there.
/// Overlapped: the reader thread waits on the pipe while commands are written (a synchronous handle deadlocks).
pub fn connect_pipe() -> Option<(OverlappedFile, OverlappedFile)> {
    (0..10).find_map(|i| {
        let f = OverlappedFile::open(&format!(r"\\.\pipe\discord-ipc-{i}")).ok()?;
        match server_exe(&f) {
            Some(exe) if is_discord_exe(&exe, &std::env::var("LOCALAPPDATA").unwrap_or_default()) => Some((f.try_clone().ok()?, f)),
            other => {
                tracing::warn!("Discord: pipe discord-ipc-{i} is served by {other:?}, not Discord: skipped");
                None
            }
        }
    })
}

/// Full path of the process serving this pipe.
fn server_exe(pipe: &OverlappedFile) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
    use windows_sys::Win32::System::Threading::*;
    let mut pid = 0u32;
    if unsafe { GetNamedPipeServerProcessId(pipe.raw(), &mut pid) } == 0 {
        return None;
    }
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        return None;
    }
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) } != 0;
    unsafe { CloseHandle(h) };
    ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
}

/// Discord.exe, DiscordPTB.exe, DiscordCanary.exe (stable, test and beta clients).
/// Only from the per-user install (%LOCALAPPDATA%\Discord*\), so a same-named exe elsewhere is refused.
fn is_discord_exe(path: &str, local_appdata: &str) -> bool {
    let p = path.to_ascii_lowercase();
    let root = format!(r"{}\discord", local_appdata.trim_end_matches('\\').to_ascii_lowercase());
    let name = p.rsplit(['\\', '/']).next().unwrap_or_default();
    !local_appdata.is_empty() && p.starts_with(&root)
        && matches!(name, "discord.exe" | "discordptb.exe" | "discordcanary.exe")
}

pub struct DiscordClient {
    tx: Sender<Input>,
    events: Receiver<DiscordEvent>,
}

impl DiscordClient {
    /// Background worker; without `auth` (not logged in) commands are only logged.
    pub fn start(auth: Option<Auth>) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let (etx, events) = std::sync::mpsc::channel();
        let reader_tx = tx.clone();
        std::thread::spawn(move || worker(auth, rx, reader_tx, etx));
        DiscordClient { tx, events }
    }

    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(Input::Cmd(c));
    }

    pub fn events(&self) -> Vec<DiscordEvent> {
        self.events.try_iter().collect()
    }
}

/// Connection errors already in the log. The pipe is retried every few seconds, so a Discord that keeps
/// refusing would otherwise fill the log with the same lines.
#[derive(Default)]
struct Seen(std::collections::HashSet<String>);

impl Seen {
    fn first_time(&mut self, error: &str) -> bool {
        self.0.insert(error.to_string())
    }

    fn clear(&mut self) {
        self.0.clear();
    }
}

fn worker(auth: Option<Auth>, rx: Receiver<Input>, tx: Sender<Input>, out: Sender<DiscordEvent>) {
    let Some(mut auth) = auth else {
        for i in rx.iter() {
            if let Input::Cmd(c) = i {
                tracing::info!("Discord {c:?}: not logged in (deckd --discord-login)");
            }
        }
        return;
    };
    let mut conn = 0;
    let mut logged_offline = false;
    let mut errors = Seen::default();
    loop {
        if let Some((r, w)) = connect_pipe() {
            conn += 1;
            let rtx = tx.clone();
            let g = conn;
            std::thread::spawn(move || read_frames(g, r, rtx));
            let mut s = Session::new(w, &rx, &out, conn);
            match s.login(&mut auth).and_then(|_| {
                tracing::info!("Discord: connected");
                errors.clear();
                s.serve()
            }) {
                Ok(()) => tracing::info!("Discord: disconnected"),
                Err(e) => {
                    let e = format!("{e:#}");
                    if errors.first_time(&e) {
                        tracing::warn!("Discord: {e} (retrying every {} s, logged once)", RETRY.as_secs());
                    } else {
                        tracing::debug!("Discord: {e}");
                    }
                }
            }
            let _ = out.send(DiscordEvent::Disconnected);
            logged_offline = false;
        } else if !logged_offline {
            tracing::info!("Discord: not running");
            logged_offline = true;
        }
        // Wait before retrying; key presses meanwhile have nothing to act on.
        let until = Instant::now() + RETRY;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(Input::Cmd(c)) => tracing::info!("Discord {c:?}: Discord not connected"),
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn a_repeating_connection_error_is_logged_once() {
        let mut seen = Seen::default();
        let logged: Vec<bool> = ["at capacity", "did not answer", "at capacity", "did not answer", "at capacity"]
            .iter().map(|e| seen.first_time(e)).collect();
        assert_eq!(logged, [true, true, false, false, false], "also when two errors alternate");
        seen.clear();
        assert!(seen.first_time("at capacity"), "after a good connection it is news again");
    }

    /// Writer that hands every frame to the fake Discord.
    struct ToFake(Sender<Vec<u8>>);
    impl Write for ToFake {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.send(b.to_vec()).map_err(|_| std::io::ErrorKind::BrokenPipe)?;
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    }

    /// Fake Discord: answers commands like the real client; returns the commands it saw.
    fn fake(frames: Receiver<Vec<u8>>, tx: Sender<Input>, deny: &'static [&'static str]) -> std::thread::JoinHandle<Vec<Value>> {
        std::thread::spawn(move || {
            let mut seen = Vec::new();
            let mut voice = json!({"mute": false, "deaf": false, "mode": {"type": "VOICE_ACTIVITY"}, "input": {"volume": 100},
                "output": {"volume": 100, "device_id": "default", "available_devices": [{"id": "default", "name": "Default"},
                    {"id": "k", "name": "Kopfhörer (Realtek USB Audio)"}, {"id": "l", "name": "Lautsprecher (Realtek USB Audio)"}]}});
            for f in frames.iter() {
                let (op, body, _) = ipc::decode(&f).unwrap();
                if op == OP_HANDSHAKE {
                    tx.send(Input::Msg(1, Msg::Event { evt: "READY".into(), data: json!({}) })).unwrap();
                    continue;
                }
                let cmd = body["cmd"].as_str().unwrap().to_string();
                let nonce = body["nonce"].as_str().unwrap().parse().unwrap();
                seen.push(body.clone());
                let reply = |data: Value| Input::Msg(1, Msg::Reply { nonce, data, error: None });
                if deny.contains(&cmd.as_str()) {
                    tx.send(Input::Msg(1, Msg::Reply { nonce, data: Value::Null, error: Some("denied".into()) })).unwrap();
                    continue;
                }
                let r = match cmd.as_str() {
                    "AUTHENTICATE" => reply(json!({"user": {"username": "jane"}})),
                    "GET_VOICE_SETTINGS" => reply(voice.clone()),
                    "SET_VOICE_SETTINGS" => {
                        for (k, v) in body["args"].as_object().unwrap() {
                            if v.is_object() { for (k2, v2) in v.as_object().unwrap() { voice[k][k2] = v2.clone(); } } else { voice[k] = v.clone(); }
                        }
                        reply(voice.clone())
                    }
                    // End of the test script: the pipe closes after this answer.
                    "GET_CHANNELS" if body["args"]["guild_id"] == "__end" => {
                        tx.send(reply(json!({"channels": []}))).unwrap();
                        Input::Gone(1)
                    }
                    "GET_CHANNELS" => reply(json!({"channels": [{"id": "c1", "type": 2}, {"id": "t1", "type": 0}, {"id": "c2", "type": 2}]})),
                    "GET_CHANNEL" => reply(match body["args"]["channel_id"].as_str() {
                        Some("c1") => json!({"voice_states": [{"user": {"id": "u1"}}, {"user": {"id": "u2"}}]}),
                        _ => json!({"voice_states": [{"user": {"id": "u2"}}, {"user_id": "u3"}]}),
                    }),
                    _ => reply(json!({})),
                };
                tx.send(r).unwrap();
            }
            seen
        })
    }

    fn creds() -> Creds {
        Creds { client_id: "42".into(), secret: "s".into(), access: "tok".into(), refresh: "r".into() }
    }

    /// Runs a logged-in session against the fake with `cmds`, returns (commands Discord saw, events).
    fn run(cmds: Vec<Input>, deny: &'static [&'static str]) -> (Vec<Value>, Vec<DiscordEvent>) {
        let (tx, rx) = channel();
        let (ftx, frx) = channel();
        let (etx, erx) = channel();
        let f = fake(frx, tx.clone(), deny);
        for c in cmds {
            tx.send(c).unwrap();
        }
        tx.send(Input::Cmd(Cmd::Stats("__end".into()))).unwrap();
        {
            let mut a = Auth { creds: creds(), path: std::env::temp_dir().join("deckd-never-written.bin"), api: "http://127.0.0.1:9".into() };
            let mut s = Session::new(ToFake(ftx), &rx, &etx, 1);
            s.login(&mut a).unwrap();
            s.serve().unwrap();
        }
        let ev = erx.try_iter().filter(|e| !matches!(e, DiscordEvent::Stats { guild, .. } if guild == "__end" || guild.is_empty())).collect();
        let seen = f.join().unwrap().into_iter()
            .filter(|v| v["args"]["guild_id"] != "__end" && v["cmd"] != "GET_SELECTED_VOICE_CHANNEL").collect();
        (seen, ev)
    }

    fn names(seen: &[Value]) -> Vec<String> {
        seen.iter().map(|v| format!("{}{}", v["cmd"].as_str().unwrap(), v["evt"].as_str().map(|e| format!(":{e}")).unwrap_or_default())).collect()
    }

    #[test]
    fn login_subscribes_and_reads_state() {
        let (seen, ev) = run(vec![], &[]);
        assert_eq!(names(&seen), ["AUTHENTICATE", "SUBSCRIBE:VOICE_SETTINGS_UPDATE", "SUBSCRIBE:VIDEO_STATE_UPDATE",
            "SUBSCRIBE:SCREENSHARE_STATE_UPDATE", "SUBSCRIBE:NOTIFICATION_CREATE", "SUBSCRIBE:VOICE_CHANNEL_SELECT", "GET_VOICE_SETTINGS"]);
        assert_eq!(seen[0]["args"]["access_token"], "tok");
        assert!(ev.contains(&DiscordEvent::Connected));
        assert!(matches!(ev[0], DiscordEvent::Voice(Voice { mute: false, out_volume: Some(100), .. })));
    }

    #[test]
    fn mute_deafen_and_mode_toggle() {
        let (seen, ev) = run(vec![Input::Cmd(Cmd::ToggleMute), Input::Cmd(Cmd::ToggleDeaf), Input::Cmd(Cmd::ToggleInputMode)], &[]);
        let sets: Vec<_> = seen.iter().filter(|v| v["cmd"] == "SET_VOICE_SETTINGS").map(|v| v["args"].clone()).collect();
        assert_eq!(sets, [json!({"mute": true}), json!({"deaf": true}), json!({"mode": {"type": "PUSH_TO_TALK"}})]);
        let last = ev.iter().rev().find_map(|e| if let DiscordEvent::Voice(v) = e { Some(v.clone()) } else { None }).unwrap();
        assert!(last.mute && last.deaf && last.ptt_mode);
    }

    #[test]
    fn volume_steps_and_caps() {
        let mut cmds = vec![];
        for _ in 0..25 {
            cmds.push(Input::Cmd(Cmd::Volume { input: false, set: None, step: 5 }));
        }
        let (seen, _) = run(cmds, &[]);
        let vols: Vec<_> = seen.iter().filter(|v| v["cmd"] == "SET_VOICE_SETTINGS").map(|v| v["args"]["output"]["volume"].as_i64().unwrap()).collect();
        assert_eq!(vols[0], 105);
        assert_eq!(*vols.last().unwrap(), 200);
    }

    #[test]
    fn ptt_uses_rpc_and_falls_back_to_unmute() {
        let (seen, ev) = run(vec![Input::Cmd(Cmd::Ptt(true)), Input::Cmd(Cmd::Ptt(true)), Input::Cmd(Cmd::Ptt(false))], &[]);
        let ptt: Vec<_> = seen.iter().filter(|v| v["cmd"] == "PUSH_TO_TALK").map(|v| v["args"]["active"].clone()).collect();
        assert_eq!(ptt, [json!(true), json!(false)]);
        assert!(ev.contains(&DiscordEvent::Ptt(true)) && ev.ends_with(&[DiscordEvent::Ptt(false)]));

        // Muted before, PUSH_TO_TALK refused: unmute while held, mute again on release.
        let (seen, _) = run(vec![Input::Cmd(Cmd::ToggleMute), Input::Cmd(Cmd::Ptt(true)), Input::Cmd(Cmd::Ptt(false))], &["PUSH_TO_TALK"]);
        let mutes: Vec<_> = seen.iter().filter(|v| v["cmd"] == "SET_VOICE_SETTINGS").map(|v| v["args"]["mute"].clone()).collect();
        assert_eq!(mutes, [json!(true), json!(false), json!(true)]);
    }

    #[test]
    fn pings_count_and_open_resets() {
        let ping = |ch: &str| Input::Msg(1, Msg::Event { evt: "NOTIFICATION_CREATE".into(), data: json!({"channel_id": ch}) });
        let (seen, ev) = run(vec![ping("a"), ping("b"), Input::Cmd(Cmd::OpenLastPing)], &[]);
        let sel: Vec<_> = seen.iter().filter(|v| v["cmd"] == "SELECT_TEXT_CHANNEL").map(|v| v["args"]["channel_id"].clone()).collect();
        assert_eq!(sel, [json!("b")]);
        let pings: Vec<_> = ev.iter().filter_map(|e| if let DiscordEvent::Pings(n) = e { Some(*n) } else { None }).collect();
        assert_eq!(pings, [1, 2, 0]);
    }

    #[test]
    fn refused_command_is_logged_not_fatal() {
        let (seen, ev) = run(vec![Input::Cmd(Cmd::ToggleVideo), Input::Cmd(Cmd::ToggleMute)], &["TOGGLE_VIDEO"]);
        assert!(names(&seen).ends_with(&["TOGGLE_VIDEO".into(), "SET_VOICE_SETTINGS".into()]));
        assert!(ev.contains(&DiscordEvent::Connected));
    }

    #[test]
    fn volume_cycles_through_steps() {
        assert_eq!(next_step(109, &[50, 100, 150, 200]), 150);
        assert_eq!(next_step(200, &[50, 100, 150, 200]), 50);
        assert_eq!(next_step(0, &[50, 100, 150, 200]), 50);
    }

    #[test]
    fn output_toggles_between_two_devices() {
        let (seen, ev) = run(vec![Input::Cmd(Cmd::CycleOutput(vec!["Kopfh".into(), "Lautspr".into()])),
            Input::Cmd(Cmd::CycleOutput(vec!["Kopfh".into(), "Lautspr".into()]))], &[]);
        let ids: Vec<_> = seen.iter().filter(|v| v["cmd"] == "SET_VOICE_SETTINGS").map(|v| v["args"]["output"]["device_id"].clone()).collect();
        assert_eq!(ids, [json!("k"), json!("l")]);
        let last = ev.iter().rev().find_map(|e| if let DiscordEvent::Voice(v) = e { v.out_device.clone() } else { None });
        assert_eq!(last.as_deref(), Some("Lautsprecher (Realtek USB Audio)"));
    }

    #[test]
    fn stats_counts_unique_voice_users() {
        let (_, ev) = run(vec![Input::Cmd(Cmd::Stats("g1".into()))], &[]);
        assert!(ev.contains(&DiscordEvent::Stats { guild: "g1".into(), users: Some(3) }));
    }

    #[test]
    fn video_and_screen_events() {
        let e = |evt: &str, d: Value| Input::Msg(1, Msg::Event { evt: evt.into(), data: d });
        let (_, ev) = run(vec![e("VIDEO_STATE_UPDATE", json!({"active": true})), e("SCREENSHARE_STATE_UPDATE", json!({"enabled": false}))], &[]);
        assert!(ev.contains(&DiscordEvent::Video(true)) && ev.contains(&DiscordEvent::Screen(false)));
    }

    #[test]
    fn close_tells_discord_to_hang_up() {
        let (_tx, rx) = channel();
        let (etx, _erx) = channel();
        let (ftx, frx) = channel();
        let mut s = Session::new(ToFake(ftx), &rx, &etx, 1);
        s.close();
        let frame = frx.try_recv().expect("a frame was written");
        assert_eq!(ipc::decode(&frame).unwrap().0, ipc::OP_CLOSE);
    }

    #[test]
    fn only_discord_may_serve_the_pipe() {
        let la = r"C:\Users\x\AppData\Local";
        assert!(is_discord_exe(r"C:\Users\x\AppData\Local\Discord\app-1.0.9200\Discord.exe", la));
        assert!(is_discord_exe(r"C:\Users\x\AppData\Local\DiscordPTB\app-1\DiscordPTB.exe", la));
        assert!(!is_discord_exe(r"C:\Temp\Discord\Discord.exe", la), "same name outside the install");
        assert!(!is_discord_exe(r"C:\Users\x\AppData\Local\Discord\evil.exe", la));
        assert!(!is_discord_exe(r"C:\Users\x\AppData\Local\Discord\Discord.exe", ""));
    }

    #[test]
    fn frames_split_across_reads() {
        let mut bytes = ipc::encode(OP_FRAME, &json!({"evt": "READY", "data": {}}));
        bytes.extend(ipc::encode(OP_FRAME, &json!({"nonce": "1", "data": {"x": 1}})));
        struct Slow(Vec<u8>);
        impl Read for Slow {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                let n = self.0.len().min(3).min(b.len());
                b[..n].copy_from_slice(&self.0[..n]);
                self.0.drain(..n);
                Ok(n)
            }
        }
        let (tx, rx) = channel();
        read_frames(7, Slow(bytes), tx);
        let got: Vec<_> = rx.try_iter().collect();
        assert!(matches!(&got[0], Input::Msg(7, Msg::Event { evt, .. }) if evt == "READY"));
        assert!(matches!(&got[1], Input::Msg(7, Msg::Reply { nonce: 1, .. })));
        assert!(matches!(got[2], Input::Gone(7)));
    }
}

#[cfg(test)]
mod live {
    /// Manual check against the running Discord with the saved login: cargo test live_mode -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_mode() {
        use super::*;
        let path = std::path::PathBuf::from(std::env::var("APPDATA").unwrap()).join(r"deckd\discord.bin");
        let creds: Creds = crate::twitch::store::load(&path).expect("discord.bin");
        let (r, w) = connect_pipe().expect("Discord pipe");
        let (tx, rx) = std::sync::mpsc::channel();
        let (etx, _erx) = std::sync::mpsc::channel();
        let rtx = tx.clone();
        std::thread::spawn(move || read_frames(1, r, rtx));
        let mut s = Session::new(w, &rx, &etx, 1);
        s.handshake(&creds.client_id).unwrap();
        s.authenticate(&creds.access).unwrap();
        let v = s.request("GET_VOICE_SETTINGS", json!({})).unwrap();
        println!("before: mode={} output={} input={}", v["mode"], v["output"]["volume"], v["input"]["volume"]);
        println!("output devices: {}", v["output"]["available_devices"]);
        println!("input devices: {}", v["input"]["available_devices"]);
        let other = if v["mode"]["type"] == "PUSH_TO_TALK" { "VOICE_ACTIVITY" } else { "PUSH_TO_TALK" };
        let r = s.request("SET_VOICE_SETTINGS", json!({"mode": {"type": other}}));
        println!("set {other}: {:?}", r.as_ref().map(|v| v["mode"].clone()));
        let back = s.request("SET_VOICE_SETTINGS", json!({"mode": {"type": v["mode"]["type"]}}));
        println!("back: {:?}", back.map(|v| v["mode"]["type"].clone()));
        let ch = s.request("GET_SELECTED_VOICE_CHANNEL", json!({}));
        println!("voice channel: {:?}", ch.map(|c| (c["guild_id"].clone(), c["name"].clone())));
    }
}
