//! "Create bug report …": one zip with logs, status, a profile summary and deckd.toml, personal data replaced.
use crate::profile::{Profile, Source};
use crate::status::{Part, Status};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const ISSUE_URL: &str = "https://github.com/PainterinoGit/ulanzi-deckd/issues/new?template=bug_report.yml";

/// What identifies this user and PC; replaced in every text of the report.
pub struct Identity {
    pub home: String,
    pub appdata: String,
    pub localappdata: String,
    pub user: String,
    pub pc: String,
    /// Name of the deck profile (the user's own text, may hold their name).
    pub profile: String,
}

impl Identity {
    pub fn current() -> Identity {
        let v = |k: &str| std::env::var(k).unwrap_or_default();
        Identity { home: v("USERPROFILE"), appdata: v("APPDATA"), localappdata: v("LOCALAPPDATA"), user: v("USERNAME"), pc: v("COMPUTERNAME"), profile: String::new() }
    }
}

/// Byte range of the first case-insensitive match of `needle` in `hay` at or after `from`.
fn find_ci(hay: &str, needle: &str, from: usize) -> Option<(usize, usize)> {
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    hay[from..].char_indices().map(|(i, _)| from + i).find_map(|start| {
        let mut rest = hay[start..].chars();
        let mut end = start;
        for n in needle.chars() {
            let h = rest.next()?;
            if lower(h) != lower(n) {
                return None;
            }
            end += h.len_utf8();
        }
        Some((start, end))
    })
}

fn replace_ci(text: &str, needle: &str, with: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some((s, e)) = find_ci(text, needle, at) {
        out.push_str(&text[at..s]);
        out.push_str(with);
        at = e;
    }
    out.push_str(&text[at..]);
    out
}

/// Twitch/Discord account IDs after `broadcaster_id=`, `user_id=` or `"user_id":"` → `<id>` (older deckd logged them).
fn strip_ids(text: &str) -> String {
    let mut out = text.to_string();
    for key in ["broadcaster_id=", "user_id=", "\"user_id\":\""] {
        let mut at = 0;
        while let Some(i) = out[at..].find(key).map(|i| at + i + key.len()) {
            let end = out[i..].find(|c: char| !c.is_ascii_digit()).map_or(out.len(), |e| i + e);
            if end > i {
                out.replace_range(i..end, "<id>");
            }
            at = i;
        }
    }
    out
}

pub fn redact(text: &str, id: &Identity) -> String {
    let text = &strip_ids(text);
    let mut pairs: Vec<(String, &str)> = Vec::new();
    for (path, with) in [(&id.localappdata, "<localappdata>"), (&id.appdata, "<appdata>"), (&id.home, "<home>")] {
        // Also as written with / and as Debug-escaped \\.
        for form in [path.clone(), path.replace('\\', "/"), path.replace('\\', "\\\\")] {
            pairs.push((form, with));
        }
    }
    // The profile folder may be named differently from USERNAME (renamed or Microsoft account).
    let folder = std::path::Path::new(&id.home).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    pairs.push((folder, "<user>"));
    pairs.push((id.profile.clone(), "<profile>"));
    pairs.push((id.pc.clone(), "<pc>"));
    // shortcut: a user name under 3 characters would hit ordinary words everywhere; the paths above still cover it.
    if id.user.chars().count() >= 3 {
        pairs.push((id.user.clone(), "<user>"));
    }
    // Longest first: the AppData paths contain the home path, which contains the user name.
    pairs.retain(|(n, _)| !n.is_empty());
    pairs.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
    pairs.into_iter().fold(text.to_string(), |t, (n, w)| replace_ci(&t, &n, w))
}

/// deckd.toml without the Twitch client ID and device ids (IDs never leave the PC).
fn config_text(text: &str) -> String {
    text.lines()
        .map(|l| {
            let set = |key: &&str| l.trim_start().strip_prefix(*key)
                .and_then(|rest| rest.trim_start().strip_prefix('='))
                .is_some_and(|value| value.trim() != "\"\"");
            match ["client_id", "microphone", "playback_before", "communications", "playback_communications_before"].into_iter().find(set) {
                Some(key) => format!("{key} = \"<set>\""),
                None => l.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

fn part(p: &Part) -> String {
    match p {
        Part::Ok => "ok".into(),
        Part::Off => "off".into(),
        Part::Problem(t) => format!("problem: {t}"),
    }
}

pub fn status_text(s: &Status) -> String {
    format!(
        "deckd {}\n{}\ndeck: {}\nfirmware: {}\nUlanzi Studio running: {}\nprofile: {}\nOBS: {}\nDiscord: {}\nTwitch: {}\nsetup finished: {}\ndetailed logging: {}\n",
        env!("CARGO_PKG_VERSION"),
        crate::log::windows_version(),
        part(&s.deck),
        s.firmware.as_deref().unwrap_or("unknown"),
        s.ulanzi_running,
        // The profile name is the user's own text: only whether there is one.
        if s.profile.is_some() {
            let from = match s.profile_source {
                Some(Source::Own) => "deckd's own",
                Some(Source::Ulanzi) => "from Ulanzi Studio",
                None => "file gone",
            };
            format!("yes, {} pages, {from}", s.pages)
        } else {
            "none".into()
        },
        part(&s.obs),
        part(&s.discord),
        part(&s.twitch),
        !s.setup_pending,
        crate::log::detailed(),
    )
}

/// Page and key counts and action names – no titles, parameters or icons.
pub fn profile_text(p: Option<&Profile>) -> String {
    let Some(p) = p else { return "no profile loaded\n".into() };
    let mut out = format!("{} pages\n", p.pages.len());
    let mut pages: Vec<_> = p.pages.iter().collect();
    pages.sort_by_key(|(id, _)| id.as_str());
    for (id, page) in pages {
        let start = if *id == p.start_page { " (start)" } else { "" };
        out += &format!("page {id}{start}: {} keys\n", page.keys.len());
    }
    let mut actions = std::collections::BTreeMap::<&str, usize>::new();
    for k in p.pages.values().flat_map(|pg| pg.keys.values()) {
        for (action, _) in k.actions() {
            *actions.entry(action).or_default() += 1;
        }
    }
    out += "actions:\n";
    for (a, n) in actions {
        out += &format!("  {a}: {n}\n");
    }
    out
}

/// Reads a file the running deckd may hold open for writing.
/// (file name, text) of each log file; one that rotated away meanwhile is left out.
pub(crate) fn log_entries(files: &[PathBuf]) -> Vec<(String, String)> {
    files.iter()
        .filter_map(|f| Some((f.file_name()?.to_string_lossy().into_owned(), read_shared(f).ok()?)))
        .collect()
}

fn read_shared(path: &Path) -> std::io::Result<String> {
    use std::os::windows::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new().read(true).share_mode(1 | 2 | 4).open(path)?;
    let mut b = Vec::new();
    f.read_to_end(&mut b)?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

/// Local time as YYYYMMDD-HHMMSS, for file names.
pub(crate) fn stamp() -> String {
    let mut t = unsafe { std::mem::zeroed::<windows_sys::Win32::Foundation::SYSTEMTIME>() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

pub fn create(out_dir: &Path, log_dir: &Path, config: &Path, status: &Status, profile: Option<&Profile>, id: &Identity)
    -> anyhow::Result<PathBuf> {
    let mut entries = log_entries(&crate::log::log_files(log_dir));
    entries.push(("status.txt".into(), status_text(status)));
    entries.push(("profile.txt".into(), profile_text(profile)));
    entries.push(("deckd.toml".into(), read_shared(config).map(|t| config_text(&t)).unwrap_or_else(|_| "(none)\n".into())));
    let path = out_dir.join(format!("deckd-bugreport-{}.zip", stamp()));
    let mut w = zip::ZipWriter::new(std::fs::File::create(&path)?);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, text) in entries {
        w.start_file(name, opts)?;
        // CRLF: opens right in every Windows editor.
        w.write_all(redact(&text, id).replace("\r\n", "\n").replace('\n', "\r\n").as_bytes())?;
    }
    w.finish()?;
    Ok(path)
}

/// The user's Desktop (also when Windows moved it into OneDrive).
pub fn desktop() -> anyhow::Result<PathBuf> {
    use windows_sys::Win32::UI::Shell::{FOLDERID_Desktop, SHGetKnownFolderPath};
    let mut p: windows_sys::core::PWSTR = std::ptr::null_mut();
    let hr = unsafe { SHGetKnownFolderPath(&FOLDERID_Desktop, 0, std::ptr::null_mut(), &mut p) };
    let path = if hr == 0 && !p.is_null() {
        let len = (0..).take_while(|&i| unsafe { *p.add(i) } != 0).count();
        Some(String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, len) }))
    } else {
        None
    };
    unsafe { windows_sys::Win32::System::Com::CoTaskMemFree(p as *const _) };
    path.map(PathBuf::from).ok_or_else(|| anyhow::anyhow!("Desktop folder not found ({hr:#x})"))
}

/// Shows the zip in Explorer and opens the issue form.
pub fn show(zip: &Path) {
    let _ = std::process::Command::new("explorer.exe").arg(format!("/select,{}", zip.display())).spawn();
    crate::setup::browser(ISSUE_URL);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn fake() -> Identity {
        Identity {
            home: r"C:\Users\Jane".into(),
            appdata: r"C:\Users\Jane\AppData\Roaming".into(),
            localappdata: r"C:\Users\Jane\AppData\Local".into(),
            user: "Jane".into(),
            pc: "DESKTOP-AB12".into(),
            profile: "Jane Deck".into(),
        }
    }

    #[test]
    fn redacts_profile_folder_and_profile_name() {
        // Account renamed: the folder name differs from USERNAME; paths printed with / or escaped \\.
        let id = Identity { home: r"C:\Users\JaneD".into(), user: "Jane".into(), ..fake() };
        let t = redact(r#"C:/Users/JaneD/x and "C:\\Users\\JaneD\\y" profile "Jane Deck""#, &id);
        assert!(!t.contains("JaneD") && !t.contains("Jane Deck"), "{t}");
        assert!(t.contains("<profile>"), "{t}");
    }

    #[test]
    fn ids_in_old_log_lines_are_removed() {
        let t = redact(r#"POST /clips?broadcaster_id=89825955: 404 {"user_id":"42"} user_id=7"#, &fake());
        assert!(!t.contains("89825955") && !t.contains("42") && !t.contains("=7"), "{t}");
    }

    #[test]
    fn vanished_log_file_is_skipped() {
        let dir = std::env::temp_dir().join(format!("deckd-report-gone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("deckd.log"), "a\n").unwrap();
        let e = log_entries(&[dir.join("deckd.log"), dir.join("deckd.1.log")]);
        assert_eq!(e, vec![("deckd.log".to_string(), "a\n".to_string())]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn zip_texts_use_windows_line_ends() {
        let dir = std::env::temp_dir().join(format!("deckd-report-crlf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("deckd.log"), "one\ntwo\r\n").unwrap();
        let zip = create(&dir, &dir, &dir.join("none.toml"), &crate::status::Status::default(), None, &fake()).unwrap();
        let mut a = zip::ZipArchive::new(std::fs::File::open(&zip).unwrap()).unwrap();
        for n in ["deckd.log", "status.txt"] {
            let mut s = String::new();
            a.by_name(n).unwrap().read_to_string(&mut s).unwrap();
            assert!(s.contains("\r\n") && !s.replace("\r\n", "").contains('\n'), "{n}: {s:?}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn zip_hides_twitch_client_id() {
        let dir = std::env::temp_dir().join(format!("deckd-report-tw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("deckd.toml");
        std::fs::write(&cfg, "[twitch]\nclient_id = \"abc123clientid\"\n[clock]\nfolder = \"Dashboard\"\n").unwrap();
        let zip = create(&dir, &dir, &cfg, &crate::status::Status::default(), None, &fake()).unwrap();
        let mut a = zip::ZipArchive::new(std::fs::File::open(&zip).unwrap()).unwrap();
        let mut s = String::new();
        a.by_name("deckd.toml").unwrap().read_to_string(&mut s).unwrap();
        assert!(!s.contains("abc123clientid") && s.contains("<set>") && s.contains("Dashboard"), "{s}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn redacts_paths_and_names() {
        let t = r"C:\users\jane\AppData\Local\deckd\deckd.log on DESKTOP-ab12 by jane";
        assert_eq!(redact(t, &fake()), r"<localappdata>\deckd\deckd.log on <pc> by <user>");
        assert_eq!(redact(r"C:\Users\Jane\Desktop\x.zip", &fake()), r"<home>\Desktop\x.zip");
    }

    #[test]
    fn status_names_the_profile_source_in_words() {
        let mut s = crate::status::Status { profile: Some("P".into()), pages: 3, profile_source: Some(crate::profile::Source::Own), ..Default::default() };
        assert!(status_text(&s).contains("profile: yes, 3 pages, deckd's own\n"), "{}", status_text(&s));
        s.profile_source = Some(crate::profile::Source::Ulanzi);
        assert!(status_text(&s).contains("profile: yes, 3 pages, from Ulanzi Studio\n"), "{}", status_text(&s));
        s.profile_source = None;
        assert!(status_text(&s).contains("profile: yes, 3 pages, file gone\n"), "{}", status_text(&s));
    }

    #[test]
    fn bug_report_hides_the_microphone_id() {
        let t = config_text("[voice]\nenabled = true\nmicrophone = \"{0.0.1.00000000}.{abc}\"\n");
        assert!(t.contains("microphone = \"<set>\"") && !t.contains("abc"), "{t}");
        assert!(config_text("microphone = \"\"\n").contains("microphone = \"\""));
        let t = config_text("playback_before = \"{0.0.0.00000000}.{xyz}\"\n");
        assert!(!t.contains("xyz"), "{t}");
    }

    #[test]
    fn profile_text_has_no_titles() {
        let p = crate::profile::ulanzi::load_active(std::path::Path::new("tests/fixtures/ulanzi")).unwrap();
        let t = profile_text(Some(&p));
        assert!(t.contains("7 pages"), "{t}");
        assert!(t.contains("com.ulanzi.ulanzideck.page.folder"), "{t}");
        assert!(!t.contains("System"), "{t}");
        assert!(profile_text(None).contains("no profile"));
    }

    #[test]
    fn zip_has_all_parts_redacted() {
        let dir = std::env::temp_dir().join(format!("deckd-report-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (logs, out) = (dir.join("logs"), dir.join("out"));
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        // Writer still open, as in the running deckd.
        let mut w = crate::log::RotatingWriter::open(&logs, "deckd", 1_000_000, 5).unwrap();
        w.write_all(br"INFO restarting from C:\Users\Jane\AppData\Local\deckd\deckd.exe on DESKTOP-AB12").unwrap();
        w.flush().unwrap();
        let status = crate::status::Status { profile: Some("My Deck".into()), ..Default::default() };
        let zip = create(&out, &logs, &dir.join("missing.toml"), &status, None, &fake()).unwrap();
        let name = zip.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.starts_with("deckd-bugreport-") && name.ends_with(".zip") && name.len() == "deckd-bugreport-20261202-183005.zip".len(), "{name}");
        let mut a = zip::ZipArchive::new(std::fs::File::open(&zip).unwrap()).unwrap();
        let mut names: Vec<String> = a.file_names().map(|n| n.unwrap().to_string()).collect();
        names.sort();
        assert_eq!(names, ["deckd.log", "deckd.toml", "profile.txt", "status.txt"]);
        for n in names {
            let mut s = String::new();
            a.by_name(&n).unwrap().read_to_string(&mut s).unwrap();
            assert!(!s.contains("Jane") && !s.contains("DESKTOP-AB12"), "{n}: {s}");
        }
        drop(w);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
