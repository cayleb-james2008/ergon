import { useEffect, useRef } from "react";

// A skyline painted as soft colour, then turned into text the way ASCII shader renderers do it:
// each cell takes the brightness of the picture under it, picks a character from a density ramp
// (with ordered dithering and a slow noise field so it shimmers), and keeps that cell's colour.
// No library: the technique is a dozen lines; txtfx has no licence and p5.asciify needs all of p5.
const RAMP = " .'`:;-~=+*xoO#%@";
const COLS = 120;
const ROWS = 26;
const BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

type RGB = [number, number, number];
const SKY: [number, RGB, RGB][] = [
  [0, [6, 9, 28], [20, 28, 64]],
  [5, [12, 16, 48], [70, 48, 84]],
  [6.5, [70, 92, 150], [255, 150, 106]],
  [9, [64, 134, 214], [159, 208, 245]],
  [13, [47, 127, 224], [169, 216, 255]],
  [17, [59, 111, 192], [255, 194, 122]],
  [18.7, [74, 58, 138], [255, 122, 90]],
  [20.5, [20, 26, 64], [59, 42, 85]],
  [24, [6, 9, 28], [20, 28, 64]],
];
const mix = (a: RGB, b: RGB, k: number): RGB => [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k];
const rgb = (c: RGB, a = 1) => `rgba(${c[0] | 0},${c[1] | 0},${c[2] | 0},${a})`;
const hash = (a: number, b = 0, c = 0) => {
  const s = Math.sin(a * 127.1 + b * 311.7 + c * 74.7) * 43758.5453;
  return s - Math.floor(s);
};
function skyAt(hour: number): { top: RGB; bot: RGB } {
  let i = 0;
  while (i < SKY.length - 2 && hour >= SKY[i + 1][0]) i++;
  const [h0, t0, b0] = SKY[i];
  const [h1, t1, b1] = SKY[i + 1];
  const k = Math.max(0, Math.min(1, (hour - h0) / (h1 - h0)));
  return { top: mix(t0, t1, k), bot: mix(b0, b1, k) };
}

/** Buildings for one layer of the skyline: left edge, width and height (in rows). */
function layer(min: number, max: number, seed: number) {
  const out: { x: number; w: number; h: number }[] = [];
  for (let x = -2; x < COLS; ) {
    const w = 4 + Math.floor(hash(x, seed) * 9);
    out.push({ x, w, h: min + Math.floor(hash(x, seed, 7) * (max - min + 1)) });
    x += w + (hash(x, seed, 3) > 0.7 ? 1 : 0);
  }
  return out;
}
const FAR = layer(6, 11, 1);
const MID = layer(4, 9, 2);
const NEAR = layer(2, 7, 3);

/** Paints the scene for one moment on a small canvas: one pixel per character cell. */
function paint(g: CanvasRenderingContext2D, t: number, hour: number) {
  const { top, bot } = skyAt(hour);
  const night = hour < 5.5 || hour >= 19.5 ? 1 : hour < 7 ? (7 - hour) / 1.5 : hour >= 18 ? (hour - 18) / 1.5 : 0;
  const day = hour >= 6 && hour < 18;
  const horizon = ROWS - 5;
  const sk = g.createLinearGradient(0, 0, 0, ROWS);
  sk.addColorStop(0, rgb(top));
  sk.addColorStop(0.75, rgb(bot));
  sk.addColorStop(1, rgb(mix(bot, top, 0.5)));
  g.fillStyle = sk;
  g.fillRect(0, 0, COLS, ROWS);

  // Sun by day, moon by night: both cross left to right, with a wide soft glow.
  const frac = (((hour - 6 + 24) % 24) % 12) / 12;
  const bx = 8 + frac * (COLS - 16);
  const by = horizon - 1 - Math.sin(Math.PI * frac) * (horizon - 5);
  const body: RGB = day ? [255, 236, 190] : [226, 232, 250];
  const glow = g.createRadialGradient(bx, by, 0, bx, by, day ? 20 : 14);
  glow.addColorStop(0, rgb(body, day ? 0.95 : 0.6));
  glow.addColorStop(0.18, rgb(body, day ? 0.5 : 0.3));
  glow.addColorStop(1, rgb(body, 0));
  g.fillStyle = glow;
  g.fillRect(0, 0, COLS, ROWS);
  g.fillStyle = rgb(body);
  g.beginPath();
  g.ellipse(bx, by, day ? 4 : 3, day ? 2.1 : 1.6, 0, 0, Math.PI * 2);
  g.fill();

  // Stars twinkle at night.
  if (night > 0) {
    for (let i = 0; i < 70; i++) {
      const x = hash(i, 5) * COLS;
      const y = hash(i, 6) * (horizon - 3);
      g.fillStyle = `rgba(255,255,255,${night * (0.4 + 0.6 * Math.max(0, Math.sin(t * 1.5 + i * 3)))})`;
      g.fillRect(x, y, 1, 1);
    }
  }
  // Clouds drift, lit from below by the horizon colour.
  const cloud = mix([255, 255, 255], mix(bot, [40, 50, 100], 0.6), night * 0.85);
  for (let i = 0; i < 6; i++) {
    const cx = ((hash(i, 1) * (COLS + 60) + t * (0.8 + hash(i, 2) * 1.2)) % (COLS + 60)) - 30;
    const cy = 3 + hash(i, 3) * (horizon - 9);
    for (let k = 0; k < 4; k++) {
      const x = cx + k * 5 - 7;
      const y = cy + Math.sin(k * 1.7 + i) * 0.8;
      const c = g.createRadialGradient(x, y, 0, x, y, 8);
      c.addColorStop(0, rgb(cloud, 0.55));
      c.addColorStop(1, rgb(cloud, 0));
      g.fillStyle = c;
      g.fillRect(x - 8, y - 5, 16, 10);
    }
  }
  // Skyline: three layers, nearer is darker; windows light up at night.
  const dark = mix([40, 52, 86], [14, 18, 40], night);
  const draw = (rows: { x: number; w: number; h: number }[], shade: number, lit: boolean) => {
    const c = mix(bot, dark, shade);
    for (const b of rows) {
      const y = horizon - b.h;
      g.fillStyle = rgb(c);
      g.fillRect(b.x, y, b.w, b.h + 1);
      if (lit && night > 0) {
        for (let wy = y + 1; wy < horizon; wy += 2)
          for (let wx = b.x + 1; wx < b.x + b.w - 1; wx += 2) {
            if (hash(wx, wy, Math.floor(t / 6)) > 0.5) {
              g.fillStyle = `rgba(255,214,120,${0.95 * night})`;
              g.fillRect(wx, wy, 1, 1);
            }
          }
      }
    }
  };
  draw(FAR, 0.35, false);
  draw(MID, 0.7, true);
  draw(NEAR, 1, true);
  // Haze at the foot of the city, then water with the light shimmering on it.
  const haze = g.createLinearGradient(0, horizon - 4, 0, horizon + 1);
  haze.addColorStop(0, rgb(bot, 0));
  haze.addColorStop(1, rgb(bot, 0.45));
  g.fillStyle = haze;
  g.fillRect(0, horizon - 4, COLS, 5);
  const water = g.createLinearGradient(0, horizon + 1, 0, ROWS);
  water.addColorStop(0, rgb(mix(bot, [10, 14, 30], 0.5)));
  water.addColorStop(1, rgb(mix(top, [4, 6, 16], 0.6)));
  g.fillStyle = water;
  g.fillRect(0, horizon + 1, COLS, ROWS - horizon);
  for (let y = horizon + 1; y < ROWS; y++) {
    const w = 3 + (y - horizon) * 1.5 + Math.sin(t * 2 + y * 2) * 2;
    g.fillStyle = rgb(body, (0.5 - (y - horizon) * 0.07) * (day ? 0.7 : 0.55));
    g.fillRect(bx + Math.sin(t * 1.3 + y) * 2 - w / 2, y, w, 1);
  }
}

const hourNow = () => {
  const d = new Date();
  return d.getHours() + d.getMinutes() / 60 + d.getSeconds() / 3600;
};

/** The Today header: a skyline in text that follows the time of day. Decoration only. */
export function SkyArt() {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const cv = canvas.current;
    if (!cv) return;
    const out = cv.getContext("2d");
    const scene = document.createElement("canvas");
    scene.width = COLS;
    scene.height = ROWS;
    const g = scene.getContext("2d", { willReadFrequently: true });
    if (!out || !g) return;
    const CW = 7;
    const CH = 12;
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    cv.width = COLS * CW * dpr;
    cv.height = ROWS * CH * dpr;
    out.setTransform(dpr, 0, 0, dpr, 0, 0);
    out.font = `${CH - 1}px ui-monospace, "Cascadia Mono", Menlo, Consolas, monospace`;
    out.textBaseline = "top";
    const frame = (t: number) => {
      paint(g, t, hourNow());
      const px = g.getImageData(0, 0, COLS, ROWS).data;
      for (let y = 0; y < ROWS; y++)
        for (let x = 0; x < COLS; x++) {
          const i = (y * COLS + x) * 4;
          const r = px[i];
          const gr = px[i + 1];
          const b = px[i + 2];
          const lum = (0.3 * r + 0.59 * gr + 0.11 * b) / 255;
          // Dither plus a slow drifting noise so flat colour still flows.
          const noise = Math.sin(x * 0.21 + t * 0.9 + Math.sin(y * 0.6 + t * 0.4) * 2) * 0.05;
          const v = lum * 0.95 + noise + (BAYER[(y % 4) * 4 + (x % 4)] / 16 - 0.5) * 0.06;
          const ch = RAMP[Math.max(0, Math.min(RAMP.length - 1, Math.round(v * (RAMP.length - 1))))];
          out.fillStyle = `rgb(${(r * 0.48) | 0},${(gr * 0.48) | 0},${(b * 0.48) | 0})`;
          out.fillRect(x * CW, y * CH, CW, CH);
          if (ch !== " ") {
            out.fillStyle = `rgb(${Math.min(255, r * 1.3 + 45) | 0},${Math.min(255, gr * 1.3 + 45) | 0},${Math.min(255, b * 1.3 + 45) | 0})`;
            out.fillText(ch, x * CW, y * CH);
          }
        }
    };
    frame(0);
    if (window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) return;
    const start = Date.now();
    const id = setInterval(() => frame((Date.now() - start) / 1000), 90);
    return () => clearInterval(id);
  }, []);
  return <canvas ref={canvas} aria-hidden="true" className="mb-3 block h-auto w-full select-none rounded-xl" style={{ aspectRatio: `${COLS * 7} / ${ROWS * 12}` }} />;
}
