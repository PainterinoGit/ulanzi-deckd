"""Draws deckd's logo (the one on the setup page) into assets/deckd.ico and deckd-off.ico. Needs Pillow; run after changing it."""
from pathlib import Path
from PIL import Image, ImageDraw

SCALE = 32  # drawn at 48 * 32 px, then scaled down for smooth edges
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
GREEN, GREY = "#22c55e", "#334155"
KEYS = [(9, 15, GREEN), (20, 15, GREEN), (31, 15, GREY), (9, 26, GREY), (20, 26, GREEN), (31, 26, GREY)]

box = lambda x, y, w, h: [x * SCALE, y * SCALE, (x + w) * SCALE, (y + h) * SCALE]
# deckd.ico is the logo; deckd-off.ico (tray while no deck is there) has the lit keys grey.
for name, lit in (("deckd.ico", GREEN), ("deckd-off.ico", "#94a3b8")):
    img = Image.new("RGBA", (48 * SCALE, 48 * SCALE))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle(box(2, 8, 44, 32), 8 * SCALE, fill="#1b2336", outline="#64748b", width=int(1.5 * SCALE))
    for x, y, colour in KEYS:
        d.rounded_rectangle(box(x, y, 8, 8), 2 * SCALE, fill=lit if colour == GREEN else colour)
    big = img.resize((256, 256), Image.LANCZOS)
    big.save(Path(__file__).with_name(name), sizes=[(s, s) for s in SIZES])
