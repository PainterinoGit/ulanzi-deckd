//! Live key images (state drawn by deckd), sent as SVG: the device renders SVG itself.
use crate::device::KeyView;

/// Windows mute key: green speaker + "AN" / red speaker with cross + "STUMM".
/// Shapes only (like Ulanzi's own SVGs); the state word is the key title, drawn by the device.
pub fn mute_view(muted: bool, font: &serde_json::Value) -> KeyView {
    let (c, label) = if muted { ("#ef4444", crate::config::tr("STUMM", "MUTED")) } else { ("#22c55e", crate::config::tr("AN", "ON")) };
    let speaker = r##"<path d="M52 82 H76 L104 58 V138 L76 114 H52 Z" fill="#ffffff"/>"##;
    let mark = if muted {
        r##"<path d="M120 80 L152 112 M152 80 L120 112" stroke="#ffffff" stroke-width="10" stroke-linecap="round"/>"##
    } else {
        r##"<path d="M118 78 Q134 98 118 118 M132 66 Q156 98 132 130" stroke="#ffffff" stroke-width="9" fill="none" stroke-linecap="round"/>"##
    };
    let svg = format!(
        r##"<svg width="196" height="196" viewBox="0 0 196 196" fill="none" xmlns="http://www.w3.org/2000/svg">
<rect width="196" height="196" fill="#0d0d11"/>
<rect x="6" y="6" width="184" height="184" rx="18" fill="{c}" fill-opacity="0.35" stroke="{c}" stroke-width="6"/>
{speaker}
{mark}
</svg>"##
    );
    KeyView { text: label.into(), font: font.clone(), icon: Some(("svg".into(), svg.into_bytes())) }
}

const GREY: &str = "#52525b";

/// The Claude Code keys: frame and symbol in the SVG, words in the title (the D200 cannot draw SVG text).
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
                        State::Working => (CLAY, r#"<path d="M98 108 V160 M72 134 H124 M80 116 L116 152 M116 116 L80 152"/>"#, crate::config::tr("arbeitet", "working")),
                        State::Waiting => ("#f59e0b", r#"<path d="M82 118 Q98 100 114 118 Q120 132 98 142 V148 M98 164 V166"/>"#, crate::config::tr("wartet", "waiting")),
                        State::Done => ("#22c55e", r#"<path d="M70 134 L90 154 L128 114"/>"#, crate::config::tr("fertig", "done")),
                    };
                    (c, symbol, format!("{}\n{word}", short(&s.name, 10)), None)
                }
                None => (GREY, r#"<path d="M78 134 H118"/>"#, String::new(), None),
            }
        }
        "allow" | "deny" => {
            let allow = kind == "allow";
            let symbol = if allow { r#"<path d="M68 134 L90 156 L130 112"/>"# } else { r#"<path d="M76 114 L120 158 M120 114 L76 158"/>"# };
            match &v.request {
                Some(r) => {
                    let more = if r.waiting > 1 { format!(" +{}", r.waiting - 1) } else { String::new() };
                    let colour = if allow { "#22c55e" } else { "#ef4444" };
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
    let ink = if colour == GREY { GREY } else { "#ffffff" };
    let opacity = if colour == GREY { "0.08" } else { "0.3" };
    let svg = format!(
        r##"<svg width="196" height="196" viewBox="0 0 196 196" fill="none" xmlns="http://www.w3.org/2000/svg">
<rect width="196" height="196" fill="#0d0d11"/>
<rect x="6" y="6" width="184" height="184" rx="18" fill="{colour}" fill-opacity="{opacity}" stroke="{colour}" stroke-width="6"/>
<g stroke="{ink}" stroke-width="9" fill="none" stroke-linecap="round" stroke-linejoin="round">{symbol}</g>
{bar}
</svg>"##
    );
    KeyView { text, font: def.font.clone(), icon: Some(("svg".into(), svg.into_bytes())) }
}

/// A voice changer key: its symbol, framed in colour while it is on, all grey while there is no voice changer.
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
    let colour = match kind {
        _ if !on => GREY,
        "mute" => "#ef4444",
        "normal" | "monitor" | "chat" => "#22c55e",
        _ => "#a855f7",
    };
    let ink = if ready { "#ffffff" } else { GREY };
    let opacity = if on { "0.35" } else { "0.08" };
    let symbol = voice_symbol(kind);
    let svg = format!(
        r##"<svg width="196" height="196" viewBox="0 0 196 196" fill="none" xmlns="http://www.w3.org/2000/svg">
<rect width="196" height="196" fill="#0d0d11"/>
<rect x="6" y="6" width="184" height="184" rx="18" fill="{colour}" fill-opacity="{opacity}" stroke="{colour}" stroke-width="6"/>
<g stroke="{ink}" stroke-width="8" fill="none" stroke-linecap="round" stroke-linejoin="round">{symbol}</g>
</svg>"##
    );
    let text = Mod::from_id(kind).map(|m| m.name()).or_else(|| SWITCHES.iter().find(|(id, _, _)| *id == kind).map(|(_, de, en)| crate::config::tr(de, en)));
    KeyView { text: text.unwrap_or_default().into(), font: font.clone(), icon: Some(("svg".into(), svg.into_bytes())) }
}

/// Lines only, inside the square 40 .. 156.
fn voice_symbol(kind: &str) -> &'static str {
    const MIC: &str = r#"<rect x="82" y="46" width="32" height="60" rx="16"/><path d="M66 94 Q66 126 98 126 Q130 126 130 94 M98 126 V148 M80 148 H116"/>"#;
    match kind {
        "demon" => r#"<path d="M62 78 L54 44 L82 62 M134 78 L142 44 L114 62 M62 78 Q98 48 134 78 Q134 138 98 148 Q62 138 62 78 M76 94 L90 102 M120 94 L106 102 M80 124 Q98 112 116 124"/>"#,
        "chipmunk" => r#"<rect x="52" y="44" width="30" height="34" rx="15"/><rect x="114" y="44" width="30" height="34" rx="15"/><rect x="60" y="68" width="76" height="68" rx="32"/><path d="M90 118 V140 H106 V118 M80 94 H84 M112 94 H116"/>"#,
        "high" => r#"<path d="M66 96 L98 62 L130 96 M66 136 L98 102 L130 136 M98 46 V48"/>"#,
        "robot" => r#"<rect x="58" y="68" width="80" height="72" rx="8"/><path d="M98 68 V48 M90 46 H106 M78 92 H84 M112 92 H118 M78 118 H118"/>"#,
        "vocoder" => r#"<path d="M52 110 V86 M75 130 V66 M98 146 V50 M121 122 V74 M144 106 V90"/>"#,
        "alien" => r#"<path d="M98 46 Q150 50 142 90 Q130 134 98 150 Q66 134 54 90 Q46 50 98 46 M68 86 Q86 90 88 108 Q72 106 68 86 M128 86 Q110 90 108 108 Q124 106 128 86"/>"#,
        "megaphone" => r#"<path d="M52 84 H80 L138 54 V142 L80 112 H52 Z M66 112 L74 144 H90 L84 114"/>"#,
        "underwater" => r#"<path d="M48 76 Q64 58 80 76 T112 76 T144 76 M48 102 Q64 84 80 102 T112 102 T144 102 M48 128 Q64 110 80 128 T112 128 T144 128"/>"#,
        "stadium" => r#"<path d="M48 140 H148 M58 122 Q58 56 98 56 Q138 56 138 122 M78 122 Q78 82 98 82 Q118 82 118 122"/>"#,
        "echo" => r#"<path d="M62 76 Q86 98 62 120 M90 62 Q126 98 90 134 M118 48 Q166 98 118 148"/>"#,
        "mute" => r#"<rect x="82" y="46" width="32" height="60" rx="16"/><path d="M66 94 Q66 126 98 126 Q130 126 130 94 M98 126 V148 M80 148 H116 M54 52 L142 140"/>"#,
        "monitor" => r#"<path d="M56 116 V96 Q56 54 98 54 Q140 54 140 96 V116"/><rect x="48" y="108" width="24" height="36" rx="8"/><rect x="124" y="108" width="24" height="36" rx="8"/>"#,
        "chat" => r#"<path d="M50 56 H146 V122 H100 L74 146 V122 H50 Z M90 104 V74 L116 68 V98 M82 104 H90 M108 98 H116"/>"#,
        _ => MIC,
    }
}

/// Stream/record key while running: dark key, red frame, symbol at the bottom, so the
/// title and the running time (drawn by the device at the top) stay readable.
pub fn timer_view(live: bool, title: &str, time: &str, font: &serde_json::Value) -> KeyView {
    // Live: round dot (rect with rx = radius); record: square stop-like mark.
    let mark = if live {
        r##"<rect x="76" y="124" width="44" height="44" rx="22" fill="#ef4444"/>"##
    } else {
        r##"<rect x="78" y="126" width="40" height="40" rx="6" fill="#ef4444"/>"##
    };
    let svg = format!(
        r##"<svg width="196" height="196" viewBox="0 0 196 196" fill="none" xmlns="http://www.w3.org/2000/svg">
<rect width="196" height="196" fill="#0d0d11"/>
<rect x="6" y="6" width="184" height="184" rx="18" fill="#ef4444" fill-opacity="0.18" stroke="#ef4444" stroke-width="6"/>
{mark}
</svg>"##
    );
    KeyView { text: format!("{title}\n{time}"), font: font.clone(), icon: Some(("svg".into(), svg.into_bytes())) }
}

/// OBS mic key: microphone shape, green "AN" / red "STUMM" (title), same frame as the mute key.
pub fn mic_view(muted: bool, font: &serde_json::Value) -> KeyView {
    let (c, label) = if muted { ("#ef4444", crate::config::tr("STUMM", "MUTED")) } else { ("#22c55e", crate::config::tr("AN", "ON")) };
    let slash = if muted { r##"<path d="M58 58 L138 138" stroke="#ffffff" stroke-width="10" stroke-linecap="round"/>"## } else { "" };
    let svg = format!(
        r##"<svg width="196" height="196" viewBox="0 0 196 196" fill="none" xmlns="http://www.w3.org/2000/svg">
<rect width="196" height="196" fill="#0d0d11"/>
<rect x="6" y="6" width="184" height="184" rx="18" fill="{c}" fill-opacity="0.35" stroke="{c}" stroke-width="6"/>
<rect x="80" y="44" width="36" height="64" rx="18" fill="#ffffff"/>
<path d="M66 98 Q66 130 98 130 Q130 130 130 98 M98 130 V150 M80 150 H116" stroke="#ffffff" stroke-width="8" fill="none" stroke-linecap="round"/>
{slash}
</svg>"##
    );
    KeyView { text: label.into(), font: font.clone(), icon: Some(("svg".into(), svg.into_bytes())) }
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
        assert!(svg(true).contains("#ef4444") && svg(false).contains("#22c55e"));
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
