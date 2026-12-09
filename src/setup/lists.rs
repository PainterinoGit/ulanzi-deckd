//! Values the editor offers instead of IDs to type: scenes, sources and audio devices of the running programs.

use crate::obs::client::{ConnectInfo, query};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Discord's audio devices as (id, name), kept by the deck loop from Discord's voice settings.
#[derive(Default)]
pub struct Devices {
    pub inputs: Vec<(String, String)>,
    pub outputs: Vec<(String, String)>,
}

pub type DiscordDevices = Arc<Mutex<Devices>>;

/// Audio devices as (id, name).
type AudioList = Box<dyn Fn() -> anyhow::Result<Vec<(String, String)>> + Send>;

pub struct Lists {
    pub obs: ConnectInfo,
    pub audio: AudioList,
    pub discord: DiscordDevices,
}

fn item(value: &str, label: &str) -> Value {
    json!({"value": value, "label": label})
}

fn pairs(list: &[(String, String)]) -> Vec<Value> {
    list.iter().map(|(id, name)| item(id, name)).collect()
}

fn obs_items(name: &str, answer: &Value) -> Vec<Value> {
    let all = |key: &str| answer[key].as_array().into_iter().flatten();
    match name {
        "obs.scenes" => all("scenes").rev().filter_map(|s| s["sceneName"].as_str()).map(|n| item(n, n)).collect(),
        _ => all("inputs").filter_map(|i| Some(item(i["inputUuid"].as_str()?, i["inputName"].as_str()?))).collect(),
    }
}

impl Lists {
    /// `{"items": [...]}`, with `"error": "<program>"` when it cannot be asked; None: no such list.
    pub fn get(&self, name: &str) -> Option<Value> {
        let (program, items) = match name {
            "obs.scenes" | "obs.inputs" => {
                let request = if name == "obs.scenes" { "GetSceneList" } else { "GetInputList" };
                ("obs", query(&self.obs, &[request]).map(|r| obs_items(name, &r[0])))
            }
            "apps" => ("apps", Ok(crate::foreground::open().iter().map(|n| item(n, n)).collect())),
            "audio.outputs" => ("audio", (self.audio)().map(|l| pairs(&l))),
            "discord.inputs" | "discord.outputs" => {
                let d = self.discord.lock().unwrap_or_else(|e| e.into_inner());
                let list = pairs(if name == "discord.inputs" { &d.inputs } else { &d.outputs });
                ("discord", if list.is_empty() { Err(anyhow::anyhow!("not connected")) } else { Ok(list) })
            }
            _ => return None,
        };
        Some(match items {
            Ok(items) => json!({"items": items}),
            Err(e) => {
                // Asked again whenever the settings are opened: not worth a line unless someone is looking.
                tracing::debug!("list {name}: {e:#}");
                json!({"items": [], "error": program})
            }
        })
    }
}

/// File types of the chooser, as Windows wants them: "label\0pattern\0 … \0\0". None: no such kind.
fn filter(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "program" => "Programs and files\0*.exe;*.lnk;*.bat;*.cmd;*.url\0All files\0*.*\0\0",
        "plugin" => "Plugins\0*.zip\0\0",
        "sound" => "Sound files\0*.mp3;*.wav;*.ogg;*.flac\0All files\0*.*\0\0",
        "add" => "Pictures and icon packs\0*.png;*.jpg;*.jpeg;*.gif;*.svg;*.zip;*.streamDeckIconPack\0\0",
        _ => return None,
    })
}

/// The Windows folder chooser; None = cancelled.
fn pick_folder() -> anyhow::Result<Option<PathBuf>> {
    use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    // SAFETY: plain COM calls on this thread; the returned name is freed after copying.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR)?;
        let owner = HWND(windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() as _);
        if let Err(e) = dialog.Show(Some(owner)) {
            return if e.code() == ERROR_CANCELLED.to_hresult() { Ok(None) } else { Err(e.into()) };
        }
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = name.to_string();
        CoTaskMemFree(Some(name.0 as _));
        Ok(Some(PathBuf::from(path?)))
    }
}

pub fn is_pick_kind(kind: &str) -> bool {
    filter(kind).is_some()
}

/// The Windows "open file" dialog above the window that has the focus; None = cancelled.
pub fn pick(kind: &str) -> anyhow::Result<Option<PathBuf>> {
    if kind == "folder" {
        return pick_folder();
    }
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let filter: Vec<u16> = filter(kind).ok_or_else(|| anyhow::anyhow!("unknown file kind"))?.encode_utf16().collect();
    let mut file = [0u16; 4096];
    let mut o: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    o.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    // The editor window asked, so it has the focus.
    o.hwndOwner = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    o.lpstrFilter = filter.as_ptr();
    o.lpstrFile = file.as_mut_ptr();
    o.nMaxFile = file.len() as u32;
    // NOCHANGEDIR: the service must not end up holding the chosen folder as its working directory.
    o.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY | OFN_NODEREFERENCELINKS;
    // Shell extensions inside the dialog expect an STA.
    unsafe {
        use windows_sys::Win32::System::Com::*;
        CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
    }
    if unsafe { GetOpenFileNameW(&mut o) } == 0 {
        let code = unsafe { CommDlgExtendedError() };
        anyhow::ensure!(code == 0, "file dialog failed (code {code})");
        return Ok(None);
    }
    let end = file.iter().position(|&c| c == 0).unwrap_or(file.len());
    Ok(Some(PathBuf::from(String::from_utf16_lossy(&file[..end]))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lists() -> Lists {
        Lists {
            obs: Box::new(|| None),
            audio: Box::new(|| Ok(vec![("{id}".into(), "Speakers".into())])),
            discord: Default::default(),
        }
    }

    #[test]
    fn unreachable_obs_gives_error_not_500() {
        for name in ["obs.scenes", "obs.inputs"] {
            assert_eq!(lists().get(name).unwrap(), json!({"items": [], "error": "obs"}), "{name}");
        }
    }

    #[test]
    fn audio_and_discord_devices() {
        let l = lists();
        assert_eq!(l.get("audio.outputs").unwrap(), json!({"items": [{"value": "{id}", "label": "Speakers"}]}));
        assert_eq!(l.get("discord.outputs").unwrap()["error"], "discord", "nothing known yet");
        l.discord.lock().unwrap().outputs = vec![("k".into(), "Headset".into())];
        l.discord.lock().unwrap().inputs = vec![("m".into(), "Mic".into())];
        assert_eq!(l.get("discord.outputs").unwrap()["items"][0]["label"], "Headset");
        assert_eq!(l.get("discord.inputs").unwrap()["items"][0]["value"], "m");
    }

    #[test]
    fn unknown_list_is_none() {
        assert!(lists().get("files").is_none());
    }

    #[test]
    fn obs_items_use_names_and_ids() {
        let scenes = json!({"scenes": [{"sceneName": "B"}, {"sceneName": "A"}]});
        assert_eq!(obs_items("obs.scenes", &scenes), [json!({"value": "A", "label": "A"}), json!({"value": "B", "label": "B"})], "OBS lists bottom first");
        let inputs = json!({"inputs": [{"inputName": "Mic", "inputUuid": "u1"}]});
        assert_eq!(obs_items("obs.inputs", &inputs), [json!({"value": "u1", "label": "Mic"})]);
    }

    #[test]
    fn apps_list_is_offered() {
        let l = Lists { obs: Box::new(|| None), audio: Box::new(|| Ok(vec![])), discord: Default::default() };
        assert!(l.get("apps").unwrap()["items"].is_array());
    }
}
