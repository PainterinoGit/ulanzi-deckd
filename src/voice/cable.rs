//! VB-CABLE: fetch VB-Audio's package, check who signed it, run its installer and leave Windows' defaults as they were.

use super::devices::{find_cable, Cable, Devices};
use anyhow::{ensure, Context};
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub struct Source {
    /// The page that names the newest package.
    pub page: &'static str,
    /// Packages are only taken from here.
    pub host: &'static str,
    pub fallback: &'static str,
    /// Serial number in the signer's certificate: VB-Audio's company register number.
    pub signer_serial: &'static str,
}

pub const VB_CABLE: Source = Source {
    page: "https://vb-audio.com/Cable/",
    host: "https://download.vb-audio.com/Download_CABLE/",
    fallback: "https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack46.zip",
    signer_serial: "423 734 177",
};

const PAGE_MAX: u64 = 2 * 1024 * 1024;
const ZIP_MAX: u64 = 10 * 1024 * 1024;
const SETUP: &str = "VBCABLE_Setup_x64.exe";
/// The user said no to the administrator prompt.
pub const CANCELLED: &str = "Installation abgebrochen";

/// The package with the highest number the page links to, else the fallback.
pub fn latest(page_html: &str, src: &Source) -> String {
    let start = format!("{}VBCABLE_Driver_Pack", src.host);
    let highest = page_html
        .split(&start)
        .skip(1)
        .filter_map(|rest| {
            let digits = &rest[..rest.find(|c: char| !c.is_ascii_digit())?];
            rest[digits.len()..].starts_with(".zip").then_some(())?;
            digits.parse::<u32>().ok()
        })
        .max();
    highest.map_or_else(|| src.fallback.to_string(), |n| format!("{start}{n}.zip"))
}

fn download(url: &str, https: bool, max: u64) -> anyhow::Result<Vec<u8>> {
    let agent: ureq::Agent = ureq::Agent::config_builder().https_only(https).max_redirects(3).timeout_global(Some(Duration::from_secs(120))).build().into();
    let mut r = agent.get(url).header("User-Agent", "deckd").call().context("VB-Audio ist nicht erreichbar")?;
    let mut bytes = Vec::new();
    r.body_mut().with_config().limit(max + 1).reader().read_to_end(&mut bytes).context("der Download brach ab")?;
    ensure!(bytes.len() as u64 <= max, "der Download ist unerwartet groß");
    Ok(bytes)
}

/// The unpacked package: its installer and what every file must hold.
#[derive(Debug)]
pub struct Package {
    pub setup: PathBuf,
    folder: PathBuf,
    files: Vec<(std::ffi::OsString, Vec<u8>)>,
}

/// SYSTEM and administrators: everything. The owner (deckd's user, not elevated): read, run and delete, but add
/// nothing and change no permissions. The owner entry replaces the rights an owner otherwise always has.
const SEALED: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1300e9;;;OW)";

fn set_permissions(folder: &Path, sddl: &str) -> anyhow::Result<()> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
    use windows_sys::Win32::Security::{SetFileSecurityW, DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION};
    let (path, text) = (wide(folder.as_os_str()), wide(sddl.as_ref()));
    unsafe {
        let mut descriptor = std::ptr::null_mut();
        ensure!(ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), SDDL_REVISION_1, &mut descriptor, std::ptr::null_mut()) != 0, "Berechtigungen nicht lesbar");
        let set = SetFileSecurityW(path.as_ptr(), DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, descriptor);
        LocalFree(descriptor as _);
        ensure!(set != 0, "der Download-Ordner lässt sich nicht verriegeln");
    }
    Ok(())
}

impl Package {
    /// The installer runs as administrator and would load what lies beside it. So before it starts, nothing can be
    /// added to its folder and no file changed (as long as the returned handles live); then the folder must hold
    /// exactly the package.
    pub fn seal(&self) -> anyhow::Result<Vec<std::fs::File>> {
        set_permissions(&self.folder, SEALED)?;
        let mut held = Vec::new();
        for (name, expected) in &self.files {
            // No writing, renaming or deleting while this is open; it also keeps the folders above in place.
            let mut file = std::fs::OpenOptions::new().read(true).share_mode(1 /* FILE_SHARE_READ */).open(self.folder.join(name))?;
            let mut found = Vec::new();
            (&mut file).take(expected.len() as u64 + 1).read_to_end(&mut found)?;
            ensure!(found == *expected, "eine Datei des Pakets wurde verändert");
            held.push(file);
        }
        ensure!(std::fs::read_dir(&self.folder)?.count() == self.files.len(), "im Download-Ordner liegen fremde Dateien");
        Ok(held)
    }
}

/// Downloads the newest package into the fresh folder `into`; `check` sees every program.
pub fn fetch(src: &Source, into: &Path, check: &dyn Fn(&Path) -> anyhow::Result<()>) -> anyhow::Result<Package> {
    let https = src.page.starts_with("https:");
    // Without the page the known package still installs.
    let page = download(src.page, https, PAGE_MAX).unwrap_or_default();
    let package = download(&latest(&String::from_utf8_lossy(&page), src), https, ZIP_MAX)?;
    if into.exists() {
        std::fs::remove_dir_all(into).context("der Download-Ordner lässt sich nicht leeren")?;
    }
    if let Some(parent) = into.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::create_dir(into).context("der Download-Ordner lässt sich nicht anlegen")?;
    let mut files = Vec::new();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(package)).context("der Download ist kein ZIP")?;
    let (mut programs, mut unpacked) = (Vec::new(), 0u64);
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let name = entry.enclosed_name().context("das Paket will außerhalb seines Ordners schreiben")?;
        let path = into.join(&name);
        // VB-Audio's package is flat, and only one folder has to be sealed.
        ensure!(!entry.is_dir() && name.components().count() == 1, "das Paket enthält Unterordner");
        // Windows drops trailing dots and spaces, so "x.dll." is a DLL too.
        let lower = name.to_string_lossy().to_ascii_lowercase();
        let lower = lower.trim_end_matches(['.', ' ']);
        // An installer run as administrator would load a DLL lying beside it.
        ensure!(!lower.ends_with(".dll"), "das Paket enthält eine DLL");
        let mut bytes = Vec::new();
        (&mut entry).take(ZIP_MAX + 1).read_to_end(&mut bytes)?;
        unpacked += bytes.len() as u64;
        ensure!(unpacked <= 4 * ZIP_MAX, "das Paket ist unerwartet groß");
        std::fs::write(&path, &bytes)?;
        files.push((name.into_os_string(), bytes));
        if lower.ends_with(".exe") {
            programs.push(path);
        }
    }
    for exe in &programs {
        check(exe)?;
    }
    let setup = into.join(SETUP);
    ensure!(programs.contains(&setup), "im Paket fehlt {SETUP}");
    Ok(Package { setup, folder: into.to_path_buf(), files })
}

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

/// Windows trusts the signature, and the signer's certificate carries `serial`.
pub fn check_signature(exe: &Path, serial: &str) -> anyhow::Result<()> {
    use windows_sys::Win32::Security::Cryptography::{CertGetNameStringW, CERT_NAME_ATTR_TYPE};
    use windows_sys::Win32::Security::WinTrust::*;
    let path = wide(exe.as_os_str());
    unsafe {
        let mut file: WINTRUST_FILE_INFO = std::mem::zeroed();
        file.cbStruct = size_of::<WINTRUST_FILE_INFO>() as u32;
        file.pcwszFilePath = path.as_ptr();
        let mut data: WINTRUST_DATA = std::mem::zeroed();
        data.cbStruct = size_of::<WINTRUST_DATA>() as u32;
        data.dwUIChoice = WTD_UI_NONE;
        data.fdwRevocationChecks = WTD_REVOKE_WHOLECHAIN;
        data.dwUnionChoice = WTD_CHOICE_FILE;
        data.Anonymous.pFile = &mut file;
        data.dwStateAction = WTD_STATEACTION_VERIFY;
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        let window = windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE as _;
        let verdict = WinVerifyTrust(window, &mut action, &mut data as *mut _ as _);
        let signed_by = (verdict == 0).then(|| {
            let provider = WTHelperProvDataFromStateData(data.hWVTStateData);
            let signer = if provider.is_null() { std::ptr::null_mut() } else { WTHelperGetProvSignerFromChain(provider, 0, 0, 0) };
            if signer.is_null() || (*signer).csCertChain == 0 {
                return String::new();
            }
            // The first certificate of the chain is the signer's own.
            let certificate = (*(*signer).pasCertChain).pCert;
            let mut text = [0u16; 128];
            // 2.5.4.5: the subject's serialNumber attribute.
            let n = CertGetNameStringW(certificate, CERT_NAME_ATTR_TYPE, 0, c"2.5.4.5".as_ptr() as _, text.as_mut_ptr(), text.len() as u32);
            String::from_utf16_lossy(&text[..(n as usize).saturating_sub(1)])
        });
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(window, &mut action, &mut data as *mut _ as _);
        let signed_by = signed_by.with_context(|| format!("die Signatur des Installers ist ungültig (0x{verdict:08x})"))?;
        ensure!(signed_by == serial, "der Installer ist nicht von VB-Audio signiert");
    }
    Ok(())
}

/// Runs `exe` with the administrator prompt and waits until it ends.
pub fn launch_elevated(exe: &Path) -> anyhow::Result<()> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED};
    use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    use windows_sys::Win32::System::Threading::{WaitForSingleObject, INFINITE};
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    let (verb, file) = (wide("runas".as_ref()), wide(exe.as_os_str()));
    let folder = wide(exe.parent().unwrap_or(exe).as_os_str());
    unsafe {
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpDirectory = folder.as_ptr();
        info.nShow = 1; // SW_SHOWNORMAL
        if ShellExecuteExW(&mut info) == 0 {
            match GetLastError() {
                ERROR_CANCELLED => anyhow::bail!(CANCELLED),
                code => anyhow::bail!("der Installer startet nicht (Fehler {code})"),
            }
        }
        if !info.hProcess.is_null() {
            WaitForSingleObject(info.hProcess, INFINITE);
            CloseHandle(info.hProcess);
        }
    }
    Ok(())
}

fn is_cable(list: &[(String, String)], id: &str) -> bool {
    list.iter().any(|(i, name)| i == id && name.starts_with("CABLE") && name.contains("VB-Audio"))
}

/// The default devices before the cable came; a cable device is not worth remembering.
#[derive(Debug, Clone, Default)]
pub struct Defaults {
    playback: Option<String>,
    recording: Option<String>,
}

impl Defaults {
    pub fn of(d: &dyn Devices) -> Self {
        let (render, capture) = (d.render(), d.capture());
        Defaults {
            playback: d.default_render().filter(|id| !is_cable(&render, id)),
            recording: d.default_capture().filter(|id| !is_cable(&capture, id)),
        }
    }
}

fn change(config: &Path, change: impl FnOnce(&mut crate::config::VoiceCfg)) -> anyhow::Result<()> {
    let mut c = crate::config::load_checked(config).map_err(anyhow::Error::msg)?;
    let before = c.voice.clone();
    change(&mut c.voice);
    if c.voice != before {
        c.save(config)?;
    }
    Ok(())
}

/// Written before the installer runs, so a restart of Windows in the middle loses nothing.
fn remember(config: &Path, before: &Defaults) -> anyhow::Result<()> {
    change(config, |v| {
        if v.microphone.is_empty() {
            v.microphone = before.recording.clone().unwrap_or_default();
        }
        if let Some(p) = &before.playback {
            v.playback_before = p.clone();
        }
    })
}

/// Gives back a default that the cable took.
fn restore(d: &dyn Devices, before: &Defaults) {
    for (current, list, wanted) in [(d.default_render(), d.render(), &before.playback), (d.default_capture(), d.capture(), &before.recording)] {
        if let (Some(current), Some(wanted)) = (current, wanted) {
            if is_cable(&list, &current) {
                super::devices::set(d, wanted);
            }
        }
    }
}

/// Both ends of the cable at full volume.
pub fn configure(d: &dyn Devices, cable: &Cable) {
    for end in [&cable.input, &cable.output] {
        if let Err(e) = d.set_volume(end, 1.0) {
            tracing::warn!("voice changer: cable volume not set: {}", e.to_string().replace(end.as_str(), "<device>"));
        }
    }
}

/// The cable is there for the first time: defaults back, volume up, the real microphone remembered.
/// Does nothing without a cable.
pub fn settle(d: &dyn Devices, config: &Path, before: &Defaults) -> bool {
    let Some(cable) = find_cable(d) else { return false };
    restore(d, before);
    configure(d, &cable);
    if let Err(e) = remember(config, before).and_then(|_| change(config, |v| v.playback_before.clear())) {
        tracing::warn!("voice changer: settings not written: {e:#}");
    }
    true
}

/// At deckd's start: Windows was restarted before the defaults could be given back.
pub fn repair_playback(d: &dyn Devices, config: &Path) {
    let wanted = crate::config::load(config).voice.playback_before;
    if wanted.is_empty() {
        return;
    }
    settle(d, config, &Defaults { playback: Some(wanted), recording: None });
}

#[derive(Debug, Default)]
struct Progress {
    state: &'static str,
    error: String,
}

/// The installation running in the background: idle, downloading, waiting, done, restart or failed.
#[derive(Debug, Clone, Default)]
pub struct Job(Arc<Mutex<Progress>>);

impl Job {
    fn locked(&self) -> MutexGuard<'_, Progress> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn get(&self) -> (&'static str, String) {
        let p = self.locked();
        (if p.state.is_empty() { "idle" } else { p.state }, p.error.clone())
    }
    pub fn running(&self) -> bool {
        matches!(self.get().0, "downloading" | "waiting")
    }
    /// False while an installation runs.
    pub fn begin(&self) -> bool {
        let mut p = self.locked();
        if matches!(p.state, "downloading" | "waiting") {
            return false;
        }
        *p = Progress { state: "downloading", error: String::new() };
        true
    }
    fn set(&self, state: &'static str, error: String) {
        *self.locked() = Progress { state, error };
    }
}

pub struct Setup<'a> {
    pub src: &'a Source,
    pub check: &'a dyn Fn(&Path) -> anyhow::Result<()>,
    pub launch: &'a dyn Fn(&Path) -> anyhow::Result<()>,
    /// How long the cable may take to show up after the installer ended.
    pub wait: Duration,
}

fn installed(s: &Setup, d: &dyn Devices, dir: &Path, config: &Path, job: &Job) -> anyhow::Result<&'static str> {
    let package = fetch(s.src, dir, s.check)?;
    // Held until the installer ended: the checked bytes are the ones that run.
    let held = package.seal()?;
    let before = Defaults::of(d);
    remember(config, &before)?;
    job.set("waiting", String::new());
    let launched = (s.launch)(&package.setup);
    drop(held);
    if let Err(e) = launched {
        restore(d, &before);
        let _ = change(config, |v| v.playback_before.clear());
        return Err(e);
    }
    let until = Instant::now() + s.wait;
    while find_cable(d).is_none() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5).max(s.wait / 40));
    }
    if settle(d, config, &before) {
        return Ok("done");
    }
    restore(d, &before);
    Ok("restart")
}

/// Fetches, checks and runs the installer; `job` tells how far it is. The download folder goes away afterwards.
pub fn install(s: &Setup, d: &dyn Devices, dir: &Path, config: &Path, job: &Job) {
    let outcome = installed(s, d, dir, config, job);
    let _ = std::fs::remove_dir_all(dir);
    match outcome {
        Ok(state) => {
            tracing::info!("voice changer: VB-CABLE installer finished ({state})");
            job.set(state, String::new());
        }
        Err(e) => {
            tracing::warn!("voice changer: VB-CABLE not installed: {e:#}");
            job.set("failed", e.to_string());
        }
    }
}

/// `install` of the real package with the real devices, on its own thread.
pub fn start(deckd_toml: PathBuf, job: Job) {
    std::thread::spawn(move || {
        let Ok(local) = std::env::var("LOCALAPPDATA") else { return job.set("failed", "LOCALAPPDATA fehlt".into()) };
        let setup = Setup {
            src: &VB_CABLE,
            check: &|exe| check_signature(exe, VB_CABLE.signer_serial),
            launch: &launch_elevated,
            wait: Duration::from_secs(15),
        };
        install(&setup, &super::devices::WinDevices, &Path::new(&local).join(r"deckd\vbcable"), &deckd_toml, &job);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testutil::temp;
    use crate::voice::devices::tests::{Fake, CABLE_IN, CABLE_OUT, MIC};
    use std::io::Write;

    const SPEAKER: &str = "{0.0.0.00000000}.{sp}";

    fn zip(entries: &[&str]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for name in entries {
            z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b"MZ not signed").unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    /// VB-Audio's stand-in: the page names one package.
    fn site(entries: &[&str]) -> Source {
        let srv = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", srv.server_addr().to_ip().unwrap());
        let package = zip(entries);
        let page = format!(r#"<a href="{base}/dl/VBCABLE_Driver_Pack47.zip">Download</a>"#);
        std::thread::spawn(move || {
            for req in srv.incoming_requests() {
                let body = match req.url() {
                    "/Cable/" => page.clone().into_bytes(),
                    "/dl/VBCABLE_Driver_Pack47.zip" => package.clone(),
                    _ => Vec::new(),
                };
                let _ = req.respond(tiny_http::Response::from_data(body));
            }
        });
        let text = |s: String| -> &'static str { s.leak() };
        Source { page: text(format!("{base}/Cable/")), host: text(format!("{base}/dl/")), fallback: text(format!("{base}/dl/none.zip")), signer_serial: "423 734 177" }
    }

    const PACK: [&str; 3] = ["VBCABLE_Setup_x64.exe", "vbMmeCable64_win10.inf", "vbaudio_cable64_win10.sys"];

    fn trusted(_: &Path) -> anyhow::Result<()> {
        Ok(())
    }

    fn run(tag: &str, devices: &Fake, launch: &dyn Fn(&Path) -> anyhow::Result<()>) -> (Job, PathBuf, PathBuf) {
        let root = temp(tag);
        let (dir, config) = (root.join("vbcable"), root.join("deckd.toml"));
        let job = Job::default();
        assert!(job.begin());
        install(&Setup { src: &site(&PACK), check: &trusted, launch, wait: Duration::from_millis(10) }, devices, &dir, &config, &job);
        (job, dir, config)
    }

    #[test]
    fn takes_the_highest_pack_from_the_page() {
        let page = r#"<a href="https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack43.zip">old</a>
            <a href="https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack102.zip">new</a>
            <a href="https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack46.zip">other</a>"#;
        assert_eq!(latest(page, &VB_CABLE), "https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack102.zip");
    }

    #[test]
    fn foreign_links_on_the_page_are_ignored() {
        let page = r#"<a href="https://evil.example/Download_CABLE/VBCABLE_Driver_Pack999.zip">x</a>
            <a href="https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack998.exe">y</a>
            <a href="https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack46.zip">z</a>"#;
        assert_eq!(latest(page, &VB_CABLE), "https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack46.zip");
    }

    #[test]
    fn falls_back_without_a_match() {
        assert_eq!(latest("<html>moved</html>", &VB_CABLE), VB_CABLE.fallback);
    }

    #[test]
    fn refuses_a_package_with_a_dll() {
        let src = site(&["VBCABLE_Setup_x64.exe", "version.DLL"]);
        let dir = temp("cable-dll").join("vbcable");
        let e = fetch(&src, &dir, &trusted).unwrap_err().to_string();
        assert!(e.contains("DLL"), "{e}");
    }

    #[test]
    fn unpacks_nothing_outside_its_folder() {
        let src = site(&["../escaped.txt", "VBCABLE_Setup_x64.exe"]);
        let root = temp("cable-out");
        assert!(fetch(&src, &root.join("vbcable"), &trusted).is_err());
        assert!(!root.join("escaped.txt").exists());
    }

    fn fetched(tag: &str) -> (Package, PathBuf) {
        let dir = temp(tag).join("vbcable");
        (fetch(&site(&PACK), &dir, &trusted).unwrap(), dir)
    }

    #[test]
    fn sealed_folder_takes_nothing_new() {
        let (package, dir) = fetched("cable-seal");
        let held = package.seal().unwrap();
        assert!(std::fs::write(dir.join("version.dll"), b"MZ").is_err(), "no planted DLL beside the installer");
        assert!(std::fs::create_dir(dir.join("VBCABLE_Setup_x64.exe.local")).is_err());
        assert!(std::fs::write(&package.setup, b"MZ other").is_err());
        assert!(std::fs::rename(&dir, dir.with_extension("away")).is_err());
        drop(held);
        std::fs::remove_dir_all(&dir).expect("deckd can still clear it away");
    }

    #[test]
    fn a_file_planted_before_the_seal_is_noticed() {
        let (package, dir) = fetched("cable-planted");
        std::fs::write(dir.join("version.dll"), b"MZ").unwrap();
        assert!(package.seal().is_err());
    }

    #[test]
    fn a_file_changed_before_the_seal_is_noticed() {
        let (package, _) = fetched("cable-changed");
        std::fs::write(&package.setup, b"MZ other").unwrap();
        assert!(package.seal().is_err());
    }

    #[test]
    fn a_package_with_folders_is_refused() {
        let src = site(&["VBCABLE_Setup_x64.exe", "more/file.inf"]);
        assert!(fetch(&src, &temp("cable-folder").join("vbcable"), &trusted).is_err());
    }

    #[test]
    fn unsigned_installer_is_refused() {
        let src = site(&PACK);
        let dir = temp("cable-unsigned").join("vbcable");
        assert!(fetch(&src, &dir, &|exe| check_signature(exe, src.signer_serial)).is_err());
    }

    #[test]
    fn installer_stealing_the_defaults_is_undone() {
        let d = Fake::with(MIC.0);
        let (job, dir, config) = run("cable-steal", &d, &|exe| {
            assert!(exe.ends_with("VBCABLE_Setup_x64.exe") && exe.is_file());
            assert!(std::fs::write(exe.with_file_name("version.dll"), b"MZ").is_err(), "sealed while it runs");
            d.set_default(CABLE_IN.0)?;
            d.set_default(CABLE_OUT.0)
        });
        assert_eq!(job.get(), ("done", String::new()));
        assert_eq!((d.playback.lock().unwrap().as_str(), d.default.lock().unwrap().as_str()), (SPEAKER, MIC.0));
        let c = crate::config::load(&config).voice;
        assert_eq!((c.microphone.as_str(), c.playback_before.as_str()), (MIC.0, ""));
        assert!(!dir.exists(), "the download is removed");
    }

    #[test]
    fn missing_cable_afterwards_asks_for_restart() {
        let mut d = Fake::with(MIC.0);
        d.capture = vec![MIC];
        let (job, _, config) = run("cable-restart", &d, &|_| Ok(()));
        assert_eq!(job.get().0, "restart");
        assert_eq!(crate::config::load(&config).voice.playback_before, SPEAKER, "kept for the start after the restart");
    }

    #[test]
    fn cancelled_prompt_is_reported() {
        let d = Fake::with(MIC.0);
        let (job, dir, _) = run("cable-cancel", &d, &|_| anyhow::bail!(CANCELLED));
        assert_eq!(job.get(), ("failed", "Installation abgebrochen".to_string()));
        assert!(!dir.exists());
    }

    #[test]
    fn configure_sets_cable_volume_and_keeps_the_microphone() {
        let d = Fake::with(MIC.0);
        let config = temp("cable-conf").join("deckd.toml");
        settle(&d, &config, &Defaults::of(&d));
        assert_eq!(*d.volumes.lock().unwrap(), [(CABLE_IN.0.to_string(), 1.0), (CABLE_OUT.0.to_string(), 1.0)]);
        assert_eq!(crate::config::load(&config).voice.microphone, MIC.0);
        let mut c = crate::config::load(&config);
        c.voice.microphone = "{chosen}".into();
        c.save(&config).unwrap();
        settle(&d, &config, &Defaults::of(&d));
        assert_eq!(crate::config::load(&config).voice.microphone, "{chosen}");
    }

    #[test]
    fn playback_default_is_restored_after_a_windows_restart() {
        let d = Fake::with(MIC.0);
        d.set_default(CABLE_IN.0).unwrap();
        let config = temp("cable-boot").join("deckd.toml");
        let mut c = crate::config::Config::default();
        c.voice.playback_before = SPEAKER.into();
        c.save(&config).unwrap();
        repair_playback(&d, &config);
        assert_eq!(d.playback.lock().unwrap().as_str(), SPEAKER);
        assert_eq!(crate::config::load(&config).voice.playback_before, "");
    }

    #[test]
    #[ignore = "needs VB-Audio's installer: VBCABLE_SETUP=path"]
    fn real_installer_signature_is_accepted() {
        let exe = std::env::var("VBCABLE_SETUP").expect("VBCABLE_SETUP");
        check_signature(Path::new(&exe), VB_CABLE.signer_serial).unwrap();
        assert!(check_signature(Path::new(&exe), "1").is_err(), "another publisher is refused");
    }
}
