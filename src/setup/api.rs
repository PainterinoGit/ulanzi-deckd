//! JSON API behind the setup page: status, autostart, quitting Ulanzi Studio, saving the settings.
use anyhow::Context;
use crate::status::Shared;
use super::login::{Login, LoginState, Outputs};
use serde::Serialize;
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::path::PathBuf;

pub struct Paths {
    /// `%APPDATA%\deckd`: deckd.toml, ulanzi-run.txt, credentials.
    pub deckd_dir: PathBuf,
    /// Registry path under HKCU of the Windows Run key.
    pub run_key: String,
    /// The exe that is running now.
    pub current_exe: PathBuf,
    /// Where autostart runs deckd from (`%LOCALAPPDATA%\deckd\deckd.exe`).
    pub installed_exe: PathBuf,
}

/// What the profile uses, so the page only shows the sections that matter.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ProfileInfo {
    pub discord_keys: usize,
    pub obs_keys: usize,
    pub clip_key: bool,
    pub folders: Vec<String>,
}

impl ProfileInfo {
    pub fn of(p: &crate::profile::Profile) -> Self {
        let keys = || p.pages.values().flat_map(|pg| pg.keys.values());
        let mut folders: Vec<String> = keys()
            .filter(|k| k.action == "com.ulanzi.ulanzideck.page.folder" && !k.title.is_empty())
            .map(|k| k.title.clone())
            .collect();
        folders.sort();
        folders.dedup();
        // A section is needed even if only a double or long press uses the service.
        let uses = |k: &crate::profile::KeyDef, f: &dyn Fn(&str) -> bool| k.actions().any(|(a, _)| f(a));
        ProfileInfo {
            discord_keys: keys().filter(|k| uses(k, &|a| a.starts_with(crate::actions::DISCORD))).count(),
            obs_keys: keys().filter(|k| uses(k, &|a| a.starts_with("com.ulanzi.ulanzideck.obsstudio."))).count(),
            clip_key: keys().any(|k| uses(k, &|a| a == "com.ulanzi.ulanzideck.obsstudio.replaybuffersave")),
            folders,
        }
    }
}

type DiscordJob = dyn Fn(&str, &str, &std::path::Path, &dyn Fn(LoginState)) -> anyhow::Result<(String, Outputs)> + Send + Sync;
type TwitchJob = dyn Fn(&str, &std::path::Path, &dyn Fn(LoginState)) -> anyhow::Result<String> + Send + Sync;

/// Background logins started from the page; the jobs are replaceable for tests.
pub struct Logins {
    pub discord: Login,
    pub twitch: Login,
    /// Discord's outputs, known after a login on this page.
    pub outputs: Arc<Mutex<Outputs>>,
    pub discord_job: Arc<DiscordJob>,
    pub twitch_job: Arc<TwitchJob>,
}

impl Default for Logins {
    fn default() -> Self {
        Logins {
            discord: Login::default(),
            twitch: Login::default(),
            outputs: Arc::default(),
            discord_job: Arc::new(|id, secret, save, p| super::login::discord_login(id, secret, save, p)),
            twitch_job: Arc::new(|id, save, p| super::login::twitch_login(crate::TWITCH_ID, id, save, p)),
        }
    }
}

/// The window's language: its own file, as "Done" writes deckd.toml anew.
const LANGUAGE_FILE: &str = "language.txt";
const LANGUAGES: [&str; 2] = ["de", "en"];

type PickFile = Box<dyn FnMut(&str) -> anyhow::Result<Option<PathBuf>> + Send>;
type PressKey = Box<dyn FnMut(&str, crate::key::KeyId) + Send>;

pub struct Api {
    /// Shows deckd.log.
    pub open_log: Box<dyn FnMut() -> anyhow::Result<()> + Send>,
    pub status: Shared,
    pub paths: Paths,
    /// Reads the profile again on every status request (the user may set it up while the page is open).
    pub profile: Box<dyn FnMut() -> Option<ProfileInfo> + Send>,
    pub quit_ulanzi: Box<dyn FnMut() -> bool + Send>,
    /// "Start with Windows" copied this exe to the install place: restart from there.
    pub on_copied: Box<dyn FnMut(PathBuf) + Send>,
    /// Builds the bug report zip and shows it; returns its path.
    pub make_report: Box<dyn FnMut() -> anyhow::Result<PathBuf> + Send>,
    /// Takes the Ulanzi profile over as a new one.
    pub import: Box<dyn FnMut() -> anyhow::Result<crate::profile::own::ImportReport> + Send>,
    pub editor: super::editor::Editor,
    pub online: super::online::Online,
    pub lists: super::lists::Lists,
    /// The native file chooser (replaced in tests).
    pub pick: PickFile,
    /// "Test: press key": hands a key (page, place) to the deck loop.
    pub press: PressKey,
    /// Settings pages of plugins.
    pub plugin_pages: crate::setup::plugin_page::PluginPages,
    pub plugins: crate::setup::plugins::PluginPanel,
    pub logins: Logins,
    pub update: crate::update::Updater,
    pub voice: super::voice::VoicePanel,
    /// Claude Code's settings.json.
    pub claude: PathBuf,
}

impl Api {
    /// After the download swapped the exe: restart into it (299, as after "Done").
    fn finish_update(&mut self) -> (u16, String) {
        if !self.update.installed() {
            return (400, json!({"error": "no update is installed"}).to_string());
        }
        (self.on_copied)(self.paths.current_exe.clone());
        (299, json!({"ok": true}).to_string())
    }

    fn claude_json(&self) -> serde_json::Value {
        let found = self.claude.parent().is_some_and(|d| d.is_dir());
        json!({"found": found, "connected": crate::claude::settings::connected(&self.claude)})
    }

    /// `enable {id, on}`, `remove {id}`, `copy {id}` (from Ulanzi Studio), `install {source, id}`, `file`, `node`.
    fn plugin_change(&mut self, what: &str, v: Option<serde_json::Value>) -> (u16, String) {
        let Some(v) = v else { return bad_json() };
        let text = |k: &str| v[k].as_str().unwrap_or_default();
        let done = match what {
            "enable" => match v["on"].as_bool() {
                Some(on) => self.plugins.enable(text("id"), on),
                None => return bad_json(),
            },
            "remove" => self.plugins.remove(text("id")),
            "copy" => self.plugins.copy(text("id")),
            "install" => Ok(self.plugins.install(text("source"), text("id"))),
            "node" => Ok(self.plugins.node_download()),
            "file" => (self.pick)("plugin").and_then(|p| p.map(|p| self.plugins.add_file(&p).map(|_| ())).transpose()).map(|_| Ok(())),
            _ => return (404, json!({"error": "no such page"}).to_string()),
        };
        match done {
            Ok(Ok(())) => (200, json!({}).to_string()),
            Ok(Err(why)) => (400, json!({"error": why}).to_string()),
            Err(e) => (500, json!({"error": format!("{e:#}")}).to_string()),
        }
    }

    pub fn handle(&mut self, method: &str, path: &str, body: &[u8]) -> (u16, String) {
        self.online.touch();
        let parsed = || serde_json::from_slice::<serde_json::Value>(if body.is_empty() { b"{}" } else { body })
            .ok().filter(|v| v.is_object());
        let r = match (method, path) {
            ("GET", "/api/status") => Ok(self.status_json()),
            ("GET", "/api/claude") => Ok(self.claude_json()),
            ("POST", "/api/claude") => match parsed().and_then(|v| v["on"].as_bool()) {
                Some(on) => {
                    // Claude Code gets the installed copy: a downloaded exe may be moved or deleted, and the
                    // user's status line would break with it.
                    let done = if on {
                        self.copy_to_installed().and_then(|_| crate::claude::settings::connect(&self.claude, &self.paths.installed_exe))
                    } else {
                        crate::claude::settings::disconnect(&self.claude)
                    };
                    done.map(|()| self.claude_json())
                }
                None => return bad_json(),
            },
            ("GET", "/api/mcp") => Ok(self.mcp_json()),
            ("POST", "/api/mcp") => match parsed().and_then(|v| v["on"].as_bool()) {
                Some(on) => self.set_mcp(on).map(|()| self.mcp_json()),
                None => return bad_json(),
            },
            ("GET", "/api/deck") => Ok(self.deck_json()),
            ("POST", "/api/deck") => match parsed().and_then(|v| v["off"].as_bool()) {
                Some(off) => self.set_deck_off(off).map(|()| self.deck_json()),
                None => return bad_json(),
            },
            ("GET", "/api/voice") => Ok(self.voice.view(&self.config_path())),
            ("POST", "/api/voice") => match parsed() {
                Some(v) => match self.voice.change(&self.config_path(), &v) {
                    Ok(Ok(())) => Ok(self.voice.view(&self.config_path())),
                    Ok(Err(why)) => return (400, json!({"error": why}).to_string()),
                    Err(e) => Err(e),
                },
                None => return bad_json(),
            },
            ("POST", "/api/voice/mod") => {
                // `{"mod": null}` is the normal voice.
                let asked = parsed().and_then(|v| match v.get("mod")? {
                    serde_json::Value::Null => Some(None),
                    m => m.as_str().and_then(crate::voice::Mod::from_id).map(Some),
                });
                match asked {
                    Some(m) => {
                        (self.voice.ask)(super::voice::Ask::Mod(m));
                        Ok(json!({"ok": true}))
                    }
                    None => return bad_json(),
                }
            }
            ("POST", "/api/voice/monitor") => match parsed().and_then(|v| v["on"].as_bool()) {
                Some(on) => {
                    (self.voice.ask)(super::voice::Ask::Monitor(on));
                    Ok(json!({"on": on}))
                }
                None => return bad_json(),
            },
            ("GET", "/api/update") => Ok(self.update_json()),
            ("POST", "/api/update/setting") => match parsed().and_then(|v| v["check"].as_bool()) {
                Some(on) => self.edit_update(|u| u.check = on).map(|()| self.update_json()),
                None => return bad_json(),
            },
            // "Later": the version on offer is not offered again.
            ("POST", "/api/update/later") => match self.update.found() {
                Some(v) => self.edit_update(|u| u.later = v).map(|()| self.update_json()),
                None => return (400, json!({"error": "no update is on offer"}).to_string()),
            },
            ("POST", "/api/update/check") => self.update.check().map(|r| json!({"latest": r.map(|r| r.version)})),
            ("POST", "/api/update/install") => self.update.start(&self.paths.current_exe).map(|()| json!({"started": true})),
            ("GET", "/api/update/progress") => Ok(self.update.progress()),
            ("POST", "/api/update/finish") => return self.finish_update(),
            ("POST", "/api/autostart") => match parsed() {
                Some(v) => self.autostart(v["on"].as_bool().unwrap_or(false)),
                None => return bad_json(),
            },
            ("POST", "/api/log") => match parsed().and_then(|v| v["detailed"].as_bool()) {
                Some(on) => {
                    crate::log::set_detailed(on);
                    Ok(json!({"detailed": on}))
                }
                None => return bad_json(),
            },
            // Only the file name goes back: the full path would show the user's folders.
            ("POST", "/api/bugreport") => (self.make_report)()
                .map(|p| json!({"file": p.file_name().unwrap_or_default().to_string_lossy()})),
            ("GET", "/api/editor/catalog") => {
                let mut all: Vec<serde_json::Value> = crate::catalog::catalog().iter().map(|a| json!(a)).collect();
                all.extend(self.plugins.actions());
                Ok(serde_json::Value::Array(all))
            }
            ("GET", p) if p.starts_with("/api/editor/list/") => match self.lists.get(&p["/api/editor/list/".len()..]) {
                Some(v) => Ok(v),
                None => return (404, json!({"error": "no such list"}).to_string()),
            },
            ("POST", "/api/editor/pick") => match parsed().and_then(|v| v["kind"].as_str().map(str::to_string)) {
                Some(kind) if super::lists::is_pick_kind(&kind) => (self.pick)(&kind).map(|p| json!({"path": p})),
                _ => return (400, json!({"error": "unknown file kind"}).to_string()),
            },
            ("GET", "/api/editor/packs") => return self.editor.packs(),
            ("GET", "/api/editor/library") => Ok(self.editor.job.state()),
            ("POST", "/api/editor/library") => match parsed() {
                Some(v) => return self.library(&v),
                None => return bad_json(),
            },
            ("POST", "/api/editor/icon") => return self.editor.add_icon(body),
            ("POST", "/api/editor/icon-data") => return self.editor.icon_data(body),
            ("POST", "/api/editor/screen-picture") => return self.editor.add_screen_picture(body),
            ("GET", p) if p.starts_with("/api/editor/secret/") => {
                let id = &p["/api/editor/secret/".len()..];
                Ok(json!({"set": crate::http_key::load_secret(&self.paths.deckd_dir, id).is_some()}))
            }
            ("POST", "/api/editor/secret") => match parsed() {
                Some(v) => match crate::http_key::save_secret(&self.paths.deckd_dir, v["id"].as_str().unwrap_or_default(), v["value"].as_str().unwrap_or_default()) {
                    Ok(()) => Ok(json!({})),
                    Err(_) => return (400, json!({"error": "bad id"}).to_string()),
                },
                None => return bad_json(),
            },
            ("POST", "/api/editor/press") => return self.press(parsed()),
            ("GET", "/api/plugins") => Ok(self.plugins.view()),
            ("GET", "/api/plugins/catalogue") => Ok(self.plugins.catalogue(false)),
            ("POST", "/api/plugins/catalogue") => Ok(self.plugins.catalogue(true)),
            ("POST", "/api/plugins/pictures") => match parsed() {
                Some(v) => {
                    let text = |w: &serde_json::Value, k: &str| w[k].as_str().unwrap_or_default().to_string();
                    let want: Vec<_> = v["want"].as_array().into_iter().flatten().map(|w| (text(w, "source"), text(w, "id"), text(w, "which"))).collect();
                    Ok(self.plugins.pictures(&want))
                }
                None => return bad_json(),
            },
            ("POST", p) if p.starts_with("/api/plugins/") => return self.plugin_change(&p["/api/plugins/".len()..], parsed()),
            ("POST", "/api/editor/plugin/close") => return self.plugin_pages.close(),
            ("POST", "/api/editor/plugin/open") => {
                let v = parsed().unwrap_or_default();
                let (page, slot) = (v["page"].as_str().unwrap_or_default(), v["slot"].as_str().unwrap_or_default());
                // The saved profile says what the key is: the page is never chosen by the request.
                return match self.editor.action_at(page, slot) {
                    Some(action) => self.plugin_pages.open(page, slot, &action),
                    None => {
                        self.plugin_pages.close();
                        (404, json!({"error": "no such key"}).to_string())
                    }
                };
            }
            ("GET", "/api/editor/online") => Ok(self.online.state()),
            ("POST", p) if p.starts_with("/api/editor/online-") => match parsed() {
                Some(v) => return self.online_route(&p["/api/editor/online-".len()..], &v),
                None => return bad_json(),
            },
            ("GET", "/api/editor/profile") => {
                let ulanzi = self.status.lock().expect("status lock").profile_source == Some(crate::profile::Source::Ulanzi);
                return self.editor.get(ulanzi);
            }
            ("PUT", "/api/editor/profile") => return self.editor.put(body),
            ("POST", "/api/profile/import") => (self.import)().map(|r| json!({"pages": r.pages, "keys": r.keys, "icons": r.icons,
                "missing": r.missing, "backup": r.backup.is_some()})),
            ("GET", "/api/profiles") => Ok(json!({"profiles": crate::profile::library::list(&self.paths.deckd_dir)})),
            // `switch {id}`, `add {name}`, `rename {id, name}`, `delete {id}`.
            ("POST", p) if p.starts_with("/api/profiles/") => {
                use crate::profile::library;
                let Some(v) = parsed() else { return bad_json() };
                let (dir, text) = (&self.paths.deckd_dir, |k: &str| v[k].as_str().unwrap_or_default());
                let done = match &p["/api/profiles/".len()..] {
                    "switch" => library::switch(dir, text("id")),
                    "add" => library::add(dir, text("name")),
                    "rename" => library::rename(dir, text("id"), text("name")),
                    "delete" => library::delete(dir, text("id")),
                    _ => return (404, json!({"error": "no such page"}).to_string()),
                };
                match done {
                    Ok(()) => Ok(json!({"profiles": library::list(dir)})),
                    Err(e) => return (400, json!({"error": format!("{e:#}")}).to_string()),
                }
            }
            ("POST", "/api/log/open") => (self.open_log)().map(|()| json!({"ok": true})),
            ("POST", "/api/language") => match parsed().as_ref().and_then(|v| v["language"].as_str()).filter(|l| LANGUAGES.contains(l)) {
                Some(l) => std::fs::create_dir_all(&self.paths.deckd_dir)
                    .and_then(|()| std::fs::write(self.paths.deckd_dir.join(LANGUAGE_FILE), l))
                    .map(|()| { crate::config::set_language(l); json!({"language": l}) }).map_err(Into::into),
                None => return (400, json!({"error": "unknown language"}).to_string()),
            },
            ("POST", "/api/ulanzi/quit") => Ok(json!({"quit": (self.quit_ulanzi)()})),
            ("POST", "/api/discord/login") => match parsed() {
                Some(v) => return self.discord_login(&v),
                None => return bad_json(),
            },
            ("GET", "/api/discord/login") => Ok(json!(self.logins.discord.state())),
            ("GET", "/api/discord/devices") => Ok(self.devices_json()),
            ("POST", "/api/twitch/login") => match parsed() {
                Some(v) => return self.twitch_login(&v),
                None => return bad_json(),
            },
            ("GET", "/api/twitch/login") => Ok(json!(self.logins.twitch.state())),
            ("POST", "/api/done") => match parsed() {
                Some(v) => match crate::config::load_checked(&self.config_path()) {
                    // A hand-edited file with an error is not overwritten with defaults.
                    Err(e) => return (409, json!({"error": format!("deckd.toml has an error ({e}) – fix or delete it, then press Done again")}).to_string()),
                    Ok(_) => {
                        // Saving rewrites the file from its template: say which unknown settings go away.
                        let removed = std::fs::read_to_string(self.config_path()).map(|t| crate::config::unknown_keys(&t)).unwrap_or_default();
                        if !removed.is_empty() {
                            tracing::warn!("deckd.toml: removed unknown settings {}", removed.join(", "));
                        }
                        match self.done(&v) {
                            Ok(()) => return (299, json!({"ok": true, "removed": removed}).to_string()),
                            Err(e) => Err(e),
                        }
                    }
                },
                None => return bad_json(),
            },
            _ => return (404, json!({"error": "not found"}).to_string()),
        };
        match r {
            Ok(v) => (200, v.to_string()),
            Err(e) => {
                tracing::warn!("setup {method} {path}: {e:#}");
                (500, json!({"error": format!("{e:#}")}).to_string())
            }
        }
    }

    fn press(&mut self, v: Option<serde_json::Value>) -> (u16, String) {
        let v = v.unwrap_or_default();
        let (Some(page), Some(Ok(key))) = (v["page"].as_str(), v["slot"].as_str().map(crate::key::KeyId::parse)) else {
            return (400, json!({"error": "page and slot are required"}).to_string());
        };
        match self.editor.action_at(page, &key.to_string()) {
            None => (404, json!({"error": "no key there"}).to_string()),
            Some(a) if a.starts_with("com.ulanzi.ulanzideck.page.") => (400, json!({"error": "page keys are not tried"}).to_string()),
            Some(_) => {
                (self.press)(page, key);
                (200, json!({"ok": true}).to_string())
            }
        }
    }

    fn discord_login(&mut self, v: &serde_json::Value) -> (u16, String) {
        let (Some(id), Some(secret)) = (v["client_id"].as_str(), v["secret"].as_str()) else {
            return (400, json!({"error": "client_id and secret are required"}).to_string());
        };
        let (id, secret) = (id.to_string(), secret.to_string());
        let (job, outputs) = (self.logins.discord_job.clone(), self.logins.outputs.clone());
        let save = self.paths.deckd_dir.join("discord.bin");
        let started = self.logins.discord.start(vec![secret.clone()], move |p| {
            let (user, outs) = job(&id, &secret, &save, p).map_err(|e| anyhow::anyhow!(super::login::discord_error_text(&e)))?;
            *outputs.lock().expect("outputs lock") = outs;
            Ok(user)
        });
        started_reply(started)
    }

    fn twitch_login(&mut self, v: &serde_json::Value) -> (u16, String) {
        let Some(id) = v["client_id"].as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) else {
            return (400, json!({"error": "client_id is required"}).to_string());
        };
        let (job, save, cfg) = (self.logins.twitch_job.clone(), self.paths.deckd_dir.join("twitch.bin"), self.config_path());
        let started = self.logins.twitch.start(vec![], move |p| {
            let user = job(&id, &save, p)?;
            // The worker reads the Client ID from deckd.toml after the restart.
            let mut c = crate::config::load_checked(&cfg)
                .map_err(|e| anyhow::anyhow!("logged in, but deckd.toml has an error ({e}); fix it and log in again"))?;
            c.twitch.client_id = id;
            c.save(&cfg)?;
            Ok(user)
        });
        started_reply(started)
    }

    fn devices_json(&self) -> serde_json::Value {
        let parts = crate::config::load(&self.config_path()).discord.output_devices;
        let outs = self.logins.outputs.lock().expect("outputs lock").clone();
        json!(outs.into_iter().map(|(id, name)| {
            let selected = parts.iter().any(|p| !p.is_empty() && name.contains(p.as_str()));
            json!({"id": id, "name": name, "selected": selected})
        }).collect::<Vec<_>>())
    }

    fn config_path(&self) -> PathBuf {
        self.paths.deckd_dir.join("deckd.toml")
    }

    fn mcp_json(&self) -> serde_json::Value {
        json!({"on": crate::config::load(&self.config_path()).mcp.enabled, "exe": self.paths.installed_exe.display().to_string()})
    }

    fn set_mcp(&self, on: bool) -> anyhow::Result<()> {
        if on {
            // Assistants get the installed copy, as Claude Code does.
            self.copy_to_installed()?;
        }
        let mut c = crate::config::load_checked(&self.config_path()).map_err(anyhow::Error::msg)?;
        c.mcp.enabled = on;
        c.save(&self.config_path())
    }

    fn update_json(&self) -> serde_json::Value {
        let u = crate::config::load(&self.config_path()).update;
        json!({"current": self.update.current(), "latest": self.update.found(), "check": u.check, "later": u.later})
    }

    fn edit_update(&self, f: impl FnOnce(&mut crate::config::UpdateCfg)) -> anyhow::Result<()> {
        let mut c = crate::config::load_checked(&self.config_path()).map_err(anyhow::Error::msg)?;
        f(&mut c.update);
        c.save(&self.config_path())
    }

    fn deck_json(&self) -> serde_json::Value {
        json!({"off": crate::config::load(&self.config_path()).deck.off_with_pc})
    }

    fn set_deck_off(&self, off: bool) -> anyhow::Result<()> {
        let mut c = crate::config::load_checked(&self.config_path()).map_err(anyhow::Error::msg)?;
        c.deck.off_with_pc = off;
        c.save(&self.config_path())
    }

    fn status_json(&mut self) -> serde_json::Value {
        let status = self.status.lock().expect("status lock").clone();
        let c = crate::config::load(&self.config_path());
        json!({
            "status": status,
            "profile": (self.profile)(),
            "autostart": crate::install::is_installed(&self.paths.run_key),
            "detailed_log": crate::log::detailed(),
            "language": std::fs::read_to_string(self.paths.deckd_dir.join(LANGUAGE_FILE)).ok()
                .map(|l| l.trim().to_string()).filter(|l| LANGUAGES.contains(&l.as_str())).unwrap_or_else(|| "en".into()),
            "config": {
                "clock_folder": c.clock.folder,
                "discord_output_devices": c.discord.output_devices,
                "twitch_client_id": c.twitch.client_id,
            },
        })
    }

    /// Puts the running exe in the installed place; false if it already runs from there.
    fn copy_to_installed(&self) -> anyhow::Result<bool> {
        let p = &self.paths;
        let norm = |x: &std::path::Path| x.display().to_string().trim_start_matches(r"\\?\").to_lowercase();
        if norm(&p.current_exe) == norm(&p.installed_exe) {
            return Ok(false);
        }
        let dir = p.installed_exe.parent().context("no folder for the installed exe")?;
        std::fs::create_dir_all(dir)?;
        // Claude Code may be running the old copy: it cannot be overwritten, only renamed. Earlier ones go
        // as soon as nothing runs them.
        for old in std::fs::read_dir(dir)?.flatten() {
            if old.file_name().to_string_lossy().contains(".replaced-") {
                let _ = std::fs::remove_file(old.path());
            }
        }
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let aside = p.installed_exe.with_extension(format!("replaced-{stamp}.exe"));
        let renamed = p.installed_exe.exists() && std::fs::rename(&p.installed_exe, &aside).is_ok();
        std::fs::copy(&p.current_exe, &p.installed_exe).inspect_err(|_| {
            if renamed {
                let _ = std::fs::rename(&aside, &p.installed_exe);
            }
        })?;
        Ok(true)
    }

    fn autostart(&mut self, on: bool) -> anyhow::Result<serde_json::Value> {
        let backup = self.paths.deckd_dir.join("ulanzi-run.txt");
        if !on {
            crate::install::uninstall(&self.paths.run_key, &backup)?;
            return Ok(json!({"autostart": false}));
        }
        let moved = self.copy_to_installed()?;
        let p = &self.paths;
        crate::install::install(&p.run_key, &p.installed_exe, &backup)?;
        // Running from Downloads etc.: deckd restarts from the installed copy after "Done".
        if moved {
            (self.on_copied)(p.installed_exe.clone());
        }
        Ok(json!({"autostart": true, "restart_from": moved.then(|| p.installed_exe.display().to_string())}))
    }

    /// `{"op": "add-folder"|"add-file"|"remove"|"hide"|"show", "pack"}`: answers the new list of local sources;
    /// an added picture is answered with its place in the profile instead.
    /// `{"op": "github", "url"}` starts a download, "cancel" stops it.
    fn library(&mut self, v: &serde_json::Value) -> (u16, String) {
        let pack = v["pack"].as_str().unwrap_or_default();
        let mut added = None;
        let done = match v["op"].as_str().unwrap_or_default() {
            "add-folder" => match (self.pick)("folder") {
                Ok(Some(path)) => self.editor.library.add_folder(&path).map(|id| added = Some(id)),
                Ok(None) => Ok(()),
                Err(e) => Err(e),
            },
            "remove" => self.editor.library.remove(pack),
            "add-file" => match (self.pick)("add") {
                Ok(Some(path)) if super::icons::is_picture(&path) => {
                    return self.editor.add_icon(json!({"file": path}).to_string().as_bytes());
                }
                Ok(Some(path)) => super::import::file(&path, self.editor.library.base()).map(|id| added = Some(id)),
                Ok(None) => Ok(()),
                Err(e) => Err(e),
            },
            "github" => {
                let dir = self.editor.library.base().to_path_buf();
                self.editor.job.start(v["url"].as_str().unwrap_or_default(), &dir)
            }
            "cancel" => {
                self.editor.job.cancel();
                Ok(())
            }
            "hide" => self.editor.library.hide(pack, true),
            "show" => self.editor.library.hide(pack, false),
            _ => return (400, json!({"error": "unknown operation"}).to_string()),
        };
        match done {
            Ok(()) => (200, json!({"packs": self.editor.library.list(), "added": added}).to_string()),
            Err(e) => (400, json!({"error": format!("{e:#}")}).to_string()),
        }
    }

    /// Everything about the online icon sets that is asked with a body.
    fn online_route(&mut self, what: &str, v: &serde_json::Value) -> (u16, String) {
        let failed = |code: u16, e: String| (code, json!({"error": e}).to_string());
        let set = v["set"].as_str().unwrap_or_default();
        if what != "cancel" && !super::online::SETS.iter().any(|s| s.id == set) {
            return failed(400, "no such icon set".into());
        }
        let (fg, bg) = (v["fg"].as_str().unwrap_or_default(), v["bg"].as_str().unwrap_or_default());
        if matches!(what, "data" | "icon") && !super::online::is_colours(fg, bg) {
            return failed(400, "not a colour".into());
        }
        let ok = |v: serde_json::Value| (200, v.to_string());
        match what {
            "index" => match self.online.index(set) {
                Ok(ids) => ok(json!({"icons": ids})),
                Err(e) => failed(502, format!("{e:#}")),
            },
            "data" => {
                use base64::Engine;
                let ids: Vec<String> = v["ids"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(str::to_string)).collect();
                let pictures: std::collections::BTreeMap<String, String> = self.online.fetch(set, &ids).into_iter()
                    .filter_map(|(id, svg)| {
                        let svg = super::online::colour(&svg, fg, bg).ok()?;
                        Some((id, format!("data:image/svg+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(svg))))
                    })
                    .collect();
                ok(json!(pictures))
            }
            "icon" => {
                // Before downloading: without an own profile there is nowhere to put it.
                if !self.editor.has_profile() {
                    return failed(409, "take the profile over first".into());
                }
                let id = v["id"].as_str().unwrap_or_default().to_string();
                match self.online.fetch(set, std::slice::from_ref(&id)).remove(&id) {
                    Some(svg) => match super::online::colour(&svg, fg, bg) {
                        Ok(picture) => self.editor.add_picture(&picture),
                        Err(e) => failed(502, format!("{e:#}")),
                    },
                    None => failed(502, "the icon cannot be downloaded".into()),
                }
            }
            "download" => match self.online.start(set) {
                Ok(()) => ok(json!({"started": true})),
                Err(e) => failed(409, format!("{e:#}")),
            },
            "cancel" => {
                self.online.cancel();
                ok(json!({}))
            }
            "delete" => match self.online.remove(set) {
                Ok(()) => ok(json!({})),
                Err(e) => failed(409, format!("{e:#}")),
            },
            _ => failed(404, "not found".into()),
        }
    }

    fn done(&mut self, v: &serde_json::Value) -> anyhow::Result<()> {
        let mut c = crate::config::load_checked(&self.config_path()).map_err(anyhow::Error::msg)?;
        if let Some(f) = v["clock_folder"].as_str() {
            c.clock.folder = f.to_string();
        }
        if let Some(list) = v["discord_output_devices"].as_array() {
            c.discord.output_devices = list.iter().filter_map(|d| d.as_str().map(str::to_string)).collect();
        }
        if let Some(id) = v["twitch_client_id"].as_str() {
            c.twitch.client_id = id.trim().to_string();
        }
        c.save(&self.config_path())?;
        std::fs::write(self.paths.deckd_dir.join(super::SETUP_DONE), b"")?;
        Ok(())
    }
}

fn started_reply(started: bool) -> (u16, String) {
    if started { (200, json!({"started": true}).to_string()) } else { (409, json!({"error": "a login is already running"}).to_string()) }
}

fn bad_json() -> (u16, String) {
    (400, json!({"error": "expected a JSON object"}).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    struct Env {
        dir: PathBuf,
        run_key: String,
    }
    #[test]
    fn extra_actions_count_for_the_setup_sections() {
        let mut p = crate::profile::ulanzi::load_active(std::path::Path::new("tests/fixtures/ulanzi")).unwrap();
        for k in p.pages.values_mut().flat_map(|pg| pg.keys.values_mut()) {
            k.action = "com.ulanzi.ulanzideck.system.open".into();
        }
        let key = p.pages.values_mut().flat_map(|pg| pg.keys.values_mut()).next().unwrap();
        let extra = |a: &str| Some(crate::profile::Extra { action: a.into(), param: serde_json::json!({}) });
        key.double = extra(&format!("{}.mute", crate::actions::DISCORD));
        key.long = extra("com.ulanzi.ulanzideck.obsstudio.replaybuffersave");
        let info = ProfileInfo::of(&p);
        assert_eq!((info.discord_keys, info.obs_keys, info.clip_key), (1, 1, true));
    }

    impl Env {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("deckd-api-{}-{tag}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Env { dir, run_key: format!(r"Software\deckd-test-{}-api{tag}\Run", std::process::id()) }
        }
        fn api(&self) -> Api {
            let fixture = crate::profile::ulanzi::load_active(std::path::Path::new("tests/fixtures/ulanzi")).unwrap();
            let info = ProfileInfo::of(&fixture);
            std::fs::write(self.dir.join("current.exe"), b"exe").unwrap();
            Api {
                status: Shared::default(),
                paths: Paths {
                    deckd_dir: self.dir.join("cfg"),
                    run_key: self.run_key.clone(),
                    current_exe: self.dir.join("current.exe"),
                    installed_exe: self.dir.join("installed").join("deckd.exe"),
                },
                profile: Box::new(move || Some(info.clone())),
                quit_ulanzi: Box::new(|| true),
                on_copied: Box::new(|_| {}),
                make_report: Box::new(|| anyhow::bail!("no report in tests")),
                import: Box::new(|| anyhow::bail!("no import in tests")),
                open_log: Box::new(|| Ok(())),
                editor: crate::setup::editor::Editor::new(self.dir.join("cfg").join("profile"), self.dir.join("packs")),
                lists: crate::setup::lists::Lists { obs: Box::new(|| None), audio: Box::new(|| Ok(vec![])), discord: Default::default() },
                pick: Box::new(|_| anyhow::bail!("no dialog in tests")),
                update: crate::update::Updater::with("http://127.0.0.1:9".into(), "0.1.0"),
                online: crate::setup::online::Online::with(self.dir.join("icon-cache"), self.dir.join("icon-packs"),
                    "http://127.0.0.1:9/".into(), "http://127.0.0.1:9/".into(), 1 << 20),
                press: Box::new(|_, _| {}),
                plugin_pages: crate::setup::plugin_page::PluginPages::new(self.dir.join("plugins"), Box::new(|_| Err("nodeck"))),
                plugins: crate::setup::plugins::PluginPanel::new(self.dir.clone(), self.dir.join("ulanzi-plugins"), std::sync::Arc::new(|_| None),
                    crate::plugins::market::Market::with("http://127.0.0.1:9/u".into(), "http://127.0.0.1:9/c".into(), |_| false)),
                logins: Logins::default(),
                voice: self.panel(Default::default()),
                claude: self.dir.join("claude").join("settings.json"),
            }
        }
        fn panel(&self, asked: Asked) -> crate::setup::voice::VoicePanel {
            use crate::voice::devices::tests::{Fake, MIC};
            crate::setup::voice::VoicePanel {
                devices: Box::new(Fake::with(MIC.0)),
                ask: Box::new(move |a| asked.lock().unwrap().push(a)),
                state: Box::new(Default::default),
            }
        }
    }
    type Asked = std::sync::Arc<std::sync::Mutex<Vec<crate::setup::voice::Ask>>>;
    impl Drop for Env {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
            let parent = self.run_key.trim_end_matches(r"\Run");
            let _ = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).delete_subkey_all(parent);
        }
    }

    fn json(r: (u16, String)) -> (u16, Value) {
        (r.0, serde_json::from_str(&r.1).unwrap_or(Value::Null))
    }

    #[test]
    fn claude_connect_uses_the_installed_copy() {
        let e = Env::new("claude-copy");
        let mut api = e.api();
        std::fs::write(&api.paths.current_exe, b"newer").unwrap();
        assert_eq!(api.handle("POST", "/api/claude", br#"{"on":true}"#).0, 200);
        assert_eq!(std::fs::read(&api.paths.installed_exe).unwrap(), b"newer");
        let settings = std::fs::read_to_string(&api.claude).unwrap();
        assert!(settings.contains("installed/deckd.exe") && !settings.contains("current.exe"), "{settings}");
    }

    #[test]
    fn a_running_installed_exe_is_replaced() {
        use std::os::windows::fs::OpenOptionsExt;
        let e = Env::new("claude-locked");
        let mut api = e.api();
        std::fs::create_dir_all(api.paths.installed_exe.parent().unwrap()).unwrap();
        std::fs::write(&api.paths.installed_exe, b"old").unwrap();
        std::fs::write(&api.paths.current_exe, b"newer").unwrap();
        // As a running exe: it can be renamed, but not written (share read and delete only).
        let _running = std::fs::OpenOptions::new().read(true).share_mode(1 | 4).open(&api.paths.installed_exe).unwrap();
        let (code, v) = json(api.handle("POST", "/api/autostart", br#"{"on":true}"#));
        assert_eq!(code, 200, "{v}");
        assert_eq!(std::fs::read(&api.paths.installed_exe).unwrap(), b"newer");
    }

    #[test]
    fn claude_api_connects() {
        let e = Env::new("claude");
        let mut api = e.api();
        std::fs::write(&api.paths.current_exe, b"x").unwrap();
        let (code, v) = json(api.handle("GET", "/api/claude", b""));
        assert_eq!((code, v["found"].as_bool(), v["connected"].as_bool()), (200, Some(false), Some(false)));
        let (code, v) = json(api.handle("POST", "/api/claude", br#"{"on":true}"#));
        assert_eq!((code, v["found"].as_bool(), v["connected"].as_bool()), (200, Some(true), Some(true)));
        let (_, v) = json(api.handle("POST", "/api/claude", br#"{"on":false}"#));
        assert_eq!(v["connected"], false);
        assert_eq!(api.handle("POST", "/api/claude", b"{}").0, 400);
    }

    #[test]
    fn deck_off_switch() {
        let e = Env::new("deckoff");
        let mut api = e.api();
        assert_eq!(json(api.handle("GET", "/api/deck", b"")).1["off"], false, "default: as before");
        assert_eq!(json(api.handle("POST", "/api/deck", br#"{"off":true}"#)).1["off"], true);
        assert!(crate::config::load(&api.config_path()).deck.off_with_pc);
        assert_eq!(json(api.handle("POST", "/api/deck", br#"{"off":false}"#)).1["off"], false);
        assert_eq!(api.handle("POST", "/api/deck", b"{}").0, 400);
    }

    #[test]
    fn mcp_switch() {
        let e = Env::new("mcp");
        let mut api = e.api();
        std::fs::write(&api.paths.current_exe, b"x").unwrap();
        let (code, v) = json(api.handle("GET", "/api/mcp", b""));
        assert_eq!((code, v["on"].as_bool()), (200, Some(false)));
        assert!(v["exe"].as_str().unwrap().ends_with("deckd.exe"), "{v}");
        let (code, v) = json(api.handle("POST", "/api/mcp", br#"{"on":true}"#));
        assert_eq!((code, v["on"].as_bool()), (200, Some(true)), "{v}");
        // The assistant starts the installed copy.
        assert_eq!(std::fs::read(&api.paths.installed_exe).unwrap(), b"x");
        assert!(crate::config::load(&api.config_path()).mcp.enabled);
        assert_eq!(json(api.handle("POST", "/api/mcp", br#"{"on":false}"#)).1["on"], false);
        assert_eq!(api.handle("POST", "/api/mcp", b"{}").0, 400);
    }

    #[test]
    fn voice_api_lists_microphones_without_the_cable() {
        use crate::voice::devices::tests::MIC;
        let e = Env::new("vl");
        let (code, v) = json(e.api().handle("GET", "/api/voice", b""));
        assert_eq!((code, &v["cable"], &v["enabled"]), (200, &serde_json::json!(true), &serde_json::json!(false)));
        assert_eq!(v["microphones"], serde_json::json!([{"value": MIC.0, "label": MIC.1}]));
        assert_eq!(v["default_microphone"], MIC.0);
    }

    #[test]
    fn voice_api_refuses_cable_or_unknown_microphone() {
        use crate::voice::devices::tests::CABLE_OUT;
        let e = Env::new("vr");
        let asked = Asked::default();
        let mut api = e.api();
        api.voice = e.panel(asked.clone());
        for body in [serde_json::json!({"microphone": CABLE_OUT.0}), serde_json::json!({"microphone": "{nothing}"}), serde_json::json!({"enabled": true})] {
            assert_eq!(api.handle("POST", "/api/voice", body.to_string().as_bytes()).0, 400, "{body}");
        }
        assert!(asked.lock().unwrap().is_empty());
    }

    #[test]
    fn voice_api_saves_and_signals() {
        use crate::setup::voice::Ask;
        use crate::voice::devices::tests::MIC;
        let e = Env::new("vs");
        let asked = Asked::default();
        let mut api = e.api();
        api.voice = e.panel(asked.clone());
        let (code, v) = json(api.handle("POST", "/api/voice", serde_json::json!({"enabled": true, "microphone": MIC.0}).to_string().as_bytes()));
        assert_eq!((code, &v["enabled"], &v["microphone"]), (200, &serde_json::json!(true), &serde_json::json!(MIC.0)));
        assert!(crate::config::load(&e.dir.join("cfg").join("deckd.toml")).voice.enabled);
        assert_eq!(api.handle("POST", "/api/voice/monitor", br#"{"on":true}"#).0, 200);
        assert_eq!(*asked.lock().unwrap(), [Ask::Reload, Ask::Monitor(true)]);
    }

    #[test]
    fn voice_api_tries_a_mod_and_refuses_unknown_ones() {
        use crate::setup::voice::Ask;
        use crate::voice::Mod;
        let e = Env::new("vt");
        let asked = Asked::default();
        let mut api = e.api();
        api.voice = e.panel(asked.clone());
        assert_eq!(api.handle("POST", "/api/voice/mod", br#"{"mod":"demon"}"#).0, 200);
        assert_eq!(api.handle("POST", "/api/voice/mod", br#"{"mod":null}"#).0, 200);
        assert_eq!(api.handle("POST", "/api/voice/mod", br#"{"mod":"normal"}"#).0, 400);
        assert_eq!(api.handle("POST", "/api/voice/mod", br#"{}"#).0, 400);
        assert_eq!(*asked.lock().unwrap(), [Ask::Mod(Some(Mod::Demon)), Ask::Mod(None)]);
        let (_, v) = json(api.handle("GET", "/api/voice", b""));
        assert_eq!(v["mods"].as_array().unwrap().len(), 10);
    }

    #[test]
    fn voice_api_remembers_the_speakers_while_there_is_no_cable() {
        use crate::voice::devices::tests::{Fake, MIC};
        let e = Env::new("vm");
        let mut api = e.api();
        let mut none = Fake::with(MIC.0);
        none.capture = vec![MIC];
        none.render.truncate(1);
        api.voice.devices = Box::new(none);
        api.handle("GET", "/api/voice", b"");
        let c = crate::config::load(&e.dir.join("cfg").join("deckd.toml")).voice;
        assert_eq!((c.playback_before.as_str(), c.microphone.as_str()), ("{0.0.0.00000000}.{sp}", MIC.0));
        assert_eq!(api.handle("POST", "/api/voice/cable", b"{}").0, 404, "deckd installs nothing itself");
    }

    #[test]
    fn voice_api_configures_a_cable_installed_by_hand() {
        use crate::voice::devices::{tests::{Fake, CABLE_IN, CABLE_OUT, MIC}, Devices};
        let e = Env::new("vh");
        let mut api = e.api();
        let mut none = Fake::with(MIC.0);
        none.capture = vec![MIC];
        none.render.truncate(1);
        api.voice.devices = Box::new(none);
        api.handle("GET", "/api/voice", b"");
        let stolen = Fake::with(CABLE_OUT.0);
        stolen.set_default(CABLE_IN.0).unwrap();
        api.voice.devices = Box::new(stolen);
        // The page leaves the pending list alone; deckd's watcher gives the devices back.
        api.handle("GET", "/api/voice", b"");
        let toml = e.dir.join("cfg").join("deckd.toml");
        assert!(!crate::config::load(&toml).voice.playback_before.is_empty());
        crate::voice::cable::repair(api.voice.devices.as_ref(), &toml, &mut None, std::time::Duration::ZERO);
        let (_, v) = json(api.handle("GET", "/api/voice", b""));
        assert_eq!((&v["cable"], &v["default_microphone"], &v["microphone"]), (&serde_json::json!(true), &serde_json::json!(MIC.0), &serde_json::json!(MIC.0)));
        assert_eq!(api.voice.devices.default_render().as_deref(), Some("{0.0.0.00000000}.{sp}"));
    }

    #[test]
    fn done_keeps_voice_settings() {
        use crate::voice::devices::tests::MIC;
        let e = Env::new("vd");
        let mut api = e.api();
        api.handle("POST", "/api/voice", serde_json::json!({"enabled": true, "microphone": MIC.0}).to_string().as_bytes());
        assert_eq!(api.handle("POST", "/api/done", br#"{"clock_folder":"X"}"#).0, 299);
        let c = crate::config::load(&e.dir.join("cfg").join("deckd.toml"));
        assert_eq!((c.voice.enabled, c.voice.microphone.as_str()), (true, MIC.0));
    }

    #[test]
    fn status_lists_profile_features() {
        let e = Env::new("s");
        let (code, v) = json(e.api().handle("GET", "/api/status", b""));
        assert_eq!(code, 200);
        assert_eq!(v["profile"]["discord_keys"], 11, "10 on the Discord page + Discord Mic on the start page");
        assert!(v["profile"]["obs_keys"].as_u64().unwrap() > 0);
        assert_eq!(v["profile"]["clip_key"], true);
        assert!(v["profile"]["folders"].as_array().unwrap().iter().any(|f| f == "Dashboard"));
        assert_eq!(v["autostart"], false);
        assert_eq!(v["config"]["clock_folder"], "Dashboard");
        assert_eq!(v["status"]["deck"]["state"], "off");
    }

    #[test]
    fn done_reports_removed_unknown_keys() {
        let e = Env::new("k");
        let p = e.dir.join("cfg").join("deckd.toml");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "[clock]\nfolder = \"D\"\n[extra]\nx = 1\n").unwrap();
        let (code, v) = json(e.api().handle("POST", "/api/done", b"{}"));
        assert_eq!(code, 299);
        assert_eq!(v["removed"], serde_json::json!(["extra.x"]));
    }

    #[test]
    fn list_and_pick_routes() {
        let e = Env::new("ls");
        let mut api = e.api();
        assert_eq!(api.handle("GET", "/api/editor/list/nothing", b"").0, 404);
        let (code, v) = json(api.handle("GET", "/api/editor/list/obs.scenes", b""));
        assert_eq!((code, &v["error"]), (200, &json!("obs")));
        api.pick = Box::new(|kind| Ok((kind == "sound").then(|| PathBuf::from(r"C:\\x.mp3"))));
        let (code, v) = json(api.handle("POST", "/api/editor/pick", br#"{"kind":"sound"}"#));
        assert_eq!((code, &v["path"]), (200, &json!(r"C:\\x.mp3")));
        assert!(json(api.handle("POST", "/api/editor/pick", br#"{"kind":"program"}"#)).1["path"].is_null(), "cancelled");
        assert_eq!(api.handle("POST", "/api/editor/pick", br#"{"kind":"secrets"}"#).0, 400);
    }

    #[test]
    fn update_routes() {
        let e = Env::new("update");
        let mut api = e.api();
        assert_eq!(json(api.handle("GET", "/api/update", b"")).1, serde_json::json!({"current": "0.1.0", "latest": null, "check": true, "later": ""}));
        assert_eq!(json(api.handle("POST", "/api/update/setting", br#"{"check":false}"#)).1["check"], false);
        assert!(!crate::config::load(&api.config_path()).update.check);
        assert_eq!(api.handle("POST", "/api/update/setting", b"{}").0, 400);
        assert_eq!(api.handle("POST", "/api/update/later", b"{}").0, 400, "nothing on offer");
        api.update.pretend_found("0.2.0");
        let v = json(api.handle("POST", "/api/update/later", b"{}")).1;
        assert_eq!((v["latest"].as_str(), v["later"].as_str()), (Some("0.2.0"), Some("0.2.0")));
        assert_eq!(crate::config::load(&api.config_path()).update.later, "0.2.0");
        assert_eq!(api.handle("POST", "/api/update/check", b"{}").0, 500, "nothing listens there");
        assert_eq!(api.handle("POST", "/api/update/finish", b"{}").0, 400, "nothing installed yet");
        assert_eq!(api.handle("POST", "/api/update/install", b"{}").0, 200);
        let mut p = Value::Null;
        for _ in 0..2000 {
            p = json(api.handle("GET", "/api/update/progress", b"")).1;
            if p["running"] == false {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(p["error"].is_string() && p["installed"].is_null(), "{p}");
        assert_eq!(std::fs::read(e.dir.join("current.exe")).unwrap(), b"exe");
    }

    #[test]
    fn library_routes() {
        let e = Env::new("libr");
        let mine = e.dir.join("mine");
        std::fs::create_dir_all(&mine).unwrap();
        std::fs::write(mine.join("a.png"), b"\x89PNG\r\n\x1a\n1").unwrap();
        let mut api = e.api();
        let chosen = mine.clone();
        api.pick = Box::new(move |kind| {
            assert_eq!(kind, "folder");
            Ok(Some(chosen.clone()))
        });
        let (code, v) = json(api.handle("POST", "/api/editor/library", br#"{"op":"add-folder"}"#));
        assert_eq!(code, 200, "{v}");
        let id = v["added"].as_str().unwrap().to_string();
        let (_, d) = json(api.handle("POST", "/api/editor/icon-data", serde_json::json!({"pack": id, "ids": ["a.png"]}).to_string().as_bytes()));
        assert!(d["a.png"].as_str().unwrap().starts_with("data:image/png"), "{d}");
        let (code, v) = json(api.handle("POST", "/api/editor/library", serde_json::json!({"op": "remove", "pack": id}).to_string().as_bytes()));
        assert_eq!((code, &v["packs"]), (200, &serde_json::json!([])));
        assert_eq!(api.handle("POST", "/api/editor/library", br#"{"op":"remove","pack":"u:x"}"#).0, 400);
        assert_eq!(api.handle("POST", "/api/editor/library", br#"{"op":"format"}"#).0, 400);
        std::fs::create_dir_all(e.dir.join("cfg/profile")).unwrap();
        std::fs::write(e.dir.join("cfg/profile/profile.json"), "{}").unwrap();
        let (code, v) = json(api.handle("POST", "/api/editor/screen-picture", br#"{"kind":"standby","data":"data:image/jpeg;base64,/9j/2Q=="}"#));
        assert!(code == 200 && v["icon"].as_str().unwrap().ends_with(".jpg"), "{v}");
        for bad in [r#"{"kind":"standby","data":"data:image/png;base64,iVBORw0KGgo="}"#, r#"{"kind":"background","data":"data:image/png;base64,TVo="}"#, r#"{"kind":"x"}"#] {
            assert_eq!(api.handle("POST", "/api/editor/screen-picture", bad.as_bytes()).0, 400, "{bad}");
        }
        assert_eq!(api.handle("POST", "/api/editor/library", br#"{"op":"take","pack":"u:x"}"#).0, 400);
        let file = e.dir.join("My Pack.streamDeckIconPack");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
        w.start_file("a.png", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut w, b"\x89PNG\r\n\x1a\n1").unwrap();
        w.finish().unwrap();
        api.pick = Box::new(move |kind| {
            assert_eq!(kind, "add");
            Ok(Some(file.clone()))
        });
        let (code, v) = json(api.handle("POST", "/api/editor/library", br#"{"op":"add-file"}"#));
        assert_eq!((code, &v["added"]), (200, &serde_json::json!("o:My Pack")), "{v}");
        let picture = e.dir.join("p.png");
        std::fs::write(&picture, b"\x89PNG\r\n\x1a\n1").unwrap();
        std::fs::create_dir_all(e.dir.join("cfg/profile")).unwrap();
        std::fs::write(e.dir.join("cfg/profile/profile.json"), "{}").unwrap();
        api.pick = Box::new(move |_| Ok(Some(picture.clone())));
        let (code, v) = json(api.handle("POST", "/api/editor/library", br#"{"op":"add-file"}"#));
        assert!(code == 200 && v["icon"].as_str().unwrap().starts_with("icons/"), "a picture goes onto the key: {v}");
        assert_eq!(api.handle("POST", "/api/editor/library", br#"{"op":"github","url":"https://evil.example/a/b"}"#).0, 400);
        assert_eq!(json(api.handle("GET", "/api/editor/library", b"")).1["running"], false);
    }

    #[test]
    fn online_icons() {
        let e = Env::new("on");
        std::fs::create_dir_all(e.dir.join("icon-cache")).unwrap();
        std::fs::write(e.dir.join("icon-cache/lucide-1.87.0-index.json"), r#"["airplay"]"#).unwrap();
        std::fs::write(e.dir.join("icon-cache/lucide-1.87.0-airplay.svg"), r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor"><path d="M1 1"/></svg>"#).unwrap();
        let mut api = e.api();
        let mut post = |path: &str, body: serde_json::Value| json(api.handle("POST", &format!("/api/editor/{path}"), body.to_string().as_bytes()));
        let one = serde_json::json!({"set": "lucide", "id": "airplay", "fg": "#ff0000", "bg": ""});
        assert_eq!(post("online-index", serde_json::json!({"set": "lucide"})).1["icons"], serde_json::json!(["airplay"]));
        assert_eq!(post("online-index", serde_json::json!({"set": "nope"})).0, 400);
        let (_, d) = post("online-data", serde_json::json!({"set": "lucide", "ids": ["airplay"], "fg": "#ff0000", "bg": ""}));
        assert!(d["airplay"].as_str().unwrap().starts_with("data:image/svg+xml;base64,"), "{d}");
        assert_eq!(post("online-data", serde_json::json!({"set": "lucide", "ids": ["airplay"], "fg": "red"})).0, 400);
        assert_eq!(post("online-icon", one.clone()).0, 409, "no own profile yet");
        std::fs::create_dir_all(e.dir.join("cfg/profile")).unwrap();
        std::fs::write(e.dir.join("cfg/profile/profile.json"), "{}").unwrap();
        let (code, v) = post("online-icon", one);
        assert_eq!(code, 200, "{v}");
        let stored = std::fs::read_to_string(e.dir.join("cfg/profile").join(v["icon"].as_str().unwrap())).unwrap();
        assert!(stored.contains(r##"stroke="#ff0000""##), "{stored}");
        assert_eq!(post("online-icon", serde_json::json!({"set": "lucide", "id": "other", "fg": "#ff0000", "bg": ""})).0, 502);
        assert_eq!(post("online-delete", serde_json::json!({"set": "lucide"})).0, 200);
        assert_eq!(post("online-delete", serde_json::json!({"set": ".."})).0, 400);
        assert_eq!(post("online-download", serde_json::json!({"set": "nope"})).0, 400);
        assert_eq!(post("online-cancel", serde_json::json!({})).0, 200);
        let (code, v) = json(api.handle("GET", "/api/editor/online", b""));
        assert_eq!((code, v.as_array().unwrap().len(), &v[2]["licence"]), (200, 3, &serde_json::json!("CC0")));
    }

    #[test]
    fn icon_routes() {
        let e = Env::new("ic");
        let mut api = e.api();
        assert_eq!(json(api.handle("GET", "/api/editor/packs", b"")).0, 200);
        let pic = e.dir.join("p.png");
        std::fs::write(&pic, b"\x89PNG\r\n\x1a\n1").unwrap();
        let body = serde_json::json!({"file": pic}).to_string();
        assert_eq!(api.handle("POST", "/api/editor/icon", body.as_bytes()).0, 409, "no own profile yet");
        std::fs::create_dir_all(e.dir.join("cfg/profile")).unwrap();
        std::fs::write(e.dir.join("cfg/profile/profile.json"), "{}").unwrap();
        let (code, v) = json(api.handle("POST", "/api/editor/icon", body.as_bytes()));
        assert_eq!(code, 200, "{v}");
        let icon = v["icon"].as_str().unwrap().to_string();
        let (_, d) = json(api.handle("POST", "/api/editor/icon-data", serde_json::json!({"icons": [icon]}).to_string().as_bytes()));
        assert!(d[&icon].as_str().unwrap().starts_with("data:image/png;base64,"));
        assert_eq!(api.handle("POST", "/api/editor/icon", br#"{"pack":"..","id":"x.png"}"#).0, 400);
        assert_eq!(api.handle("POST", "/api/editor/icon", br#"{}"#).0, 400);
    }

    #[test]
    fn press_refuses_navigation() {
        let e = Env::new("pr");
        let mut api = e.api();
        let pressed = Arc::new(Mutex::new(Vec::new()));
        let p2 = pressed.clone();
        api.press = Box::new(move |page, key| p2.lock().unwrap().push((page.to_string(), key.to_string())));
        std::fs::create_dir_all(e.dir.join("cfg/profile")).unwrap();
        std::fs::write(e.dir.join("cfg/profile/profile.json"), r#"{"pages":{"a":{"keys":{
            "0_0":{"action":"com.ulanzi.ulanzideck.page.folder"},"1_0":{"action":"com.ulanzi.ulanzideck.page.back"},
            "2_0":{"action":"com.ulanzi.ulanzideck.system.open"}}}}}"#).unwrap();
        let mut press = |slot: &str| api.handle("POST", "/api/editor/press", json!({"page": "a", "slot": slot}).to_string().as_bytes()).0;
        assert_eq!([press("0_0"), press("1_0"), press("4_1"), press("zz")], [400, 400, 404, 400]);
        assert_eq!(press("2_0"), 200);
        assert_eq!(*pressed.lock().unwrap(), [("a".to_string(), "2_0".to_string())]);
    }

    #[test]
    fn plugin_routes_check_what_they_are_given() {
        let e = Env::new("api-plugins");
        let mut api = e.api();
        assert_eq!(api.handle("GET", "/api/plugins", b"").0, 200);
        assert_eq!(api.handle("POST", "/api/plugins/enable", br#"{"id":"nope","on":true}"#).0, 400);
        assert_eq!(api.handle("POST", "/api/plugins/enable", br#"{"id":"nope"}"#).0, 400);
        assert_eq!(api.handle("POST", "/api/plugins/remove", br#"{"id":"..\\.."}"#).0, 400);
        assert_eq!(api.handle("POST", "/api/plugins/install", br#"{"source":"ulanzi","id":"https://evil"}"#).0, 400);
        assert_eq!(api.handle("POST", "/api/plugins/nothing", b"{}").0, 404);
        let (code, v) = json(api.handle("POST", "/api/plugins/pictures", br#"{"want":[{"source":"ulanzi","id":"https://evil","which":"icon"}]}"#));
        assert_eq!((code, v["ulanzi https://evil icon"].as_str()), (200, Some("")));
        assert_eq!(api.handle("POST", "/api/plugins/enable", b"[").0, 400);
    }

    #[test]
    fn a_gone_key_takes_its_plugin_page_along() {
        let e = Env::new("gone-page");
        let mut api = e.api();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        api.plugin_pages = crate::setup::plugin_page::PluginPages::new(e.dir.join("plugins"), Box::new(move |a| { log.lock().unwrap().push(a); Ok((vec![], serde_json::Value::Null)) }));
        assert_eq!(api.handle("POST", "/api/editor/plugin/open", br#"{"page":"no","slot":"0_0"}"#).0, 404);
        assert_eq!(*asked.lock().unwrap(), [crate::setup::plugin_page::Ask::Close]);
    }

    #[test]
    fn catalog_route() {
        let e = Env::new("cat");
        let (code, v) = json(e.api().handle("GET", "/api/editor/catalog", b""));
        assert_eq!(code, 200);
        assert!(v.as_array().unwrap().iter().any(|a| a["id"] == "com.ulanzi.ulanzideck.page.folder"));
    }

    #[test]
    fn profile_language_and_log_routes() {
        let e = Env::new("prof");
        let mut api = e.api();
        let own = crate::profile::own_file(&e.dir.join("cfg"));
        std::fs::create_dir_all(own.parent().unwrap()).unwrap();
        std::fs::write(own, r#"{"name":"Main"}"#).unwrap();
        let (code, v) = json(api.handle("POST", "/api/profiles/add", br#"{"name":"Two"}"#));
        assert_eq!((code, &v["profiles"][0]["name"], &v["profiles"][1]["name"]), (200, &json!("Two"), &json!("Main")));
        assert_eq!(json(api.handle("GET", "/api/profiles", b"")).1, v);
        assert_eq!(api.handle("POST", "/api/profiles/delete", br#"{"id":""}"#).0, 400, "the one in use stays");
        assert_eq!(api.handle("POST", "/api/profiles/nothing", b"").0, 404);
        assert_eq!(json(api.handle("GET", "/api/status", b"")).1["language"], "en");
        assert_eq!(api.handle("POST", "/api/language", br#"{"language":"xx"}"#).0, 400);
        assert_eq!(api.handle("POST", "/api/language", br#"{"language":"en"}"#).0, 200);
        assert_eq!(json(api.handle("GET", "/api/status", b"")).1["language"], "en");
        assert_eq!(api.handle("POST", "/api/log/open", b"").0, 200);
    }

    #[test]
    fn import_route() {
        let e = Env::new("imp");
        let mut api = e.api();
        api.import = Box::new(|| {
            Ok(crate::profile::own::ImportReport { pages: 7, keys: 40, icons: 2, missing: vec!["Main/0_0".into()], backup: None, missing_ids: vec![] })
        });
        let (code, v) = json(api.handle("POST", "/api/profile/import", b""));
        assert_eq!(code, 200);
        assert_eq!(v, json!({"pages": 7, "keys": 40, "icons": 2, "missing": ["Main/0_0"], "backup": false}));
        api.import = Box::new(|| anyhow::bail!("no Ulanzi profile"));
        let (code, v) = json(api.handle("POST", "/api/profile/import", b""));
        assert_eq!(code, 500);
        assert!(v["error"].as_str().unwrap().contains("no Ulanzi"));
    }

    #[test]
    fn log_switch() {
        let e = Env::new("lg");
        let mut api = e.api();
        let (code, v) = json(api.handle("POST", "/api/log", br#"{"detailed":true}"#));
        assert_eq!((code, &v["detailed"]), (200, &json!(true)));
        let (_, v) = json(api.handle("GET", "/api/status", b""));
        assert_eq!(v["detailed_log"], true);
        assert_eq!(api.handle("POST", "/api/log", br#"{}"#).0, 400);
        api.handle("POST", "/api/log", br#"{"detailed":false}"#);
    }

    #[test]
    fn bugreport_route() {
        let e = Env::new("br");
        let mut api = e.api();
        api.make_report = Box::new(|| Ok(PathBuf::from(r"C:\Users\x\Desktop\deckd-bugreport-1.zip")));
        let (code, v) = json(api.handle("POST", "/api/bugreport", b"{}"));
        assert_eq!(code, 200);
        assert_eq!(v["file"], "deckd-bugreport-1.zip", "only the file name goes to the page");
    }

    #[test]
    fn done_keeps_log_level() {
        let e = Env::new("ll");
        let p = e.dir.join("cfg").join("deckd.toml");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "[log]\nlevel = \"debug\"\n").unwrap();
        assert_eq!(e.api().handle("POST", "/api/done", b"{}").0, 299);
        assert_eq!(crate::config::load(&p).log.level, "debug");
    }

    #[test]
    fn done_writes_config() {
        let e = Env::new("d");
        let mut api = e.api();
        let body = json!({"clock_folder": "Stats", "discord_output_devices": ["A", "B"], "twitch_client_id": "tw1"});
        assert_eq!(api.handle("POST", "/api/done", body.to_string().as_bytes()).0, 299);
        let c = crate::config::load(&e.dir.join("cfg").join("deckd.toml"));
        assert_eq!((c.clock.folder.as_str(), c.discord.output_devices.len(), c.twitch.client_id.as_str()), ("Stats", 2, "tw1"));
    }

    #[test]
    fn done_keeps_defaults_for_missing_fields() {
        let e = Env::new("m");
        assert_eq!(e.api().handle("POST", "/api/done", b"{}").0, 299);
        let c = crate::config::load(&e.dir.join("cfg").join("deckd.toml"));
        assert_eq!(c, crate::config::Config::default());
        assert!(e.dir.join("cfg").join("deckd.toml").exists(), "Done always writes the file");
        assert!(e.dir.join("cfg").join(super::super::SETUP_DONE).exists(), "Done ends the first start");
    }

    #[test]
    fn autostart_on_off() {
        let e = Env::new("a");
        let mut api = e.api();
        let (code, v) = json(api.handle("POST", "/api/autostart", br#"{"on":true}"#));
        assert_eq!(code, 200);
        assert!(crate::install::is_installed(&e.run_key));
        assert_eq!(std::fs::read(e.dir.join("installed").join("deckd.exe")).unwrap(), b"exe", "copied to the install place");
        assert!(v["restart_from"].as_str().unwrap().ends_with("deckd.exe"));
        let (_, v) = json(api.handle("GET", "/api/status", b""));
        assert_eq!(v["autostart"], true);
        api.handle("POST", "/api/autostart", br#"{"on":false}"#);
        assert!(!crate::install::is_installed(&e.run_key));
    }

    fn wait_done(api: &mut Api, path: &str) -> Value {
        for _ in 0..200 {
            let (_, v) = json(api.handle("GET", path, b""));
            if v["state"] != "waiting" {
                return v;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("login still waiting");
    }

    #[test]
    fn devices_marks_configured() {
        let e = Env::new("v");
        let cfg = crate::config::Config {
            discord: crate::config::DiscordCfg { output_devices: vec!["Kopfhörer (Realtek".into()] },
            ..Default::default()
        };
        cfg.save(&e.dir.join("cfg").join("deckd.toml")).unwrap();
        let mut api = e.api();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let s2 = seen.clone();
        api.logins.discord_job = std::sync::Arc::new(move |id, _secret, _save, progress| {
            *s2.lock().unwrap() = id.to_string();
            progress(super::super::login::LoginState::Waiting("click".into()));
            Ok(("jane".into(), vec![("k".into(), "Kopfhörer (Realtek USB Audio)".into()), ("l".into(), "Lautsprecher (Realtek USB Audio)".into())]))
        });
        let body = br#"{"client_id":"123","secret":"S3CRET"}"#;
        assert_eq!(api.handle("POST", "/api/discord/login", body).0, 200);
        assert_eq!(wait_done(&mut api, "/api/discord/login")["text"], "jane");
        assert_eq!(*seen.lock().unwrap(), "123");
        let (_, v) = json(api.handle("GET", "/api/discord/devices", b""));
        assert_eq!(v, serde_json::json!([
            {"id": "k", "name": "Kopfhörer (Realtek USB Audio)", "selected": true},
            {"id": "l", "name": "Lautsprecher (Realtek USB Audio)", "selected": false},
        ]));
    }

    #[test]
    fn login_needs_fields_and_hides_secret() {
        let e = Env::new("l");
        let mut api = e.api();
        assert_eq!(api.handle("POST", "/api/discord/login", br#"{"client_id":"1"}"#).0, 400);
        api.logins.discord_job = std::sync::Arc::new(|_, secret, _, _| anyhow::bail!("rejected {secret}: invalid_client"));
        api.handle("POST", "/api/discord/login", br#"{"client_id":"1","secret":"S3CRET"}"#);
        let v = wait_done(&mut api, "/api/discord/login");
        assert_eq!(v["state"], "failed");
        let t = v["text"].as_str().unwrap();
        assert!(t.contains("Secret") && !t.contains("S3CRET"), "{t}");
    }

    #[test]
    fn twitch_login_saves_client_id() {
        let e = Env::new("t");
        let mut api = e.api();
        api.logins.twitch_job = std::sync::Arc::new(|_, _, _| Ok("Twitch".into()));
        assert_eq!(api.handle("POST", "/api/twitch/login", br#"{"client_id":" tw9 "}"#).0, 200);
        assert_eq!(wait_done(&mut api, "/api/twitch/login")["state"], "done");
        assert_eq!(crate::config::load(&e.dir.join("cfg").join("deckd.toml")).twitch.client_id, "tw9");
        assert!(!e.dir.join("cfg").join(super::super::SETUP_DONE).exists(), "a login alone does not finish the setup");
    }

    #[test]
    fn quit_ulanzi_route() {
        let e = Env::new("q");
        let (code, v) = json(e.api().handle("POST", "/api/ulanzi/quit", b"{}"));
        assert_eq!((code, v["quit"].clone()), (200, json!(true)));
    }

    #[test]
    fn done_keeps_a_broken_config_file() {
        let e = Env::new("x");
        let p = e.dir.join("cfg").join("deckd.toml");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "[clock]\nfolder = 3\n# my notes\n").unwrap();
        let (code, v) = json(e.api().handle("POST", "/api/done", br#"{"clock_folder":"X"}"#));
        assert_eq!(code, 409);
        assert!(v["error"].as_str().unwrap().contains("deckd.toml"), "{v}");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "[clock]\nfolder = 3\n# my notes\n", "file untouched");
    }

    #[test]
    fn autostart_same_exe_in_other_case_is_not_copied() {
        let e = Env::new("c");
        let mut api = e.api();
        let installed = api.paths.installed_exe.clone();
        std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
        std::fs::write(&installed, b"running").unwrap();
        api.paths.current_exe = PathBuf::from(installed.display().to_string().to_uppercase());
        let (code, v) = json(api.handle("POST", "/api/autostart", br#"{"on":true}"#));
        assert_eq!(code, 200, "{v}");
        assert!(v["restart_from"].is_null());
        assert_eq!(std::fs::read(&installed).unwrap(), b"running");
        // The long path form is the same file too.
        api.paths.current_exe = PathBuf::from(format!(r"\\?\{}", installed.display()));
        let (code, v) = json(api.handle("POST", "/api/autostart", br#"{"on":true}"#));
        assert_eq!((code, v["restart_from"].is_null()), (200, true), "{v}");
    }

    #[test]
    fn unknown_route_404() {
        let e = Env::new("u");
        assert_eq!(e.api().handle("GET", "/api/nope", b"").0, 404);
        assert_eq!(e.api().handle("GET", "/api/done", b"").0, 404, "wrong method");
    }

    #[test]
    fn bad_json_400() {
        let e = Env::new("b");
        assert_eq!(e.api().handle("POST", "/api/done", b"{not json").0, 400);
        assert_eq!(e.api().handle("POST", "/api/autostart", b"[]").0, 400);
    }
}
