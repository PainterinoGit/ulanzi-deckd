// Release build runs without a console window (autostart); CLI modes attach to the caller's console.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod catalog;
mod claude;
mod config;
mod device;
mod discord;
mod foreground;
mod gesture;
mod glyphs;
mod guard;
mod http_key;
mod install;
mod key;
mod live;
mod log;
mod mcp;
mod nav;
mod obs;
mod plugins;
mod profile;
mod render;
mod report;
mod runner;
mod sequence;
mod service;
mod setup;
mod status;
mod sysmon;
mod tray;
mod update;
mod twitch;
mod voice;
mod winio;
mod widgets;
mod window;

use runner::{Runner, Step};
use std::path::PathBuf;
use std::sync::Mutex;

fn local_hms() -> String {
    let mut t = unsafe { std::mem::zeroed::<windows_sys::Win32::Foundation::SYSTEMTIME>() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond)
}

fn main() -> anyhow::Result<()> {
    // The window process: before the log is opened, because only the service writes it.
    if std::env::args().nth(1).as_deref() == Some("--editor") {
        window::run();
    }
    // The browser of HTML plugins: no log and no single-instance lock either.
    if std::env::args().nth(1).as_deref() == Some(plugins::browser::OPTION) {
        plugins::browser::run(&std::env::args().nth(2).unwrap_or_default());
    }
    // The guard of the default microphone: no log (only the service writes it), no single-instance lock.
    if std::env::args().nth(1).as_deref() == Some(voice::guard::OPTION) {
        voice::guard::run(std::io::stdin().lock(), voice::restore_windows_default);
        return Ok(());
    }
    // An AI assistant runs this and talks over the pipes: no log and no single-instance lock.
    if std::env::args().nth(1).as_deref() == Some(mcp::OPTION) {
        // Without the variable there is no profile: never a relative folder, which a project could fill.
        let dir = deckd_dir()?;
        mcp::Server::new(dir).run(std::io::stdin().lock(), &mut std::io::stdout().lock());
        return Ok(());
    }
    // Claude Code runs these for its hooks and status line: they only talk to the running deckd.
    if let Some(option @ (claude::channel::HOOK | claude::channel::STATUSLINE)) = std::env::args().nth(1).as_deref() {
        // Without the variable there is no deckd to talk to: never a relative folder, which a project could fill.
        let dir = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("deckd"));
        let (stdin, mut stdout) = (std::io::stdin().lock(), std::io::stdout().lock());
        if option == claude::channel::STATUSLINE {
            claude::channel::run_statusline(dir.as_deref(), stdin, &mut stdout, std::env::args().nth(2).as_deref() == Some("--quiet"));
        } else if let Some(dir) = dir {
            claude::channel::run_hook(&dir, stdin, &mut stdout);
        }
        return Ok(());
    }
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
    let cli = args.first().filter(|a| *a != "--autostart" && *a != "--restarted" && *a != "--open-keys").cloned();
    if cli.is_some() {
        // So println! reaches the terminal that started us (no console of our own in release).
        unsafe { windows_sys::Win32::System::Console::AttachConsole(windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS) };
    }
    match cli.as_deref() {
        // CLI errors also go to deckd.log: the release build may have no console to print them.
        Some("--twitch-login") => return twitch_login().inspect_err(|e| tracing::error!("twitch login: {e:#}")),
        Some("--discord-login") => return discord_login().inspect_err(|e| tracing::error!("discord login: {e:#}")),
        Some("--import-profile") => return import_profile_cli().inspect_err(|e| tracing::error!("take over profile: {e:#}")),
        Some("--install") => return install_autostart(),
        Some("--uninstall") => {
            install::uninstall(install::RUN_KEY, &deckd_dir()?.join("ulanzi-run.txt"))?;
            claude::settings::disconnect(&claude::settings::path())?;
            println!("deckd removed from autostart and from Claude Code, Ulanzi Studio's autostart restored.");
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
    config::set_language(std::fs::read_to_string(deckd_dir()?.join("language.txt")).unwrap_or_default().trim());
    let status = status::Shared::default();
    let _ = STATUS.set(status.clone());
    status.lock().expect("status lock").setup_pending = !deckd_dir()?.join(setup::SETUP_DONE).exists();
    let tray = tray::start(status.clone(), || install::is_installed(install::RUN_KEY));
    update::watch(UPDATER.clone(), deckd_dir()?.join("deckd.toml"), |v| tray::notify("deckd", &format!("deckd {v} is available: Set up … → Update")));
    if let Some(view) = setup::first_view(&deckd_dir()?, &args) {
        let _ = on_tray(if view == "keys" { tray::TrayCmd::EditKeys } else { tray::TrayCmd::OpenSetup });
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
                // Only "Done" restarts: the window comes back on the keys.
                let spawn = || std::process::Command::new(&exe).args(["--restarted", "--open-keys"]).spawn().is_ok();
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
                if matches!(other, Ok(Exit::Quit)) {
                    device::hid::switch_off_if_wanted(&deckd_dir()?.join("deckd.toml"));
                }
                return other.map(|_| ());
            }
        }
    }
}

/// One updater for the background check and the setup page, so the page knows what the check found.
static UPDATER: std::sync::LazyLock<update::Updater> = std::sync::LazyLock::new(update::Updater::new);

/// Set by the setup page when "Start with Windows" copied this exe to the install place.
static COPIED_TO: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

fn restart_exe() -> PathBuf {
    let copied = COPIED_TO.lock().unwrap_or_else(|e| e.into_inner()).clone();
    service::restart_exe(copied, std::env::current_exe().unwrap_or_default())
}

/// Listens for Claude Code once per process; without it the keys stay empty.
fn claude_hub() -> std::sync::Arc<claude::Hub> {
    static HUB: std::sync::OnceLock<std::sync::Arc<claude::Hub>> = std::sync::OnceLock::new();
    HUB.get_or_init(|| {
        let hub = std::sync::Arc::new(claude::Hub::default());
        let served = std::env::var("LOCALAPPDATA").map_err(anyhow::Error::from)
            .and_then(|d| claude::channel::serve(&PathBuf::from(d).join("deckd"), hub.clone()));
        if let Err(e) = served {
            tracing::warn!("Claude Code keys: {e:#}");
        }
        hub
    }).clone()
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
        EditKeys => open_window("keys"),
        OpenSetup => open_window("setup"),
        OpenUlanzi => {
            let backup = deckd_dir().ok().and_then(|d| std::fs::read_to_string(d.join("ulanzi-run.txt")).ok());
            let exe = tray::ulanzi_exe(backup.as_deref());
            actions::WinOs::default().shell_open(&exe.to_string_lossy())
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

fn import_profile_cli() -> anyhow::Result<()> {
    let r = profile::library::import(&ulanzi_root()?, &deckd_dir()?)?;
    println!("{}", r.summary());
    if !r.missing.is_empty() {
        println!("Keys without some icons (page/key): {}", r.missing.join(", "));
    }
    if let Some(b) = r.backup {
        println!("Previous profile: {}", b.display());
    }
    Ok(())
}

fn open_window(view: &'static str) -> anyhow::Result<()> {
    setup_api().map(|mut api| setup::open_page(
        view,
        move || Box::new(move |m, p, b| api.handle(m, p, b)),
        || RESTART.store(true, std::sync::atomic::Ordering::SeqCst),
    ))
}

/// Keys the editor asked to try, for the deck loop.
static PRESSES: std::sync::Mutex<Vec<(String, key::KeyId)>> = std::sync::Mutex::new(Vec::new());

type PageAsk = (setup::plugin_page::Ask, std::sync::mpsc::SyncSender<setup::plugin_page::Answer>);
/// What the editor wants for plugin settings pages; the deck loop answers.
static PAGES: std::sync::Mutex<Vec<PageAsk>> = std::sync::Mutex::new(Vec::new());

fn ask_deck_loop(ask: setup::plugin_page::Ask) -> setup::plugin_page::Answer {
    let (to, answer) = std::sync::mpsc::sync_channel(1);
    PAGES.lock().unwrap_or_else(|e| e.into_inner()).push((ask, to));
    // The loop turns at least every 2 s.
    answer.recv_timeout(std::time::Duration::from_secs(3)).unwrap_or(Err("notrunning"))
}

type PluginAsk = (bool, std::sync::mpsc::SyncSender<Vec<setup::plugins::Running>>);
/// What the Plugins view wants: the running plugins, after a rescan if it changed something.
static PLUGIN_ASKS: std::sync::Mutex<Vec<PluginAsk>> = std::sync::Mutex::new(Vec::new());

fn ask_plugins(rescan: bool) -> Option<Vec<setup::plugins::Running>> {
    let (to, answer) = std::sync::mpsc::sync_channel(1);
    PLUGIN_ASKS.lock().unwrap_or_else(|e| e.into_inner()).push((rescan, to));
    // The loop turns at least every 2 s.
    answer.recv_timeout(std::time::Duration::from_secs(3)).ok()
}

/// The voice changer: what the setup page wants, and what it may show.
static VOICE_ASKS: Mutex<Vec<setup::voice::Ask>> = Mutex::new(Vec::new());
static VOICE_STATE: std::sync::LazyLock<Mutex<voice::State>> = std::sync::LazyLock::new(Default::default);

/// Once per process: gives back what VB-CABLE's installation takes over.
fn watch_cable(deckd_toml: PathBuf) {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| voice::cable::watch(deckd_toml));
}

fn start_voice() -> Option<voice::Voice> {
    // Read anew: the setup page changes it while deckd runs.
    let path = deckd_dir().ok()?.join("deckd.toml");
    if !config::load(&path).voice.enabled {
        return None;
    }
    voice::note_communications(&voice::devices::WinDevices, &path);
    Some(voice::Voice::windows(config::load(&path).voice))
}

fn serve_voice(os: &mut actions::WinOs) {
    use actions::Os;
    for ask in std::mem::take(&mut *VOICE_ASKS.lock().unwrap_or_else(|e| e.into_inner())) {
        match ask {
            setup::voice::Ask::Reload => {
                // The old one first: it gives the default microphone back.
                os.voice = None;
                os.voice = start_voice();
            }
            setup::voice::Ask::Mod(m) => {
                let now = os.voice_state();
                match m {
                    Some(m) if now.active != Some(m) => drop(os.voice(voice::Cmd::Toggle(m))),
                    None if now.active.is_some() => drop(os.voice(voice::Cmd::Normal)),
                    _ => {}
                }
            }
            setup::voice::Ask::Monitor(on) => {
                let now = os.voice_state();
                if now.enabled && now.monitor != on {
                    let _ = os.voice(voice::Cmd::ToggleMonitor);
                }
            }
        }
    }
    *VOICE_STATE.lock().unwrap_or_else(|e| e.into_inner()) = os.voice_state();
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

/// Discord's audio devices: filled by the deck loop, offered by the editor.
static DEVICES: std::sync::LazyLock<setup::lists::DiscordDevices> = std::sync::LazyLock::new(Default::default);

/// Shared with the tray and the setup page.
static STATUS: std::sync::OnceLock<status::Shared> = std::sync::OnceLock::new();

/// deckd asks itself to restart after "Done" on the setup page (applies logins and settings).
static RESTART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Profile facts for the setup page, which asks every second: the own profile is only read again when it changed.
fn profile_info(dir: PathBuf, root: PathBuf) -> Box<dyn FnMut() -> Option<setup::api::ProfileInfo> + Send> {
    let mut watch = profile::Watch::new(profile::own_file(&dir));
    let mut own: Option<setup::api::ProfileInfo> = None;
    Box::new(move || {
        let changed = watch.changed();
        let load = || profile::load_current(&dir, &root).ok().map(|(p, _, _)| setup::api::ProfileInfo::of(&p));
        if !profile::own_file(&dir).is_file() {
            own = None;
            return load();
        }
        if changed || own.is_none() {
            own = load();
        }
        own.clone()
    })
}

fn setup_api() -> anyhow::Result<setup::api::Api> {
    Ok(setup::api::Api {
        status: STATUS.get().cloned().unwrap_or_default(),
        paths: setup::api::Paths {
            deckd_dir: deckd_dir()?,
            run_key: install::RUN_KEY.into(),
            current_exe: std::env::current_exe()?,
            installed_exe: PathBuf::from(std::env::var("LOCALAPPDATA")?).join(r"deckd\deckd.exe"),
        },
        profile: profile_info(deckd_dir()?, ulanzi_root()?),
        quit_ulanzi: Box::new(|| guard::quit_with(&mut guard::UlanziProcs, std::time::Duration::from_secs(5))),
        on_copied: Box::new(|p| *COPIED_TO.lock().unwrap_or_else(|e| e.into_inner()) = Some(p)),
        make_report: Box::new(bug_report),
        open_log: Box::new(|| {
            use actions::Os;
            actions::WinOs::default().shell_open(&format!(r"{}\deckd\deckd.log", std::env::var("LOCALAPPDATA")?))
        }),
        editor: setup::editor::Editor::new(deckd_dir()?.join(profile::own::DIR),
            PathBuf::from(std::env::var("APPDATA")?).join(r"Ulanzi\UlanziDeck\Icons")),
        online: {
            // Downloaded files are not settings: they stay on this machine.
            let local = PathBuf::from(std::env::var("LOCALAPPDATA")?).join("deckd");
            setup::online::Online::new(local.join("icon-cache"), local.join("icon-packs"))
        },
        lists: setup::lists::Lists {
            obs: Box::new(obs::client::obs_config),
            audio: Box::new(actions::audio::render_devices),
            discord: DEVICES.clone(),
        },
        pick: Box::new(setup::lists::pick),
        plugin_pages: setup::plugin_page::PluginPages::new(deckd_dir()?.join("plugins"), Box::new(ask_deck_loop)),
        plugins: setup::plugins::PluginPanel::new(deckd_dir()?, PathBuf::from(std::env::var("APPDATA")?).join(r"Ulanzi\UlanziDeck\Plugins"),
            std::sync::Arc::new(ask_plugins), plugins::market::Market::new()),
        press: Box::new(|page, key| PRESSES.lock().unwrap_or_else(|e| e.into_inner()).push((page.to_string(), key))),
        // The API already refused a replace that was not asked for.
        import: Box::new(|| profile::library::import(&ulanzi_root()?, &deckd_dir()?)),
        logins: Default::default(),
        update: UPDATER.clone(),
        voice: setup::voice::VoicePanel {
            devices: Box::new(voice::devices::WinDevices),
            ask: Box::new(|a| VOICE_ASKS.lock().unwrap_or_else(|e| e.into_inner()).push(a)),
            state: Box::new(|| *VOICE_STATE.lock().unwrap_or_else(|e| e.into_inner())),
        },
        claude: claude::settings::path(),
    })
}

/// Zip on the Desktop, shown in Explorer, issue form opened.
fn bug_report() -> anyhow::Result<PathBuf> {
    let status = STATUS.get().map(|s| s.lock().expect("status lock").clone()).unwrap_or_default();
    let profile = profile::load_current(&deckd_dir()?, &ulanzi_root()?).ok().map(|(p, _, _)| p);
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

fn ulanzi_root() -> anyhow::Result<PathBuf> {
    Ok(PathBuf::from(std::env::var("APPDATA")?).join(r"Ulanzi\UlanziDeck"))
}

fn profile_error_notice(e: &str, running: bool) {
    tray::notify("deckd", &profile::error_notice(e, running));
}

fn log_profile(p: &profile::Profile, source: profile::Source) {
    tracing::info!("profile {:?}, {} pages", p.name, p.pages.len());
    tracing::debug!("profile source: {source:?} ({} keys)", p.pages.values().map(|p| p.keys.len()).sum::<usize>());
}

/// Waits (logging each new reason once) for a profile that loads: a new user may install Ulanzi Studio
/// after deckd, or the own profile.json is broken and there is no last good copy.
fn wait_for_profile(dir: &std::path::Path, root: &std::path::Path, status: &status::Shared, tray: &std::sync::mpsc::Receiver<tray::TrayCmd>)
    -> Result<(profile::Profile, profile::Source), Exit> {
    match profile::starter::write(dir, root) {
        Ok(true) => tracing::info!("no profile and no Ulanzi Studio: default profile created"),
        Ok(false) => {}
        Err(e) => tracing::warn!("default profile not created: {e:#}"),
    }
    let mut told = String::new();
    loop {
        match profile::load_current(dir, root) {
            Ok((p, source, error)) => {
                log_profile(&p, source);
                if let Some(e) = error {
                    tracing::warn!("profile.json not loaded, using the last good copy: {e:#}");
                    profile_error_notice(&e.root_cause().to_string(), true);
                }
                return Ok((p, source));
            }
            Err(e) => {
                let own = profile::own_file(dir).is_file();
                let why = format!("{e:#}");
                if why != told {
                    if own {
                        tracing::warn!("profile.json not loaded and no last good copy ({why}); deckd waits");
                        profile_error_notice(&e.root_cause().to_string(), false);
                    } else {
                        tracing::warn!("no Ulanzi Studio profile found ({why}). Install Ulanzi Studio, set up your keys and quit it; deckd waits");
                    }
                    told = why;
                }
                let mut s = status.lock().expect("status lock");
                s.profile = None;
                s.profile_source = own.then_some(profile::Source::Own);
                s.ulanzi_running = guard::ulanzi_running();
            }
        }
        tray_wait(tray, PROFILE_LOOK)?;
    }
}

/// How often profile.json is checked for changes.
const PROFILE_LOOK: std::time::Duration = std::time::Duration::from_secs(2);

fn run(status: status::Shared, tray: &std::sync::mpsc::Receiver<tray::TrayCmd>) -> anyhow::Result<Exit> {
    config::set(config::load(&deckd_dir()?.join("deckd.toml")));
    let (dir, root) = (deckd_dir()?, ulanzi_root()?);
    // Before the first load, so a change made meanwhile is not missed.
    let mut watch = profile::Watch::new(profile::own_file(&dir));
    let (profile, mut source) = match wait_for_profile(&dir, &root, &status, tray) {
        Ok(p) => p,
        Err(exit) => return Ok(exit),
    };
    // What the next device open sends; follows every reload.
    let look = std::rc::Rc::new(std::cell::RefCell::new((profile.brightness, profile.font.clone())));
    let current = look.clone();
    let mut open = move || -> anyhow::Result<Box<dyn device::Deck>> {
        let (brightness, font) = &*current.borrow();
        Ok(Box::new(device::hid::open(*brightness, font)?))
    };

    // shortcut: mixer keys are collected once; a mixer key added by a hand edit shows its state after a restart.
    let mics: Vec<String> = profile.pages.values().flat_map(|p| p.keys.values())
        .flat_map(|k| k.actions())
        .filter(|(action, _)| *action == "com.ulanzi.ulanzideck.obsstudio.audiomixer")
        .filter_map(|(_, param)| param["sourceuuid"].as_str().filter(|u| !u.is_empty()).map(str::to_string))
        .collect();
    let mut os = actions::WinOs::default();
    os.obs = Some(obs::client::ObsClient::start(Box::new(obs::client::obs_config), mics));
    os.plugins = Some(plugins::host::Host::new(deckd_dir()?.join("plugins"), config::get().plugins.node.clone()));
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
    // After a restart of Windows that VB-CABLE's installer asked for.
    watch_cable(deckd_dir()?.join("deckd.toml"));
    // Dropped with `os` on every way out of here (quit, restart, error): the default microphone goes back then.
    os.voice = start_voice();
    os.claude = Some(claude_hub());
    let mut runner = Runner::new(profile, status.clone());
    runner.standby_marker = Some(deckd_dir()?.join("standby-sent"));
    runner.devices = DEVICES.clone();
    status.lock().expect("status lock").profile_source = Some(source);
    let mut ulanzi_was_running = false;
    let mut broken = profile::Broken::default();
    let mut looked = std::time::Instant::now();
    let apply = |runner: &mut Runner, p: profile::Profile, s: profile::Source| {
        log_profile(&p, s);
        *look.borrow_mut() = (p.brightness, p.font.clone());
        runner.reload(p);
        status.lock().expect("status lock").profile_source = Some(s);
    };
    let mut save_failed = false;
    loop {
        let ulanzi = guard::ulanzi_running();
        if ulanzi_was_running && !ulanzi && source == profile::Source::Ulanzi {
            tracing::info!("Ulanzi Studio closed: reloading profile");
            // The editor may have changed the profile: read it again before taking the deck back.
            match profile::ulanzi::load_active(&root) {
                Ok(p) => apply(&mut runner, p, source),
                Err(e) => tracing::warn!("profile reload failed, keeping the old one: {e:#}"),
            }
        }
        ulanzi_was_running = ulanzi;
        // Hand edits and take-overs (tray, setup page, CLI) only write the file; this is where they take effect.
        let presses = std::mem::take(&mut *PRESSES.lock().unwrap_or_else(|e| e.into_inner()));
        let pages = std::mem::take(&mut *PAGES.lock().unwrap_or_else(|e| e.into_inner()));
        // A key to try or to set up was probably just saved: look at the file first.
        if looked.elapsed() >= PROFILE_LOOK || !presses.is_empty() || !pages.is_empty() {
            looked = std::time::Instant::now();
            let seen = watch.changed().then(|| match profile::load_current(&dir, &root) {
                Ok((p, s, None)) => {
                    source = s;
                    apply(&mut runner, p, s);
                    None
                }
                Ok((_, _, Some(e))) | Err(e) => {
                    tracing::warn!("profile not loaded, keeping the old one: {e:#}");
                    let (why, gone) = profile::explain(&dir, &e);
                    if gone {
                        // Nothing on disk backs the keys any more: neither tray nor page may say otherwise.
                        status.lock().expect("status lock").profile_source = None;
                    }
                    Some(why)
                }
            });
            if let Some(e) = broken.look(seen) {
                profile_error_notice(&e, true);
            }
        }
        serve_voice(&mut os);
        for (rescan, answer) in std::mem::take(&mut *PLUGIN_ASKS.lock().unwrap_or_else(|e| e.into_inner())) {
            let running = os.plugins.as_mut().map(|h| {
                if rescan {
                    h.rescan(std::time::Instant::now());
                }
                h.report()
            });
            // Their pictures may be of a plugin that is off now.
            if rescan {
                runner.replug();
            }
            let _ = answer.send(running.unwrap_or_default());
        }
        for (page, key) in presses {
            runner.test_press(&page, key, &mut os);
        }
        for (ask, answer) in pages {
            // The editor may have stopped waiting.
            let _ = answer.send(runner.plugin_page(&mut os, ask));
        }
        let pause = if runner.step(&mut open, ulanzi, &mut os, &local_hms) == Step::Wait { 2000 } else { 0 };
        // Ulanzi Studio's profile is only read: its plugin settings last until deckd ends.
        let saves = runner.take_saves();
        if source == profile::Source::Own && !saves.is_empty() {
            match deckd_dir().and_then(|d| profile::own::set_params(&d.join(profile::own::DIR), &saves)) {
                Ok(_) => save_failed = false,
                // Once until it works again: a locked file fails the same way every second.
                Err(e) if !std::mem::replace(&mut save_failed, true) => tracing::warn!("plugin settings not saved: {e:#}"),
                Err(_) => {}
            }
        }
        if let Err(exit) = tray_wait(tray, std::time::Duration::from_millis(pause)) {
            tracing::info!("{exit:?} from the tray or setup page");
            return Ok(exit);
        }
    }
}
