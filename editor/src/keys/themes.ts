/** Screensaver pictures drawn here: gradients and shapes, cut to the standby size (1220 x 708) by the caller. */
export type Theme = { id: string; draw: (c: CanvasRenderingContext2D, w: number, h: number) => void };

function sky(c: CanvasRenderingContext2D, w: number, h: number, stops: [number, string][]) {
  const g = c.createLinearGradient(0, 0, 0, h);
  for (const [at, color] of stops) g.addColorStop(at, color);
  c.fillStyle = g;
  c.fillRect(0, 0, w, h);
}

function glow(c: CanvasRenderingContext2D, x: number, y: number, r: number, color: string) {
  const g = c.createRadialGradient(x, y, 0, x, y, r);
  g.addColorStop(0, color);
  g.addColorStop(1, "rgba(0,0,0,0)");
  c.fillStyle = g;
  c.fillRect(x - r, y - r, r * 2, r * 2);
}

/** A ridge line of hills, filled down to the bottom. */
function ridge(c: CanvasRenderingContext2D, w: number, h: number, base: number, amp: number, seed: number, color: string) {
  c.beginPath();
  c.moveTo(0, h);
  for (let x = 0; x <= w; x += 8) c.lineTo(x, base - amp * (Math.sin(x / 140 + seed) * 0.6 + Math.sin(x / 57 + seed * 2.3) * 0.4));
  c.lineTo(w, h);
  c.fillStyle = color;
  c.fill();
}

export const themes: Theme[] = [
  {
    id: "sunset",
    draw(c, w, h) {
      sky(c, w, h, [[0, "#1a0b3b"], [0.45, "#a3267f"], [0.7, "#ff6a5c"], [1, "#ffc46b"]]);
      const sun = c.createLinearGradient(0, h * 0.42, 0, h * 0.78);
      sun.addColorStop(0, "#ffe27a");
      sun.addColorStop(1, "#ff4f8b");
      c.fillStyle = sun;
      c.beginPath();
      c.arc(w / 2, h * 0.6, h * 0.2, 0, Math.PI * 2);
      c.fill();
      // Dark stripes across the lower sun, the way retro suns are drawn.
      c.fillStyle = "#c8326f";
      for (let i = 0; i < 5; i++) c.fillRect(w / 2 - h * 0.2, h * 0.6 + i * 16, h * 0.4, 3 + i * 2);
      ridge(c, w, h, h * 0.86, 30, 1.2, "#2a0f4a");
    },
  },
  {
    id: "aurora",
    draw(c, w, h) {
      sky(c, w, h, [[0, "#030a1c"], [1, "#0a1f2e"]]);
      glow(c, w * 0.3, h * 0.35, h * 0.7, "rgba(52,211,153,0.55)");
      glow(c, w * 0.62, h * 0.3, h * 0.6, "rgba(56,189,248,0.40)");
      glow(c, w * 0.85, h * 0.4, h * 0.5, "rgba(167,139,250,0.45)");
      ridge(c, w, h, h * 0.9, 24, 4.1, "#050b14");
    },
  },
  {
    id: "ocean",
    draw(c, w, h) {
      sky(c, w, h, [[0, "#38bdf8"], [0.5, "#1d4ed8"], [1, "#0b1b4a"]]);
      glow(c, w * 0.75, h * 0.2, h * 0.6, "rgba(186,230,253,0.55)");
      c.strokeStyle = "rgba(255,255,255,0.10)";
      c.lineWidth = 2;
      for (let y = h * 0.5; y < h; y += 34) {
        c.beginPath();
        for (let x = 0; x <= w; x += 8) c.lineTo(x, y + Math.sin(x / 60 + y) * 6);
        c.stroke();
      }
    },
  },
  {
    id: "neon",
    draw(c, w, h) {
      sky(c, w, h, [[0, "#12002b"], [1, "#2b0a4d"]]);
      glow(c, w * 0.2, h * 0.3, h * 0.8, "rgba(255,0,153,0.55)");
      glow(c, w * 0.8, h * 0.7, h * 0.8, "rgba(0,229,255,0.5)");
      c.strokeStyle = "rgba(255,255,255,0.12)";
      c.lineWidth = 2;
      for (let x = 0; x <= w; x += 80) { c.beginPath(); c.moveTo(x, 0); c.lineTo(x, h); c.stroke(); }
      for (let y = 0; y <= h; y += 80) { c.beginPath(); c.moveTo(0, y); c.lineTo(w, y); c.stroke(); }
    },
  },
  {
    id: "mountains",
    draw(c, w, h) {
      sky(c, w, h, [[0, "#0b1030"], [0.7, "#2c3a7a"], [1, "#6d7fc4"]]);
      c.fillStyle = "#f8fafc";
      for (let i = 0; i < 70; i++) {
        const x = (i * 97.3) % w, y = (i * 53.7) % (h * 0.55);
        c.globalAlpha = 0.35 + ((i * 7) % 10) / 16;
        c.fillRect(x, y, 2, 2);
      }
      c.globalAlpha = 1;
      glow(c, w * 0.78, h * 0.2, 90, "rgba(255,255,255,0.9)");
      ridge(c, w, h, h * 0.72, 90, 0.4, "#25306b");
      ridge(c, w, h, h * 0.84, 70, 2.2, "#161d48");
      ridge(c, w, h, h * 0.95, 40, 5.0, "#0a0e2a");
    },
  },
  {
    id: "graphite",
    draw(c, w, h) {
      sky(c, w, h, [[0, "#2b2f38"], [1, "#0b0c10"]]);
      glow(c, w * 0.5, h * 0.1, h * 0.9, "rgba(255,255,255,0.12)");
    },
  },
];

/** The theme as a picture of the given size, a data address. */
export function render(theme: Theme, w: number, h: number, type = "image/jpeg"): string {
  const canvas = Object.assign(document.createElement("canvas"), { width: w, height: h });
  const c = canvas.getContext("2d");
  // No canvas (a test browser): no picture.
  if (!c) return "";
  theme.draw(c, w, h);
  return canvas.toDataURL(type, 0.9);
}
