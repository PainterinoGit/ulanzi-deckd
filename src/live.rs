//! Live key images (state drawn by deckd), sent as SVG: the device renders SVG itself.
use crate::device::KeyView;

/// Windows mute key: green speaker + "AN" / red speaker with cross + "STUMM".
/// Shapes only (like Ulanzi's own SVGs); the state word is the key title, drawn by the device.
pub fn mute_view(muted: bool, font: &serde_json::Value) -> KeyView {
    let (c, label) = if muted { ("#ef4444", "STUMM") } else { ("#22c55e", "AN") };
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
    let (c, label) = if muted { ("#ef4444", "STUMM") } else { ("#22c55e", "AN") };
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

    #[test]
    fn mute_view_shows_state() {
        let v = |m| mute_view(m, &serde_json::json!({}));
        let svg = |m| String::from_utf8(v(m).icon.unwrap().1).unwrap();
        assert_eq!(v(true).text, "STUMM");
        assert_eq!(v(false).text, "AN");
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
