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
mod nav;
mod obs;
mod profile;
mod render;
mod runner;
mod service;
mod sysmon;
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
    std::fs::create_dir_all(&log_dir)?;
    let _ = service::rotate_log(&log_dir.join("deckd.log"), 1_000_000);
    let log = std::fs::OpenOptions::new().create(true).append(true).open(log_dir.join("deckd.log"))?;
    tracing_subscriber::fmt().with_writer(std::sync::Mutex::new(log)).with_ansi(false).init();
    // No console in release: without this a panic ends deckd with nothing in the log.
    std::panic::set_hook(Box::new(|info| tracing::error!("panic: {info}")));
    // ShellExecute may load shell extensions (.lnk, protocol handlers) that need an STA.
    unsafe {
        use windows_sys::Win32::System::Com::*;
        CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
    }
    let cli = std::env::args().nth(1);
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
    let Some(_instance) = service::single_instance(r"Local\deckd") else {
        tracing::info!("deckd already running, exiting");
        return Ok(());
    };
    // Without a console, stderr is lost: put fatal errors into deckd.log too.
    run().inspect_err(|e| tracing::error!("fatal: {e:#}"))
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
const TWITCH_ID: &str = "https://id.twitch.tv/oauth2";

fn twitch_client_id() -> anyhow::Result<String> {
    let p = deckd_dir()?.join("twitch-client-id.txt");
    let id = std::fs::read_to_string(&p).map_err(|_| anyhow::anyhow!("put your Twitch app's Client-ID into {}", p.display()))?;
    Ok(id.trim().to_string())
}

/// One-time login (device code flow): prints a code, opens twitch.tv/activate, waits for confirmation.
fn twitch_login() -> anyhow::Result<()> {
    use actions::Os;
    let client_id = twitch_client_id()?;
    let d = twitch::api::device_start(TWITCH_ID, &client_id)?;
    println!("Code: {}\nConfirm on: {}", d.user_code, d.verification_uri);
    let _ = actions::WinOs::default().shell_open(&d.verification_uri);
    loop {
        std::thread::sleep(std::time::Duration::from_secs(d.interval));
        if let Some(t) = twitch::api::device_poll(TWITCH_ID, &client_id, &d.device_code)? {
            twitch::store::save(&deckd_dir()?.join("twitch.bin"), &t)?;
            println!("Twitch login saved (encrypted for this Windows user). Restart deckd.");
            return Ok(());
        }
    }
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
    use discord::{auth, client};
    let client_id = prompt("Discord Client-ID", false)?;
    let secret = prompt("Discord Client-Secret (input hidden)", true)?;
    anyhow::ensure!(!client_id.is_empty() && !secret.is_empty(), "Client-ID and Secret are required");
    let (r, w) = client::connect_pipe().ok_or_else(|| anyhow::anyhow!("Discord is not running: start it and try again"))?;
    let (tx, rx) = std::sync::mpsc::channel();
    let (etx, _erx) = std::sync::mpsc::channel();
    let rtx = tx.clone();
    std::thread::spawn(move || client::read_frames(1, r, rtx));
    let mut s = client::Session::new(w, &rx, &etx, 1);
    s.handshake(&client_id)?;
    println!("Discord shows an Authorize window now: confirm it (2 minutes).");
    let code = s.authorize(&client_id, "consent", std::time::Duration::from_secs(120))?;
    let (access, refresh) = auth::exchange(auth::API, &client_id, &secret, &code)?;
    let user = s.authenticate(&access)?;
    twitch::store::save(&deckd_dir()?.join("discord.bin"), &auth::Creds { client_id, secret, access, refresh })?;
    println!("Discord login saved for {user} (encrypted for this Windows user). Restart deckd.");
    Ok(())
}

fn run() -> anyhow::Result<()> {
    config::set(config::load(&deckd_dir()?.join("deckd.toml")));
    let root = PathBuf::from(std::env::var("APPDATA")?).join(r"Ulanzi\UlanziDeck");
    let profile = profile::load_active(&root).map_err(|e| anyhow::anyhow!(
        "no Ulanzi Studio profile found ({e:#}). Install Ulanzi Studio, set up your keys, quit it and start deckd again"))?;
    tracing::info!("profile {:?}, {} pages", profile.name, profile.pages.len());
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
    os.twitch = Some(twitch::api::TwitchWorker::start(twitch));
    let discord_path = deckd_dir()?.join("discord.bin");
    let discord = twitch::store::load::<discord::auth::Creds>(&discord_path)
        .map(|creds| discord::client::Auth { creds, path: discord_path, api: discord::auth::API.into() });
    tracing::info!("Discord: {}", if discord.is_some() { "logged in" } else { "not logged in (deckd --discord-login)" });
    os.discord = Some(discord::client::DiscordClient::start(discord));
    let mut runner = Runner::new(profile);
    let mut ulanzi_was_running = false;
    loop {
        let ulanzi = guard::ulanzi_running();
        if ulanzi_was_running && !ulanzi {
            tracing::info!("Ulanzi Studio closed: reloading profile");
            // The editor may have changed the profile: read it again before taking the deck back.
            match profile::load_active(&root) {
                Ok(p) => runner.reload(p),
                Err(e) => tracing::warn!("profile reload failed, keeping the old one: {e:#}"),
            }
        }
        ulanzi_was_running = ulanzi;
        if runner.step(&mut open, ulanzi, &mut os, &local_hms) == Step::Wait {
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    }
}
