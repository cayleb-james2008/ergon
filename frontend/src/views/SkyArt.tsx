import { useEffect, useMemo, useState } from "react";

const H = 14;

// Cheap seeded noise: the same city every time, new light every few seconds.
const hash = (a: number, b = 0, c = 0) => {
  const s = Math.sin(a * 127.1 + b * 311.7 + c * 74.7) * 43758.5453;
  return s - Math.floor(s);
};

/** Two rows of buildings: heights for the far and near skyline, each column's roof and window rows. */
function skyline(W: number) {
  const row = (min: number, max: number, seed: number) => {
    const out: number[] = [];
    for (let x = 0; x < W; ) {
      const w = 3 + Math.floor(hash(x, seed) * 5);
      const h = min + Math.floor(hash(x, seed, 9) * (max - min + 1));
      for (let i = 0; i < w && x < W; i++, x++) out.push(h);
    }
    return out;
  };
  return { far: row(5, 10, 1), near: row(3, 8, 2) };
}

/** The scene at a given moment: sky and weather, the city, and the lit windows, as three layers of text. */
export function scene(t: number, hour: number, W: number) {
  const { far, near } = skyline(W);
  const day = hour >= 6 && hour < 18;
  const glow = Math.max(0, 1 - Math.min(Math.abs(hour - 6), Math.abs(hour - 18)) / 1.5);
  // The sun crosses from left to right between 6 and 18, the moon between 18 and 6.
  const frac = (((hour - 6 + 24) % 24) % 12) / 12;
  const bx = frac * (W - 1);
  const by = H - 4 - Math.sin(Math.PI * frac) * (H - 6);
  const sky: string[] = [];
  const city: string[] = [];
  const lights: string[] = [];
  for (let y = 0; y < H; y++) {
    let s = "";
    let c = "";
    let l = "";
    for (let x = 0; x < W; x++) {
      const fromBottom = H - 1 - y;
      let ch = " ";
      // Stars, twinkling.
      if (!day && hash(x, y) > 0.965) ch = Math.sin(t * 1.7 + hash(x, y, 3) * 40) > 0 ? "*" : ".";
      // Clouds drift with the wind; by day they are bright, at night thin.
      const n = Math.sin(x * 0.17 + t * 0.35 + y * 1.9) + Math.sin(x * 0.06 - t * 0.2 + y * 0.8) + Math.sin(x * 0.31 + t * 0.5 - y);
      if (y < H * 0.55 && n > (day ? 1.35 : 1.9)) ch = n > 2.2 ? "%" : n > 1.7 ? "o" : "~";
      // Dawn and dusk paint the horizon.
      if (glow > 0 && fromBottom < 3 + glow * 3 && ch === " ") ch = (x + y + Math.floor(t * 2)) % 3 === 0 ? "=" : "-";
      // Sun or moon, with a soft edge.
      const d = Math.hypot((x - bx) / 2, y - by);
      if (d < 1.7) ch = day ? "@" : "O";
      else if (d < 2.5) ch = day ? "." : "o";
      s += ch;
      // City: the far row is faint, the near row solid, windows are holes the light layer fills.
      const nearTop = H - near[x];
      const farTop = H - far[x];
      let cc = " ";
      let ll = " ";
      if (y >= farTop) cc = y === farTop ? "_" : ":";
      if (y >= nearTop) {
        cc = y === nearTop ? "▄" : "█";
        if (y > nearTop && y < H - 1 && x % 2 === 1 && (y + x) % 2 === 0) {
          cc = " ";
          if (!day && hash(x, y, Math.floor(t / 5)) > 0.45) ll = "▪";
        }
      }
      c += cc;
      l += ll;
    }
    sky.push(s);
    city.push(c);
    lights.push(l);
  }
  return { sky: sky.join("\n"), city: city.join("\n"), lights: lights.join("\n") };
}

const hourNow = () => {
  const d = new Date();
  return d.getHours() + d.getMinutes() / 60;
};

/** A small city skyline header: the sun or moon crosses, clouds and stars move, windows light up at night. Decoration only. */
export function SkyArt() {
  const [t, setT] = useState(0);
  const [hour, setHour] = useState(hourNow);
  const W = useMemo(() => (window.innerWidth < 640 ? 62 : 112), []);
  useEffect(() => {
    if (window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) return;
    const start = Date.now();
    const id = setInterval(() => {
      setT((Date.now() - start) / 1000);
      setHour(hourNow());
    }, 150);
    return () => clearInterval(id);
  }, []);
  const s = useMemo(() => scene(t, hour, W), [t, hour, W]);
  const layer = "absolute inset-0 m-0 whitespace-pre font-mono";
  return (
    <div aria-hidden="true" className="relative mb-3 h-[140px] w-full select-none overflow-hidden text-[9px] leading-[10px] sm:h-[168px] sm:text-[11px] sm:leading-[12px]">
      <pre className={`${layer} text-ink-3`}>{s.sky}</pre>
      <pre className={`${layer} text-ink-2`}>{s.city}</pre>
      <pre className={`${layer} text-[#b7791f] dark:text-[#f2c14e]`}>{s.lights}</pre>
    </div>
  );
}
