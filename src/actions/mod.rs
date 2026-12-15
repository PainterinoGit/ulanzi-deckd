pub mod audio;
pub mod os;
pub mod sound;
pub mod system;

use crate::nav::Navigator;
use crate::profile::KeyDef;
pub use os::{Os, WinOs};

#[derive(Debug, PartialEq)]
pub enum Outcome {
    PageChanged,
    /// A live key (mute) changed its state: redraw it.
    StateChanged,
    Done,
    Ignored,
}

pub const DISCORD: &str = "com.buzs.ulanzideck.discord.";

/// Key down of a Discord key -> command, with the plugin's defaults for missing settings.
/// None: the key needs a setting it does not have (server, audio device), as in the plugin.
pub fn discord_cmd(action: &str, param: &serde_json::Value) -> Option<crate::discord::client::Cmd> {
    use crate::discord::client::Cmd;
    let text = |k: &str| param[k].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    // The property inspector stores numbers as numbers or strings.
    let num = |k: &str, d: i64| param[k].as_i64().or_else(|| param[k].as_str()?.trim().parse().ok()).unwrap_or(d);
    Some(match action {
        "mute" => Cmd::ToggleMute,
        "deafen" => Cmd::ToggleDeaf,
        "pushtotalk" => Cmd::Ptt(true),
        "togglevideo" => Cmd::ToggleVideo,
        "togglescreenshare" => Cmd::ToggleScreen,
        "togglepushtotalk" => Cmd::ToggleInputMode,
        "notification" => Cmd::OpenLastPing,
        // Not set up in Ulanzi (no settings): steps in a circle, a key can't turn down otherwise.
        "volumecontrol" if param.get("mode").is_none() => Cmd::VolumeCycle { input: param["device"] == "input" },
        "volumecontrol" => Cmd::Volume {
            input: param["device"] == "input",
            set: (param["mode"] == "set").then(|| num("volumeRangeSet", 100)),
            step: num("volumeRangeAdjust", 5),
        },
        "setaudiodevice" => {
            let mode = param["mode"].as_str().unwrap_or("both");
            let input = text("inputDeviceId").filter(|_| mode != "output");
            let output = text("outputDeviceId").filter(|_| mode != "input");
            if input.is_none() && output.is_none() {
                // No device chosen in Ulanzi: cycle through the outputs listed in deckd.toml.
                let list = &crate::config::get().discord.output_devices;
                if list.is_empty() {
                    tracing::info!("Discord audio device key: choose a device in Ulanzi Studio or set [discord] output_devices in deckd.toml");
                    return None;
                }
                return Some(Cmd::CycleOutput(list.clone()));
            }
            Cmd::SetDevices { input, output }
        }
        // No server chosen: the one whose voice channel the user is in.
        "serverstats" => Cmd::Stats(text("guildId").unwrap_or_default()),
        _ => return None,
    })
}

/// Runs one key press. Unknown actions (OBS, Discord, ... before their phases) are logged and ignored.
pub fn press(key: &KeyDef, nav: &mut Navigator, os: &mut dyn Os, has_page: &dyn Fn(&str) -> bool) -> Outcome {
    let p = |name: &str| key.param[name].as_str().unwrap_or_default();
    let result = match key.action.as_str() {
        "com.ulanzi.ulanzideck.page.folder" => {
            let page = p("ProfileUUID");
            if !has_page(page) {
                // An empty page has no Back key: the user would be stuck until deckd restarts.
                tracing::warn!("a folder key points to missing page {page:?}");
                return Outcome::Ignored;
            }
            nav.open(page);
            return Outcome::PageChanged;
        }
        "com.ulanzi.ulanzideck.page.back" => {
            nav.back();
            return Outcome::PageChanged;
        }
        "com.ulanzi.ulanzideck.system.open" => os.shell_open(p("Path")),
        "com.ulanzi.ulanzideck.system.website" => os.shell_open(p("Url")),
        "com.ulanzi.ulanzideck.system.hotkey" => system::parse_hotkey(p("Hotkey")).and_then(|k| os.send_combo(&k)),
        "com.ulanzi.ulanzideck.system.multimedia" => system::media_vk(p("Hotkey")).and_then(|k| os.send_combo(&[k])),
        "com.deckd.typetext" => os.type_text(p("Text")),
        "com.ulanzi.ulanzideck.sound.play" => os.sound_toggle(p("Path"), p("Repeat") == "again"),
        "com.ulanzi.ulanzideck.sound.stop" => {
            os.sound_stop_all();
            Ok(())
        }
        "com.ulanzi.ulanzistudio.audioswitcher.switchaudio" => os.set_default_render(p("primaryDeviceId")),
        "com.ulanzi.ulanzistudio.sysmon.mute" => match os.toggle_mute() {
            Ok(_) => return Outcome::StateChanged,
            Err(e) => Err(e),
        },
        // Session and usage keys only show; Allow and Deny answer the request on them.
        a if a.starts_with(crate::claude::ACTION) => match &a[crate::claude::ACTION.len()..] {
            kind @ ("allow" | "deny") => {
                return if os.claude(kind == "allow") { Outcome::StateChanged } else { Outcome::Ignored };
            }
            "session" | "usage" => return Outcome::Ignored,
            _ => {
                tracing::info!("no handler for {a}");
                return Outcome::Ignored;
            }
        },
        a if a.starts_with(crate::voice::ACTION) => match crate::voice::Cmd::from_kind(&a[crate::voice::ACTION.len()..]) {
            Some(c) => match os.voice(c) {
                Ok(()) => return Outcome::StateChanged,
                Err(e) => Err(e),
            },
            None => {
                tracing::info!("no handler for {a}");
                return Outcome::Ignored;
            }
        },
        // Toggles: the runner sends them, it knows the state OBS reported.
        "com.ulanzi.ulanzideck.obsstudio.sceneitem" | "com.ulanzi.ulanzideck.obsstudio.filter" | crate::widgets::ACTION => return Outcome::Done,
        a if a.starts_with(crate::widgets::PREFIX) => return Outcome::Done,
        crate::widgets::NONE => return Outcome::Done,
        a if a.starts_with("com.ulanzi.ulanzideck.obsstudio.") => {
            use serde_json::json;
            let (kind, data) = match &a["com.ulanzi.ulanzideck.obsstudio.".len()..] {
                "scene" => ("SetScene", json!({"sceneName": p("name"), "target": p("target")})),
                "stream" => ("ToggleStream", json!({})),
                "record" => ("ToggleRecord", json!({})),
                "recordpause" => ("ToggleRecordPause", json!({})),
                "replaybuffersave" => ("SaveReplayBuffer", json!({})),
                "addchapter" => ("CreateRecordChapter", json!({})),
                // type 2 = mute toggle; the volume modes are not used on this deck.
                "audiomixer" if key.param["type"] == 2 => ("ToggleInputMute", match p("sourceuuid") {
                    "" => json!({"inputName": p("sourcename")}),
                    uuid => json!({"inputUuid": uuid}),
                }),
                other => {
                    tracing::info!("no handler for OBS {other}");
                    return Outcome::Ignored;
                }
            };
            os.obs(kind, data)
        }
        // The runner takes the steps itself (pauses, turns): nothing to do here.
        crate::sequence::ACTION => return Outcome::Done,
        crate::http_key::ACTION => {
            let url = p("Url");
            os.http(crate::http_key::Request {
                tag: if p("Secret").is_empty() { url.to_string() } else { p("Secret").to_string() },
                method: if p("Method").is_empty() { "GET".into() } else { p("Method").to_string() },
                url: url.to_string(),
                body: p("Body").to_string(),
                headers: String::new(),
            });
            return Outcome::Done;
        }
        a if a.starts_with(DISCORD) => match discord_cmd(&a[DISCORD.len()..], &key.param) {
            Some(c) => {
                os.discord(c);
                Ok(())
            }
            None => {
                tracing::info!("Discord {}: nothing to do with these settings", &a[DISCORD.len()..]);
                return Outcome::Ignored;
            }
        },
        other => {
            tracing::info!("no handler for {other}");
            return Outcome::Ignored;
        }
    };
    match result {
        Ok(()) => Outcome::Done,
        Err(e) => {
            tracing::warn!("{}: {e:#}", key.action);
            Outcome::Ignored
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn log_has_no_key_titles() {
        #[derive(Clone, Default)]
        struct Buf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
        impl std::io::Write for Buf {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let buf = Buf::default();
        let b2 = buf.clone();
        let sub = tracing_subscriber::fmt().with_writer(move || b2.clone()).with_ansi(false).finish();
        let _second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
        tracing::subscriber::with_default(sub, || {
            for action in ["com.ulanzi.ulanzideck.page.folder", "com.ulanzi.ulanzideck.obsstudio.nothing", "com.ulanzi.ulanzideck.system.hotkey", "x.unknown"] {
                let key = KeyDef { action: action.into(), param: serde_json::json!({}), title: "SecretTitle".into(), font: serde_json::json!({}), icons: vec![], double: None, long: None };
                press(&key, &mut Navigator::new("a"), &mut FakeOs::default(), &|_| false);
            }
        });
        let log = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
        assert!(log.contains("x.unknown"), "{log}");
        assert!(!log.contains("SecretTitle"), "key titles are user text: {log}");
    }

    #[derive(Default)]
    struct FakeOs {
        opened: Vec<String>,
        combos: Vec<Vec<u16>>,
        sounds: Vec<(String, bool)>,
        stopped_all: usize,
        devices: Vec<String>,
        fail_audio: bool,
        muted: bool,
        voice: Vec<crate::voice::Cmd>,
        claude: Vec<bool>,
        obs: Vec<(String, Value)>,
    }
    impl Os for FakeOs {
        fn shell_open(&mut self, t: &str) -> anyhow::Result<()> {
            self.opened.push(t.into());
            Ok(())
        }
        fn send_combo(&mut self, k: &[u16]) -> anyhow::Result<()> {
            self.combos.push(k.to_vec());
            Ok(())
        }
        fn sound_toggle(&mut self, p: &str, again: bool) -> anyhow::Result<()> {
            self.sounds.push((p.into(), again));
            Ok(())
        }
        fn sound_stop_all(&mut self) {
            self.stopped_all += 1;
        }
        fn set_default_render(&mut self, id: &str) -> anyhow::Result<()> {
            anyhow::ensure!(!self.fail_audio, "device gone");
            self.devices.push(id.into());
            Ok(())
        }
        fn voice(&mut self, c: crate::voice::Cmd) -> anyhow::Result<()> {
            self.voice.push(c);
            Ok(())
        }
        fn claude(&mut self, allow: bool) -> bool {
            self.claude.push(allow);
            true
        }
        fn toggle_mute(&mut self) -> anyhow::Result<bool> {
            self.muted = !self.muted;
            Ok(self.muted)
        }
        fn obs(&mut self, kind: &str, data: Value) -> anyhow::Result<()> {
            self.obs.push((kind.into(), data));
            Ok(())
        }
    }

    fn obs_press(action: &str, param: Value) -> (Outcome, Vec<(String, Value)>) {
        let (mut nav, mut os) = (Navigator::new("main"), FakeOs::default());
        let out = press(&key(&format!("com.ulanzi.ulanzideck.obsstudio.{action}"), param), &mut nav, &mut os, &|_| true);
        (out, os.obs)
    }

    #[test]
    fn obs_scene_keeps_target() {
        let (out, sent) = obs_press("scene", json!({"name": "Intro 2", "target": "preview"}));
        assert_eq!(out, Outcome::Done);
        assert_eq!(sent, [("SetScene".to_string(), json!({"sceneName": "Intro 2", "target": "preview"}))]);
    }

    #[test]
    fn obs_toggles() {
        for (a, kind) in [("stream", "ToggleStream"), ("record", "ToggleRecord"), ("recordpause", "ToggleRecordPause"),
                          ("replaybuffersave", "SaveReplayBuffer"), ("addchapter", "CreateRecordChapter")] {
            assert_eq!(obs_press(a, json!({})).1, [(kind.to_string(), json!({}))], "{a}");
        }
    }

    #[test]
    fn obs_mic_mute_by_uuid_or_name() {
        let p = json!({"type": 2, "sourcename": "Mic", "sourceuuid": "fc448a95-e7e9-4a84-8372-06a82c42d30f"});
        assert_eq!(obs_press("audiomixer", p).1, [("ToggleInputMute".to_string(), json!({"inputUuid": "fc448a95-e7e9-4a84-8372-06a82c42d30f"}))]);
        assert_eq!(obs_press("audiomixer", json!({"type": 2, "sourcename": "Mic", "sourceuuid": ""})).1,
                   [("ToggleInputMute".to_string(), json!({"inputName": "Mic"}))]);
        let (out, sent) = obs_press("audiomixer", json!({"type": 0, "sourcename": "Mic"})); // volume mode: not used
        assert_eq!((out, sent.len()), (Outcome::Ignored, 0));
    }

    #[test]
    fn sound_play_toggles_path() {
        let (mut nav, mut os) = (Navigator::new("main"), FakeOs::default());
        let k = key("com.ulanzi.ulanzideck.sound.play", json!({"Path": "C:/Users/x/Music/Soundboard/vine-boom.mp3"}));
        assert_eq!(press(&k, &mut nav, &mut os, &|_| true), Outcome::Done);
        let again = key("com.ulanzi.ulanzideck.sound.play", json!({"Path": "a.mp3", "Repeat": "again"}));
        press(&again, &mut nav, &mut os, &|_| true);
        assert_eq!(os.sounds, [("C:/Users/x/Music/Soundboard/vine-boom.mp3".to_string(), false), ("a.mp3".to_string(), true)]);
    }

    #[test]
    fn claude_keys_send_their_answer() {
        let (mut nav, mut os) = (Navigator::new("p"), FakeOs::default());
        for (kind, out) in [("allow", Outcome::StateChanged), ("deny", Outcome::StateChanged), ("session", Outcome::Ignored), ("usage", Outcome::Ignored)] {
            assert_eq!(press(&key(&format!("com.deckd.claude.{kind}"), json!({})), &mut nav, &mut os, &|_| true), out, "{kind}");
        }
        assert_eq!(os.claude, vec![true, false]);
    }

    #[test]
    fn voice_keys_send_their_command() {
        use crate::voice::{Cmd, Mod};
        let mut os = FakeOs::default();
        let mut nav = Navigator::new("a");
        for (kind, want) in [("demon", Cmd::Toggle(Mod::Demon)), ("echo", Cmd::Toggle(Mod::Echo)), ("normal", Cmd::Normal),
                             ("mute", Cmd::ToggleMute), ("monitor", Cmd::ToggleMonitor), ("chat", Cmd::ToggleChat)] {
            let out = press(&key(&format!("com.deckd.voice.{kind}"), json!({})), &mut nav, &mut os, &|_| true);
            assert_eq!((out, os.voice.last()), (Outcome::StateChanged, Some(&want)), "{kind}");
        }
        assert_eq!(press(&key("com.deckd.voice.nothing", json!({})), &mut nav, &mut os, &|_| true), Outcome::Ignored);
    }

    #[test]
    fn sound_stop_stops_all() {
        let (mut nav, mut os) = (Navigator::new("main"), FakeOs::default());
        press(&key("com.ulanzi.ulanzideck.sound.stop", json!({})), &mut nav, &mut os, &|_| true);
        assert_eq!(os.stopped_all, 1);
    }

    #[test]
    fn audio_switch_passes_device_id() {
        let (mut nav, mut os) = (Navigator::new("main"), FakeOs::default());
        let id = "{0.0.0.00000000}.{650b60f3-c3c9-48fd-927d-ec8679219635}";
        let k = key("com.ulanzi.ulanzistudio.audioswitcher.switchaudio", json!({"mode": "set", "flow": "render", "primaryDeviceId": id}));
        assert_eq!(press(&k, &mut nav, &mut os, &|_| true), Outcome::Done);
        assert_eq!(os.devices, [id]);
    }

    #[test]
    fn audio_switch_error_is_ignored() {
        let (mut nav, mut os) = (Navigator::new("main"), FakeOs { fail_audio: true, ..Default::default() });
        let k = key("com.ulanzi.ulanzistudio.audioswitcher.switchaudio", json!({"primaryDeviceId": "{x}"}));
        assert_eq!(press(&k, &mut nav, &mut os, &|_| true), Outcome::Ignored);
    }

    #[test]
    fn mute_returns_state_changed() {
        let (mut nav, mut os) = (Navigator::new("main"), FakeOs::default());
        assert_eq!(press(&key("com.ulanzi.ulanzistudio.sysmon.mute", json!({})), &mut nav, &mut os, &|_| true), Outcome::StateChanged);
        assert!(os.muted);
    }

    fn key(action: &str, param: Value) -> KeyDef {
        KeyDef { action: action.into(), param, title: String::new(), font: json!({}), icons: vec![], double: None, long: None }
    }

    #[test]
    fn folder_and_back() {
        let (mut nav, mut os) = (Navigator::new("main"), FakeOs::default());
        let folder = key("com.ulanzi.ulanzideck.page.folder", json!({"ProfileUUID": "apps"}));
        let back = key("com.ulanzi.ulanzideck.page.back", json!({}));
        assert_eq!(press(&folder, &mut nav, &mut os, &|_| true), Outcome::PageChanged);
        assert_eq!(nav.current(), "apps");
        assert_eq!(press(&back, &mut nav, &mut os, &|_| true), Outcome::PageChanged);
        assert_eq!(nav.current(), "main");
        press(&back, &mut nav, &mut os, &|_| true);
        assert_eq!(nav.current(), "main");
    }

    #[test]
    fn folder_to_unknown_page_is_ignored() {
        let (mut nav, mut os) = (Navigator::new("main"), FakeOs::default());
        let pages = ["main".to_string()];
        let bad = key("com.ulanzi.ulanzideck.page.folder", json!({"ProfileUUID": "deleted-page"}));
        assert_eq!(press(&bad, &mut nav, &mut os, &|p| pages.iter().any(|x| x == p)), Outcome::Ignored);
        assert_eq!(nav.current(), "main");
    }

    #[test]
    fn open_passes_target_unchanged() {
        let (mut nav, mut os) = (Navigator::new("main"), FakeOs::default());
        for t in [r"C:\Program Files\Mozilla Firefox\firefox.exe", r"C:\Users\x\Shortcuts\Claude.lnk"] {
            press(&key("com.ulanzi.ulanzideck.system.open", json!({"Path": t})), &mut nav, &mut os, &|_| true);
        }
        press(&key("com.ulanzi.ulanzideck.system.website", json!({"Url": "steam://open/main"})), &mut nav, &mut os, &|_| true);
        assert_eq!(os.opened, [r"C:\Program Files\Mozilla Firefox\firefox.exe", r"C:\Users\x\Shortcuts\Claude.lnk", "steam://open/main"]);
    }

    #[test]
    fn hotkey_and_media() {
        let (mut nav, mut os) = (Navigator::new("main"), FakeOs::default());
        assert_eq!(press(&key("com.ulanzi.ulanzideck.system.hotkey", json!({"Hotkey": "Win+Shift+S"})), &mut nav, &mut os, &|_| true), Outcome::Done);
        press(&key("com.ulanzi.ulanzideck.system.multimedia", json!({"Hotkey": "Volumn_Up"})), &mut nav, &mut os, &|_| true);
        assert_eq!(os.combos, vec![vec![0x5B, 0x10, 0x53], vec![0xAF]]);
    }

    #[test]
    fn bad_hotkey_sends_nothing() {
        let (mut nav, mut os) = (Navigator::new("main"), FakeOs::default());
        assert_eq!(press(&key("com.ulanzi.ulanzideck.system.hotkey", json!({"Hotkey": "Win+Foo"})), &mut nav, &mut os, &|_| true), Outcome::Ignored);
        assert!(os.combos.is_empty());
    }

    #[test]
    fn discord_settings_as_in_plugin() {
        use crate::discord::client::Cmd;
        assert_eq!(discord_cmd("volumecontrol", &json!({"device": "input", "mode": "set", "volumeRangeSet": "80"})),
            Some(Cmd::Volume { input: true, set: Some(80), step: 5 }));
        assert_eq!(discord_cmd("setaudiodevice", &json!({"mode": "output", "inputDeviceId": "i", "outputDeviceId": "o"})),
            Some(Cmd::SetDevices { input: None, output: Some("o".into()) }));
        assert_eq!(discord_cmd("setaudiodevice", &json!({"inputDeviceId": ""})), None, "no devices in the default config");
        assert_eq!(discord_cmd("serverstats", &json!({"guildId": "123"})), Some(Cmd::Stats("123".into())));
        assert_eq!(discord_cmd("serverstats", &json!({})), Some(Cmd::Stats(String::new())));
        assert_eq!(discord_cmd("volumecontrol", &json!({})), Some(Cmd::VolumeCycle { input: false }));
        assert_eq!(discord_cmd("soundboard", &json!({})), None);
    }

    #[test]
    fn unknown_action_ignored() {
        let (mut nav, mut os) = (Navigator::new("main"), FakeOs::default());
        assert_eq!(press(&key("com.example.unknown.action", json!({})), &mut nav, &mut os, &|_| true), Outcome::Ignored);
        assert!(os.opened.is_empty() && os.combos.is_empty());
    }
}
