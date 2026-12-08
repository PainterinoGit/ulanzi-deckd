"""Draws the default profile's icons in the frame style of deckd's own keys (src/live.rs).

Usage: python scripts/default_icons.py <folder with Lucide SVGs> [<output folder>]
Lucide: https://lucide.dev (ISC), e.g. `npm pack lucide-static`, folder package/icons.
"""

import re
import sys
from pathlib import Path

GREY, BLUE, TEAL, AMBER, RED, INDIGO, CLAY, PURPLE = (
    "#71717a", "#3b82f6", "#14b8a6", "#f59e0b", "#ef4444", "#6366f1", "#d97757", "#a855f7")

# file name -> (Lucide icon, colour); "a|b" = a key with two states (normal, active).
ICONS = {
    "nav-back": ("arrow-left", GREY),
    "folder-apps": ("layout-grid", TEAL),
    "folder-stream": ("radio-tower", RED),
    "folder-sounds": ("music", AMBER),
    "folder-discord": ("message-circle", INDIGO),
    "folder-system": ("settings", BLUE),
    "folder-voice": ("audio-lines", PURPLE),
    "folder-ai": ("sparkles", CLAY),
    "folder-more-voices": ("ellipsis", PURPLE),
    "folder-more-sounds": ("ellipsis", AMBER),
    "system-screenshot": ("crop", BLUE),
    "system-lock": ("lock", BLUE),
    "system-play": ("play", BLUE),
    "system-volume-down": ("volume-1", BLUE),
    "system-volume-up": ("volume-2", BLUE),
    "system-desktop": ("monitor", BLUE),
    "system-clipboard": ("clipboard", BLUE),
    "system-explorer": ("folder-open", BLUE),
    "system-settings": ("settings", BLUE),
    "system-headphones": ("headphones", BLUE),
    "system-speakers": ("speaker", BLUE),
    "apps-explorer": ("folder-open", TEAL),
    "apps-calculator": ("calculator", TEAL),
    "apps-notepad": ("notebook-pen", TEAL),
    "apps-paint": ("palette", TEAL),
    "apps-tasks": ("activity", TEAL),
    "apps-browser": ("globe", TEAL),
    "apps-settings": ("settings", TEAL),
    "apps-window": ("app-window", TEAL),
    "obs-open": ("aperture", RED),
    "obs-stream": ("radio|radio", RED),
    "obs-record": ("circle-dot|square", RED),
    "obs-pause": ("pause|play", RED),
    "obs-clip": ("scissors|scissors", RED),
    "obs-chapter": ("bookmark", RED),
    "obs-scene": ("clapperboard", RED),
    "discord-open": ("message-circle", INDIGO),
    "discord-mute": ("mic|mic-off", INDIGO),
    "discord-deafen": ("headphones|headphone-off", INDIGO),
    "discord-camera": ("video|video-off", INDIGO),
    "discord-screen": ("screen-share|screen-share-off", INDIGO),
    "discord-ptt": ("mic|mic-off", INDIGO),
    "discord-mode": ("audio-lines|radio", INDIGO),
    "discord-device": ("speaker", INDIGO),
    "discord-stats": ("users", INDIGO),
    "discord-volume": ("volume-2", INDIGO),
    "discord-pings": ("bell|bell", INDIGO),
    "sound-stop": ("square", RED),
    "sound-tusch": ("party-popper", AMBER),
    "sound-saxofon": ("music-4", AMBER),
    "sound-pizzicato": ("music-2", AMBER),
    "sound-8bit": ("gamepad-2", AMBER),
    "sound-treffer": ("drum", AMBER),
    "sound-erfolg": ("circle-check", AMBER),
    "sound-fehler": ("circle-x", AMBER),
    "sound-plopp": ("droplet", AMBER),
}


def frame(symbol: str, colour: str, on: bool = False, paint: str = 'stroke="#ffffff" stroke-width="2" fill="none"') -> str:
    """One 196 px key picture; `symbol` is SVG content on a 24 px grid."""
    return (
        '<svg width="196" height="196" viewBox="0 0 196 196" fill="none" xmlns="http://www.w3.org/2000/svg">\n'
        '<rect width="196" height="196" fill="#0d0d11"/>\n'
        f'<rect x="6" y="6" width="184" height="184" rx="18" fill="{colour}" fill-opacity="{0.35 if on else 0.08}" '
        f'stroke="{colour}" stroke-width="6"/>\n'
        f'<g transform="translate(50 56) scale(4)" {paint} stroke-linecap="round" stroke-linejoin="round">{symbol}</g>\n'
        "</svg>\n"
    )


def inner(svg: str) -> str:
    """What is inside the <svg> element."""
    body = re.search(r"<svg[^>]*>(.*)</svg>", svg, re.S).group(1)
    return " ".join(line.strip() for line in body.splitlines() if line.strip())


def draw(lucide: Path, out: Path) -> int:
    out.mkdir(parents=True, exist_ok=True)
    count = 0
    for name, (symbols, colour) in ICONS.items():
        states = symbols.split("|")
        suffixes = ["-off", "-on"] if len(states) == 2 else [""]
        for suffix, symbol in zip(suffixes, states):
            body = inner((lucide / f"{symbol}.svg").read_text(encoding="utf-8"))
            (out / f"{name}{suffix}.svg").write_text(frame(body, colour, suffix == "-on"), encoding="utf-8", newline="\n")
            count += 1
    return count


if __name__ == "__main__":
    target = Path(sys.argv[2]) if len(sys.argv) > 2 else Path(__file__).parent.parent / "assets/default-profile/icons"
    print(draw(Path(sys.argv[1]), target), "icons in", target)
