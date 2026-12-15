"""Draws the default profile's icons and the symbols of deckd's own keys (src/glyphs.rs).

Usage: python scripts/default_icons.py <folder with Phosphor fill SVGs> [<output folder>]
Phosphor: https://phosphoricons.com (MIT), `npm pack @phosphor-icons/core@2.1.1`, folder package/assets/fill.
With an output folder only the icons are written there, src/glyphs.rs stays as it is.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).parent.parent
BG, WHITE, RED, GREEN, AMBER = "#111113", "#ededee", "#ef4444", "#22c55e", "#f59e0b"

# file name -> symbol; "a|b" = a key with two states, the second one in the colour given.
ICONS = {
    "nav-back": "arrow-left",
    "folder-apps": "squares-four",
    "folder-stream": "broadcast",
    "folder-sounds": "music-notes",
    "folder-discord": "chat-circle-dots",
    "folder-system": "gear",
    "folder-voice": "waveform",
    "folder-ai": "robot",
    "folder-more-voices": "dots-three",
    "folder-more-sounds": "dots-three",
    "system-screenshot": "crop",
    "system-lock": "lock",
    "system-play": "play",
    "system-volume-down": "speaker-low",
    "system-volume-up": "speaker-high",
    "system-desktop": "monitor",
    "system-clipboard": "clipboard",
    "system-explorer": "folder-open",
    "system-settings": "gear",
    "system-headphones": "headphones",
    "system-speakers": "speaker-hifi",
    "apps-explorer": "folder-open",
    "apps-calculator": "calculator",
    "apps-notepad": "note-pencil",
    "apps-paint": "palette",
    "apps-tasks": "pulse",
    "apps-browser": "globe",
    "apps-settings": "gear",
    "apps-window": "app-window",
    "obs-open": "aperture",
    "obs-stream": ("broadcast|broadcast", RED),
    "obs-record": ("record|stop", RED),
    "obs-pause": ("pause|play", AMBER),
    "obs-clip": ("scissors|scissors", GREEN),
    "obs-chapter": "bookmark-simple",
    "obs-scene": "film-slate",
    "discord-open": "chat-circle-dots",
    "discord-mute": ("microphone|microphone-slash", RED),
    "discord-deafen": ("headphones|speaker-slash", RED),
    "discord-camera": ("video-camera|video-camera-slash", RED),
    "discord-screen": ("screencast|screencast", GREEN),
    "discord-ptt": ("microphone|microphone-slash", RED),
    "discord-mode": ("waveform|broadcast", GREEN),
    "discord-device": "speaker-hifi",
    "discord-stats": "users",
    "discord-volume": "speaker-high",
    "discord-pings": ("bell|bell-ringing", GREEN),
    "sound-stop": "stop",
    "sound-tusch": "confetti",
    "sound-saxofon": "music-notes",
    "sound-pizzicato": "music-note",
    "sound-8bit": "game-controller",
    "sound-treffer": "target",
    "sound-erfolg": "check-circle",
    "sound-fehler": "x-circle",
    "sound-plopp": "drop",
}

# Where a symbol sits on the 196 px key: (left, top, size). The title is drawn above it.
KEY = (46, 56, 104)
CLAUDE = (58, 98, 80)  # below a two line title
TIMER = (68, 120, 60)  # below title and running time

# Constant in src/glyphs.rs -> (symbol, place).
GLYPHS = {
    "SPEAKER": ("speaker-high", KEY),
    "SPEAKER_OFF": ("speaker-x", KEY),
    "MIC": ("microphone", KEY),
    "MIC_OFF": ("microphone-slash", KEY),
    "LIVE": ("broadcast", TIMER),
    "RECORD": ("record", TIMER),
    "WORKING": ("circle-notch", CLAUDE),
    "WAITING": ("question", CLAUDE),
    "DONE": ("check", CLAUDE),
    "IDLE": ("minus", CLAUDE),
    "ALLOW": ("check", CLAUDE),
    "DENY": ("x", CLAUDE),
    "DEMON": ("skull", KEY),
    "CHIPMUNK": ("rabbit", KEY),
    "HIGH": ("caret-double-up", KEY),
    "ROBOT": ("robot", KEY),
    "VOCODER": ("waveform", KEY),
    "ALIEN": ("alien", KEY),
    "MEGAPHONE": ("megaphone", KEY),
    "UNDERWATER": ("waves", KEY),
    "STADIUM": ("users-three", KEY),
    "ECHO": ("repeat", KEY),
    "MONITOR": ("headphones", KEY),
    "CHAT": ("chats", KEY),
}


def place(d: str, left: float, top: float, size: float) -> str:
    """Moves path data from the 256 px grid to its place: the D200 is only trusted with plain rects and paths."""
    k = size / 256
    tokens = re.findall(r"[A-Za-z]|-?(?:\d*\.\d+|\d+)(?:e-?\d+)?", d)
    assert tokens[0] == "M", d
    # per command: what each of its numbers is (x, y, a length, or kept as it is)
    shapes = {"M": "xy", "L": "xy", "H": "x", "V": "y", "C": "xyxyxy", "S": "xyxy", "Q": "xyxy", "T": "xy", "A": "ll---xy", "Z": ""}
    out, command, n = [], "", 0
    for t in tokens:
        if t.isalpha():
            command, n = t, 0
            out.append(t)
            continue
        shape = shapes[command.upper()]
        what = shape[n % len(shape)]
        n += 1
        if what == "-":
            assert command.upper() == "A" and (n % 7 == 3 or t in ("0", "1")), f"arc flags run together: {d}"
            out.append(t)
            continue
        absolute = command.isupper()
        offset = {"x": left, "y": top}.get(what, 0) if absolute else 0
        out.append(f"{round(float(t) * k + offset, 2):g}")
    return " ".join(out)


def symbol(source: Path, name: str, where: tuple) -> str:
    svg = (source / f"{name}-fill.svg").read_text(encoding="utf-8")
    paths = re.findall(r'<path d="([^"]+)"/>', svg)
    assert paths and svg.count("<") == len(paths) + 2, f"{name}: more than plain paths"
    return " ".join(place(p, *where) for p in paths)


def frame(d: str, ink: str = WHITE) -> str:
    """One 196 px key picture: dark key, one symbol, no frame."""
    return (
        '<svg width="196" height="196" viewBox="0 0 196 196" fill="none" xmlns="http://www.w3.org/2000/svg">\n'
        f'<rect width="196" height="196" fill="{BG}"/>\n'
        f'<path d="{d}" fill="{ink}"/>\n'
        "</svg>\n"
    )


def draw(source: Path, out: Path) -> int:
    out.mkdir(parents=True, exist_ok=True)
    count = 0
    for name, entry in ICONS.items():
        symbols, active = entry if isinstance(entry, tuple) else (entry, WHITE)
        states = symbols.split("|")
        suffixes = ["-off", "-on"] if len(states) == 2 else [""]
        for suffix, s in zip(suffixes, states):
            picture = frame(symbol(source, s, KEY), active if suffix == "-on" else WHITE)
            (out / f"{name}{suffix}.svg").write_text(picture, encoding="utf-8", newline="\n")
            count += 1
    return count


def rust(source: Path) -> str:
    lines = ["//! Symbols of deckd's own keys: Phosphor Icons (MIT), already placed on the 196 px key.",
             "//! Written by scripts/default_icons.py, do not edit by hand.", ""]
    lines += [f'pub const {c}: &str = "{symbol(source, s, where)}";' for c, (s, where) in GLYPHS.items()]
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    assert place("M0,0h256a8,8,0,0,1-8,8Z", 10, 20, 128) == "M 10 20 h 128 a 4 4 0 0 1 -4 4 Z"
    source = Path(sys.argv[1])
    target = Path(sys.argv[2]) if len(sys.argv) > 2 else ROOT / "assets/default-profile/icons"
    print(draw(source, target), "icons in", target)
    if len(sys.argv) <= 2:
        (ROOT / "src/glyphs.rs").write_text(rust(source), encoding="utf-8", newline="\n")
        print(len(GLYPHS), "symbols in src/glyphs.rs")
