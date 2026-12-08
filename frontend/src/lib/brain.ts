// The brain maps: what one agent remembers, and what the whole company knows, as graphs you can search and click.
// Memories are dots, the people and things they mention are rings, and links are drawn the way Hindsight's
// graph draws them: similar wording, made around the same time, mentioned together, replaced by a newer belief.
import { agentOnly } from "@/lib/flat";
import { forceCollide, forceLink, forceManyBody, forceSimulation, forceX, forceY, type SimulationNodeDatum } from "d3-force";
import { formatDistanceToNow } from "date-fns";
import { call } from "@/lib/api";

export type Mode = "agent" | "company";
export type Kind = { id: string; label: string; color: string; thing?: boolean };
export type LinkKind = "mention" | "similar" | "time" | "replaced" | "tie";
export type CompanyEntry = { id: string; category: string; scope: string; content: string; author_person_id?: string; updated_ms?: number; source?: string; confirmed_ms?: number; trail?: string[]; flag?: string };
/** A note Ergon's nightly check took out, kept so a person can put it back. */
export type Tidied = { id: string; content: string; note: string };
export type GNode = SimulationNodeDatum & {
  id: string;
  kind: string;
  label: string;
  text?: string;
  /** Names of the things this one is tied to, so a search for "Ray" finds what mentions Ray. */
  tags: string[];
  facts: string[];
  deg: number;
  r: number;
  thing?: boolean;
  old?: boolean;
  /** A question about this note is waiting for someone. */
  flag?: boolean;
  entry?: CompanyEntry;
};
export type GLink = { a: string; b: string; kind: LinkKind; w: number };
export type Brain = {
  mode: Mode;
  kinds: Kind[];
  nodes: GNode[];
  links: GLink[];
  byId: Map<string, GNode>;
  adj: Map<string, GLink[]>;
  canWrite: boolean;
  scopes: { value: string; label: string }[];
  tidied: Tidied[];
};

export const LINKS: Record<LinkKind, { label: string; color: string; show: number; dash?: string }> = {
  mention: { label: "mentions", color: "var(--dot-amber)", show: 0.3 },
  similar: { label: "worded alike", color: "var(--blue)", show: 0.5 },
  time: { label: "around the same time", color: "var(--tag-mint-fg)", show: 0.22 },
  replaced: { label: "replaced by", color: "var(--ink-2)", show: 0.8, dash: "4 3" },
  tie: { label: "tied to", color: "var(--icon)", show: 0.45 },
};

const THING: Kind = { id: "thing", label: "People and topics", color: "var(--icon)", thing: true };
export const AGENT_KINDS: Kind[] = [
  { id: "world", label: "Facts", color: "var(--blue)" },
  { id: "experience", label: "Things done", color: "var(--pill-active-fg)" },
  { id: "opinion", label: "Beliefs", color: "var(--pill-warn-fg)" },
  { id: "mental_model", label: "Big picture", color: "var(--tag-research-fg)" },
  THING,
];
export const CATEGORIES = [
  { id: "fact", label: "Fact", color: "var(--blue)" },
  { id: "procedure", label: "How we do it", color: "var(--pill-active-fg)" },
  { id: "preference", label: "Preference", color: "var(--pill-warn-fg)" },
  { id: "policy", label: "Rule", color: "var(--tag-research-fg)" },
];
const COMPANY_KINDS: Kind[] = [
  ...CATEGORIES,
  { id: "person", label: "People", color: "var(--tag-design-fg)", thing: true },
  { id: "client", label: "Clients", color: "var(--tag-mint-fg)", thing: true },
  { id: "group", label: "Groups", color: "var(--icon)", thing: true },
  { id: "data", label: "Imported data", color: "var(--tag-dev-fg)" },
];
const HOW: Record<string, string> = { typed: ", typed in the brain", agent: ", told to their agent", app: ", saved by a connected app" };
const WHY: Record<string, string> = { copy: "Same as another note", older: "The other note was chosen over it", newer: "The other note was chosen over it", out_of_date: "Said to be out of date" };
const ROLES: Record<string, string> = { admin: "Admins", pm: "Project managers", ae: "Account execs", office: "Office", installer: "Installers", member: "Members" };

const clip = (s: string, n: number) => (s.length > n ? `${s.slice(0, n - 1).trimEnd()}…` : s);
const ago = (ms?: number) => (ms ? `${formatDistanceToNow(ms)} ago` : "");
const word = (s: string) => s.replace(/_/g, " ");

/** Every word the person typed must appear somewhere on the node or among the things it is tied to. */
export function matches(n: GNode, tokens: string[]): boolean {
  const hay = `${n.label} ${n.text ?? ""} ${n.tags.join(" ")} ${n.facts.join(" ")}`.toLowerCase();
  return tokens.every((t) => hay.includes(t));
}

function assemble(mode: Mode, kinds: Kind[], nodes: GNode[], links: GLink[], canWrite = false, scopes: Brain["scopes"] = [], tidied: Tidied[] = []): Brain {
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const kept = links.filter((l) => l.a !== l.b && byId.has(l.a) && byId.has(l.b));
  const adj = new Map<string, GLink[]>();
  for (const l of kept) for (const id of [l.a, l.b]) adj.set(id, [...(adj.get(id) ?? []), l]);
  for (const n of nodes) n.thing = Boolean(kinds.find((k) => k.id === n.kind)?.thing);
  for (const n of nodes) {
    n.deg = adj.get(n.id)?.length ?? 0;
    // Hubs read bigger, as in Hindsight's constellation.
    n.r = (n.thing ? 5 : 6) + Math.min(9, 1.5 * Math.sqrt(n.deg));
    // So a search for "Ray" finds what mentions Ray, but not whatever merely sits next to it on the map.
    n.tags = n.thing ? [] : (adj.get(n.id) ?? []).map((l) => byId.get(l.a === n.id ? l.b : l.a)).filter((o) => o?.thing).map((o) => o!.label);
  }
  // Same data, same map: d3-force starts from fixed positions and a fixed random seed.
  forceSimulation(nodes)
    .force("link", forceLink<GNode, { source: string; target: string }>(kept.map((l) => ({ source: l.a, target: l.b }))).id((n) => n.id).distance(64).strength(0.5))
    .force("charge", forceManyBody().strength(-140).distanceMax(380))
    .force("x", forceX().strength(0.05))
    .force("y", forceY().strength(0.05))
    .force("collide", forceCollide<GNode>((n) => n.r + (n.thing ? 20 : 6)))
    .stop()
    .tick(nodes.length > 400 ? 160 : 280);
  return { mode, kinds, nodes, links: kept, byId, adj, canWrite, scopes, tidied };
}

const dayText = (ms: number) => new Date(ms).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric", timeZone: "UTC" });

/** "Happened 3 Mar 2026", or the span when it ran over several days. */
function happened(start?: number | null, end?: number | null): string {
  if (!start) return "";
  const last = end && end - start > 86_400_000 ? end - 1 : start;
  return `Happened ${dayText(start)}${dayText(last) === dayText(start) ? "" : ` to ${dayText(last)}`}`;
}

type Mem = { id: string; kind: string; content: string; entities?: string[]; confidence?: number; proof_count?: number; source_session_id?: string; superseded_by?: string | null; occurred_start_ms?: number | null; occurred_end_ms?: number | null; created_ms?: number; updated_ms?: number };

/** What this person's agent remembers (its Hindsight memory bank), including beliefs it has since replaced. */
export async function loadAgent(): Promise<Brain | string> {
  const r = await call<{ items?: Mem[]; links?: { a: string; b: string; kind: string; weight: number }[] }>("/api/memory/hindsight?all=1");
  if (!r.ok) return r.error || "Could not read what your agent remembers.";
  const nodes: GNode[] = [];
  const links: GLink[] = [];
  const things = new Map<string, GNode>();
  for (const m of r.data.items ?? []) {
    nodes.push({
      id: m.id, kind: m.kind, label: clip(m.content, 70), text: m.content, tags: [], deg: 0, r: 0, old: Boolean(m.superseded_by),
      facts: [
        m.superseded_by ? "Your agent changed its mind about this." : "",
        `Sure about this: ${Math.round((m.confidence ?? 0.85) * 100)}%`,
        (m.proof_count ?? 1) > 1 ? `Seen ${m.proof_count} times` : "",
        happened(m.occurred_start_ms, m.occurred_end_ms),
        m.updated_ms ? `Learned ${ago(m.updated_ms)}` : "",
        m.source_session_id && m.source_session_id !== "main" ? "From a side job" : "",
      ].filter(Boolean),
    });
    if (m.superseded_by) links.push({ a: m.id, b: m.superseded_by, kind: "replaced", w: 1 });
    for (const e of m.entities ?? []) {
      const key = e.toLowerCase();
      if (!things.has(key)) things.set(key, { id: `e:${key}`, kind: "thing", label: e, tags: [], facts: [], deg: 0, r: 0 });
      links.push({ a: m.id, b: `e:${key}`, kind: "mention", w: 1 });
    }
  }
  for (const l of r.data.links ?? []) links.push({ a: l.a, b: l.b, kind: l.kind === "semantic" ? "similar" : "time", w: l.weight });
  return assemble("agent", AGENT_KINDS, [...nodes, ...things.values()], links);
}

type Row = Record<string, unknown>;
const rows = async (table: string, limit: number) => {
  const r = await call<{ rows?: Row[]; engagements?: Row[] }>(`/api/company/db?table=${table}&limit=${limit}`);
  return r.ok ? r.data : {};
};
const str = (v: unknown) => (typeof v === "string" ? v : "");

/** What the whole company knows: shared notes, people, clients and imported data. Not what each person asked: that stays in their own chats. */
export async function loadCompany(): Promise<Brain | string> {
  const mem = await call<{ entries?: CompanyEntry[]; can_write?: boolean; tidied?: { id: string; content: string; why: string; ms: number }[] }>("/api/company/memory");
  if (!mem.ok) return mem.error || "Could not read the company's shared memory.";
  const [people, clients, data] = await Promise.all([rows("people", 200), rows("clients", 200), rows("imports", 60)]);
  const nodes: GNode[] = [];
  const links: GLink[] = [];
  const add = (n: Pick<GNode, "id" | "kind" | "label"> & Partial<GNode>) => nodes.push({ text: undefined, tags: [], facts: [], deg: 0, r: 0, ...n });
  const tie = (a: string, b: string) => links.push({ a, b, kind: "tie", w: 1 });
  const scopes = [{ value: "company", label: "Everyone" }, ...Object.entries(ROLES).map(([k, v]) => ({ value: `role:${k}`, label: `${v} only` }))];

  add({ id: "g:company", kind: "group", label: "Whole company" });
  const groups = new Set<string>();
  for (const p of people.rows ?? []) {
    add({ id: `p:${str(p.id)}`, kind: "person", label: str(p.name) || str(p.id), facts: [ROLES[str(p.role)] ? `In ${ROLES[str(p.role)]?.toLowerCase()}` : ""].filter(Boolean) });
    if (ROLES[str(p.role)]) {
      if (!groups.has(str(p.role))) add({ id: `r:${str(p.role)}`, kind: "group", label: ROLES[str(p.role)]! });
      groups.add(str(p.role));
      tie(`p:${str(p.id)}`, `r:${str(p.role)}`);
    }
  }
  for (const c of clients.rows ?? []) {
    add({ id: `c:${str(c.id)}`, kind: "client", label: str(c.name) || str(c.id), facts: [str(c.payment_terms)].filter(Boolean) });
    scopes.push({ value: `client:${str(c.id)}`, label: `${str(c.name) || str(c.id)} only` });
  }
  for (const e of clients.engagements ?? []) {
    tie(`c:${str(e.client_id)}`, `p:${str(e.person_id)}`);
  }
  for (const e of (mem.data.entries ?? []).filter((e) => !agentOnly(e.content))) {
    const who = (people.rows ?? []).find((p) => p.id === e.author_person_id);
    const cat = CATEGORIES.find((c) => c.id === e.category);
    const audience = scopes.find((s) => s.value === e.scope)?.label ?? e.scope;
    add({
      id: e.id, kind: cat ? cat.id : "fact", label: clip(e.content, 70), text: e.content, entry: e,
      flag: Boolean(e.flag),
      facts: [
        e.flag ?? "",
        `Shared with: ${audience}`,
        who ? `Added by ${str(who.name)}${HOW[e.source ?? ""] ?? ""}` : (HOW[e.source ?? ""] ?? "").replace(/^, /, "Added "),
        e.updated_ms ? `Updated ${ago(e.updated_ms)}` : "",
        e.confirmed_ms && e.confirmed_ms > (e.updated_ms ?? 0) ? `Confirmed still right ${ago(e.confirmed_ms)}` : "",
        ...(e.trail ?? []),
      ].filter(Boolean),
    });
    const target = e.scope === "company" ? "g:company" : e.scope.startsWith("role:") ? `r:${e.scope.slice(5)}` : `c:${e.scope.slice(7)}`;
    if (target.startsWith("r:") && !groups.has(target.slice(2))) {
      add({ id: target, kind: "group", label: ROLES[target.slice(2)] ?? target.slice(2) });
      groups.add(target.slice(2));
    }
    links.push({ a: e.id, b: target, kind: "tie", w: 1 });
    if (e.author_person_id) tie(e.id, `p:${e.author_person_id}`);
  }
  for (const d of data.rows ?? []) {
    add({ id: `d:${str(d.source)}`, kind: "data", label: str(d.source), facts: [`${Number(d.rows ?? 0).toLocaleString()} rows`, typeof d.imported_ms === "number" ? `Brought in ${ago(d.imported_ms)}` : ""].filter(Boolean) });
    tie(`d:${str(d.source)}`, "g:company");
  }
  const tidied = (mem.data.tidied ?? []).slice().reverse().map((t) => ({ id: t.id, content: t.content, note: `${WHY[t.why] ?? "Taken out"}, ${ago(t.ms)}` }));
  return assemble("company", COMPANY_KINDS, nodes, links, Boolean(mem.data.can_write), scopes, tidied);
}

export const kindWord = (b: Brain, id: string) => b.kinds.find((k) => k.id === id)?.label ?? word(id);
