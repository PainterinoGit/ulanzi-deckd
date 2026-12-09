/// Everything an action does to the PC; faked in tests.
pub trait Os {
    /// The Windows session is locked.
    fn locked(&mut self) -> bool {
        false
    }
    /// Exe name of the program in front.
    fn foreground(&mut self) -> Option<String> {
        None
    }
    /// ShellExecute "open": exe, .lnk, file, URL or protocol (steam://, discord://).
    fn shell_open(&mut self, target: &str) -> anyhow::Result<()>;
    /// Press all keys in order, release in reverse.
    fn send_combo(&mut self, keys: &[u16]) -> anyhow::Result<()>;
    /// Types this text into the window in front, character by character.
    fn type_text(&mut self, _text: &str) -> anyhow::Result<()> {
        anyhow::bail!("typing not supported")
    }
    /// Plays this file, or stops it if it is still playing; with `again` it plays once more on top.
    fn sound_toggle(&mut self, _path: &str, _again: bool) -> anyhow::Result<()> {
        anyhow::bail!("sound not supported")
    }
    fn sound_stop_all(&mut self) {}
    /// Default playback device for console, multimedia and communications.
    fn set_default_render(&mut self, _device_id: &str) -> anyhow::Result<()> {
        anyhow::bail!("audio not supported")
    }
    /// Flips mute of the default playback device; returns the new state (true = muted).
    fn toggle_mute(&mut self) -> anyhow::Result<bool> {
        anyhow::bail!("mute not supported")
    }
    fn is_muted(&mut self) -> anyhow::Result<bool> {
        anyhow::bail!("mute not supported")
    }
    /// A voice changer key.
    fn voice(&mut self, _c: crate::voice::Cmd) -> anyhow::Result<()> {
        anyhow::bail!("voice changer not supported")
    }
    fn voice_state(&mut self) -> crate::voice::State {
        Default::default()
    }
    /// Allow or Deny for the request on the Claude keys; false if there was nothing to answer.
    fn claude(&mut self, _allow: bool) -> bool {
        false
    }
    fn claude_state(&mut self) -> crate::claude::View {
        Default::default()
    }
    /// The page changed: the request counts as not seen yet.
    fn claude_hidden(&mut self) {}
    /// obs-websocket request (answer and state come back as events).
    fn obs(&mut self, _kind: &str, _data: serde_json::Value) -> anyhow::Result<()> {
        anyhow::bail!("OBS not supported")
    }
    /// OBS events since the last call.
    fn obs_events(&mut self) -> Vec<crate::obs::ObsEvent> {
        Vec::new()
    }
    /// Discord key command; runs in the background, state comes back as events.
    fn discord(&mut self, _c: crate::discord::client::Cmd) {}
    /// Discord events since the last call.
    fn discord_events(&mut self) -> Vec<crate::discord::client::DiscordEvent> {
        Vec::new()
    }
    /// Twitch stream marker + clip (only called while live); runs in the background.
    fn twitch_clip(&mut self) {}
    /// HTTP key request; runs in the background (the header lines are read here).
    fn http(&mut self, _r: crate::http_key::Request) {}
    /// Finished HTTP requests since the last call: (tag, success).
    fn http_results(&mut self) -> Vec<(String, bool)> {
        Vec::new()
    }
    /// The keys now on screen as (key, page, definition), and every action the profile uses.
    fn plugins_show(&mut self, _actions: &[String], _visible: &[(crate::key::KeyId, String, crate::profile::KeyDef)]) {}
    /// A key went down or up; true if a plugin has that key.
    fn plugins_press(&mut self, _key: crate::key::KeyId, _down: bool) -> bool {
        false
    }
    /// New pictures from plugins since the last call.
    fn plugins_poll(&mut self) -> Vec<(crate::key::KeyId, String, crate::device::KeyView)> {
        Vec::new()
    }
    /// The editor shows (still) the settings page of this key; returns the plugin server's port.
    fn plugins_open_page(&mut self, _page: &str, _key: crate::key::KeyId, _def: &crate::profile::KeyDef, _origin: &str) -> anyhow::Result<Vec<u16>> {
        anyhow::bail!("no plugins")
    }
    fn plugins_close_page(&mut self) {}
    /// Settings plugins saved since the last call.
    fn plugins_saves(&mut self) -> Vec<crate::plugins::host::Save> {
        Vec::new()
    }
    /// True while plugin processes run: their pictures should not wait for the next key.
    fn plugins_active(&self) -> bool {
        false
    }
    /// The deck is gone: nobody can let go of a held plugin key any more.
    fn plugins_release(&mut self) {}
    /// System metrics for the dashboard keys.
    fn sample_metrics(&mut self, _wants: crate::sysmon::extras::Wants) -> Option<crate::sysmon::sample::Metrics> {
        None
    }
}

/// Programs like OBS load files relative to the working directory (locale/en-US.ini): start them in their own folder.
pub fn work_dir(target: &str) -> Option<String> {
    let p = std::path::Path::new(target);
    if !p.is_absolute() {
        return None; // "chrome", "calc", URLs and protocols
    }
    p.parent().map(|d| d.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    #[test]
    fn work_dir_is_the_program_folder() {
        assert_eq!(super::work_dir(r"C:\Program Files\obs-studio\bin\64bit\obs64.exe").as_deref(), Some(r"C:\Program Files\obs-studio\bin\64bit"));
        assert_eq!(super::work_dir(r"C:\Users\x\Shortcuts\Claude.lnk").as_deref(), Some(r"C:\Users\x\Shortcuts"));
        for no in ["steam://open/main", "discord://", "chrome", "calc", "https://claude.ai"] {
            assert_eq!(super::work_dir(no), None, "{no}");
        }
    }
}

#[derive(Default)]
pub struct WinOs {
    lock_asked: Option<(std::time::Instant, bool)>,
    sound: super::sound::SoundBoard,
    pub obs: Option<crate::obs::client::ObsClient>,
    pub twitch: Option<crate::twitch::api::TwitchWorker>,
    pub discord: Option<crate::discord::client::DiscordClient>,
    sysmon: crate::sysmon::sample::Sampler,
    pub plugins: Option<crate::plugins::host::Host>,
    plugin_saves: Vec<crate::plugins::host::Save>,
    /// None while the voice changer is switched off.
    pub voice: Option<crate::voice::Voice>,
    pub claude: Option<std::sync::Arc<crate::claude::Hub>>,
    http: crate::http_key::Client,
}

/// False when Windows does not say: better a lit deck than a dead one.
fn session_locked() -> bool {
    use windows_sys::Win32::System::RemoteDesktop::*;
    let (mut data, mut len) = (std::ptr::null_mut(), 0u32);
    let ok = unsafe { WTSQuerySessionInformationW(std::ptr::null_mut(), WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut data, &mut len) };
    if ok == 0 || data.is_null() {
        return false;
    }
    let info = data as *const WTSINFOEXW;
    let locked = len as usize >= std::mem::size_of::<WTSINFOEXW>()
        && unsafe { (*info).Level == 1 && (*info).Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_LOCK as i32 };
    unsafe { WTSFreeMemory(data as _) };
    locked
}

impl Os for WinOs {
    fn locked(&mut self) -> bool {
        // Asked at most once a second: the deck loop turns far more often.
        if self.lock_asked.is_none_or(|(at, _)| at.elapsed() >= std::time::Duration::from_secs(1)) {
            self.lock_asked = Some((std::time::Instant::now(), session_locked()));
        }
        self.lock_asked.is_some_and(|(_, l)| l)
    }
    fn foreground(&mut self) -> Option<String> {
        crate::foreground::current()
    }
    fn obs(&mut self, kind: &str, data: serde_json::Value) -> anyhow::Result<()> {
        self.obs.as_ref().ok_or_else(|| anyhow::anyhow!("OBS client not started"))?.send(kind, data);
        Ok(())
    }
    fn obs_events(&mut self) -> Vec<crate::obs::ObsEvent> {
        self.obs.as_ref().map(|c| c.events()).unwrap_or_default()
    }
    fn sample_metrics(&mut self, wants: crate::sysmon::extras::Wants) -> Option<crate::sysmon::sample::Metrics> {
        Some(self.sysmon.sample(wants))
    }
    fn plugins_show(&mut self, actions: &[String], visible: &[(crate::key::KeyId, String, crate::profile::KeyDef)]) {
        if let Some(h) = &mut self.plugins {
            h.show(actions, visible, std::time::Instant::now());
        }
    }
    fn plugins_press(&mut self, key: crate::key::KeyId, down: bool) -> bool {
        self.plugins.as_mut().is_some_and(|h| h.press(key, down))
    }
    fn plugins_active(&self) -> bool {
        self.plugins.as_ref().is_some_and(|h| h.active())
    }
    fn plugins_release(&mut self) {
        if let Some(h) = &mut self.plugins {
            h.release();
        }
    }
    fn plugins_poll(&mut self) -> Vec<(crate::key::KeyId, String, crate::device::KeyView)> {
        use crate::plugins::host::Want;
        let Some(h) = &mut self.plugins else { return Vec::new() };
        let out = h.poll(std::time::Instant::now());
        for want in out.wants {
            let done = match want {
                Want::Url(url) => self.shell_open(&url),
                Want::Hotkey(keys) => super::system::parse_hotkey(&keys).and_then(|k| self.send_combo(&k)),
                Want::Notice(text) => {
                    crate::tray::notify("deckd plugin", &text);
                    Ok(())
                }
            };
            if done.is_err() {
                // The text could repeat what the plugin sent.
                tracing::debug!("a plugin asked for something deckd could not do");
            }
        }
        self.plugin_saves.extend(out.saves);
        out.views
    }
    fn plugins_open_page(&mut self, page: &str, key: crate::key::KeyId, def: &crate::profile::KeyDef, origin: &str) -> anyhow::Result<Vec<u16>> {
        self.plugins.as_mut().ok_or_else(|| anyhow::anyhow!("no plugin host"))?.open_page(page, key, def, origin)
    }
    fn plugins_close_page(&mut self) {
        if let Some(h) = &mut self.plugins {
            h.close_page();
        }
    }
    fn plugins_saves(&mut self) -> Vec<crate::plugins::host::Save> {
        std::mem::take(&mut self.plugin_saves)
    }
    fn discord(&mut self, c: crate::discord::client::Cmd) {
        match &self.discord {
            Some(d) => d.send(c),
            None => tracing::info!("Discord {c:?}: client not started"),
        }
    }
    fn discord_events(&mut self) -> Vec<crate::discord::client::DiscordEvent> {
        self.discord.as_ref().map(|d| d.events()).unwrap_or_default()
    }
    fn http(&mut self, mut r: crate::http_key::Request) {
        if let Some(dir) = std::env::var_os("APPDATA").map(|d| std::path::PathBuf::from(d).join("deckd")) {
            r.headers = crate::http_key::load_secret(&dir, &r.tag).unwrap_or_default();
        }
        self.http.start(r);
    }
    fn http_results(&mut self) -> Vec<(String, bool)> {
        self.http.results()
    }
    fn twitch_clip(&mut self) {
        if let Some(t) = &self.twitch {
            t.request_clip();
        }
    }
    fn voice(&mut self, c: crate::voice::Cmd) -> anyhow::Result<()> {
        let voice = self.voice.as_ref().ok_or_else(|| anyhow::anyhow!("the voice changer is switched off"))?;
        voice.send(c);
        // "Sounds in Voicechat" switched off ends the copies that still play.
        self.sound.set_chat(voice.chat_device());
        Ok(())
    }
    fn voice_state(&mut self) -> crate::voice::State {
        self.voice.as_ref().map(|v| v.state()).unwrap_or_default()
    }
    fn claude(&mut self, allow: bool) -> bool {
        self.claude.as_ref().is_some_and(|c| c.decide(allow, std::time::Instant::now()))
    }
    fn claude_hidden(&mut self) {
        if let Some(c) = &self.claude {
            c.hidden();
        }
    }
    fn claude_state(&mut self) -> crate::claude::View {
        let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        self.claude.as_ref().map(|c| c.view(std::time::Instant::now(), unix)).unwrap_or_default()
    }
    fn sound_toggle(&mut self, path: &str, again: bool) -> anyhow::Result<()> {
        self.sound.set_chat(self.voice.as_ref().and_then(|v| v.chat_device()));
        self.sound.toggle(path, again)
    }
    fn sound_stop_all(&mut self) {
        self.sound.stop_all()
    }
    fn set_default_render(&mut self, device_id: &str) -> anyhow::Result<()> {
        super::audio::set_default(device_id)
    }
    fn toggle_mute(&mut self) -> anyhow::Result<bool> {
        let muted = !super::audio::get_mute()?;
        super::audio::set_mute(muted)?;
        Ok(muted)
    }
    fn is_muted(&mut self) -> anyhow::Result<bool> {
        super::audio::get_mute()
    }

    fn shell_open(&mut self, target: &str) -> anyhow::Result<()> {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (verb, file) = (wide("open"), wide(target));
        let dir = work_dir(target).map(|d| wide(&d));
        let dir_ptr = dir.as_ref().map_or(std::ptr::null(), |d| d.as_ptr());
        let r = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), std::ptr::null(), dir_ptr, SW_SHOWNORMAL) };
        // ShellExecute returns a value > 32 on success.
        // Not the target: an address may carry a token, and the log goes into bug reports.
        anyhow::ensure!(r as isize > 32, "ShellExecute failed: {}", r as isize);
        Ok(())
    }

    fn send_combo(&mut self, keys: &[u16]) -> anyhow::Result<()> {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
        // Windows ignores a simulated Win+L, so the lock is asked for directly.
        if keys == [VK_LWIN, u16::from(b'L')] {
            anyhow::ensure!(unsafe { windows_sys::Win32::System::Shutdown::LockWorkStation() } != 0, "LockWorkStation failed");
            return Ok(());
        }
        let input = |vk: u16, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 } },
        };
        let all: Vec<INPUT> = keys.iter().map(|&k| input(k, false)).chain(keys.iter().rev().map(|&k| input(k, true))).collect();
        // One call: Windows inserts it atomically, so no key is left down if a later part fails.
        let sent = unsafe { SendInput(all.len() as u32, all.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
        anyhow::ensure!(sent as usize == all.len(), "SendInput sent {sent}/{}", all.len());
        Ok(())
    }

    fn type_text(&mut self, text: &str) -> anyhow::Result<()> {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
        // UTF-16 units go in as scan codes, so any character works whatever the keyboard layout.
        let unit = |u: u16, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: 0, wScan: u, dwFlags: KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 } },
        };
        let all: Vec<INPUT> = text.encode_utf16().flat_map(|u| [unit(u, false), unit(u, true)]).collect();
        if all.is_empty() {
            return Ok(());
        }
        let sent = unsafe { SendInput(all.len() as u32, all.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
        // Not the text: it may be a password and the log goes into bug reports.
        anyhow::ensure!(sent as usize == all.len(), "SendInput sent {sent}/{}", all.len());
        Ok(())
    }
}

#[cfg(test)]
mod lock_tests {
    #[test]
    #[ignore = "needs an unlocked desktop session: cargo test session_is_unlocked -- --ignored"]
    fn session_is_unlocked() {
        assert!(!super::session_locked());
    }
}
