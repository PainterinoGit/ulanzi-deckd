//! Every action deckd can run, described as data: the editor draws its settings form from this.
//! Plugins (later) add entries of the same shape.

use serde::Serialize;
use serde_json::{Value, json};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Text {
    pub en: &'static str,
    pub de: &'static str,
}

#[derive(Debug, Serialize)]
pub struct Opt {
    pub value: &'static str,
    pub label: Text,
}

#[derive(Debug, Serialize)]
pub struct Field {
    /// Name in the key's `param`.
    pub key: &'static str,
    pub label: Text,
    /// text, url, program, sound, hotkey, choice, list or number: how the editor asks for it.
    #[serde(rename = "type")]
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Opt>,
    /// For "list": which running program offers the values.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list: Option<&'static str>,
    /// Further params copied from the chosen list item ("<param>": "<item property>").
    #[serde(skip_serializing_if = "Value::is_null")]
    pub also: Value,
}

#[derive(Debug, Serialize)]
pub struct Action {
    pub id: &'static str,
    pub group: &'static str,
    pub name: Text,
    /// Icons per key: one per state (mute off/on ...).
    pub states: u8,
    pub fields: Vec<Field>,
    /// `param` of a new key.
    pub defaults: Value,
    /// A complete `param`, as proof that the action runs.
    pub example: Value,
    /// Shows a live value and does nothing on press.
    pub display: bool,
}

fn t(en: &'static str, de: &'static str) -> Text {
    Text { en, de }
}

fn field(key: &'static str, en: &'static str, de: &'static str, kind: &'static str) -> Field {
    Field { key, label: t(en, de), kind, options: vec![], list: None, also: Value::Null }
}

fn choice(key: &'static str, en: &'static str, de: &'static str, options: &[(&'static str, &'static str, &'static str)]) -> Field {
    let options = options.iter().map(|&(value, en, de)| Opt { value, label: t(en, de) }).collect();
    Field { options, ..field(key, en, de, "choice") }
}

fn list(key: &'static str, en: &'static str, de: &'static str, list: &'static str, also: Value) -> Field {
    Field { list: Some(list), also, ..field(key, en, de, "list") }
}

fn action(id: &'static str, group: &'static str, en: &'static str, de: &'static str) -> Action {
    Action { id, group, name: t(en, de), states: 1, fields: vec![], defaults: json!({}), example: json!({}), display: false }
}

impl Action {
    fn states(self, states: u8) -> Self {
        Action { states, ..self }
    }

    /// Settings: the form, the values of a new key and a complete example.
    fn with(self, fields: Vec<Field>, defaults: Value, example: Value) -> Self {
        Action { fields, defaults, example, ..self }
    }
}

pub fn catalog() -> &'static [Action] {
    static ALL: OnceLock<Vec<Action>> = OnceLock::new();
    ALL.get_or_init(build)
}

fn build() -> Vec<Action> {
    let path = |kind, en, de, example: &str| (vec![field("Path", en, de, kind)], json!({"Path": ""}), json!({"Path": example}));
    let with = |a: Action, (f, d, e): (Vec<Field>, Value, Value)| a.with(f, d, e);
    let mut v = vec![
        action("com.ulanzi.ulanzideck.page.folder", "pages", "Folder", "Ordner")
            .with(vec![], json!({}), json!({"ProfileUUID": "p"})),
        action("com.ulanzi.ulanzideck.page.back", "pages", "Back", "Zurück"),
        with(action("com.ulanzi.ulanzideck.system.open", "system", "Open program or file", "Programm oder Datei öffnen"),
            path("program", "Program or file", "Programm oder Datei", "notepad")),
        action("com.ulanzi.ulanzideck.system.website", "system", "Open website", "Webseite öffnen")
            .with(vec![field("Url", "Address", "Adresse", "url")], json!({"Url": ""}), json!({"Url": "https://example.org"})),
        action("com.ulanzi.ulanzideck.system.hotkey", "system", "Hotkey", "Tastenkombination")
            .with(vec![field("Hotkey", "Keys", "Tasten", "hotkey")], json!({"Hotkey": ""}), json!({"Hotkey": "Win+Shift+S"})),
        action("com.ulanzi.ulanzideck.system.multimedia", "system", "Media key", "Medientaste").with(
            vec![choice("Hotkey", "Function", "Funktion", &[
                ("Play_Pause", "Play / pause", "Wiedergabe / Pause"),
                ("Next_Track", "Next track", "Nächster Titel"),
                ("Prev_Track", "Previous track", "Voriger Titel"),
                ("Volumn_Up", "Louder", "Lauter"),
                ("Volumn_Down", "Quieter", "Leiser"),
                ("Volumn_Mute", "Mute", "Stumm"),
            ])],
            json!({"Hotkey": "Play_Pause"}),
            json!({"Hotkey": "Play_Pause"}),
        ),
        with(action("com.ulanzi.ulanzideck.sound.play", "sound", "Play sound", "Sound abspielen"),
            path("sound", "Sound file", "Sounddatei", "x.mp3")),
        action("com.ulanzi.ulanzideck.sound.stop", "sound", "Stop sounds", "Sounds stoppen"),
        action("com.ulanzi.ulanzistudio.audioswitcher.switchaudio", "audio", "Switch audio output", "Audioausgang wechseln").with(
            vec![list("primaryDeviceId", "Output", "Ausgang", "audio.outputs", json!({"primaryDeviceName": "label"}))],
            json!({"deviceAType": "", "deviceBType": "", "deviceType": "headphones", "flow": "render", "mode": "set",
                   "primaryDeviceId": "", "primaryDeviceName": ""}),
            json!({"primaryDeviceId": "{0.0.0.00000000}.{x}"}),
        ),
        action("com.ulanzi.ulanzistudio.sysmon.mute", "audio", "Mute sound", "Ton stumm"),
        action("com.ulanzi.ulanzideck.obsstudio.scene", "obs", "Scene", "Szene").with(
            vec![
                list("name", "Scene", "Szene", "obs.scenes", Value::Null),
                choice("target", "In studio mode", "Im Studiomodus", &[("program", "Program", "Programm"), ("preview", "Preview", "Vorschau")]),
            ],
            json!({"name": "", "target": "preview"}),
            json!({"name": "Intro", "target": "preview"}),
        ),
        action("com.ulanzi.ulanzideck.obsstudio.stream", "obs", "Start / stop stream", "Stream starten / stoppen").states(2),
        action("com.ulanzi.ulanzideck.obsstudio.record", "obs", "Start / stop recording", "Aufnahme starten / stoppen").states(2),
        action("com.ulanzi.ulanzideck.obsstudio.recordpause", "obs", "Pause recording", "Aufnahme pausieren").states(2),
        action("com.ulanzi.ulanzideck.obsstudio.replaybuffersave", "obs", "Save replay (clip)", "Replay speichern (Clip)").states(2),
        action("com.ulanzi.ulanzideck.obsstudio.addchapter", "obs", "Add chapter", "Kapitel setzen"),
        action("com.ulanzi.ulanzideck.obsstudio.audiomixer", "obs", "Mute source", "Quelle stumm").with(
            vec![list("sourceuuid", "Source", "Quelle", "obs.inputs", json!({"sourcename": "label"}))],
            json!({"mode": 0, "type": 2, "step": 2, "volume": 0, "sourcename": "", "sourceuuid": ""}),
            json!({"type": 2, "sourcename": "Mic", "sourceuuid": "u"}),
        ),
    ];
    for (id, en, de, states) in [
        ("com.buzs.ulanzideck.discord.mute", "Mute microphone", "Mikrofon stumm", 2),
        ("com.buzs.ulanzideck.discord.deafen", "Deafen", "Taub schalten", 2),
        ("com.buzs.ulanzideck.discord.pushtotalk", "Push to talk", "Push-to-Talk", 2),
        ("com.buzs.ulanzideck.discord.togglepushtotalk", "Voice activity / push to talk", "Sprachaktivierung / Push-to-Talk", 2),
        ("com.buzs.ulanzideck.discord.togglevideo", "Camera", "Kamera", 2),
        ("com.buzs.ulanzideck.discord.togglescreenshare", "Screen share", "Bildschirm teilen", 2),
        ("com.buzs.ulanzideck.discord.notification", "Open last mention", "Letzte Erwähnung öffnen", 2),
    ] {
        v.push(action(id, "discord", en, de).states(states));
    }
    v.push(action("com.buzs.ulanzideck.discord.volumecontrol", "discord", "Volume", "Lautstärke").with(
        vec![
            choice("device", "Which", "Was", &[("output", "Output", "Ausgabe"), ("input", "Input", "Eingabe")]),
            choice("mode", "Mode", "Art", &[("adjust", "Change by a step", "Schrittweise ändern"), ("set", "Set to a value", "Festen Wert setzen")]),
            field("volumeRangeAdjust", "Step (negative = quieter)", "Schritt (negativ = leiser)", "number"),
            field("volumeRangeSet", "Value", "Wert", "number"),
        ],
        // Without "mode" the key steps through fixed values, as an Ulanzi key that was never set up.
        json!({"device": "output"}),
        json!({"device": "output", "mode": "adjust", "volumeRangeAdjust": 5, "volumeRangeSet": 100}),
    ));
    v.push(action("com.buzs.ulanzideck.discord.setaudiodevice", "discord", "Audio device", "Audiogerät").with(
        vec![
            choice("mode", "Change", "Wechseln", &[("both", "Input and output", "Eingabe und Ausgabe"), ("output", "Output", "Ausgabe"), ("input", "Input", "Eingabe")]),
            list("outputDeviceId", "Output", "Ausgabe", "discord.outputs", Value::Null),
            list("inputDeviceId", "Input", "Eingabe", "discord.inputs", Value::Null),
        ],
        json!({"mode": "output", "outputDeviceId": "", "inputDeviceId": ""}),
        json!({"mode": "both", "outputDeviceId": "o", "inputDeviceId": "i"}),
    ));
    v.push(action("com.buzs.ulanzideck.discord.serverstats", "discord", "Server voice count", "Leute im Sprachkanal").with(
        vec![field("guildId", "Server ID (empty = your current one)", "Server-ID (leer = aktueller)", "text")],
        json!({"guildId": ""}),
        json!({"guildId": ""}),
    ));
    for (id, en, de) in [
        ("com.ulanzi.ulanzistudio.sysmon.cpu", "CPU load", "CPU-Last"),
        ("com.ulanzi.ulanzistudio.sysmon.ram", "RAM", "Arbeitsspeicher"),
        ("com.ulanzi.ulanzistudio.sysmon.gpu", "GPU load", "GPU-Last"),
        ("com.ulanzi.ulanzistudio.sysmon.gputemp", "GPU temperature", "GPU-Temperatur"),
        ("com.ulanzi.ulanzistudio.sysmon.vram", "Video memory", "Grafikspeicher"),
        ("com.ulanzi.ulanzistudio.sysmon.netdown", "Download", "Download"),
        ("com.ulanzi.ulanzistudio.sysmon.netup", "Upload", "Upload"),
    ] {
        v.push(Action { display: true, ..action(id, "monitor", en, de) });
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::{self, Os, Outcome};

    /// Accepts everything: only "deckd does not know this key" may end in Ignored.
    struct Yes;
    impl Os for Yes {
        fn shell_open(&mut self, _: &str) -> anyhow::Result<()> { Ok(()) }
        fn send_combo(&mut self, _: &[u16]) -> anyhow::Result<()> { Ok(()) }
        fn sound_toggle(&mut self, _: &str) -> anyhow::Result<()> { Ok(()) }
        fn set_default_render(&mut self, _: &str) -> anyhow::Result<()> { Ok(()) }
        fn toggle_mute(&mut self) -> anyhow::Result<bool> { Ok(true) }
        fn is_muted(&mut self) -> anyhow::Result<bool> { Ok(true) }
        fn obs(&mut self, _: &str, _: serde_json::Value) -> anyhow::Result<()> { Ok(()) }
    }

    fn run(id: &str, param: &serde_json::Value) -> Outcome {
        let key = crate::profile::KeyDef { action: id.into(), param: param.clone(), title: "t".into(), font: Default::default(), icons: vec![] };
        let mut nav = crate::nav::Navigator::new("start");
        nav.open("sub");
        actions::press(&key, &mut nav, &mut Yes, &|_| true)
    }

    #[test]
    fn every_fixture_action_is_listed() {
        let p = crate::profile::ulanzi::load_active(std::path::Path::new("tests/fixtures/ulanzi")).unwrap();
        for k in p.pages.values().flat_map(|pg| pg.keys.values()) {
            assert!(catalog().iter().any(|a| a.id == k.action), "{} missing", k.action);
        }
    }

    #[test]
    fn every_listed_action_runs() {
        for a in catalog().iter().filter(|a| !a.display) {
            assert_ne!(run(a.id, &a.example), Outcome::Ignored, "{}", a.id);
        }
    }

    #[test]
    fn display_entries_are_the_metrics() {
        let shown: Vec<&str> = catalog().iter().filter(|a| a.display).map(|a| a.id.rsplit('.').next().unwrap()).collect();
        assert_eq!(shown, ["cpu", "ram", "gpu", "gputemp", "vram", "netdown", "netup"]);
        for m in shown {
            assert!(crate::sysmon::view::metric_info(m).is_some(), "{m}");
        }
    }

    #[test]
    fn fields_are_complete() {
        let mut ids = std::collections::HashSet::new();
        for a in catalog() {
            assert!(ids.insert(a.id), "{} twice", a.id);
            assert!(!a.name.en.is_empty() && !a.name.de.is_empty() && a.states >= 1, "{}", a.id);
            for f in &a.fields {
                assert!(a.example.get(f.key).is_some(), "{}: no example for {}", a.id, f.key);
                assert_eq!(f.kind == "choice", !f.options.is_empty(), "{} {}", a.id, f.key);
                assert_eq!(f.kind == "list", f.list.is_some(), "{} {}", a.id, f.key);
            }
        }
        let json = serde_json::to_value(catalog()).unwrap();
        let scene = json.as_array().unwrap().iter().find(|a| a["id"] == "com.ulanzi.ulanzideck.obsstudio.scene").unwrap();
        assert_eq!((&scene["fields"][0]["type"], &scene["fields"][0]["list"]), (&serde_json::json!("list"), &serde_json::json!("obs.scenes")));
    }
}
