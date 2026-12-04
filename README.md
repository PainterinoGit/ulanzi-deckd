# deckd

Runs an **Ulanzi D200** stream deck on Windows without Ulanzi Studio in the background.

You keep designing your keys in Ulanzi Studio. When you close it, deckd takes over the deck with the
same profile, using about 10 MB of RAM instead of the several hundred MB Ulanzi Studio and its plugins need.
Open Ulanzi Studio again at any time to edit: deckd hands the deck over and takes it back with your changes
when the editor closes.

> **Unofficial.** deckd is not made by, affiliated with or endorsed by Ulanzi. It never writes firmware;
> use Ulanzi Studio for firmware updates.

## Updates

In the setup, **Update** looks for a newer release, downloads it, checks its checksum and replaces `deckd.exe` (the old
one stays as `deckd.prev.exe`). deckd also looks once a day and tells you in the tray. While the repository is private
this needs a fine-grained GitHub token with read access to its contents.

## What works

| Keys in your Ulanzi profile | Under deckd |
|---|---|
| Folders, Back | Pages and navigation; the clock display opens a folder of your choice |
| Open (programs, `.lnk`, files), Website (URLs, `steam://`, `discord://`), Hotkey, Multimedia | Same as in Ulanzi Studio |
| Sound play / stop | Plays the file, a second press stops it |
| Audio switcher | Sets the Windows default output |
| OBS Studio: scene, stream, record, pause, replay buffer, chapter, mixer mute | via obs-websocket 5, with live state; stream and record keys show the running time |
| Discord (“Discord Enhanced” plugin keys): mute, deafen, push to talk, camera, screen share, volume, notifications, audio device, voice input mode, server stats | via Discord's local RPC with your own Discord app, with live state |

Keys deckd does not know are ignored (and logged).

Optional: the OBS **replay buffer** key can also create a Twitch clip and stream marker while you are live.

## Supported devices

| Device | Status |
|---|---|
| Ulanzi D200 (USB `2207:0019`, 13 keys + small display) | Supported and tested (firmware 5.3.6) |
| Other Ulanzi decks | Not supported yet |

Other models differ in USB ID, key count, layout and icon size, and maybe in the protocol. Adding one needs the
device (or its owner's help): the USB ID, a capture of what Ulanzi Studio sends to it (see
[docs/PROTOCOL.md](docs/PROTOCOL.md)), its key layout and icon size, and a test on the real device.
If you own another Ulanzi deck and want to help, open an issue.

## Requirements

- Windows 10 or 11, an Ulanzi D200, Ulanzi Studio (as the editor).
- OBS keys: OBS with obs-websocket enabled (Tools → WebSocket Server Settings). deckd reads port and password
  from OBS's own settings, nothing to configure.

## Install

1. Set up your keys in Ulanzi Studio.
2. Download `deckd.exe` from the releases (or build it, see below) and double-click it.
   Windows may warn about an unknown publisher (the exe is not code-signed): **More info → Run anyway**.
3. A deckd icon appears in the tray and the **setup page** opens in a deckd window (in your browser if the
   Windows WebView2 runtime is missing; closing the window leaves nothing extra running). It shows what deckd found and
   guides through the rest, top to bottom:
   - quit Ulanzi Studio (button on the page), so deckd can take over the deck;
   - **Start with Windows** (replaces Ulanzi Studio's autostart; switching it off restores it);
   - OBS, Discord and Twitch – only the parts your profile uses, with step-by-step instructions;
   - **Done**: deckd saves the settings and restarts.

The tray icon shows whether the deck is connected; its menu has **Set up …** (the page again), **Open Ulanzi Studio**,
**Take over Ulanzi profile**, **Take over Ulanzi profile**, **Open log**, **Start with Windows** and **Quit**. The log is `%LOCALAPPDATA%\deckd\deckd.log`.

### Discord keys

Discord only lets apps you own control it locally, so you create your own small Discord app once (about 5 minutes).
The setup page lists the steps: create an application at <https://discord.com/developers/applications>, add the
OAuth2 redirect `http://localhost:30910`, copy Client ID and Client Secret into the page, click **Authorize** in
Discord. The secret and tokens are stored encrypted for your Windows user (DPAPI) in `%APPDATA%\deckd\discord.bin`.

### Twitch clips

Create an application at <https://dev.twitch.tv/console/apps> with client type **Public**, paste its Client ID into
the setup page and confirm the code on twitch.tv.

### Command line (optional)

The same steps work without the page: `deckd --install` / `deckd --uninstall`, `deckd --discord-login`,
`deckd --twitch-login` (reads the Client ID from `deckd.toml`).

## Edit keys

Tray icon → **Edit keys …** opens the editor in deckd's window (after the take-over below): the 13 keys, the pages
and the settings of the selected key. Drag keys to move or swap them (Ctrl: copy), drag or click an action to add one,
double-click a folder to open it. Every change is saved at once and shows on the deck within a few seconds; Ctrl+Z
undoes it as long as the window is open. OBS scenes and sources, audio outputs and Discord devices are offered as lists
while those programs run. Icons come from your own files (PNG, JPG, GIF, SVG) or from the icon packs Ulanzi Studio
downloaded. If `profile.json` is changed elsewhere meanwhile, the editor shows the new content instead of overwriting
it; before the first change of a session a copy is kept as `profile.before-edit.json`.
Click a state's icon (or **Edit**) to change it. **Add** takes a picture, a pack file (`.streamDeckIconPack`, `.zip`)
or links a folder; Ulanzi's packs and your folders are only read. The **Download** tab loads online sets and packs from
a GitHub repository; imported packs can be deleted again. Icons can be dragged onto a key's states.
The icon chooser also searches the open sets Lucide (ISC), Tabler (MIT) and Simple Icons (CC0), colours them and
copies the chosen one into your profile. They are fetched from jsDelivr only when you search or pick one (the search
text is not sent); a whole set can be downloaded in the **Download** tab and deleted again. Brand logos remain
trademarks of their owners.

## Make deckd independent of Ulanzi Studio

Take your profile over once: **Take over profile** on the setup page, tray icon → **Take over Ulanzi profile …**, or
`deckd --import-profile`. deckd copies the active Ulanzi profile and every icon it uses into
`%APPDATA%\deckd\profile\` (`profile.json` + `icons\`). From then on it uses only this folder: Ulanzi Studio can be
uninstalled, and changes made there only arrive when you take the profile over again. Ulanzi's files are never written.

- **Edit by hand** (or use **Edit keys …**): change `profile.json`; the running deckd picks it up within a few
  seconds. If the file has an error, the deck keeps the last good profile and the tray and log say why.
- **Icons:** one entry per key state, as paths inside the profile folder (`icons/…`); `""` means no icon.
- **Backups:** taking over again first moves the old folder to `%APPDATA%\deckd\profile-backup-<date>-<time>\`
  (the newest 5 are kept). To go back, rename a backup to `profile`.
- **Back to the Ulanzi profile:** rename or delete `profile.json`.

## Settings

Most things come from your deck profile. A few deckd-only settings live in `%APPDATA%\deckd\deckd.toml`
(all optional):

```toml
[discord]
# The Discord "Set Audio Device" key without a device chosen cycles Discord's output through these
# (part of the device name is enough).
output_devices = ["Headphones (Realtek", "Speakers (Realtek"]

[clock]
# Folder key the clock display opens; a second press goes back.
folder = "Dashboard"

[log]
# "debug" = detailed logging from every start (the tray switch works until restart).
level = "info"
```

Without a chosen setting, the Discord volume key steps through 50 / 100 / 150 / 200 % and the server stats key
counts the people in voice channels of the server you are in.

## Plugins (early)

deckd can run Ulanzi plugins written in JavaScript. A plugin is **foreign code that runs with your user rights**;
only switch on plugins you trust.

1. Put the plugin folder (`<name>.ulanziPlugin`) into `%APPDATA%\deckd\plugins\`.
2. Switch it on in `%APPDATA%\deckd\plugins\state.json`: `{"enabled": ["<UUID from its manifest.json>"]}`.
3. Restart deckd.

Plugins need Node.js: `[plugins] node` in `deckd.toml`, else Node on `PATH`, else the one Ulanzi Studio ships.
A plugin runs only while a key of your profile uses one of its actions; actions deckd does itself stay with deckd.
A plugin key's settings page opens in the editor when you select the key (own profile, saved, deck plugged in).
The page is the plugin's own and foreign code too: it may reach its plugin on this PC and load pictures over
`https`, nothing else from the internet. What you type there is saved as the plugin sends it – key settings in
`profile.json`, plugin-wide settings (possibly logins) unencrypted in `plugins\state.json`.

Not there yet: file choosers and extra windows of settings pages, a plugin view in the editor, adding plugin
actions to keys there (keys come from your Ulanzi profile), Stream Deck plugins.

## Day to day

- **Change keys** (as long as you have not taken the profile over): open Ulanzi Studio, edit, quit it completely (also from the tray). deckd releases the deck while
  Ulanzi Studio runs and shows your changes within a few seconds after it closes.
- **Update deckd:** quit it from the tray, then start the new `deckd.exe`; with **Start with Windows** on, run `deckd.exe --install` once to replace the installed copy.
- **Remove deckd:** `deckd --uninstall` (Ulanzi Studio starts with Windows again), then delete
  `%LOCALAPPDATA%\deckd` and `%APPDATA%\deckd`.

## Troubleshooting

Open the log first (tray icon → **Open log**, or `%LOCALAPPDATA%\deckd\deckd.log`); every key press that does
nothing is logged with the reason. For more detail switch on **Detailed logging** in the tray menu.

| Symptom | Fix |
|---|---|
| Deck stays dark or shows Ulanzi's screen | Ulanzi Studio (or `UlanziDeck.exe` in the tray) is still running; quit it. |
| Nothing happens at all, no `deckd` in Task Manager | Start `%LOCALAPPDATA%\deckd\deckd.exe`; only one deckd runs at a time. |
| OBS keys do nothing, log says `OBS: not reachable` | Start OBS and enable the WebSocket server (Tools → WebSocket Server Settings). |
| Discord keys log `not logged in` / `Discord: not running` | Run `deckd --discord-login` (Discord must be open), then restart deckd. |
| Discord camera / screen share refused | Discord only allows them inside a voice channel. |
| Twitch clip: `Channel offline` | Clips and markers only work while you are live. |

## Reporting a bug

1. If the problem comes and goes, switch on **Detailed logging** first (tray icon → *Detailed logging (until restart)*,
   or the switch at the end of the setup page) and make it happen again.
2. Tray icon → **Create bug report …** (or the button on the setup page). deckd saves
   `deckd-bugreport-<date>-<time>.zip` on your Desktop, shows it in Explorer and opens the issue form.
3. Describe what happened and attach the zip.

The zip holds the log files, a short status (deckd and Windows version, deck and firmware, which services are
connected), a profile summary (page and key counts and action names – no titles or icons) and `deckd.toml`
(with the Twitch client ID replaced by `<set>`).
Your Windows user name, PC name, folders and profile name are replaced by `<user>`, `<pc>`, `<home>`, `<appdata>`,
`<profile>`; tokens,
secrets and IDs are never written to the log. Nothing is sent anywhere by deckd. Look into the zip before you
attach it if you want to be sure.

Logs: `%LOCALAPPDATA%\deckd\deckd.log` (plus `deckd.1.log` … `deckd.4.log`, 1 MB each). For detailed logging on
every start put this into `%APPDATA%\deckd\deckd.toml`:

```toml
[log]
level = "debug"
```

## Set up with an AI assistant

You can let a coding assistant with terminal access (for example Claude Code) do the setup. Paste this prompt:

```text
Set up deckd (https://github.com/PainterinoGit/ulanzi-deckd) for my Ulanzi D200 on this Windows PC.
Read its README first and follow it. Steps:
1. Check that Ulanzi Studio is installed and that my keys are set up there.
2. Download the latest deckd.exe from the GitHub releases (or build it with cargo if I prefer) and start it.
   It shows a tray icon and opens its setup window.
3. Walk me through the setup page section by section and explain what each step does. For Discord,
   help me create the Discord app as the page describes. Never ask me to paste a Client Secret,
   token or password into the chat: I type the secret into the setup page myself.
4. When I clicked Done, check %LOCALAPPDATA%\deckd\deckd.log for "deck connected" and errors,
   then ask me to press a few keys.
```

## Roadmap

deckd is meant to replace Ulanzi Studio completely (own profile file, editor, device settings, plugins); firmware
updates stay with Ulanzi Studio. Next step: online icon sets in the editor. See
[docs/ROADMAP.md](docs/ROADMAP.md).

On a Mac? [ulanzi-deck-open](https://github.com/edufalcao/ulanzi-deck-open) is an open-source D200 app for macOS.

## Build

```powershell
cargo build --release   # target\release\deckd.exe
cargo test
```

The window's interface is in `editor/` (Svelte). Its built form `editor/dist/` is committed and embedded in the exe,
so building deckd needs no Node. After changing the interface (a Rust test notices a forgotten build):

```powershell
cd editor
npm install
npm test
npm run build
```

The USB protocol is described in [docs/PROTOCOL.md](docs/PROTOCOL.md).

## Credits

- [redphx/strmdck](https://github.com/redphx/strmdck) (MIT) for the D200 protocol framing and the key ZIP format.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
