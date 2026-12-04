# Ulanzi D200 USB protocol (as used by deckd)

Sources: [redphx/strmdck](https://github.com/redphx/strmdck) (MIT) for the framing and the key ZIP,
plus a USB capture of Ulanzi Studio 3.4.16 with firmware 5.3.6. Nothing here writes firmware.

## Device

- USB `VID 0x2207`, `PID 0x0019`. Two HID interfaces: `MI_00` (vendor data channel, used here) and `MI_01` (keyboard).
- On Windows `MI_00` has 1025-byte input and output reports: report ID `00` + 1024 bytes.
  Writes need the `00` prefix; reads return it first and it must be dropped before parsing.
- deckd finds the interface with SetupAPI (HID class, `vid_2207&pid_0019&mi_00`) and opens it as an overlapped file.
  hidapi's enumeration opens every HID device, which can block for a long time on some PCs.
- 13 keys, 5 columns × 3 rows, icons 196 × 196. A small display on the right (shown as key index 13).

## Framing (both directions)

Each report is 1024 bytes:

| Offset | Length | Content |
|---|---|---|
| 0 | 2 | Magic `7c 7c` |
| 2 | 2 | Command, big endian |
| 4 | 4 | Payload length, **little endian** |
| 8 | 1016 | Payload, padded with `00` |

Longer payloads (key ZIPs): the first report carries the first 1016 bytes, every further report is 1024 **raw** bytes
of continuation data without a header, padded with `00`. Incoming reports always state length `0x3f6`.

## Host → device

| Command | Value | Payload |
|---|---|---|
| Handshake | `0x0003` | empty; **must come first**, the device ignores everything before it |
| Set keys (whole page) | `0x0001` | ZIP, see below |
| Update keys | `0x000d` | ZIP with the changed keys only |
| Display data | `0x0006` | ASCII `"<mode>\|<cpu>\|<mem>\|HH:MM:SS\|<gpu>\|24H\|"`, modes: `0` load, `1` clock, `2` background picture only, `200` clock with date (`201`–`203`: other date lines); the date, e.g. `03.12.2026 Do`, follows `24H\|` |
| Brightness | `0x000a` | ASCII number, e.g. `"85"` |
| Label style | `0x000b` | JSON `{"Align","Color"(int),"FontName","ShowTitle","Size","Weight"}` |
| Sleep now | `0x0004` | empty, sent four times when the PC is locked; the standby picture shows; the next key page wakes the deck |
| Standby after | `0x001a` | ASCII minutes without a key press, `"0"` = never (unit as in Ulanzi's `SleepTime`) |
| Standby picture | `0x0009` | ZIP with one file `unnamed.jpg`, 1220 × 708; the deck keeps it |
| Unknown | `0x000e` | empty; sent when Ulanzi Studio quits |

Start sequence of Ulanzi Studio: `0x0003` → `0x000b` → `0x0003` → `0x000a` → `0x001a` → `0x0001`.
Ulanzi sends display data about every 5 s and after each key press; deckd does the same as keep-alive.

## Device → host

| Command | Value | Payload |
|---|---|---|
| Key | `0x0101` | `state(1) index(1) 0x01 pressed(1)`; keys have state `0x01`, the display index `13` with `0xc8`/`0xc9` |
| Device info | `0x0303` | JSON `{"SerialNumber","Dversion","error","DeviceType":"D200","HardwareVersion"}` (answer to the handshake) |

Index → key: `col = index % 5`, `row = index / 5`, key name `"{col}_{row}"` as in Ulanzi profiles.

## Key ZIP

- `manifest.json` plus `Images/<name>` with the original icon files (PNG or SVG, not scaled; the device scales).
- Manifest: `{"<col>_<row>": {"State": 0, "ViewParam": [{"Font": {...}, "Icon": "Images/<name>", "Text": "<title>"}]}}`,
  one ViewParam entry (the current state). Ulanzi also sends `"3_2": {"SmallViewMode": 1, ...}` for the display (`SmallViewMode` = view; its `Icon`, 458 × 196, is the picture behind the display).
- **The device draws the title itself** using the font in the manifest.
- **The device caches icons by file name**: a changed image needs a new name. deckd derives names from the content
  (and adds a salt for partial updates).
- **SVG support is limited**: `rect` and `path` work in a 196 × 196 box; `text`, gradients, `polyline`/`polygon`
  and scaled `viewBox`es did not render. Titles therefore go into the manifest, not into the SVG.
- **Device bug** (from strmdck): the ZIP byte at offset `1016 + k·1024` (first byte of each continuation report)
  must not be `00` or `7c`. deckd adds a stored `dummy.txt` of growing length until no such byte remains.

## Plugins (Ulanzi, as deckd hosts them)

- Start: `node <CodePath> 127.0.0.1 <port> de`; the plugin opens a WebSocket and sends `connected` with its UUID.
- To the plugin: `add` for each of its keys on the page shown, `clear` when they leave; `keydown` and `run` on press,
  `keyup` on release; `didReceiveSettings`, `didReceiveGlobalSettings`.
- From the plugin: `state` (`type` 0 manifest state, 1 base64, 2 file, 3/4 GIF – ignored), `setSettings`,
  `paramfromplugin`, `getSettings`, global settings, `openurl` (http/https), `hotkey`, `toast`, `logMessage`.
  The SDK acknowledges what it receives by echoing it with a `code`; deckd ignores those.
- The SDK has no authentication: deckd accepts connections of processes it started (no web origin) and of the
  one open settings page.
- Settings page: `PropertyInspectorPath`, opened with `address`, `port`, `uuid`, `key`, `actionid`, `language`. It is
  served as `http://<random>.localhost:<port>/<folder>.ulanziPlugin/…` and also from that origin's root (built pages
  take the origin for the plugin folder). The random name is the secret: only this origin may connect.
- The page sends `connected` (some pages name only `uuid`); deckd answers `add` and `didReceiveSettings`.
  `sendToPlugin` and `sendToPropertyInspector` are passed on, `setSettings` and `paramfromplugin` saved, global
  settings and `openurl` (http/https) handled; `hotkey` and `toast` from a page are ignored.
- Not documented by Ulanzi and so deckd's choice: the order of `run` and `keyup`, and `add`/`clear` on page changes.
