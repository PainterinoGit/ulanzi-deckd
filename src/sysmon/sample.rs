//! System metrics straight from Windows (no nvidia-smi/netstat processes like the old plugin).
use std::time::Instant;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metrics {
    pub cpu: Option<f64>,
    pub ram: Option<f64>,
    pub gpu: Option<f64>,
    pub gputemp: Option<f64>,
    pub vram: Option<f64>,
    pub vram_total: Option<f64>,
    pub netdown: Option<f64>,
    pub netup: Option<f64>,
    pub battery: Option<f64>,
    pub charging: bool,
    pub volume: Option<f64>,
    pub muted: bool,
    pub latency: Option<f64>,
    /// The programs using the most CPU: (name, %).
    pub top: Vec<(String, f64)>,
    /// (title, artist) of what plays now.
    pub playing: Option<super::extras::Playing>,
    /// Wanted device batteries by instance id: (name, percent).
    pub devices: std::collections::HashMap<String, (String, f64)>,
}

/// CPU load in % from two (idle, total) samples; None for the first sample or no elapsed time.
pub fn cpu_percent(prev: Option<(u64, u64)>, now: (u64, u64)) -> Option<f64> {
    let (pi, pt) = prev?;
    let (di, dt) = (now.0.checked_sub(pi)?, now.1.checked_sub(pt)?);
    (dt > 0).then(|| 100.0 * (1.0 - di as f64 / dt as f64))
}

/// MB/s between two byte counters; None for the first sample or a counter that went backwards (adapter reset).
pub fn rate(prev: Option<(u64, Instant)>, now: (u64, Instant)) -> Option<f64> {
    let (pb, pt) = prev?;
    let secs = now.1.checked_duration_since(pt)?.as_secs_f64();
    let bytes = now.0.checked_sub(pb)?;
    (secs > 0.0).then(|| bytes as f64 / secs / 1e6)
}

fn cpu_times() -> Option<(u64, u64)> {
    use windows_sys::Win32::Foundation::FILETIME;
    let ft = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
    let (mut idle, mut kernel, mut user) = unsafe { (std::mem::zeroed(), std::mem::zeroed(), std::mem::zeroed()) };
    let ok = unsafe { windows_sys::Win32::System::Threading::GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    // Kernel time includes idle time.
    (ok != 0).then(|| (ft(idle), ft(kernel) + ft(user)))
}

fn ram_percent() -> Option<f64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    let ok = unsafe { GlobalMemoryStatusEx(&mut m) };
    (ok != 0 && m.ullTotalPhys > 0).then(|| 100.0 * (1.0 - m.ullAvailPhys as f64 / m.ullTotalPhys as f64))
}

/// Physical, non-filter, non-loopback adapter (flags: bit0 hardware, bit1 filter; type 24 = loopback).
/// Link state is ignored on purpose: a down adapter's counters are frozen (adds 0), and dropping it would
/// make its lifetime counter re-enter the sum as one huge spike when the link returns.
fn counts(if_type: u32, _oper_status: i32, flags: u8) -> bool {
    flags & 1 != 0 && flags & 2 == 0 && if_type != 24
}

/// (received, sent) bytes over all physical adapters that are up (filter/loopback interfaces would double count).
fn net_bytes() -> Option<(u64, u64)> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    if unsafe { GetIfTable2(&mut table) } != 0 || table.is_null() {
        return None;
    }
    let (mut rx, mut tx) = (0u64, 0u64);
    unsafe {
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        for r in rows {
            if counts(r.Type, r.OperStatus, r.InterfaceAndOperStatusFlags._bitfield) {
                rx += r.InOctets;
                tx += r.OutOctets;
            }
        }
        FreeMibTable(table as _);
    }
    Some((rx, tx))
}

/// NVIDIA's library by its full path: by name alone, a planted nvml.dll beside deckd.exe would be loaded.
fn load_nvml() -> Option<nvml_wrapper::Nvml> {
    let mut dir = [0u16; 260];
    let len = unsafe { windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
    if len == 0 || len >= dir.len() {
        return None;
    }
    let path = std::path::PathBuf::from(String::from_utf16_lossy(&dir[..len])).join("nvml.dll");
    nvml_wrapper::Nvml::builder().lib_path(path.as_os_str()).init().ok()
}

#[derive(Default)]
pub struct Sampler {
    cpu: Option<(u64, u64)>,
    rx: Option<(u64, Instant)>,
    tx: Option<(u64, Instant)>,
    extras: super::extras::Extras,
    nvml: Option<Option<nvml_wrapper::Nvml>>, // loaded on first use; Some(None) = no NVIDIA GPU
}

impl Sampler {
    pub fn sample(&mut self, wants: super::extras::Wants) -> Metrics {
        let now = Instant::now();
        let mut m = Metrics { ram: ram_percent(), ..Default::default() };
        if let Some(c) = cpu_times() {
            m.cpu = cpu_percent(self.cpu, c);
            self.cpu = Some(c);
        }
        if let Some((rx, tx)) = net_bytes() {
            (m.netdown, m.netup) = (rate(self.rx, (rx, now)), rate(self.tx, (tx, now)));
            (self.rx, self.tx) = (Some((rx, now)), Some((tx, now)));
        }
        if let Some((pct, mains)) = super::extras::battery() {
            (m.battery, m.charging) = (Some(pct), mains);
        }
        if let Some((pct, muted)) = super::extras::volume() {
            (m.volume, m.muted) = (Some(pct), muted);
        }
        if wants.latency {
            m.latency = self.extras.latency();
        }
        if wants.top {
            m.top = self.extras.top();
        }
        if !wants.devices.is_empty() {
            m.devices = self.extras.device_batteries(&wants.devices);
        }
        if wants.playing {
            m.playing = self.extras.playing();
        }
        let nvml = self.nvml.get_or_insert_with(load_nvml);
        if let Some(dev) = nvml.as_ref().and_then(|n| n.device_by_index(0).ok()) {
            m.gpu = dev.utilization_rates().ok().map(|u| u.gpu as f64);
            m.gputemp = dev.temperature(nvml_wrapper::enum_wrappers::device::TemperatureSensor::Gpu).ok().map(|t| t as f64);
            if let Ok(i) = dev.memory_info() {
                (m.vram, m.vram_total) = (Some(i.used as f64 / 1_073_741_824.0), Some(i.total as f64 / 1_073_741_824.0));
            }
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs an NVIDIA GPU: cargo test nvml_loads -- --ignored"]
    fn nvml_loads_from_system32() {
        assert!(load_nvml().is_some());
    }
    use std::time::Duration;

    #[test]
    fn cpu_percent_from_deltas() {
        assert_eq!(cpu_percent(Some((100, 1000)), (150, 1200)), Some(75.0));
        assert_eq!(cpu_percent(None, (150, 1200)), None);
        assert_eq!(cpu_percent(Some((100, 1000)), (100, 1000)), None);
    }

    #[test]
    fn rate_and_counter_reset() {
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_secs(2);
        assert_eq!(rate(Some((1_000_000, t0)), (5_000_000, t1)), Some(2.0));
        assert_eq!(rate(None, (5_000_000, t1)), None, "first sample");
        assert_eq!(rate(Some((5_000_000, t0)), (100, t1)), None, "counter reset");
    }

    #[test]
    fn down_adapters_still_count() {
        // A link that drops and returns keeps its lifetime counter: leaving it out of the sum while down
        // made it re-enter as a multi-GB/s spike. Down adapters have frozen counters, so they add 0.
        const HW: u8 = 1;
        assert!(counts(6, 2, HW), "ethernet down");
        assert!(counts(71, 1, HW), "wifi up");
        assert!(!counts(24, 1, HW), "loopback");
        assert!(!counts(6, 1, HW | 2), "filter interface");
        assert!(!counts(6, 1, 0), "virtual (no hardware)");
    }

    #[test]
    fn sampler_reads_this_pc() {
        let mut s = Sampler::default();
        let first = s.sample(Default::default());
        assert!(first.cpu.is_none() && first.netdown.is_none(), "{first:?}");
        let ram = first.ram.unwrap();
        assert!((1.0..=100.0).contains(&ram), "ram {ram}");
        std::thread::sleep(Duration::from_millis(300));
        let second = s.sample(Default::default());
        let cpu = second.cpu.unwrap();
        assert!((0.0..=100.0).contains(&cpu), "cpu {cpu}");
        assert!(second.netdown.unwrap() >= 0.0);
        eprintln!("sample: {second:?}");
        // GPU: only checked for shape; machines without NVIDIA give None.
        if let Some(g) = second.gpu { assert!((0.0..=100.0).contains(&g)); }
    }
}
