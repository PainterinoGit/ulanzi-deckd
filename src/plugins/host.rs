//! Runs the plugins the profile uses and keeps their pictures. Without one: no server, no process, no fonts.
use super::icon::{Job, Painter};
use super::proto::{self, Ctx, Entry, Msg, Picture};
use super::server::{From, Server};
use super::{browser, elgato, native, process, store, Plugin};
use crate::device::KeyView;
use crate::key::KeyId;
use crate::profile::KeyDef;
use crate::render::key_view;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const NOTICE_MAX: usize = 200;
/// Web addresses one opened settings page may open (help and login links).
const PAGE_URLS: u8 = 3;
/// A key's settings; the editor can only save a profile of a few MB.
const PARAM_MAX: usize = 256 * 1024;
/// A settings page the editor no longer asks for is gone (window closed).
const PAGE_KEPT: Duration = Duration::from_secs(30);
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
    /// Bytes it and its helpers hold.
    fn memory(&self) -> u64 {
        0
    }
    /// For a web page: how its connection is recognised.
    fn web(&self) -> Option<super::server::Web> {
        None
    }
    /// Bytes of the browser it shares with the other web pages.
    fn shared_memory(&self) -> Option<u64> {
        None
    }
    /// Why it ended, where it says.
    fn reason(&mut self) -> Option<String> {
        None
    }
    /// What it listens on; its settings page may talk to that.
    fn ports(&self) -> Vec<u16> {
        Vec::new()
    }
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
    /// Why it last ended or did not start.
    reason: Option<String>,
}

/// What a plugin saved for one key: not yet offered, and when and what was offered last.
#[derive(Default)]
struct Saving {
    next: Option<Save>,
    last: Option<Value>,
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
#[derive(Clone)]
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
    /// The keys last said to be on screen, to arrange them again after a rescan.
    visible: Vec<(KeyId, String, KeyDef)>,
    /// The key whose settings page the editor shows; on screen or not.
    editing: Option<Shown>,
    /// When saves were last handed out.
    flushed: Option<Instant>,
    /// When the page last opened a web address, and how many it has.
    page_opened: Option<Instant>,
    page_urls: u8,
    /// The page's origin and when the editor last asked for it.
    page_seen: Option<(String, Instant)>,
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
    /// Which state an Elgato key is in, per key place and action.
    states: HashMap<(String, String), usize>,
    /// Pictures made between two polls.
    fresh: Vec<(KeyId, String, KeyView)>,
}

impl Drop for Host {
    fn drop(&mut self) {
        self.write_global();
    }
}

/// Only web addresses are opened.
fn web(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

fn spawn(node: String) -> Spawn {
    let data = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(r"deckd\plugin-browser");
    let mut shared = browser::Browser::new(std::env::current_exe().unwrap_or_default(), data);
    Box::new(move |plugin, port| {
        if plugin.html {
            return Ok(Box::new(shared.open(plugin, port)?) as Box<dyn Child>);
        }
        let found = if plugin.exe() {
            None
        } else {
            let path = std::env::var("PATH").unwrap_or_default();
            Some(process::find_node(&node, &path, &process::ulanzi_nodes())
                .ok_or_else(|| anyhow::anyhow!("no Node.js found (set [plugins] node in deckd.toml)"))?)
        };
        Ok(Box::new(process::Process::spawn(found.as_deref(), plugin, port)?) as Box<dyn Child>)
    })
}

impl Child for process::Process {
    fn memory(&self) -> u64 {
        process::Process::memory(self)
    }
    fn pid(&self) -> u32 {
        process::Process::pid(self)
    }
    fn exited(&mut self) -> bool {
        process::Process::exited(self)
    }
    fn ports(&self) -> Vec<u16> {
        process::Process::ports(self)
    }
}

/// `message` as the answer to the request `id`.
fn answer(message: String, id: Value) -> String {
    match serde_json::from_str::<Value>(&message) {
        Ok(mut m) if !id.is_null() => {
            m["id"] = id;
            m.to_string()
        }
        _ => message,
    }
}

impl Host {
    pub fn new(root: PathBuf, node: String) -> Host {
        Host {
            spawn: spawn(node), root, found: Vec::new(), enabled: Default::default(), actions: None,
            running: BTreeMap::new(), past: HashMap::new(), warned: Default::default(), server: None, painter: None, shown: Vec::new(), visible: Vec::new(), editing: None, flushed: None, page_opened: None, page_urls: 0, page_seen: None, views: HashMap::new(),
            settings: HashMap::new(), saving: HashMap::new(), global: HashMap::new(), unsaved_global: Default::default(), global_written: None, pressed: HashMap::new(), states: HashMap::new(), fresh: Vec::new(),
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

    fn elgato(&self, plugin: &str) -> bool {
        self.running.get(plugin).is_some_and(|r| r.plugin.elgato)
    }

    fn state(&self, s: &Shown) -> usize {
        self.states.get(&(s.ctx.actionid.clone(), s.ctx.action.clone())).copied().unwrap_or(0)
    }

    /// The message in the words the plugin speaks.
    fn words(&self, plugin: &str, message: String) -> Vec<String> {
        if !self.elgato(plugin) {
            return vec![message];
        }
        elgato::outgoing(&message, |id| self.shown.iter().chain(self.editing.as_ref()).find(|s| s.ctx.actionid == id).map_or(0, |s| self.state(s)))
    }

    fn send(&self, plugin: &str, message: String) {
        if let Some(server) = &self.server {
            for m in self.words(plugin, message) {
                server.send(plugin, m);
            }
        }
    }

    /// An Elgato key shows the picture of its state without being asked; a picture the user gave the key wins.
    fn show_state(&mut self, s: &Shown) {
        let state = self.state(s);
        let mut view = key_view(&s.def, state);
        if view.icon.is_some() {
            if let Some(before) = self.views.get(&s.ctx.actionid) {
                view.text = before.text.clone();
            }
            self.views.insert(s.ctx.actionid.clone(), view.clone());
            self.fresh.push((s.key, s.ctx.action.clone(), view));
        } else if let (Some(r), Some(painter)) = (self.running.get(&s.plugin), &self.painter) {
            painter.draw(Job { actionid: s.ctx.actionid.clone(), plugin: r.plugin.clone(), action: s.ctx.action.clone(), picture: Picture::State(state), text: None });
        }
    }

    /// How many states the key's action has, and whether a press switches them.
    fn states_of(&self, s: &Shown) -> (usize, bool) {
        let action = self.running.get(&s.plugin).and_then(|r| r.plugin.actions.iter().find(|a| a.uuid == s.ctx.action));
        action.map_or((0, false), |a| (a.states.len(), a.toggles))
    }

    fn set_state(&mut self, s: &Shown, state: usize) {
        if state >= self.states_of(s).0 {
            return;
        }
        self.states.insert((s.ctx.actionid.clone(), s.ctx.action.clone()), state);
        if self.shown.iter().any(|k| k.ctx == s.ctx) {
            self.show_state(s);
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
            if self.editing.as_ref().is_some_and(|e| e.plugin == id) {
                self.close_page();
            }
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
        self.visible = visible.to_vec();
        self.arrange(visible);
    }

    /// The Plugins view changed the folder or a switch: look again, end what is off, start what is on.
    pub fn rescan(&mut self, now: Instant) {
        self.write_global();
        let Some(actions) = self.actions.take() else { return };
        // What did not start gets a fresh try: Node.js may be there now, or the switch was just turned again.
        self.running.retain(|_, r| r.child.is_some());
        self.past.retain(|id, _| self.running.contains_key(id));
        let visible = std::mem::take(&mut self.visible);
        self.show(&actions, &visible, now);
    }

    /// Per started plugin: ID, "running", "starting" or "failed", its memory in bytes and, when failed, why. The
    /// browser the web pages share comes once, without an ID.
    pub fn report(&self) -> Vec<(String, &'static str, u64, Option<String>)> {
        let browser = self.running.values().find_map(|r| r.child.as_ref().and_then(|c| c.shared_memory()));
        self.running.iter().map(|(id, r)| {
            let past = self.past.get(id);
            let failed = past.is_some_and(|p| p.restart.gave_up());
            let state = if failed { "failed" } else if r.connected { "running" } else { "starting" };
            (id.clone(), state, r.child.as_ref().map_or(0, |c| c.memory()), past.filter(|_| failed).and_then(|p| p.reason.clone()))
        }).chain(browser.map(|bytes| (String::new(), "browser", bytes, None))).collect()
    }

    fn start(&mut self, id: &str, now: Instant) {
        let (Some(server), Some(r)) = (&self.server, self.running.get_mut(id)) else { return };
        // A restart was announced when the plugin ended.
        let retry = r.again.take().is_some();
        let past = self.past.entry(id.to_string()).or_default();
        match (self.spawn)(&r.plugin, server.port()) {
            Ok(child) => {
                match child.web() {
                    Some(web) => server.allow_web(id, web),
                    None => server.allow(id, child.pid()),
                }
                r.child = Some(child);
                past.restart.began(now);
                if !retry {
                    tracing::info!("plugin {id} started");
                }
            }
            Err(e) => {
                past.reason = Some(e.to_string());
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
        // Another action now sits where the edited key was.
        if self.editing.as_ref().is_some_and(|e| visible.iter().any(|(key, page, def)| *key == e.key && *page == e.page && def.action != e.ctx.action)) {
            self.close_page();
        }
        let edited_id = self.editing.as_ref().map(|e| e.ctx.actionid.clone());
        // The plugin keeps the edited key also off screen, and already has it when it comes on.
        let kept = |s: &Shown| edited_id.as_deref() == Some(s.ctx.actionid.as_str());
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
        for s in &left {
            self.views.remove(&s.ctx.actionid);
        }
        let mut clear: BTreeMap<&str, Vec<Ctx>> = BTreeMap::new();
        for s in left.iter().filter(|s| !kept(s)) {
            clear.entry(&s.plugin).or_default().push(s.ctx.clone());
        }
        for (plugin, keys) in clear {
            self.send(plugin, proto::clear(&keys));
        }
        let mut edited = Vec::new();
        for (i, s) in self.shown.iter().enumerate() {
            let Some(before) = old.iter().find(|o| same(o, s)) else { continue };
            let echo = self.saving.get(&(s.plugin.clone(), s.ctx.actionid.clone())).and_then(|v| v.last.as_ref()).is_some_and(|p| *p == s.def.param);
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
        for s in self.shown.iter().filter(|n| !old.iter().any(|o| same(o, n)) && !kept(n)) {
            // Not connected yet: the keys are added when it is.
            self.send(&s.plugin, proto::add(&s.ctx, &self.param(s)));
        }
        let came: Vec<Shown> = self.shown.iter().filter(|n| !old.iter().any(|o| same(o, n)) && self.elgato(&n.plugin)).cloned().collect();
        for s in came {
            self.show_state(&s);
        }
    }

    fn tell_settings(&self, s: &Shown) {
        self.send(&s.plugin, self.settings_message(s));
    }

    /// The key a plugin knows as `actionid`.
    fn known(&self, plugin: &str, actionid: &str) -> Option<Shown> {
        self.shown.iter().chain(self.editing.as_ref()).find(|s| s.plugin == plugin && s.ctx.actionid == actionid).cloned()
    }

    fn send_page(&self, message: String) {
        let plugin = self.editing.as_ref().map(|e| e.plugin.as_str()).unwrap_or_default();
        if let Some(server) = &self.server {
            for m in self.words(plugin, message) {
                server.send_page(m);
            }
        }
    }

    /// Elgato plugins are told when their settings page comes and goes.
    fn tell_page(&self, s: &Shown, cmd: &str) {
        if self.elgato(&s.plugin) {
            self.send(&s.plugin, json!({"cmd": cmd, "uuid": s.ctx.action, "actionid": s.ctx.actionid}).to_string());
        }
    }

    fn settings_message(&self, s: &Shown) -> String {
        json!({"cmd": "didReceiveSettings", "uuid": s.ctx.action, "key": s.ctx.key, "actionid": s.ctx.actionid, "settings": self.param(s)}).to_string()
    }

    fn global_message(&self, plugin: &str) -> String {
        json!({"cmd": "didReceiveGlobalSettings", "uuid": plugin, "settings": self.global.get(plugin).unwrap_or(&Value::Null)}).to_string()
    }

    fn keep_global(&mut self, plugin: &str, settings: Value) {
        if self.global.get(plugin) != Some(&settings) {
            self.global.insert(plugin.to_string(), settings);
            self.unsaved_global.insert(plugin.to_string());
        }
    }

    /// A plugin's settings for the key `s`.
    fn keep(&mut self, s: &Shown, settings: Value) {
        if settings.to_string().len() > PARAM_MAX {
            if self.warned.insert(self.root.join(&s.plugin).join("oversized")) {
                tracing::warn!("plugin {}: settings of a key are too big and not kept", s.plugin);
            }
            return;
        }
        let at = (s.plugin.clone(), s.ctx.actionid.clone());
        let save = Save { page: s.page.clone(), key: s.key, action: s.ctx.action.clone(), param: settings.clone() };
        let saving = self.saving.entry(at.clone()).or_default();
        let known = saving.last.as_ref().unwrap_or(&s.def.param);
        saving.next = (*known != settings).then_some(save);
        self.settings.insert(at, settings);
    }

    /// Saves whose pause is over; global settings go straight into `state.json`.
    fn due_saves(&mut self, now: Instant) -> Vec<Save> {
        if !self.unsaved_global.is_empty() && self.global_written.is_none_or(|t| now.saturating_duration_since(t) >= SAVE_PAUSE) {
            self.global_written = Some(now);
            self.write_global();
        }
        // One pause for all keys: they share one file.
        if self.flushed.is_some_and(|t| now.saturating_duration_since(t) < SAVE_PAUSE) {
            return Vec::new();
        }
        let mut due = Vec::new();
        for saving in self.saving.values_mut() {
            if let Some(save) = saving.next.take() {
                saving.last = Some(save.param.clone());
                due.push(save);
            }
        }
        if !due.is_empty() {
            self.flushed = Some(now);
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
        if let Some(s) = self.known(&plugin, &ctx.actionid).filter(|s| s.ctx.action == ctx.action) {
            let (count, toggles) = self.states_of(&s);
            if toggles {
                self.set_state(&s, (self.state(&s) + 1) % count);
            }
        }
        true
    }

    /// True while there is a process to listen to.
    pub fn active(&self) -> bool {
        self.server.is_some()
    }

    /// The editor shows the settings page of this key; `origin`: where it is served from. Returns the port.
    /// Asking again keeps the page; without that it ends after `PAGE_KEPT`.
    pub fn open_page(&mut self, page: &str, key: KeyId, def: &KeyDef, origin: &str) -> anyhow::Result<Vec<u16>> {
        let same = self.editing.as_ref().is_some_and(|e| e.page == page && e.key == key && e.ctx.action == def.action)
            && self.page_seen.as_ref().is_some_and(|(o, _)| o == origin);
        if let (true, Some(port)) = (same, self.server.as_ref().map(Server::port)) {
            self.page_seen = Some((origin.to_string(), Instant::now()));
            self.refresh_page(def);
            let plugin = self.editing.as_ref().map(|e| e.plugin.clone()).unwrap_or_default();
            return Ok(self.page_ports(port, &plugin));
        }
        self.close_page();
        self.page_urls = 0;
        let plugin = self.running.values().find(|r| r.plugin.actions.iter().any(|a| a.uuid == def.action)).filter(|r| r.child.is_some());
        let (Some(plugin), Some(server)) = (plugin.map(|r| r.plugin.id.clone()), &self.server) else { anyhow::bail!("the plugin is not running") };
        let slot = key.to_string();
        let ctx = Ctx { action: def.action.clone(), actionid: proto::actionid(page, &slot), key: slot };
        server.open_page(super::server::Page { origin: origin.to_string(), ctx: ctx.clone() });
        let port = server.port();
        let edited = Shown { key, page: page.to_string(), plugin, ctx, def: def.clone() };
        let at = (edited.plugin.clone(), edited.ctx.actionid.clone());
        // With nothing waiting to be written, the profile is right.
        if self.saving.get(&at).is_none_or(|s| s.next.is_none()) {
            self.settings.remove(&at);
            self.saving.remove(&at);
        }
        if !self.shown.iter().any(|s| s.ctx.actionid == edited.ctx.actionid) {
            self.send(&edited.plugin, proto::add(&edited.ctx, &self.param(&edited)));
        }
        let ports = self.page_ports(port, &edited.plugin);
        self.editing = Some(edited);
        self.page_seen = Some((origin.to_string(), Instant::now()));
        Ok(ports)
    }

    /// The plugin server first, then what the plugin itself listens on.
    fn page_ports(&self, port: u16, plugin: &str) -> Vec<u16> {
        let own = self.running.get(plugin).and_then(|r| r.child.as_ref()).map(|c| c.ports()).unwrap_or_default();
        std::iter::once(port).chain(own).collect()
    }

    /// The profile may have other settings for the edited key by now.
    fn refresh_page(&mut self, def: &KeyDef) {
        let Some(edited) = self.editing.as_mut().filter(|e| e.def.param != def.param) else { return };
        edited.def = def.clone();
        let edited = edited.clone();
        let at = (edited.plugin.clone(), edited.ctx.actionid.clone());
        if self.saving.get(&at).and_then(|s| s.last.as_ref()).is_some_and(|p| *p == def.param) {
            return;
        }
        self.settings.remove(&at);
        self.saving.remove(&at);
        self.tell_settings(&edited);
        self.send_page(self.settings_message(&edited));
    }

    pub fn close_page(&mut self) {
        self.page_seen = None;
        let Some(edited) = self.editing.take() else { return };
        if let Some(server) = &self.server {
            server.close_page();
        }
        self.tell_page(&edited, "pageGone");
        if !self.shown.iter().any(|s| s.ctx.actionid == edited.ctx.actionid) {
            self.send(&edited.plugin, proto::clear(std::slice::from_ref(&edited.ctx)));
        }
    }

    /// One message of the open settings page: it speaks for its own key only.
    fn page_message(&mut self, msg: Msg, now: Instant, out: &mut Poll) {
        let Some(s) = self.editing.clone() else { return };
        let own = |ctx: &Ctx| ctx.fits(&s.ctx);
        match msg {
            Msg::Connected { .. } => {
                self.send_page(proto::add(&s.ctx, &self.param(&s)));
                self.send_page(self.settings_message(&s));
                self.tell_page(&s, "pageShown");
            }
            Msg::ToPlugin { payload, .. } => self.send(&s.plugin, proto::to_plugin(&s.ctx, &payload)),
            Msg::GetSettings { ctx, id } if own(&ctx) => self.send_page(answer(self.settings_message(&s), id)),
            Msg::Settings { ctx, settings } if own(&ctx) => {
                self.keep(&s, settings);
                self.tell_settings(&s);
            }
            Msg::Param { ctx, param } if own(&ctx) => {
                self.keep(&s, param.clone());
                self.send(&s.plugin, proto::event("paramfromplugin", &s.ctx, &param));
            }
            Msg::Global { settings } => {
                self.keep_global(&s.plugin, settings);
                self.send(&s.plugin, self.global_message(&s.plugin));
            }
            Msg::GetGlobal { id } => self.send_page(answer(self.global_message(&s.plugin), id)),
            Msg::OpenUrl { url } => {
                if web(&url) && self.page_urls < PAGE_URLS && self.page_opened.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(1)) {
                    self.page_opened = Some(now);
                    self.page_urls += 1;
                    out.wants.push(Want::Url(url));
                }
            }
            Msg::Log { text } => tracing::debug!("settings page of {}: {}", s.plugin, text.chars().take(NOTICE_MAX).collect::<String>()),
            _ => {}
        }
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
        let mut out = Poll { views: std::mem::take(&mut self.fresh), ..Default::default() };
        self.watch(now);
        if self.page_seen.as_ref().is_some_and(|(_, at)| now.saturating_duration_since(*at) > PAGE_KEPT) {
            self.close_page();
        }
        // Of many pictures for one key only the newest is drawn.
        let mut newest: HashMap<String, (String, Entry)> = HashMap::new();
        for (from, msg) in self.server.as_ref().map(Server::poll).unwrap_or_default() {
            let From::Plugin(plugin) = from else {
                self.page_message(msg, now, &mut out);
                continue;
            };
            match msg {
                Msg::Connected { .. } => {
                    let Some(r) = self.running.get_mut(&plugin) else { continue };
                    r.connected = true;
                    if let (true, Some(server)) = (r.plugin.elgato, &self.server) {
                        server.send(&plugin, elgato::device_connected());
                    }
                    let off_screen = self.editing.iter().filter(|e| !self.shown.iter().any(|s| s.ctx.actionid == e.ctx.actionid));
                    for s in self.shown.iter().chain(off_screen).filter(|s| s.plugin == plugin) {
                        self.send(&plugin, proto::add(&s.ctx, &self.param(s)));
                    }
                }
                Msg::State(entries) => {
                    for e in entries {
                        newest.insert(e.ctx.actionid.clone(), (plugin.clone(), e));
                    }
                }
                Msg::Settings { ctx, settings: new } | Msg::Param { ctx, param: new } => {
                    if let Some(s) = self.known(&plugin, &ctx.actionid) {
                        self.keep(&s, new);
                        if self.editing.as_ref().is_some_and(|e| e.ctx.actionid == s.ctx.actionid) {
                            self.send_page(self.settings_message(&s));
                        }
                    }
                }
                Msg::GetSettings { ctx, id } => {
                    if let Some(s) = self.known(&plugin, &ctx.actionid) {
                        self.send(&plugin, answer(self.settings_message(&s), id));
                    }
                }
                Msg::Global { settings } => {
                    self.keep_global(&plugin, settings);
                    if self.editing.as_ref().is_some_and(|e| e.plugin == plugin) {
                        self.send_page(self.global_message(&plugin));
                    }
                }
                Msg::GetGlobal { id } => self.send(&plugin, answer(self.global_message(&plugin), id)),
                Msg::ToPage { ctx, payload } => {
                    if let Some(e) = self.editing.as_ref().filter(|e| e.plugin == plugin && e.ctx.actionid == ctx.actionid) {
                        self.send_page(proto::to_page(&e.ctx, &payload));
                    }
                }
                Msg::OpenUrl { url } => {
                    let Some(r) = self.running.get_mut(&plugin) else { continue };
                    if web(&url) && r.asks.fresh(now) && std::mem::take(&mut r.asks.url) {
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
                // Only a page talks to its plugin this way.
                Msg::ToPlugin { .. } => {}
                // The D200 has nothing to show for it.
                Msg::Alert { .. } => {}
                Msg::Image { actionid, picture } => {
                    let Some(s) = self.known(&plugin, &actionid) else { continue };
                    let picture = picture.unwrap_or_else(|| Picture::State(self.state(&s)));
                    newest.insert(actionid, (plugin.clone(), Entry { ctx: s.ctx, picture, text: None }));
                }
                Msg::SetState { actionid, state } => {
                    if let Some(s) = self.known(&plugin, &actionid) {
                        self.set_state(&s, state);
                    }
                }
                Msg::Title { actionid, text } => {
                    let Some(s) = self.known(&plugin, &actionid) else { continue };
                    let mut view = self.views.get(&actionid).cloned().unwrap_or_else(|| key_view(&s.def, 0));
                    view.text = if text.is_empty() { s.def.title.clone() } else { text.chars().take(NOTICE_MAX).collect() };
                    if self.shown.iter().any(|k| k.ctx.actionid == actionid) && self.views.get(&actionid) != Some(&view) {
                        self.views.insert(actionid, view.clone());
                        out.views.push((s.key, s.ctx.action.clone(), view));
                    }
                }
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
            // Elgato sends pictures and titles apart: a picture leaves the title alone.
            match job.text {
                Some(text) => view.text = text,
                None if !job.plugin.elgato => view.text = s.def.title.clone(),
                None => {}
            }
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
                let reason = r.child.take().and_then(|mut c| c.reason());
                r.connected = false;
                let past = self.past.entry(id.clone()).or_default();
                let why = reason.as_ref().map(|why| format!(": {why}")).unwrap_or_default();
                past.reason = reason;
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
                        tracing::warn!("plugin {id} ended, starting it again{why}");
                    }
                    Some(_) => tracing::debug!("plugin {id} ended, starting it again{why}"),
                    None => tracing::warn!("plugin {id} keeps ending; left alone until deckd restarts{why}"),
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
        web: RefCell<Option<crate::plugins::server::Web>>,
    }
    struct FakeChild(Rc<Fake>);
    impl Child for FakeChild {
        fn pid(&self) -> u32 { std::process::id() }
        fn exited(&mut self) -> bool { self.0.dead.get() }
        fn web(&self) -> Option<crate::plugins::server::Web> { self.0.web.borrow().clone() }
        fn shared_memory(&self) -> Option<u64> { self.0.web.borrow().as_ref().map(|_| 5) }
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

    #[test]
    fn a_plugin_that_never_starts_says_why() {
        let (mut h, fake) = host("host-why");
        *fake.fail.borrow_mut() = true;
        let mut now = Instant::now();
        h.show(&actions(), &on_screen(), now);
        for _ in 0..4 {
            now += Duration::from_secs(40);
            h.poll(now);
        }
        assert_eq!(h.report(), [(ID.to_string(), "failed", 0, Some("no Node.js".to_string()))]);
    }

    fn def() -> KeyDef {
        KeyDef { action: ONE.into(), param: json!({"n": 1}), title: "T".into(), font: Value::Null, icons: vec![], double: None, long: None }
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

    const SD: &str = "com.x.sd";
    const TOGGLE: &str = "com.x.sd.toggle";

    /// The same host with an Elgato plugin that has one action with two states, and its key on screen.
    fn elgato_host(tag: &str) -> (Host, Plug, String) {
        let (mut h, _) = host(tag);
        let dir = h.root.join("com.x.sd.sdPlugin");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("app.js"), "").unwrap();
        for (file, colour) in [("off.svg", "#000"), ("on.svg", "#fff")] {
            std::fs::write(dir.join(file), format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="72" height="72"><rect width="72" height="72" fill="{colour}"/></svg>"#)).unwrap();
        }
        std::fs::write(dir.join("manifest.json"), json!({"CodePath": "app.js", "Actions": [{"UUID": TOGGLE, "States": [{"Image": "off"}, {"Image": "on"}]}]}).to_string()).unwrap();
        std::fs::write(h.root.join("state.json"), json!({"enabled": [SD]}).to_string()).unwrap();
        let key = KeyDef { action: TOGGLE.into(), ..def() };
        h.show(&[TOGGLE.to_string()], &[(K, "page".into(), key)], Instant::now());
        let port = h.port().unwrap();
        let tcp = TcpStream::connect(("127.0.0.1", port)).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut p = Plug(tungstenite::client(format!("ws://127.0.0.1:{port}"), tcp).unwrap().0);
        p.say(json!({"event": "registerPlugin", "uuid": SD}));
        (h, p, proto::actionid("page", "0_0"))
    }

    #[test]
    fn an_elgato_key_shows_its_state_and_toggles() {
        let (mut h, mut p, id) = elgato_host("host-elgato");
        let first = drawn(&mut h).views.pop().expect("the manifest picture").2;
        assert_eq!((first.text.as_str(), first.icon.is_some()), ("T", true));
        // The key was already on screen: its willAppear from before the connection is lost, this one counts.
        assert_eq!(p.hear()["event"], "deviceDidConnect");
        let appear = p.hear();
        assert_eq!((appear["event"].as_str(), appear["context"].as_str(), &appear["payload"]["settings"]), (Some("willAppear"), Some(id.as_str()), &json!({"n": 1})));

        assert!(h.press(K, true) && h.press(K, false));
        assert_eq!(p.hear()["event"], "keyDown");
        let up = p.hear();
        assert_eq!((up["event"].as_str(), up["payload"]["state"].as_u64()), (Some("keyUp"), Some(0)), "no run, the old state");
        let second = drawn(&mut h).views.pop().expect("the other state").2;
        assert_ne!(second.icon, first.icon);

        p.say(json!({"event": "setTitle", "context": id, "payload": {"title": "mine"}}));
        assert_eq!(drawn(&mut h).views.pop().unwrap().2.text, "mine");
        p.say(json!({"event": "setState", "context": id, "payload": {"state": 0}}));
        let back = drawn(&mut h).views.pop().unwrap().2;
        assert_eq!((back.text.as_str(), &back.icon), ("mine", &first.icon), "a picture leaves the title alone");

        p.say(json!({"event": "setSettings", "context": id, "payload": {"n": 2}}));
        assert_eq!(settle(&mut h).saves[0].param, json!({"n": 2}));
        p.say(json!({"event": "getSettings", "context": id, "id": "r1"}));
        settle(&mut h);
        let told = p.hear();
        assert_eq!((told["event"].as_str(), &told["payload"]["settings"], told["id"].as_str()), (Some("didReceiveSettings"), &json!({"n": 2}), Some("r1")));
        p.say(json!({"event": "getGlobalSettings", "context": SD, "id": "r2"}));
        settle(&mut h);
        assert_eq!(p.hear()["id"], "r2");
    }

    #[test]
    fn an_elgato_plugin_and_its_settings_page_talk() {
        let (mut h, mut p, id) = elgato_host("host-elgato-page");
        settle(&mut h);
        assert_eq!((p.hear()["event"].as_str(), p.hear()["event"].as_str()), (Some("deviceDidConnect"), Some("willAppear")));
        let key = KeyDef { action: TOGGLE.into(), ..def() };
        let port = h.open_page("page", K, &key, ORIGIN).unwrap()[0];
        let mut page = knock(port, ORIGIN);
        page.say(json!({"event": "registerPropertyInspector", "uuid": id}));
        settle(&mut h);
        let first: Vec<Value> = (0..2).map(|_| page.hear()).collect();
        assert!(first.iter().any(|m| m["event"] == "didReceiveSettings" && m["payload"]["settings"] == json!({"n": 1})), "{first:?}");
        let shown = p.hear();
        assert_eq!((shown["event"].as_str(), shown["context"].as_str()), (Some("propertyInspectorDidAppear"), Some(id.as_str())));

        page.say(json!({"event": "sendToPlugin", "action": TOGGLE, "context": id, "payload": {"ask": 1}}));
        settle(&mut h);
        assert_eq!(p.hear(), json!({"event": "sendToPlugin", "action": TOGGLE, "context": id, "device": "deckd", "payload": {"ask": 1}}));
        p.say(json!({"event": "sendToPropertyInspector", "context": id, "payload": {"answer": 2}}));
        settle(&mut h);
        assert_eq!(page.hear(), json!({"event": "sendToPropertyInspector", "action": TOGGLE, "context": id, "device": "deckd", "payload": {"answer": 2}}));
        page.say(json!({"event": "setGlobalSettings", "context": id, "payload": {"g": 1}}));
        settle(&mut h);
        assert_eq!(p.hear(), json!({"event": "didReceiveGlobalSettings", "payload": {"settings": {"g": 1}}}));

        h.close_page();
        assert_eq!(p.hear()["event"], "propertyInspectorDidDisappear");
        h.show(&[TOGGLE.to_string()], &[], Instant::now());
        let gone = p.hear();
        assert_eq!((gone["event"].as_str(), gone["action"].as_str(), gone["context"].as_str()), (Some("willDisappear"), Some(TOGGLE), Some(id.as_str())));

        // The test is one process, which gets two connections: the old page's must be gone first.
        while page.0.read().is_ok() {}
        std::thread::sleep(Duration::from_millis(100));
        // A page that names another key is turned away.
        let port = h.open_page("page", K, &key, ORIGIN).unwrap()[0];
        let mut wrong = knock(port, ORIGIN);
        wrong.say(json!({"event": "registerPropertyInspector", "uuid": "0123456789abcdef"}));
        settle(&mut h);
        assert!(wrong.0.read().is_err(), "nothing for it");
    }

    /// With the real Node.js: it is started the way Stream Deck starts it, registers and hears its key.
    #[test]
    #[ignore = "needs Node.js 22 or later"]
    fn a_real_elgato_plugin_connects() {
        let root = temp("host-elgato-node");
        let dir = root.join("com.x.sd.sdPlugin");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("app.js"), r#"
const arg = (name) => process.argv[process.argv.indexOf(name) + 1];
const info = JSON.parse(arg("-info"));
const ws = new WebSocket("ws://127.0.0.1:" + arg("-port"));
ws.onopen = () => ws.send(JSON.stringify({ event: arg("-registerEvent"), uuid: arg("-pluginUUID") }));
ws.onmessage = (m) => {
  const e = JSON.parse(m.data);
  if (e.event === "willAppear") ws.send(JSON.stringify({ event: "setTitle", context: e.context, payload: { title: info.devices[0].id + " " + e.payload.coordinates.column } }));
};
"#).unwrap();
        std::fs::write(dir.join("manifest.json"), json!({"CodePath": "app.js", "Actions": [{"UUID": TOGGLE}]}).to_string()).unwrap();
        std::fs::write(root.join("state.json"), json!({"enabled": [SD]}).to_string()).unwrap();
        let mut h = Host::new(root, String::new());
        h.show(&[TOGGLE.to_string()], &[(K, "page".into(), KeyDef { action: TOGGLE.into(), ..def() })], Instant::now());
        assert_eq!(drawn(&mut h).views.pop().expect("the plugin's title").2.text, "deckd 0");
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
    fn a_web_child_is_let_in_by_origin_and_the_report_names_the_browser_once() {
        let (mut h, f) = host("host-web");
        let origin = "http://0123456789abcdef0123456789abcdef.localhost:5000";
        *f.web.borrow_mut() = Some(crate::plugins::server::Web { origin: origin.into(), member: std::sync::Arc::new(|pid| pid == std::process::id()) });
        h.show(&actions(), &on_screen(), Instant::now());
        let port = h.port().unwrap();
        let tcp = TcpStream::connect(("127.0.0.1", port)).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut request = tungstenite::client::IntoClientRequest::into_client_request(format!("ws://127.0.0.1:{port}")).unwrap();
        request.headers_mut().insert("origin", origin.parse().unwrap());
        let mut p = Plug(tungstenite::client(request, tcp).unwrap().0);
        p.say(json!({"cmd": "connected", "code": 0, "uuid": ID}));
        settle(&mut h);
        assert_eq!(p.hear()["cmd"], "add");
        let report = h.report();
        assert_eq!(report, [(ID.to_string(), "running", 0, None), (String::new(), "browser", 5, None)]);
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
    fn set_title_changes_the_key_text_and_empty_gives_the_own_back() {
        let (mut h, _f, mut p, id) = up("host-title");
        let say = |p: &mut Plug, text: &str| p.say(json!({"cmd": "setTitle", "uuid": ID, "param": {"actionid": id, "text": text}}));
        say(&mut p, "offline");
        assert_eq!(settle(&mut h).views.last().unwrap().2.text, "offline");
        say(&mut p, "");
        assert_eq!(settle(&mut h).views.last().unwrap().2.text, "T");
        p.say(json!({"cmd": "setTitle", "uuid": ID, "param": {"actionid": "other", "text": "x"}}));
        assert!(settle(&mut h).views.is_empty());
    }

    #[test]
    fn rescan_ends_and_starts_without_a_profile_change() {
        let (mut h, f) = host("host-rescan");
        h.show(&actions(), &on_screen(), Instant::now());
        assert_eq!(h.report(), [(ID.to_string(), "starting", 0, None)]);
        store::set_enabled(&h.root, ID, false).unwrap();
        h.rescan(Instant::now());
        assert!(h.report().is_empty());
        assert_eq!(f.alive.get(), 0, "the process ended");
        store::set_enabled(&h.root, ID, true).unwrap();
        h.rescan(Instant::now());
        assert_eq!((f.started.get(), f.alive.get()), (2, 1));
    }

    #[test]
    fn rescan_tries_again_what_did_not_start() {
        let (mut h, f) = host("host-retry");
        *f.fail.borrow_mut() = true;
        h.show(&actions(), &on_screen(), Instant::now());
        assert_eq!(f.alive.get(), 0);
        *f.fail.borrow_mut() = false;
        h.rescan(Instant::now());
        assert_eq!(f.alive.get(), 1);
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

    const ORIGIN: &str = "http://0123456789abcdef0123456789abcdef.localhost:5000";

    /// A settings page, connected to the port `open_page` gave.
    fn page_of(port: u16, id: &str) -> Plug {
        let mut p = knock(port, ORIGIN);
        p.say(json!({"cmd": "connected", "code": 0, "uuid": ONE, "key": "0_0", "actionid": id}));
        p
    }
    /// A connection from a page, before it says who it is.
    fn knock(port: u16, origin: &str) -> Plug {
        use tungstenite::client::IntoClientRequest;
        let tcp = TcpStream::connect(("127.0.0.1", port)).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut r = format!("ws://127.0.0.1:{port}").into_client_request().unwrap();
        r.headers_mut().insert("origin", origin.parse().unwrap());
        Plug(tungstenite::client(r, tcp).unwrap().0)
    }
    /// A running plugin with the settings page of its key `K` open.
    fn open(tag: &str) -> (Host, Rc<Fake>, Plug, Plug, String) {
        let (mut h, f, p, id) = up(tag);
        let port = h.open_page("page", K, &def(), ORIGIN).unwrap()[0];
        let mut page = page_of(port, &id);
        settle(&mut h);
        assert_eq!(page.hear()["cmd"], "add");
        assert_eq!(page.hear()["settings"], json!({"n": 1}));
        (h, f, p, page, id)
    }
    fn say_as(p: &mut Plug, id: &str, cmd: &str, extra: Value) {
        let mut m = json!({"cmd": cmd, "uuid": ONE, "key": "0_0", "actionid": id});
        m.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        p.say(m);
    }

    #[test]
    fn page_and_plugin_talk() {
        let (mut h, _f, mut p, mut page, id) = open("page-talk");
        // Some pages never name their key: the page was opened for one anyway.
        page.say(json!({"cmd": "setSettings", "uuid": ONE, "settings": {"n": 2}}));
        settle(&mut h);
        assert_eq!(p.hear()["settings"], json!({"n": 2}));
        say_as(&mut page, &id, "sendToPlugin", json!({"payload": {"ask": 1}}));
        settle(&mut h);
        let heard = p.hear();
        assert_eq!((heard["cmd"].as_str(), heard["actionid"].as_str(), &heard["payload"]), (Some("sendToPlugin"), Some(id.as_str()), &json!({"ask": 1})));
        say_as(&mut p, &id, "sendToPropertyInspector", json!({"payload": [2]}));
        say_as(&mut p, "someoneelse", "sendToPropertyInspector", json!({"payload": [3]}));
        say_as(&mut p, &id, "setSettings", json!({"settings": {"n": 9}}));
        settle(&mut h);
        assert_eq!(page.hear()["payload"], json!([2]));
        let told = page.hear();
        assert_eq!((told["cmd"].as_str(), &told["settings"]), (Some("didReceiveSettings"), &json!({"n": 9})));
    }

    #[test]
    fn page_settings_are_saved_and_told_to_the_plugin() {
        let (mut h, _f, mut p, mut page, id) = open("page-save");
        say_as(&mut page, &id, "setSettings", json!({"settings": {"n": 5}}));
        assert_eq!(settle(&mut h).saves, [saved(5)]);
        let told = p.hear();
        assert_eq!((told["cmd"].as_str(), &told["settings"]), (Some("didReceiveSettings"), &json!({"n": 5})));
        say_as(&mut page, &id, "paramfromplugin", json!({"param": {"n": 6}}));
        settle(&mut h);
        let told = p.hear();
        assert_eq!((told["cmd"].as_str(), &told["param"]), (Some("paramfromplugin"), &json!({"n": 6})));
        say_as(&mut page, &id, "setGlobalSettings", json!({"settings": {"g": 1}}));
        settle(&mut h);
        assert_eq!(p.hear()["cmd"], "didReceiveGlobalSettings");
        say_as(&mut page, &id, "getGlobalSettings", json!({}));
        settle(&mut h);
        assert_eq!(page.hear()["settings"], json!({"g": 1}));
    }

    #[test]
    fn page_cannot_speak_for_another_key_or_act_on_the_pc() {
        let (mut h, _f, _p, mut page, id) = open("page-narrow");
        h.press(K, true);
        say_as(&mut page, "someoneelse", "setSettings", json!({"settings": {"n": 5}}));
        say_as(&mut page, &id, "hotkey", json!({"keylist": "k"}));
        say_as(&mut page, &id, "toast", json!({"msg": "m"}));
        say_as(&mut page, &id, "openurl", json!({"url": "file:///c:/x"}));
        say_as(&mut page, &id, "openurl", json!({"url": "https://example.org"}));
        say_as(&mut page, &id, "openurl", json!({"url": "https://example.org/2"}));
        let out = settle(&mut h);
        assert!(out.saves.is_empty());
        assert_eq!(out.wants, [Want::Url("https://example.org".into())]);
    }

    #[test]
    fn page_of_a_key_off_screen_adds_and_clears_it() {
        let (mut h, _f, mut p, _) = up("page-off");
        h.show(&actions(), &[], Instant::now());
        assert_eq!(p.hear()["cmd"], "clear");
        h.open_page("folder", K, &def(), ORIGIN).unwrap();
        let add = p.hear();
        assert_eq!((add["cmd"].as_str(), add["actionid"].as_str()), (Some("add"), Some(proto::actionid("folder", "0_0").as_str())));
        let id = add["actionid"].as_str().unwrap().to_string();
        say_as(&mut p, &id, "state", json!({}));
        p.state(&id, 0, ("state", json!(1)), "x");
        say_as(&mut p, &id, "setSettings", json!({"settings": {"n": 3}}));
        let out = settle(&mut h);
        assert!(out.views.is_empty(), "not on the deck");
        assert_eq!(out.saves.len(), 1);
        h.show(&actions(), &[], Instant::now());
        h.close_page();
        assert_eq!(p.hear()["cmd"], "clear");
    }

    const K2: KeyId = KeyId { col: 1, row: 0 };

    #[test]
    fn a_page_message_on_its_way_never_reaches_the_next_key() {
        let (mut h, _f, _p, mut page, _) = open("page-late");
        // As pages that name only their action send it, just as the user picks the next key.
        page.say(json!({"cmd": "setSettings", "uuid": ONE, "settings": {"n": 7}}));
        std::thread::sleep(Duration::from_millis(100));
        h.open_page("page", K2, &def(), ORIGIN).unwrap();
        assert!(settle(&mut h).saves.is_empty());
    }

    #[test]
    fn saves_of_several_keys_leave_together_at_most_once_a_second() {
        let (mut h, _f) = host("host-batch");
        h.show(&actions(), &[(K, "page".into(), def()), (K2, "page".into(), def())], Instant::now());
        let mut p = Plug::connect(&mut h);
        settle(&mut h);
        let set = |p: &mut Plug, key: KeyId, n: u64| p.say(json!({"cmd": "setSettings", "uuid": ONE, "key": key.to_string(), "actionid": proto::actionid("page", &key.to_string()), "settings": {"n": n}}));
        set(&mut p, K, 2);
        assert_eq!(settle(&mut h).saves.len(), 1);
        set(&mut p, K2, 3);
        assert!(settle(&mut h).saves.is_empty(), "the file was just written");
        set(&mut p, K, 4);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(h.poll(Instant::now() + Duration::from_secs(2)).saves.len(), 2);
    }

    #[test]
    fn oversized_settings_are_not_taken() {
        let (mut h, _f, mut p, id) = up("host-big");
        say_as(&mut p, &id, "setSettings", json!({"settings": {"n": "x".repeat(300 * 1024)}}));
        say_as(&mut p, &id, "getSettings", json!({}));
        assert!(settle(&mut h).saves.is_empty());
        assert_eq!(p.hear()["settings"], json!({"n": 1}));
    }

    #[test]
    fn a_page_opens_only_a_few_web_addresses() {
        let (mut h, _f, _p, mut page, id) = open("page-few");
        let start = Instant::now();
        let mut opened = 0;
        for n in 1..=6u64 {
            say_as(&mut page, &id, "openurl", json!({"url": "https://example.org"}));
            std::thread::sleep(Duration::from_millis(60));
            opened += h.poll(start + Duration::from_secs(2 * n)).wants.len();
        }
        assert_eq!(opened, 3);
    }

    #[test]
    fn page_closes_when_the_key_changes() {
        let (mut h, _f, _p, mut page, _) = open("page-gone");
        let other = KeyDef { action: "other.action".into(), ..def() };
        h.show(&actions(), &[(K, "page".into(), other)], Instant::now());
        assert!(page.0.read().map_or(true, |m| m.is_close()));
    }

    #[test]
    fn asking_again_keeps_the_page_and_tells_new_settings() {
        let (mut h, _f, mut p, mut page, id) = open("page-again");
        h.open_page("page", K, &def(), ORIGIN).unwrap();
        say_as(&mut page, &id, "sendToPlugin", json!({"payload": 1}));
        settle(&mut h);
        assert_eq!(p.hear()["cmd"], "sendToPlugin", "no second add in between");
        h.open_page("page", K, &KeyDef { param: json!({"n": 8}), ..def() }, ORIGIN).unwrap();
        assert_eq!(p.hear()["settings"], json!({"n": 8}));
        assert_eq!(page.hear()["settings"], json!({"n": 8}));
    }

    #[test]
    fn abandoned_page_is_closed() {
        let (mut h, _f, _p, mut page, _) = open("page-old");
        h.poll(Instant::now() + Duration::from_secs(20));
        h.open_page("page", K, &def(), ORIGIN).unwrap();
        h.poll(Instant::now() + Duration::from_secs(20));
        assert!(h.editing.is_some(), "still wanted");
        h.poll(Instant::now() + Duration::from_secs(31));
        assert!(h.editing.is_none());
        assert!(page.0.read().map_or(true, |m| m.is_close()));
    }

    #[test]
    fn no_page_without_a_running_plugin() {
        let (mut h, _f) = host("page-none");
        assert!(h.open_page("page", K, &def(), ORIGIN).is_err());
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
