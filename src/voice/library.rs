//! The user's own mods: `mods.json`, read with limits, kept for the whole process.
use super::blocks::Block;
use serde::Serialize;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, RwLock};
use std::time::SystemTime;

pub const MAX_MODS: usize = 32;
pub const MAX_BLOCKS: usize = 6;
pub const MAX_NAME: usize = 30;
const MAX_FILE: usize = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CustomMod {
    pub id: String,
    pub name: String,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Library {
    pub mods: Vec<CustomMod>,
    /// What was left out of the file, in German, without the user's names.
    pub skipped: Vec<String>,
}

/// "Größe & Ärger" → "groesse-aerger"
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        match c {
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'ß' => out.push_str("ss"),
            c if c.is_ascii_alphanumeric() => out.push(c),
            _ if !out.is_empty() && !out.ends_with('-') => out.push('-'),
            _ => {}
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() { "mod".into() } else { out.chars().take(30).collect() }
}

/// An id as written by deckd: `custom.` and lower-case letters, digits and dashes.
fn valid_id(id: &str) -> bool {
    id.strip_prefix("custom.").is_some_and(|rest| !rest.is_empty() && rest.len() <= 40 && rest.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
}

fn unique_id(name: &str, given: &str, taken: &[String]) -> String {
    if valid_id(given) && !taken.iter().any(|t| t == given) {
        return given.to_string();
    }
    let base = format!("custom.{}", slug(name));
    (1..).map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") }).find(|id| !taken.contains(id)).unwrap_or(base)
}

/// The file's text as a library; whatever is wrong with one mod leaves out that mod only.
pub fn parse(text: &str) -> Library {
    let mut lib = Library::default();
    if text.len() > MAX_FILE {
        lib.skipped.push("Die Datei mods.json ist zu groß und wurde nicht gelesen.".into());
        return lib;
    }
    let Ok(file) = serde_json::from_str::<Value>(text) else {
        lib.skipped.push("Die Datei mods.json ist keine gültige JSON-Datei und wurde nicht gelesen.".into());
        return lib;
    };
    let Some(list) = file["mods"].as_array() else {
        lib.skipped.push("In mods.json fehlt die Liste „mods“.".into());
        return lib;
    };
    if list.len() > MAX_MODS {
        lib.skipped.push(format!("Es sind höchstens {MAX_MODS} Mods möglich: der Rest wurde ignoriert."));
    }
    let mut taken: Vec<String> = Vec::new();
    for entry in list.iter().take(MAX_MODS) {
        let name = entry["name"].as_str().map(str::trim).unwrap_or_default();
        let reason = if name.is_empty() || name.chars().count() > MAX_NAME {
            Some("Name fehlt oder ist zu lang")
        } else if entry["blocks"].as_array().is_none_or(|b| b.len() > MAX_BLOCKS) {
            Some("mehr als 6 Bausteine oder keine Liste")
        } else {
            None
        };
        let blocks: Option<Vec<Block>> = entry["blocks"].as_array().filter(|_| reason.is_none())
            .and_then(|b| b.iter().map(|b| serde_json::from_value::<Block>(b.clone()).ok().map(Block::clamped)).collect());
        match (reason, blocks) {
            (None, Some(blocks)) => {
                let id = unique_id(name, entry["id"].as_str().unwrap_or_default(), &taken);
                taken.push(id.clone());
                lib.mods.push(CustomMod { id, name: name.into(), blocks });
            }
            (reason, _) => lib.skipped.push(format!("Ein Mod wurde übersprungen: {}.", reason.unwrap_or("unbekannter oder fehlerhafter Baustein"))),
        }
    }
    lib
}

/// The text of `mods.json`.
pub fn render(mods: &[CustomMod]) -> String {
    serde_json::to_string_pretty(&json!({"version": 1, "mods": mods})).unwrap_or_default()
}

fn template(name: &str, blocks: Vec<Block>) -> CustomMod {
    CustomMod { id: format!("template.{}", slug(name)), name: name.into(), blocks }
}

/// Ready-made mods to copy from; they are on no key until the user copies one.
pub fn templates() -> Vec<CustomMod> {
    use super::blocks::FilterKind::{Band, Low};
    let _ = Low;
    vec![
        template("Tiefe Stimme", vec![Block::Pitch { semitones: -5.0, character: 0.85 }]),
        template("Riese", vec![Block::Pitch { semitones: -9.0, character: 0.8 }, Block::Reverb { size: 0.8, mix: 0.15 }]),
        template("Funkgerät", vec![Block::Filter { kind: Band, freq: 1500.0 }, Block::Drive { amount: 3.0 }]),
        template("Telefon", vec![Block::Filter { kind: Band, freq: 1800.0 }, Block::Drive { amount: 2.0 }]),
        template("Kobold", vec![Block::Pitch { semitones: 6.0, character: 1.25 }, Block::Echo { time: 0.08, repeats: 0.3 }]),
        template("Höhle", vec![Block::Reverb { size: 2.5, mix: 0.5 }]),
        template("Roboter-Chor", vec![Block::Robot, Block::Echo { time: 0.03, repeats: 0.5 }, Block::Wobble { speed: 6.0, depth: 0.001 }]),
        template("Zitterstimme", vec![Block::Wobble { speed: 6.0, depth: 0.002 }]),
    ]
}

static LIBRARY: LazyLock<RwLock<Arc<Library>>> = LazyLock::new(Default::default);
static GENERATION: AtomicU64 = AtomicU64::new(0);
/// The file's modification time when it was last read or written here.
static STAMP: Mutex<Option<SystemTime>> = Mutex::new(None);

pub fn get() -> Arc<Library> {
    LIBRARY.read().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn set(lib: Library) {
    *LIBRARY.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(lib);
    GENERATION.fetch_add(1, Ordering::SeqCst);
}

/// Counts every `set`: indices of own mods mean something else after one.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::SeqCst)
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn stamp(path: &Path) {
    *STAMP.lock().unwrap_or_else(|e| e.into_inner()) = modified(path);
}

/// Reads the file (none: no own mods). Only the counts reach the log.
pub fn load(path: &Path) {
    let lib = match std::fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(_) => Library::default(),
    };
    if !lib.mods.is_empty() || !lib.skipped.is_empty() {
        tracing::info!("voice changer: {} own mods, {} left out", lib.mods.len(), lib.skipped.len());
    }
    stamp(path);
    set(lib);
}

/// The file changed since it was last read or written here (a hand edit).
pub fn stale(path: &Path) -> bool {
    modified(path) != *STAMP.lock().unwrap_or_else(|e| e.into_inner())
}

/// Writes the mods (ids are made where missing) and makes them the current ones.
pub fn save(path: &Path, mods: &[CustomMod]) -> anyhow::Result<()> {
    let lib = parse(&render(mods));
    anyhow::ensure!(lib.skipped.is_empty() && lib.mods.len() == mods.len(), "die Mods sind nicht gültig");
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, render(&lib.mods))?;
    std::fs::rename(&tmp, path)?;
    stamp(path);
    set(lib);
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::voice::blocks::Block;
    use crate::voice::dsp::tests::{run, sine, RATE};
    use crate::voice::engine::Shared;
    use crate::voice::{Cmd, Mod};

    static SERIAL: Mutex<()> = Mutex::new(());

    /// The library is one per process: tests that set it take turns.
    pub fn serial() -> std::sync::MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn mod_of(name: &str, blocks: Vec<Block>) -> CustomMod {
        CustomMod { id: String::new(), name: name.into(), blocks }
    }

    #[test]
    fn parse_keeps_good_mods_and_reports_the_rest() {
        let long = "x".repeat(31);
        let text = format!(r#"{{"version":1,"mods":[
            {{"name":"Gut","blocks":[{{"type":"robot"}}]}},
            {{"name":"Geheimname","blocks":[{{"type":"nope"}}]}},
            {{"name":"Viele","blocks":[{}]}},
            {{"name":"{long}","blocks":[]}}]}}"#, vec![r#"{"type":"robot"}"#; 7].join(","));
        let lib = parse(&text);
        assert_eq!(lib.mods.len(), 1);
        assert_eq!(lib.mods[0].name, "Gut");
        assert_eq!(lib.skipped.len(), 3, "{:?}", lib.skipped);
        assert!(lib.skipped.iter().all(|s| !s.contains("Geheimname") && !s.contains("Viele") && !s.contains(&long)), "{:?}", lib.skipped);
    }

    #[test]
    fn invalid_json_gives_an_empty_library() {
        for text in ["", "not json", r#"{"mods": 5}"#, r#"[1,2]"#] {
            let lib = parse(text);
            assert!(lib.mods.is_empty() && !lib.skipped.is_empty() || text.is_empty(), "{text:?}");
        }
    }

    #[test]
    fn more_than_32_mods_keeps_32() {
        let one = r#"{"name":"A","blocks":[]}"#;
        let text = format!(r#"{{"mods":[{}]}}"#, vec![one; 40].join(","));
        let lib = parse(&text);
        assert_eq!(lib.mods.len(), 32);
        assert_eq!(lib.skipped.len(), 1);
    }

    #[test]
    fn same_names_get_unique_stable_ids() {
        let lib = parse(r#"{"mods":[{"name":"Tief","blocks":[]},{"name":"Tief","blocks":[]},{"name":"Größe & Ärger","blocks":[]}]}"#);
        let ids: Vec<&str> = lib.mods.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["custom.tief", "custom.tief-2", "custom.groesse-aerger"]);
        let again = parse(&render(&lib.mods));
        assert_eq!(again.mods, lib.mods);
        let mut shorter = lib.mods.clone();
        shorter.remove(0);
        assert_eq!(parse(&render(&shorter)).mods[0].id, "custom.tief-2", "ids stay when another mod goes");
    }

    #[test]
    fn render_is_read_back_unchanged() {
        let mods = vec![CustomMod { id: "custom.a".into(), name: "Ä".into(), blocks: vec![Block::Pitch { semitones: -3.0, character: 0.9 }, Block::Robot] }];
        assert_eq!(parse(&render(&mods)).mods, mods);
        assert!(render(&mods).contains(r#""version": 1"#));
    }

    #[test]
    fn values_out_of_range_are_clamped_on_reading() {
        let lib = parse(r#"{"mods":[{"name":"E","blocks":[{"type":"echo","time":1000,"repeats":9}]}]}"#);
        assert_eq!(lib.mods[0].blocks, [Block::Echo { time: 0.8, repeats: 0.8 }]);
    }

    #[test]
    fn templates_build_and_have_unique_ids() {
        let t = templates();
        assert_eq!(t.len(), 8);
        let mut ids: Vec<&str> = t.iter().map(|m| m.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 8);
        for m in &t {
            assert!(m.id.starts_with("template.") && m.blocks.len() <= MAX_BLOCKS, "{}", m.id);
            let mut input = crate::voice::dsp::tests::voice(2 * RATE as usize);
            crate::voice::blocks::build(&m.blocks, RATE).process(&mut input);
            assert!(input.iter().all(|x| x.is_finite()), "{}", m.id);
        }
    }

    #[test]
    fn custom_mod_can_be_selected_and_heard() {
        let _own = serial();
        set(Library { mods: vec![CustomMod { id: "custom.hoch".into(), name: "Hoch".into(), blocks: vec![Block::Pitch { semitones: 5.0, character: 1.0 }] }], skipped: vec![] });
        let shared = Shared::default();
        let m = Mod::from_id("custom.hoch").unwrap();
        assert_eq!((m, m.id().as_ref(), m.name().as_ref()), (Mod::Custom(0), "custom.hoch", "Hoch"));
        shared.send(Cmd::Toggle(m));
        assert_eq!(shared.wanted(), Some(Mod::Custom(0)));
        let input = sine(200.0, 0.3, 3 * RATE as usize);
        let out = run(crate::voice::dsp::effect(m, RATE).as_mut(), &input, 480);
        let crossings = |a: &[f32]| a.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        let (plain, shifted) = (crossings(&input[RATE as usize..]), crossings(&out[RATE as usize..]));
        assert!(shifted as f32 > plain as f32 * 1.1, "{plain} -> {shifted}");
        assert_eq!(Mod::from_id("custom.nope"), None);
    }

    #[test]
    fn a_deleted_mod_falls_back_to_the_plain_voice() {
        let _own = serial();
        set(Library::default());
        let mut chain = crate::voice::dsp::Chain::new(RATE);
        chain.set(Some(Mod::Custom(0)));
        assert!(!chain.active());
        let mut block = vec![0.1; 480];
        assert_eq!(chain.process(&mut block), None);
        assert_eq!(block, vec![0.1; 480]);
    }

    #[test]
    fn save_is_atomic_and_stale_sees_hand_edits() {
        let _own = serial();
        let dir = crate::profile::testutil::temp("mods-save");
        let path = dir.join("mods.json");
        load(&path);
        assert!(!stale(&path), "no file, none before");
        save(&path, &[mod_of("Neu", vec![Block::Robot])]).unwrap();
        assert!(!stale(&path), "what was saved here is known");
        assert_eq!(get().mods[0].id, "custom.neu");
        assert!(!dir.join("mods.json.tmp").exists());
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(&path, render(&[mod_of("Von Hand", vec![])])).unwrap();
        assert!(stale(&path));
        load(&path);
        assert!(!stale(&path));
        assert_eq!(get().mods[0].name, "Von Hand");
    }

    #[test]
    fn every_change_counts_as_a_new_generation() {
        let _own = serial();
        let before = generation();
        set(Library::default());
        assert_ne!(generation(), before);
    }
}
