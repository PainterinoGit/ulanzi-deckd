// Release build runs without a console window (autostart); CLI modes attach to the caller's console.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod config;
mod device;
mod discord;
mod guard;
mod install;
mod key;
mod live;
mod log;
mod nav;
mod obs;
mod profile;
mod render;
mod report;
mod runner;
mod service;
mod setup;
mod status;
mod sysmon;
mod tray;
mod twitch;
mod winio;

use runner::{Runner, Step};
use std::path::PathBuf;

fn local_hms() -> String {
    let mut t = unsafe { std::mem::zeroed::<windows_sys::Win32::Foundation::SYSTEMTIME>() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond)
}

fn main() -> anyhow::Result<()> {
    let log_dir = PathBuf::from(std::env::var("LOCALAPPDATA")?).join("deckd");
    log::init(&log_dir, false)?;
    tracing::info!("deckd {} on {}", env!("CARGO_PKG_VERSION"), log::windows_version());
    // No console in release: without this a panic ends deckd with nothing in the log.
    std::panic::set_hook(Box::new(|info| tracing::error!("panic: {info}")));
    // ShellExecute may load shell extensions (.lnk, protocol handlers) that need an STA.
    unsafe {
        use windows_sys::Win32::System::Com::*;
        CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    // --autostart (Windows start) and --restarted (after "Done") are normal runs, not CLI commands.
    let cli = args.first().filter(|a| *a != "--autostart" && *a != "--restarted").cloned();
    if cli.is_some() {
        // So println! reaches the terminal that started us (no console of our own in release).
        unsafe { windows_sys::Win32::System::Console::AttachConsole(windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS) };
    }
    match cli.as_deref() {
        // CLI errors also go to deckd.log: the release build may have no console to print them.
        Some("--twitch-login") => return twitch_login().inspect_err(|e| tracing::error!("twitch login: {e:#}")),
        Some("--discord-login") => return discord_login().inspect_err(|e| tracing::error!("discord login: {e:#}")),
        Some("--install") => return install_autostart(),
        Some("--uninstall") => {
            install::uninstall(install::RUN_KEY, &deckd_dir()?.join("ulanzi-run.txt"))?;
            println!("deckd removed from autostart, Ulanzi Studio's autostart restored.");
            return Ok(());
        }
        Some(other) => anyhow::bail!("unknown option {other}"),
        None => {}
    }
    const MUTEX: &str = r"Local\deckd";
    let mut instance = if args.iter().any(|a| a == "--restarted") {
        // The predecessor releases the mutex just before starting us.
        service::single_instance_wait(MUTEX, std::time::Duration::from_secs(5))
    } else {
        service::single_instance(MUTEX)
    };
    if instance.is_none() {
        tracing::info!("deckd already running, exiting");
        return Ok(());
    }
    let status = status::Shared::default();
    let _ = STATUS.set(status.clone());
    status.lock().expect("status lock").setup_pending = !deckd_dir()?.join(setup::SETUP_DONE).exists();
    let tray = tray::start(status.clone(), || install::is_installed(install::RUN_KEY));
    if setup::opens_setup(&deckd_dir()?, &args) {
        let _ = on_tray(tray::TrayCmd::OpenSetup);
    }
    // Once per process: the tray switch then holds until deckd really restarts.
    if config::load(&deckd_dir()?.join("deckd.toml")).log.level.eq_ignore_ascii_case("debug") {
        log::set_detailed(true);
    }
    loop {
        // Without a console, stderr is lost: put fatal errors into deckd.log too.
        let exit = run(status.clone(), &tray).inspect_err(|e| tracing::error!("fatal: {e:#}"));
        match exit {
            Ok(Exit::Restart) => {
                let exe = restart_exe();
                tracing::info!("restarting from {}", exe.display());
                tray::remove();
                let spawn = || std::process::Command::new(&exe).arg("--restarted").spawn().is_ok();
                if service::hand_over(&mut instance, MUTEX, &spawn) {
                    return Ok(());
                }
                tracing::warn!("restart failed, deckd keeps running");
                tray::restore("deckd", "Restart failed – the new settings apply after the next start of deckd.");
                RESTART.store(false, std::sync::atomic::Ordering::SeqCst);
                status.lock().expect("status lock").setup_pending = !deckd_dir()?.join(setup::SETUP_DONE).exists();
            }
            other => {
                tray::remove();
                return other.map(|_| ());
            }
        }
    }
}

/// Set by the setup page when "Start with Windows" copied this exe to the install place.
static COPIED_TO: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

fn restart_exe() -> PathBuf {
    let copied = COPIED_TO.lock().unwrap_or_else(|e| e.into_inner()).clone();
    service::restart_exe(copied, std::env::current_exe().unwrap_or_default())
}

/// Why the run loop ended.
#[derive(Debug)]
enum Exit {
    /// Quit was chosen in the tray.
    Quit,
    /// "Done" on the setup page: start again to apply logins and settings.
    Restart,
}

/// Runs a tray menu command; Err(Exit::Quit) ends deckd.
fn on_tray(cmd: tray::TrayCmd) -> Result<(), Exit> {
    use actions::Os;
    use tray::TrayCmd::*;
    let r = match cmd {
        OpenSetup => setup_api().map(|mut api| setup::open_page(
            move || Box::new(move |m, p, b| api.handle(m, p, b)),
            || RESTART.store(true, std::sync::atomic::Ordering::SeqCst),
        )),
        OpenUlanzi => {
            let backup = deckd_dir().ok().and_then(|d| std::fs::read_to_string(d.join("ulanzi-run.txt")).ok());
            let exe = tray::ulanzi_exe(backup.as_deref());
            actions::WinOs::default().shell_open(&exe.to_string_lossy())
        }
        OpenLog => std::env::var("LOCALAPPDATA").map_err(anyhow::Error::from)
            .and_then(|d| actions::WinOs::default().shell_open(&format!(r"{d}\deckd\deckd.log"))),
        ToggleDetailedLog => {
            log::set_detailed(!log::detailed());
            Ok(())
        }
        // Reading and packing up to 5 MB of logs must not pause the keys.
        BugReport => {
            std::thread::spawn(|| {
                if let Err(e) = bug_report() {
                    tracing::warn!("bug report: {e:#}");
                    tray::notify("deckd", &format!("Bug report failed: {e:#}"));
                }
            });
            Ok(())
        }
        ToggleAutostart if install::is_installed(install::RUN_KEY) => {
            deckd_dir().and_then(|d| install::uninstall(install::RUN_KEY, &d.join("ulanzi-run.txt")))
        }
        ToggleAutostart => install_autostart(),
        Quit => return Err(Exit::Quit),
    };
    if let Err(e) = r {
        tracing::warn!("tray {cmd:?}: {e:#}");
        tray::notify("deckd", &format!("{e:#}"));
    }
    Ok(())
}

/// Waits up to `d` for tray commands; Err when deckd should quit or restart.
fn tray_wait(rx: &std::sync::mpsc::Receiver<tray::TrayCmd>, d: std::time::Duration) -> Result<(), Exit> {
    let until = std::time::Instant::now() + d;
    loop {
        if RESTART.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(Exit::Restart);
        }
        let left = until.saturating_duration_since(std::time::Instant::now());
        match rx.recv_timeout(left) {
            Ok(cmd) => on_tray(cmd)?,
            Err(_) => return Ok(()), // timeout, or tray thread gone (deckd keeps running without it)
        }
        if left.is_zero() {
            return Ok(());
        }
    }
}

/// Copies deckd to %LOCALAPPDATA%\deckd and starts it with Windows instead of Ulanzi Studio.
fn install_autostart() -> anyhow::Result<()> {
    let target = PathBuf::from(std::env::var("LOCALAPPDATA")?).join(r"deckd\deckd.exe");
    let me = std::env::current_exe()?;
    if me != target {
        std::fs::copy(&me, &target).map_err(|e| anyhow::anyhow!("copy to {} failed ({e}); stop the running deckd first: Stop-Process -Name deckd", target.display()))?;
    }
    install::install(install::RUN_KEY, &target, &deckd_dir()?.join("ulanzi-run.txt"))?;
    println!("deckd installed: {}\nIt starts with Windows; Ulanzi Studio no longer autostarts (undo: deckd --uninstall).", target.display());
    Ok(())
}

fn deckd_dir() -> anyhow::Result<PathBuf> {
    Ok(PathBuf::from(std::env::var("APPDATA")?).join("deckd"))
}

const TWITCH_API: &str = "https://api.twitch.tv/helix";
pub(crate) const TWITCH_ID: &str = "https://id.twitch.tv/oauth2";

/// Shared with the tray and the setup page.
static STATUS: std::sync::OnceLock<status::Shared> = std::sync::OnceLock::new();

/// deckd asks itself to restart after "Done" on the setup page (applies logins and settings).
static RESTART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn setup_api() -> anyhow::Result<setup::api::Api> {
    let root = PathBuf::from(std::env::var("APPDATA")?).join(r"Ulanzi\UlanziDeck");
    Ok(setup::api::Api {
        status: STATUS.get().cloned().unwrap_or_default(),
        paths: setup::api::Paths {
            deckd_dir: deckd_dir()?,
            run_key: install::RUN_KEY.into(),
            current_exe: std::env::current_exe()?,
            installed_exe: PathBuf::from(std::env::var("LOCALAPPDATA")?).join(r"deckd\deckd.exe"),
        },
        profile: Box::new(move || profile::ulanzi::load_active(&root).ok().map(|p| setup::api::ProfileInfo::of(&p))),
        quit_ulanzi: Box::new(|| guard::quit_with(&mut guard::UlanziProcs, std::time::Duration::from_secs(5))),
        on_copied: Box::new(|p| *COPIED_TO.lock().unwrap_or_else(|e| e.into_inner()) = Some(p)),
        make_report: Box::new(bug_report),
        logins: Default::default(),
    })
}

/// Zip on the Desktop, shown in Explorer, issue form opened.
fn bug_report() -> anyhow::Result<PathBuf> {
    let root = PathBuf::from(std::env::var("APPDATA")?).join(r"Ulanzi\UlanziDeck");
    let status = STATUS.get().map(|s| s.lock().expect("status lock").clone()).unwrap_or_default();
    let profile = profile::ulanzi::load_active(&root).ok();
    let zip = report::create(&report::desktop()?, &PathBuf::from(std::env::var("LOCALAPPDATA")?).join("deckd"),
        &deckd_dir()?.join("deckd.toml"), &status, profile.as_ref(),
        &report::Identity { profile: status.profile.clone().unwrap_or_default(), ..report::Identity::current() })?;
    tracing::info!("bug report written");
    report::show(&zip);
    Ok(zip)
}

fn twitch_client_id() -> anyhow::Result<String> {
    // deckd.toml (written by the setup page) first, the older text file as fallback.
    let from_config = config::load(&deckd_dir()?.join("deckd.toml")).twitch.client_id;
    if !from_config.is_empty() {
        return Ok(from_config);
    }
    let p = deckd_dir()?.join("twitch-client-id.txt");
    let id = std::fs::read_to_string(&p).map_err(|_| anyhow::anyhow!("put your Twitch app's Client-ID into {}", p.display()))?;
    Ok(id.trim().to_string())
}

/// One-time login (device code flow): prints a code, opens twitch.tv/activate, waits for confirmation.
fn twitch_login() -> anyhow::Result<()> {
    let print = |s: setup::login::LoginState| if let setup::login::LoginState::Waiting(t) = s { println!("{t}") };
    setup::login::twitch_login(TWITCH_ID, &twitch_client_id()?, &deckd_dir()?.join("twitch.bin"), &print)?;
    println!("Twitch login saved (encrypted for this Windows user). Restart deckd.");
    Ok(())
}

fn prompt(label: &str, hidden: bool) -> anyhow::Result<String> {
    use std::io::Write;
    use windows_sys::Win32::System::Console::*;
    print!("{label}: ");
    std::io::stdout().flush()?;
    let h = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
    let mut mode = 0;
    let console = unsafe { GetConsoleMode(h, &mut mode) } != 0;
    if hidden && console {
        unsafe { SetConsoleMode(h, mode & !ENABLE_ECHO_INPUT) };
    }
    let mut line = String::new();
    let r = std::io::stdin().read_line(&mut line);
    if hidden && console {
        unsafe { SetConsoleMode(h, mode) };
        println!();
    }
    r?;
    Ok(line.trim().to_string())
}

/// One-time login: Client-ID + Secret of the user's own Discord app, "Authorize" in Discord, tokens saved with DPAPI.
fn discord_login() -> anyhow::Result<()> {
    let client_id = prompt("Discord Client-ID", false)?;
    let secret = prompt("Discord Client-Secret (input hidden)", true)?;
    let print = |s: setup::login::LoginState| if let setup::login::LoginState::Waiting(t) = s { println!("{t}") };
    let (user, _) = setup::login::discord_login(&client_id, &secret, &deckd_dir()?.join("discord.bin"), &print)
        .map_err(|e| anyhow::anyhow!(setup::login::discord_error_text(&e)))?;
    println!("Discord login saved for {user} (encrypted for this Windows user). Restart deckd.");
    Ok(())
}

/// Waits (logging once) until Ulanzi Studio has saved a profile: a new user may install it after deckd.
fn wait_for_profile(root: &std::path::Path, status: &status::Shared, tray: &std::sync::mpsc::Receiver<tray::TrayCmd>)
    -> Result<profile::Profile, Exit> {
    let mut logged = false;
    loop {
        match profile::ulanzi::load_active(root) {
            Ok(p) => return Ok(p),
            Err(e) => {
                if !logged {
                    tracing::warn!("no Ulanzi Studio profile found ({e:#}). Install Ulanzi Studio, set up your keys and quit it; deckd waits");
                    logged = true;
                }
                let mut s = status.lock().expect("status lock");
                s.profile = None;
                s.ulanzi_running = guard::ulanzi_running();
            }
        }
        tray_wait(tray, std::time::Duration::from_secs(5))?;
    }
}

fn run(status: status::Shared, tray: &std::sync::mpsc::Receiver<tray::TrayCmd>) -> anyhow::Result<Exit> {
    config::set(config::load(&deckd_dir()?.join("deckd.toml")));
    let root = PathBuf::from(std::env::var("APPDATA")?).join(r"Ulanzi\UlanziDeck");
    let profile = match wait_for_profile(&root, &status, tray) {
        Ok(p) => p,
        Err(exit) => return Ok(exit),
    };
    tracing::info!("profile {:?}, {} pages", profile.name, profile.pages.len());
    tracing::debug!("profile source: Ulanzi Studio ({} keys)", profile.pages.values().map(|p| p.keys.len()).sum::<usize>());
    let (brightness, font) = (profile.brightness, profile.font.clone());
    let mut open = move || -> anyhow::Result<Box<dyn device::Deck>> { Ok(Box::new(device::hid::open(brightness, &font)?)) };

    let mics: Vec<String> = profile.pages.values().flat_map(|p| p.keys.values())
        .filter(|k| k.action == "com.ulanzi.ulanzideck.obsstudio.audiomixer")
        .filter_map(|k| k.param["sourceuuid"].as_str().filter(|u| !u.is_empty()).map(str::to_string))
        .collect();
    let mut os = actions::WinOs::default();
    os.obs = Some(obs::client::ObsClient::start(Box::new(obs::client::obs_config), mics));
    let token_path = deckd_dir()?.join("twitch.bin");
    let twitch = match (twitch_client_id(), twitch::store::load(&token_path)) {
        (Ok(id), Some(t)) => Some(twitch::api::Twitch::new(TWITCH_API, TWITCH_ID, &id, t, token_path)),
        _ => None, // not logged in: Clip key saves only the OBS replay
    };
    tracing::info!("Twitch: {}", if twitch.is_some() { "logged in" } else { "not logged in" });
    status.lock().expect("status lock").twitch = if twitch.is_some() { status::Part::Ok } else { status::Part::Off };
    os.twitch = Some(twitch::api::TwitchWorker::start(twitch));
    let discord_path = deckd_dir()?.join("discord.bin");
    let discord = twitch::store::load::<discord::auth::Creds>(&discord_path)
        .map(|creds| discord::client::Auth { creds, path: discord_path, api: discord::auth::API.into() });
    tracing::info!("Discord: {}", if discord.is_some() { "logged in" } else { "not logged in (deckd --discord-login)" });
    os.discord = Some(discord::client::DiscordClient::start(discord));
    let mut runner = Runner::new(profile, status.clone());
    let mut ulanzi_was_running = false;
    loop {
        let ulanzi = guard::ulanzi_running();
        if ulanzi_was_running && !ulanzi {
            tracing::info!("Ulanzi Studio closed: reloading profile");
            // The editor may have changed the profile: read it again before taking the deck back.
            match profile::ulanzi::load_active(&root) {
                Ok(p) => runner.reload(p),
                Err(e) => tracing::warn!("profile reload failed, keeping the old one: {e:#}"),
            }
        }
        ulanzi_was_running = ulanzi;
        let pause = if runner.step(&mut open, ulanzi, &mut os, &local_hms) == Step::Wait { 2000 } else { 0 };
        if let Err(exit) = tray_wait(tray, std::time::Duration::from_millis(pause)) {
            tracing::info!("{exit:?} from the tray or setup page");
            return Ok(exit);
        }
    }
}
