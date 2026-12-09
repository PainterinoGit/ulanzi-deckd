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
    /// Moving backgrounds with the time on top.
    Gradient,
    Wave,
    Aurora,
    /// Time left until `Item::target`.
    Countdown,
    /// The time in the places of `Item::zones`.
    World,
    /// CPU, RAM and GPU load.
    System,
}

/// One entry of the widget list: a kind plus its options. A bare kind name in the profile stays valid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Raw", into = "Raw")]
pub struct Item {
    pub kind: Widget,
    /// Countdown: "YYYY-MM-DD HH:MM", local time.
    pub target: String,
    /// World clocks: "Name +5.5" = name and offset from UTC in hours. Fixed offsets: no daylight saving.
    pub zones: Vec<String>,
}

impl From<Widget> for Item {
    fn from(kind: Widget) -> Self {
        Item { kind, target: String::new(), zones: Vec::new() }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Raw {
    Kind(Widget),
    Full { kind: Widget, #[serde(default)] target: String, #[serde(default)] zones: Vec<String> },
}

impl From<Raw> for Item {
    fn from(r: Raw) -> Self {
        match r {
            Raw::Kind(kind) => kind.into(),
            Raw::Full { kind, target, zones } => Item { kind, target, zones },
        }
    }
}

impl From<Item> for Raw {
    fn from(i: Item) -> Self {
        if i.target.is_empty() && i.zones.is_empty() { Raw::Kind(i.kind) } else { Raw::Full { kind: i.kind, target: i.target, zones: i.zones } }
    }
}

impl Item {
    pub fn moves(&self) -> bool {
        self.kind.moves()
    }
}

impl Widget {
    /// Redrawn all the time, not once a minute.
    pub fn moves(self) -> bool {
        matches!(self, Widget::Gradient | Widget::Wave | Widget::Aurora)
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
    /// Milliseconds into the hour: the clock of the moving widgets (their periods divide an hour).
    pub ms: u32,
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
        Now { utc_offset: -bias, year: t.wYear, month: t.wMonth, day: t.wDay, weekday: t.wDayOfWeek, hour: t.wHour, minute: t.wMinute, ms: (t.wMinute as u32 * 60 + t.wSecond as u32) * 1000 + t.wMilliseconds as u32 }
    }
}

const BG: &str = "#0d0d11";
const ACCENT: &str = "#38bdf8";
const FONT: &str = "Segoe UI, Arial, sans-serif";

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// One centred line of text at `x`, baseline `y`.
fn line(x: u16, y: u16, size: u16, fill: &str, s: &str) -> String {
    format!(r#"<text x="{x}" y="{y}" font-family="{FONT}" font-size="{size}" font-weight="600" text-anchor="middle" fill="{fill}">{}</text>"#, esc(s))
}

fn frame(inner: &str) -> String {
    format!(
        r##"<svg width="458" height="196" viewBox="0 0 458 196" fill="none" xmlns="http://www.w3.org/2000/svg">
<rect width="458" height="196" fill="{BG}"/>
<rect x="4" y="4" width="450" height="188" rx="16" fill="{ACCENT}" fill-opacity="0.10" stroke="{ACCENT}" stroke-width="4"/>
{inner}
</svg>"##
    )
}

/// The D200 draws only rects and paths from SVG, and the display's own text only in its clock views: the
/// whole widget, words included, becomes a PNG here.
fn png(svg: &str) -> Option<Vec<u8>> {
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
    let mut canvas = tiny_skia::Pixmap::new(458, 196)?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut canvas.as_mut());
    canvas.encode_png().ok()
}

pub fn view(item: &Item, now: Now, font: &serde_json::Value, load: &crate::sysmon::sample::Metrics) -> KeyView {
    let inner = match item.kind {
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
        Widget::Gradient => gradient(now),
        Widget::Wave => wave(now),
        Widget::Aurora => aurora(now),
        Widget::Countdown => countdown(&item.target, now),
        Widget::World => world(&item.zones, now),
        Widget::System => system(load),
    };
    KeyView { text: String::new(), font: font.clone(), icon: png(&frame(&inner)).map(|b| ("png".into(), b)) }
}

/// Position in a cycle of `secs` seconds, 0 to 1.
fn cycle(n: Now, secs: u32) -> f32 {
    (n.ms % (secs * 1000)) as f32 / (secs * 1000) as f32
}

fn hsl(h: f32, s: f32, l: f32) -> String {
    let a = s * l.min(1.0 - l);
    let f = |n: f32| {
        let k = (n + h / 30.0) % 12.0;
        let c = l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
        (c * 255.0).round() as u8
    };
    format!("#{:02x}{:02x}{:02x}", f(0.0), f(8.0), f(4.0))
}

fn clock_text(n: Now) -> String {
    line(229, 128, 76, "#ffffff", &format!("{:02}:{:02}", n.hour, n.minute))
}

/// Colours that slowly turn round the wheel.
fn gradient(n: Now) -> String {
    let h = cycle(n, 60) * 360.0;
    let a = (cycle(n, 20) * std::f32::consts::TAU).sin();
    format!(
        r#"<defs><linearGradient id="g" x1="{x1:.0}" y1="0" x2="{x2:.0}" y2="196" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="{c0}"/><stop offset="0.5" stop-color="{c1}"/><stop offset="1" stop-color="{c2}"/></linearGradient></defs><rect x="8" y="8" width="442" height="180" rx="12" fill="url(#g)"/>{t}"#,
        x1 = 80.0 * a, x2 = 458.0 + 80.0 * a,
        c0 = hsl(h, 0.8, 0.45), c1 = hsl(h + 60.0, 0.8, 0.5), c2 = hsl(h + 140.0, 0.8, 0.4), t = clock_text(n)
    )
}

/// Layers of waves drifting sideways.
fn wave(n: Now) -> String {
    let mut out = String::from(r##"<defs><linearGradient id="s" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#0b1b4a"/><stop offset="1" stop-color="#1d4ed8"/></linearGradient></defs><rect x="8" y="8" width="442" height="180" rx="12" fill="url(#s)"/>"##);
    for (i, (secs, amp, color, y)) in [(12u32, 14.0f32, "#38bdf8", 120.0f32), (20, 10.0, "#0ea5e9", 140.0), (30, 8.0, "#0369a1", 160.0)].into_iter().enumerate() {
        let shift = cycle(n, secs) * std::f32::consts::TAU * (1 + i as u32) as f32;
        let mut d = format!("M8 188 L8 {:.1}", y);
        for x in (8..=450).step_by(6) {
            d += &format!(" L{x} {:.1}", y + amp * (x as f32 / 55.0 + shift).sin());
        }
        d += " L450 188 Z";
        out += &format!(r#"<path d="{d}" fill="{color}" fill-opacity="0.55"/>"#);
    }
    out + &clock_text(n)
}

/// Soft coloured clouds, as the northern lights.
fn aurora(n: Now) -> String {
    let mut out = String::from(r##"<rect x="8" y="8" width="442" height="180" rx="12" fill="#050b18"/><defs>"##);
    let blobs = [(30u32, "#34d399", 0.0f32), (20, "#38bdf8", 0.33), (12, "#a78bfa", 0.66)];
    for (i, (_, c, _)) in blobs.iter().enumerate() {
        out += &format!(r#"<radialGradient id="a{i}"><stop offset="0" stop-color="{c}" stop-opacity="0.75"/><stop offset="1" stop-color="{c}" stop-opacity="0"/></radialGradient>"#);
    }
    out += "</defs>";
    for (i, (secs, _, off)) in blobs.iter().enumerate() {
        let t = (cycle(n, *secs) + off) * std::f32::consts::TAU;
        let (x, y) = (229.0 + 150.0 * t.sin(), 98.0 + 40.0 * (t * 2.0).cos());
        out += &format!(r#"<ellipse cx="{x:.0}" cy="{y:.0}" rx="170" ry="90" fill="url(#a{i})"/>"#);
    }
    out + &clock_text(n)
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

/// Julian day number at noon of the date (Fliegel and Van Flandern).
fn jdn(y: i64, m: i64, d: i64) -> i64 {
    let a = (14 - m) / 12;
    let (y2, m2) = (y + 4800 - a, m + 12 * a - 3);
    d + (153 * m2 + 2) / 5 + 365 * y2 + y2 / 4 - y2 / 100 + y2 / 400 - 32045
}

/// Minutes from `n` to `target` ("YYYY-MM-DD HH:MM"); None when it does not parse.
fn minutes_until(target: &str, n: Now) -> Option<i64> {
    let (date, time) = target.trim().split_once(' ')?;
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
    use crate::config::tr;
    let (big, small) = match minutes_until(target, n) {
        None => (tr("Kein Ziel", "No target").to_string(), String::new()),
        Some(m) if m <= 0 => (tr("Erreicht", "Reached").to_string(), target.to_string()),
        Some(m) => (
            format!("{} {}", m / 1440, tr("Tage", "days")),
            format!("{} h {} min", m % 1440 / 60, m % 60),
        ),
    };
    line(229, 100, 56, "#ffffff", &big) + &line(229, 152, 40, ACCENT, &small)
}

/// Up to three places, each a name and its time.
fn world(zones: &[String], n: Now) -> String {
    let rows: Vec<_> = zones.iter().filter_map(|z| {
        let (name, off) = z.trim().rsplit_once(' ')?;
        let off: f64 = off.parse().ok()?;
        let m = (n.hour as i32 * 60 + n.minute as i32 - n.utc_offset + (off * 60.0).round() as i32).rem_euclid(1440);
        Some((name.to_string(), format!("{:02}:{:02}", m / 60, m % 60)))
    }).take(3).collect();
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
    use crate::config::tr;
    let p = moon_phase(n);
    let lit = ((1.0 - (2.0 * std::f64::consts::PI * p).cos()) / 2.0 * 100.0).round();
    let names = tr(
        "Neumond|Zunehmende Sichel|Erstes Viertel|Zunehmender Mond|Vollmond|Abnehmender Mond|Letztes Viertel|Abnehmende Sichel",
        "New moon|Waxing crescent|First quarter|Waxing gibbous|Full moon|Waning gibbous|Last quarter|Waning crescent",
    );
    let name = names.split('|').nth(((p * 8.0 + 0.5) as usize) % 8).unwrap_or_default();
    let (cx, cy, r) = (92.0, 98.0, 62.0);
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
    shape + &line(305, 90, 34, ACCENT, name) + &line(305, 150, 56, "#ffffff", &format!("{lit}%"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u16, m: u16) -> Now {
        Now { year: 2026, month: 12, day: 9, weekday: 3, hour: h, minute: m, ms: 0, utc_offset: 60 }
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
        let new = moon_phase(Now { year: 2026, month: 2, day: 17, weekday: 2, hour: 12, minute: 0, ms: 0, utc_offset: 60 });
        let full = moon_phase(Now { year: 2026, month: 3, day: 3, weekday: 2, hour: 12, minute: 0, ms: 0, utc_offset: 60 });
        assert!(new < 0.03 || new > 0.97, "{new}");
        assert!((full - 0.5).abs() < 0.04, "{full}");
    }

    #[test]
    fn every_widget_draws_a_picture_and_a_text() {
        let font = serde_json::Value::Null;
        let mut item = Item::from(Widget::Calendar);
        item.target = "2026-12-24 18:00".into();
        item.zones = vec!["Tokyo +9".into(), "New York -5".into()];
        for w in [Widget::Calendar, Widget::Words, Widget::Moon, Widget::Gradient, Widget::Wave, Widget::Aurora, Widget::Countdown, Widget::World, Widget::System] {
            item.kind = w;
            let v = view(&item, at(10, 15), &font, &Default::default());
            let (ext, bytes) = v.icon.expect("a picture");
            assert!(ext == "png" && bytes.starts_with(b"\x89PNG"));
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
        assert_eq!(serde_json::to_string(&items).unwrap(), r#"["moon",{"kind":"countdown","target":"2026-12-24 18:00","zones":[]}]"#);
    }
}
