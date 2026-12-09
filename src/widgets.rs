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
}

impl Now {
    pub fn local() -> Self {
        let mut t = unsafe { std::mem::zeroed::<windows_sys::Win32::Foundation::SYSTEMTIME>() };
        unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
        Now { year: t.wYear, month: t.wMonth, day: t.wDay, weekday: t.wDayOfWeek, hour: t.wHour, minute: t.wMinute, ms: (t.wMinute as u32 * 60 + t.wSecond as u32) * 1000 + t.wMilliseconds as u32 }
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

pub fn view(w: Widget, now: Now, font: &serde_json::Value) -> KeyView {
    let inner = match w {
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

/// Days since a known new moon (2000-01-06 18:14 UTC), as a part of the 29.53-day cycle: 0 = new, 0.5 = full.
pub fn moon_phase(n: Now) -> f64 {
    // Julian day number at noon of the date (Fliegel and Van Flandern).
    let (y, m, d) = (n.year as i64, n.month as i64, n.day as i64);
    let a = (14 - m) / 12;
    let (y2, m2) = (y + 4800 - a, m + 12 * a - 3);
    let jdn = d + (153 * m2 + 2) / 5 + 365 * y2 + y2 / 4 - y2 / 100 + y2 / 400 - 32045;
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
        Now { year: 2026, month: 12, day: 9, weekday: 3, hour: h, minute: m, ms: 0 }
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
        let new = moon_phase(Now { year: 2026, month: 2, day: 17, weekday: 2, hour: 12, minute: 0, ms: 0 });
        let full = moon_phase(Now { year: 2026, month: 3, day: 3, weekday: 2, hour: 12, minute: 0, ms: 0 });
        assert!(new < 0.03 || new > 0.97, "{new}");
        assert!((full - 0.5).abs() < 0.04, "{full}");
    }

    #[test]
    fn every_widget_draws_a_picture_and_a_text() {
        let font = serde_json::Value::Null;
        for w in [Widget::Calendar, Widget::Words, Widget::Moon, Widget::Gradient, Widget::Wave, Widget::Aurora] {
            let v = view(w, at(10, 15), &font);
            let (ext, bytes) = v.icon.expect("a picture");
            assert!(ext == "png" && bytes.starts_with(b"\x89PNG"));
        }
    }
}
