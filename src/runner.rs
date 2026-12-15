use crate::actions::{self, Os, Outcome};
use crate::device::{Deck, Incoming, KeyView};
use crate::key::{DeckEvent, KeyId};
use crate::nav::Navigator;
use crate::profile::Profile;
use crate::render::key_view;
use std::time::{Duration, Instant};

pub const READ_TIMEOUT: Duration = Duration::from_millis(500);
/// While plugins run, the wait for a key is cut into slices so their pictures go out between them.
const PLUGIN_SLICE: Duration = Duration::from_millis(20);
pub const KEEP_ALIVE: Duration = Duration::from_secs(5);
/// How often the Ton key re-reads Windows mute (catches keyboard mute keys).
pub const MUTE_POLL: Duration = Duration::from_millis(500);
const MUTE_ACTION: &str = "com.ulanzi.ulanzistudio.sysmon.mute";
/// How long an HTTP key shows its tick or cross.
const HTTP_SHOWN: Duration = Duration::from_secs(2);
const SYSMON: &str = "com.ulanzi.ulanzistudio.sysmon.";

#[derive(Debug, PartialEq)]
pub enum Step {
    /// Ran normally; call again.
    Idle,
    /// Ulanzi Studio holds the deck or the deck is gone: sleep ~2 s, then call again.
    Wait,
}

pub struct Runner {
    pub profile: Profile,
    pub nav: Navigator,
    deck: Option<Box<dyn Deck>>,
    last_alive: Instant,
    /// A new profile was loaded: send brightness and page again.
    redraw: bool,
    muted: Option<bool>,
    last_mute_poll: Option<Instant>,
    /// The voice changer as last drawn.
    voice: crate::voice::State,
    /// Claude Code as last drawn.
    claude: crate::claude::View,
    obs: ObsState,
    discord: DiscordState,
    last_timer: Option<Instant>,
    /// The widget on the wide display (index into `screen.widgets`) and its picture as the deck has it.
    widget_at: usize,
    /// When the wide key went down, for telling a hold from a press.
    wide_down: Option<Instant>,
    /// Stopwatch, timer and counter state per place in the widget list.
    widget_state: std::collections::HashMap<usize, crate::widgets::State>,
    widget_shown: Option<crate::device::KeyView>,
    /// Widget keys on normal keys, by page and key: the shown widget and the state of each in the list.
    key_widgets: std::collections::HashMap<(String, KeyId), (usize, std::collections::HashMap<usize, crate::widgets::State>)>,
    /// A widget key that is held, and since when.
    kw_down: Option<(KeyId, Instant)>,
    kw_shown: Vec<(KeyId, crate::device::KeyView)>,
    kw_last: Option<Instant>,
    /// HTTP keys: tag -> (success, when the answer came); shown as a tick or cross for two seconds.
    http_done: std::collections::HashMap<String, (bool, Instant)>,
    /// The clock of the HTTP keys' views: moves only in `tick_http`, so a change shows as a difference.
    http_now: Instant,
    /// Steps of sequence keys that wait for their time.
    seq_due: Vec<(Instant, crate::profile::KeyDef)>,
    /// Which step a toggle sequence runs next, by its settings; two keys with the same steps share it.
    seq_turn: std::collections::HashMap<String, usize>,
    /// Timer keys as last drawn by tick_timers (only changed ones are sent).
    timer_shown: Vec<(KeyId, KeyView)>,
    /// Push to talk is held: any key release ends it (also after a page change).
    ptt_held: bool,
    gestures: crate::gesture::Gestures,
    /// Last deck error, logged once until it changes or the deck works again.
    last_error: Option<String>,
    /// What works right now, for the tray and the setup page.
    pub status: crate::status::Shared,
    /// Discord's audio devices, for the editor.
    pub devices: crate::setup::lists::DiscordDevices,
    /// How often the dashboard samples while it is on screen.
    pub dash_poll: Duration,
    last_sample: Option<Instant>,
    metrics: crate::sysmon::sample::Metrics,
    /// Remembers across restarts which standby picture the deck has.
    pub standby_marker: Option<std::path::PathBuf>,
    standby_sent: Option<String>,
    /// The PC is locked and the deck has been told.
    asleep: bool,
    /// The program last seen in front.
    front: Option<String>,
    history: std::collections::HashMap<String, Vec<f64>>,
    /// Pictures plugins drew, per page and key, with the action they belong to.
    plugin_views: std::collections::HashMap<(String, KeyId), (String, KeyView)>,
    /// What plugins saved per key, with the settings the file had before.
    kept: std::collections::HashMap<(String, KeyId), (serde_json::Value, crate::plugins::host::Save)>,
    saves: Vec<crate::plugins::host::Save>,
}

/// What Discord last told us; reset when the connection ends.
#[derive(Default)]
struct DiscordState {
    voice: crate::discord::client::Voice,
    video: bool,
    screen: bool,
    ptt: bool,
    pings: u32,
    stats: std::collections::HashMap<String, Option<u32>>,
}

impl DiscordState {
    fn apply(&mut self, e: crate::discord::client::DiscordEvent) {
        use crate::discord::client::DiscordEvent::*;
        match e {
            Voice(v) => self.voice = v,
            Video(on) => self.video = on,
            Screen(on) => self.screen = on,
            Ptt(on) => self.ptt = on,
            Pings(n) => self.pings = n,
            Stats { guild, users } => {
                self.stats.insert(guild, users);
            }
            Disconnected => *self = DiscordState::default(),
            Connected => {}
        }
    }

    fn view(&self, def: &crate::profile::KeyDef, action: &str) -> KeyView {
        let with_text = |text: String| KeyView { text, ..key_view(def, 0) };
        match action {
            "mute" => key_view(def, self.voice.mute as usize),
            "deafen" => key_view(def, self.voice.deaf as usize),
            "pushtotalk" => key_view(def, self.ptt as usize),
            "togglevideo" => key_view(def, self.video as usize),
            "togglescreenshare" => key_view(def, self.screen as usize),
            // Both states may share one picture: the text says which mode is on.
            "togglepushtotalk" => KeyView { text: if self.voice.ptt_mode { "PTT" } else { "Voice" }.into(), ..key_view(def, self.voice.ptt_mode as usize) },
            "setaudiodevice" => match &self.voice.out_device {
                // "Kopfhörer (Realtek USB Audio)" -> "Kopfhörer"
                Some(d) => with_text(d.split(" (").next().unwrap_or(d).to_string()),
                None => key_view(def, 0),
            },
            "notification" if self.pings > 0 => {
                KeyView { text: if self.pings > 99 { "99+".into() } else { self.pings.to_string() }, ..key_view(def, 1) }
            }
            "volumecontrol" => {
                let v = if def.param["device"] == "input" { self.voice.in_volume } else { self.voice.out_volume };
                v.map_or_else(|| key_view(def, 0), |v| with_text(v.to_string()))
            }
            "serverstats" => match self.stats.get(def.param["guildId"].as_str().unwrap_or_default()) {
                Some(Some(n)) => with_text(n.to_string()),
                Some(None) => with_text("--".into()),
                None => key_view(def, 0),
            },
            _ => key_view(def, 0),
        }
    }
}

/// What OBS last told us; reset to "off" when the connection ends.
#[derive(Default)]
struct ObsState {
    stream: bool,
    record: bool,
    paused: bool,
    mics: std::collections::HashMap<String, bool>,
    scene: Option<String>,
    /// Scene items and filters as OBS last said (on or off).
    items: std::collections::HashMap<(String, u64), bool>,
    filters: std::collections::HashMap<(String, String), bool>,
    /// OBS just connected: the keys ask for their state.
    fresh: bool,
    /// When the stream started (as far as we know).
    stream_since: Option<Instant>,
    /// Recorded time before the current run (pauses are not counted) and when that run started.
    record_base: Duration,
    record_since: Option<Instant>,
}

fn str_param(def: &crate::profile::KeyDef, key: &str) -> String {
    def.param[key].as_str().unwrap_or_default().to_string()
}

/// 0:05:03 style; under an hour 5:03.
pub fn hms(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

impl ObsState {
    fn apply(&mut self, e: crate::obs::ObsEvent) {
        use crate::obs::ObsEvent::*;
        match e {
            Stream(on) | StreamStatus { active: on, .. } => {
                let known = if let StreamStatus { ms, .. } = e { Some(Duration::from_millis(ms)) } else { None };
                self.stream = on;
                self.stream_since = match (on, known) {
                    (false, _) => None,
                    (true, Some(d)) => Instant::now().checked_sub(d),
                    (true, None) => self.stream_since.or(Some(Instant::now())),
                };
            }
            Record { active, paused } | RecordStatus { active, paused, .. } => {
                let known = if let RecordStatus { ms, .. } = e { Some(Duration::from_millis(ms)) } else { None };
                (self.record, self.paused) = (active, paused);
                if let Some(d) = known {
                    // Answer from OBS: its count is the truth.
                    self.record_base = d;
                    self.record_since = (active && !paused).then(Instant::now);
                } else if !active {
                    (self.record_base, self.record_since) = (Duration::ZERO, None);
                } else if paused {
                    self.record_base += self.record_since.take().map(|t| t.elapsed()).unwrap_or_default();
                } else if self.record_since.is_none() {
                    self.record_since = Some(Instant::now()); // started or resumed
                }
            }
            InputMute { uuid, muted, .. } => {
                self.mics.insert(uuid, muted);
            }
            Scene(name) => self.scene = Some(name),
            SceneItem { scene, id, enabled } => {
                self.items.insert((scene, id), enabled);
            }
            Filter { source, filter, enabled } => {
                self.filters.insert((source, filter), enabled);
            }
            Disconnected | AuthFailed => *self = ObsState::default(),
            Connected => self.fresh = true,
            StudioMode(_) => {}
        }
    }
}

/// "03.12.2026 Do", as Ulanzi Studio writes the date for the display. `weekday`: 0 = Sunday.
fn date_line(year: u16, month: u16, day: u16, weekday: u16) -> String {
    let days = crate::config::tr("So Mo Di Mi Do Fr Sa", "Sun Mon Tue Wed Thu Fri Sat");
    let name = days.split(' ').nth(weekday as usize % 7).unwrap_or_default();
    format!("{day:02}.{month:02}.{year} {name}")
}

fn today() -> String {
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    date_line(t.wYear, t.wMonth, t.wDay, t.wDayOfWeek)
}

impl Runner {
    pub fn new(profile: Profile, status: crate::status::Shared) -> Self {
        let nav = Navigator::new(&profile.start_page);
        {
            let mut s = status.lock().expect("status lock");
            (s.profile, s.pages) = (Some(profile.name.clone()), profile.pages.len());
        }
        Runner { devices: Default::default(), profile, nav, deck: None, redraw: false, last_alive: Instant::now(), muted: None, last_mute_poll: None, voice: Default::default(), claude: Default::default(), obs: ObsState::default(),
                 discord: DiscordState::default(), ptt_held: false, gestures: Default::default(), last_error: None, status, last_timer: None, widget_at: 0, wide_down: None, widget_state: Default::default(), widget_shown: None, key_widgets: Default::default(), kw_down: None, kw_shown: Vec::new(), kw_last: None, http_done: Default::default(), http_now: Instant::now(), seq_due: Vec::new(), seq_turn: Default::default(), timer_shown: Vec::new(), dash_poll: Duration::from_secs(2), last_sample: None, metrics: Default::default(), history: Default::default(), standby_marker: None, standby_sent: None, asleep: false, front: None, plugin_views: Default::default(), saves: Vec::new(), kept: Default::default() }
    }

    /// New profile from disk: stays on the current page if it still exists, else the start page.
    pub fn reload(&mut self, mut profile: Profile) {
        // A file that does not have a plugin's save (Ulanzi's is only read) keeps getting it, until the file
        // changes those settings itself.
        self.kept.retain(|(page, key), (before, save)| {
            let found = profile.pages.get_mut(page).and_then(|p| p.keys.get_mut(key)).filter(|d| d.action == save.action && d.param == *before);
            found.map(|d| d.param = save.param.clone()).is_some()
        });
        {
            let mut s = self.status.lock().expect("status lock");
            (s.profile, s.pages) = (Some(profile.name.clone()), profile.pages.len());
        }
        // Card places are the editor's alone: take them first, so that they count as no change.
        for (id, page) in &mut self.profile.pages {
            page.at = profile.pages.get(id).map_or(page.at, |new| new.at);
        }
        // The same again (a plugin's own save read back): nothing to redraw.
        if self.profile == profile {
            return;
        }
        self.nav.rebase(&profile.start_page, |p| profile.pages.contains_key(p));
        self.profile = profile;
        self.redraw = true;
    }

    /// Plugins were switched, added or removed: draw the page anew.
    pub fn replug(&mut self) {
        self.plugin_views.clear();
        self.redraw = true;
    }

    /// A wish of the editor about a plugin's settings page.
    pub fn plugin_page(&mut self, os: &mut dyn Os, ask: crate::setup::plugin_page::Ask) -> crate::setup::plugin_page::Answer {
        use crate::setup::plugin_page::Ask;
        let Ask::Open { page, key, action, origin } = ask else {
            os.plugins_close_page();
            return Ok((Vec::new(), serde_json::Value::Null));
        };
        // Without the deck nothing listens to the plugins.
        if self.deck.is_none() {
            os.plugins_close_page();
            return Err("nodeck");
        }
        let Some(def) = self.profile.pages.get(&page).and_then(|p| p.keys.get(&key)).filter(|d| d.action == action) else {
            os.plugins_close_page();
            return Err("notrunning");
        };
        os.plugins_open_page(&page, key, def, &origin).map(|ports| (ports, def.param.clone())).map_err(|_| "notrunning")
    }

    /// Settings plugins saved, for the caller to write into the profile file.
    pub fn take_saves(&mut self) -> Vec<crate::plugins::host::Save> {
        std::mem::take(&mut self.saves)
    }

    /// The picture of a widget key: the widget it shows now, with its state.
    fn key_widget_view(&self, id: KeyId, def: &crate::profile::KeyDef) -> KeyView {
        let items = crate::widgets::items_of_def(def);
        if items.is_empty() {
            return key_view(def, 0);
        }
        let (at, states) = self.key_widgets.get(&(self.nav.current().to_string(), id)).map_or((0, None), |(a, s)| (*a, Some(s)));
        let at = at % items.len();
        let live = states.and_then(|s| s.get(&at)).map_or_else(Default::default, |s| s.live(Instant::now()));
        crate::widgets::key_view(&items[at], crate::widgets::Now::local(), &def.font, &self.metrics, live)
    }

    /// A short press on a widget key acts on the widget (count, start, stop); a hold shows the next widget.
    fn widget_key_up(&mut self, id: KeyId, held: Duration) -> anyhow::Result<()> {
        let Some(def) = self.profile.pages.get(self.nav.current()).and_then(|p| p.keys.get(&id)).cloned() else { return Ok(()) };
        let items = crate::widgets::items_of_def(&def);
        if items.is_empty() {
            return Ok(());
        }
        let entry = self.key_widgets.entry((self.nav.current().to_string(), id)).or_default();
        let at = entry.0 % items.len();
        if held >= crate::gesture::LONG {
            entry.0 = (at + 1) % items.len();
        } else if items[at].kind.takes_press() {
            entry.1.entry(at).or_default().press(items[at].kind, Instant::now());
        }
        let view = self.view_at(id, &def);
        self.kw_shown.retain(|(k, _)| *k != id);
        self.kw_shown.push((id, view.clone()));
        self.deck.as_mut().expect("connected").update_keys(&[(id, view)])
    }

    /// Widget keys show the time and running timers: redraw the ones whose picture changed.
    fn tick_key_widgets(&mut self) -> anyhow::Result<()> {
        if self.kw_last.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
            return Ok(());
        }
        let keys: Vec<_> = self.profile.pages.get(self.nav.current()).into_iter().flat_map(|p| p.keys.iter())
            .filter(|(_, d)| crate::widgets::draws(d)).collect();
        if keys.is_empty() {
            self.kw_shown.clear();
            return Ok(());
        }
        self.kw_last = Some(Instant::now());
        let views: Vec<_> = keys.into_iter().map(|(id, d)| (*id, self.view_at(*id, d))).collect();
        let changed: Vec<_> = views.iter().filter(|v| !self.kw_shown.contains(v)).cloned().collect();
        if !changed.is_empty() {
            // The first look after a page change is the one show_page drew.
            if !self.kw_shown.is_empty() {
                self.deck.as_mut().expect("connected").update_keys(&changed)?;
            }
        }
        self.kw_shown = views;
        Ok(())
    }

    fn view_at(&self, id: KeyId, def: &crate::profile::KeyDef) -> KeyView {
        if crate::widgets::draws(def) {
            return self.key_widget_view(id, def);
        }
        match self.plugin_views.get(&(self.nav.current().to_string(), id)) {
            Some((action, view)) if *action == def.action => view.clone(),
            _ => self.view(def),
        }
    }

    /// Tells the plugin host which keys are on screen now.
    fn arrange_plugins(&mut self, os: &mut dyn Os) {
        let mut all: Vec<String> = self.profile.pages.values().flat_map(|p| p.keys.values()).map(|k| k.action.clone()).collect();
        all.sort();
        all.dedup();
        let page = self.nav.current().to_string();
        let visible: Vec<_> = self.profile.pages.get(&page).into_iter().flat_map(|p| p.keys.iter()).map(|(id, def)| (*id, page.clone(), def.clone())).collect();
        // A plugin draws a page anew when it comes back.
        self.plugin_views.retain(|(p, _), _| *p == page);
        os.plugins_show(&all, &visible);
    }

    fn poll_plugins(&mut self, os: &mut dyn Os) -> anyhow::Result<()> {
        let page = self.nav.current().to_string();
        let mut changed = Vec::new();
        let pictures = os.plugins_poll();
        for save in os.plugins_saves() {
            let key = self.profile.pages.get_mut(&save.page).and_then(|p| p.keys.get_mut(&save.key));
            if let Some(def) = key.filter(|d| d.action == save.action) {
                let before = std::mem::replace(&mut def.param, save.param.clone());
                let kept = self.kept.entry((save.page.clone(), save.key)).or_insert_with(|| (before, save.clone()));
                kept.1 = save.clone();
                self.saves.push(save);
            }
        }
        for (id, action, view) in pictures {
            // The host may still know an older profile (reload while locked).
            let Some(def) = self.profile.pages.get(&page).and_then(|p| p.keys.get(&id)).filter(|d| d.action == action) else { continue };
            self.plugin_views.insert((page.clone(), id), (def.action.clone(), view.clone()));
            changed.push((id, view));
        }
        // Asleep: the whole page is sent again on unlock.
        if !changed.is_empty() && !self.asleep {
            self.deck.as_mut().expect("connected").update_keys(&changed)?;
        }
        Ok(())
    }

    /// The current page is another one now.
    fn show_current(&mut self, os: &mut dyn Os) -> anyhow::Result<()> {
        self.gestures.clear();
        self.poll_mute(os);
        self.poll_voice(os);
        self.enter_claude(os);
        self.arrange_plugins(os);
        self.ask_obs(os);
        let views = self.page_views();
        self.deck.as_mut().expect("connected").show_page(&views)
    }

    /// Asks OBS for the state of the scene item and filter keys on this page.
    fn ask_obs(&mut self, os: &mut dyn Os) {
        let Some(page) = self.profile.pages.get(self.nav.current()) else { return };
        for def in page.keys.values() {
            let _ = match def.action.strip_prefix("com.ulanzi.ulanzideck.obsstudio.") {
                Some("sceneitem") => os.obs("GetSceneItemEnabled", serde_json::json!({"sceneName": str_param(def, "sceneName"), "sceneItemId": def.param["sceneItemId"]})),
                Some("filter") => os.obs("GetSourceFilter", serde_json::json!({"sourceName": str_param(def, "sourceName"), "filterName": str_param(def, "filterName")})),
                _ => continue,
            };
        }
    }

    /// Another program in front: its page, or back from the last one's. Between changes the deck is the user's.
    fn follow_app(&mut self, os: &mut dyn Os) -> anyhow::Result<()> {
        let Some(front) = os.foreground() else { return Ok(()) };
        if self.front.as_ref() == Some(&front) {
            return Ok(());
        }
        let name = front.to_lowercase();
        // The start page takes no rule; a program named twice by hand gets the lowest page ID every time.
        let page = self.profile.pages.iter()
            .filter(|(id, p)| **id != self.profile.start_page && p.apps.iter().any(|a| a.to_lowercase() == name))
            .map(|(id, _)| id.as_str()).min();
        let changed = self.nav.app(page);
        self.front = Some(front);
        if !changed {
            return Ok(());
        }
        tracing::debug!("page {} for the program in front", self.nav.current());
        self.show_current(os)
    }

    /// Waits up to `READ_TIMEOUT` for the deck, no longer than a begun double or long press allows.
    fn wait_input(&mut self, os: &mut dyn Os) -> anyhow::Result<Option<Incoming>> {
        let now = Instant::now();
        let base = READ_TIMEOUT;
        let longest = self.gestures.deadline().into_iter().chain(self.seq_due.iter().map(|d| d.0)).min().map_or(base, |d| d.saturating_duration_since(now).min(base));
        let until = now + longest;
        loop {
            let sliced = os.plugins_active();
            let wait = if sliced { PLUGIN_SLICE.min(until.saturating_duration_since(Instant::now())) } else { longest };
            let got = self.deck.as_mut().expect("connected").read(wait)?;
            if got.is_some() || !sliced || Instant::now() >= until {
                return Ok(got);
            }
            self.poll_plugins(os)?;
        }
    }

    fn view(&self, def: &crate::profile::KeyDef) -> KeyView {
        let obs = |a: &str| def.action.strip_suffix(a).is_some_and(|p| p == "com.ulanzi.ulanzideck.obsstudio.");
        if let Some(kind) = def.action.strip_prefix(crate::voice::ACTION) {
            return crate::live::voice_view(kind, &self.voice, &def.font);
        }
        if def.action.starts_with(crate::claude::ACTION) {
            return crate::live::claude_view(def, &self.claude);
        }
        match def.action.as_str() {
            MUTE_ACTION if self.muted.is_some() => crate::live::mute_view(self.muted.unwrap_or_default(), &def.font),
            _ if obs("stream") => match self.obs.stream_since {
                Some(t) if self.obs.stream => crate::live::timer_view(true, &def.title, &hms(t.elapsed()), &def.font),
                _ => key_view(def, self.obs.stream as usize),
            },
            _ if obs("record") && self.obs.record => {
                let d = self.obs.record_base + self.obs.record_since.map(|t| t.elapsed()).unwrap_or_default();
                crate::live::timer_view(false, &def.title, &hms(d), &def.font)
            }
            _ if obs("sceneitem") => {
                let on = self.obs.items.get(&(str_param(def, "sceneName"), def.param["sceneItemId"].as_u64().unwrap_or_default()));
                key_view(def, on.copied().unwrap_or(false) as usize)
            }
            _ if obs("filter") => {
                let on = self.obs.filters.get(&(str_param(def, "sourceName"), str_param(def, "filterName")));
                key_view(def, on.copied().unwrap_or(false) as usize)
            }
            _ if obs("record") => key_view(def, 0),
            _ if obs("recordpause") => key_view(def, self.obs.paused as usize),
            _ if obs("scene") && self.obs.scene.as_deref() == def.param["name"].as_str() => {
                // Active scene: the device draws the title, so the marker lives there.
                KeyView { text: format!("● {}", def.title), ..key_view(def, 0) }
            }
            _ if obs("audiomixer") => match def.param["sourceuuid"].as_str().and_then(|u| self.obs.mics.get(u)) {
                Some(&m) => crate::live::mic_view(m, &def.font),
                None => key_view(def, 0),
            },
            a if a.starts_with(actions::DISCORD) => self.discord.view(def, &a[actions::DISCORD.len()..]),
            a if a.starts_with(SYSMON) && crate::sysmon::view::metric_info(&a[SYSMON.len()..]).is_some() => {
                let m = &a[SYSMON.len()..];
                let hist = self.history.get(m).map(Vec::as_slice).unwrap_or_default();
                crate::sysmon::view::metric_view(m, self.metric(m), hist, self.metrics.vram_total, &def.font)
            }
            crate::http_key::ACTION => {
                let tag = match def.param["Secret"].as_str().unwrap_or_default() {
                    "" => def.param["Url"].as_str().unwrap_or_default(),
                    s => s,
                };
                match self.http_done.get(tag) {
                    Some((ok, at)) if self.http_now.saturating_duration_since(*at) < HTTP_SHOWN => KeyView { text: if *ok { "✓" } else { "✗" }.into(), ..key_view(def, 0) },
                    _ => key_view(def, 0),
                }
            }
            _ => key_view(def, 0),
        }
    }

    /// Runs the steps a press of a sequence key names now and queues those that wait.
    fn run_sequence(&mut self, def: &crate::profile::KeyDef, os: &mut dyn Os) -> anyhow::Result<()> {
        let dice = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        let turn = self.seq_turn.entry(def.param.to_string()).or_default();
        let now = Instant::now();
        for (after, step) in crate::sequence::plan(&def.param, turn, dice) {
            if step.action.is_empty() {
                continue;
            }
            let step = crate::profile::KeyDef { action: step.action, param: step.param, title: String::new(), font: serde_json::json!({}), icons: vec![], double: None, long: None };
            if after.is_zero() {
                self.fire(step, os)?;
            } else {
                self.seq_due.push((now + after, step));
            }
        }
        Ok(())
    }

    /// Runs the queued steps whose time has come.
    fn tick_sequences(&mut self, os: &mut dyn Os) -> anyhow::Result<()> {
        let now = Instant::now();
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.seq_due).into_iter().partition(|(at, _)| *at <= now);
        self.seq_due = later;
        for (_, step) in due {
            self.fire(step, os)?;
        }
        Ok(())
    }

    /// Takes the answers of HTTP keys and redraws the keys whose tick or cross appeared or ran out.
    fn tick_http(&mut self, os: &mut dyn Os) -> anyhow::Result<()> {
        let answers = os.http_results();
        if answers.is_empty() && self.http_done.is_empty() {
            return Ok(());
        }
        let before = self.page_views();
        self.http_now = Instant::now();
        for (tag, ok) in answers {
            self.http_done.insert(tag, (ok, self.http_now));
        }
        let after = self.page_views();
        let now = self.http_now;
        self.http_done.retain(|_, (_, at)| now.saturating_duration_since(*at) < HTTP_SHOWN);
        let changed: Vec<_> = after.into_iter().filter(|v| !before.contains(v)).collect();
        if !changed.is_empty() {
            self.deck.as_mut().expect("connected").update_keys(&changed)?;
        }
        Ok(())
    }

    fn metric(&self, m: &str) -> Option<f64> {
        let x = &self.metrics;
        match m {
            "cpu" => x.cpu, "ram" => x.ram, "gpu" => x.gpu, "gputemp" => x.gputemp,
            "vram" => x.vram, "netdown" => x.netdown, "netup" => x.netup, _ => None,
        }
    }

    /// The picture of the chosen widget, when the display is in the widget view and has widgets.
    fn widget_view(&self) -> Option<crate::device::KeyView> {
        if self.profile.clock.view != crate::profile::ClockView::Widgets {
            return None;
        }
        let list = &self.profile.screen.widgets;
        let w = list.get(self.widget_at % list.len().max(1))?;
        let live = self.widget_state.get(&(self.widget_at % list.len())).map_or_else(Default::default, |s| s.live(Instant::now()));
        Some(crate::widgets::view(w, crate::widgets::Now::local(), &self.profile.font, &self.metrics, live))
    }

    /// Widgets show the time: send the display's picture when it differs from the one the deck has.
    /// The wide key belongs to the widgets: hold for the next one, a short press for the widget or the folder.
    fn widgets_turn(&self) -> bool {
        self.profile.clock.view == crate::profile::ClockView::Widgets && !self.profile.screen.widgets.is_empty()
    }

    fn tick_widgets(&mut self) -> anyhow::Result<()> {
        if self.asleep || self.deck.is_none() {
            return Ok(());
        }
        let Some(view) = self.widget_view() else { return Ok(()) };
        if self.widget_shown.as_ref() != Some(&view) {
            self.deck.as_mut().expect("connected").update_keys(&[(crate::key::SCREEN, view.clone())])?;
            self.widget_shown = Some(view);
        }
        Ok(())
    }

    /// Once a second while streaming or recording: redraw the keys whose time changed.
    fn tick_timers(&mut self) -> anyhow::Result<()> {
        if !(self.obs.stream || self.obs.record) || self.last_timer.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return Ok(());
        }
        self.last_timer = Some(Instant::now());
        let keys: Vec<_> = self.profile.pages.get(self.nav.current()).into_iter().flat_map(|p| p.keys.iter())
            .filter(|(_, d)| (self.obs.stream && d.action == "com.ulanzi.ulanzideck.obsstudio.stream")
                || (self.obs.record && d.action == "com.ulanzi.ulanzideck.obsstudio.record"))
            .map(|(id, d)| (*id, self.view(d))).collect();
        let changed: Vec<_> = keys.into_iter().filter(|k| !self.timer_shown.contains(k)).collect();
        if !changed.is_empty() {
            self.deck.as_mut().expect("connected").update_keys(&changed)?;
            self.timer_shown = changed;
        }
        Ok(())
    }

    /// Samples while a dashboard key or the load display is on screen and redraws the keys whose look changed.
    fn tick_dashboard(&mut self, os: &mut dyn Os) -> anyhow::Result<()> {
        // What is on screen decides what is sampled; the slow values (ping, programs, media) only when shown.
        let mut wants = crate::sysmon::extras::Wants::default();
        let mut shown = |w: &crate::widgets::Item| { wants.add(w); w.kind.needs_metrics() };
        let mut on_page = false;
        if let Some(p) = self.profile.pages.get(self.nav.current()) {
            for k in p.keys.values() {
                on_page |= k.action.starts_with(SYSMON) && k.action != MUTE_ACTION;
                for w in crate::widgets::items_of_def(k) {
                    on_page |= shown(&w);
                }
            }
        }
        let on_display = self.profile.clock.view == crate::profile::ClockView::Stats;
        let on_widget = self.profile.clock.view == crate::profile::ClockView::Widgets && !self.asleep
            && self.profile.screen.widgets.get(self.widget_at % self.profile.screen.widgets.len().max(1)).is_some_and(shown);
        if !(on_page || on_display || on_widget) || self.last_sample.is_some_and(|t| t.elapsed() < self.dash_poll) {
            return Ok(());
        }
        let Some(m) = os.sample_metrics(wants) else { return Ok(()) };
        self.last_sample = Some(Instant::now());
        let before = self.page_views();
        self.metrics = m;
        for name in ["cpu", "ram", "gpu", "gputemp", "vram", "netdown", "netup"] {
            if let Some(v) = self.metric(name) {
                let h = self.history.entry(name.to_string()).or_default();
                h.push(v);
                if h.len() > crate::sysmon::format::HISTORY {
                    h.remove(0);
                }
            }
        }
        let changed: Vec<_> = self.page_views().into_iter().filter(|v| !before.contains(v)).collect();
        if !changed.is_empty() {
            self.deck.as_mut().expect("connected").update_keys(&changed)?;
        }
        Ok(())
    }

    pub fn page_views(&self) -> Vec<(KeyId, KeyView)> {
        self.profile.pages.get(self.nav.current())
            .map(|p| p.keys.iter().map(|(id, def)| (*id, self.view_at(*id, def))).collect())
            .unwrap_or_default()
    }

    /// Applies OBS and Discord events; redraws only keys of the current page whose look changed.
    fn apply_events(&mut self, obs: Vec<crate::obs::ObsEvent>, discord: Vec<crate::discord::client::DiscordEvent>) -> anyhow::Result<()> {
        if obs.is_empty() && discord.is_empty() {
            return Ok(());
        }
        let before = self.page_views();
        {
            use crate::status::Part;
            let mut s = self.status.lock().expect("status lock");
            for e in &obs {
                match e {
                    crate::obs::ObsEvent::Connected => s.obs = Part::Ok,
                    crate::obs::ObsEvent::Disconnected => s.obs = Part::Off,
                    crate::obs::ObsEvent::AuthFailed => s.obs = Part::Problem("OBS rejected the WebSocket password".into()),
                    _ => {}
                }
            }
            for e in &discord {
                let mut devices = self.devices.lock().unwrap_or_else(|p| p.into_inner());
                match e {
                    crate::discord::client::DiscordEvent::Voice(v) => {
                        (devices.inputs, devices.outputs) = (v.inputs.clone(), v.outputs.clone());
                    }
                    crate::discord::client::DiscordEvent::Disconnected => *devices = Default::default(),
                    _ => {}
                }
                match e {
                    crate::discord::client::DiscordEvent::Connected => s.discord = Part::Ok,
                    crate::discord::client::DiscordEvent::Disconnected => s.discord = Part::Off,
                    _ => {}
                }
            }
        }
        for e in obs {
            self.obs.apply(e);
        }
        for e in discord {
            self.discord.apply(e);
        }
        let changed: Vec<_> = self.page_views().into_iter().filter(|v| !before.contains(v)).collect();
        // Asleep: the whole page is sent again on unlock.
        if !changed.is_empty() && !self.asleep {
            self.deck.as_mut().expect("connected").update_keys(&changed)?;
        }
        Ok(())
    }

    /// The clock (under deckd no profile wheel): opens the Dashboard folder, a second press goes back.
    /// The folder is found by name (the profile's choice, else `[clock] folder` in deckd.toml): the title of
    /// a folder key, or without one the page of that name.
    fn clock_key(&self) -> Option<crate::profile::KeyDef> {
        const FOLDER: &str = "com.ulanzi.ulanzideck.page.folder";
        let chosen = &self.profile.screen.clock_folder;
        let name = if chosen.is_empty() { crate::config::get().clock.folder.clone() } else { chosen.clone() };
        let key = self.profile.pages.values().flat_map(|p| p.keys.values()).find(|k| k.action == FOLDER && k.title == name).cloned();
        let dash = key.or_else(|| {
            let id = self.profile.pages.iter().find(|(_, p)| p.name == name)?.0;
            Some(crate::profile::KeyDef { action: FOLDER.into(), param: serde_json::json!({"ProfileUUID": id}), title: name.clone(), font: serde_json::Value::Null, icons: vec![], double: None, long: None })
        })?;
        if dash.param["ProfileUUID"].as_str() == Some(self.nav.current()) {
            Some(crate::profile::KeyDef { action: "com.ulanzi.ulanzideck.page.back".into(), ..dash })
        } else {
            Some(dash)
        }
    }

    fn mute_key(&self) -> Option<(KeyId, serde_json::Value)> {
        self.profile.pages.get(self.nav.current())?
            .keys.iter().find(|(_, d)| d.action == MUTE_ACTION).map(|(id, d)| (*id, d.font.clone()))
    }

    /// Re-reads mute if the current page shows the Ton key; true when the state changed.
    fn poll_mute(&mut self, os: &mut dyn Os) -> bool {
        if self.mute_key().is_none() {
            return false;
        }
        self.last_mute_poll = Some(Instant::now());
        match os.is_muted() {
            Ok(m) if self.muted != Some(m) => {
                self.muted = Some(m);
                true
            }
            Ok(_) => false,
            Err(e) => {
                tracing::warn!("mute state: {e:#}");
                false
            }
        }
    }

    fn redraw_mute(&mut self) -> anyhow::Result<()> {
        if let (Some((id, font)), Some(m)) = (self.mute_key(), self.muted) {
            self.deck.as_mut().expect("connected").update_keys(&[(id, crate::live::mute_view(m, &font))])?;
        }
        Ok(())
    }

    fn voice_keys(&self) -> impl Iterator<Item = (KeyId, &crate::profile::KeyDef)> {
        self.profile.pages.get(self.nav.current()).into_iter().flat_map(|p| p.keys.iter())
            .filter(|(_, d)| d.action.starts_with(crate::voice::ACTION)).map(|(id, d)| (*id, d))
    }

    /// Reads the voice changer if the current page shows one of its keys; true when it changed.
    fn poll_voice(&mut self, os: &mut dyn Os) -> bool {
        if self.voice_keys().next().is_none() {
            return false;
        }
        let now = os.voice_state();
        std::mem::replace(&mut self.voice, now) != now
    }

    fn redraw_voice(&mut self) -> anyhow::Result<()> {
        let views: Vec<_> = self.voice_keys().map(|(id, d)| (id, self.view(d))).collect();
        if !views.is_empty() {
            self.deck.as_mut().expect("connected").update_keys(&views)?;
        }
        Ok(())
    }

    fn claude_keys(&self) -> impl Iterator<Item = (KeyId, &crate::profile::KeyDef)> {
        self.profile.pages.get(self.nav.current()).into_iter().flat_map(|p| p.keys.iter())
            .filter(|(_, d)| d.action.starts_with(crate::claude::ACTION)).map(|(id, d)| (*id, d))
    }

    /// A page is drawn anew: the press guard starts again.
    fn enter_claude(&mut self, os: &mut dyn Os) {
        os.claude_hidden();
        self.poll_claude(os);
    }

    /// Reads Claude Code if the current page shows one of its keys; true when it changed.
    fn poll_claude(&mut self, os: &mut dyn Os) -> bool {
        if self.claude_keys().next().is_none() {
            return false;
        }
        let now = os.claude_state();
        let changed = self.claude != now;
        self.claude = now;
        changed
    }

    fn redraw_claude(&mut self) -> anyhow::Result<()> {
        let views: Vec<_> = self.claude_keys().map(|(id, d)| (id, self.view(d))).collect();
        if !views.is_empty() {
            self.deck.as_mut().expect("connected").update_keys(&views)?;
        }
        Ok(())
    }

    /// "Test: press key" in the editor: runs the key's action once, wherever the deck is. Pages stay.
    pub fn test_press(&mut self, page: &str, key: KeyId, os: &mut dyn Os) {
        let Some(def) = self.profile.pages.get(page).and_then(|p| p.keys.get(&key)).cloned() else { return };
        if matches!(def.action.as_str(), "com.ulanzi.ulanzideck.page.folder" | "com.ulanzi.ulanzideck.page.back") {
            return;
        }
        tracing::debug!("test press {key:?} -> {}", def.action);
        // A plugin only has the keys of the page on screen.
        if page == self.nav.current() && os.plugins_press(key, true) {
            os.plugins_press(key, false);
            return;
        }
        if def.action == "com.ulanzi.ulanzideck.obsstudio.replaybuffersave" && self.obs.stream {
            os.twitch_clip();
        }
        let outcome = actions::press(&def, &mut Navigator::new(page), os, &|_| false);
        // Nobody holds the key: push to talk ends at once.
        if def.action == "com.buzs.ulanzideck.discord.pushtotalk" {
            os.discord(crate::discord::client::Cmd::Ptt(false));
        }
        if outcome == Outcome::StateChanged && self.deck.is_some() {
            self.poll_mute(os);
            self.poll_voice(os);
            if let Err(e) = self.redraw_mute().and_then(|()| self.redraw_voice()) {
                tracing::debug!("redraw after a test press: {e:#}");
            }
        }
    }

    /// One turn of the main loop. `open` connects the deck, `ulanzi_running` guards the hand-over.
    pub fn step(&mut self, open: &mut dyn FnMut() -> anyhow::Result<Box<dyn Deck>>, ulanzi_running: bool,
                os: &mut dyn Os, time_hms: &dyn Fn() -> String) -> Step {
        self.status.lock().expect("status lock").ulanzi_running = ulanzi_running;
        if ulanzi_running {
            // Ulanzi Studio runs its own copy of every plugin.
            os.plugins_show(&[], &[]);
            if self.deck.take().is_some() {
                tracing::info!("Ulanzi Studio started: deck released");
                self.status.lock().expect("status lock").deck = crate::status::Part::Off;
            }
            return Step::Wait;
        }
        match self.turn(open, os, time_hms) {
            Ok(()) => {
                self.last_error = None;
                self.status.lock().expect("status lock").deck = crate::status::Part::Ok;
                Step::Idle
            }
            Err(e) => {
                // Unplugged deck: one line, not one every 2 s.
                let msg = format!("{e:#}");
                self.status.lock().expect("status lock").deck = crate::status::Part::Problem(msg.clone());
                if self.last_error.as_deref() != Some(msg.as_str()) {
                    tracing::warn!("deck: {msg} (retrying every 2 s)");
                    self.last_error = Some(msg);
                }
                self.deck = None; // reconnect next time, page stack is kept
                os.plugins_release();
                Step::Wait
            }
        }
    }

    /// The settings of the deck itself, after connecting and after a profile change.
    fn set_up(&mut self, deck: &mut dyn Deck) -> anyhow::Result<()> {
        deck.set_brightness(self.profile.brightness)?;
        deck.set_standby(self.profile.screen.standby_minutes)?;
        let picture = |path: &std::path::Path| {
            let ext = path.extension()?.to_string_lossy().into_owned();
            match std::fs::read(path) {
                Ok(bytes) => Some((ext, bytes)),
                Err(e) => {
                    tracing::warn!("device picture not readable: {e}");
                    None
                }
            }
        };
        let widget = self.widget_view();
        let mut screen = crate::device::ScreenView { view: self.profile.clock.view, background: picture(&self.profile.screen.background), text: String::new() };
        if let Some(w) = &widget {
            screen.background = w.icon.clone();
            screen.text = w.text.clone();
        }
        self.widget_shown = widget;
        deck.set_screen(screen);
        // The deck keeps the standby picture: written only when it is another one (content-named files).
        let name = self.profile.screen.standby_picture.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if self.standby_sent.is_none() {
            self.standby_sent = self.standby_marker.as_ref().and_then(|m| std::fs::read_to_string(m).ok());
        }
        if !name.is_empty() && self.standby_sent.as_deref() != Some(name.as_str())
            && let Some((_, jpg)) = picture(&self.profile.screen.standby_picture) {
                deck.set_standby_picture(&jpg)?;
                if let Some(m) = &self.standby_marker {
                    let _ = std::fs::write(m, &name);
                }
                self.standby_sent = Some(name);
                tracing::info!("standby picture sent to the deck");
            }
        Ok(())
    }

    /// Runs a pressed key's action and shows what it changed.
    fn fire(&mut self, def: crate::profile::KeyDef, os: &mut dyn Os) -> anyhow::Result<()> {
        if def.action == crate::sequence::ACTION {
            return self.run_sequence(&def, os);
        }
        // Clip key while live: also a Twitch marker + clip (plan 3b); offline only the OBS replay.
        if def.action == "com.ulanzi.ulanzideck.obsstudio.replaybuffersave" && self.obs.stream {
            os.twitch_clip();
        }
        if def.action == "com.buzs.ulanzideck.discord.pushtotalk" {
            self.ptt_held = true;
        }
        // Toggles that need the state OBS last reported.
        match def.action.strip_prefix("com.ulanzi.ulanzideck.obsstudio.") {
            Some("sceneitem") => {
                let (scene, id) = (str_param(&def, "sceneName"), def.param["sceneItemId"].as_u64().unwrap_or_default());
                let on = self.obs.items.get(&(scene.clone(), id)).copied().unwrap_or(false);
                if let Err(e) = os.obs("SetSceneItemEnabled", serde_json::json!({"sceneName": scene, "sceneItemId": id, "sceneItemEnabled": !on})) {
                    tracing::warn!("{}: {e:#}", def.action);
                }
                return Ok(());
            }
            Some("filter") => {
                let (source, filter) = (str_param(&def, "sourceName"), str_param(&def, "filterName"));
                let on = self.obs.filters.get(&(source.clone(), filter.clone())).copied().unwrap_or(false);
                if let Err(e) = os.obs("SetSourceFilterEnabled", serde_json::json!({"sourceName": source, "filterName": filter, "filterEnabled": !on})) {
                    tracing::warn!("{}: {e:#}", def.action);
                }
                return Ok(());
            }
            _ => {}
        }
        let pages = &self.profile.pages;
        match actions::press(&def, &mut self.nav, os, &|p| pages.contains_key(p)) {
            Outcome::PageChanged => self.show_current(os)?,
            Outcome::StateChanged => {
                self.poll_mute(os);
                self.redraw_mute()?;
                if self.poll_voice(os) {
                    self.redraw_voice()?;
                }
                if self.poll_claude(os) {
                    self.redraw_claude()?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn turn(&mut self, open: &mut dyn FnMut() -> anyhow::Result<Box<dyn Deck>>, os: &mut dyn Os,
            time_hms: &dyn Fn() -> String) -> anyhow::Result<()> {
        if self.deck.is_none() {
            let t = Instant::now();
            let mut d = open()?;
            self.set_up(d.as_mut())?;
            self.poll_mute(os);
            self.poll_voice(os);
            self.enter_claude(os);
            self.arrange_plugins(os);
            d.show_page(&self.page_views())?;
            self.deck = Some(d);
            self.gestures.clear();
            self.redraw = false;
            self.asleep = false;
            tracing::info!("deck connected after {:?}, page {}", t.elapsed(), self.nav.current());
        }
        // Locked PC: the standby picture at once and silence, as Ulanzi Studio does; keys do nothing meanwhile.
        if os.locked() {
            self.gestures.clear();
            self.seq_due.clear();
            if !self.asleep {
                if std::mem::take(&mut self.ptt_held) {
                    os.discord(crate::discord::client::Cmd::Ptt(false));
                }
                self.deck.as_mut().expect("connected").sleep()?;
                self.asleep = true;
                tracing::debug!("PC locked: deck in standby");
            }
            if let Some(Incoming::Key(DeckEvent::KeyUp(id))) = self.deck.as_mut().expect("connected").read(READ_TIMEOUT)? {
                os.plugins_press(id, false);
            }
            let (obs, discord) = (os.obs_events(), os.discord_events());
            self.apply_events(obs, discord)?;
            return self.poll_plugins(os);
        }
        if std::mem::take(&mut self.asleep) {
            self.redraw = true;
        }
        let redraw = std::mem::take(&mut self.redraw);
        if redraw {
            self.gestures.clear();
            let mut d = self.deck.take().expect("connected");
            let set = self.set_up(d.as_mut());
            self.deck = Some(d);
            set?;
            self.poll_mute(os);
            self.poll_voice(os);
            self.enter_claude(os);
            self.arrange_plugins(os);
            self.ask_obs(os);
            let views = self.page_views();
            self.deck.as_mut().expect("connected").show_page(&views)?;
        }
        self.follow_app(os)?;
        // A new profile may have changed what the display shows.
        let mut alive_due = redraw || self.last_alive.elapsed() >= KEEP_ALIVE;
        let input = self.wait_input(os)?;
        let now = Instant::now();
        match input {
            Some(Incoming::Key(DeckEvent::KeyDown(id))) => {
                // The waiting press goes first, also before a plugin's key, so the order of presses holds.
                if let Some(first) = self.gestures.flush(id) {
                    self.fire(first, os)?;
                    alive_due = true;
                }
                // A plugin's key is the plugin's alone.
                let def = (!os.plugins_press(id, true)).then(|| self.profile.pages.get(self.nav.current()).and_then(|p| p.keys.get(&id)).cloned()).flatten();
                tracing::debug!("key {id:?} -> {}", def.as_ref().map_or("(empty)", |d| d.action.as_str()));
                if def.as_ref().is_some_and(|d| crate::widgets::is_key(&d.action)) {
                    self.kw_down = Some((id, Instant::now()));
                    alive_due = true;
                } else if let Some(def) = def {
                    // Fresh time: firing the waiting press above must not count as holding this key.
                    if let Some(def) = self.gestures.down(id, def, Instant::now()) {
                        self.fire(def, os)?;
                    }
                    alive_due = true; // Ulanzi refreshes the display after every press
                }
            }
            Some(Incoming::Screen) => {
                if let Some(first) = self.gestures.flush(crate::key::SCREEN) {
                    self.fire(first, os)?;
                }
                if self.widgets_turn() {
                    // Several widgets: a hold shows the next one (on release); a short press acts as usual.
                    self.wide_down = Some(Instant::now());
                } else if let Some(def) = self.clock_key() {
                    self.fire(def, os)?;
                }
                alive_due = true;
            }
            Some(Incoming::ScreenUp) => {
                if let Some(down) = self.wide_down.take() {
                    if down.elapsed() >= crate::gesture::LONG {
                        self.widget_at = (self.widget_at + 1) % self.profile.screen.widgets.len().max(1);
                        self.tick_widgets()?;
                    } else {
                        let list = &self.profile.screen.widgets;
                        let at = self.widget_at % list.len().max(1);
                        if list.get(at).is_some_and(|w| w.kind.takes_press()) {
                            let kind = list[at].kind;
                            self.widget_state.entry(at).or_default().press(kind, Instant::now());
                            self.tick_widgets()?;
                        } else if let Some(def) = self.clock_key() {
                            self.fire(def, os)?;
                        }
                    }
                    alive_due = true;
                }
            }
            // Answer to the handshake: firmware version for the setup page.
            Some(Incoming::DeviceInfo(info)) => {
                let v: serde_json::Value = serde_json::from_str(&info).unwrap_or_default();
                let fw = v["Dversion"].as_str().map(str::to_string);
                let mut s = self.status.lock().expect("status lock");
                if s.firmware != fw {
                    tracing::info!("deck firmware {}", fw.as_deref().unwrap_or("unknown"));
                }
                s.firmware = fw;
            }
            Some(Incoming::Key(DeckEvent::KeyUp(id))) => {
                os.plugins_press(id, false);
                if std::mem::take(&mut self.ptt_held) {
                    os.discord(crate::discord::client::Cmd::Ptt(false));
                }
                if let Some((down, since)) = self.kw_down.take_if(|d| d.0 == id) {
                    self.widget_key_up(down, since.elapsed())?;
                    alive_due = true;
                }
                if let Some(def) = self.gestures.up(id, now) {
                    self.fire(def, os)?;
                    alive_due = true;
                }
            }
            _ => {}
        }
        for def in self.gestures.tick(Instant::now()) {
            self.fire(def, os)?;
            alive_due = true;
        }
        if self.last_mute_poll.is_none_or(|t| t.elapsed() >= MUTE_POLL) && self.poll_mute(os) {
            self.redraw_mute()?;
        }
        if self.poll_voice(os) {
            self.redraw_voice()?;
        }
        if self.poll_claude(os) {
            self.redraw_claude()?;
        }
        let (obs, discord) = (os.obs_events(), os.discord_events());
        self.apply_events(obs, discord)?;
        if std::mem::take(&mut self.obs.fresh) {
            self.ask_obs(os);
        }
        self.poll_plugins(os)?;
        self.tick_timers()?;
        self.tick_http(os)?;
        self.tick_sequences(os)?;
        self.tick_dashboard(os)?;
        self.tick_key_widgets()?;
        self.tick_widgets()?;
        if alive_due {
            let load = |m: Option<f64>| m.unwrap_or_default().clamp(0.0, 100.0).round() as u8;
            let load = [load(self.metrics.cpu), load(self.metrics.ram), load(self.metrics.gpu)];
            let data = crate::device::proto::small_window(self.profile.clock, load, &time_hms(), &today());
            self.deck.as_mut().expect("connected").keep_alive(&data)?;
            self.last_alive = Instant::now();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::mock::MockDeck;
    use std::cell::RefCell;
    use std::rc::Rc;

    struct Shared(Rc<RefCell<MockDeck>>);
    impl Deck for Shared {
        fn read(&mut self, t: Duration) -> anyhow::Result<Option<Incoming>> { self.0.borrow_mut().read(t) }
        fn show_page(&mut self, k: &[(KeyId, KeyView)]) -> anyhow::Result<()> { self.0.borrow_mut().show_page(k) }
        fn update_keys(&mut self, k: &[(KeyId, KeyView)]) -> anyhow::Result<()> { self.0.borrow_mut().update_keys(k) }
        fn set_brightness(&mut self, p: u8) -> anyhow::Result<()> { self.0.borrow_mut().set_brightness(p) }
        fn keep_alive(&mut self, d: &[u8]) -> anyhow::Result<()> { self.0.borrow_mut().keep_alive(d) }
        fn set_standby(&mut self, m: u16) -> anyhow::Result<()> { self.0.borrow_mut().set_standby(m) }
        fn set_standby_picture(&mut self, j: &[u8]) -> anyhow::Result<()> { self.0.borrow_mut().set_standby_picture(j) }
        fn set_screen(&mut self, s: crate::device::ScreenView) { self.0.borrow_mut().set_screen(s) }
        fn sleep(&mut self) -> anyhow::Result<()> { self.0.borrow_mut().sleep() }
    }

    struct NoOs;
    impl Os for NoOs {
        fn shell_open(&mut self, _: &str) -> anyhow::Result<()> { Ok(()) }
        fn send_combo(&mut self, _: &[u16]) -> anyhow::Result<()> { Ok(()) }
    }

    fn setup() -> (Runner, Rc<RefCell<MockDeck>>, Rc<RefCell<usize>>) {
        let profile = crate::profile::ulanzi::load_active(std::path::Path::new("tests/fixtures/ulanzi")).unwrap();
        (Runner::new(profile, Default::default()), Rc::new(RefCell::new(MockDeck::default())), Rc::new(RefCell::new(0)))
    }

    fn run(r: &mut Runner, mock: &Rc<RefCell<MockDeck>>, opens: &Rc<RefCell<usize>>, ulanzi: bool, n: usize) -> Vec<Step> {
        let (m, o) = (mock.clone(), opens.clone());
        let mut open = move || -> anyhow::Result<Box<dyn Deck>> { *o.borrow_mut() += 1; Ok(Box::new(Shared(m.clone()))) };
        (0..n).map(|_| r.step(&mut open, ulanzi, &mut NoOs, &|| "12:00:00".into())).collect()
    }

    fn key(s: &str) -> Incoming { Incoming::Key(DeckEvent::KeyDown(KeyId::parse(s).unwrap())) }

    use std::cell::Cell;
    #[derive(Clone, Default)]
    struct MuteOs { muted: Rc<Cell<bool>>, polls: Rc<Cell<usize>> }
    impl Os for MuteOs {
        fn shell_open(&mut self, _: &str) -> anyhow::Result<()> { Ok(()) }
        fn send_combo(&mut self, _: &[u16]) -> anyhow::Result<()> { Ok(()) }
        fn is_muted(&mut self) -> anyhow::Result<bool> { self.polls.set(self.polls.get() + 1); Ok(self.muted.get()) }
        fn toggle_mute(&mut self) -> anyhow::Result<bool> { self.muted.set(!self.muted.get()); Ok(self.muted.get()) }
    }

    fn run_os(r: &mut Runner, mock: &Rc<RefCell<MockDeck>>, os: &mut MuteOs, n: usize) {
        let m = mock.clone();
        let mut open = move || -> anyhow::Result<Box<dyn Deck>> { Ok(Box::new(Shared(m.clone()))) };
        for _ in 0..n {
            r.step(&mut open, false, os, &|| "12:00:00".into());
        }
    }


    use serde_json::json;

    #[derive(Default)]
    struct VoiceOs { state: crate::voice::State }
    impl Os for VoiceOs {
        fn shell_open(&mut self, _: &str) -> anyhow::Result<()> { Ok(()) }
        fn send_combo(&mut self, _: &[u16]) -> anyhow::Result<()> { Ok(()) }
        fn voice(&mut self, c: crate::voice::Cmd) -> anyhow::Result<()> { self.state.apply(c); Ok(()) }
        fn voice_state(&mut self) -> crate::voice::State { self.state }
    }

    fn voice_setup() -> (Runner, Rc<RefCell<MockDeck>>, VoiceOs, impl FnMut(&mut Runner, &mut VoiceOs)) {
        let (mut r, mock, _) = setup();
        let page = r.nav.current().to_string();
        let def = crate::profile::KeyDef { action: "com.deckd.voice.echo".into(), param: json!({}), title: String::new(), font: json!({}), icons: vec![], double: None, long: None };
        r.profile.pages.get_mut(&page).unwrap().keys.insert(TON, def);
        let os = VoiceOs { state: crate::voice::State { enabled: true, available: true, ..Default::default() } };
        let m = mock.clone();
        let mut open = move || -> anyhow::Result<Box<dyn Deck>> { Ok(Box::new(Shared(m.clone()))) };
        let step = move |r: &mut Runner, os: &mut VoiceOs| { r.step(&mut open, false, os, &|| "12:00:00".into()); };
        (r, mock, os, step)
    }

    fn icon(v: &KeyView) -> String { String::from_utf8(v.icon.clone().unwrap().1).unwrap() }

    #[derive(Default)]
    struct ClaudeOs { view: crate::claude::View, hidden: usize }
    impl Os for ClaudeOs {
        fn shell_open(&mut self, _: &str) -> anyhow::Result<()> { Ok(()) }
        fn send_combo(&mut self, _: &[u16]) -> anyhow::Result<()> { Ok(()) }
        fn claude_state(&mut self) -> crate::claude::View { self.view.clone() }
        fn claude_hidden(&mut self) { self.hidden += 1 }
    }

    #[test]
    fn deck_redraws_claude_keys_when_the_state_changes() {
        let (mut r, mock, _) = setup();
        let page = r.nav.current().to_string();
        let def = crate::profile::KeyDef { action: "com.deckd.claude.session".into(), param: json!({"slot": "1"}), title: String::new(), font: json!({}), icons: vec![], double: None, long: None };
        r.profile.pages.get_mut(&page).unwrap().keys.insert(TON, def);
        let m = mock.clone();
        let mut open = move || -> anyhow::Result<Box<dyn Deck>> { Ok(Box::new(Shared(m.clone()))) };
        let mut os = ClaudeOs::default();
        r.step(&mut open, false, &mut os, &|| "12:00:00".into());
        let n = mock.borrow().updated.len();
        os.view.sessions.push(crate::claude::Session { name: "deckd".into(), state: crate::claude::State::Working });
        r.step(&mut open, false, &mut os, &|| "12:00:00".into());
        assert_eq!(mock.borrow().updated.len(), n + 1);
        assert!(mock.borrow().updated.last().unwrap()[0].1.text.contains("deckd"));
    }

    /// A request that was already on screen counts as new again after a page change: a double press on the
    /// navigation key must not land on Allow.
    #[test]
    fn a_page_change_restarts_the_claude_press_guard() {
        let (mut r, mock, _) = setup();
        let page = r.nav.current().to_string();
        let other = r.profile.pages.keys().find(|p| **p != page).unwrap().clone();
        let def = crate::profile::KeyDef { action: "com.ulanzi.ulanzideck.page.folder".into(), param: json!({"ProfileUUID": other}), title: String::new(), font: json!({}), icons: vec![], double: None, long: None };
        r.profile.pages.get_mut(&page).unwrap().keys.insert(TON, def);
        let m = mock.clone();
        let mut open = move || -> anyhow::Result<Box<dyn Deck>> { Ok(Box::new(Shared(m.clone()))) };
        let mut os = ClaudeOs::default();
        r.step(&mut open, false, &mut os, &|| "12:00:00".into());
        let n = os.hidden;
        mock.borrow_mut().input.push_back(Incoming::Key(DeckEvent::KeyDown(TON)));
        r.step(&mut open, false, &mut os, &|| "12:00:00".into());
        assert_eq!((r.nav.current(), os.hidden), (other.as_str(), n + 1));
    }

    #[test]
    fn voice_press_reports_state_change() {
        let (mut r, mock, mut os, mut step) = voice_setup();
        step(&mut r, &mut os);
        let before = icon(&mock.borrow().shown[0].iter().find(|(id, _)| *id == TON).unwrap().1);
        mock.borrow_mut().input.push_back(Incoming::Key(DeckEvent::KeyDown(TON)));
        step(&mut r, &mut os);
        assert_eq!(os.state.active, Some(crate::voice::Mod::Echo));
        let m = mock.borrow();
        let last = &m.updated.last().unwrap()[0];
        assert_eq!((last.0, icon(&last.1) != before), (TON, true));
    }

    #[test]
    fn deck_redraws_voice_keys_when_state_changes_elsewhere() {
        let (mut r, mock, mut os, mut step) = voice_setup();
        step(&mut r, &mut os);
        let n = mock.borrow().updated.len();
        os.state.available = false; // the microphone was pulled
        step(&mut r, &mut os);
        assert_eq!(mock.borrow().updated.len(), n + 1);
    }

    #[test]
    fn no_redraw_when_nothing_changed() {
        let (mut r, mock, mut os, mut step) = voice_setup();
        step(&mut r, &mut os);
        let n = mock.borrow().updated.len();
        step(&mut r, &mut os);
        step(&mut r, &mut os);
        assert_eq!(mock.borrow().updated.len(), n);
    }

    #[derive(Default)]
    struct ObsOs { queue: Rc<RefCell<Vec<crate::obs::ObsEvent>>>, sent: Vec<String>, data: Vec<serde_json::Value>, twitch: usize }
    impl Os for ObsOs {
        fn shell_open(&mut self, _: &str) -> anyhow::Result<()> { Ok(()) }
        fn send_combo(&mut self, _: &[u16]) -> anyhow::Result<()> { Ok(()) }
        fn obs_events(&mut self) -> Vec<crate::obs::ObsEvent> { std::mem::take(&mut self.queue.borrow_mut()) }
        fn obs(&mut self, kind: &str, data: serde_json::Value) -> anyhow::Result<()> { self.sent.push(kind.into()); self.data.push(data); Ok(()) }
        fn twitch_clip(&mut self) { self.twitch += 1; }
    }

    const CLIP: KeyId = KeyId { col: 1, row: 2 };

    #[derive(Default)]
    struct DashOs { samples: usize }
    impl Os for DashOs {
        fn shell_open(&mut self, _: &str) -> anyhow::Result<()> { Ok(()) }
        fn send_combo(&mut self, _: &[u16]) -> anyhow::Result<()> { Ok(()) }
        fn sample_metrics(&mut self, _: crate::sysmon::extras::Wants) -> Option<crate::sysmon::sample::Metrics> {
            self.samples += 1;
            Some(crate::sysmon::sample::Metrics { cpu: Some(10.0 * self.samples as f64), ..Default::default() })
        }
    }

    fn step_dash(r: &mut Runner, mock: &Rc<RefCell<MockDeck>>, os: &mut DashOs, input: Option<Incoming>) {
        if let Some(i) = input { mock.borrow_mut().input.push_back(i); }
        let m = mock.clone();
        let mut open = move || -> anyhow::Result<Box<dyn Deck>> { Ok(Box::new(Shared(m.clone()))) };
        r.step(&mut open, false, os, &|| "12:00:00".into());
    }

    const CPU: KeyId = KeyId { col: 1, row: 0 };

    #[test]
    fn dashboard_updates_every_tick() {
        let (mut r, mock, _) = setup();
        r.dash_poll = Duration::ZERO;
        let mut os = DashOs::default();
        step_dash(&mut r, &mock, &mut os, None);
        step_dash(&mut r, &mock, &mut os, Some(Incoming::Screen)); // clock -> dashboard
        step_dash(&mut r, &mock, &mut os, None);
        let up = mock.borrow().updated.last().cloned().unwrap();
        let cpu = up.iter().find(|(id, _)| *id == CPU).unwrap();
        assert!(cpu.1.text.starts_with("CPU
") && cpu.1.text.ends_with(" %"), "{}", cpu.1.text);
    }

    #[test]
    fn no_sampling_off_dashboard() {
        let (mut r, mock, _) = setup();
        r.dash_poll = Duration::ZERO;
        let mut os = DashOs::default();
        for _ in 0..3 { step_dash(&mut r, &mock, &mut os, None); }
        assert_eq!(os.samples, 0);
    }

    #[test]
    fn values_kept_while_away() {
        let (mut r, mock, _) = setup();
        r.dash_poll = Duration::ZERO;
        let mut os = DashOs::default();
        step_dash(&mut r, &mock, &mut os, None);
        step_dash(&mut r, &mock, &mut os, Some(Incoming::Screen));
        step_dash(&mut r, &mock, &mut os, None);
        step_dash(&mut r, &mock, &mut os, Some(Incoming::Screen)); // back to main
        let samples = os.samples;
        r.dash_poll = Duration::from_secs(3600); // no new sample on return
        step_dash(&mut r, &mock, &mut os, Some(Incoming::Screen)); // dashboard again
        assert_eq!(os.samples, samples);
        let shown = mock.borrow().shown.last().cloned().unwrap();
        assert!(shown.iter().find(|(id, _)| *id == CPU).unwrap().1.text.starts_with("CPU
"), "last value shown right away");
    }

    #[test]
    fn clip_live_triggers_twitch_and_replay() {
        let (mut r, mock, mut os) = on_stream_page();
        feed(&mut r, &mock, &mut os, vec![crate::obs::ObsEvent::Stream(true)]);
        mock.borrow_mut().input.push_back(Incoming::Key(DeckEvent::KeyDown(CLIP)));
        feed(&mut r, &mock, &mut os, vec![]);
        assert_eq!(os.twitch, 1);
        assert_eq!(os.sent, ["SaveReplayBuffer"]);
    }

    #[test]
    fn clip_offline_no_twitch() {
        let (mut r, mock, mut os) = on_stream_page();
        mock.borrow_mut().input.push_back(Incoming::Key(DeckEvent::KeyDown(CLIP)));
        feed(&mut r, &mock, &mut os, vec![]);
        assert_eq!(os.twitch, 0);
        assert_eq!(os.sent, ["SaveReplayBuffer"]);
    }

    /// Runner on the Stream page (main 1_0) with OBS events fed through `os.queue`.
    fn on_stream_page() -> (Runner, Rc<RefCell<MockDeck>>, ObsOs) {
        let (mut r, mock, _) = setup();
        let mut os = ObsOs::default();
        let m = mock.clone();
        let mut open = move || -> anyhow::Result<Box<dyn Deck>> { Ok(Box::new(Shared(m.clone()))) };
        r.step(&mut open, false, &mut os, &|| "12:00:00".into());
        mock.borrow_mut().input.push_back(key("1_0"));
        r.step(&mut open, false, &mut os, &|| "12:00:00".into());
        (r, mock, os)
    }

    fn feed(r: &mut Runner, mock: &Rc<RefCell<MockDeck>>, os: &mut ObsOs, ev: Vec<crate::obs::ObsEvent>) {
        os.queue.borrow_mut().extend(ev);
        let m = mock.clone();
        let mut open = move || -> anyhow::Result<Box<dyn Deck>> { Ok(Box::new(Shared(m.clone()))) };
        r.step(&mut open, false, os, &|| "12:00:00".into());
    }

    const LIVE: KeyId = KeyId { col: 2, row: 0 };
    const MIC: KeyId = KeyId { col: 4, row: 0 };

    #[test]
    fn stream_event_updates_live_key() {
        let (mut r, mock, mut os) = on_stream_page();
        let live = r.profile.pages[r.nav.current()].keys[&LIVE].clone();
        feed(&mut r, &mock, &mut os, vec![crate::obs::ObsEvent::Connected, crate::obs::ObsEvent::Stream(true)]);
        let up = mock.borrow().updated.last().cloned().unwrap();
        // Live: dark timer key, title plus running time.
        assert_eq!(up, vec![(LIVE, crate::live::timer_view(true, &live.title, "0:00", &live.font))]);
    }

    fn obs_key(action: &str, param: serde_json::Value) -> crate::profile::KeyDef {
        crate::profile::KeyDef { action: format!("com.ulanzi.ulanzideck.obsstudio.{action}"), param, title: "K".into(),
            font: serde_json::json!({}), icons: vec![], double: None, long: None }
    }

    #[test]
    fn scene_item_and_filter_keys_follow_obs_and_toggle() {
        use crate::obs::ObsEvent::{Filter, SceneItem};
        let (mut r, mock, mut os) = on_stream_page();
        let item = obs_key("sceneitem", serde_json::json!({"sceneName": "A", "sceneItemId": 4, "sourceName": "Cam"}));
        let filter = obs_key("filter", serde_json::json!({"sourceName": "Cam", "filterName": "Blur"}));
        // Unknown state counts as off: the first press switches on.
        r.fire(item.clone(), &mut os).unwrap();
        r.fire(filter.clone(), &mut os).unwrap();
        assert_eq!(os.sent, ["SetSceneItemEnabled", "SetSourceFilterEnabled"]);
        assert_eq!((os.data[0]["sceneItemEnabled"].clone(), os.data[1]["filterEnabled"].clone()), (true.into(), true.into()));
        feed(&mut r, &mock, &mut os, vec![
            SceneItem { scene: "A".into(), id: 4, enabled: true },
            Filter { source: "Cam".into(), filter: "Blur".into(), enabled: true },
        ]);
        r.fire(item.clone(), &mut os).unwrap();
        r.fire(filter, &mut os).unwrap();
        assert_eq!((os.data[2]["sceneItemEnabled"].clone(), os.data[3]["filterEnabled"].clone()), (false.into(), false.into()));
        // Another scene's item with the same id is not this key's.
        feed(&mut r, &mock, &mut os, vec![SceneItem { scene: "B".into(), id: 4, enabled: false }]);
        assert!(r.obs.items[&("A".to_string(), 4)]);
        let _ = item;
    }

    #[test]
    fn obs_connect_asks_for_the_state_of_item_and_filter_keys_once() {
        let (mut r, mock, mut os) = on_stream_page();
        let page = r.nav.current().to_string();
        let pos = |c| KeyId { col: c, row: 2 };
        let keys = &mut r.profile.pages.get_mut(&page).unwrap().keys;
        keys.insert(pos(0), obs_key("sceneitem", serde_json::json!({"sceneName": "A", "sceneItemId": 4})));
        keys.insert(pos(1), obs_key("filter", serde_json::json!({"sourceName": "Cam", "filterName": "Blur"})));
        os.sent.clear();
        feed(&mut r, &mock, &mut os, vec![crate::obs::ObsEvent::Connected]);
        let mut asked = os.sent.clone();
        asked.sort();
        assert_eq!(asked, ["GetSceneItemEnabled", "GetSourceFilter"]);
        feed(&mut r, &mock, &mut os, vec![]);
        assert_eq!(os.sent.len(), 2, "only once");
    }

    #[test]
    fn mic_mute_event_only_matching_uuid() {
        use crate::obs::ObsEvent::InputMute;
        let (mut r, mock, mut os) = on_stream_page();
        feed(&mut r, &mock, &mut os, vec![InputMute { uuid: "someone-else".into(), name: "Desktop".into(), muted: true }]);
        assert!(mock.borrow().updated.is_empty());
        feed(&mut r, &mock, &mut os, vec![InputMute { uuid: "fc448a95-e7e9-4a84-8372-06a82c42d30f".into(), name: "Mic".into(), muted: true }]);
        let up = mock.borrow().updated.last().cloned().unwrap();
        assert_eq!(up.len(), 1);
        assert_eq!((up[0].0, up[0].1.text.as_str()), (MIC, "MUTED"));
    }

    #[test]
    fn active_scene_is_marked_in_title() {
        let (mut r, mock, mut os) = on_stream_page();
        feed(&mut r, &mock, &mut os, vec![crate::obs::ObsEvent::Scene("BRB".into())]);
        let up = mock.borrow().updated.last().cloned().unwrap();
        assert_eq!(up.len(), 1);
        assert_eq!((up[0].0, up[0].1.text.as_str()), (KeyId { col: 3, row: 1 }, "● BRB"));
        feed(&mut r, &mock, &mut os, vec![crate::obs::ObsEvent::Scene("Intro 2".into())]);
        let up = mock.borrow().updated.last().cloned().unwrap();
        let titles: Vec<_> = up.iter().map(|(_, v)| v.text.as_str()).collect();
        assert!(titles.contains(&"BRB") && titles.contains(&"● Intro"), "{titles:?}");
    }

    #[test]
    fn clock_toggles_dashboard() {
        let (mut r, mock, opens) = setup();
        let start = r.nav.current().to_string();
        run(&mut r, &mock, &opens, false, 1);
        mock.borrow_mut().input.push_back(Incoming::Screen);
        run(&mut r, &mock, &opens, false, 1);
        assert!(mock.borrow().shown.last().unwrap().iter().any(|(_, v)| v.text.starts_with("CPU")), "dashboard shown");
        mock.borrow_mut().input.push_back(Incoming::Screen);
        run(&mut r, &mock, &opens, false, 1);
        assert_eq!(r.nav.current(), start);
    }

    #[test]
    fn reload_keeps_existing_page_else_start() {
        let (mut r, mock, opens) = setup();
        run(&mut r, &mock, &opens, false, 1);
        let start = r.nav.current().to_string();
        mock.borrow_mut().input.push_back(key("0_0")); // into Apps
        run(&mut r, &mock, &opens, false, 1);
        let sub = r.nav.current().to_string();
        let fresh = || crate::profile::ulanzi::load_active(std::path::Path::new("tests/fixtures/ulanzi")).unwrap();
        let mut edited = fresh();
        edited.brightness = 33;
        edited.pages.get_mut(&sub).unwrap().keys.values_mut().next().unwrap().title = "EDITED".into();
        r.reload(edited);
        run(&mut r, &mock, &opens, false, 1);
        assert_eq!(r.nav.current(), sub, "same page");
        assert_eq!(*opens.borrow(), 1, "redrawn on the open connection");
        assert!(mock.borrow().shown.last().unwrap().iter().any(|(_, v)| v.text == "EDITED"));
        assert_eq!(mock.borrow().brightness, Some(33));
        r.nav.back();
        assert_eq!(r.nav.current(), start, "back still leads to the start page");
        r.nav.open(&sub);
        let mut gone = fresh();
        gone.pages.remove(&sub);
        r.reload(gone);
        run(&mut r, &mock, &opens, false, 1);
        assert_eq!(r.nav.current(), start, "deleted page: start page");
    }

    #[test]
    fn discord_devices_come_from_voice_settings() {
        use crate::discord::client::{DiscordEvent, Voice};
        let (mut r, _, _) = setup();
        let v = Voice { outputs: vec![("k".into(), "Headset".into())], inputs: vec![("m".into(), "Mic".into())], ..Default::default() };
        r.apply_events(vec![], vec![DiscordEvent::Voice(v)]).ok();
        assert_eq!(r.devices.lock().unwrap().outputs[0].1, "Headset");
        assert_eq!(r.devices.lock().unwrap().inputs[0].0, "m");
        r.apply_events(vec![], vec![DiscordEvent::Disconnected]).ok();
        assert!(r.devices.lock().unwrap().outputs.is_empty(), "Discord gone: nothing to offer");
        assert!(!serde_json::to_string(&*r.status.lock().unwrap()).unwrap().contains("Headset"), "device names stay out of the status");
    }

    #[test]
    fn test_press_runs_without_changing_page() {
        let (mut r, _, _) = setup();
        let start = r.nav.current().to_string();
        let mut os = ObsOs::default();
        r.test_press(&start, KeyId::parse("0_0").unwrap(), &mut os); // folder: nothing to try
        assert_eq!(r.nav.current(), start);
        let (page, id) = r.profile.pages.iter()
            .find_map(|(p, pg)| pg.keys.iter().find(|(_, d)| d.action.ends_with("obsstudio.record")).map(|(k, _)| (p.clone(), *k))).unwrap();
        r.test_press(&page, id, &mut os);
        assert_eq!(os.sent.len(), 1, "{:?}", os.sent);
        assert_eq!(r.nav.current(), start);
        r.test_press("nowhere", id, &mut os);
        assert_eq!(os.sent.len(), 1);
    }

    #[test]
    fn reload_shows_new_profile() {
        let (mut r, mock, opens) = setup();
        run(&mut r, &mock, &opens, false, 1);
        mock.borrow_mut().input.push_back(key("0_0")); // into Apps
        run(&mut r, &mock, &opens, false, 1);
        run(&mut r, &mock, &opens, true, 1); // Ulanzi editor takes the deck
        let mut edited = crate::profile::ulanzi::load_active(std::path::Path::new("tests/fixtures/ulanzi")).unwrap();
        let start = edited.start_page.clone();
        edited.pages.get_mut(&start).unwrap().keys.get_mut(&KeyId::parse("0_0").unwrap()).unwrap().title = "Apps NEU".into();
        r.reload(edited);
        run(&mut r, &mock, &opens, false, 1); // editor closed: deckd takes over
        assert_ne!(r.nav.current(), start, "stays on the page it was on");
        r.nav.back();
        run(&mut r, &mock, &opens, false, 1);
        assert!(r.profile.pages[&start].keys.values().any(|d| d.title == "Apps NEU"));
    }

    #[test]
    fn moved_cards_alone_redraw_nothing() {
        let (mut r, mock, opens) = setup();
        run(&mut r, &mock, &opens, false, 1);
        let mut moved = r.profile.clone();
        moved.pages.values_mut().for_each(|p| p.at = Some([10, 20]));
        r.reload(moved);
        assert!(!r.redraw);
        assert!(r.profile.pages.values().all(|p| p.at == Some([10, 20])));
    }

    #[test]
    fn disconnect_resets_states() {
        let (mut r, mock, mut os) = on_stream_page();
        let live = r.profile.pages[r.nav.current()].keys[&LIVE].clone();
        feed(&mut r, &mock, &mut os, vec![crate::obs::ObsEvent::Stream(true)]);
        feed(&mut r, &mock, &mut os, vec![crate::obs::ObsEvent::Disconnected]);
        assert!(mock.borrow().updated.last().unwrap().contains(&(LIVE, key_view(&live, 0))));
    }

    #[test]
    fn events_for_other_page_do_not_update() {
        let (mut r, mock, _) = setup();
        let mut os = ObsOs::default();
        feed(&mut r, &mock, &mut os, vec![]); // connect on main page
        feed(&mut r, &mock, &mut os, vec![crate::obs::ObsEvent::Stream(true)]);
        assert!(mock.borrow().updated.is_empty());
        mock.borrow_mut().input.push_back(key("1_0")); // later on the Stream page the state is there
        feed(&mut r, &mock, &mut os, vec![]);
        let live = r.profile.pages[r.nav.current()].keys[&LIVE].clone();
        assert!(mock.borrow().shown.last().unwrap().contains(&(LIVE, crate::live::timer_view(true, &live.title, "0:00", &live.font))));
    }
    const TON: KeyId = KeyId { col: 4, row: 1 };

    #[test]
    fn mute_key_shows_state_on_page_load() {
        let (mut r, mock, _) = setup();
        run_os(&mut r, &mock, &mut MuteOs::default(), 1);
        let shown = &mock.borrow().shown[0];
        assert_eq!(shown.iter().find(|(id, _)| *id == TON).unwrap().1.text, "ON");
    }

    #[test]
    fn press_mute_updates_key() {
        let (mut r, mock, _) = setup();
        let mut os = MuteOs::default();
        run_os(&mut r, &mock, &mut os, 1);
        mock.borrow_mut().input.push_back(Incoming::Key(DeckEvent::KeyDown(TON)));
        run_os(&mut r, &mock, &mut os, 1);
        let m = mock.borrow();
        assert!(os.muted.get());
        assert_eq!(m.updated.last().unwrap()[0].1.text, "MUTED");
    }

    #[test]
    fn external_mute_change_updates_key() {
        let (mut r, mock, _) = setup();
        let mut os = MuteOs::default();
        run_os(&mut r, &mock, &mut os, 1);
        os.muted.set(true); // muted with the keyboard
        std::thread::sleep(MUTE_POLL + Duration::from_millis(50));
        run_os(&mut r, &mock, &mut os, 1);
        assert_eq!(mock.borrow().updated.last().unwrap()[0].1.text, "MUTED");
    }

    #[test]
    fn no_polling_without_mute_key() {
        let (mut r, mock, _) = setup();
        let mut os = MuteOs::default();
        run_os(&mut r, &mock, &mut os, 1);
        mock.borrow_mut().input.push_back(key("0_0")); // Apps page: no Ton key
        run_os(&mut r, &mock, &mut os, 1);
        let before = os.polls.get();
        std::thread::sleep(MUTE_POLL + Duration::from_millis(50));
        run_os(&mut r, &mock, &mut os, 2);
        assert_eq!(os.polls.get(), before);
    }

    #[test]
    fn display_follows_the_clock_settings_at_once() {
        let (mut r, mock, _) = setup();
        let mut os = DashOs::default();
        step_dash(&mut r, &mock, &mut os, None);
        assert!(mock.borrow().display.is_empty());
        let mut p = crate::profile::ulanzi::load_active(std::path::Path::new("tests/fixtures/ulanzi")).unwrap();
        p.clock.view = crate::profile::ClockView::Stats;
        r.reload(p);
        step_dash(&mut r, &mock, &mut os, None);
        assert_eq!(mock.borrow().display, ["0|10|0|12:00:00|0|24H|"], "sampled and sent without waiting");
    }

    #[test]
    fn standby_and_background_reach_the_deck_and_the_picture_only_once() {
        let dir = crate::profile::testutil::temp("run-standby");
        std::fs::write(dir.join("s.jpg"), b"jpg").unwrap();
        std::fs::write(dir.join("b.png"), b"png").unwrap();
        let profile = || {
            let mut p = crate::profile::ulanzi::load_active(std::path::Path::new("tests/fixtures/ulanzi")).unwrap();
            p.screen = crate::profile::Screen { standby_minutes: 5, standby_picture: dir.join("s.jpg"), background: dir.join("b.png"), clock_folder: String::new(), widgets: vec![], page_press: false };
            p
        };
        let mut seen = Vec::new();
        for _ in 0..2 {
            // Twice: a restarted service does not write the same picture again.
            let (_, mock, opens) = setup();
            let mut r = Runner::new(profile(), Default::default());
            r.standby_marker = Some(dir.join("sent"));
            run(&mut r, &mock, &opens, false, 1);
            r.reload(profile());
            run(&mut r, &mock, &opens, false, 1);
            let m = mock.borrow();
            assert_eq!(m.standby, Some(5));
            assert_eq!(m.screen.background, Some(("png".to_string(), b"png".to_vec())));
            seen.push(m.pictures.clone());
        }
        assert_eq!(seen, [vec![b"jpg".to_vec()], vec![]]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn date_line_looks_like_ulanzis() {
        assert_eq!(date_line(2026, 12, 3, 4), "03.12.2026 Thu");
    }

    #[derive(Default)]
    struct LockOs { locked: bool, opened: usize }
    impl Os for LockOs {
        fn shell_open(&mut self, _: &str) -> anyhow::Result<()> { self.opened += 1; Ok(()) }
        fn send_combo(&mut self, _: &[u16]) -> anyhow::Result<()> { self.opened += 1; Ok(()) }
        fn locked(&mut self) -> bool { self.locked }
    }

    #[derive(Default)]
    struct OpenOs { opened: Vec<String>, locked: bool, front: Option<String>, slow: bool }
    impl Os for OpenOs {
        fn shell_open(&mut self, what: &str) -> anyhow::Result<()> {
            if self.slow { wait(600) }
            self.opened.push(what.into());
            Ok(())
        }
        fn send_combo(&mut self, _: &[u16]) -> anyhow::Result<()> { Ok(()) }
        fn locked(&mut self) -> bool { self.locked }
        fn foreground(&mut self) -> Option<String> { self.front.clone() }
    }

    const FIRST: KeyId = KeyId { col: 0, row: 0 };
    const NEXT: KeyId = KeyId { col: 1, row: 0 };

    fn opener(path: &str) -> crate::profile::KeyDef {
        crate::profile::KeyDef { action: "com.ulanzi.ulanzideck.system.open".into(), param: json!({"Path": path}), title: String::new(), font: json!({}), icons: vec![], double: None, long: None }
    }

    /// The start page with `first` on key 0_0 and a plain key opening "b" next to it, deck connected.
    fn gesture_setup(first: crate::profile::KeyDef) -> (Runner, Rc<RefCell<MockDeck>>, OpenOs) {
        let (mut r, mock, _) = setup();
        let page = r.nav.current().to_string();
        let keys = &mut r.profile.pages.get_mut(&page).unwrap().keys;
        keys.insert(FIRST, first);
        keys.insert(NEXT, opener("b"));
        let mut os = OpenOs::default();
        drive(&mut r, &mock, &mut os, None);
        (r, mock, os)
    }

    fn drive(r: &mut Runner, mock: &Rc<RefCell<MockDeck>>, os: &mut OpenOs, input: Option<DeckEvent>) {
        mock.borrow_mut().input.extend(input.map(Incoming::Key));
        let m = mock.clone();
        let mut open = move || -> anyhow::Result<Box<dyn Deck>> { Ok(Box::new(Shared(m.clone()))) };
        r.step(&mut open, false, os, &|| "12:00:00".into());
    }

    fn tap(r: &mut Runner, mock: &Rc<RefCell<MockDeck>>, os: &mut OpenOs, id: KeyId) {
        drive(r, mock, os, Some(DeckEvent::KeyDown(id)));
        drive(r, mock, os, Some(DeckEvent::KeyUp(id)));
    }

    fn twice() -> crate::profile::KeyDef {
        let double = crate::profile::Extra { action: "com.ulanzi.ulanzideck.system.open".into(), param: json!({"Path": "a2"}) };
        crate::profile::KeyDef { double: Some(double), ..opener("a") }
    }

    fn wait(ms: u64) { std::thread::sleep(Duration::from_millis(ms)); }

    #[test]
    fn long_press_into_a_folder() {
        let (r0, _, _) = setup();
        let other = r0.profile.pages.keys().find(|p| **p != r0.nav.current()).unwrap().clone();
        let long = crate::profile::Extra { action: "com.ulanzi.ulanzideck.page.folder".into(), param: json!({"ProfileUUID": other}) };
        let (mut r, mock, mut os) = gesture_setup(crate::profile::KeyDef { long: Some(long), ..opener("a") });
        drive(&mut r, &mock, &mut os, Some(DeckEvent::KeyDown(FIRST)));
        assert!(r.nav.current() != other && os.opened.is_empty());
        wait(520);
        drive(&mut r, &mock, &mut os, None);
        assert_eq!(r.nav.current(), other);
        let shown = mock.borrow().shown.len();
        drive(&mut r, &mock, &mut os, Some(DeckEvent::KeyUp(FIRST)));
        assert_eq!((os.opened.len(), mock.borrow().shown.len(), r.nav.current()), (0, shown, other.as_str()));
    }

    #[test]
    fn sequence_runs_now_what_has_no_pause_and_later_the_rest() {
        let steps = json!([{"action": "com.ulanzi.ulanzideck.system.open", "param": {"Path": "x"}}, {"action": "com.ulanzi.ulanzideck.system.open", "param": {"Path": "y"}, "wait": 60000}]);
        let seq = crate::profile::KeyDef { action: crate::sequence::ACTION.into(), param: json!({"Mode": "all", "Steps": steps}), ..opener("s") };
        let (mut r, _mock, mut os) = gesture_setup(seq.clone());
        r.fire(seq, &mut os).unwrap();
        assert_eq!(os.opened, ["x"]);
        assert_eq!(r.seq_due.len(), 1);
        r.tick_sequences(&mut os).unwrap();
        assert_eq!(os.opened, ["x"], "not yet");
        r.seq_due[0].0 = Instant::now() - Duration::from_secs(1);
        r.tick_sequences(&mut os).unwrap();
        assert_eq!((os.opened.clone(), r.seq_due.len()), (vec!["x".to_string(), "y".to_string()], 0));
    }

    #[test]
    fn second_key_during_double_wait() {
        let (mut r, mock, mut os) = gesture_setup(twice());
        tap(&mut r, &mock, &mut os, FIRST);
        assert!(os.opened.is_empty());
        tap(&mut r, &mock, &mut os, NEXT);
        assert_eq!(os.opened, ["a", "b"]);
    }

    #[test]
    fn second_tap_runs_the_double_press() {
        let (mut r, mock, mut os) = gesture_setup(twice());
        tap(&mut r, &mock, &mut os, FIRST);
        tap(&mut r, &mock, &mut os, FIRST);
        wait(300);
        drive(&mut r, &mock, &mut os, None);
        assert_eq!(os.opened, ["a2"]);
    }

    #[test]
    fn a_slow_waiting_press_does_not_make_the_next_tap_long() {
        let (mut r, mock, mut os) = gesture_setup(twice());
        let page = r.nav.current().to_string();
        let long = crate::profile::Extra { action: "com.ulanzi.ulanzideck.system.open".into(), param: json!({"Path": "b-long"}) };
        r.profile.pages.get_mut(&page).unwrap().keys.insert(NEXT, crate::profile::KeyDef { long: Some(long), ..opener("b") });
        tap(&mut r, &mock, &mut os, FIRST);
        os.slow = true;
        drive(&mut r, &mock, &mut os, Some(DeckEvent::KeyDown(NEXT)));
        os.slow = false;
        drive(&mut r, &mock, &mut os, Some(DeckEvent::KeyUp(NEXT)));
        assert_eq!(os.opened, ["a", "b"]);
    }

    #[test]
    fn lock_drops_a_waiting_press() {
        let (mut r, mock, mut os) = gesture_setup(twice());
        tap(&mut r, &mock, &mut os, FIRST);
        os.locked = true;
        drive(&mut r, &mock, &mut os, None);
        os.locked = false;
        wait(300);
        drive(&mut r, &mock, &mut os, None);
        assert!(os.opened.is_empty());
    }

    #[test]
    fn app_page_switch_drops_a_waiting_press() {
        let (mut r, mock, mut os) = gesture_setup(twice());
        let other = r.profile.pages.keys().find(|p| **p != r.nav.current()).unwrap().clone();
        r.profile.pages.get_mut(&other).unwrap().apps = vec!["game.exe".into()];
        tap(&mut r, &mock, &mut os, FIRST);
        os.front = Some("game.exe".into());
        wait(300);
        drive(&mut r, &mock, &mut os, None);
        assert_eq!(r.nav.current(), other);
        assert!(os.opened.is_empty());
    }

    #[test]
    fn read_waits_no_longer_than_the_gesture() {
        let (mut r, mock, mut os) = gesture_setup(twice());
        tap(&mut r, &mock, &mut os, FIRST);
        drive(&mut r, &mock, &mut os, None);
        assert!(*mock.borrow().waits.last().unwrap() <= crate::gesture::DOUBLE);
    }

    #[test]
    fn locked_pc_puts_the_deck_to_sleep_until_unlocked() {
        let (mut r, mock, _) = setup();
        let mut os = LockOs::default();
        let m = mock.clone();
        let mut open = move || -> anyhow::Result<Box<dyn Deck>> { Ok(Box::new(Shared(m.clone()))) };
        let time = || "12:00:00".to_string();
        r.step(&mut open, false, &mut os, &time);
        os.locked = true;
        mock.borrow_mut().input.push_back(key("0_0"));
        r.last_alive = Instant::now() - KEEP_ALIVE;
        r.step(&mut open, false, &mut os, &time);
        r.step(&mut open, false, &mut os, &time);
        {
            let m = mock.borrow();
            assert_eq!((m.slept, m.shown.len(), m.display.len(), os.opened), (1, 1, 0, 0), "told once, then silent; keys do nothing");
        }
        os.locked = false;
        r.step(&mut open, false, &mut os, &time);
        let m = mock.borrow();
        assert_eq!((m.slept, m.shown.len(), m.display.len()), (1, 2, 1), "the page and the clock come back at once");
    }

    #[derive(Default)]
    struct FrontOs { front: Option<String> }
    impl Os for FrontOs {
        fn shell_open(&mut self, _: &str) -> anyhow::Result<()> { Ok(()) }
        fn send_combo(&mut self, _: &[u16]) -> anyhow::Result<()> { Ok(()) }
        fn foreground(&mut self) -> Option<String> { self.front.clone() }
    }

    #[test]
    fn program_in_front_shows_its_page() {
        let (mut r, mock, _) = setup();
        let mut os = FrontOs::default();
        let m = mock.clone();
        let mut open = move || -> anyhow::Result<Box<dyn Deck>> { Ok(Box::new(Shared(m.clone()))) };
        let time = || "12:00:00".to_string();
        let start = r.nav.current().to_string();
        let mut others: Vec<String> = r.profile.pages.keys().filter(|p| **p != start).cloned().collect();
        others.sort();
        for id in [&start, &others[0], &others[1]] {
            r.profile.pages.get_mut(id).unwrap().apps = vec!["photoshop.exe".into()];
        }
        r.step(&mut open, false, &mut os, &time);
        let shown = mock.borrow().shown.len();
        os.front = Some("Photoshop.exe".into());
        r.step(&mut open, false, &mut os, &time);
        assert_eq!(r.nav.current(), others[0], "any case; not the start page; lowest ID");
        assert_eq!(mock.borrow().shown.len(), shown + 1);
        r.step(&mut open, false, &mut os, &time);
        assert_eq!(mock.borrow().shown.len(), shown + 1, "same program: nothing");
        os.front = None;
        r.step(&mut open, false, &mut os, &time);
        assert_eq!(r.nav.current(), others[0], "unknown: no change");
        os.front = Some("explorer.exe".into());
        r.step(&mut open, false, &mut os, &time);
        assert_eq!(r.nav.current(), start);
        r.profile.pages.get_mut(&others[1]).unwrap().apps = vec!["büro.exe".into()];
        os.front = Some("BÜRO.exe".into());
        r.step(&mut open, false, &mut os, &time);
        assert_eq!(r.nav.current(), others[1], "umlauts too, as in the editor");
    }

    #[test]
    fn clock_display_finds_the_page_without_a_key_for_it() {
        let (mut r, mock, opens) = setup();
        let folder = r.profile.pages.values().flat_map(|p| p.keys.values())
            .find(|k| k.action == "com.ulanzi.ulanzideck.page.folder" && k.title == "Apps").unwrap().param["ProfileUUID"].as_str().unwrap().to_string();
        for page in r.profile.pages.values_mut() {
            page.keys.retain(|_, k| k.title != "Apps");
        }
        r.profile.pages.get_mut(&folder).unwrap().name = "Apps".into();
        r.profile.screen.clock_folder = "Apps".into();
        let start = r.nav.current().to_string();
        mock.borrow_mut().input.push_back(Incoming::Screen);
        run(&mut r, &mock, &opens, false, 1);
        assert_eq!(r.nav.current(), folder);
        mock.borrow_mut().input.push_back(Incoming::Screen);
        run(&mut r, &mock, &opens, false, 1);
        assert_eq!(r.nav.current(), start);
    }

    #[test]
    fn clock_display_opens_the_folder_the_profile_names() {
        let (mut r, mock, opens) = setup();
        let folder = r.profile.pages.values().flat_map(|p| p.keys.values())
            .find(|k| k.action == "com.ulanzi.ulanzideck.page.folder" && k.title == "Apps").unwrap().param["ProfileUUID"].as_str().unwrap().to_string();
        r.profile.screen.clock_folder = "Apps".into();
        mock.borrow_mut().input.push_back(Incoming::Screen);
        run(&mut r, &mock, &opens, false, 1);
        assert_eq!(r.nav.current(), folder);
    }

    const PLUGIN: &str = "dev.deckd.test.demo.one";
    const PK: KeyId = KeyId { col: 4, row: 2 };

    type Shown = (Vec<String>, Vec<(KeyId, String)>);

    /// Stands in for the plugin host: one plugin key at `PK`.
    #[derive(Default)]
    struct PluginOs {
        locked: bool,
        shows: Vec<Shown>,
        presses: Vec<(KeyId, bool)>,
        pending: Vec<(KeyId, String, KeyView)>,
        opened: usize,
        released: usize,
        active: bool,
        polls: usize,
        saves: Vec<crate::plugins::host::Save>,
        pages: Vec<String>,
    }
    impl Os for PluginOs {
        fn plugins_open_page(&mut self, page: &str, key: KeyId, def: &crate::profile::KeyDef, origin: &str) -> anyhow::Result<Vec<u16>> {
            self.pages.push(format!("{page} {key} {} {origin}", def.action));
            Ok(vec![4711])
        }
        fn plugins_close_page(&mut self) { self.pages.push("close".into()) }
        fn plugins_saves(&mut self) -> Vec<crate::plugins::host::Save> { std::mem::take(&mut self.saves) }
        fn plugins_active(&self) -> bool { self.active }
        fn plugins_release(&mut self) { self.released += 1; }
        fn shell_open(&mut self, _: &str) -> anyhow::Result<()> { self.opened += 1; Ok(()) }
        fn send_combo(&mut self, _: &[u16]) -> anyhow::Result<()> { self.opened += 1; Ok(()) }
        fn locked(&mut self) -> bool { self.locked }
        fn plugins_show(&mut self, actions: &[String], visible: &[(KeyId, String, crate::profile::KeyDef)]) {
            self.shows.push((actions.to_vec(), visible.iter().map(|(k, p, _)| (*k, p.clone())).collect()));
        }
        fn plugins_press(&mut self, key: KeyId, down: bool) -> bool {
            self.presses.push((key, down));
            key == PK
        }
        fn plugins_poll(&mut self) -> Vec<(KeyId, String, KeyView)> { self.polls += 1; std::mem::take(&mut self.pending) }
    }

    fn with_plugin_key() -> (Runner, Rc<RefCell<MockDeck>>, PluginOs) {
        let (mut r, mock, _) = setup();
        let page = r.nav.current().to_string();
        let def = crate::profile::KeyDef { action: PLUGIN.into(), param: serde_json::Value::Null, title: "P".into(), font: serde_json::Value::Null, icons: vec![], double: None, long: None };
        r.profile.pages.get_mut(&page).unwrap().keys.insert(PK, def);
        (r, mock, PluginOs::default())
    }
    fn turn(r: &mut Runner, mock: &Rc<RefCell<MockDeck>>, os: &mut PluginOs, input: Option<Incoming>) {
        if let Some(i) = input { mock.borrow_mut().input.push_back(i); }
        let m = mock.clone();
        let mut open = move || -> anyhow::Result<Box<dyn Deck>> { Ok(Box::new(Shared(m.clone()))) };
        r.step(&mut open, false, os, &|| "12:00:00".into());
    }
    fn picture() -> KeyView {
        KeyView { text: "42".into(), font: serde_json::Value::Null, icon: Some(("png".into(), vec![1])) }
    }
    fn on_deck(mock: &Rc<RefCell<MockDeck>>) -> Option<KeyView> {
        mock.borrow().shown.last().unwrap().iter().find(|(k, _)| *k == PK).map(|(_, v)| v.clone())
    }

    #[test]
    fn plugin_key_shows_plugin_picture() {
        let (mut r, mock, mut os) = with_plugin_key();
        turn(&mut r, &mock, &mut os, None);
        assert!(os.shows.last().unwrap().0.contains(&PLUGIN.to_string()));
        assert!(os.shows.last().unwrap().1.contains(&(PK, r.nav.current().to_string())));
        os.pending = vec![(PK, PLUGIN.into(), picture())];
        turn(&mut r, &mock, &mut os, None);
        assert_eq!(mock.borrow().updated.last().unwrap(), &vec![(PK, picture())]);
        assert!(r.page_views().contains(&(PK, picture())), "a redraw keeps it");
    }

    #[test]
    fn key_down_and_up_reach_the_plugin() {
        let (mut r, mock, mut os) = with_plugin_key();
        turn(&mut r, &mock, &mut os, Some(key("4_2")));
        turn(&mut r, &mock, &mut os, Some(up("4_2")));
        assert_eq!(os.presses, [(PK, true), (PK, false)]);
    }

    #[test]
    fn native_key_still_does_its_action() {
        let (mut r, mock, mut os) = with_plugin_key();
        let start = r.nav.current().to_string();
        turn(&mut r, &mock, &mut os, None);
        turn(&mut r, &mock, &mut os, Some(Incoming::Screen));
        assert_ne!(r.nav.current(), start);
        let shown = os.shows.last().unwrap().1.clone();
        assert!(shown.iter().all(|(_, p)| p == r.nav.current()), "the new page's keys");
    }

    #[test]
    fn locked_pc_sends_no_presses_and_no_pictures() {
        let (mut r, mock, mut os) = with_plugin_key();
        turn(&mut r, &mock, &mut os, None);
        os.locked = true;
        os.pending = vec![(PK, PLUGIN.into(), picture())];
        turn(&mut r, &mock, &mut os, Some(key("4_2")));
        turn(&mut r, &mock, &mut os, Some(up("4_2")));
        assert_eq!(os.presses, [(PK, false)], "a held key is still released");
        assert!(mock.borrow().updated.is_empty());
        os.locked = false;
        turn(&mut r, &mock, &mut os, None);
        assert_eq!(on_deck(&mock), Some(picture()), "kept for the unlock");
    }

    #[test]
    fn a_picture_drawn_for_another_action_is_dropped() {
        let (mut r, mock, mut os) = with_plugin_key();
        turn(&mut r, &mock, &mut os, None);
        os.pending = vec![(PK, "dev.deckd.test.demo.old".into(), picture())];
        turn(&mut r, &mock, &mut os, None);
        assert!(mock.borrow().updated.is_empty());
        assert!(!r.page_views().contains(&(PK, picture())));
    }

    #[test]
    fn unplugging_releases_plugin_keys() {
        let (mut r, mock, mut os) = with_plugin_key();
        turn(&mut r, &mock, &mut os, Some(key("4_2")));
        assert_eq!(os.released, 0);
        mock.borrow_mut().fail_next = true;
        turn(&mut r, &mock, &mut os, None);
        assert_eq!(os.released, 1);
    }

    #[test]
    fn test_press_reaches_a_plugin_key_on_the_shown_page() {
        let (mut r, mock, mut os) = with_plugin_key();
        turn(&mut r, &mock, &mut os, None);
        let page = r.nav.current().to_string();
        r.test_press("another page", PK, &mut os);
        assert!(os.presses.is_empty());
        r.test_press(&page, PK, &mut os);
        assert_eq!(os.presses, [(PK, true), (PK, false)]);
        assert_eq!(os.opened, 0);
    }

    #[test]
    fn ulanzi_studio_ends_plugins_without_a_deck_too() {
        let (mut r, mock, mut os) = with_plugin_key();
        let m = mock.clone();
        let mut open = move || -> anyhow::Result<Box<dyn Deck>> { Ok(Box::new(Shared(m.clone()))) };
        r.step(&mut open, true, &mut os, &|| "12:00:00".into());
        assert_eq!(os.shows.last(), Some(&(vec![], vec![])));
    }

    #[test]
    fn plugin_pictures_do_not_wait_for_a_key() {
        let (mut r, mock, mut os) = with_plugin_key();
        turn(&mut r, &mock, &mut os, None);
        assert_eq!(mock.borrow().waits, [READ_TIMEOUT], "without plugins: one long wait, as before");
        os.active = true;
        os.polls = 0;
        mock.borrow_mut().waits.clear();
        let since = std::time::Instant::now();
        turn(&mut r, &mock, &mut os, None);
        assert!(since.elapsed() >= READ_TIMEOUT, "a turn is no shorter than before");
        assert!(mock.borrow().waits.iter().all(|w| *w <= Duration::from_millis(30)));
        assert!(os.polls > 5);
        turn(&mut r, &mock, &mut os, Some(key("4_2")));
        assert_eq!(os.presses, [(PK, true)], "a key ends the wait and arrives");
    }

    #[test]
    fn plugin_save_changes_the_key_without_redrawing() {
        let (mut r, mock, mut os) = with_plugin_key();
        turn(&mut r, &mock, &mut os, None);
        let page = r.nav.current().to_string();
        let save = |action: &str| crate::plugins::host::Save { page: page.clone(), key: PK, action: action.into(), param: serde_json::json!({"n": 2}) };
        os.saves = vec![save("dev.deckd.test.demo.old")];
        turn(&mut r, &mock, &mut os, None);
        assert!(r.take_saves().is_empty(), "the key has another action by now");
        os.saves = vec![save(PLUGIN)];
        turn(&mut r, &mock, &mut os, None);
        assert_eq!(r.take_saves(), [save(PLUGIN)]);
        assert_eq!(r.profile.pages[&page].keys[&PK].param, serde_json::json!({"n": 2}));
        // The file watcher reads back what was just written: nothing to redraw.
        let shown = mock.borrow().shown.len();
        let mut same = crate::profile::ulanzi::load_active(std::path::Path::new("tests/fixtures/ulanzi")).unwrap();
        let def = r.profile.pages[&page].keys[&PK].clone();
        same.pages.get_mut(&page).unwrap().keys.insert(PK, def);
        r.reload(same);
        turn(&mut r, &mock, &mut os, None);
        assert_eq!(mock.borrow().shown.len(), shown);
    }

    #[test]
    fn settings_page_needs_the_deck_and_the_right_action() {
        use crate::setup::plugin_page::Ask;
        let (mut r, mock, mut os) = with_plugin_key();
        let page = r.nav.current().to_string();
        let ask = |action: &str| Ask::Open { page: page.clone(), key: PK, action: action.into(), origin: "o".into() };
        assert_eq!(r.plugin_page(&mut os, ask(PLUGIN)), Err("nodeck"));
        assert_eq!(os.pages, ["close"], "no deck, no page");
        os.pages.clear();
        turn(&mut r, &mock, &mut os, None);
        assert_eq!(r.plugin_page(&mut os, ask("dev.deckd.test.demo.old")), Err("notrunning"), "the key has another action");
        assert_eq!(r.plugin_page(&mut os, ask(PLUGIN)).map(|a| a.0), Ok(vec![4711]));
        assert_eq!(r.plugin_page(&mut os, Ask::Close).map(|a| a.0), Ok(vec![]));
        os.pages.remove(0);
        assert_eq!(os.pages, [format!("{page} {PK} {PLUGIN} o"), "close".to_string()]);
        // A key that went or changed takes its open page along.
        assert_eq!(r.plugin_page(&mut os, ask("dev.deckd.test.demo.old")), Err("notrunning"));
        assert_eq!(os.pages.last().unwrap(), "close");
    }

    #[test]
    fn plugin_settings_outlast_a_reload_of_the_unchanged_file() {
        let (mut r, mock, mut os) = with_plugin_key();
        turn(&mut r, &mock, &mut os, None);
        let page = r.nav.current().to_string();
        let file = r.profile.clone();
        let action = file.pages[&page].keys[&PK].action.clone();
        os.saves.push(crate::plugins::host::Save { page: page.clone(), key: PK, action, param: serde_json::json!({"kept": 1}) });
        turn(&mut r, &mock, &mut os, None);
        let mut other = file.clone();
        other.name = "renamed".into();
        r.reload(other);
        assert_eq!(r.profile.pages[&page].keys[&PK].param, serde_json::json!({"kept": 1}));
        let mut edited = file.clone();
        edited.pages.get_mut(&page).unwrap().keys.get_mut(&PK).unwrap().param = serde_json::json!({"by": "user"});
        r.reload(edited);
        assert_eq!(r.profile.pages[&page].keys[&PK].param, serde_json::json!({"by": "user"}));
        r.reload(file.clone());
        assert_eq!(r.profile.pages[&page].keys[&PK].param, file.pages[&page].keys[&PK].param, "forgotten once the file changed it");
    }

    #[test]
    fn reload_reports_again() {
        let (mut r, mock, mut os) = with_plugin_key();
        turn(&mut r, &mock, &mut os, None);
        let n = os.shows.len();
        turn(&mut r, &mock, &mut os, None);
        assert_eq!(os.shows.len(), n, "nothing changed");
        r.reload(crate::profile::ulanzi::load_active(std::path::Path::new("tests/fixtures/ulanzi")).unwrap());
        turn(&mut r, &mock, &mut os, None);
        assert_eq!(os.shows.len(), n + 1);
        assert!(!os.shows.last().unwrap().0.contains(&PLUGIN.to_string()));
    }

    #[test]
    fn ulanzi_studio_ends_the_plugins() {
        let (mut r, mock, mut os) = with_plugin_key();
        turn(&mut r, &mock, &mut os, None);
        let m = mock.clone();
        let mut open = move || -> anyhow::Result<Box<dyn Deck>> { Ok(Box::new(Shared(m.clone()))) };
        r.step(&mut open, true, &mut os, &|| "12:00:00".into());
        assert_eq!(os.shows.last().unwrap(), &(vec![], vec![]));
    }

    #[test]
    fn shows_start_page_with_brightness() {
        let (mut r, mock, opens) = setup();
        run(&mut r, &mock, &opens, false, 1);
        let m = mock.borrow();
        assert_eq!(m.shown.len(), 1);
        assert_eq!(m.shown[0].len(), 13);
        assert_eq!(m.brightness, Some(86));
        assert!(m.shown[0].iter().any(|(_, v)| v.text == "Apps"));
    }

    #[test]
    fn folder_press_shows_subpage() {
        let (mut r, mock, opens) = setup();
        run(&mut r, &mock, &opens, false, 1);
        mock.borrow_mut().input.push_back(key("0_0")); // Apps folder
        run(&mut r, &mock, &opens, false, 2);
        let m = mock.borrow();
        assert_eq!(m.shown.len(), 2);
        assert!(m.shown[1].iter().any(|(_, v)| v.text == "Antigravity"));
    }

    #[test]
    fn http_key_shows_tick_then_its_own_picture() {
        let (mut r, _mock, _opens) = setup();
        let def = crate::profile::KeyDef { action: crate::http_key::ACTION.into(), param: serde_json::json!({"Url": "http://x/", "Secret": ""}),
            title: "Hook".into(), font: serde_json::json!({}), icons: vec![], double: None, long: None };
        assert_eq!(r.view(&def).text, "Hook");
        let t = Instant::now();
        r.http_done.insert("http://x/".into(), (true, t));
        r.http_now = t;
        assert_eq!(r.view(&def).text, "✓");
        r.http_done.insert("http://x/".into(), (false, t));
        assert_eq!(r.view(&def).text, "✗");
        r.http_now = t + HTTP_SHOWN;
        assert_eq!(r.view(&def).text, "Hook");
    }

    #[test]
    fn widget_key_counts_on_a_press_and_shows_the_next_widget_on_a_hold() {
        let (mut r, mock, opens) = setup();
        run(&mut r, &mock, &opens, false, 1);
        let id = KeyId::parse("4_2").unwrap();
        let def = crate::profile::KeyDef { action: crate::widgets::ACTION.into(), param: serde_json::json!({"widgets": ["counter", "calendar", "nonsense"]}),
            title: String::new(), font: serde_json::json!({}), icons: vec![], double: None, long: None };
        let page = r.nav.current().to_string();
        r.profile.pages.get_mut(&page).unwrap().keys.insert(id, def.clone());
        let before = r.view_at(id, &def);
        assert!(before.icon.is_some());
        r.widget_key_up(id, Duration::from_millis(50)).unwrap();
        assert_eq!(r.key_widgets[&(page.clone(), id)].1[&0].live(Instant::now()).count, 1);
        assert_ne!(r.view_at(id, &def), before, "the count shows");
        r.widget_key_up(id, crate::gesture::LONG).unwrap();
        assert_eq!(r.key_widgets[&(page.clone(), id)].0, 1);
        // The calendar takes no press: a short press changes nothing.
        let calendar = r.view_at(id, &def);
        r.widget_key_up(id, Duration::from_millis(50)).unwrap();
        assert_eq!(r.view_at(id, &def), calendar);
        // Unknown kinds are skipped: two widgets, so the next hold goes back to the counter.
        r.widget_key_up(id, crate::gesture::LONG).unwrap();
        assert_eq!(r.key_widgets[&(page, id)].0, 0);
    }

    #[test]
    fn a_key_can_show_a_widget_and_still_run_its_action() {
        let (r, _mock, _opens) = setup();
        let id = KeyId::parse("4_2").unwrap();
        let key = |action: &str, param: serde_json::Value| crate::profile::KeyDef { action: action.into(), param, title: String::new(), font: serde_json::json!({}), icons: vec![], double: None, long: None };
        let shown = key("com.ulanzi.ulanzideck.system.multimedia", serde_json::json!({"Hotkey": "Play_Pause", "shown": "calendar"}));
        assert!(r.view_at(id, &shown).icon.is_some(), "the widget is the picture");
        // Its press stays an ordinary press: only widget actions take the widget path in the runner.
        assert!(!crate::widgets::is_key(&shown.action) && crate::widgets::draws(&shown));
        assert!(r.view_at(id, &key("com.ulanzi.ulanzideck.system.multimedia", serde_json::json!({"Hotkey": "Play_Pause"}))).icon.is_none());
    }

    #[test]
    fn unknown_keys_do_nothing() {
        let (mut r, mock, opens) = setup();
        run(&mut r, &mock, &opens, false, 1);
        mock.borrow_mut().input.extend([key("3_1")]); // Discord mute: no handler yet
        run(&mut r, &mock, &opens, false, 3);
        assert_eq!(mock.borrow().shown.len(), 1);
    }

    #[test]
    fn reconnect_keeps_page() {
        let (mut r, mock, opens) = setup();
        run(&mut r, &mock, &opens, false, 1);
        mock.borrow_mut().input.push_back(key("0_0"));
        run(&mut r, &mock, &opens, false, 1);
        mock.borrow_mut().fail_next = true;
        let steps = run(&mut r, &mock, &opens, false, 2);
        assert_eq!(steps[0], Step::Wait);
        assert_eq!(*opens.borrow(), 2);
        let m = mock.borrow();
        assert!(m.shown.last().unwrap().iter().any(|(_, v)| v.text == "Antigravity"));
    }

    #[test]
    fn ulanzi_running_releases_deck() {
        let (mut r, mock, opens) = setup();
        assert_eq!(run(&mut r, &mock, &opens, true, 2), [Step::Wait, Step::Wait]);
        assert_eq!(*opens.borrow(), 0);
        run(&mut r, &mock, &opens, false, 1);
        assert_eq!(*opens.borrow(), 1);
        assert_eq!(run(&mut r, &mock, &opens, true, 1), [Step::Wait]);
        run(&mut r, &mock, &opens, false, 1);
        assert_eq!(*opens.borrow(), 2, "must reopen after Ulanzi closed");
    }

    use crate::discord::client::{Cmd, DiscordEvent, Voice};

    #[derive(Default)]
    struct DiscordOs { sent: Vec<Cmd>, pending: Vec<DiscordEvent> }
    impl Os for DiscordOs {
        fn shell_open(&mut self, _: &str) -> anyhow::Result<()> { Ok(()) }
        fn send_combo(&mut self, _: &[u16]) -> anyhow::Result<()> { Ok(()) }
        fn discord(&mut self, c: Cmd) { self.sent.push(c) }
        fn discord_events(&mut self) -> Vec<DiscordEvent> { std::mem::take(&mut self.pending) }
    }

    fn step_d(r: &mut Runner, mock: &Rc<RefCell<MockDeck>>, os: &mut DiscordOs, input: Option<Incoming>) {
        if let Some(i) = input { mock.borrow_mut().input.push_back(i); }
        let m = mock.clone();
        let mut open = move || -> anyhow::Result<Box<dyn Deck>> { Ok(Box::new(Shared(m.clone()))) };
        r.step(&mut open, false, os, &|| "12:00:00".into());
    }

    fn up(s: &str) -> Incoming { Incoming::Key(DeckEvent::KeyUp(KeyId::parse(s).unwrap())) }

    /// Runner on the Discord page (folder 3_0 of the start page).
    fn discord_page() -> (Runner, Rc<RefCell<MockDeck>>, DiscordOs) {
        let (mut r, mock, _) = setup();
        let mut os = DiscordOs::default();
        step_d(&mut r, &mock, &mut os, None);
        step_d(&mut r, &mock, &mut os, Some(key("3_0")));
        (r, mock, os)
    }

    fn def_at(r: &Runner, k: &str) -> crate::profile::KeyDef {
        r.profile.pages[r.nav.current()].keys[&KeyId::parse(k).unwrap()].clone()
    }

    #[test]
    fn discord_keys_send_commands() {
        let (mut r, mock, mut os) = discord_page();
        for k in ["1_0", "2_0", "4_0", "0_1", "3_1", "4_1", "1_2"] {
            step_d(&mut r, &mock, &mut os, Some(key(k)));
        }
        assert_eq!(os.sent, [Cmd::ToggleMute, Cmd::ToggleDeaf, Cmd::ToggleScreen, Cmd::ToggleVideo,
            Cmd::VolumeCycle { input: false }, Cmd::OpenLastPing, Cmd::ToggleInputMode]);
    }

    #[test]
    fn unconfigured_device_and_stats_keys_use_defaults() {
        let (mut r, mock, mut os) = discord_page();
        step_d(&mut r, &mock, &mut os, Some(key("0_2")));
        step_d(&mut r, &mock, &mut os, Some(key("2_2")));
        assert!(matches!(os.sent[..], [Cmd::Stats(ref g)] if g.is_empty()), "device key needs devices in deckd.toml");
    }

    #[test]
    fn ptt_released_even_after_page_change() {
        let (mut r, mock, mut os) = discord_page();
        step_d(&mut r, &mock, &mut os, Some(key("3_0")));
        step_d(&mut r, &mock, &mut os, Some(up("3_0")));
        step_d(&mut r, &mock, &mut os, Some(up("3_0"))); // a second release sends nothing
        assert_eq!(os.sent, [Cmd::Ptt(true), Cmd::Ptt(false)]);
    }

    #[test]
    fn discord_state_redraws_changed_keys_only() {
        let (mut r, mock, mut os) = discord_page();
        os.pending = vec![DiscordEvent::Voice(Voice { mute: true, out_volume: Some(120), ..Default::default() }), DiscordEvent::Pings(3)];
        step_d(&mut r, &mock, &mut os, None);
        let upd = mock.borrow().updated.last().unwrap().clone();
        let at = |k: &str| upd.iter().find(|(id, _)| *id == KeyId::parse(k).unwrap()).map(|(_, v)| v.clone());
        assert_eq!(at("1_0"), Some(key_view(&def_at(&r, "1_0"), 1)), "mute shows its muted state");
        assert_eq!(at("3_1").unwrap().text, "120");
        assert_eq!(at("4_1").unwrap().text, "3");
        assert_eq!(at("2_0"), None, "deafen did not change");

        os.pending = vec![DiscordEvent::Disconnected];
        step_d(&mut r, &mock, &mut os, None);
        let upd = mock.borrow().updated.last().unwrap().clone();
        assert!(upd.iter().any(|(id, v)| *id == KeyId::parse("3_1").unwrap() && v.text == def_at(&r, "3_1").title));
    }

    #[test]
    fn timer_format_and_record_pauses() {
        use crate::obs::ObsEvent::*;
        assert_eq!(hms(Duration::from_secs(65)), "1:05");
        assert_eq!(hms(Duration::from_secs(3 * 3600 + 7)), "3:00:07");
        let mut o = ObsState::default();
        o.apply(RecordStatus { active: true, paused: true, ms: 90_000 }); // deckd started during a pause
        assert_eq!((o.record_base, o.record_since.is_none()), (Duration::from_secs(90), true));
        o.apply(Record { active: true, paused: false }); // resumed
        assert!(o.record_since.is_some());
        o.apply(Record { active: true, paused: true });
        assert!(o.record_base >= Duration::from_secs(90) && o.record_since.is_none());
        o.apply(Record { active: false, paused: false });
        assert_eq!(o.record_base, Duration::ZERO);
        o.apply(StreamStatus { active: true, ms: 3_600_000 }); // already live for an hour
        assert!(o.stream_since.unwrap().elapsed() >= Duration::from_secs(3599));
        o.apply(Stream(false));
        assert!(o.stream_since.is_none());
    }

    #[test]
    fn status_follows_deck_and_events() {
        use crate::status::Part;
        let (mut r, mock, _) = setup();
        let mut os = ObsOs::default();
        feed(&mut r, &mock, &mut os, vec![crate::obs::ObsEvent::Connected]);
        let s = r.status.lock().unwrap().clone();
        assert_eq!((s.deck, s.obs), (Part::Ok, Part::Ok));
        assert_eq!(s.profile.as_deref(), Some("My Deck"));
        feed(&mut r, &mock, &mut os, vec![crate::obs::ObsEvent::AuthFailed]);
        assert!(matches!(r.status.lock().unwrap().obs, Part::Problem(_)));
        let mut d = DiscordOs { pending: vec![DiscordEvent::Connected], ..Default::default() };
        step_d(&mut r, &mock, &mut d, None);
        assert_eq!(r.status.lock().unwrap().discord, Part::Ok);
        d.pending = vec![DiscordEvent::Disconnected];
        step_d(&mut r, &mock, &mut d, None);
        assert_eq!(r.status.lock().unwrap().discord, Part::Off);
        mock.borrow_mut().fail_next = true;
        step_d(&mut r, &mock, &mut d, None);
        assert!(matches!(r.status.lock().unwrap().deck, Part::Problem(_)));
    }

    #[test]
    fn device_info_sets_firmware() {
        let (mut r, mock, _) = setup();
        let mut os = ObsOs::default();
        mock.borrow_mut().input.push_back(Incoming::DeviceInfo(r#"{"SerialNumber":"0","Dversion":"5.3.6","DeviceType":"D200"}"#.into()));
        feed(&mut r, &mock, &mut os, vec![]);
        feed(&mut r, &mock, &mut os, vec![]);
        assert_eq!(r.status.lock().unwrap().firmware.as_deref(), Some("5.3.6"));
    }

    #[derive(Clone, Default)]
    struct Buf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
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
    fn connect_logs_firmware() {
        let buf = Buf::default();
        let b2 = buf.clone();
        let sub = tracing_subscriber::fmt().with_writer(move || b2.clone()).with_ansi(false).finish();
        // With only one dispatcher alive, a parallel test without one can cache "never" for this log line.
        let _second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
        tracing::subscriber::with_default(sub, || {
            let (mut r, mock, _) = setup();
            let mut os = ObsOs::default();
            for _ in 0..2 {
                mock.borrow_mut().input.push_back(Incoming::DeviceInfo(r#"{"SerialNumber":"0","Dversion":"5.3.6","DeviceType":"D200"}"#.into()));
            }
            for _ in 0..3 {
                feed(&mut r, &mock, &mut os, vec![]);
            }
        });
        let log = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
        assert_eq!(log.matches("firmware 5.3.6").count(), 1, "the device answers twice; one line is enough: {log}");
    }
}
