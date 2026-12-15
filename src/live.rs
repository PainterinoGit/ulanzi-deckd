//! Live key images (state drawn by deckd), sent as SVG: the device renders SVG itself.
use crate::device::KeyView;
use crate::glyphs;

const BG: &str = "#111113";
const INK: &str = "#ededee";
const GREY: &str = "#52525b";
const RED: &str = "#ef4444";
const GREEN: &str = "#22c55e";

/// A dark key without a frame: colour means that something is on or wants attention.
fn svg(body: &str) -> Option<(String, Vec<u8>)> {
    let svg = format!(
        r##"<svg width="196" height="196" viewBox="0 0 196 196" fill="none" xmlns="http://www.w3.org/2000/svg">
<rect width="196" height="196" fill="{BG}"/>
{body}
</svg>"##
    );
    Some(("svg".into(), svg.into_bytes()))
}

fn glyph(d: &str, ink: &str) -> String {
    format!(r#"<path d="{d}" fill="{ink}"/>"#)
}

/// The strip along the bottom edge of a key that is on: readable without telling the colours apart.
fn strip(colour: &str) -> String {
    format!(r#"<rect x="0" y="188" width="196" height="8" fill="{colour}"/>"#)
}

/// Windows mute key: speaker + "AN" / red crossed-out speaker + "STUMM".
/// Shapes only (like Ulanzi's own SVGs); the state word is the key title, drawn by the device.
pub fn mute_view(muted: bool, font: &serde_json::Value) -> KeyView {
    let label = if muted { crate::config::tr("STUMM", "MUTED") } else { crate::config::tr("AN", "ON") };
    let body = if muted { glyph(glyphs::SPEAKER_OFF, RED) + &strip(RED) } else { glyph(glyphs::SPEAKER, INK) };
    KeyView { text: label.into(), font: font.clone(), icon: svg(&body) }
}

/// The Claude Code keys: symbol in the SVG, words in the title (the D200 cannot draw SVG text).
pub fn claude_view(def: &crate::profile::KeyDef, v: &crate::claude::View) -> KeyView {
    use crate::claude::State;
    const CLAY: &str = "#d97757";
    let kind = def.action.strip_prefix(crate::claude::ACTION).unwrap_or_default();
    let short = |s: &str, n: usize| s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(n).collect::<String>();
    // Colour, symbol, title, filled share of the bar.
    let (colour, symbol, text, bar) = match kind {
        "session" => {
            let slot = def.param["slot"].as_str().and_then(|s| s.parse::<usize>().ok()).unwrap_or(1);
            match v.sessions.get(slot.saturating_sub(1)) {
                Some(s) => {
                    let (c, symbol, word) = match s.state {
                        State::Working => (CLAY, glyphs::WORKING, crate::config::tr("arbeitet", "working")),
                        State::Waiting => ("#f59e0b", glyphs::WAITING, crate::config::tr("wartet", "waiting")),
                        State::Done => (GREEN, glyphs::DONE, crate::config::tr("fertig", "done")),
                    };
                    (c, symbol, format!("{}\n{word}", short(&s.name, 10)), None)
                }
                None => (GREY, glyphs::IDLE, String::new(), None),
            }
        }
        "allow" | "deny" => {
            let allow = kind == "allow";
            let symbol = if allow { glyphs::ALLOW } else { glyphs::DENY };
            match &v.request {
                Some(r) => {
                    let more = if r.waiting > 1 { format!(" +{}", r.waiting - 1) } else { String::new() };
                    let colour = if allow { GREEN } else { RED };
                    (colour, symbol, format!("{}{more}\n{}", short(&r.tool, 9), short(&r.detail, 12)), None)
                }
                None => (GREY, symbol, if allow { crate::config::tr("Erlauben", "Allow") } else { crate::config::tr("Ablehnen", "Deny") }.to_string(), None),
            }
        }
        _ => {
            let week = def.param["window"] == "seven_day";
            let (usage, name) = if week { (v.seven_day, crate::config::tr("Woche", "Week")) } else { (v.five_hour, "5 h") };
            match usage {
                Some(u) => {
                    let m = u.minutes_left;
                    let left = match m {
                        0..60 => format!("{m} min"),
                        60..2880 => format!("{} h {} m", m / 60, m % 60),
                        _ => format!("{} {}", m / 1440, crate::config::tr("Tage", "days")),
                    };
                    let colour = if u.percent >= 90 { "#ef4444" } else if u.percent >= 70 { "#f59e0b" } else { CLAY };
                    (colour, "", format!("{name} {} %\n{left}", u.percent), Some(u.percent))
                }
                None => (GREY, "", format!("{name}\n–"), Some(0)),
            }
        }
    };
    let bar = bar.map(|p| format!(
        r##"<rect x="34" y="122" width="128" height="22" rx="11" fill="#27272a"/><rect x="34" y="122" width="{}" height="22" rx="11" fill="{colour}"/>"##,
        u32::from(p) * 128 / 100
    )).unwrap_or_default();
    // The usage keys have a bar and no symbol.
    let body = if symbol.is_empty() { bar } else { glyph(symbol, colour) + &bar };
    KeyView { text, font: def.font.clone(), icon: svg(&body) }
}

/// A voice changer key: its symbol, coloured while it is on, grey while there is no voice changer.
pub fn voice_view(kind: &str, s: &crate::voice::State, font: &serde_json::Value) -> KeyView {
    use crate::voice::{Mod, SWITCHES};
    let ready = s.enabled && s.available;
    let on = ready && match kind {
        "normal" => s.active.is_none(),
        "mute" => s.muted,
        "monitor" => s.monitor,
        "chat" => s.chat,
        other => s.active.is_some_and(|m| m.id() == other),
    };
    let colour = if kind == "mute" { RED } else { GREEN };
    let body = match (ready, on) {
        (false, _) => glyph(voice_symbol(kind), GREY),
        (true, false) => glyph(voice_symbol(kind), INK),
        (true, true) => glyph(voice_symbol(kind), colour) + &strip(colour),
    };
    let text = Mod::from_id(kind).map(|m| m.name()).or_else(|| SWITCHES.iter().find(|(id, _, _)| *id == kind).map(|(_, de, en)| crate::config::tr(de, en)));
    KeyView { text: text.unwrap_or_default().into(), font: font.clone(), icon: svg(&body) }
}

fn voice_symbol(kind: &str) -> &'static str {
    match kind {
        "demon" => glyphs::DEMON,
        "chipmunk" => glyphs::CHIPMUNK,
        "high" => glyphs::HIGH,
        "robot" => glyphs::ROBOT,
        "vocoder" => glyphs::VOCODER,
        "alien" => glyphs::ALIEN,
        "megaphone" => glyphs::MEGAPHONE,
        "underwater" => glyphs::UNDERWATER,
        "stadium" => glyphs::STADIUM,
        "echo" => glyphs::ECHO,
        "mute" => glyphs::MIC_OFF,
        "monitor" => glyphs::MONITOR,
        "chat" => glyphs::CHAT,
        _ => glyphs::MIC,
    }
}

/// Stream/record key while running: red symbol at the bottom, so the title and the running
/// time (drawn by the device at the top) stay readable.
pub fn timer_view(live: bool, title: &str, time: &str, font: &serde_json::Value) -> KeyView {
    let mark = if live { glyphs::LIVE } else { glyphs::RECORD };
    let body = glyph(mark, RED) + &strip(RED);
    KeyView { text: format!("{title}\n{time}"), font: font.clone(), icon: svg(&body) }
}

/// OBS mic key: microphone + "AN" / red crossed-out microphone + "STUMM" (title), like the mute key.
pub fn mic_view(muted: bool, font: &serde_json::Value) -> KeyView {
    let label = if muted { crate::config::tr("STUMM", "MUTED") } else { crate::config::tr("AN", "ON") };
    let body = if muted { glyph(glyphs::MIC_OFF, RED) + &strip(RED) } else { glyph(glyphs::MIC, INK) };
    KeyView { text: label.into(), font: font.clone(), icon: svg(&body) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [&str; 14] = ["demon", "chipmunk", "high", "robot", "vocoder", "alien", "megaphone", "underwater", "stadium", "echo",
                               "normal", "mute", "monitor", "chat"];

    fn svg_of(kind: &str, s: &crate::voice::State) -> String {
        String::from_utf8(voice_view(kind, s, &serde_json::json!({})).icon.unwrap().1).unwrap()
    }

    #[test]
    fn voice_keys_show_on_off_and_unavailable() {
        use crate::voice::{Mod, State};
        let ready = State { enabled: true, available: true, ..Default::default() };
        let on = State { active: Some(Mod::Echo), muted: true, monitor: true, chat: true, ..ready };
        for kind in ["echo", "mute", "monitor", "chat"] {
            assert_ne!(svg_of(kind, &ready), svg_of(kind, &on), "{kind}");
        }
        assert_eq!(svg_of("demon", &ready), svg_of("demon", &on), "another mod is on");
        assert_ne!(svg_of("normal", &ready), svg_of("normal", &on));
        for gone in [State { enabled: false, ..on }, State { available: false, ..on }] {
            for kind in KINDS {
                let s = svg_of(kind, &gone);
                assert!(s.contains(GREY) && !s.contains("#22c55e") && !s.contains("#a855f7") && !s.contains("#ef4444"), "{kind}: {s}");
            }
        }
        assert_eq!(voice_view("demon", &ready, &serde_json::json!({})).text, "Demon");
        assert_eq!(voice_view("chat", &ready, &serde_json::json!({})).text, "Sounds in voice chat");
    }

    #[test]
    fn voice_svgs_use_only_shapes() {
        let ready = crate::voice::State { enabled: true, available: true, ..Default::default() };
        let all: std::collections::HashSet<String> = KINDS.iter().map(|k| svg_of(k, &ready)).collect();
        assert_eq!(all.len(), KINDS.len(), "every key has its own symbol");
        for s in all {
            assert!(!s.contains("<text") && !s.contains("Gradient") && !s.contains("<circle"), "{s}");
            assert!(s.starts_with(r#"<svg width="196" height="196" viewBox="0 0 196 196""#));
            assert!(resvg::usvg::Tree::from_str(&s, &Default::default()).is_ok(), "{s}");
        }
    }

    #[test]
    fn mute_view_shows_state() {
        let v = |m| mute_view(m, &serde_json::json!({}));
        let svg = |m| String::from_utf8(v(m).icon.unwrap().1).unwrap();
        assert_eq!(v(true).text, "MUTED");
        assert_eq!(v(false).text, "ON");
        assert!(svg(true).contains(RED) && !svg(false).contains(RED));
    }

    #[test]
    fn mute_svg_uses_only_shapes_the_device_draws() {
        // The D200 renders Ulanzi's SVGs (shapes only); <text> and gradients showed nothing on the device.
        for m in [true, false] {
            for v in [mute_view(m, &serde_json::json!({})), mic_view(m, &serde_json::json!({}))] {
            let s = String::from_utf8(v.icon.unwrap().1).unwrap();
            assert!(!s.contains("<text") && !s.contains("Gradient"), "{s}");
            assert!(s.starts_with(r#"<svg width="196" height="196" viewBox="0 0 196 196""#));
            }
        }
    }
}
