import { call } from "@/lib/api";
import type { UiCard } from "@/lib/v050";

/** What a person may do in a space: look, suggest, or work. */
export type SpaceRole = "view" | "comment" | "drive";

export type SpaceRow = {
  id: string;
  title: string;
  host: string;
  host_name: string;
  you_can: SpaceRole;
  people: number;
  here: string[];
  working: string[];
  created_ms: number;
  /** Set when the folder lives on the sharer's own computer. */
  computer?: { name: string; online: boolean } | null;
};

/** What a working agent is doing this moment: the tool, and the file it names. */
export type Step = { tool: string; path: string; since: number };
/** What an agent is on right now (`done`: that step is over and it is thinking), and the file steps just before it. */
export type Doing = { task: string; tool: string | null; path: string | null; since: number | null; done?: boolean; earlier?: Step[] };
export type SpaceMember = { person: string; name: string; role: SpaceRole; host: boolean; here: boolean; working: boolean; doing?: Doing | null };

export type SpaceMessage = {
  id: string;
  role: string;
  content: string;
  by?: string | null;
  ts_ms?: number;
  ui_cards?: UiCard[];
};

export type SpaceChange = {
  id: string;
  ts: number;
  by: string | null;
  name: string;
  batch: string;
  op: "create" | "edit" | "delete" | "revert";
  path: string;
  undone_by?: string;
  kept?: boolean;
};

export type HeldVersion = { id: string; ts: number; path: string; by: string; mine_text?: string | null; theirs_text?: string | null; changed_since?: boolean };

export type SpaceState = {
  space: { id: string; title: string; host: string; host_name: string; folder: string; you: string; you_can: SpaceRole; you_host: boolean; link?: { role: SpaceRole; path?: string } | null; computer?: { name: string; online: boolean; synced_ms: number; path?: string; folder?: string | null; left_out?: string[] } | null };
  members: SpaceMember[];
  messages: SpaceMessage[];
  changes: SpaceChange[];
  conflicts: HeldVersion[];
  files: { path: string; size: number; mtime_ms: number }[];
  now_ms?: number;
};

export type AuditLine = { ts: number; by: string; name: string; action: string; detail: string };

/** Calls `fn` soon after the server says something changed in this space (any space when no id is given). */
export function onSpaceChanged(spaceId: string | null, fn: () => void): () => void {
  let timer = 0;
  const heard = (e: Event) => {
    const d = (e as CustomEvent<{ space?: string }>).detail;
    if (spaceId && d?.space !== spaceId) return;
    if (!timer) timer = window.setTimeout(() => { timer = 0; fn(); }, 120);
  };
  window.addEventListener("ergon:space-changed", heard);
  return () => { window.clearTimeout(timer); window.removeEventListener("ergon:space-changed", heard); };
}

export const ROLE_WORDS: Record<SpaceRole, { label: string; hint: string }> = {
  view: { label: "Look", hint: "Can read everything and watch." },
  comment: { label: "Suggest", hint: "Their agent proposes changes; you accept." },
  drive: { label: "Edit", hint: "Their agent changes the files." },
};

/** One entry point for every action, the same one the agent uses. */
export const spaceAct = <T = Record<string, unknown>>(body: Record<string, unknown>) => call<T>("/api/spaces/act", { method: "POST", body });
export const listSpaces = () => call<{ spaces: SpaceRow[] }>("/api/spaces");
export const getSpace = (id: string) => call<SpaceState>(`/api/spaces/${id}`);
export const spaceAudit = (id: string) => call<{ audit: AuditLine[] }>(`/api/spaces/${id}/audit`);
/** The folders inside one folder of your own computer (your home to begin with). */
export type ComputerFolders = { computer: string; path: string; parent: string | null; dirs: string[]; wide: string | null };
export const computerFolders = (path = "") => call<ComputerFolders>(`/api/spaces/computer?path=${encodeURIComponent(path)}`);
export const coworkers = () => call<{ people: { id: string; name: string }[] }>("/api/spaces/people");
export const sendToSpace = (id: string, message: string, mode: "ask" | "suggest" | "note") =>
  call<{ ok: boolean }>(`/api/spaces/${id}/send`, { method: "POST", body: { message, mode } });

/** A link someone opens to join: `#space=<id>&t=<token>`. */
export function joinFromHash(hash: string): { space: string; token?: string } | null {
  const q = new URLSearchParams(hash.replace(/^#/, ""));
  const space = q.get("space");
  return space ? { space, token: q.get("t") ?? undefined } : null;
}

export const fullLink = (path: string) => `${window.location.origin}/${path}`;

/** A name inside a sentence: on a box with one person that person is called "You", which reads "you" mid-sentence. */
export const said = (name: string) => (name === "You" ? "you" : name);

export function ago(ms: number | undefined): string {
  if (!ms) return "";
  const s = Math.max(0, Math.round((Date.now() - ms) / 1000));
  if (s < 45) return "just now";
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  return `${Math.round(s / 86400)} d ago`;
}
