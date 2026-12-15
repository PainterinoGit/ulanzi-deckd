//! Every action deckd can run, described as data: the editor draws its settings form from this.
//! Plugins (later) add entries of the same shape. Texts are German, like the whole window.

use serde::Serialize;
use serde_json::{Value, json};
use std::sync::OnceLock;

#[derive(Debug, Serialize)]
pub struct Opt {
    pub value: &'static str,
    pub label: &'static str,
}

#[derive(Debug, Serialize)]
pub struct Field {
    /// Name in the key's `param`.
    pub key: &'static str,
    pub label: &'static str,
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
pub struct Drawn {
    pub icon: String,
    pub title: String,
}

#[derive(Debug, Serialize)]
pub struct Action {
    pub id: &'static str,
    pub group: &'static str,
    pub name: &'static str,
    /// Icons per key: one per state (mute off/on ...).
    pub states: u8,
    pub fields: Vec<Field>,
    /// `param` of a new key.
    pub defaults: Value,
    /// A complete `param`, as proof that the action runs.
    pub example: Value,
    /// Shows a live value and does nothing on press.
    pub display: bool,
    /// Variants of one thing (the voice effects, the system readings) are listed once under this name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub family: Option<&'static str>,
    /// For keys deckd draws itself (their stored icon is never shown): what the deck shows, for the editor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawn: Option<Drawn>,
}

fn field(key: &'static str, label: &'static str, kind: &'static str) -> Field {
    Field { key, label, kind, options: vec![], list: None, also: Value::Null }
}

fn choice(key: &'static str, label: &'static str, options: &[(&'static str, &'static str)]) -> Field {
    let options = options.iter().map(|&(value, label)| Opt { value, label }).collect();
    Field { options, ..field(key, label, "choice") }
}

fn list(key: &'static str, label: &'static str, list: &'static str, also: Value) -> Field {
    Field { list: Some(list), also, ..field(key, label, "list") }
}

fn action(id: &'static str, group: &'static str, name: &'static str) -> Action {
    Action { id, group, name, states: 1, fields: vec![], defaults: json!({}), example: json!({}), display: false, family: None, drawn: None }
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
    ALL.get_or_init(|| build().into_iter().map(|a| Action { family: family_of(a.id), ..a }).collect())
}

/// The list shows one entry per family; the settings pick the variant.
fn family_of(id: &str) -> Option<&'static str> {
    const OBS: &str = "com.ulanzi.ulanzideck.obsstudio.";
    const DISCORD: &str = "com.buzs.ulanzideck.discord.";
    Some(match id.strip_prefix(OBS).or_else(|| id.strip_prefix(DISCORD)).unwrap_or(id) {
        "record" | "recordpause" | "replaybuffersave" | "addchapter" if id.starts_with(OBS) => "Aufnahme und Replay",
        "sceneitem" | "filter" | "audiomixer" if id.starts_with(OBS) => "OBS-Quelle",
        "pushtotalk" | "togglepushtotalk" => "Push-to-Talk",
        "togglevideo" | "togglescreenshare" => "Kamera und Bildschirm",
        _ if id.starts_with("com.deckd.voice.") => "Stimme",
        _ if id.starts_with("com.ulanzi.ulanzistudio.sysmon.") && id != "com.ulanzi.ulanzistudio.sysmon.mute" => "Messwert",
        _ => return None,
    })
}

/// A key with this action may have a double and a long press: not push-to-talk and plugins, which need
/// the press and the release themselves.
pub fn carries_extras(id: &str) -> bool {
    // A widget key uses the long press itself, to show the next widget.
    id != "com.buzs.ulanzideck.discord.pushtotalk" && !crate::widgets::is_key(id) && catalog().iter().any(|a| a.id == id)
}

/// May run on a double or long press: it does something, and it is not Claude's Allow or Deny.
pub fn extra_ok(id: &str) -> bool {
    carries_extras(id) && !matches!(id, "com.deckd.claude.allow" | "com.deckd.claude.deny")
        && catalog().iter().any(|a| a.id == id && !a.display)
}

/// The key as the deck draws it, with sample values (sound on, 42 %).
fn drawn(id: &str) -> Option<Drawn> {
    use base64::Engine;
    let font = Value::Null;
    if let Some(kind) = id.strip_prefix(crate::widgets::PREFIX) {
        // A widget looks as it does now, with no measured values yet.
        let item = crate::widgets::Item::from(serde_json::from_value::<crate::widgets::Widget>(kind.into()).ok()?);
        let view = crate::widgets::key_view(&item, crate::widgets::Now::local(), &font, &Default::default(), Default::default());
        let (format, png) = view.icon?;
        return Some(Drawn { icon: format!("data:image/{format};base64,{}", base64::engine::general_purpose::STANDARD.encode(png)), title: view.text });
    }
    let view = if id.ends_with("sysmon.mute") {
        crate::live::mute_view(false, &font)
    } else if let Some(kind) = id.strip_prefix(crate::voice::ACTION) {
        crate::live::voice_view(kind, &crate::voice::State { enabled: true, available: true, ..Default::default() }, &font)
    } else if id.starts_with(crate::claude::ACTION) {
        use crate::claude::{Request, Session, State, Usage, View};
        let usage = Some(Usage { percent: 42, minutes_left: 150 });
        let view = View {
            sessions: vec![Session { name: "deckd".into(), state: State::Working }],
            request: Some(Request { tool: "Bash".into(), detail: "npm test".into(), waiting: 1 }),
            five_hour: usage,
            seven_day: usage,
        };
        let def = crate::profile::KeyDef { action: id.into(), param: json!({}), title: String::new(), font: Value::Null, icons: vec![], double: None, long: None };
        crate::live::claude_view(&def, &view)
    } else if id.ends_with("obsstudio.audiomixer") {
        crate::live::mic_view(false, &font)
    } else {
        let metric = id.strip_prefix("com.ulanzi.ulanzistudio.sysmon.")?;
        crate::sysmon::view::metric_info(metric)?;
        crate::sysmon::view::metric_view(metric, Some(42.0), &[18.0, 25.0, 31.0, 22.0, 42.0], Some(16.0), &font)
    };
    let (_, svg) = view.icon?;
    Some(Drawn { icon: format!("data:image/svg+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(svg)), title: view.text })
}

/// One action per widget kind, in the group of the live displays. Options are flat fields of `param`.
fn widget_actions() -> Vec<Action> {
    // Winter-time offsets from UTC, as the widget takes them ("Name +offset").
    const CITIES: [(&str, &str); 25] = [("Honolulu", "-10"), ("Anchorage", "-9"), ("Los Angeles", "-8"), ("Denver", "-7"), ("Chicago", "-6"), ("New York", "-5"), ("São Paulo", "-3"), ("Reykjavik", "0"), ("London", "0"), ("Berlin", "1"), ("Paris", "1"), ("Rom", "1"), ("Athen", "2"), ("Kairo", "2"), ("Istanbul", "3"), ("Moskau", "3"), ("Dubai", "4"), ("Delhi", "5.5"), ("Bangkok", "7"), ("Singapur", "8"), ("Peking", "8"), ("Tokio", "9"), ("Seoul", "9"), ("Sydney", "10"), ("Auckland", "12")];
    static ZONES: OnceLock<Vec<(String, &'static str)>> = OnceLock::new();
    let zones = ZONES.get_or_init(|| CITIES.iter().map(|(n, o)| (format!("{n} {o}"), *n)).collect());
    let place = |key, label| {
        let mut options = vec![Opt { value: "", label: "–" }];
        options.extend(zones.iter().map(|(v, n)| Opt { value: v.as_str(), label: n }));
        Field { options, ..field(key, label, "choice") }
    };
    let kinds: [(&str, &str); 14] = [
        ("calendar", "Kalender"), ("words", "Uhr in Worten"), ("moon", "Mondphase"), ("countdown", "Countdown"), ("world", "Weltzeituhren"),
        ("system", "Auslastung"), ("timer", "Timer"), ("stopwatch", "Stoppuhr"), ("counter", "Zähler"), ("battery", "Akku"),
        ("volume", "Lautstärke"), ("latency", "Ping"), ("top", "Top-Programme"), ("playing", "Läuft gerade"),
    ];
    kinds.iter().map(|&(kind, name)| {
        let id: &'static str = Box::leak(format!("{}{kind}", crate::widgets::PREFIX).into_boxed_str());
        let a = Action { display: true, ..action(id, "monitor", name) };
        match kind {
            "countdown" => a.with(vec![field("target", "Ziel (JJJJ-MM-TT HH:MM)", "text")], json!({"target": ""}), json!({"target": "2030-01-01 00:00"})),
            "timer" => a.with(vec![field("minutes", "Dauer in Minuten (Druck startet und stoppt, nochmal Druck setzt zurück)", "number")], json!({"minutes": 5}), json!({"minutes": 5})),
            "world" => a.with(vec![place("zone1", "Ort 1"), place("zone2", "Ort 2"), place("zone3", "Ort 3")],
                json!({"zone1": "Berlin 1", "zone2": "", "zone3": ""}), json!({"zone1": "Berlin 1", "zone2": "Tokio 9", "zone3": ""})),
            "battery" => a.with(vec![list("device", "Akku von (leer = dieser PC)", "batteries", Value::Null)], json!({"device": ""}), json!({"device": ""})),
            _ => a,
        }
    }).collect()
}

fn build() -> Vec<Action> {
    let path = |kind, label, example: &str| (vec![field("Path", label, kind)], json!({"Path": ""}), json!({"Path": example}));
    let with = |a: Action, (f, d, e): (Vec<Field>, Value, Value)| a.with(f, d, e);
    let mut v = vec![
        action("com.ulanzi.ulanzideck.page.folder", "pages", "Ordner").with(vec![], json!({}), json!({"ProfileUUID": "p"})),
        action("com.ulanzi.ulanzideck.page.back", "pages", "Zurück"),
        with(action("com.ulanzi.ulanzideck.system.open", "system", "Programm oder Datei öffnen"),
            path("program", "Programm oder Datei", "notepad")),
        action("com.ulanzi.ulanzideck.system.website", "system", "Webseite öffnen")
            .with(vec![field("Url", "Adresse", "url")], json!({"Url": ""}), json!({"Url": "https://example.org"})),
        action(crate::sequence::ACTION, "system", "Aktionsfolge").with(
            vec![
                choice("Mode", "Ablauf", &[("all", "Alle nacheinander"), ("random", "Eine zufällige"), ("toggle", "Abwechselnd (je Druck eine)")]),
                field("Steps", "Schritte", "steps"),
            ],
            json!({"Mode": "all", "Steps": []}),
            json!({"Mode": "all", "Steps": [{"action": "com.ulanzi.ulanzideck.system.website", "param": {"Url": "https://example.org"}, "wait": 0}]}),
        ),
        action(crate::http_key::ACTION, "system", "Web-Anfrage").with(
            vec![
                choice("Method", "Methode", &[("GET", "GET"), ("POST", "POST"), ("PUT", "PUT"), ("PATCH", "PATCH"), ("DELETE", "DELETE")]),
                field("Url", "Adresse", "url"),
                field("Body", "Inhalt", "text"),
                field("Secret", "Header (Name: Wert, je Zeile)", "secret"),
            ],
            json!({"Method": "GET", "Url": "", "Body": "", "Secret": ""}),
            json!({"Method": "POST", "Url": "https://example.org/hook", "Body": "{}", "Secret": ""}),
        ),
        action(crate::widgets::NONE, "system", "Keine Funktion"),
        action(crate::widgets::ACTION, "system", "Widget").with(
            vec![field("widgets", "Widgets (lang drücken: nächstes)", "widgets")],
            json!({"widgets": []}),
            json!({"widgets": ["counter", "timer"]}),
        ),
        action("com.deckd.typetext", "system", "Text tippen")
            .with(vec![field("Text", "Text", "text")], json!({"Text": ""}), json!({"Text": "Hallo"})),
        action("com.ulanzi.ulanzideck.system.hotkey", "system", "Tastenkombination")
            .with(vec![field("Hotkey", "Tasten", "hotkey")], json!({"Hotkey": ""}), json!({"Hotkey": "Win+Shift+S"})),
        action("com.ulanzi.ulanzideck.system.multimedia", "system", "Medientaste").with(
            vec![choice("Hotkey", "Funktion", &[
                ("Play_Pause", "Wiedergabe / Pause"),
                ("Next_Track", "Nächster Titel"),
                ("Prev_Track", "Voriger Titel"),
                ("Volumn_Up", "Lauter"),
                ("Volumn_Down", "Leiser"),
                ("Volumn_Mute", "Stumm"),
            ])],
            json!({"Hotkey": "Play_Pause"}),
            json!({"Hotkey": "Play_Pause"}),
        ),
        action("com.ulanzi.ulanzideck.sound.play", "sound", "Sound abspielen").with(
            vec![
                field("Path", "Sounddatei", "sound"),
                choice("Repeat", "Erneut drücken", &[("", "Stoppt den Sound"), ("again", "Spielt ihn zusätzlich")]),
            ],
            json!({"Path": ""}),
            json!({"Path": "x.mp3", "Repeat": ""}),
        ),
        action("com.ulanzi.ulanzideck.sound.stop", "sound", "Sounds stoppen"),
        action("com.ulanzi.ulanzistudio.audioswitcher.switchaudio", "audio", "Audioausgang wechseln").with(
            vec![list("primaryDeviceId", "Ausgang", "audio.outputs", json!({"primaryDeviceName": "label"}))],
            json!({"deviceAType": "", "deviceBType": "", "deviceType": "headphones", "flow": "render", "mode": "set",
                   "primaryDeviceId": "", "primaryDeviceName": ""}),
            json!({"primaryDeviceId": "{0.0.0.00000000}.{x}"}),
        ),
        action("com.ulanzi.ulanzistudio.sysmon.mute", "audio", "Ton stumm"),
        action("com.ulanzi.ulanzideck.obsstudio.scene", "obs", "Szene").with(
            vec![
                list("name", "Szene", "obs.scenes", Value::Null),
                choice("target", "Im Studiomodus", &[("program", "Programm"), ("preview", "Vorschau")]),
            ],
            json!({"name": "", "target": "preview"}),
            json!({"name": "Intro", "target": "preview"}),
        ),
        action("com.ulanzi.ulanzideck.obsstudio.stream", "obs", "Stream starten / stoppen").states(2),
        action("com.ulanzi.ulanzideck.obsstudio.record", "obs", "Aufnahme starten / stoppen").states(2),
        action("com.ulanzi.ulanzideck.obsstudio.recordpause", "obs", "Aufnahme pausieren").states(2),
        action("com.ulanzi.ulanzideck.obsstudio.replaybuffersave", "obs", "Replay speichern (Clip)").states(2),
        action("com.ulanzi.ulanzideck.obsstudio.addchapter", "obs", "Kapitel setzen"),
        action("com.ulanzi.ulanzideck.obsstudio.sceneitem", "obs", "Quelle ein/aus").with(
            vec![list("sceneItem", "Szene / Quelle", "obs.sceneitems", json!({"sceneName": "sceneName", "sceneItemId": "sceneItemId", "sourceName": "sourceName"}))],
            json!({"sceneItem": "", "sceneName": "", "sceneItemId": 0, "sourceName": ""}),
            json!({"sceneItem": "A/1", "sceneName": "A", "sceneItemId": 1, "sourceName": "Cam"}),
        ).states(2),
        action("com.ulanzi.ulanzideck.obsstudio.filter", "obs", "Filter ein/aus").with(
            vec![list("filter", "Quelle / Filter", "obs.filters", json!({"sourceName": "sourceName", "filterName": "filterName"}))],
            json!({"filter": "", "sourceName": "", "filterName": ""}),
            json!({"filter": "Cam/Blur", "sourceName": "Cam", "filterName": "Blur"}),
        ).states(2),
        action("com.ulanzi.ulanzideck.obsstudio.audiomixer", "obs", "Quelle stumm").with(
            vec![list("sourceuuid", "Quelle", "obs.inputs", json!({"sourcename": "label"}))],
            json!({"mode": 0, "type": 2, "step": 2, "volume": 0, "sourcename": "", "sourceuuid": ""}),
            json!({"type": 2, "sourcename": "Mic", "sourceuuid": "u"}),
        ),
    ];
    for (id, name, states) in [
        ("com.buzs.ulanzideck.discord.mute", "Mikrofon stumm", 2),
        ("com.buzs.ulanzideck.discord.deafen", "Taub schalten", 2),
        ("com.buzs.ulanzideck.discord.pushtotalk", "Push-to-Talk", 2),
        ("com.buzs.ulanzideck.discord.togglepushtotalk", "Sprachaktivierung / Push-to-Talk", 2),
        ("com.buzs.ulanzideck.discord.togglevideo", "Kamera", 2),
        ("com.buzs.ulanzideck.discord.togglescreenshare", "Bildschirm teilen", 2),
        ("com.buzs.ulanzideck.discord.notification", "Letzte Erwähnung öffnen", 2),
    ] {
        v.push(action(id, "discord", name).states(states));
    }
    v.push(action("com.buzs.ulanzideck.discord.volumecontrol", "discord", "Lautstärke").with(
        vec![
            choice("device", "Was", &[("output", "Ausgabe"), ("input", "Eingabe")]),
            choice("mode", "Art", &[("adjust", "Schrittweise ändern"), ("set", "Festen Wert setzen")]),
            field("volumeRangeAdjust", "Schritt (negativ = leiser)", "number"),
            field("volumeRangeSet", "Wert", "number"),
        ],
        // Without "mode" the key steps through fixed values, as an Ulanzi key that was never set up.
        json!({"device": "output"}),
        json!({"device": "output", "mode": "adjust", "volumeRangeAdjust": 5, "volumeRangeSet": 100}),
    ));
    v.push(action("com.buzs.ulanzideck.discord.setaudiodevice", "discord", "Audiogerät").with(
        vec![
            choice("mode", "Wechseln", &[("both", "Eingabe und Ausgabe"), ("output", "Ausgabe"), ("input", "Eingabe")]),
            list("outputDeviceId", "Ausgabe", "discord.outputs", Value::Null),
            list("inputDeviceId", "Eingabe", "discord.inputs", Value::Null),
        ],
        json!({"mode": "output", "outputDeviceId": "", "inputDeviceId": ""}),
        json!({"mode": "both", "outputDeviceId": "o", "inputDeviceId": "i"}),
    ));
    v.push(action("com.buzs.ulanzideck.discord.serverstats", "discord", "Leute im Sprachkanal").with(
        vec![field("guildId", "Server-ID (leer = aktueller)", "text")],
        json!({"guildId": ""}),
        json!({"guildId": ""}),
    ));
    v.extend(widget_actions());
    for (id, name) in [
        ("com.ulanzi.ulanzistudio.sysmon.cpu", "CPU-Last"),
        ("com.ulanzi.ulanzistudio.sysmon.ram", "Arbeitsspeicher"),
        ("com.ulanzi.ulanzistudio.sysmon.gpu", "GPU-Last"),
        ("com.ulanzi.ulanzistudio.sysmon.gputemp", "GPU-Temperatur"),
        ("com.ulanzi.ulanzistudio.sysmon.vram", "Grafikspeicher"),
        ("com.ulanzi.ulanzistudio.sysmon.netdown", "Download"),
        ("com.ulanzi.ulanzistudio.sysmon.netup", "Upload"),
    ] {
        v.push(Action { display: true, ..action(id, "monitor", name) });
    }
    for (id, name) in [
        ("com.deckd.voice.normal", "Normal"),
        ("com.deckd.voice.mute", "Mikro stumm"),
        ("com.deckd.voice.monitor", "Mich hören"),
        ("com.deckd.voice.chat", "Sounds in Voicechat"),
        ("com.deckd.voice.demon", "Dämon"),
        ("com.deckd.voice.chipmunk", "Chipmunk"),
        ("com.deckd.voice.high", "Hohe Stimme"),
        ("com.deckd.voice.robot", "Roboter"),
        ("com.deckd.voice.vocoder", "Vocoder"),
        ("com.deckd.voice.alien", "Alien"),
        ("com.deckd.voice.megaphone", "Megafon"),
        ("com.deckd.voice.underwater", "Unterwasser"),
        ("com.deckd.voice.stadium", "Stadion"),
        ("com.deckd.voice.echo", "Echo"),
    ] {
        v.push(action(id, "voice", name).states(2));
    }
    let claude = |id, name| action(id, "claude", name);
    v.push(Action { display: true, ..claude("com.deckd.claude.session", "Claude-Sitzung").with(
        vec![choice("slot", "Sitzung", &[("1", "1"), ("2", "2"), ("3", "3"), ("4", "4")])], json!({"slot": "1"}), json!({"slot": "1"}),
    ) });
    v.push(claude("com.deckd.claude.allow", "Erlauben"));
    v.push(claude("com.deckd.claude.deny", "Ablehnen"));
    v.push(Action { display: true, ..claude("com.deckd.claude.usage", "Claude-Verbrauch").with(
        vec![choice("window", "Zeitraum", &[("five_hour", "5 Stunden"), ("seven_day", "Woche")])], json!({"window": "five_hour"}), json!({"window": "five_hour"}),
    ) });
    for a in &mut v {
        a.drawn = drawn(a.id);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::{self, Os, Outcome};

    #[test]
    fn who_may_have_extras() {
        const PTT: &str = "com.buzs.ulanzideck.discord.pushtotalk";
        const CPU: &str = "com.ulanzi.ulanzistudio.sysmon.cpu";
        for id in ["com.ulanzi.ulanzideck.page.folder", "com.ulanzi.ulanzideck.system.open"] {
            assert!(extra_ok(id) && carries_extras(id), "{id}");
        }
        for id in [PTT, "com.deckd.claude.allow", "com.deckd.claude.deny", CPU, "com.example.plugin.x"] {
            assert!(!extra_ok(id), "{id}");
        }
        assert!(carries_extras(CPU) && !carries_extras(PTT) && !carries_extras("com.example.plugin.x"));
    }

    /// Accepts everything: only "deckd does not know this key" may end in Ignored.
    struct Yes;
    impl Os for Yes {
        fn shell_open(&mut self, _: &str) -> anyhow::Result<()> { Ok(()) }
        fn send_combo(&mut self, _: &[u16]) -> anyhow::Result<()> { Ok(()) }
        fn type_text(&mut self, _: &str) -> anyhow::Result<()> { Ok(()) }
        fn sound_toggle(&mut self, _: &str, _: bool) -> anyhow::Result<()> { Ok(()) }
        fn set_default_render(&mut self, _: &str) -> anyhow::Result<()> { Ok(()) }
        fn toggle_mute(&mut self) -> anyhow::Result<bool> { Ok(true) }
        fn claude(&mut self, _: bool) -> bool { true }
        fn is_muted(&mut self) -> anyhow::Result<bool> { Ok(true) }
        fn voice(&mut self, _: crate::voice::Cmd) -> anyhow::Result<()> { Ok(()) }
        fn obs(&mut self, _: &str, _: serde_json::Value) -> anyhow::Result<()> { Ok(()) }
    }

    fn run(id: &str, param: &serde_json::Value) -> Outcome {
        let key = crate::profile::KeyDef { action: id.into(), param: param.clone(), title: "t".into(), font: Default::default(), icons: vec![], double: None, long: None };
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
    fn every_voice_key_is_listed() {
        let ids: Vec<&str> = catalog().iter().filter(|a| a.group == "voice").map(|a| a.id).collect();
        let want: Vec<String> = ["normal", "mute", "monitor", "chat"].into_iter().chain(crate::voice::Mod::ALL.map(|m| m.id()))
            .map(|k| format!("com.deckd.voice.{k}")).collect();
        assert_eq!(ids, want);
    }

    #[test]
    fn display_entries_are_the_metrics() {
        let shown: Vec<&str> = catalog().iter().filter(|a| a.display && a.group != "claude" && !a.id.starts_with(crate::widgets::PREFIX)).map(|a| a.id.rsplit('.').next().unwrap()).collect();
        assert_eq!(shown, ["cpu", "ram", "gpu", "gputemp", "vram", "netdown", "netup"]);
        for m in shown {
            assert!(crate::sysmon::view::metric_info(m).is_some(), "{m}");
        }
    }

    #[test]
    fn keys_deckd_draws_itself_have_a_preview() {
        for a in catalog() {
            let drawn = a.display || a.id.ends_with("sysmon.mute") || a.id.ends_with("obsstudio.audiomixer") || a.id.starts_with("com.deckd.voice.") || a.id.starts_with("com.deckd.claude.");
            assert_eq!(a.drawn.is_some(), drawn, "{}", a.id);
        }
        let mute = catalog().iter().find(|a| a.id.ends_with("sysmon.mute")).unwrap().drawn.as_ref().unwrap();
        assert_eq!(mute.title, "ON", "as on the deck while the sound is on");
        assert!(mute.icon.starts_with("data:image/svg+xml;base64,"));
    }

    #[test]
    fn fields_are_complete() {
        let mut ids = std::collections::HashSet::new();
        for a in catalog() {
            assert!(ids.insert(a.id), "{} twice", a.id);
            assert!(!a.name.is_empty() && a.states >= 1, "{}", a.id);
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

#[cfg(test)]
mod english {
    /// The window translates these names itself: a new one must get its English text there.
    #[test]
    fn every_german_name_has_an_english_one() {
        let words = include_str!("../editor/src/lib/i18n.en.ts");
        for a in super::catalog() {
            let labels = a.fields.iter().flat_map(|f| std::iter::once(f.label).chain(f.options.iter().map(|o| o.label)));
            for text in std::iter::once(a.name).chain(a.family).chain(labels).filter(|t| t.parse::<u32>().is_err()) {
                assert!(words.contains(&format!("\"{text}\": ")), "no English for {text:?} in i18n.en.ts");
            }
        }
    }
}
