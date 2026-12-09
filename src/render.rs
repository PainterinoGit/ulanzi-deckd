//! Key view for the device. No drawing: the D200 scales PNG/SVG and draws titles itself (USB capture).
use crate::device::KeyView;
use crate::profile::KeyDef;

/// Icon of `state` (falls back to the first); missing or unreadable file → no icon, title still shown.
pub fn key_view(def: &KeyDef, state: usize) -> KeyView {
    let icon = def.icons.get(state).or(def.icons.first()).and_then(|p| {
        let ext = p.extension()?.to_string_lossy().to_lowercase();
        std::fs::read(p).ok().map(|bytes| (ext, bytes))
    });
    KeyView { text: def.title.clone(), font: def.font.clone(), icon }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    fn def(icons: Vec<PathBuf>) -> KeyDef {
        KeyDef { action: "x".into(), param: json!({}), title: "Apps".into(), font: json!({"Align": "top"}), icons, double: None, long: None }
    }

    #[test]
    fn missing_icon_keeps_title() {
        let v = key_view(&def(vec![PathBuf::from("tests/fixtures/does-not-exist.png")]), 0);
        assert_eq!(v.icon, None);
        assert_eq!(v.text, "Apps");
        assert_eq!(v.font["Align"], "top");
    }

    #[test]
    fn loads_file_as_is() {
        let path = PathBuf::from("tests/fixtures/capture/out_handshake.hex"); // any existing file
        let v = key_view(&def(vec![path.clone()]), 0);
        let (ext, bytes) = v.icon.unwrap();
        assert_eq!(ext, "hex");
        assert_eq!(bytes, std::fs::read(path).unwrap());
    }

    #[test]
    fn state_picks_icon_and_falls_back() {
        let a = PathBuf::from("tests/fixtures/capture/out_handshake.hex");
        let b = PathBuf::from("tests/fixtures/ulanzi/Config/setting.json");
        assert_eq!(key_view(&def(vec![a.clone(), b.clone()]), 1).icon.unwrap().0, "json");
        assert_eq!(key_view(&def(vec![a]), 5).icon.unwrap().0, "hex");
        assert_eq!(key_view(&def(vec![]), 0).icon, None);
    }
}
