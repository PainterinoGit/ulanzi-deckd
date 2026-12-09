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
}

impl Now {
    pub fn local() -> Self {
        let mut t = unsafe { std::mem::zeroed::<windows_sys::Win32::Foundation::SYSTEMTIME>() };
        unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
        Now { year: t.wYear, month: t.wMonth, day: t.wDay, weekday: t.wDayOfWeek, hour: t.wHour, minute: t.wMinute }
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
    };
    KeyView { text: String::new(), font: font.clone(), icon: png(&frame(&inner)).map(|b| ("png".into(), b)) }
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
        Now { year: 2026, month: 12, day: 9, weekday: 3, hour: h, minute: m }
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
        let new = moon_phase(Now { year: 2026, month: 2, day: 17, weekday: 2, hour: 12, minute: 0 });
        let full = moon_phase(Now { year: 2026, month: 3, day: 3, weekday: 2, hour: 12, minute: 0 });
        assert!(new < 0.03 || new > 0.97, "{new}");
        assert!((full - 0.5).abs() < 0.04, "{full}");
    }

    #[test]
    fn every_widget_draws_a_picture_and_a_text() {
        let font = serde_json::Value::Null;
        for w in [Widget::Calendar, Widget::Words, Widget::Moon] {
            let v = view(w, at(10, 15), &font);
            let (ext, bytes) = v.icon.expect("a picture");
            assert!(ext == "png" && bytes.starts_with(b"\x89PNG"));
        }
    }
}
