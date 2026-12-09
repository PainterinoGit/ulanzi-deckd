//! Core Audio: default playback device (id, set) and its mute switch.
#![allow(non_snake_case)]

use windows::core::{interface, IUnknown, GUID, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eCapture, eConsole, eMultimedia, eCommunications, eRender, EDataFlow, ERole, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_APARTMENTTHREADED};

/// Undocumented but stable since Vista; every audio switcher (incl. Ulanzi's) uses it.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn GetMixFormat(&self) -> HRESULT;
    fn GetDeviceFormat(&self) -> HRESULT;
    fn ResetDeviceFormat(&self) -> HRESULT;
    fn SetDeviceFormat(&self) -> HRESULT;
    fn GetProcessingPeriod(&self) -> HRESULT;
    fn SetProcessingPeriod(&self) -> HRESULT;
    fn GetShareMode(&self) -> HRESULT;
    fn SetShareMode(&self) -> HRESULT;
    fn GetPropertyValue(&self) -> HRESULT;
    fn SetPropertyValue(&self) -> HRESULT;
    fn SetDefaultEndpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
}
const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

fn enumerator() -> anyhow::Result<IMMDeviceEnumerator> {
    // Already initialised on deckd's main thread (returns S_FALSE); tests run on fresh threads.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    Ok(unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? })
}

fn default_device_of(flow: EDataFlow) -> anyhow::Result<IMMDevice> {
    Ok(unsafe { enumerator()?.GetDefaultAudioEndpoint(flow, eMultimedia)? })
}

fn default_device() -> anyhow::Result<IMMDevice> {
    default_device_of(eRender)
}

fn default_id(flow: EDataFlow) -> anyhow::Result<String> {
    id_of(default_device_of(flow)?)
}

fn comms_id(flow: EDataFlow) -> anyhow::Result<String> {
    id_of(unsafe { enumerator()?.GetDefaultAudioEndpoint(flow, eCommunications)? })
}

pub fn comms_render_id() -> anyhow::Result<String> {
    comms_id(eRender)
}

pub fn comms_capture_id() -> anyhow::Result<String> {
    comms_id(eCapture)
}

fn id_of(device: IMMDevice) -> anyhow::Result<String> {
    unsafe {
        let p = device.GetId()?;
        let id = p.to_string();
        CoTaskMemFree(Some(p.0 as _));
        Ok(id?)
    }
}

/// Endpoint id of the default playback device, e.g. "{0.0.0.00000000}.{guid}".
pub fn default_render_id() -> anyhow::Result<String> {
    default_id(eRender)
}

pub fn default_capture_id() -> anyhow::Result<String> {
    default_id(eCapture)
}

fn devices(flow: EDataFlow) -> anyhow::Result<Vec<(String, String)>> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Media::Audio::DEVICE_STATE_ACTIVE;
    use windows::Win32::System::Com::STGM_READ;
    unsafe {
        let all = enumerator()?.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        (0..all.GetCount()?).map(|i| {
            let dev = all.Item(i)?;
            let p = dev.GetId()?;
            let id = p.to_string();
            CoTaskMemFree(Some(p.0 as _));
            let name = dev.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?.to_string();
            Ok((id?, name))
        }).collect()
    }
}

/// Active playback devices as (id, friendly name), for the editor's list.
pub fn render_devices() -> anyhow::Result<Vec<(String, String)>> {
    devices(eRender)
}

/// Active recording devices as (id, friendly name).
pub fn capture_devices() -> anyhow::Result<Vec<(String, String)>> {
    devices(eCapture)
}

/// Makes `id` the default of its direction for console, multimedia and communications.
pub fn set_default(id: &str) -> anyhow::Result<()> {
    set_roles(id, &[eConsole, eMultimedia, eCommunications])
}

/// The communications default alone.
pub fn set_comms(id: &str) -> anyhow::Result<()> {
    set_roles(id, &[eCommunications])
}

fn set_roles(id: &str, roles: &[ERole]) -> anyhow::Result<()> {
    let e = enumerator()?;
    let hid = HSTRING::from(id);
    // Unknown or unplugged device: fail before touching the current default.
    // GetDevice also finds unplugged/disabled devices, so check the state too.
    let dev = unsafe { e.GetDevice(&hid) }.map_err(|err| anyhow::anyhow!("audio device {id} not available: {err}"))?;
    require_active(id, unsafe { dev.GetState()? }.0)?;
    let policy: IPolicyConfig = unsafe { CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL)? };
    for &role in roles {
        unsafe { policy.SetDefaultEndpoint(PCWSTR(hid.as_ptr()), role).ok()? };
    }
    Ok(())
}

/// Sets one device's volume (0.0 to 1.0) and unmutes it.
pub fn set_volume(id: &str, level: f32) -> anyhow::Result<()> {
    unsafe {
        let v: IAudioEndpointVolume = enumerator()?.GetDevice(&HSTRING::from(id))?.Activate(CLSCTX_ALL, None)?;
        v.SetMasterVolumeLevelScalar(level, std::ptr::null())?;
        v.SetMute(false, std::ptr::null())?;
    }
    Ok(())
}

/// DEVICE_STATE_ACTIVE = 1; disabled (2), not present (4) and unplugged (8) are refused.
fn require_active(id: &str, state: u32) -> anyhow::Result<()> {
    anyhow::ensure!(state == 0x1, "audio device {id} not active (state {state:#x})");
    Ok(())
}

fn volume() -> anyhow::Result<IAudioEndpointVolume> {
    // Looked up every time: the Kopfhörer/Boxen keys change the default device.
    Ok(unsafe { default_device()?.Activate(CLSCTX_ALL, None)? })
}

/// (percent, muted) of the default playback device.
pub fn get_volume() -> anyhow::Result<(f64, bool)> {
    let v = volume()?;
    Ok(unsafe { (f64::from(v.GetMasterVolumeLevelScalar()?) * 100.0, v.GetMute()?.as_bool()) })
}

pub fn get_mute() -> anyhow::Result<bool> {
    Ok(unsafe { volume()?.GetMute()?.as_bool() })
}

pub fn set_mute(muted: bool) -> anyhow::Result<()> {
    unsafe { volume()?.SetMute(muted, std::ptr::null())? };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_id_has_endpoint_shape() {
        let id = default_render_id().unwrap();
        assert!(id.starts_with("{0.0.0."), "{id}");
    }

    #[test]
    #[ignore = "toggles the real Windows mute: cargo test mute_roundtrip -- --ignored"]
    fn mute_roundtrip_restores_state() {
        let before = get_mute().unwrap();
        set_mute(!before).unwrap();
        assert_eq!(get_mute().unwrap(), !before);
        set_mute(before).unwrap();
        assert_eq!(get_mute().unwrap(), before);
    }

    #[test]
    fn render_devices_include_the_default_with_a_name() {
        let all = render_devices().unwrap();
        let default = default_render_id().unwrap();
        let found = all.iter().find(|(id, _)| *id == default).expect("default output listed");
        assert!(!found.1.is_empty());
    }

    #[test]
    fn only_active_devices_are_accepted() {
        assert!(require_active("{x}", 0x1).is_ok()); // DEVICE_STATE_ACTIVE
        for state in [0x2, 0x4, 0x8] { // disabled, not present, unplugged
            assert!(require_active("{x}", state).is_err(), "state {state}");
        }
    }

    #[test]
    fn set_default_rejects_unknown_id() {
        assert!(set_default("{0.0.0.00000000}.{00000000-0000-0000-0000-000000000000}").is_err());
    }
}
