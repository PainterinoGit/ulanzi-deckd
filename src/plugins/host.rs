//! Runs the plugins the profile uses and keeps their pictures. Without one: no server, no process, no fonts.
use super::icon::{Job, Painter};
use super::proto::{self, Ctx, Entry, Msg};
use super::server::{From, Server};
use super::{native, process, store, Plugin};
use crate::device::KeyView;
use crate::key::KeyId;
use crate::profile::KeyDef;
use crate::render::key_view;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const NOTICE_MAX: usize = 200;
/// What a plugin saves is written at most this often per key.
const SAVE_PAUSE: Duration = Duration::from_secs(1);
const RESTART_LINES: u8 = 3;
/// How long after a key press its plugin may open a page or send hotkeys.
const AFTER_PRESS: Duration = Duration::from_secs(3);
const HOTKEYS: u8 = 8;
const NOTICE_PAUSE: Duration = Duration::from_secs(10);

/// A running plugin process.
pub trait Child {
    fn pid(&self) -> u32;
    fn exited(&mut self) -> bool;
}

pub type Spawn = Box<dyn FnMut(&Plugin, u16) -> anyhow::Result<Box<dyn Child>>>;

/// What a plugin asks the PC to do.
#[derive(Debug, PartialEq)]
pub enum Want {
    Url(String),
    Hotkey(String),
    Notice(String),
}

/// Settings a plugin saved: the key's `param` in the profile from now on.
#[derive(Debug, Clone, PartialEq)]
pub struct Save {
    pub page: String,
    pub key: KeyId,
    pub action: String,
    pub param: Value,
}

#[derive(Default)]
pub struct Poll {
    pub saves: Vec<Save>,
    /// Key, the action the picture is for, picture.
    pub views: Vec<(KeyId, String, KeyView)>,
    pub wants: Vec<Want>,
}

struct Running {
    plugin: Plugin,
    child: Option<Box<dyn Child>>,
    connected: bool,
    again: Option<Instant>,
    asks: Asks,
}

/// What deckd remembers about a plugin for as long as it runs, also while no key uses it.
#[derive(Default)]
struct Past {
    restart: process::Restart,
    /// Restarts already named in the log.
    warned: u8,
}

/// What a plugin saved for one key: not yet offered, and when and what was offered last.
#[derive(Default)]
struct Saving {
    next: Option<Save>,
    last: Option<(Instant, Value)>,
}

/// What a plugin may still ask of the PC.
#[derive(Default)]
struct Asks {
    pressed: Option<Instant>,
    url: bool,
    hotkeys: u8,
    noticed: Option<Instant>,
}

impl Asks {
    fn fresh(&self, now: Instant) -> bool {
        self.pressed.is_some_and(|at| now.saturating_duration_since(at) <= AFTER_PRESS)
    }
}

/// A key on screen that belongs to a running plugin.
struct Shown {
    key: KeyId,
    page: String,
    plugin: String,
    ctx: Ctx,
    def: KeyDef,
}

pub struct Host {
    pub spawn: Spawn,
    root: PathBuf,
    /// Plugins found at the last look into the folder, and the profile actions it was for.
    found: Vec<Plugin>,
    enabled: std::collections::BTreeSet<String>,
    actions: Option<Vec<String>>,
    running: BTreeMap<String, Running>,
    past: HashMap<String, Past>,
    warned: std::collections::BTreeSet<PathBuf>,
    server: Option<Server>,
    painter: Option<Painter>,
    shown: Vec<Shown>,
    /// Last picture per key place on screen.
    views: HashMap<String, KeyView>,
    /// What plugins saved, per plugin and key place, until the profile says the same.
    settings: HashMap<(String, String), Value>,
    saving: HashMap<(String, String), Saving>,
    global: HashMap<String, Value>,
    /// Global settings not yet in `state.json`.
    unsaved_global: std::collections::BTreeSet<String>,
    global_written: Option<Instant>,
    pressed: HashMap<KeyId, (String, Ctx, Value)>,
}

impl Drop for Host {
    fn drop(&mut self) {
        self.write_global();
    }
}

fn spawn_node(node: String) -> Spawn {
    Box::new(move |plugin, port| {
        let path = std::env::var("PATH").unwrap_or_default();
        let found = process::find_node(&node, &path, &process::ulanzi_nodes())
            .ok_or_else(|| anyhow::anyhow!("no Node.js found (set [plugins] node in deckd.toml)"))?;
        Ok(Box::new(process::Process::spawn(&found, plugin, port)?) as Box<dyn Child>)
    })
}

impl Child for process::Process {
    fn pid(&self) -> u32 {
        process::Process::pid(self)
    }
    fn exited(&mut self) -> bool {
        process::Process::exited(self)
    }
}

impl Host {
    pub fn new(root: PathBuf, node: String) -> Host {
        Host {
            spawn: spawn_node(node), root, found: Vec::new(), enabled: Default::default(), actions: None,
            running: BTreeMap::new(), past: HashMap::new(), warned: Default::default(), server: None, painter: None, shown: Vec::new(), views: HashMap::new(),
            settings: HashMap::new(), saving: HashMap::new(), global: HashMap::new(), unsaved_global: Default::default(), global_written: None, pressed: HashMap::new(),
        }
    }

    #[cfg(test)]
    pub fn idle(&self) -> bool {
        self.server.is_none() && self.running.is_empty()
    }

    #[cfg(test)]
    pub fn port(&self) -> Option<u16> {
        self.server.as_ref().map(Server::port)
    }

    fn param(&self, s: &Shown) -> Value {
        self.settings.get(&(s.plugin.clone(), s.ctx.actionid.clone())).unwrap_or(&s.def.param).clone()
    }

    fn send(&self, plugin: &str, message: String) {
        if let Some(server) = &self.server {
            server.send(plugin, message);
        }
    }

    /// Which plugins have to run (`actions`: every action of the profile) and which keys are on screen.
    pub fn show(&mut self, actions: &[String], visible: &[(KeyId, String, KeyDef)], now: Instant) {
        if self.actions.as_deref() != Some(actions) {
            self.found = store::scan(&self.root, &mut self.warned);
            self.enabled = store::enabled(&self.root, &mut self.warned);
            // What is not written yet is newer than the file.
            for (id, settings) in store::global(&self.root) {
                if !self.unsaved_global.contains(&id) {
                    self.global.insert(id, settings);
                }
            }
            self.actions = Some(actions.to_vec());
        }
        let wanted: Vec<Plugin> = store::used(&self.found, &self.enabled, actions).into_iter().cloned().collect();
        let gone: Vec<String> = self.running.keys().filter(|id| !wanted.iter().any(|p| &p.id == *id)).cloned().collect();
        for id in gone {
            if let Some(server) = &self.server {
                server.forget(&id);
            }
            self.running.remove(&id);
            self.pressed.retain(|_, (p, ..)| *p != id);
            tracing::info!("plugin {id} ended: no key uses it");
        }
        for plugin in wanted {
            if self.running.contains_key(&plugin.id) {
                continue;
            }
            // Given up stays given up, also when its keys went and came back.
            if self.past.get(&plugin.id).is_some_and(|p| p.restart.gave_up()) {
                continue;
            }
            if self.server.is_none() {
                match Server::start() {
                    Ok(s) => self.server = Some(s),
                    Err(e) => {
                        tracing::warn!("plugins cannot run, no local port: {e}");
                        return;
                    }
                }
                match Painter::start() {
                    Ok(p) => self.painter = Some(p),
                    Err(e) => tracing::warn!("plugin pictures cannot be drawn: {e}"),
                }
            }
            let id = plugin.id.clone();
            self.running.insert(id.clone(), Running { plugin, child: None, connected: false, again: None, asks: Default::default() });
            self.start(&id, now);
        }
        self.rest();
        self.arrange(visible);
    }

    fn start(&mut self, id: &str, now: Instant) {
        let (Some(server), Some(r)) = (&self.server, self.running.get_mut(id)) else { return };
        // A restart was announced when the plugin ended.
        let retry = r.again.take().is_some();
        let past = self.past.entry(id.to_string()).or_default();
        match (self.spawn)(&r.plugin, server.port()) {
            Ok(child) => {
                server.allow(id, child.pid());
                r.child = Some(child);
                past.restart.began(now);
                if !retry {
                    tracing::info!("plugin {id} started");
                }
            }
            Err(e) => {
                r.again = past.restart.next(now);
                // Once per plugin: the retries that follow stay quiet.
                if past.restart.tries() <= 1 && !retry {
                    tracing::warn!("plugin {id} did not start: {e}");
                }
            }
        }
    }

    /// Tells plugins which keys left the screen and which came.
    fn arrange(&mut self, visible: &[(KeyId, String, KeyDef)]) {
        let next: Vec<Shown> = visible.iter().filter(|(_, _, def)| !native(&def.action)).filter_map(|(key, page, def)| {
            let plugin = self.running.values().find(|r| r.plugin.actions.iter().any(|a| a.uuid == def.action))?.plugin.id.clone();
            let slot = key.to_string();
            let ctx = Ctx { action: def.action.clone(), actionid: proto::actionid(page, &slot), key: slot };
            Some(Shown { key: *key, page: page.clone(), plugin, ctx, def: def.clone() })
        }).collect();
        // Settings are not what a key is: a new `param` is told, the key stays.
        let same = |a: &Shown, b: &Shown| a.plugin == b.plugin && a.ctx == b.ctx && a.def.action == b.def.action && a.def.title == b.def.title && a.def.font == b.def.font && a.def.icons == b.def.icons;
        let old = std::mem::replace(&mut self.shown, next);
        let left: Vec<&Shown> = old.iter().filter(|o| !self.shown.iter().any(|n| same(o, n))).collect();
        let mut clear: BTreeMap<&str, Vec<Ctx>> = BTreeMap::new();
        for s in &left {
            self.views.remove(&s.ctx.actionid);
            clear.entry(&s.plugin).or_default().push(s.ctx.clone());
        }
        for (plugin, keys) in clear {
            self.send(plugin, proto::clear(&keys));
        }
        let mut edited = Vec::new();
        for (i, s) in self.shown.iter().enumerate() {
            let Some(before) = old.iter().find(|o| same(o, s)) else { continue };
            let echo = self.saving.get(&(s.plugin.clone(), s.ctx.actionid.clone())).and_then(|v| v.last.as_ref()).is_some_and(|(_, p)| *p == s.def.param);
            if before.def.param != s.def.param && !echo {
                edited.push(i);
            }
        }
        for i in edited {
            let at = (self.shown[i].plugin.clone(), self.shown[i].ctx.actionid.clone());
            self.settings.remove(&at);
            self.saving.remove(&at);
            self.tell_settings(&self.shown[i]);
        }
        for s in self.shown.iter().filter(|n| !old.iter().any(|o| same(o, n))) {
            // Not connected yet: the keys are added when it is.
            self.send(&s.plugin, proto::add(&s.ctx, &self.param(s)));
        }
    }

    fn tell_settings(&self, s: &Shown) {
        let answer = json!({"cmd": "didReceiveSettings", "uuid": s.ctx.action, "key": s.ctx.key, "actionid": s.ctx.actionid, "settings": self.param(s)});
        self.send(&s.plugin, answer.to_string());
    }

    /// A plugin's settings for the key `s`.
    fn keep(&mut self, plugin: String, i: usize, settings: Value) {
        let s = &self.shown[i];
        let at = (plugin, s.ctx.actionid.clone());
        let save = Save { page: s.page.clone(), key: s.key, action: s.ctx.action.clone(), param: settings.clone() };
        let saving = self.saving.entry(at.clone()).or_default();
        let known = saving.last.as_ref().map_or(&s.def.param, |(_, p)| p);
        saving.next = (*known != settings).then_some(save);
        self.settings.insert(at, settings);
    }

    /// Saves whose pause is over; global settings go straight into `state.json`.
    fn due_saves(&mut self, now: Instant) -> Vec<Save> {
        if !self.unsaved_global.is_empty() && self.global_written.is_none_or(|t| now.saturating_duration_since(t) >= SAVE_PAUSE) {
            self.global_written = Some(now);
            self.write_global();
        }
        let mut due = Vec::new();
        for saving in self.saving.values_mut() {
            if saving.last.as_ref().is_none_or(|(t, _)| now.saturating_duration_since(*t) >= SAVE_PAUSE) {
                if let Some(save) = saving.next.take() {
                    saving.last = Some((now, save.param.clone()));
                    due.push(save);
                }
            }
        }
        due.sort_by_key(|s| s.key);
        due
    }

    fn write_global(&mut self) {
        for id in std::mem::take(&mut self.unsaved_global) {
            if let Some(settings) = self.global.get(&id) {
                if let Err(e) = store::set_global(&self.root, &id, settings) {
                    // Once until it works again: the same write fails the same way.
                    if self.warned.insert(self.root.join("state.json.global")) {
                        tracing::warn!("global settings of plugin {id} not saved: {e}");
                    }
                } else {
                    self.warned.remove(&self.root.join("state.json.global"));
                }
            }
        }
    }

    /// True if a plugin has this key.
    pub fn press(&mut self, key: KeyId, down: bool) -> bool {
        if down {
            let Some(s) = self.shown.iter().find(|s| s.key == key) else { return false };
            let (plugin, ctx, param) = (s.plugin.clone(), s.ctx.clone(), self.param(s));
            self.send(&plugin, proto::event("keydown", &ctx, &param));
            self.send(&plugin, proto::event("run", &ctx, &param));
            if let Some(r) = self.running.get_mut(&plugin) {
                r.asks = Asks { pressed: Some(Instant::now()), url: true, hotkeys: HOTKEYS, noticed: r.asks.noticed };
            }
            self.pressed.insert(key, (plugin, ctx, param));
            return true;
        }
        // To the key that was pressed, even if the page changed meanwhile.
        let Some((plugin, ctx, param)) = self.pressed.remove(&key) else { return false };
        self.send(&plugin, proto::event("keyup", &ctx, &param));
        true
    }

    /// True while there is a process to listen to.
    pub fn active(&self) -> bool {
        self.server.is_some()
    }

    /// Lets go of every held key: the deck that held it is gone.
    pub fn release(&mut self) {
        for (_, (plugin, ctx, param)) in std::mem::take(&mut self.pressed) {
            self.send(&plugin, proto::event("keyup", &ctx, &param));
        }
    }

    /// Without a process that runs or is about to: no server, no fonts.
    fn rest(&mut self) {
        if self.running.values().all(|r| r.child.is_none() && r.again.is_none()) {
            self.server = None;
            self.painter = None;
        }
    }

    pub fn poll(&mut self, now: Instant) -> Poll {
        let mut out = Poll::default();
        self.watch(now);
        // Of many pictures for one key only the newest is drawn.
        let mut newest: HashMap<String, (String, Entry)> = HashMap::new();
        for (from, msg) in self.server.as_ref().map(Server::poll).unwrap_or_default() {
            let From::Plugin(plugin) = from else { continue };
            match msg {
                Msg::Connected { .. } => {
                    let Some(r) = self.running.get_mut(&plugin) else { continue };
                    r.connected = true;
                    for s in self.shown.iter().filter(|s| s.plugin == plugin) {
                        self.send(&plugin, proto::add(&s.ctx, &self.param(s)));
                    }
                }
                Msg::State(entries) => {
                    for e in entries {
                        newest.insert(e.ctx.actionid.clone(), (plugin.clone(), e));
                    }
                }
                Msg::Settings { ctx, settings } => {
                    if let Some(i) = self.shown.iter().position(|s| s.plugin == plugin && s.ctx.actionid == ctx.actionid) {
                        self.keep(plugin, i, settings);
                    }
                }
                Msg::GetSettings { ctx } => {
                    if let Some(s) = self.shown.iter().find(|s| s.plugin == plugin && s.ctx.actionid == ctx.actionid) {
                        self.tell_settings(s);
                    }
                }
                Msg::Global { settings } => {
                    if self.global.get(&plugin) != Some(&settings) {
                        self.global.insert(plugin.clone(), settings);
                        self.unsaved_global.insert(plugin);
                    }
                }
                Msg::GetGlobal => {
                    let answer = json!({"cmd": "didReceiveGlobalSettings", "uuid": plugin, "settings": self.global.get(&plugin).unwrap_or(&Value::Null)});
                    self.send(&plugin, answer.to_string());
                }
                Msg::OpenUrl { url } => {
                    let lower = url.to_ascii_lowercase();
                    let web = lower.starts_with("https://") || lower.starts_with("http://");
                    let Some(r) = self.running.get_mut(&plugin) else { continue };
                    if web && r.asks.fresh(now) && std::mem::take(&mut r.asks.url) {
                        out.wants.push(Want::Url(url));
                    }
                }
                Msg::Hotkey { keys } => {
                    let Some(r) = self.running.get_mut(&plugin) else { continue };
                    if r.asks.fresh(now) && r.asks.hotkeys > 0 {
                        r.asks.hotkeys -= 1;
                        out.wants.push(Want::Hotkey(keys));
                    }
                }
                Msg::Toast { text } => {
                    let Some(r) = self.running.get_mut(&plugin) else { continue };
                    if r.asks.noticed.is_none_or(|at| now.saturating_duration_since(at) >= NOTICE_PAUSE) {
                        r.asks.noticed = Some(now);
                        out.wants.push(Want::Notice(text.chars().take(NOTICE_MAX).collect()));
                    }
                }
                Msg::Log { text } => tracing::debug!("plugin {plugin}: {}", text.chars().take(NOTICE_MAX).collect::<String>()),
                Msg::ToPlugin { .. } | Msg::ToPage { .. } => {}
                // The D200 has nothing to show for it.
                Msg::Alert { .. } => {}
            }
        }
        for (actionid, (plugin, entry)) in newest {
            // Only the plugin that has this key may draw it; anything else is out of date.
            let wanted = self.shown.iter().any(|s| s.plugin == plugin && s.ctx.actionid == actionid && s.ctx.action == entry.ctx.action);
            let (true, Some(r), Some(painter)) = (wanted, self.running.get(&plugin), &self.painter) else { continue };
            painter.draw(Job { actionid, plugin: r.plugin.clone(), action: entry.ctx.action, picture: entry.picture, text: entry.text });
        }
        for (job, picture) in self.painter.as_ref().map(Painter::done).unwrap_or_default() {
            // The key may have changed while the picture was drawn.
            let Some(s) = self.shown.iter().find(|s| s.plugin == job.plugin.id && s.ctx.actionid == job.actionid && s.ctx.action == job.action) else { continue };
            let mut view = self.views.get(&job.actionid).cloned().unwrap_or_else(|| key_view(&s.def, 0));
            if picture.is_some() {
                view.icon = picture;
            }
            view.text = job.text.unwrap_or_else(|| s.def.title.clone());
            if self.views.get(&job.actionid) != Some(&view) {
                self.views.insert(job.actionid, view.clone());
                out.views.push((s.key, s.ctx.action.clone(), view));
            }
        }
        out.views.sort_by_key(|(k, _, _)| *k);
        out.saves = self.due_saves(now);
        out
    }

    /// Notices plugins that ended and starts them again when their pause is over.
    fn watch(&mut self, now: Instant) {
        let mut due = Vec::new();
        for (id, r) in &mut self.running {
            if r.child.as_mut().is_some_and(|c| c.exited()) {
                r.child = None;
                r.connected = false;
                let past = self.past.entry(id.clone()).or_default();
                r.again = past.restart.next(now);
                if let Some(server) = &self.server {
                    server.forget(id);
                }
                // The next run never saw these keys go down.
                self.pressed.retain(|_, (p, ..)| p != id);
                match r.again {
                    // A plugin that crashes now and then must not fill the log.
                    Some(_) if past.warned < RESTART_LINES => {
                        past.warned += 1;
                        tracing::warn!("plugin {id} ended, starting it again");
                    }
                    Some(_) => tracing::debug!("plugin {id} ended, starting it again"),
                    None => tracing::warn!("plugin {id} keeps ending; left alone until deckd restarts"),
                }
            } else if r.child.is_none() && r.again.is_some_and(|at| now >= at) {
                due.push(id.clone());
            }
        }
        for id in due {
            self.start(&id, now);
        }
        self.rest();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testutil::temp;
    use std::cell::{Cell, RefCell};
    use std::net::TcpStream;
    use std::rc::Rc;
    use tungstenite::Message;

    const ID: &str = "dev.deckd.test.demo";
    const ONE: &str = "dev.deckd.test.demo.one";
    const K: KeyId = KeyId { col: 0, row: 0 };

    #[derive(Default)]
    struct Fake {
        started: Cell<usize>,
        alive: Cell<usize>,
        dead: Cell<bool>,
        port: Cell<u16>,
        fail: RefCell<bool>,
    }
    struct FakeChild(Rc<Fake>);
    impl Child for FakeChild {
        fn pid(&self) -> u32 { std::process::id() }
        fn exited(&mut self) -> bool { self.0.dead.get() }
    }
    impl Drop for FakeChild {
        fn drop(&mut self) { self.0.alive.set(self.0.alive.get() - 1) }
    }

    /// A host over a copy of the fixture plugin, switched on; processes are faked.
    fn host(tag: &str) -> (Host, Rc<Fake>) {
        let root = temp(tag);
        let from = std::path::Path::new("tests/fixtures/plugins/demo.ulanziPlugin");
        for f in ["manifest.json", "plugin/app.js", "assets/on.png"] {
            let to = root.join("demo.ulanziPlugin").join(f);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(from.join(f), to).unwrap();
        }
        std::fs::write(root.join("state.json"), format!(r#"{{"enabled":["{ID}"]}}"#)).unwrap();
        let fake = Rc::new(Fake::default());
        let mut h = Host::new(root, String::new());
        let f = fake.clone();
        h.spawn = Box::new(move |_, port| {
            f.started.set(f.started.get() + 1);
            anyhow::ensure!(!*f.fail.borrow(), "no Node.js");
            f.alive.set(f.alive.get() + 1);
            f.dead.set(false);
            f.port.set(port);
            Ok(Box::new(FakeChild(f.clone())) as Box<dyn Child>)
        });
        (h, fake)
    }

    fn def() -> KeyDef {
        KeyDef { action: ONE.into(), param: json!({"n": 1}), title: "T".into(), font: Value::Null, icons: vec![] }
    }
    fn actions() -> Vec<String> {
        vec![ONE.to_string()]
    }
    fn on_screen() -> Vec<(KeyId, String, KeyDef)> {
        vec![(K, "page".into(), def())]
    }

    struct Plug(tungstenite::WebSocket<TcpStream>);
    impl Plug {
        fn connect(h: &mut Host) -> Plug {
            let port = h.port().expect("server");
            let tcp = TcpStream::connect(("127.0.0.1", port)).unwrap();
            tcp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let (ws, _) = tungstenite::client(format!("ws://127.0.0.1:{port}"), tcp).unwrap();
            let mut p = Plug(ws);
            p.say(json!({"cmd": "connected", "code": 0, "uuid": ID}));
            p
        }
        fn say(&mut self, v: Value) {
            self.0.send(Message::text(v.to_string())).unwrap();
        }
        fn hear(&mut self) -> Value {
            serde_json::from_str(self.0.read().unwrap().to_text().unwrap()).unwrap()
        }
        fn state(&mut self, actionid: &str, kind: u64, extra: (&str, Value), text: &str) {
            let mut item = json!({"uuid": ONE, "key": "0_0", "actionid": actionid, "type": kind, "textData": text, "showtext": !text.is_empty()});
            item[extra.0] = extra.1;
            self.say(json!({"cmd": "state", "uuid": ID, "param": {"statelist": [item]}}));
        }
    }
    /// Polls for a moment; everything that came out.
    fn settle(h: &mut Host) -> Poll {
        let mut all = Poll::default();
        for _ in 0..30 {
            let p = h.poll(Instant::now());
            all.views.extend(p.views);
            all.wants.extend(p.wants);
            all.saves.extend(p.saves);
            std::thread::sleep(Duration::from_millis(10));
        }
        all
    }
    /// Polls until a picture is there (the first one waits for the fonts).
    fn drawn(h: &mut Host) -> Poll {
        let since = Instant::now();
        let mut all = Poll::default();
        while all.views.is_empty() && since.elapsed() < Duration::from_secs(20) {
            all = settle(h);
        }
        all
    }

    /// A small SVG that takes seconds to draw.
    fn slow_svg() -> String {
        use base64::Engine;
        let mut svg = String::from(r##"<svg xmlns="http://www.w3.org/2000/svg" width="196" height="196"><defs><filter id="f"><feGaussianBlur stdDeviation="40"/></filter><rect id="u0" width="196" height="196" filter="url(#f)"/>"##);
        for n in 1..=5 {
            svg.push_str(&format!(r##"<g id="u{n}">{}</g>"##, format!(r##"<use href="#u{}"/>"##, n - 1).repeat(4)));
        }
        svg.push_str(r##"</defs><use href="#u5"/></svg>"##);
        base64::engine::general_purpose::STANDARD.encode(svg)
    }

    #[test]
    fn slow_picture_does_not_stop_the_deck_loop() {
        let (mut h, _f, mut p, id) = up("host-slow");
        p.state(&id, 1, ("data", json!(slow_svg())), "");
        std::thread::sleep(Duration::from_millis(200));
        let since = Instant::now();
        h.poll(Instant::now());
        assert!(since.elapsed() < Duration::from_millis(500), "{:?}", since.elapsed());
    }

    #[test]
    fn a_picture_for_another_action_is_ignored() {
        let (mut h, _f, mut p, id) = up("host-action");
        p.say(json!({"cmd": "state", "uuid": ID, "param": {"statelist": [{"uuid": "dev.deckd.test.demo.old", "key": "0_0", "actionid": id, "type": 0, "state": 1}]}}));
        assert!(settle(&mut h).views.is_empty());
    }

    /// Shown, connected, and its `add` read.
    fn up(tag: &str) -> (Host, Rc<Fake>, Plug, String) {
        let (mut h, f) = host(tag);
        h.show(&actions(), &on_screen(), Instant::now());
        let mut p = Plug::connect(&mut h);
        settle(&mut h);
        let add = p.hear();
        assert_eq!(add["cmd"], "add");
        let id = add["actionid"].as_str().unwrap().to_string();
        (h, f, p, id)
    }

    fn copy(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let target = to.join(e.file_name());
            if e.path().is_dir() {
                copy(&e.path(), &target);
            } else {
                std::fs::copy(e.path(), target).unwrap();
            }
        }
    }

    /// DECKD_TEST_PLUGIN: a copy of the system monitor plugin, renamed to dev.deckd.test.sysmon.
    #[test]
    #[ignore = "needs Node.js and a plugin: DECKD_TEST_PLUGIN=<folder> cargo test real_plugin_draws -- --ignored"]
    fn real_plugin_draws() {
        let from = PathBuf::from(std::env::var_os("DECKD_TEST_PLUGIN").expect("DECKD_TEST_PLUGIN"));
        let root = temp("host-real");
        copy(&from, &root.join("test.ulanziPlugin"));
        std::fs::write(root.join("state.json"), r#"{"enabled":["dev.deckd.test.sysmon"]}"#).unwrap();
        let keys: Vec<(KeyId, String, KeyDef)> = ["cpu", "gpu", "mute"].iter().enumerate().map(|(i, m)| {
            let def = KeyDef { action: format!("dev.deckd.test.sysmon.{m}"), ..def() };
            (KeyId { col: i as u8, row: 0 }, "page".to_string(), def)
        }).collect();
        let actions: Vec<String> = keys.iter().map(|(_, _, d)| d.action.clone()).collect();
        let mut h = Host::new(root, String::new());
        let since = Instant::now();
        h.show(&actions, &keys, since);
        let mut drawn = std::collections::BTreeMap::new();
        while drawn.len() < 3 && since.elapsed() < Duration::from_secs(10) {
            drawn.extend(h.poll(Instant::now()).views.into_iter().map(|(k, _, v)| (k, v)));
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(drawn.len(), 3, "every key got a picture");
        assert!(drawn.values().all(|v| v.icon.as_ref().is_some_and(|(ext, b)| ext == "png" && b.get(1..4) == Some(b"PNG"))));
        for (key, view) in &drawn {
            std::fs::write(from.parent().unwrap().join(format!("key-{key}.png")), &view.icon.as_ref().unwrap().1).unwrap();
        }
        // Leaving the page and coming back draws again.
        h.show(&actions, &[], Instant::now());
        std::thread::sleep(Duration::from_millis(500));
        h.poll(Instant::now());
        h.show(&actions, &keys, Instant::now());
        let again = Instant::now();
        let mut back = 0;
        while back == 0 && again.elapsed() < Duration::from_secs(8) {
            back = h.poll(Instant::now()).views.len();
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(back > 0, "pictures after coming back");
        drop(h);
    }

    #[test]
    fn nothing_runs_without_a_used_plugin() {
        let (mut h, f) = host("host-idle");
        h.show(&["other.action".into()], &[], Instant::now());
        assert!(h.idle() && h.port().is_none());
        assert_eq!(f.started.get(), 0);
    }

    #[test]
    fn visible_key_is_added_after_connect_and_cleared_on_leave() {
        let (mut h, f) = host("host-add");
        h.show(&actions(), &on_screen(), Instant::now());
        assert_eq!((f.started.get(), f.port.get()), (1, h.port().unwrap()));
        let mut p = Plug::connect(&mut h);
        settle(&mut h);
        let add = p.hear();
        assert_eq!((add["cmd"].as_str(), add["uuid"].as_str(), add["key"].as_str(), &add["param"]), (Some("add"), Some(ONE), Some("0_0"), &json!({"n": 1})));
        h.show(&actions(), &on_screen(), Instant::now());
        h.show(&actions(), &[], Instant::now());
        let clear = p.hear();
        assert_eq!(clear["cmd"], "clear", "an unchanged page says nothing");
        assert_eq!(clear["param"][0]["actionid"], add["actionid"]);
        h.show(&actions(), &on_screen(), Instant::now());
        assert_eq!(p.hear()["cmd"], "add");
        assert_eq!(f.started.get(), 1);
    }

    #[test]
    fn press_sends_events_to_its_key_only() {
        let (mut h, _f, mut p, id) = up("host-press");
        assert!(!h.press(KeyId { col: 1, row: 0 }, true));
        assert!(h.press(K, true));
        h.show(&actions(), &[], Instant::now());
        h.press(K, false);
        let heard: Vec<_> = (0..4).map(|_| p.hear()).collect();
        assert_eq!(heard.iter().map(|m| m["cmd"].as_str().unwrap()).collect::<Vec<_>>(), ["keydown", "run", "clear", "keyup"]);
        assert_eq!(heard[3]["actionid"], id.as_str());
    }

    #[test]
    fn state_becomes_view_newest_wins() {
        let (mut h, _f, mut p, id) = up("host-state");
        p.state(&id, 0, ("state", json!(1)), "old");
        p.state(&id, 0, ("state", json!(1)), "new");
        let out = drawn(&mut h);
        let (key, action, view) = out.views.last().unwrap().clone();
        assert_eq!((key, action.as_str()), (K, ONE));
        assert_eq!((view.text.as_str(), view.icon.unwrap().0.as_str()), ("new", "png"));
        p.state(&id, 0, ("state", json!(1)), "new");
        assert!(settle(&mut h).views.is_empty(), "nothing changed");
    }

    #[test]
    fn stale_context_is_ignored() {
        let (mut h, _f, mut p, id) = up("host-stale");
        h.show(&actions(), &[], Instant::now());
        p.state(&id, 0, ("state", json!(1)), "late");
        p.state("someoneelse", 0, ("state", json!(1)), "x");
        assert!(settle(&mut h).views.is_empty());
    }

    #[test]
    fn settings_are_answered() {
        let (mut h, _f, mut p, id) = up("host-settings");
        p.say(json!({"cmd": "setSettings", "uuid": ONE, "key": "0_0", "actionid": id, "settings": {"n": 2}}));
        p.say(json!({"cmd": "getSettings", "uuid": ONE, "key": "0_0", "actionid": id}));
        p.say(json!({"cmd": "setGlobalSettings", "uuid": ID, "settings": {"g": 1}}));
        p.say(json!({"cmd": "getGlobalSettings", "uuid": ID}));
        settle(&mut h);
        let a = p.hear();
        assert_eq!((a["cmd"].as_str(), &a["settings"]), (Some("didReceiveSettings"), &json!({"n": 2})));
        let g = p.hear();
        assert_eq!((g["cmd"].as_str(), &g["settings"]), (Some("didReceiveGlobalSettings"), &json!({"g": 1})));
    }

    fn set(p: &mut Plug, id: &str, settings: Value) {
        p.say(json!({"cmd": "setSettings", "uuid": ONE, "key": "0_0", "actionid": id, "settings": settings}));
    }
    fn saved(n: u64) -> Save {
        Save { page: "page".into(), key: K, action: ONE.into(), param: json!({"n": n}) }
    }

    #[test]
    fn set_settings_is_offered_for_saving_once() {
        let (mut h, _f, mut p, id) = up("host-save");
        set(&mut p, &id, json!({"n": 2}));
        assert_eq!(settle(&mut h).saves, [saved(2)]);
        set(&mut p, &id, json!({"n": 2}));
        assert!(h.poll(Instant::now() + Duration::from_secs(5)).saves.is_empty());
        assert!(settle(&mut h).saves.is_empty());
    }

    #[test]
    fn unchanged_settings_are_not_saved() {
        let (mut h, _f, mut p, id) = up("host-same");
        set(&mut p, &id, json!({"n": 1}));
        assert!(settle(&mut h).saves.is_empty());
    }

    #[test]
    fn saves_are_thinned_to_one_a_second() {
        let (mut h, _f, mut p, id) = up("host-thin");
        set(&mut p, &id, json!({"n": 2}));
        assert_eq!(settle(&mut h).saves.len(), 1);
        set(&mut p, &id, json!({"n": 3}));
        set(&mut p, &id, json!({"n": 4}));
        assert!(settle(&mut h).saves.is_empty(), "too soon");
        // Also when the key left the screen meanwhile.
        h.show(&actions(), &[], Instant::now());
        assert_eq!(h.poll(Instant::now() + Duration::from_secs(2)).saves, [saved(4)]);
    }

    fn shown_with(n: u64) -> Vec<(KeyId, String, KeyDef)> {
        vec![(K, "page".into(), KeyDef { param: json!({"n": n}), ..def() })]
    }

    #[test]
    fn reload_with_the_saved_param_sends_nothing() {
        let (mut h, _f, mut p, id) = up("host-echo");
        set(&mut p, &id, json!({"n": 2}));
        settle(&mut h);
        h.show(&actions(), &shown_with(2), Instant::now());
        h.press(K, true);
        let heard = p.hear();
        assert_eq!((heard["cmd"].as_str(), &heard["param"]), (Some("keydown"), &json!({"n": 2})));
    }

    #[test]
    fn param_edited_elsewhere_is_told_as_new_settings() {
        let (mut h, _f, mut p, id) = up("host-edited");
        set(&mut p, &id, json!({"n": 2}));
        settle(&mut h);
        h.show(&actions(), &shown_with(7), Instant::now());
        let heard = p.hear();
        assert_eq!((heard["cmd"].as_str(), heard["actionid"].as_str(), &heard["settings"]), (Some("didReceiveSettings"), Some(id.as_str()), &json!({"n": 7})));
        h.press(K, true);
        assert_eq!(p.hear()["param"], json!({"n": 7}));
    }

    #[test]
    fn global_settings_survive_a_new_host() {
        let (mut h, _f, mut p, _) = up("host-global");
        p.say(json!({"cmd": "setGlobalSettings", "uuid": ID, "settings": {"g": 1}}));
        settle(&mut h);
        let root = h.root.clone();
        drop(h);
        assert_eq!(store::global(&root).get(ID), Some(&json!({"g": 1})));
        assert!(store::enabled(&root, &mut Default::default()).contains(ID));
        let mut h = Host::new(root, String::new());
        h.spawn = Box::new(|_, _| Ok(Box::new(FakeChild(Rc::new(Fake { alive: Cell::new(1), ..Default::default() }))) as Box<dyn Child>));
        h.show(&actions(), &[], Instant::now());
        let mut p = Plug::connect(&mut h);
        p.say(json!({"cmd": "getGlobalSettings", "uuid": ID}));
        settle(&mut h);
        assert_eq!(p.hear()["settings"], json!({"g": 1}));
    }

    #[test]
    fn asks_of_the_pc_need_a_press_and_are_limited() {
        let (mut h, _f, mut p, _) = up("host-wants");
        let ask = |p: &mut Plug| {
            p.say(json!({"cmd": "openurl", "url": "file:///c:/x.exe"}));
            p.say(json!({"cmd": "openurl", "url": "HTTPS://example.org"}));
            p.say(json!({"cmd": "openurl", "url": "https://example.org/2"}));
            for _ in 0..20 {
                p.say(json!({"cmd": "hotkey", "keylist": "k"}));
            }
        };
        ask(&mut p);
        assert!(settle(&mut h).wants.is_empty(), "nobody pressed anything");
        h.press(K, true);
        ask(&mut p);
        let wants = settle(&mut h).wants;
        assert_eq!(wants[0], Want::Url("HTTPS://example.org".into()), "web addresses only, one per press");
        assert_eq!(wants.len(), 1 + 8);
        for _ in 0..5 {
            p.say(json!({"cmd": "toast", "msg": "x".repeat(500)}));
        }
        assert_eq!(settle(&mut h).wants, [Want::Notice("x".repeat(200))], "one notice at a time");
    }

    #[test]
    fn dead_process_restarts_then_gives_up() {
        let (mut h, f) = host("host-restart");
        let mut now = Instant::now();
        h.show(&actions(), &on_screen(), now);
        for n in 2..=4 {
            f.dead.set(true);
            h.poll(now);
            assert_eq!(f.alive.get(), 0);
            now += Duration::from_secs(40);
            h.poll(now);
            assert_eq!(f.started.get(), n);
        }
        f.dead.set(true);
        h.poll(now);
        h.poll(now + Duration::from_secs(100));
        assert_eq!(f.started.get(), 4);
    }

    /// Lets the plugin die and polls through the pause that follows.
    fn die(h: &mut Host, f: &Fake, now: &mut Instant, ran: u64) {
        *now += Duration::from_secs(ran);
        f.dead.set(true);
        h.poll(*now);
        *now += Duration::from_secs(40);
        h.poll(*now);
    }

    #[test]
    fn each_restart_writes_one_line() {
        let (mut h, f) = host("host-lines");
        let mut now = Instant::now();
        let log = crate::plugins::logged(|| {
            h.show(&actions(), &on_screen(), now);
            for _ in 0..4 {
                die(&mut h, &f, &mut now, 0);
            }
        });
        assert_eq!(log.lines().count(), 5, "started, three restarts, given up: {log}");
    }

    #[test]
    fn rare_crashes_are_restarted_without_filling_the_log() {
        let (mut h, f) = host("host-rare");
        let mut now = Instant::now();
        let log = crate::plugins::logged(|| {
            h.show(&actions(), &on_screen(), now);
            for _ in 0..8 {
                die(&mut h, &f, &mut now, 400);
            }
        });
        assert_eq!(f.started.get(), 9);
        assert_eq!(log.lines().count(), 4, "{log}");
    }

    #[test]
    fn a_plugin_that_gave_up_stays_off_and_frees_server_and_fonts() {
        let (mut h, f) = host("host-gaveup");
        let mut now = Instant::now();
        h.show(&actions(), &on_screen(), now);
        for _ in 0..4 {
            die(&mut h, &f, &mut now, 0);
        }
        assert!(h.port().is_none() && h.painter.is_none());
        h.show(&[], &[], now);
        h.show(&actions(), &on_screen(), now + Duration::from_secs(1000));
        assert_eq!(f.started.get(), 4);
        assert!(h.port().is_none());
    }

    #[test]
    fn held_keys_are_released_when_the_deck_goes() {
        let (mut h, _f, mut p, _) = up("host-release");
        h.press(K, true);
        h.release();
        let heard: Vec<_> = (0..3).map(|_| p.hear()["cmd"].as_str().unwrap().to_string()).collect();
        assert_eq!(heard, ["keydown", "run", "keyup"]);
        assert!(!h.press(K, false), "nothing is held any more");
    }

    #[test]
    fn a_plugin_that_ends_forgets_held_keys() {
        let (mut h, f, _p, _) = up("host-held-dead");
        h.press(K, true);
        f.dead.set(true);
        h.poll(Instant::now());
        assert!(!h.press(K, false), "the next run never saw the key go down");
        let (mut h, _f, _p, _) = up("host-held-gone");
        h.press(K, true);
        h.show(&[], &[], Instant::now());
        assert!(!h.press(K, false));
    }

    #[test]
    fn unused_plugin_is_ended() {
        let (mut h, f, _p, _) = up("host-unused");
        h.show(&[], &[], Instant::now());
        assert!(h.idle());
        assert_eq!(f.alive.get(), 0);
    }

    #[test]
    fn no_node_gives_up_quietly() {
        let (mut h, f) = host("host-nonode");
        *f.fail.borrow_mut() = true;
        let mut now = Instant::now();
        h.show(&actions(), &on_screen(), now);
        for _ in 0..6 {
            now += Duration::from_secs(40);
            h.poll(now);
        }
        assert_eq!(f.started.get(), 4);
    }
}
