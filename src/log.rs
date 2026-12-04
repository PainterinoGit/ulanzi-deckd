//! deckd.log: rotating files, local time with offset, level switchable at runtime.
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::{layer::SubscriberExt, reload, util::SubscriberInitExt, Registry};

/// `<base>.log`, `<base>.1.log` … `<base>.<keep-1>.log`; a write that would pass `max_bytes` rotates first.
pub struct RotatingWriter {
    dir: PathBuf,
    base: String,
    max_bytes: u64,
    keep: usize,
    file: Option<File>,
    len: u64,
}

impl RotatingWriter {
    pub fn open(dir: &Path, base: &str, max_bytes: u64, keep: usize) -> std::io::Result<Self> {
        // Name used before rotation existed; deleted once.
        let _ = std::fs::remove_file(dir.join(format!("{base}.old.log")));
        let mut w = RotatingWriter { dir: dir.into(), base: base.into(), max_bytes, keep, file: None, len: 0 };
        w.reopen()?;
        Ok(w)
    }

    fn path(&self, i: usize) -> PathBuf {
        match i {
            0 => self.dir.join(format!("{}.log", self.base)),
            _ => self.dir.join(format!("{}.{i}.log", self.base)),
        }
    }

    fn reopen(&mut self) -> std::io::Result<()> {
        let f = OpenOptions::new().create(true).append(true).open(self.path(0))?;
        self.len = f.metadata()?.len();
        self.file = Some(f);
        Ok(())
    }

    fn rotate(&mut self) {
        self.file = None;
        // A failed rename (file held open elsewhere) only loses that step; logging goes on.
        for i in (1..self.keep.saturating_sub(1)).rev() {
            let _ = std::fs::rename(self.path(i), self.path(i + 1));
        }
        let moved = std::fs::rename(self.path(0), self.path(1)).is_ok()
            // Held open by a log viewer without delete sharing: copy aside, then empty it.
            || (std::fs::copy(self.path(0), self.path(1)).is_ok()
                && OpenOptions::new().write(true).open(self.path(0)).and_then(|f| f.set_len(0)).is_ok());
        let _ = self.reopen();
        if !moved {
            self.len = 0; // try again after another max_bytes instead of on every line
        }
    }
}

impl Write for RotatingWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.len > 0 && self.len + buf.len() as u64 > self.max_bytes {
            self.rotate();
        }
        if self.file.is_none() {
            self.reopen()?;
        }
        let n = self.file.as_mut().expect("opened above").write(buf)?;
        self.len += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.as_mut().map_or(Ok(()), |f| f.flush())
    }
}

/// Log files that exist, newest first: `deckd.log`, `deckd.1.log`, …
pub fn log_files(dir: &Path) -> Vec<PathBuf> {
    (0..10)
        .map(|i| if i == 0 { dir.join("deckd.log") } else { dir.join(format!("deckd.{i}.log")) })
        .filter(|p| p.exists())
        .collect()
}

/// Windows time-zone bias (UTC = local + bias, minutes) → `+01:00`.
pub fn fmt_offset(bias_minutes: i32) -> String {
    let off = -bias_minutes;
    let sign = if off < 0 { '-' } else { '+' };
    format!("{sign}{:02}:{:02}", off.abs() / 60, off.abs() % 60)
}

/// `2026-12-02 18:30:05.123+01:00`
struct LocalTime;

impl tracing_subscriber::fmt::time::FormatTime for LocalTime {
    fn format_time(&self, w: &mut tracing_subscriber::fmt::format::Writer<'_>) -> std::fmt::Result {
        use windows_sys::Win32::System::SystemInformation::GetLocalTime;
        use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
        // Bias read again at most once a minute (daylight saving switches are rare).
        static BIAS: Mutex<Option<(std::time::Instant, i32)>> = Mutex::new(None);
        let mut cached = BIAS.lock().unwrap_or_else(|e| e.into_inner());
        let bias = match *cached {
            Some((at, b)) if at.elapsed() < std::time::Duration::from_secs(60) => b,
            _ => {
                let mut tz: TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
                let b = match unsafe { GetTimeZoneInformation(&mut tz) } {
                    1 => tz.Bias + tz.StandardBias,
                    2 => tz.Bias + tz.DaylightBias,
                    _ => tz.Bias,
                };
                *cached = Some((std::time::Instant::now(), b));
                b
            }
        };
        drop(cached);
        let t = unsafe {
            let mut t = std::mem::zeroed();
            GetLocalTime(&mut t);
            t
        };
        write!(w, "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}{}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute,
            t.wSecond, t.wMilliseconds, fmt_offset(bias))
    }
}

static LEVEL: OnceLock<reload::Handle<Targets, Registry>> = OnceLock::new();
static DETAILED: AtomicBool = AtomicBool::new(false);

fn targets(detailed: bool) -> Targets {
    // Debug only for deckd itself: libraries (WebSocket, HTTP) would drown it.
    let own = if detailed { LevelFilter::DEBUG } else { LevelFilter::INFO };
    // The picture libraries warn about every font and every odd plugin picture, again and again.
    ["fontdb", "usvg", "resvg"].iter().fold(Targets::new().with_default(LevelFilter::INFO).with_target("deckd", own), |t, lib| t.with_target(*lib, LevelFilter::ERROR))
}

pub fn init(dir: &Path, detailed: bool) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    let writer = Mutex::new(RotatingWriter::open(dir, "deckd", 1_000_000, 5)?);
    let (filter, handle) = reload::Layer::new(targets(detailed));
    DETAILED.store(detailed, Ordering::SeqCst);
    let _ = LEVEL.set(handle);
    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_writer(writer).with_ansi(false).with_timer(LocalTime))
        .try_init()?;
    Ok(())
}

/// Debug lines for deckd on/off, at once.
pub fn set_detailed(on: bool) {
    DETAILED.store(on, Ordering::SeqCst);
    if let Some(h) = LEVEL.get() {
        let _ = h.reload(targets(on));
    }
    tracing::info!("detailed logging {}", if on { "on" } else { "off" });
}

pub fn detailed() -> bool {
    DETAILED.load(Ordering::SeqCst)
}

/// `Windows 11 24H2 (build 26100.4061)`
pub fn windows_version() -> String {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let get = |n: &str| key.as_ref().ok().and_then(|k| k.get_value::<String, _>(n).ok()).unwrap_or_default();
    let build = get("CurrentBuild");
    let ubr = key.as_ref().ok().and_then(|k| k.get_value::<u32, _>("UBR").ok()).map(|u| format!(".{u}")).unwrap_or_default();
    // ProductName still says "Windows 10" on Windows 11.
    let name = if build.parse::<u32>().is_ok_and(|b| b >= 22000) {
        "Windows 11".to_string()
    } else {
        get("ProductName").split_whitespace().take(2).collect::<Vec<_>>().join(" ")
    };
    let name = if name.is_empty() { "Windows".to_string() } else { name };
    let display = get("DisplayVersion");
    let display = if display.is_empty() { String::new() } else { format!(" {display}") };
    format!("{name}{display} (build {build}{ubr})")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("deckd-log-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn line(i: usize) -> Vec<u8> {
        let mut l = format!("line {i:05} ").into_bytes();
        l.resize(99, b'x');
        l.push(b'\n');
        l
    }

    #[test]
    fn rotation_caps_files() {
        let d = tmp("cap");
        let mut w = RotatingWriter::open(&d, "deckd", 1000, 5).unwrap();
        for i in 0..60 {
            w.write_all(&line(i)).unwrap();
        }
        let files = log_files(&d);
        assert_eq!(files.len(), 5, "{files:?}");
        for f in &files {
            assert!(std::fs::metadata(f).unwrap().len() <= 1100, "{f:?}");
        }
        let newest = std::fs::read_to_string(d.join("deckd.log")).unwrap();
        assert!(newest.contains("line 00059"));
        assert!(!d.join("deckd.5.log").exists());
    }

    #[test]
    fn rotation_survives_locked_file() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = tmp("locked");
        let mut w = RotatingWriter::open(&d, "deckd", 1000, 5).unwrap();
        for i in 0..50 {
            w.write_all(&line(i)).unwrap();
        }
        // Held open without FILE_SHARE_DELETE: renames onto/over it fail.
        let _held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2).open(d.join("deckd.4.log")).unwrap();
        for i in 50..80 {
            w.write_all(&line(i)).unwrap();
        }
        assert!(std::fs::read_to_string(d.join("deckd.log")).unwrap().contains("line 00079"));
    }

    #[test]
    fn rotation_cap_holds_when_current_file_locked() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = tmp("curlocked");
        let mut w = RotatingWriter::open(&d, "deckd", 1000, 5).unwrap();
        // A log viewer holding deckd.log without FILE_SHARE_DELETE: it can never be renamed.
        let _held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2).open(d.join("deckd.log")).unwrap();
        for i in 0..60 {
            w.write_all(&line(i)).unwrap();
        }
        assert!(std::fs::metadata(d.join("deckd.log")).unwrap().len() <= 1100);
        assert!(std::fs::read_to_string(d.join("deckd.log")).unwrap().contains("line 00059"));
        assert!(d.join("deckd.1.log").exists(), "older lines copied aside");
    }

    #[test]
    fn offset_format() {
        assert_eq!(fmt_offset(-60), "+01:00");
        assert_eq!(fmt_offset(0), "+00:00");
        assert_eq!(fmt_offset(300), "-05:00");
        assert_eq!(fmt_offset(-330), "+05:30");
    }

    #[test]
    fn picture_libraries_do_not_fill_the_log() {
        for detailed in [false, true] {
            for lib in ["fontdb", "usvg::parser", "resvg"] {
                assert!(!targets(detailed).would_enable(lib, &tracing::Level::WARN), "{lib}");
            }
        }
        assert!(targets(false).would_enable("tungstenite", &tracing::Level::WARN));
    }

    #[test]
    fn old_log_removed() {
        let d = tmp("old");
        std::fs::write(d.join("deckd.old.log"), "x").unwrap();
        let _w = RotatingWriter::open(&d, "deckd", 1000, 5).unwrap();
        assert!(!d.join("deckd.old.log").exists());
    }

    #[test]
    fn windows_version_names_build() {
        let v = windows_version();
        assert!(v.starts_with("Windows ") && v.contains("build "), "{v}");
    }
}
