import { useCallback, useEffect, useState } from "react";

/** Something a person keeps one click away in the sidebar: a company app, a shared tool or a company file. */
export type Pin = { kind: "app" | "tool" | "file"; id: string; name: string; url?: string; path?: string; ext?: string };

const KEY = (user: string) => `ergon.pins.${user || "local"}`;
const CHANGED = "ergon:pins";
// shortcut: pins live in this browser per signed-in person, not on the server; move them there if people need the same pins on every device.

function read(user: string): Pin[] {
  try {
    const v = JSON.parse(localStorage.getItem(KEY(user)) ?? "[]");
    return Array.isArray(v) ? v.filter((p) => p && typeof p.id === "string" && typeof p.name === "string") : [];
  } catch {
    return [];
  }
}

export function usePins(user: string | undefined) {
  const id = user ?? "";
  const [pins, setPins] = useState<Pin[]>(() => read(id));
  useEffect(() => {
    const sync = () => setPins(read(id));
    sync();
    window.addEventListener(CHANGED, sync);
    window.addEventListener("storage", sync);
    return () => {
      window.removeEventListener(CHANGED, sync);
      window.removeEventListener("storage", sync);
    };
  }, [id]);
  const same = (a: Pin, b: Pin) => a.kind === b.kind && a.id === b.id;
  const isPinned = useCallback((p: Pin) => pins.some((x) => same(x, p)), [pins]);
  const toggle = useCallback((p: Pin) => {
    const cur = read(id);
    const next = cur.some((x) => same(x, p)) ? cur.filter((x) => !same(x, p)) : [...cur, p];
    localStorage.setItem(KEY(id), JSON.stringify(next));
    window.dispatchEvent(new Event(CHANGED));
  }, [id]);
  return { pins, isPinned, toggle };
}

/** A pinned app opens in the Library; the Library may not be on screen yet, so the request waits for it. */
let waiting: Pin | null = null;
export const requestOpenApp = (p: Pin) => { waiting = p; window.dispatchEvent(new Event("ergon:open-app")); };
export const takeOpenApp = () => { const p = waiting; waiting = null; return p; };
