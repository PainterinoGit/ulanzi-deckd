//! D200 wire format (see research/PROTOCOL.md). Pure functions, tested against Ulanzi Studio's USB capture.
use crate::key::{DeckEvent, KeyId};

pub const REPORT: usize = 1024;
pub const HEAD: usize = 8;

pub const CMD_SET_BUTTONS: u16 = 0x0001;
pub const CMD_HANDSHAKE: u16 = 0x0003;
pub const CMD_SMALL_WINDOW: u16 = 0x0006;
pub const CMD_BRIGHTNESS: u16 = 0x000a;
pub const CMD_LABEL_STYLE: u16 = 0x000b;
pub const CMD_UNKNOWN_1A: u16 = 0x001a;
pub const CMD_UPDATE_BUTTONS: u16 = 0x000d;

/// One key as the device draws it: title + font from the profile, icon file as-is (device scales PNG/SVG).
#[derive(Debug, Clone, PartialEq)]
pub struct KeyView {
    pub text: String,
    pub font: serde_json::Value,
    /// (file extension, file bytes)
    pub icon: Option<(String, Vec<u8>)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Key(DeckEvent),
    /// Press/release on the wide display (index 13); the firmware opens its profile wheel itself.
    Screen,
    DeviceInfo(String),
}

/// Single report: magic, big-endian command, little-endian length, data padded to 1024.
pub fn packet(cmd: u16, data: &[u8]) -> Vec<u8> {
    let mut p = Vec::with_capacity(REPORT);
    p.extend_from_slice(&[0x7c, 0x7c]);
    p.extend_from_slice(&cmd.to_be_bytes());
    p.extend_from_slice(&(data.len() as u32).to_le_bytes());
    p.extend_from_slice(&data[..data.len().min(REPORT - HEAD)]);
    p.resize(REPORT, 0);
    p
}

/// Long payload: first report carries 1016 data bytes, the rest go out as raw 1024-byte reports.
pub fn upload(cmd: u16, payload: &[u8]) -> Vec<Vec<u8>> {
    let first = payload.len().min(REPORT - HEAD);
    let mut head = packet(cmd, &payload[..first]);
    head[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    let mut out = vec![head];
    for chunk in payload[first..].chunks(REPORT) {
        let mut r = chunk.to_vec();
        r.resize(REPORT, 0);
        out.push(r);
    }
    out
}

pub fn parse(report: &[u8]) -> Option<Incoming> {
    if report.len() < 12 || report[..2] != [0x7c, 0x7c] {
        return None;
    }
    match u16::from_be_bytes([report[2], report[3]]) {
        0x0101 => {
            let (index, pressed) = (report[9], report[11] == 1);
            if index >= 13 {
                return pressed.then_some(Incoming::Screen);
            }
            let id = KeyId { col: index % 5, row: index / 5 };
            Some(Incoming::Key(if pressed { DeckEvent::KeyDown(id) } else { DeckEvent::KeyUp(id) }))
        }
        0x0303 => {
            let text = &report[HEAD..];
            let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
            Some(Incoming::DeviceInfo(String::from_utf8_lossy(&text[..end]).into_owned()))
        }
        _ => None,
    }
}

/// What the wide display shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClockView {
    #[default]
    Clock,
    /// Processor, memory and graphics load beside the time.
    Stats,
    Background,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ClockCfg {
    pub view: ClockView,
    pub hours12: bool,
}

/// Display data as Ulanzi sends it every few seconds: `mode|cpu|mem|time|gpu|24H|`. The capture has the clock in
/// 24 h; the other modes (as strmdck names them) and "12H" are not in it.
pub fn small_window(cfg: ClockCfg, [cpu, mem, gpu]: [u8; 3], time_hms: &str) -> Vec<u8> {
    let mode = match cfg.view {
        ClockView::Stats => 0,
        ClockView::Clock => 1,
        ClockView::Background => 2,
    };
    let hours = if cfg.hours12 { "12H" } else { "24H" };
    format!("{mode}|{cpu}|{mem}|{time_hms}|{gpu}|{hours}|").into_bytes()
}

/// Icon file name from its bytes: the device caches icons by name (Ulanzi uses unique names too).
fn icon_name(ext: &str, bytes: &[u8], salt: u64) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    salt.hash(&mut h);
    format!("Images/{:016x}.{ext}", h.finish())
}

/// Page ZIP: Images/<content-hash>.<ext> + manifest.json; 3_2 gets the clock entry.
/// Re-rolls a dummy.txt until no 1024-byte continuation report starts with 0x00 or 0x7c (device bug).
pub fn page_zip(keys: &[(KeyId, KeyView)], screen_font: &serde_json::Value) -> Vec<u8> {
    use serde_json::json;
    let mut manifest = serde_json::Map::new();
    // Every slot gets an entry, else the previous page's icon may stay on keys this page leaves empty.
    for i in 0..13u8 {
        let id = KeyId { col: i % 5, row: i / 5 };
        manifest.insert(id.to_string(), json!({"State": 0, "ViewParam": [{"Font": screen_font, "Text": ""}]}));
    }
    insert_keys(&mut manifest, keys, 0);
    manifest.insert(crate::key::SCREEN.to_string(),
        json!({"SmallViewMode": 1, "State": 0, "ViewParam": [{"Font": screen_font, "Text": ""}]}));
    safe_zip(keys, &manifest, 0)
}

/// Partial update (0x000d): only the given keys, nothing else touched (capture: out_partial_update).
/// Icons get a fresh name every time, like Ulanzi does: the device drops an update whose icon name it already has.
pub fn update_zip(keys: &[(KeyId, KeyView)]) -> Vec<u8> {
    static SENT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let salt = SENT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut manifest = serde_json::Map::new();
    insert_keys(&mut manifest, keys, salt);
    safe_zip(keys, &manifest, salt)
}

fn insert_keys(manifest: &mut serde_json::Map<String, serde_json::Value>, keys: &[(KeyId, KeyView)], salt: u64) {
    use serde_json::json;
    for (id, k) in keys {
        let mut view = json!({"Font": k.font, "Text": k.text});
        if let Some((ext, bytes)) = &k.icon {
            view["Icon"] = json!(icon_name(ext, bytes, salt));
        }
        manifest.insert(id.to_string(), json!({"State": 0, "ViewParam": [view]}));
    }
}

fn safe_zip(keys: &[(KeyId, KeyView)], manifest: &serde_json::Map<String, serde_json::Value>, salt: u64) -> Vec<u8> {
    let manifest = serde_json::to_vec(manifest).expect("json");
    const MAX_ATTEMPTS: u32 = 10_000;
    let mut z = Vec::new();
    for attempt in 0..MAX_ATTEMPTS {
        z = build_zip(keys, &manifest, attempt, salt);
        if (REPORT - HEAD..z.len()).step_by(REPORT).all(|i| z[i] != 0x00 && z[i] != 0x7c) {
            return z;
        }
    }
    tracing::warn!("page ZIP ({} bytes): no safe layout after {MAX_ATTEMPTS} tries, sending anyway", z.len());
    z
}

fn build_zip(keys: &[(KeyId, KeyView)], manifest: &[u8], attempt: u32, salt: u64) -> Vec<u8> {
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).compression_level(Some(1));
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    if attempt > 0 {
        // Stored (uncompressed): each attempt shifts every later byte by exactly one.
        w.start_file("dummy.txt", opts.compression_method(zip::CompressionMethod::Stored).compression_level(None)).unwrap();
        w.write_all(&b"x".repeat(attempt as usize)).unwrap();
    }
    w.add_directory("Images/", opts).unwrap();
    let mut written = std::collections::HashSet::new();
    for (_, k) in keys {
        if let Some((ext, bytes)) = &k.icon {
            let name = icon_name(ext, bytes, salt);
            if written.insert(name.clone()) {
                // Same icon on two keys: one file, the zip rejects duplicate names.
                w.start_file(name, opts).unwrap();
                w.write_all(bytes).unwrap();
            }
        }
    }
    w.start_file("manifest.json", opts).unwrap();
    w.write_all(manifest).unwrap();
    w.finish().unwrap().into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Read;

    fn fixture(name: &str) -> Vec<Vec<u8>> {
        let s = std::fs::read_to_string(format!("tests/fixtures/capture/{name}.hex")).unwrap();
        s.split_whitespace().map(|l| (0..l.len()).step_by(2).map(|i| u8::from_str_radix(&l[i..i + 2], 16).unwrap()).collect()).collect()
    }

    #[test]
    fn packets_match_capture() {
        assert_eq!(packet(CMD_HANDSHAKE, b""), fixture("out_handshake")[0]);
        assert_eq!(packet(CMD_BRIGHTNESS, b"85"), fixture("out_brightness")[0]);
        assert_eq!(packet(CMD_UNKNOWN_1A, b"0"), fixture("out_001a")[0]);
        let style = &fixture("out_label_style")[0];
        let len = u32::from_le_bytes(style[4..8].try_into().unwrap()) as usize;
        assert_eq!(packet(CMD_LABEL_STYLE, &style[8..8 + len]), *style);
    }

    #[test]
    fn small_window_matches_capture_shape() {
        let cap = &fixture("out_small_window")[0];
        let ours = packet(CMD_SMALL_WINDOW, &small_window(Default::default(), [0; 3], "12:01:15"));
        assert_eq!(&ours[..4], &cap[..4]);
        assert_eq!(String::from_utf8(small_window(Default::default(), [0; 3], "12:01:15")).unwrap(), "1|0|0|12:01:15|0|24H|");
        let stats = ClockCfg { view: ClockView::Stats, hours12: true };
        assert_eq!(String::from_utf8(small_window(stats, [9, 64, 3], "16:23:04")).unwrap(), "0|9|64|16:23:04|3|12H|");
        let bare = ClockCfg { view: ClockView::Background, hours12: false };
        assert!(small_window(bare, [0; 3], "t").starts_with(b"2|"));
    }

    /// Layout checked against a capture of Ulanzi Studio (not kept: it held personal key images):
    /// first report = header with the total length + start of the data, then plain 1024-byte chunks.
    #[test]
    fn upload_splits_like_ulanzi() {
        let data: Vec<u8> = (0..5000u32).map(|i| (i * 7 % 251) as u8).collect();
        let r = upload(CMD_SET_BUTTONS, &data);
        assert!(r.iter().all(|p| p.len() == REPORT));
        assert_eq!(&r[0][..4], &[0x7c, 0x7c, 0x00, 0x01]);
        assert_eq!(u32::from_le_bytes(r[0][4..8].try_into().unwrap()), 5000);
        let mut joined: Vec<u8> = r[0][HEAD..].to_vec();
        r[1..].iter().for_each(|p| joined.extend_from_slice(p));
        assert_eq!(&joined[..5000], &data[..]);
        assert_eq!(r.len(), 1 + (5000 - (REPORT - HEAD)).div_ceil(REPORT));
    }

    #[test]
    fn parse_keys_and_screen() {
        assert_eq!(parse(&fixture("in_key_2_2_down")[0]), Some(Incoming::Key(DeckEvent::KeyDown(KeyId { col: 2, row: 2 }))));
        assert_eq!(parse(&fixture("in_key_2_2_up")[0]), Some(Incoming::Key(DeckEvent::KeyUp(KeyId { col: 2, row: 2 }))));
        assert_eq!(parse(&fixture("in_screen_down")[0]), Some(Incoming::Screen));
        assert_eq!(parse(&fixture("in_screen_up")[0]), None, "release of the clock is not a second press");
        match parse(&fixture("in_device_info")[0]) {
            Some(Incoming::DeviceInfo(s)) => assert!(s.contains("\"DeviceType\": \"D200\"")),
            other => panic!("{other:?}"),
        }
        assert_eq!(parse(&[0u8; 1024]), None);
    }

    #[test]
    fn page_zip_is_valid_and_safe() {
        let font = json!({"Align": "top", "Size": 10});
        let keys = vec![
            (KeyId { col: 0, row: 0 }, KeyView { text: "Apps".into(), font: font.clone(), icon: Some(("png".into(), vec![0x89, b'P', b'N', b'G', 1, 2, 3])) }),
            (KeyId { col: 1, row: 0 }, KeyView { text: "Leer".into(), font: font.clone(), icon: None }),
        ];
        let z = page_zip(&keys, &json!({"Align": "bottom"}));
        for i in (1016..z.len()).step_by(1024) {
            assert!(z[i] != 0x00 && z[i] != 0x7c, "bad byte at {i}");
        }
        let mut a = zip::ZipArchive::new(std::io::Cursor::new(z)).unwrap();
        let mut m = String::new();
        a.by_name("manifest.json").unwrap().read_to_string(&mut m).unwrap();
        let m: serde_json::Value = serde_json::from_str(&m).unwrap();
        let icon = m["0_0"]["ViewParam"][0]["Icon"].as_str().unwrap().to_string();
        assert!(icon.starts_with("Images/") && icon.ends_with(".png"), "{icon}");
        assert_eq!(m["0_0"]["ViewParam"][0]["Text"], "Apps");
        assert_eq!(m["0_0"]["ViewParam"][0]["Font"]["Align"], "top");
        assert!(m["1_0"]["ViewParam"][0].get("Icon").is_none());
        assert_eq!(m["3_2"]["SmallViewMode"], 1);
        assert_eq!(a.by_name(&icon).unwrap().size(), 7);
    }

    #[test]
    fn each_reroll_shifts_layout_by_one_byte() {
        let keys = vec![(KeyId { col: 0, row: 0 }, KeyView { text: "a".into(), font: json!({}), icon: Some(("png".into(), vec![1; 5000])) })];
        let m = b"{}";
        for a in 1..20 {
            assert_eq!(build_zip(&keys, m, a + 1, 0).len(), build_zip(&keys, m, a, 0).len() + 1, "attempt {a}");
        }
    }

    #[test]
    fn icon_names_follow_content_not_slot() {
        // The device caches icons by file name: same slot on another page must get another name.
        let page = |bytes: Vec<u8>| {
            let k = vec![(KeyId { col: 0, row: 0 }, KeyView { text: String::new(), font: json!({}), icon: Some(("png".into(), bytes)) })];
            let mut a = zip::ZipArchive::new(std::io::Cursor::new(page_zip(&k, &json!({})))).unwrap();
            let mut m = String::new();
            a.by_name("manifest.json").unwrap().read_to_string(&mut m).unwrap();
            let m: serde_json::Value = serde_json::from_str(&m).unwrap();
            let name = m["0_0"]["ViewParam"][0]["Icon"].as_str().unwrap().to_string();
            assert!(a.by_name(&name).is_ok(), "{name} missing in zip");
            name
        };
        assert_ne!(page(vec![1, 2, 3]), page(vec![4, 5, 6]));
        assert_eq!(page(vec![1, 2, 3]), page(vec![1, 2, 3]));
    }

    #[test]
    fn update_gives_known_icons_a_fresh_name() {
        // The device dropped a partial update whose icon name it already had (active-scene marker).
        let k = vec![(KeyId { col: 0, row: 1 }, KeyView { text: "a".into(), font: json!({}), icon: Some(("png".into(), vec![9; 50])) })];
        let name = |z: Vec<u8>| {
            let mut a = zip::ZipArchive::new(std::io::Cursor::new(z)).unwrap();
            let mut m = String::new();
            a.by_name("manifest.json").unwrap().read_to_string(&mut m).unwrap();
            let m: serde_json::Value = serde_json::from_str(&m).unwrap();
            let n = m["0_1"]["ViewParam"][0]["Icon"].as_str().unwrap().to_string();
            assert!(a.by_name(&n).is_ok());
            n
        };
        let first = name(update_zip(&k));
        assert_ne!(first, name(update_zip(&k)));
        assert_ne!(first, name(page_zip(&k, &json!({}))));
    }

    #[test]
    fn update_zip_only_given_keys() {
        let keys = vec![(KeyId { col: 0, row: 1 }, KeyView { text: "VRAM".into(), font: json!({}), icon: Some(("svg".into(), b"<svg/>".to_vec())) })];
        let mut a = zip::ZipArchive::new(std::io::Cursor::new(update_zip(&keys))).unwrap();
        let mut m = String::new();
        a.by_name("manifest.json").unwrap().read_to_string(&mut m).unwrap();
        let m: serde_json::Value = serde_json::from_str(&m).unwrap();
        assert_eq!(m.as_object().unwrap().keys().collect::<Vec<_>>(), ["0_1"]);
        let icon = m["0_1"]["ViewParam"][0]["Icon"].as_str().unwrap().to_string();
        assert!(a.by_name(&icon).is_ok());
    }

    #[test]
    fn partial_header_matches_capture() {
        let keys = vec![(KeyId { col: 0, row: 1 }, KeyView { text: "x".into(), font: json!({}), icon: None })];
        assert_eq!(upload(CMD_UPDATE_BUTTONS, &update_zip(&keys))[0][..4], fixture("out_partial_update")[0][..4]);
    }

    #[test]
    fn empty_slots_are_cleared() {
        let keys = vec![(KeyId { col: 0, row: 0 }, KeyView { text: "Apps".into(), font: json!({}), icon: None })];
        let z = page_zip(&keys, &json!({}));
        let mut a = zip::ZipArchive::new(std::io::Cursor::new(z)).unwrap();
        let mut m = String::new();
        a.by_name("manifest.json").unwrap().read_to_string(&mut m).unwrap();
        let m: serde_json::Value = serde_json::from_str(&m).unwrap();
        assert_eq!(m.as_object().unwrap().len(), 14, "13 keys + screen");
        assert_eq!(m["2_2"]["ViewParam"][0]["Text"], "");
        assert!(m["2_2"]["ViewParam"][0].get("Icon").is_none());
    }

    #[test]
    fn page_zip_rerolls_on_bad_byte() {
        // Large incompressible icon makes continuation reports likely to hit 0x00/0x7c at least once.
        let mut x: u32 = 1;
        let noise: Vec<u8> = (0..60_000).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; (x & 0xff) as u8 }).collect();
        let keys = vec![(KeyId { col: 0, row: 0 }, KeyView { text: String::new(), font: json!({}), icon: Some(("png".into(), noise)) })];
        let z = page_zip(&keys, &json!({}));
        for i in (1016..z.len()).step_by(1024) {
            assert!(z[i] != 0x00 && z[i] != 0x7c, "bad byte at {i}");
        }
    }
}
