//! The values behind the battery, volume, ping, top-programs and now-playing widgets. Ping and now playing
//! are slow (network, WinRT): they run on their own thread and the sampler only reads the last answer.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Which of the slow values a widget on screen needs; nothing is asked for that nobody shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wants {
    pub latency: bool,
    pub top: bool,
    pub playing: bool,
    /// Instance ids of the devices whose battery is on screen.
    pub devices: Vec<String>,
}

impl Wants {
    pub fn add(&mut self, item: &crate::widgets::Item) {
        use crate::widgets::Widget;
        if item.kind == Widget::Battery && !item.device.is_empty() && !self.devices.contains(&item.device) {
            self.devices.push(item.device.clone());
        }
        match item.kind {
            Widget::Latency => self.latency = true,
            Widget::Top => self.top = true,
            Widget::Playing => self.playing = true,
            _ => {}
        }
    }
}

/// What plays now; the cover is a ready `data:` address for the picture.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Playing {
    pub title: String,
    pub artist: String,
    pub cover: Option<Arc<String>>,
}

/// (percent, on mains power); None for a PC without a battery.
pub fn battery() -> Option<(f64, bool)> {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    // BatteryFlag 128 = no battery, 255 = unknown; BatteryLifePercent 255 = unknown.
    if unsafe { GetSystemPowerStatus(&mut s) } == 0 || s.BatteryFlag & 128 != 0 || s.BatteryFlag == 255 || s.BatteryLifePercent > 100 {
        return None;
    }
    Some((f64::from(s.BatteryLifePercent), s.ACLineStatus == 1))
}

/// A device with a battery: (instance id, name, percent).
pub type BatteryDevice = (String, String, u8);

/// Devices that report a battery level to Windows (Bluetooth mice, headsets, controllers).
/// One entry per name: a Bluetooth device often shows up as several nodes.
pub fn battery_devices() -> Vec<BatteryDevice> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
    use windows_sys::Win32::Foundation::DEVPROPKEY;
    use windows_sys::core::GUID;
    const BATTERY: DEVPROPKEY = DEVPROPKEY { fmtid: GUID { data1: 0x104EA319, data2: 0x6EE2, data3: 0x4701, data4: [0xBD, 0x47, 0x8D, 0xDB, 0xF4, 0x25, 0xBB, 0xE5] }, pid: 2 };
    const FRIENDLY: DEVPROPKEY = DEVPROPKEY { fmtid: GUID { data1: 0xA45C254E, data2: 0xDF1C, data3: 0x4EFD, data4: [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0] }, pid: 14 };
    const DESC: DEVPROPKEY = DEVPROPKEY { fmtid: GUID { data1: 0xA45C254E, data2: 0xDF1C, data3: 0x4EFD, data4: [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0] }, pid: 2 };
    let set = unsafe { SetupDiGetClassDevsW(std::ptr::null(), std::ptr::null(), std::ptr::null_mut(), DIGCF_PRESENT | DIGCF_ALLCLASSES) };
    if set as isize == -1 {
        return Vec::new();
    }
    let mut out: Vec<BatteryDevice> = Vec::new();
    let mut data: SP_DEVINFO_DATA = unsafe { std::mem::zeroed() };
    data.cbSize = std::mem::size_of::<SP_DEVINFO_DATA>() as u32;
    let mut i = 0;
    while unsafe { SetupDiEnumDeviceInfo(set, i, &mut data) } != 0 {
        i += 1;
        let (mut kind, mut got) = (0u32, 0u32);
        let mut level = [0u8; 1];
        if unsafe { SetupDiGetDevicePropertyW(set, &data, &BATTERY, &mut kind, level.as_mut_ptr(), 1, &mut got, 0) } == 0 || level[0] > 100 {
            continue;
        }
        let text = |key: &DEVPROPKEY| {
            let mut buf = [0u16; 256];
            let (mut kind, mut got) = (0u32, 0u32);
            let ok = unsafe { SetupDiGetDevicePropertyW(set, &data, key, &mut kind, buf.as_mut_ptr().cast(), 512, &mut got, 0) } != 0;
            ok.then(|| String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())])).filter(|s| !s.is_empty())
        };
        let Some(name) = text(&FRIENDLY).or_else(|| text(&DESC)) else { continue };
        let mut id = [0u16; 400];
        if unsafe { SetupDiGetDeviceInstanceIdW(set, &data, id.as_mut_ptr(), 400, std::ptr::null_mut()) } == 0 || out.iter().any(|(_, n, _)| *n == name) {
            continue;
        }
        out.push((String::from_utf16_lossy(&id[..id.iter().position(|&c| c == 0).unwrap_or(id.len())]), name, level[0]));
    }
    unsafe { SetupDiDestroyDeviceInfoList(set) };
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

/// (percent, muted) of the default playback device.
pub fn volume() -> Option<(f64, bool)> {
    crate::actions::audio::get_volume().ok()
}

#[derive(Default)]
pub struct Extras {
    ping: Arc<AtomicU32>,
    ping_busy: Arc<AtomicBool>,
    playing: Arc<Mutex<Option<Playing>>>,
    /// Smoothed load per program, so the order does not jump from one second to the next.
    top_avg: HashMap<String, f64>,
    devices: Option<(Instant, Vec<BatteryDevice>)>,
    playing_busy: Arc<AtomicBool>,
    cpu_seen: HashMap<u32, (u64, Instant)>,
}

/// `Ping` holds the round trip in ms; this value means "no answer".
const NO_PING: u32 = u32::MAX;

impl Extras {
    pub fn latency(&mut self) -> Option<f64> {
        if !self.ping_busy.swap(true, Ordering::AcqRel) {
            let (ping, busy) = (self.ping.clone(), self.ping_busy.clone());
            std::thread::spawn(move || {
                // Cloudflare's resolver: the connect alone is the measurement, nothing is sent.
                let addr = std::net::SocketAddr::from(([1, 1, 1, 1], 443));
                let t = Instant::now();
                let ok = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(2)).is_ok();
                ping.store(if ok { t.elapsed().as_millis() as u32 } else { NO_PING }, Ordering::Release);
                busy.store(false, Ordering::Release);
            });
        }
        Some(self.ping.load(Ordering::Acquire)).filter(|&v| v != NO_PING).map(f64::from)
    }

    /// The batteries of the wanted devices; Windows is asked again after half a minute at the earliest.
    pub fn device_batteries(&mut self, wanted: &[String]) -> HashMap<String, (String, f64)> {
        if self.devices.as_ref().is_none_or(|(at, _)| at.elapsed() > std::time::Duration::from_secs(30)) {
            self.devices = Some((Instant::now(), battery_devices()));
        }
        let all = self.devices.as_ref().map_or(&[][..], |d| &d.1);
        all.iter().filter(|(id, ..)| wanted.contains(id)).map(|(id, name, v)| (id.clone(), (name.clone(), f64::from(*v)))).collect()
    }

    pub fn playing(&mut self) -> Option<Playing> {
        if !self.playing_busy.swap(true, Ordering::AcqRel) {
            let (slot, busy) = (self.playing.clone(), self.playing_busy.clone());
            std::thread::spawn(move || {
                let before = slot.lock().expect("playing lock").clone();
                *slot.lock().expect("playing lock") = now_playing(before.as_ref());
                busy.store(false, Ordering::Release);
            });
        }
        self.playing.lock().expect("playing lock").clone()
    }

    /// The three programs with the most CPU since the last call, by exe name (all its processes added up).
    pub fn top(&mut self) -> Vec<(String, f64)> {
        use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
        use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
        use windows_sys::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        let now = Instant::now();
        let cores = {
            let mut i: SYSTEM_INFO = unsafe { std::mem::zeroed() };
            unsafe { GetSystemInfo(&mut i) };
            f64::from(i.dwNumberOfProcessors.max(1))
        };
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snap == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let mut seen = HashMap::new();
        let mut by_name: HashMap<String, f64> = HashMap::new();
        let mut e: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = unsafe { Process32FirstW(snap, &mut e) } != 0;
        while more {
            let pid = e.th32ProcessID;
            let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            if !h.is_null() {
                let z = || FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
                let (mut c, mut x, mut k, mut u) = (z(), z(), z(), z());
                if unsafe { GetProcessTimes(h, &mut c, &mut x, &mut k, &mut u) } != 0 {
                    let ft = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
                    let used = ft(k) + ft(u);
                    if let Some(&(before, at)) = self.cpu_seen.get(&pid) {
                        let wall = now.duration_since(at).as_secs_f64() * 1e7; // 100 ns units
                        if wall > 0.0 && pid != 0 {
                            let name = String::from_utf16_lossy(&e.szExeFile[..e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len())]);
                            let name = name.strip_suffix(".exe").unwrap_or(&name).to_string();
                            *by_name.entry(name).or_default() += 100.0 * used.saturating_sub(before) as f64 / wall / cores;
                        }
                    }
                    seen.insert(pid, (used, now));
                }
                unsafe { CloseHandle(h) };
            }
            more = unsafe { Process32NextW(snap, &mut e) } != 0;
        }
        unsafe { CloseHandle(snap) };
        self.cpu_seen = seen;
        // Half the old value, plus half the new one (nothing new: just half).
        for v in self.top_avg.values_mut() {
            *v *= 0.5;
        }
        for (name, v) in by_name {
            *self.top_avg.entry(name).or_default() += 0.5 * v;
        }
        self.top_avg.retain(|_, v| *v > 0.05);
        let mut top: Vec<_> = self.top_avg.iter().map(|(n, v)| (n.clone(), *v)).collect();
        top.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        top.truncate(3);
        top
    }
}

/// The media session Windows calls current, while it plays. The cover is read again only when the song changes.
fn now_playing(before: Option<&Playing>) -> Option<Playing> {
    use windows::Media::Control::{GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status};
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    // Own thread, own apartment; "already initialised" is fine.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let session = Manager::RequestAsync().ok()?.join().ok()?.GetCurrentSession().ok()?;
    if session.GetPlaybackInfo().ok()?.PlaybackStatus().ok()? != Status::Playing {
        return None;
    }
    let p = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let (title, artist) = (p.Title().ok()?.to_string_lossy(), p.Artist().ok()?.to_string_lossy());
    if title.is_empty() {
        return None;
    }
    let cover = match before {
        Some(b) if b.title == title && b.artist == artist && b.cover.is_some() => b.cover.clone(),
        _ => cover_of(&p),
    };
    Some(Playing { title, artist, cover })
}

/// Pictures above this size are left out: they would only slow the drawing down.
const MAX_COVER: u32 = 2_000_000;

fn cover_of(p: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties) -> Option<Arc<String>> {
    use base64::Engine;
    use windows::Storage::Streams::DataReader;
    let stream = p.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
    let size = u32::try_from(stream.Size().ok()?).ok().filter(|&n| n > 0 && n <= MAX_COVER)?;
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    reader.LoadAsync(size).ok()?.join().ok()?;
    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    let mime = if bytes.starts_with(&[0xFF, 0xD8]) { "image/jpeg" } else if bytes.starts_with(b"\x89PNG") { "image/png" } else { return None };
    Some(Arc::new(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_programs_need_two_samples_and_stay_within_three() {
        let mut e = Extras::default();
        assert!(e.top().is_empty(), "no earlier sample to compare with");
        std::thread::sleep(std::time::Duration::from_millis(300));
        let top = e.top();
        assert!(top.len() <= 3 && top.iter().all(|(n, v)| !n.is_empty() && *v >= 0.0), "{top:?}");
    }

    #[test]
    fn slow_values_do_not_block_the_caller() {
        let mut e = Extras::default();
        let t = Instant::now();
        e.latency();
        e.playing();
        assert!(t.elapsed().as_millis() < 500);
        eprintln!("battery {:?} volume {:?}", battery(), volume());
    }
}
