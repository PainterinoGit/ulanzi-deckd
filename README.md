<div align="center">

<img src="assets/banner.png" alt="deckd — Lightweight Ulanzi D200 controller for Windows" width="100%" />

<h3>A lightweight daemon, rebuilt in Rust, that runs your Ulanzi D200 in place of Ulanzi Studio.</h3>

<table>
  <tr>
    <th>Ulanzi Studio</th>
    <th>deckd</th>
  </tr>
  <tr>
    <td align="center">800+ MB of RAM</td>
    <td align="center"><strong>~10 MB of RAM</strong></td>
  </tr>
</table>

<p>
  Native key editor · Widgets · Live OBS, Discord &amp; Twitch integration · Voice changer · Claude Code keys · Ulanzi &amp; Stream Deck plugins (optional)
</p>
<sub>RAM from our own tests. Plugins use extra memory.</sub>

<p>
  <a href="https://github.com/PainterinoGit/ulanzi-deckd/releases/latest"><img src="https://img.shields.io/github/v/release/PainterinoGit/ulanzi-deckd?style=flat-square&color=22c55e" alt="Latest release" /></a>
  <a href="https://github.com/PainterinoGit/ulanzi-deckd/releases"><img src="https://img.shields.io/github/downloads/PainterinoGit/ulanzi-deckd/total?style=flat-square&color=22c55e" alt="Downloads" /></a>
  <a href="https://github.com/PainterinoGit/ulanzi-deckd/stargazers"><img src="https://img.shields.io/github/stars/PainterinoGit/ulanzi-deckd?style=flat-square&color=eab308" alt="GitHub stars" /></a>
  <a href="#install"><img src="https://img.shields.io/badge/Windows-10%20%2F%2011-0078D6?style=flat-square" alt="Windows 10 / 11" /></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-334155?style=flat-square" alt="License: MIT OR Apache-2.0" /></a>
  <a href="https://ko-fi.com/painterino"><img src="https://img.shields.io/badge/Support%20on-Ko--fi-FF5E5B?style=flat-square&logo=ko-fi&logoColor=white" alt="Support on Ko-fi" /></a>
</p>

<p>
  <a href="#what-works">Features</a> ·
  <a href="#install">Install</a> ·
  <a href="#edit-keys">Key Editor</a> ·
  <a href="#voice-changer">Voice changer</a> ·
  <a href="#plugins-early">Plugins</a> ·
  <a href="#claude-code">Claude Code</a> ·
  <a href="#ai-assistants-mcp">AI assistants</a> ·
  <a href="#troubleshooting--bug-reports">Bug reports</a> ·
  <a href="#support">Support</a>
</p>

<p>
  <a href="docs/media/demo.mp4"><img src="docs/media/demo.webp" alt="Video: 800+ MB of RAM for Ulanzi Studio against about 10 MB for deckd, then the deck's Stream, Voice changer, AI, Dashboard and Widgets pages, the built-in editor and its action list" width="100%" /></a>
</p>
<sub><a href="docs/media/demo.mp4">Watch with sound</a> · Keys, widgets and editor come from the real editor with the default profile and sample values; the deck is a drawing.</sub>

</div>

---

## Why deckd?

Keep designing your keys in **Ulanzi Studio**, or switch over to **deckd's built-in editor** completely. When Ulanzi Studio closes, `deckd` takes over your deck with the same profile — using roughly **10 MB of RAM** instead of the 800+ MB Ulanzi Studio and its plugins took in our tests.

Open Ulanzi Studio again at any time: `deckd` automatically hands the deck back and picks up your changes when the editor closes.

> **Unofficial.** `deckd` is not made by, affiliated with, or endorsed by Ulanzi. It never writes firmware; always use Ulanzi Studio for firmware updates.

---

## Quick start

1. Download `deckd.exe` from the [latest release](https://github.com/PainterinoGit/ulanzi-deckd/releases/latest).
2. Quit Ulanzi Studio and double-click `deckd.exe`.
3. Follow the setup window. Then change your keys with tray icon → **Open Editor**.

Details: [Install](#install).

> **This page describes the current source.** Release 0.4.0 lacks the newer features, among them widgets, page per app, double and long press, web request, type text, action sequence, AI assistants (MCP) and Stream Deck plugins. Until the next release, [build from source](#build) to use them.

> **Language:** deckd starts in English. For German, open **Keys** → **Settings** (bottom left) → **Language** → **Deutsch**.

---

## What works

| Keys in your Ulanzi profile | Under `deckd` |
|---|---|
| **Folders & Back** | Pages and navigation; the clock display opens a dashboard folder of your choice |
| **Clock display** | Time, time with date, time with CPU/RAM/GPU load, a background picture, or widgets from a searchable library; pressing it shows the next widget or opens a page. Six screensaver themes for standby |
| **Page per app** | The deck shows a page of your choice while a program (e.g. Photoshop) is in front, and returns when you leave it |
| **Open, Website, Hotkey, Multimedia** | Programs, `.lnk` shortcuts, files, URLs (`steam://`, `discord://`), hotkeys, and media keys |
| **Web request** | Sends an HTTP request and shows a tick or a cross; header lines are stored encrypted outside the profile |
| **Sound play / stop** | Plays the audio file; a second press stops it, or (key setting) plays it again on top |
| **Voice changer** *(deckd's own keys)* | Voice effects on your microphone, and sounds into the voice chat, through [VB-CABLE](#voice-changer) |
| **Claude Code** *(deckd's own keys)* | Session status, Allow / Deny for permission requests, 5-hour and weekly usage; see [Claude Code](#claude-code) |
| **Audio switcher** | Sets the Windows default audio output device |
| **Dashboard keys** | Live CPU, GPU, RAM, and network stats |
| **Widgets** | Calendar, clock in words, moon phase, countdown, world clocks, system load, timer, stopwatch, counter, battery (of the PC or a connected Bluetooth device), volume, ping, top programs and now playing (with cover art) as key actions in the **Widgets** group; older keys with several widgets keep working and hold shows their next widget |
| **Type text** | Types a fixed text into the focused window |
| **Action sequence** | One key runs a list of actions with pauses: all in order, one at random, or one per press in turn |
| **OBS Studio** | Scene, stream, record, pause, replay buffer, chapter markers, mixer mute, and sources and filters on/off via `obs-websocket` 5 (with live state & stream/record timers) |
| **Discord** *(Discord Enhanced)* | Mute, deafen, push-to-talk, camera, screen share, volume, notifications, audio device, voice input mode, and server stats via Discord's local RPC |
| **Twitch** *(optional)* | Create a Twitch clip and stream marker from the OBS **replay buffer** key while live |

Keys `deckd` does not recognize yet are safely ignored and logged.

---

## Supported devices

| Device | Status |
|---|---|
| **Ulanzi D200** (`USB 2207:0019`, 13 keys + clock display) | Supported & tested (firmware 5.3.6) |
| **Other Ulanzi decks** | Not supported yet |

Other models differ in USB ID, key count, layout, icon size, and potentially protocol details. Adding one requires the hardware (or an owner's help): USB ID, a capture of what Ulanzi Studio sends (see [docs/PROTOCOL.md](docs/PROTOCOL.md)), key layout, icon size, and testing on the real device. If you own another Ulanzi deck and want to help, please open an issue!

---

## Requirements

- **Windows 10 or 11**
- **Ulanzi D200**
- **Ulanzi Studio** is optional (to take over an existing profile, or for firmware updates)
- **OBS keys:** OBS Studio with `obs-websocket` enabled (*Tools → WebSocket Server Settings*). `deckd` reads the port and password directly from OBS's own settings — nothing extra to configure.

---

## Install

1. Already use **Ulanzi Studio**? Set up your keys there first; `deckd` takes them over. Without Ulanzi Studio, `deckd` starts with its own default profile (apps, stream, sounds, Discord, system, voice changer and AI pages) that you change in the editor.
2. Download `deckd.exe` from [Releases](https://github.com/PainterinoGit/ulanzi-deckd/releases) (or [build from source](#build)) and double-click it.  
   *Windows SmartScreen may warn about an unknown publisher (the binary is not code-signed): click **More info → Run anyway**.*
3. A `deckd` icon appears in the system tray and the **setup window** opens (falling back to your default browser if the Windows WebView2 runtime is missing):
   - Quit Ulanzi Studio directly from the page so `deckd` can take over the deck.
   - Toggle **Start with Windows** (cleanly replaces Ulanzi Studio's autostart entry; turning it off restores Ulanzi's).
   - Configure **OBS, Discord, and Twitch** — only the integrations your profile actually uses are shown, with step-by-step instructions.
   - Click **Done**: `deckd` saves your settings and restarts.

### Tray menu

The tray icon indicates whether the deck is connected. Right-click (or left-click) for:
- **Open Editor** — opens the built-in key & page editor
- **Set up …** — re-opens the setup & update page
- **Open Ulanzi Studio** — hands the deck back and launches Ulanzi Studio
- **Start with Windows** / **Quit**

Everything else is in the editor: **Keys** → **Settings** (bottom left) holds the language (German / English), your profiles (switch, new as a copy, rename, delete, take over from Ulanzi Studio), **Start with Windows**, detailed logging, the log and the bug report. The tray menu stays English.

Logs are stored at `%LOCALAPPDATA%\deckd\deckd.log`.

<details>
<summary><strong>Discord, Twitch &amp; CLI setup details</strong></summary>

#### Discord keys
Discord only allows apps you own to control it locally, so you create a small personal Discord app once (~5 minutes):
1. Create an application at <https://discord.com/developers/applications>.
2. Add the OAuth2 redirect `http://localhost:30910`.
3. Paste Client ID and Client Secret into the `deckd` setup page and click **Authorize** in Discord.

The secret and tokens are stored encrypted for your Windows user (DPAPI) in `%APPDATA%\deckd\discord.bin`.

#### Twitch clips
Create an application at <https://dev.twitch.tv/console/apps> with client type **Public**, paste its Client ID into the setup page, and confirm the device code on `twitch.tv`.

#### Command line (optional)
The same steps work without the UI:
```powershell
deckd --install          # install & enable Windows autostart
deckd --uninstall        # remove autostart (restores Ulanzi Studio)
deckd --discord-login    # authorize Discord RPC
deckd --twitch-login     # authorize Twitch (reads Client ID from deckd.toml)
deckd --import-profile   # copy active Ulanzi profile to %APPDATA%\deckd\profile\
```

</details>

---

## Edit keys

Tray icon → **Open Editor** opens the built-in editor (after taking over your profile):

<img src="docs/media/editor.png" alt="The deckd key editor: page list, the pages and their links in the middle, and on the right the selected page's 13 keys with the settings of the selected key" width="100%" />

<img src="docs/media/actions.png" alt="The action list for an empty key: search field and groups such as Pages, System and Sound, above it the Dashboard page with live CPU, RAM, GPU and network keys" width="300" align="right" />

- **13-key grid, pages & folders:** the page you pick shows on the right as the deck's 13 keys. Drag keys to move or swap (`Ctrl` to copy), double-click a folder to open it. Changes save immediately and appear on the deck within a few seconds (`Ctrl+Z` undoes while the window is open).
- **Page links:** the middle shows every page with its folder links. Drag from a key onto a page to link them (a **Back** key is added when the page has none); click a link and press `Del` to unlink.
- **Action list:** select an empty key to see all actions in groups, with search; click one or drag it onto an empty key. Variants of one action (voice effects, readings, recording, OBS source, push-to-talk, camera and screen) are one entry with a **Kind** field.
- **Double and long press:** give a key a second and third action in the tabs **Double** and **Hold**; a dot marks such keys. Only those keys wait a moment before a single press runs.
- **Live dropdowns:** OBS scenes and sources, Windows audio outputs, and Discord devices are populated automatically while those apps are running.
- **Device settings:** adjust brightness, clock display, standby (immediate on Windows lock), and display background directly in the editor.
- **Icons:** use your own images (`PNG`, `JPG`, `GIF`, `SVG`), import `.streamDeckIconPack` / `.zip` packs, link local folders, or search and color **Lucide** (ISC), **Tabler** (MIT), and **Simple Icons** (CC0). Icon sets are fetched from jsDelivr only when you search or download a set.
- **Safe edits:** if `profile.json` is modified externally while open, the editor reloads instead of overwriting; a `profile.before-edit.json` snapshot is kept before the first edit of a session.

---

## Voice changer

Ten voice effects on keys (Demon, Chipmunk, High voice, Robot, Vocoder, Alien, Megaphone, Underwater, Stadium, Echo), plus mute, "hear myself" and "sounds into the voice chat". Everything runs locally; microphone audio is never stored, logged or sent anywhere. The keys need deckd's own profile (see below).

It needs **VB-CABLE**, a virtual audio cable by VB-Audio ([www.vb-cable.com](https://www.vb-cable.com)). VB-CABLE is donationware, all participations are welcome; professional use needs a licence from VB-Audio. deckd does not download or install it:

1. Open **Set up …** and keep the **Voicechanger** section open: deckd notes your current speakers and microphone.
2. Download VB-CABLE for Windows from VB-Audio, unpack the whole ZIP, right-click `VBCABLE_Setup_x64.exe` → **Run as administrator** → **Install Driver**. Restart Windows if asked.
3. deckd detects the cable, gives your speakers and microphone back and sets the cable up. Then choose your microphone, switch the voice changer on and let **Create page “Voicechanger”** create the keys.

**The default microphone:** while the voice changer is on, deckd makes `CABLE Output` the Windows default microphone and puts yours back when it ends (quit, restart, update, log-off; a small second `deckd.exe` covers crashes and Task Manager). In Discord, OBS and games choose the **Default** microphone. A program set to a fixed device keeps it; one set to `CABLE Output` hears nothing while deckd is not running. After a power loss or blue screen the next start of deckd puts things right.

**Discord filters the effect away:** noise suppression (Krisp) and input sensitivity treat a changed voice as noise. Under **Voice & Video** choose the **Studio** input profile, or **Custom** with noise suppression off, echo cancellation off, automatic gain control off and automatic input sensitivity off (slider far left, or use push-to-talk).

**Hear myself** plays your processed voice on the default speakers, so use headphones. If your stream captures desktop audio, viewers hear it there too.

---

## Claude Code

Keys for [Claude Code](https://code.claude.com): one per session (working, waiting, done), **Allow** and **Deny** for its permission requests, and your 5-hour and weekly usage. The default profile has them on the AI page.

Open the editor, go to a page with Claude keys (the AI page) and press **Connect** below the grid. deckd adds its own hooks to Claude Code's `settings.json` and puts itself in front of your status line; both keep what was there, and a backup is written first (`settings.json.deckd-backup`). Claude Code is pointed at deckd's installed copy (`%LOCALAPPDATA%\deckd\deckd.exe`), which Connect creates or updates. **Disconnect** takes the entries out again. Sessions that were already running pick the change up after a restart.

- Allow means *once*. If you do not press a key, the prompt on screen works as usual; answering there clears the deck.
- A press within 0.7 s of a new request is ignored. With several requests the keys show the oldest and how many wait.
- Questions and plan approvals are not offered: answer those on screen.
- Usage appears after the first answer of a session and needs a Claude plan with limits. It comes from the status line, which was only tried in the terminal.
- Everything stays on this PC. deckd does not log or store what a request contains and does not read your Claude login.

---

## AI assistants (MCP)

An assistant that speaks MCP can set up pages and keys for you ("put my OBS scenes on a new page"). It is off until you switch it on under **Setup → AI assistants**, which also shows the command for Claude Code. The assistant starts `deckd.exe --mcp` itself and talks to it over stdin/stdout: no port, no token.

- It can add pages, label keys, set SVG icons, move keys and use the built-in page, audio, media, OBS, Discord, monitor, voice and Claude status actions.
- Keys for programs, files, links, hotkeys, sounds and plugins are yours: it can move them, but not create, change or delete them, and it does not see their settings. Claude's Allow / Deny keys it cannot even move.
- Before the first change of a session the profile is copied to `profile.before-mcp.json`.
- This limits the MCP server only. A program that can already write your files can edit the profile without it.

---

## Make deckd independent of Ulanzi Studio

Take your profile over once via **Take over profile** on the setup page, **Settings** in the editor, or `deckd --import-profile`.

`deckd` copies the active Ulanzi profile and all used icons into `%APPDATA%\deckd\profile\` (`profile.json` + `icons\`). From then on it uses only this folder — Ulanzi Studio can even be uninstalled. Ulanzi's own files are never modified.

- **Edit by hand:** changes to `profile.json` are picked up automatically within seconds. If the JSON has an error, the deck keeps the last valid profile and reports the reason in the tray and log.
- **Several profiles:** the active one is `profile\`, the others are in `profiles\`. Taking over again adds a new profile and keeps the old one.
- **Backups:** a deleted profile is moved to `%APPDATA%\deckd\profile-backup-<date>-<time>\` (the newest 5 are kept).
- **Revert to Ulanzi profile:** rename or delete `%APPDATA%\deckd\profile\profile.json`.

---

## Settings

Most configuration lives in your profile. Optional `deckd`-specific settings live in `%APPDATA%\deckd\deckd.toml`:

```toml
[discord]
# When the Discord "Set Audio Device" key has no device chosen, cycle through these
# (a substring of the device name is enough).
output_devices = ["Headphones (Realtek", "Speakers (Realtek"]

[clock]
# Folder key opened by pressing/double-clicking the clock display; press again to go back.
folder = "Dashboard"

[voice]
# Voice changer (the setup page manages this): on, and the id of your real microphone.
enabled = false
microphone = ""

[mcp]
# AI assistants may read and change pages and keys; keys that start programs stay yours.
enabled = false

[log]
# "debug" enables detailed logging on every start (the switch in the settings lasts until restart).
level = "info"
```

Without explicit settings, the Discord volume key cycles through `50 / 100 / 150 / 200 %` and the server stats key counts people in voice channels of your current server.

---

## Updates

In the setup window, **Update** checks for a newer release, downloads it, verifies its SHA-256 checksum, and replaces `deckd.exe` (keeping the previous binary as `deckd.prev.exe`). `deckd` also checks at the start and every few hours, notifies you in the tray, and offers the update in a popup in the editor (**Update now** / **Later**; a postponed version is not offered again). **Check for updates automatically** in the Update section (or `[update] check = false` in `deckd.toml`) switches the check off.

---

## Plugins (early)

`deckd` can run Ulanzi plugins written in JavaScript (Node programs and web pages), and Stream Deck / OpenAction plugins (`.sdPlugin`) that are Node programs, web pages or Windows programs. Open the **Plugins** tab of the editor.

1. Install a plugin from the catalogue (Ulanzi marketplace, the unofficial [community store](https://github.com/narlei/ulanzicommunitystore), the [OpenAction list](https://github.com/OpenActionAPI/plugins) or an unofficial archive of old Elgato plugins), from a `.zip` file, or copy it from Ulanzi Studio.
2. Switch it on.
3. Put its actions on keys in the **Keys** tab.

> **Security note:** a plugin is third-party code running with your Windows user privileges. It can change settings of your PC and of other programs. deckd does not review plugins; only switch on plugins you trust.

The Ulanzi catalogue is read from the undocumented list Ulanzi Studio uses; it may change or stop working at any time. The Elgato archive is a third-party mirror (`plugins.amankhanna.me`, the one OpenDeck uses): some of its plugins are for Mac only and do not run. OpenAction plugins are fetched from their GitHub releases. Not every plugin works in deckd.

- **Resources:** a plugin only runs while it is switched on and a key uses one of its actions.
- **HTML plugins** run in one hidden browser (Microsoft WebView2) that costs about 100 MB of memory, and about 40 MB for each further one. The Plugins tab shows what plugins use. As in any web page, a request to a web API that sends no CORS headers fails.
- **Runtime:** Windows programs need no extra runtime for deckd. Node plugins require Node.js (`[plugins] node` in `deckd.toml`, `node` on `PATH`, or the one Ulanzi Studio ships). Without any, the Plugins tab offers to download it.
- **Settings pages:** selecting a plugin key in the editor opens the plugin's own settings page. It can talk to its local plugin process and load `https` images, with no other internet access.
- **Not yet implemented:** file choosers / extra popup windows on settings pages, automatic plugin updates, and for Stream Deck plugins: dials, multi-actions and profiles. The catalogue cannot update Stream Deck plugins; remove and install again.

---

## Troubleshooting & Bug Reports

Open the log first (**Settings** → **Open log**, or `%LOCALAPPDATA%\deckd\deckd.log`); every key press that does nothing is logged with the reason.

<details>
<summary><strong>Common issues</strong></summary>

| Symptom | Fix |
|---|---|
| Deck stays dark or shows Ulanzi's screen | Ulanzi Studio (or `UlanziDeck.exe` in the tray) is still running — quit it completely. |
| Nothing happens, no `deckd` in Task Manager | Start `%LOCALAPPDATA%\deckd\deckd.exe` (single-instance). |
| OBS keys do nothing (`OBS: not reachable`) | Start OBS and enable the WebSocket server (*Tools → WebSocket Server Settings*). |
| Discord keys log `not logged in` / `not running` | Run `deckd --discord-login` with Discord open, then restart `deckd`. |
| Discord camera / screen share refused | Discord only allows these while inside a voice channel. |
| Twitch clip: `Channel offline` | Clips and stream markers only work while you are live. |

</details>

<details>
<summary><strong>Reporting a bug</strong></summary>

1. If the issue is intermittent, enable **Detailed logging** first (**Settings** → *Detailed log*) and reproduce it.
2. **Settings** → **Create bug report** (or the button on the setup page). `deckd` creates `deckd-bugreport-<date>-<time>.zip` on your Desktop, reveals it in Explorer, and opens the GitHub issue form.
3. Describe what happened and attach the zip to the [bug report form](https://github.com/PainterinoGit/ulanzi-deckd/issues/new?template=bug_report.yml).

Your Windows username, PC name, folders, profile name, tokens, and secrets are automatically redacted/excluded. Nothing is sent automatically — you can inspect the zip before attaching it.

</details>

<details>
<summary><strong>Set up with an AI assistant</strong></summary>

You can let a coding assistant with terminal access (such as Claude Code) walk you through setup:

```text
Set up deckd (https://github.com/PainterinoGit/ulanzi-deckd) for my Ulanzi D200 on this Windows PC.
Read its README first and follow it. Steps:
1. Ask whether I use Ulanzi Studio. If yes, check that my keys are set up there; if not, deckd creates a default profile.
2. Download the latest deckd.exe from the GitHub releases (or build it with cargo if I prefer) and start it.
   It shows a tray icon and opens its setup window.
3. Walk me through the setup page section by section and explain what each step does. For Discord,
   help me create the Discord app as the page describes. Never ask me to paste a Client Secret,
   token or password into the chat: I type the secret into the setup page myself.
4. When I clicked Done, check %LOCALAPPDATA%\deckd\deckd.log for "deck connected" and errors,
   then ask me to press a few keys.
```

</details>

---

On macOS? Check out [ulanzi-deck-open](https://github.com/edufalcao/ulanzi-deck-open).

---

## Contributing

Bugs: use the [bug report form](https://github.com/PainterinoGit/ulanzi-deckd/issues/new?template=bug_report.yml). Ideas and other Ulanzi models: [open an issue](https://github.com/PainterinoGit/ulanzi-deckd/issues). Pull requests are welcome; run `cargo test` first.

---

## Build

```powershell
cargo build --release   # outputs target\release\deckd.exe
cargo test
```

The UI lives in `editor/` (Svelte). Its built bundle (`editor/dist/`) is committed and embedded into `deckd.exe`, so building `deckd` does not require Node.js. After modifying `editor/`:

```powershell
cd editor
npm install
npm test
npm run build
```

The USB protocol is documented in [docs/PROTOCOL.md](docs/PROTOCOL.md).

---

## Support

If `deckd` saves you RAM, keeps your stream setup snappy, or replaces bloatware on your desk, consider supporting its development. A star helps others find it, too.

<a href="https://ko-fi.com/painterino"><img src="https://img.shields.io/badge/Buy%20me%20a%20coffee%20on-Ko--fi-FF5E5B?style=for-the-badge&logo=ko-fi&logoColor=white" alt="Support deckd on Ko-fi" /></a>

---

## Credits

- [redphx/strmdck](https://github.com/redphx/strmdck) (MIT) for the D200 protocol framing and key ZIP format.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT License](LICENSE-MIT) at your option.

The key symbols are from [Phosphor Icons](https://phosphoricons.com), MIT License, Copyright (c) 2023 Phosphor Icons ([notice](assets/default-profile/LICENSES.md)).
