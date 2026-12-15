use super::proto::{self, *};
use super::{Deck, Incoming, KeyView};
use crate::key::KeyId;
use std::time::Duration;

pub const VID: u16 = 0x2207;
pub const PID: u16 = 0x0019;

pub struct HidDeck {
    /// Opened directly: hidapi's context enumerates every HID device, and one device can block it for 30 s.
    dev: crate::winio::OverlappedFile,
    screen_font: serde_json::Value,
    screen: super::ScreenView,
}

/// Device path of the D200 data interface (MI_00), read from SetupAPI without opening any device:
/// hidapi's enumeration opens every HID device and one device can block it for 30 s.
pub fn find_path() -> Option<String> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
    const HID: windows_sys::core::GUID = windows_sys::core::GUID::from_u128(0x4d1e55b2_f16f_11cf_88cb_001111000030);
    let set = unsafe { SetupDiGetClassDevsW(&HID, std::ptr::null(), std::ptr::null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE) };
    if set as isize == -1 {
        return None;
    }
    let mut found = None;
    for i in 0.. {
        let mut iface: SP_DEVICE_INTERFACE_DATA = unsafe { std::mem::zeroed() };
        iface.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
        if unsafe { SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &HID, i, &mut iface) } == 0 {
            break;
        }
        // Variable-size struct: cbSize of the fixed part, then the path as UTF-16.
        let mut buf = vec![0u8; 1024];
        let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
        unsafe { (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 };
        let ok = unsafe { SetupDiGetDeviceInterfaceDetailW(set, &iface, detail, buf.len() as u32, std::ptr::null_mut(), std::ptr::null_mut()) };
        if ok == 0 {
            continue;
        }
        let path_ptr = unsafe { std::ptr::addr_of!((*detail).DevicePath) } as *const u16;
        let len = (0..).take_while(|&k| unsafe { *path_ptr.add(k) } != 0).count();
        let path = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(path_ptr, len) });
        if is_d200_data(&path) {
            found = Some(path);
            break;
        }
    }
    unsafe { SetupDiDestroyDeviceInfoList(set) };
    found
}

fn is_d200_data(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.contains(&format!("vid_{VID:04x}&pid_{PID:04x}")) && p.contains("&mi_00")
}

/// Windows puts the report ID (0x00) before the data; hidapi used to drop it for us.
fn strip_report_id(report: &[u8]) -> &[u8] {
    report.strip_prefix(&[0]).unwrap_or(report)
}

/// Opens interface MI_00 (the data channel) and runs Ulanzi's start sequence.
pub fn open(brightness: u8, font: &serde_json::Value) -> anyhow::Result<HidDeck> {
    let path = find_path().ok_or_else(|| anyhow::anyhow!("D200 not found"))?;
    tracing::debug!("D200 found, opening");
    let mut deck = HidDeck { dev: crate::winio::OverlappedFile::open(&path)?, screen_font: font.clone(), screen: Default::default() };
    // Same order as Ulanzi Studio (capture): handshake first, else the device ignores everything.
    deck.send(&packet(CMD_HANDSHAKE, b""))?;
    deck.send(&packet(CMD_LABEL_STYLE, &serde_json::to_vec(font)?))?;
    deck.send(&packet(CMD_HANDSHAKE, b""))?;
    deck.set_brightness(brightness)?;
    Ok(deck)
}

/// Turns the backlight off through a handle of its own (the run loop may still hold the main one).
/// The deck keeps this until deckd sets a brightness again; untested whether its firmware still shows the standby picture dimly.
pub fn switch_off() -> anyhow::Result<()> {
    let path = find_path().ok_or_else(|| anyhow::anyhow!("D200 not found"))?;
    let mut deck = HidDeck { dev: crate::winio::OverlappedFile::open(&path)?, screen_font: serde_json::Value::Null, screen: Default::default() };
    deck.send(&packet(CMD_HANDSHAKE, b""))?;
    deck.set_brightness(0)
}

/// Quit or Windows shutdown: dark deck if the setting `deck.off_with_pc` is on. `toml`: path of deckd.toml.
pub fn switch_off_if_wanted(toml: &std::path::Path) {
    if crate::config::load(toml).deck.off_with_pc
        && let Err(e) = switch_off() {
            tracing::warn!("deck not switched off: {e:#}");
        }
}

impl HidDeck {
    fn send(&mut self, report: &[u8]) -> anyhow::Result<()> {
        // Windows HID: report ID 0x00 + 1024 data bytes (HidP_GetCaps: 1025).
        let mut buf = Vec::with_capacity(REPORT + 1);
        buf.push(0);
        buf.extend_from_slice(report);
        self.dev.write_all(&buf)
    }
}

impl Deck for HidDeck {
    fn read(&mut self, timeout: Duration) -> anyhow::Result<Option<Incoming>> {
        let mut buf = [0u8; REPORT + 1];
        let n = self.dev.read_timeout(&mut buf, timeout.as_millis().min(u32::MAX as u128 - 1) as u32)?;
        let report = strip_report_id(&buf[..n]);
        // Wide key (index 13+): note whether the deck also reports its release. Rare, a person presses it.
        if report.len() >= 12 && report[..4] == [0x7c, 0x7c, 0x01, 0x01] && report[9] >= 13 {
            tracing::info!("wide key report: index {} state {}", report[9], report[11]);
        }
        Ok(proto::parse(report))
    }

    fn show_page(&mut self, keys: &[(KeyId, KeyView)]) -> anyhow::Result<()> {
        for r in upload(CMD_SET_BUTTONS, &page_zip(keys, &self.screen_font, &self.screen)) {
            self.send(&r)?;
        }
        Ok(())
    }

    fn update_keys(&mut self, keys: &[(KeyId, KeyView)]) -> anyhow::Result<()> {
        for r in upload(CMD_UPDATE_BUTTONS, &update_zip(keys)) {
            self.send(&r)?;
        }
        Ok(())
    }

    fn set_brightness(&mut self, percent: u8) -> anyhow::Result<()> {
        self.send(&packet(CMD_BRIGHTNESS, percent.to_string().as_bytes()))
    }

    fn sleep(&mut self) -> anyhow::Result<()> {
        // Four times, as in the capture of Ulanzi Studio at Win+L.
        for _ in 0..4 {
            self.send(&packet(CMD_SLEEP, b""))?;
        }
        Ok(())
    }

    fn set_standby(&mut self, minutes: u16) -> anyhow::Result<()> {
        self.send(&packet(CMD_STANDBY_AFTER, minutes.to_string().as_bytes()))
    }

    fn set_standby_picture(&mut self, jpg: &[u8]) -> anyhow::Result<()> {
        for r in upload(CMD_STANDBY_PICTURE, &standby_zip(jpg)) {
            self.send(&r)?;
        }
        Ok(())
    }

    fn set_screen(&mut self, screen: super::ScreenView) {
        self.screen = screen;
    }

    fn keep_alive(&mut self, data: &[u8]) -> anyhow::Result<()> {
        self.send(&packet(CMD_SMALL_WINDOW, data))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn recognises_only_the_data_interface() {
        assert!(super::is_d200_data(r"\\?\hid#vid_2207&pid_0019&mi_00#7&28355c24&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"));
        assert!(!super::is_d200_data(r"\\?\hid#vid_2207&pid_0019&mi_01#7&1230805&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}\kbd"));
        assert!(!super::is_d200_data(r"\\?\hid#vid_046d&pid_c52b&mi_00#8&1"));
    }

    #[test]
    fn key_press_parses_after_report_id() {
        let mut r = vec![0u8; super::REPORT + 1];
        r[1..5].copy_from_slice(&[0x7c, 0x7c, 0x01, 0x01]);
        r[10] = 3; // key index
        r[12] = 1; // pressed
        assert!(super::proto::parse(super::strip_report_id(&r)).is_some());
        assert!(super::proto::parse(super::strip_report_id(&[])).is_none());
    }

    #[test]
    fn finds_the_connected_deck_fast() {
        let t = std::time::Instant::now();
        let p = super::find_path();
        assert!(t.elapsed() < std::time::Duration::from_secs(2), "{:?}", t.elapsed());
        // Only meaningful with the D200 plugged in (the developer's PC); elsewhere it may be None.
        if let Some(p) = p { assert!(super::is_d200_data(&p), "{p}"); }
    }
}
