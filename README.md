# deckd

Runs an **Ulanzi D200** stream deck on Windows without Ulanzi Studio in the background.

You keep designing your keys in Ulanzi Studio. When you close it, deckd takes over the deck with the
same profile, using about 10 MB of RAM instead of the several hundred MB Ulanzi Studio and its plugins need.
Open Ulanzi Studio again at any time to edit: deckd hands the deck over and takes it back with your changes
when the editor closes.

> **Unofficial.** deckd is not made by, affiliated with or endorsed by Ulanzi. It never writes firmware;
> use Ulanzi Studio for firmware updates.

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

## Requirements

- Windows 10 or 11, an Ulanzi D200, Ulanzi Studio (as the editor).
- OBS keys: OBS with obs-websocket enabled (Tools → WebSocket Server Settings). deckd reads port and password
  from OBS's own settings, nothing to configure.

## Install

1. Set up your keys in Ulanzi Studio, then quit it completely (also from the tray).
2. Download `deckd.exe` from the releases (or build it, see below) and run in a terminal:

   ```powershell
   .\deckd.exe --install
   ```

   This copies deckd to `%LOCALAPPDATA%\deckd\` and starts it with Windows **instead of** Ulanzi Studio.
   Start it now with `& "$env:LOCALAPPDATA\deckd\deckd.exe"` or sign out and in again.
   `deckd --uninstall` restores Ulanzi Studio's autostart exactly as it was.

The log is `%LOCALAPPDATA%\deckd\deckd.log`.

### Discord keys (optional)

1. Create an application at <https://discord.com/developers/applications>.
   Under **OAuth2** add the redirect `http://localhost:30910` and copy the **Client ID** and **Client Secret**.
2. With Discord running:

   ```powershell
   & "$env:LOCALAPPDATA\deckd\deckd.exe" --discord-login
   ```

   Enter the Client ID and Secret (the secret is not shown while typing) and click **Authorize** in Discord.
   Restart deckd.

The secret and tokens are stored encrypted for your Windows user (DPAPI) in `%APPDATA%\deckd\discord.bin`.

### Twitch clips (optional)

1. Create an application at <https://dev.twitch.tv/console/apps> with client type **Public**
   (any OAuth redirect URL, e.g. `http://localhost`). Copy the **Client ID**.
2. Save it to `%APPDATA%\deckd\twitch-client-id.txt`, then run `deckd --twitch-login` and confirm the code on
   twitch.tv. Restart deckd.

## Settings

Most things come from your Ulanzi profile. A few deckd-only settings live in `%APPDATA%\deckd\deckd.toml`
(all optional):

```toml
[discord]
# The Discord "Set Audio Device" key without a device chosen cycles Discord's output through these
# (part of the device name is enough).
output_devices = ["Headphones (Realtek", "Speakers (Realtek"]

[clock]
# Folder key the clock display opens; a second press goes back.
folder = "Dashboard"
```

Without a chosen setting, the Discord volume key steps through 50 / 100 / 150 / 200 % and the server stats key
counts the people in voice channels of the server you are in.

## Build

```powershell
cargo build --release   # target\release\deckd.exe
cargo test
```

The USB protocol is described in [docs/PROTOCOL.md](docs/PROTOCOL.md).

## Credits

- [redphx/strmdck](https://github.com/redphx/strmdck) (MIT) for the D200 protocol framing and the key ZIP format.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
