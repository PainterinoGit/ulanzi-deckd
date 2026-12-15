//! Widgets for the wide display: pure pictures of the time. Shapes are an SVG, words are the key text the
//! device draws itself (like `live.rs`). Used as the background entry of the display.
use crate::device::KeyView;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Widget {
    /// Weekday, day, month and year.
    Calendar,
    /// The time spoken: "quarter past ten".
    Words,
    Moon,
    /// Time left until `Item::target`.
    Countdown,
    /// The time in the places of `Item::zones`.
    World,
    /// CPU, RAM and GPU load.
    System,
    /// Counts down `Item::minutes`; a press starts and stops it.
    Timer,
    Stopwatch,
    /// A press adds one, two quick presses reset.
    Counter,
    /// Battery charge (a PC without a battery shows a dash).
    Battery,
    /// Volume of the default playback device.
    Volume,
    /// Round trip to the internet, in ms.
    Latency,
    /// The three programs that use the most CPU.
    Top,
    /// GPU temperature (Windows gives the CPU temperature only through drivers deckd does not ship).
    Temps,
    /// Title and artist of what plays now.
    Playing,
}

impl Widget {
    /// Shows values from the sampler (`Metrics`), so the sampler must run while it is on screen.
    pub fn needs_metrics(self) -> bool {
        matches!(self, Widget::System | Widget::Battery | Widget::Volume | Widget::Latency | Widget::Top | Widget::Temps | Widget::Playing)
    }
}

/// One entry of the widget list: a kind plus its options. A bare kind name in the profile stays valid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Raw", into = "Raw")]
pub struct Item {
    pub kind: Widget,
    /// Countdown: "YYYY-MM-DD HH:MM" (or with a T), local time.
    pub target: String,
    /// World clocks: "Name +5.5" = name and offset from UTC in hours. Fixed offsets: no daylight saving.
    pub zones: Vec<String>,
    /// Timer length in minutes (0 = 5).
    pub minutes: u32,
    /// Battery: instance id of the device; empty = this PC.
    pub device: String,
}

impl From<Widget> for Item {
    fn from(kind: Widget) -> Self {
        Item { kind, target: String::new(), zones: Vec::new(), minutes: 0, device: String::new() }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Raw {
    Kind(Widget),
    Full { kind: Widget, #[serde(default)] target: String, #[serde(default)] zones: Vec<String>, #[serde(default)] minutes: u32, #[serde(default, skip_serializing_if = "String::is_empty")] device: String },
}

impl From<Raw> for Item {
    fn from(r: Raw) -> Self {
        match r {
            Raw::Kind(kind) => kind.into(),
            Raw::Full { kind, target, zones, minutes, device } => Item { kind, target, zones, minutes, device },
        }
    }
}

impl From<Item> for Raw {
    fn from(i: Item) -> Self {
        if i.target.is_empty() && i.zones.is_empty() && i.minutes == 0 && i.device.is_empty() { Raw::Kind(i.kind) } else { Raw::Full { kind: i.kind, target: i.target, zones: i.zones, minutes: i.minutes, device: i.device } }
    }
}

/// Local time as the widgets need it. `weekday`: 0 = Sunday.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Now {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub weekday: u16,
    pub hour: u16,
    pub minute: u16,
    /// Local time minus UTC in minutes.
    pub utc_offset: i32,
}

impl Now {
    pub fn local() -> Self {
        let mut t = unsafe { std::mem::zeroed::<windows_sys::Win32::Foundation::SYSTEMTIME>() };
        unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
        let mut tz = unsafe { std::mem::zeroed::<windows_sys::Win32::System::Time::TIME_ZONE_INFORMATION>() };
        let id = unsafe { windows_sys::Win32::System::Time::GetTimeZoneInformation(&mut tz) };
        // Bias is UTC minus local; during daylight saving the extra bias applies.
        let bias = tz.Bias + if id == 2 { tz.DaylightBias } else { tz.StandardBias };
        Now { utc_offset: -bias, year: t.wYear, month: t.wMonth, day: t.wDay, weekday: t.wDayOfWeek, hour: t.wHour, minute: t.wMinute }
    }
}

const BG: &str = "#111113";
const ACCENT: &str = "#38bdf8";
const FONT: &str = "Segoe UI, Arial, sans-serif";

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// One centred line of text at `x`, baseline `y`.
fn line(x: u16, y: u16, size: u16, fill: &str, s: &str) -> String {
    format!(r#"<text x="{x}" y="{y}" font-family="{FONT}" font-size="{size}" font-weight="600" text-anchor="middle" fill="{fill}">{}</text>"#, esc(s))
}

fn frame(inner: &str, key: bool) -> String {
    let w = if key { 196 } else { 458 };
    format!(
        r##"<svg width="{w}" height="196" viewBox="0 0 {w} 196" fill="none" xmlns="http://www.w3.org/2000/svg">
<rect width="{w}" height="196" fill="{BG}"/>
{inner}
</svg>"##
    )
}

/// The D200 draws only rects and paths from SVG, and the display's own text only in its clock views: the
/// whole widget, words included, becomes a PNG here.
fn png(svg: &str, width: u32) -> Option<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    thread_local! {
        // Reading the system fonts takes a while: once per thread.
        static OPTIONS: usvg::Options<'static> = {
            let mut o = usvg::Options::default();
            o.fontdb_mut().load_system_fonts();
            o
        };
    }
    let tree = OPTIONS.with(|o| usvg::Tree::from_str(svg, o)).ok()?;
    let mut canvas = tiny_skia::Pixmap::new(width, 196)?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut canvas.as_mut());
    canvas.encode_png().ok()
}

/// The key action that shows widgets on a normal key; the widget list is `param["widgets"]`.
pub const ACTION: &str = "com.deckd.widget";

/// One action per widget kind: `com.deckd.widget.<kind>`, its options flat in `param`.
pub const PREFIX: &str = "com.deckd.widget.";

pub fn is_key(action: &str) -> bool {
    action == ACTION || action.starts_with(PREFIX)
}

/// An action that does nothing: a key that only shows a widget (`param["shown"]`) has no function of its own.
pub const NONE: &str = "com.deckd.none";

/// The widgets of a widget key: the list of the old multi-widget action, or the one kind named by the action.
/// Any other key may show one widget as its picture: `param["shown"]` is a kind, or `{"kind": .., options}`.
pub fn items_of_def(def: &crate::profile::KeyDef) -> Vec<Item> {
    if def.action == ACTION {
        return items_of(&def.param);
    }
    let (kind, p) = match def.action.strip_prefix(PREFIX) {
        Some(k) => (k, &def.param),
        None => match &def.param["shown"] {
            serde_json::Value::String(k) => (k.as_str(), &serde_json::Value::Null),
            s => (s["kind"].as_str().unwrap_or_default(), s),
        },
    };
    let Ok(kind) = serde_json::from_value(kind.into()) else { return Vec::new() };
    let text = |k: &str| p[k].as_str().unwrap_or_default().to_string();
    let zones = ["zone1", "zone2", "zone3"].iter().map(|k| text(k)).filter(|z| !z.is_empty()).collect();
    vec![Item { kind, target: text("target"), zones, minutes: p["minutes"].as_f64().map_or(0, |m| m.clamp(0.0, 999.0) as u32), device: text("device") }]
}

/// The key's picture is drawn by a widget: it is a widget key, or a key that shows a widget besides its action.
pub fn draws(def: &crate::profile::KeyDef) -> bool {
    is_key(&def.action) || !items_of_def(def).is_empty()
}

/// The widgets a key's settings name; unknown kinds are skipped.
pub fn items_of(param: &serde_json::Value) -> Vec<Item> {
    param["widgets"].as_array().map(|a| a.iter().filter_map(|v| serde_json::from_value(v.clone()).ok()).collect()).unwrap_or_default()
}

/// The widget on the wide display.
pub fn view(item: &Item, now: Now, font: &serde_json::Value, load: &crate::sysmon::sample::Metrics, live: Live) -> KeyView {
    let inner = wide(item, now, load, live);
    KeyView { text: String::new(), font: font.clone(), icon: png(&frame(&inner, false), 458).map(|b| ("png".into(), b)) }
}

/// The widget on a normal (square) key.
pub fn key_view(item: &Item, now: Now, font: &serde_json::Value, load: &crate::sysmon::sample::Metrics, live: Live) -> KeyView {
    let inner = narrow(item, now, load, live);
    KeyView { text: String::new(), font: font.clone(), icon: png(&frame(&inner, true), 196).map(|b| ("png".into(), b)) }
}

/// A line that shrinks until it fits `maxw` pixels (about 0.58 of the size per character).
fn fit(y: u16, size: u16, fill: &str, s: &str, maxw: u16) -> String {
    fit_at(98, y, size, fill, s, maxw)
}

fn fit_at(x: u16, y: u16, size: u16, fill: &str, s: &str, maxw: u16) -> String {
    // u32 and a cap: a media title is outside text, and 65536 characters would wrap u16 to a zero divisor.
    let n = s.chars().count().clamp(1, 1000) as u32;
    let size = u32::from(size).min(u32::from(maxw) * 100 / (n * 58)).max(10) as u16;
    line(x, y, size, fill, &s.chars().take(80).collect::<String>())
}

/// Label, value and bar fill (0 to 1; none = no bar) of the widgets that read the sampler.
fn rows(kind: Widget, dev: &str, m: &crate::sysmon::sample::Metrics) -> Vec<(String, String, Option<f64>)> {
    use crate::config::tr;
    let dash = || "-".to_string();
    let pct = |v: Option<f64>| v.map_or_else(dash, |v| format!("{v:.0}%"));
    match kind {
        Widget::Battery if !dev.is_empty() => match m.devices.get(dev) {
            Some((name, v)) => vec![(name.chars().take(14).collect(), format!("{v:.0}%"), Some(v / 100.0))],
            None => vec![(tr("Gerät nicht gefunden", "Device not found").into(), String::new(), None)],
        },
        Widget::Battery if m.battery.is_none() => vec![(tr("Kein Akku", "No battery").into(), String::new(), None)],
        Widget::Battery => vec![(tr("Akku", "Battery").into(), pct(m.battery) + if m.charging { tr(" lädt", " charging") } else { "" }, m.battery.map(|v| v / 100.0))],
        Widget::Volume => vec![(tr("Ton", "Volume").into(), if m.muted { tr("Stumm", "Muted").into() } else { pct(m.volume) }, (!m.muted).then_some(m.volume).flatten().map(|v| v / 100.0))],
        Widget::Latency => vec![("Ping".into(), m.latency.map_or_else(dash, |v| format!("{v:.0} ms")), m.latency.map(|v| v / 200.0))],
        Widget::Temps => vec![("GPU".into(), m.gputemp.map_or_else(dash, |v| format!("{v:.0} °C")), m.gputemp.map(|v| v / 100.0))],
        Widget::Top if m.top.is_empty() => vec![(tr("Läuft…", "Loading…").into(), String::new(), None)],
        Widget::Top => m.top.iter().map(|(n, v)| (n.chars().take(10).collect(), format!("{v:.0}%"), Some(v / 100.0))).collect(),
        Widget::Playing => match &m.playing {
            Some(p) => vec![(p.title.chars().take(80).collect(), String::new(), None), (p.artist.chars().take(80).collect(), String::new(), None)],
            None => vec![(tr("Nichts läuft", "Nothing playing").into(), String::new(), None)],
        },
        _ => Vec::new(),
    }
}

/// The cover as a picture; only an address the sampler made itself is put into the drawing.
fn cover_image(kind: Widget, m: &crate::sysmon::sample::Metrics, x: u16, y: u16, side: u16) -> Option<String> {
    let c = m.playing.as_ref()?.cover.as_ref().filter(|c| kind == Widget::Playing && c.starts_with("data:image/"))?;
    Some(format!(r##"<clipPath id="cv"><rect x="{x}" y="{y}" width="{side}" height="{side}" rx="10"/></clipPath><image x="{x}" y="{y}" width="{side}" height="{side}" preserveAspectRatio="xMidYMid slice" clip-path="url(#cv)" href="{c}"/>"##))
}

fn gauges_narrow(kind: Widget, dev: &str, m: &crate::sysmon::sample::Metrics) -> String {
    let rows = rows(kind, dev, m);
    if let Some(img) = cover_image(kind, m, 38, 14, 120) {
        return img + &rows.iter().enumerate().map(|(i, (label, ..))| fit(if i == 0 { 154 } else { 180 }, if i == 0 { 22 } else { 18 }, if i == 0 { "#ffffff" } else { ACCENT }, label, 176)).collect::<String>();
    }
    let step = 58u16;
    let top = 98 - step * (rows.len() as u16).saturating_sub(1) / 2;
    rows.iter().enumerate().map(|(i, (label, value, frac))| {
        let y = top + step * i as u16;
        match frac {
            Some(f) => {
                let w = (f.clamp(0.0, 1.0) * 150.0) as u16;
                fit(y, 24, "#ffffff", &format!("{label} {value}"), 176)
                    + &format!(r##"<rect x="23" y="{b}" width="150" height="14" rx="5" fill="#ffffff" fill-opacity="0.12"/><rect x="23" y="{b}" width="{w}" height="14" rx="5" fill="{ACCENT}"/>"##, b = y + 8)
            }
            None => fit(y, if i == 0 { 30 } else { 24 }, if i == 0 { "#ffffff" } else { ACCENT }, label, 176),
        }
    }).collect()
}

fn gauges_wide(kind: Widget, dev: &str, m: &crate::sysmon::sample::Metrics) -> String {
    let rows = rows(kind, dev, m);
    if let Some(img) = cover_image(kind, m, 14, 14, 168) {
        return img + &rows.iter().enumerate().map(|(i, (label, ..))| fit_at(321, if i == 0 { 100 } else { 146 }, if i == 0 { 34 } else { 26 }, if i == 0 { "#ffffff" } else { ACCENT }, label, 240)).collect::<String>();
    }
    let step = 188 / rows.len().max(1) as u16;
    rows.iter().enumerate().map(|(i, (label, value, frac))| {
        let y = 8 + step * i as u16 + step / 2 + 12;
        match frac {
            Some(f) => {
                let w = (f.clamp(0.0, 1.0) * 220.0) as u16;
                fit_at(85, y, 28, "#ffffff", label, 140) + &fit_at(420, y, 28, "#ffffff", value, 100)
                    + &format!(r##"<rect x="160" y="{b}" width="220" height="24" rx="6" fill="#ffffff" fill-opacity="0.12"/><rect x="160" y="{b}" width="{w}" height="24" rx="6" fill="{ACCENT}"/>"##, b = y - 20)
            }
            None => fit_at(229, y + 6, if i == 0 { 44 } else { 32 }, if i == 0 { "#ffffff" } else { ACCENT }, label, 420),
        }
    }).collect()
}

fn narrow(item: &Item, now: Now, load: &crate::sysmon::sample::Metrics, live: Live) -> String {
    match item.kind {
        Widget::Calendar => {
            let (day, date) = calendar(now);
            fit(86, 34, ACCENT, &day, 176) + &fit(134, 34, "#ffffff", &date, 176)
        }
        Widget::Words => {
            let text = words(now);
            let lines: Vec<_> = text.split(' ').collect();
            let top = 112 - (lines.len() as u16 - 1) * 22;
            lines.iter().enumerate().map(|(i, l)| fit(top + 44 * i as u16, 38, if i + 1 == lines.len() { ACCENT } else { "#ffffff" }, l, 176)).collect()
        }
        Widget::Countdown => {
            let (big, small) = countdown_parts(&item.target, now);
            fit(98, 44, "#ffffff", &big, 176) + &fit(146, 30, ACCENT, &small, 176)
        }
        Widget::Timer => {
            let (text, fill) = timer_label(item.minutes, live);
            fit(122, 64, fill, &text, 176)
        }
        Widget::Stopwatch => fit(122, 64, if live.running { ACCENT } else { "#ffffff" }, &clock_hms(live.elapsed.as_secs()), 176),
        Widget::Counter => fit(130, 90, "#ffffff", &live.count.to_string(), 176),
        Widget::Moon => {
            let (shape, name, lit) = moon_parts(now, 98.0, 66.0, 46.0);
            shape + &fit(144, 26, ACCENT, &name, 176) + &fit(180, 30, "#ffffff", &format!("{lit}%"), 176)
        }
        Widget::World => {
            let rows = world_rows(&item.zones, now);
            let step = 56;
            let top = 98 - step * (rows.len() as u16).saturating_sub(1) / 2;
            rows.iter().enumerate().map(|(i, (name, time))| fit(top + step * i as u16 - 6, 22, ACCENT, name, 176) + &fit(top + step * i as u16 + 24, 34, "#ffffff", time, 176)).collect()
        }
        k @ (Widget::Battery | Widget::Volume | Widget::Latency | Widget::Top | Widget::Temps | Widget::Playing) => gauges_narrow(k, &item.device, load),
        Widget::System => [("CPU", load.cpu), ("RAM", load.ram), ("GPU", load.gpu)].iter().enumerate().map(|(i, (name, v))| {
            let y = 46 + 58 * i as u16;
            let w = (v.unwrap_or(0.0).clamp(0.0, 100.0) * 1.5) as u16;
            let pct = v.map_or("-".into(), |v| format!("{v:.0}%"));
            fit(y, 24, "#ffffff", &format!("{name} {pct}"), 176)
                + &format!(r##"<rect x="23" y="{b}" width="150" height="14" rx="5" fill="#ffffff" fill-opacity="0.12"/><rect x="23" y="{b}" width="{w}" height="14" rx="5" fill="{ACCENT}"/>"##, b = y + 8)
        }).collect(),
    }
}

fn wide(item: &Item, now: Now, load: &crate::sysmon::sample::Metrics, live: Live) -> String {
    match item.kind {
        Widget::Calendar => {
            let (day, date) = calendar(now);
            line(229, 84, 40, ACCENT, &day) + &line(229, 146, 56, "#ffffff", &date)
        }
        Widget::Words => {
            let text = words(now);
            // Two lines when it is long: "Viertel nach" / "zehn".
            match text.rsplit_once(' ').filter(|_| text.chars().count() > 14) {
                Some((a, b)) => line(229, 94, 54, "#ffffff", a) + &line(229, 154, 54, ACCENT, b),
                None => line(229, 122, 60, "#ffffff", &text),
            }
        }
        Widget::Moon => moon(now),
        Widget::Countdown => countdown(&item.target, now),
        Widget::World => world(&item.zones, now),
        k @ (Widget::Battery | Widget::Volume | Widget::Latency | Widget::Top | Widget::Temps | Widget::Playing) => gauges_wide(k, &item.device, load),
        Widget::System => system(load),
        Widget::Timer => timer(item.minutes, live),
        Widget::Stopwatch => big(&clock_hms(live.elapsed.as_secs()), if live.running { ACCENT } else { "#ffffff" }),
        Widget::Counter => big(&live.count.to_string(), "#ffffff"),
    }
}

fn calendar(n: Now) -> (String, String) {
    use crate::config::tr;
    let days = tr("Sonntag Montag Dienstag Mittwoch Donnerstag Freitag Samstag", "Sunday Monday Tuesday Wednesday Thursday Friday Saturday");
    let months = tr("Januar Februar März April Mai Juni Juli August September Oktober November Dezember", "January February March April May June July August September October November December");
    let day = days.split(' ').nth(n.weekday as usize % 7).unwrap_or_default();
    let month = months.split(' ').nth((n.month as usize).saturating_sub(1) % 12).unwrap_or_default();
    (day.to_string(), format!("{}. {month}", n.day))
}

/// "Viertel nach zehn" / "quarter past ten". The German "Viertel zwölf" style is left out on purpose: the
/// plain "past" and "to" form reads the same in both languages.
fn words(n: Now) -> String {
    use crate::config::tr;
    let de = tr("1", "0") == "1";
    let name = |h: u16| -> String {
        let h = h % 12;
        let h = if h == 0 { 12 } else { h };
        if de {
            ["", "eins", "zwei", "drei", "vier", "fünf", "sechs", "sieben", "acht", "neun", "zehn", "elf", "zwölf"][h as usize].into()
        } else {
            ["", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"][h as usize].into()
        }
    };
    // Rounded to five minutes, the hour moves on after 32 minutes.
    let m = (n.minute + 2) / 5 * 5;
    let (m, h) = if m == 60 { (0, n.hour + 1) } else { (m, n.hour) };
    let next = h + 1;
    match (de, m) {
        (true, 0) => format!("{} Uhr", name(h)),
        (true, 25) => format!("fünf vor halb {}", name(next)),
        (true, 5) => format!("fünf nach {}", name(h)),
        (true, 10) => format!("zehn nach {}", name(h)),
        (true, 15) => format!("Viertel nach {}", name(h)),
        (true, 20) => format!("zwanzig nach {}", name(h)),
        (true, 30) => format!("halb {}", name(next)),
        (true, 35) => format!("fünf nach halb {}", name(next)),
        (true, 40) => format!("zwanzig vor {}", name(next)),
        (true, 45) => format!("Viertel vor {}", name(next)),
        (true, 50) => format!("zehn vor {}", name(next)),
        (true, _) => format!("fünf vor {}", name(next)),
        (false, 0) => format!("{} o'clock", name(h)),
        (false, 5) => format!("five past {}", name(h)),
        (false, 10) => format!("ten past {}", name(h)),
        (false, 15) => format!("quarter past {}", name(h)),
        (false, 20) => format!("twenty past {}", name(h)),
        (false, 25) => format!("twenty-five past {}", name(h)),
        (false, 30) => format!("half past {}", name(h)),
        (false, 35) => format!("twenty-five to {}", name(next)),
        (false, 40) => format!("twenty to {}", name(next)),
        (false, 45) => format!("quarter to {}", name(next)),
        (false, 50) => format!("ten to {}", name(next)),
        (false, _) => format!("five to {}", name(next)),
    }
}

/// What the stateful widgets show: time run so far and the count.
#[derive(Debug, Clone, Copy, Default)]
pub struct Live {
    pub elapsed: std::time::Duration,
    pub running: bool,
    pub count: u32,
}

/// Runner-side state of one stateful widget.
#[derive(Debug, Default)]
pub struct State {
    since: Option<std::time::Instant>,
    acc: std::time::Duration,
    count: u32,
    last: Option<std::time::Instant>,
}

/// Two presses closer than this reset the counter.
const DOUBLE: std::time::Duration = std::time::Duration::from_millis(500);

impl State {
    pub fn live(&self, at: std::time::Instant) -> Live {
        Live { elapsed: self.acc + self.since.map_or_else(Default::default, |s| at.saturating_duration_since(s)), running: self.since.is_some(), count: self.count }
    }

    /// A short press. Stopwatch and timer: start, stop, then reset. Counter: add one; a quick second press resets.
    pub fn press(&mut self, kind: Widget, at: std::time::Instant) {
        match kind {
            Widget::Counter => {
                self.count = if self.last.is_some_and(|l| at.saturating_duration_since(l) < DOUBLE) { 0 } else { self.count + 1 };
                self.last = Some(at);
            }
            Widget::Timer | Widget::Stopwatch => {
                if let Some(s) = self.since.take() {
                    self.acc += at.saturating_duration_since(s);
                } else if self.acc > std::time::Duration::ZERO {
                    self.acc = Default::default();
                } else {
                    self.since = Some(at);
                }
            }
            _ => {}
        }
    }
}

impl Widget {
    /// Reacts to a short press on the wide key instead of opening the folder.
    pub fn takes_press(self) -> bool {
        matches!(self, Widget::Timer | Widget::Stopwatch | Widget::Counter)
    }
}

fn clock_hms(secs: u64) -> String {
    if secs >= 3600 { format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60) } else { format!("{:02}:{:02}", secs / 60, secs % 60) }
}

fn big(text: &str, fill: &str) -> String {
    line(229, 132, 84, fill, text)
}

/// The timer's text and its colour.
fn timer_label(minutes: u32, live: Live) -> (String, &'static str) {
    let total = u64::from(if minutes == 0 { 5 } else { minutes }) * 60;
    let left = total.saturating_sub(live.elapsed.as_secs());
    if left == 0 { (crate::config::tr("Fertig", "Done").to_string(), "#f87171") } else { (clock_hms(left), if live.running { ACCENT } else { "#ffffff" }) }
}

fn timer(minutes: u32, live: Live) -> String {
    let (text, fill) = timer_label(minutes, live);
    big(&text, fill)
}

/// Julian day number at noon of the date (Fliegel and Van Flandern).
fn jdn(y: i64, m: i64, d: i64) -> i64 {
    let a = (14 - m) / 12;
    let (y2, m2) = (y + 4800 - a, m + 12 * a - 3);
    d + (153 * m2 + 2) / 5 + 365 * y2 + y2 / 4 - y2 / 100 + y2 / 400 - 32045
}

/// Minutes from `n` to `target` ("YYYY-MM-DD HH:MM"); None when it does not parse.
fn minutes_until(target: &str, n: Now) -> Option<i64> {
    let (date, time) = target.trim().split_once([' ', 'T'])?;
    let mut d = date.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let (h, min) = time.split_once(':')?;
    let (h, min) = (h.parse::<i64>().ok()?, min.parse::<i64>().ok()?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) || h > 23 || min > 59 {
        return None;
    }
    Some((jdn(y, m, day) - jdn(n.year as i64, n.month as i64, n.day as i64)) * 1440 + h * 60 + min - (n.hour as i64 * 60 + n.minute as i64))
}

/// Days, hours, minutes left, or what it says when there is no valid or future target.
fn countdown(target: &str, n: Now) -> String {
    let (big, small) = countdown_parts(target, n);
    line(229, 100, 56, "#ffffff", &big) + &line(229, 152, 40, ACCENT, &small)
}

fn countdown_parts(target: &str, n: Now) -> (String, String) {
    use crate::config::tr;
    match minutes_until(target, n) {
        None => (tr("Kein Ziel", "No target").to_string(), String::new()),
        Some(m) if m <= 0 => (tr("Erreicht", "Reached").to_string(), target.to_string()),
        Some(m) => (
            format!("{} {}", m / 1440, tr("Tage", "days")),
            format!("{} h {} min", m % 1440 / 60, m % 60),
        ),
    }
}

/// Up to three places, each a name and its time.
fn world_rows(zones: &[String], n: Now) -> Vec<(String, String)> {
    zones.iter().filter_map(|z| {
        let (name, off) = z.trim().rsplit_once(' ')?;
        let off: f64 = off.parse().ok()?;
        let m = (n.hour as i32 * 60 + n.minute as i32 - n.utc_offset + (off * 60.0).round() as i32).rem_euclid(1440);
        Some((name.to_string(), format!("{:02}:{:02}", m / 60, m % 60)))
    }).take(3).collect()
}

fn world(zones: &[String], n: Now) -> String {
    let rows = world_rows(zones, n);
    let step = 188 / rows.len().max(1) as u16;
    rows.iter().enumerate().map(|(i, (name, time))| {
        let y = 8 + step * i as u16 + step / 2 + 14;
        line(120, y, 34, ACCENT, name) + &line(340, y, 44, "#ffffff", time)
    }).collect()
}

/// Bars for CPU, RAM and GPU; a missing value shows as an empty bar.
fn system(m: &crate::sysmon::sample::Metrics) -> String {
    [("CPU", m.cpu), ("RAM", m.ram), ("GPU", m.gpu)].iter().enumerate().map(|(i, (name, v))| {
        let y = 30 + 52 * i as u16;
        let w = (v.unwrap_or(0.0).clamp(0.0, 100.0) * 3.0) as u16;
        let pct = v.map_or("-".into(), |v| format!("{v:.0}%"));
        format!(r##"<rect x="90" y="{y}" width="300" height="24" rx="6" fill="#ffffff" fill-opacity="0.12"/><rect x="90" y="{y}" width="{w}" height="24" rx="6" fill="{ACCENT}"/>"##)
            + &line(50, y + 22, 24, "#ffffff", name) + &line(425, y + 22, 24, "#ffffff", &pct)
    }).collect()
}

/// Days since a known new moon (2000-01-06 18:14 UTC), as a part of the 29.53-day cycle: 0 = new, 0.5 = full.
pub fn moon_phase(n: Now) -> f64 {
    let jdn = jdn(n.year as i64, n.month as i64, n.day as i64);
    let days = jdn as f64 - 2451550.1;
    (days / 29.530_588_9).rem_euclid(1.0)
}

fn moon(n: Now) -> String {
    let (shape, name, lit) = moon_parts(n, 92.0, 98.0, 62.0);
    shape + &line(305, 90, 34, ACCENT, &name) + &line(305, 150, 56, "#ffffff", &format!("{lit}%"))
}

/// The moon's picture around (`cx`, `cy`) with radius `r`, the phase name and the lit part in percent.
fn moon_parts(n: Now, cx: f64, cy: f64, r: f64) -> (String, String, f64) {
    use crate::config::tr;
    let p = moon_phase(n);
    let lit = ((1.0 - (2.0 * std::f64::consts::PI * p).cos()) / 2.0 * 100.0).round();
    let names = tr(
        "Neumond|Zunehmende Sichel|Erstes Viertel|Zunehmender Mond|Vollmond|Abnehmender Mond|Letztes Viertel|Abnehmende Sichel",
        "New moon|Waxing crescent|First quarter|Waxing gibbous|Full moon|Waning gibbous|Last quarter|Waning crescent",
    );
    let name = names.split('|').nth(((p * 8.0 + 0.5) as usize) % 8).unwrap_or_default();
    let rx = r * (2.0 * std::f64::consts::PI * p).cos().abs();
    let waxing = p < 0.5;
    let outer = if waxing { 1 } else { 0 };
    let crescent = !(0.25..0.75).contains(&p);
    let inner = if waxing == crescent { 0 } else { 1 };
    let shape = format!(
        r##"<circle cx="{cx}" cy="{cy}" r="{r}" fill="#27272a"/><path d="M{cx} {t} A{r} {r} 0 0 {outer} {cx} {b} A{rx:.1} {r} 0 0 {inner} {cx} {t} Z" fill="#e4e4e7"/>"##,
        t = cy - r,
        b = cy + r,
    );
    (shape, name.to_string(), lit)
}

/// Reads the widget list; entries of a kind this version does not know (the dropped moving backgrounds, or
/// kinds from a newer deckd) are skipped instead of making the whole profile unreadable.
pub fn lenient_list<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Item>, D::Error> {
    let raw: Vec<serde_json::Value> = Deserialize::deserialize(d)?;
    Ok(raw.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u16, m: u16) -> Now {
        Now { year: 2026, month: 12, day: 9, weekday: 3, hour: h, minute: m, utc_offset: 60 }
    }

    #[test]
    fn a_widget_action_reads_its_options_from_param() {
        let key = |action: &str, param: serde_json::Value| crate::profile::KeyDef { action: action.into(), param, title: String::new(), font: serde_json::json!({}), icons: vec![], double: None, long: None };
        let w = items_of_def(&key("com.deckd.widget.world", serde_json::json!({"zone1": "Berlin 1", "zone2": "", "zone3": "Tokio 9"})));
        assert_eq!((w[0].kind, w[0].zones.clone()), (Widget::World, vec!["Berlin 1".to_string(), "Tokio 9".to_string()]));
        assert_eq!(items_of_def(&key("com.deckd.widget.timer", serde_json::json!({"minutes": 12})))[0].minutes, 12);
        assert!(items_of_def(&key("com.deckd.widget.nonsense", serde_json::json!({}))).is_empty());
        assert_eq!(items_of_def(&key(ACTION, serde_json::json!({"widgets": ["moon"]})))[0].kind, Widget::Moon);
    }

    #[test]
    fn any_key_can_show_a_widget_besides_its_action() {
        let key = |action: &str, param: serde_json::Value| crate::profile::KeyDef { action: action.into(), param, title: String::new(), font: serde_json::json!({}), icons: vec![], double: None, long: None };
        let by_name = key(NONE, serde_json::json!({"shown": "playing"}));
        assert_eq!(items_of_def(&by_name)[0].kind, Widget::Playing);
        let with_options = key("com.ulanzi.ulanzideck.obsstudio.scene", serde_json::json!({"target": "Cam", "shown": {"kind": "countdown", "target": "2030-01-01 00:00"}}));
        let item = &items_of_def(&with_options)[0];
        assert_eq!((item.kind, item.target.as_str()), (Widget::Countdown, "2030-01-01 00:00"), "the widget's own options, not the action's");
        for none in [key(NONE, serde_json::json!({})), key(NONE, serde_json::json!({"shown": "nonsense"})), key(NONE, serde_json::json!({"shown": null}))] {
            assert!(!draws(&none));
        }
        assert!(draws(&key("com.deckd.widget.moon", serde_json::json!({}))) && draws(&key(ACTION, serde_json::json!({}))));
    }

    #[test]
    fn battery_shows_the_chosen_device_or_says_it_is_gone() {
        let mut m = crate::sysmon::sample::Metrics::default();
        m.devices.insert("BT\\1".into(), ("Maus".into(), 42.0));
        assert_eq!(rows(Widget::Battery, "BT\\1", &m)[0].1, "42%");
        assert_eq!(rows(Widget::Battery, "BT\\2", &m)[0].0, "Device not found");
        let item = Item { device: "BT\\1".into(), ..Item::from(Widget::Battery) };
        assert_eq!(serde_json::from_str::<Item>(&serde_json::to_string(&item).unwrap()).unwrap(), item);
    }

    #[test]
    fn words_round_to_five_minutes_and_move_on_the_hour() {
        crate::config::set_language("en");
        assert_eq!(words(at(10, 0)), "ten o'clock");
        assert_eq!(words(at(10, 13)), "quarter past ten");
        assert_eq!(words(at(10, 58)), "eleven o'clock");
        assert_eq!(words(at(23, 50)), "ten to twelve");
        assert_eq!(words(at(0, 30)), "half past twelve");
    }

    #[test]
    fn moon_is_new_on_a_known_new_moon_and_full_half_a_cycle_later() {
        // New moon 2026-02-17, full moon 2026-03-03.
        let new = moon_phase(Now { year: 2026, month: 2, day: 17, weekday: 2, hour: 12, minute: 0, utc_offset: 60 });
        let full = moon_phase(Now { year: 2026, month: 3, day: 3, weekday: 2, hour: 12, minute: 0, utc_offset: 60 });
        assert!(!(0.03..=0.97).contains(&new), "{new}");
        assert!((full - 0.5).abs() < 0.04, "{full}");
    }

    #[test]
    fn every_widget_draws_a_picture_and_a_text() {
        let font = serde_json::Value::Null;
        let mut item = Item::from(Widget::Calendar);
        item.target = "2026-12-24 18:00".into();
        item.zones = vec!["Tokyo +9".into(), "New York -5".into()];
        for w in [Widget::Calendar, Widget::Words, Widget::Moon, Widget::Countdown, Widget::World, Widget::System, Widget::Timer, Widget::Stopwatch, Widget::Counter, Widget::Battery, Widget::Volume, Widget::Latency, Widget::Top, Widget::Temps, Widget::Playing] {
            item.kind = w;
            let v = view(&item, at(10, 15), &font, &Default::default(), Live::default());
            let (ext, bytes) = v.icon.expect("a picture");
            assert!(ext == "png" && bytes.starts_with(b"\x89PNG"));
        }
    }

    #[test]
    fn every_widget_draws_on_a_square_key() {
        let mut item = Item::from(Widget::Calendar);
        item.target = "2026-12-24 18:00".into();
        item.zones = vec!["Tokyo +9".into(), "New York -5".into(), "London 0".into()];
        for w in [Widget::Calendar, Widget::Words, Widget::Moon, Widget::Countdown, Widget::World, Widget::System, Widget::Timer, Widget::Stopwatch, Widget::Counter, Widget::Battery, Widget::Volume, Widget::Latency, Widget::Top, Widget::Temps, Widget::Playing] {
            item.kind = w;
            let v = key_view(&item, at(10, 15), &serde_json::Value::Null, &Default::default(), Live { count: 123, ..Default::default() });
            if let Some(dir) = std::env::var_os("DECKD_DUMP") {
                std::fs::write(std::path::Path::new(&dir).join(format!("{w:?}.png")), &v.icon.as_ref().unwrap().1).unwrap();
            }
            let (_, bytes) = v.icon.expect("a picture");
            assert_eq!(&bytes[16..24], &[0, 0, 0, 196, 0, 0, 0, 196], "{w:?} is 196 x 196");
        }
    }

    #[test]
    fn countdown_counts_across_days_and_rejects_bad_targets() {
        assert_eq!(minutes_until("2026-12-10 10:00", at(10, 0)), Some(1440));
        assert_eq!(minutes_until("2026-12-09 09:30", at(10, 0)), Some(-30));
        assert_eq!(minutes_until("2027-01-01 00:00", at(23, 59)), Some(22 * 24 * 60 + 1));
        assert_eq!(minutes_until("soon", at(10, 0)), None);
        assert_eq!(minutes_until("2026-13-01 10:00", at(10, 0)), None);
    }

    #[test]
    fn world_clock_applies_offset_and_wraps_midnight() {
        // Local is UTC+1: 23:30 local = 22:30 UTC = 07:30 in Tokyo (+9).
        let svg = world(&["Tokyo +9".into()], at(23, 30));
        assert!(svg.contains("07:30") && svg.contains("Tokyo"), "{svg}");
    }

    #[test]
    fn items_read_a_bare_kind_and_write_it_back_bare() {
        let items: Vec<Item> = serde_json::from_str(r#"["moon", {"kind":"countdown","target":"2026-12-24 18:00"}]"#).unwrap();
        assert_eq!(items[0], Item::from(Widget::Moon));
        assert_eq!(items[1].target, "2026-12-24 18:00");
        assert_eq!(serde_json::to_string(&items).unwrap(), r#"["moon",{"kind":"countdown","target":"2026-12-24 18:00","zones":[],"minutes":0}]"#);
    }

    #[test]
    fn unknown_kinds_are_skipped_and_t_separates_the_countdown_time() {
        #[derive(Deserialize)]
        struct F(#[serde(deserialize_with = "lenient_list")] Vec<Item>);
        let f: F = serde_json::from_str(r#"["wave", "moon", {"kind":"aurora"}]"#).unwrap();
        assert_eq!(f.0, vec![Item::from(Widget::Moon)]);
        assert_eq!(minutes_until("2026-12-09T11:00", at(10, 0)), Some(60));
    }

    #[test]
    fn stopwatch_runs_stops_and_resets_and_the_counter_resets_on_a_double_press() {
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let mut s = State::default();
        s.press(Widget::Stopwatch, t0);
        assert!(s.live(t0 + Duration::from_secs(5)).running && s.live(t0 + Duration::from_secs(5)).elapsed.as_secs() == 5);
        s.press(Widget::Stopwatch, t0 + Duration::from_secs(7));
        assert_eq!(s.live(t0 + Duration::from_secs(60)).elapsed.as_secs(), 7);
        s.press(Widget::Stopwatch, t0 + Duration::from_secs(61));
        assert_eq!(s.live(t0 + Duration::from_secs(62)).elapsed.as_secs(), 0);
        let mut c = State::default();
        c.press(Widget::Counter, t0);
        c.press(Widget::Counter, t0 + Duration::from_secs(2));
        assert_eq!(c.live(t0).count, 2);
        c.press(Widget::Counter, t0 + Duration::from_millis(2200));
        assert_eq!(c.live(t0).count, 0);
        assert_eq!(timer(1, Live { elapsed: Duration::from_secs(61), ..Default::default() }).matches("Done").count() + timer(1, Live { elapsed: Duration::from_secs(61), ..Default::default() }).matches("Fertig").count(), 1);
    }

    #[test]
    fn sampler_widgets_show_their_value_or_a_dash() {
        crate::config::set_language("en");
        let m = crate::sysmon::sample::Metrics { battery: Some(85.0), charging: true, volume: Some(40.0), muted: true, latency: Some(23.4), top: vec![("chrome".into(), 12.0)], playing: Some(crate::sysmon::extras::Playing { title: "Song".into(), artist: "Band".into(), cover: None }), ..Default::default() };
        assert_eq!(rows(Widget::Battery, "", &m)[0].1, "85% charging");
        assert_eq!(rows(Widget::Volume, "", &m)[0].1, "Muted");
        assert_eq!(rows(Widget::Latency, "", &m)[0].1, "23 ms");
        assert_eq!(rows(Widget::Top, "", &m)[0].0, "chrome");
        assert_eq!(rows(Widget::Playing, "", &m).len(), 2);
        let none = crate::sysmon::sample::Metrics::default();
        assert_eq!(rows(Widget::Battery, "", &none)[0].0, "No battery");
        assert_eq!(rows(Widget::Temps, "", &none)[0].1, "-");
    }

    #[test]
    fn a_cover_is_drawn_only_from_an_image_address() {
        let play = |cover: &str| crate::sysmon::sample::Metrics { playing: Some(crate::sysmon::extras::Playing { title: "T".into(), artist: "A".into(), cover: Some(std::sync::Arc::new(cover.into())) }), ..Default::default() };
        assert!(gauges_narrow(Widget::Playing, "", &play("data:image/png;base64,AAAA")).contains("<image"));
        assert!(gauges_wide(Widget::Playing, "", &play("data:image/png;base64,AAAA")).contains("<image"));
        assert!(!gauges_narrow(Widget::Playing, "", &play("http://x/y\"/><script>")).contains("<image"));
    }

    #[test]
    fn a_huge_title_does_not_overflow() {
        let long = "x".repeat(65_536);
        assert!(fit_at(98, 50, 40, "#fff", &long, 176).len() < 1000);
    }
}
