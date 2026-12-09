import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ArrowLeft, Building2, Brain as BrainIcon, Maximize2, Minus, Pencil, Plus, Trash2 } from "lucide-react";
import useMeasure from "react-use-measure";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { SegmentedControl, SegmentedControlItem } from "@/components/ui/segmented-control";
import { Spinner } from "@/components/ui/spinner";
import { Textarea } from "@/components/ui/textarea";
import { Empty } from "@/parts";
import { call } from "@/lib/api";
import { CATEGORIES, LINKS, kindWord, loadAgent, loadCompany, matches, type Brain, type GNode, type Mode } from "@/lib/brain";
import { cn } from "@/lib/utils";

const field = "focus-ring w-full rounded-md border border-hairline bg-surface px-2.5 py-1.5 text-sm text-ink";
const colorOf = (b: Brain, n: GNode) => b.kinds.find((k) => k.id === n.kind)?.color ?? "var(--icon)";

const dimOf = (brain: Brain, lit: Set<string> | null, sel: string | null) => {
  const near = new Set(sel ? [sel, ...(brain.adj.get(sel) ?? []).flatMap((l) => [l.a, l.b])] : []);
  return (id: string) => (lit ? (lit.has(id) ? 1 : 0.14) : sel ? (near.has(id) ? 1 : 0.3) : 1);
};

/** The dots and lines. Memoised so dragging the map does not redraw every one of them; the lines of one kind are one path. */
const Scene = memo(function Scene({ brain, visible, lit, sel, onSel }: { brain: Brain; visible: Set<string>; lit: Set<string> | null; sel: string | null; onSel: (id: string) => void }) {
  const dim = useMemo(() => dimOf(brain, lit, sel), [brain, lit, sel]);
  const paths = useMemo(() => {
    const d = new globalThis.Map<string, string>();
    for (const l of brain.links) {
      if (!visible.has(l.a) || !visible.has(l.b)) continue;
      const on = lit ? lit.has(l.a) && lit.has(l.b) : sel ? l.a === sel || l.b === sel : true;
      const a = brain.byId.get(l.a)!;
      const b = brain.byId.get(l.b)!;
      const key = `${l.kind}:${on && (lit || sel) ? "hot" : on ? "calm" : "off"}`;
      d.set(key, `${d.get(key) ?? ""}M${a.x?.toFixed(1)} ${a.y?.toFixed(1)}L${b.x?.toFixed(1)} ${b.y?.toFixed(1)}`);
    }
    return [...d];
  }, [brain, visible, lit, sel]);
  return (
    <>
      {paths.map(([key, d]) => {
        const [kind, state] = key.split(":") as [keyof typeof LINKS, string];
        return <path key={key} d={d} fill="none" stroke={LINKS[kind].color} strokeDasharray={LINKS[kind].dash} strokeWidth={1.4} opacity={state === "hot" ? 0.85 : state === "calm" ? LINKS[kind].show : 0.06} />;
      })}
      {brain.nodes.map((n) => {
        if (!visible.has(n.id)) return null;
        const c = colorOf(brain, n);
        return (
          <g key={n.id} data-node={n.id} transform={`translate(${n.x} ${n.y})`} className="cursor-pointer" onClick={() => onSel(n.id)}>
            <circle r={n.r + 6} fill="transparent" />
            <circle r={n.r} fill={n.thing ? "var(--surface)" : c} fillOpacity={n.old ? 0.3 : 1} stroke={n.flag ? "var(--pill-warn-fg)" : c} strokeWidth={n.flag ? 3.5 : n.thing ? 2 : 1.5} strokeDasharray={n.old ? "3 2" : undefined} opacity={dim(n.id) * (0.6 + 0.4 * Math.min(1, n.deg / 6))} />
            {n.id === sel && <circle r={n.r + 4} fill="none" stroke="var(--ink)" strokeWidth={2} />}
          </g>
        );
      })}
    </>
  );
});

/** Names sit outside the zoomed layer so they stay a true 13px at any zoom. Long memory text stays in the list and details. */
function Labels({ brain, visible, lit, sel, view }: { brain: Brain; visible: Set<string>; lit: Set<string> | null; sel: string | null; view: { k: number; x: number; y: number } }) {
  const dim = dimOf(brain, lit, sel);
  return (
    <>
      {brain.nodes.filter((n) => visible.has(n.id) && (n.id === sel || (n.thing && (n.deg >= 2 || view.k >= 1.1)))).map((n) => (
        <text key={n.id} x={view.x + view.k * (n.x ?? 0)} y={view.y + view.k * ((n.y ?? 0) + n.r) + 15} textAnchor="middle" fontSize={13} fill="var(--ink)" stroke="var(--surface)" strokeWidth={3} paintOrder="stroke" opacity={dim(n.id)} className="pointer-events-none select-none">
          {n.label.length > 34 ? `${n.label.slice(0, 33)}…` : n.label}
        </text>
      ))}
    </>
  );
}

function Map({ brain, visible, lit, sel, onSel }: { brain: Brain; visible: Set<string>; lit: Set<string> | null; sel: string | null; onSel: (id: string | null) => void }) {
  const [box, size] = useMeasure({ offsetSize: true });
  const svg = useRef<SVGSVGElement>(null);
  const drag = useRef<{ x: number; y: number; vx: number; vy: number; moved: boolean } | null>(null);
  const [view, setView] = useState({ k: 1, x: 0, y: 0 });

  const fit = useCallback(() => {
    const ns = brain.nodes.filter((n) => visible.has(n.id));
    if (!ns.length || !size.width) return;
    const [x0, x1] = [Math.min(...ns.map((n) => (n.x ?? 0) - n.r)), Math.max(...ns.map((n) => (n.x ?? 0) + n.r))];
    const [y0, y1] = [Math.min(...ns.map((n) => (n.y ?? 0) - n.r)), Math.max(...ns.map((n) => (n.y ?? 0) + n.r))];
    const k = Math.min(size.width / (x1 - x0 + 90), size.height / (y1 - y0 + 90), 2.2);
    setView({ k, x: size.width / 2 - (k * (x0 + x1)) / 2, y: size.height / 2 - (k * (y0 + y1)) / 2 });
    // The map re-fits when the data or the window changes, not each time a filter is toggled.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [brain, size.width, size.height]);
  useEffect(fit, [fit]);

  const zoom = useCallback((px: number, py: number, f: number) => setView((v) => {
    const k = Math.min(6, Math.max(0.2, v.k * f));
    return { k, x: px - ((px - v.x) * k) / v.k, y: py - ((py - v.y) * k) / v.k };
  }), []);
  useEffect(() => {
    const el = svg.current;
    if (!el) return;
    const wheel = (e: WheelEvent) => {
      e.preventDefault();
      const r = el.getBoundingClientRect();
      zoom(e.clientX - r.left, e.clientY - r.top, Math.exp(-e.deltaY * 0.0015));
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  }, [zoom]);

  const tool = "tactile-control grid size-9 place-items-center rounded-lg border border-hairline bg-surface text-ink-2 hover:bg-board hover:text-ink focus-visible:outline-2 focus-visible:outline-ring";
  return (
    <div ref={box} data-vaul-no-drag className="relative h-full min-h-64 overflow-hidden rounded-xl border border-hairline bg-board">
      <svg
        ref={svg}
        width={size.width}
        height={size.height}
        role="img"
        aria-label="Map of the memories. The list beside it holds the same things."
        data-testid="brain-map"
        className="touch-none select-none"
        onPointerDown={(e) => { if (e.button === 0) drag.current = { x: e.clientX, y: e.clientY, vx: view.x, vy: view.y, moved: false }; }}
        onPointerMove={(e) => {
          const d = drag.current;
          if (!d) return;
          const [dx, dy] = [e.clientX - d.x, e.clientY - d.y];
          if (!d.moved && Math.hypot(dx, dy) < 4) return;
          if (!d.moved) e.currentTarget.setPointerCapture(e.pointerId);
          d.moved = true;
          setView((v) => ({ ...v, x: d.vx + dx, y: d.vy + dy }));
        }}
        onPointerUp={(e) => {
          const d = drag.current;
          drag.current = null;
          if (d && !d.moved && e.target === e.currentTarget) onSel(null);
        }}
      >
        <g transform={`translate(${view.x} ${view.y}) scale(${view.k})`}>
          <Scene brain={brain} visible={visible} lit={lit} sel={sel} onSel={onSel} />
        </g>
        <Labels brain={brain} visible={visible} lit={lit} sel={sel} view={view} />
      </svg>
      <div className="absolute right-2 bottom-2 flex flex-col gap-1.5">
        <button type="button" aria-label="Zoom in" className={tool} onClick={() => zoom(size.width / 2, size.height / 2, 1.4)}><Plus className="size-4" strokeWidth={1.75} aria-hidden="true" /></button>
        <button type="button" aria-label="Zoom out" className={tool} onClick={() => zoom(size.width / 2, size.height / 2, 1 / 1.4)}><Minus className="size-4" strokeWidth={1.75} aria-hidden="true" /></button>
        <button type="button" aria-label="Fit the map to the window" className={tool} onClick={fit}><Maximize2 className="size-4" strokeWidth={1.75} aria-hidden="true" /></button>
      </div>
    </div>
  );
}

function Dot({ color, ring }: { color: string; ring?: boolean }) {
  return (
    <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true" className="shrink-0">
      <circle cx="5" cy="5" r="3.5" fill={ring ? "none" : color} stroke={color} strokeWidth="2" />
    </svg>
  );
}

/** One list for what is on the map: the matches while searching, otherwise everything, newest first. */
function Rows({ brain, nodes, onSel }: { brain: Brain; nodes: GNode[]; onSel: (id: string) => void }) {
  return (
    <ul className="divide-y divide-hairline" data-testid="brain-list">
      {nodes.slice(0, 80).map((n) => (
        <li key={n.id}>
          <button type="button" data-row={n.id} onClick={() => onSel(n.id)} className="tactile-control flex w-full items-start gap-2.5 px-3 py-2.5 text-left hover:bg-board focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring">
            <span className="mt-1.5"><Dot color={colorOf(brain, n)} ring={n.thing} /></span>
            <span className="min-w-0 flex-1">
              <span className="line-clamp-2 text-sm text-ink">{n.label}</span>
              <span className="text-xs text-ink-2">{kindWord(brain, n.kind)}{n.old ? " · replaced" : ""}{n.flag ? " · waiting on an answer" : ""}</span>
            </span>
          </button>
        </li>
      ))}
      {nodes.length > 80 && <li className="px-3 py-2 text-xs text-ink-2">Showing 80 of {nodes.length}. Search to narrow it down.</li>}
    </ul>
  );
}

/** What the nightly check took out, one click behind the list, each with a way back. */
function Tidied({ brain, onChanged }: { brain: Brain; onChanged: () => Promise<void> }) {
  if (brain.mode !== "company" || !brain.canWrite || !brain.tidied.length) return null;
  const putBack = async (id: string) => {
    const r = await call(`/api/company/memory/${encodeURIComponent(id)}/restore`, { method: "POST" });
    if (!r.ok) return void toast.error(r.error || "Could not put that back.");
    toast.success("Put back.");
    await onChanged();
  };
  return (
    <details className="border-t border-hairline px-3 py-2.5" data-testid="brain-tidied">
      <summary className="cursor-pointer text-sm text-ink-2">Tidied by Ergon ({brain.tidied.length})</summary>
      <ul className="mt-2 flex flex-col gap-2.5">
        {brain.tidied.map((t) => (
          <li key={t.id} className="flex items-start gap-2">
            <span className="min-w-0 flex-1">
              <span className="line-clamp-3 text-sm text-ink">{t.content}</span>
              <span className="text-xs text-ink-2">{t.note}</span>
            </span>
            <Button size="sm" variant="outline" onClick={() => void putBack(t.id)}>Put back</Button>
          </li>
        ))}
      </ul>
    </details>
  );
}

function EntryForm({ brain, entry, onDone }: { brain: Brain; entry?: GNode["entry"]; onDone: (id?: string) => void }) {
  const [text, setText] = useState(entry?.content ?? "");
  const [category, setCategory] = useState(entry?.category ?? "fact");
  const [scope, setScope] = useState(entry?.scope ?? "company");
  const [busy, setBusy] = useState(false);
  const save = async () => {
    setBusy(true);
    const body = { content: text, category, scope };
    const r = entry
      ? await call<{ entry?: { id: string } }>(`/api/company/memory/${encodeURIComponent(entry.id)}`, { method: "PATCH", body })
      : await call<{ entry?: { id: string } }>("/api/company/memory", { method: "POST", body });
    setBusy(false);
    if (!r.ok) return void toast.error(r.error || "Could not save that.");
    toast.success(entry ? "Updated for everyone who can see it." : "Added to the company brain.");
    onDone(r.data.entry?.id);
  };
  return (
    <form className="flex flex-col gap-3 p-3" onSubmit={(e) => { e.preventDefault(); void save(); }}>
      <label className="flex flex-col gap-1 text-sm text-ink-2">
        What should the company remember?
        <Textarea value={text} onChange={(e) => setText(e.target.value)} rows={5} maxLength={2000} required autoFocus />
      </label>
      <label className="flex flex-col gap-1 text-sm text-ink-2">
        What kind of thing is it?
        <select className={field} value={category} onChange={(e) => setCategory(e.target.value)}>{CATEGORIES.map((c) => <option key={c.id} value={c.id}>{c.label}</option>)}</select>
      </label>
      <label className="flex flex-col gap-1 text-sm text-ink-2">
        Who can see it?
        <select className={field} value={scope} onChange={(e) => setScope(e.target.value)}>{brain.scopes.map((s) => <option key={s.value} value={s.value}>{s.label}</option>)}</select>
      </label>
      <div className="flex gap-2">
        <Button type="submit" size="sm" disabled={busy || !text.trim()}>{entry ? "Save" : "Add"}</Button>
        <Button type="button" size="sm" variant="outline" onClick={() => onDone()}>Cancel</Button>
      </div>
    </form>
  );
}

function Detail({ brain, n, onSel, onChanged }: { brain: Brain; n: GNode; onSel: (id: string | null) => void; onChanged: () => Promise<void> }) {
  const [edit, setEdit] = useState(false);
  const [sure, setSure] = useState(false);
  const thing = n.thing;
  const links = brain.adj.get(n.id) ?? [];
  const other = (l: (typeof links)[number]) => brain.byId.get(l.a === n.id ? l.b : l.a)!;
  const manage = brain.mode === "agent" ? !thing : Boolean(n.entry && brain.canWrite);
  const remove = async () => {
    const r = await call(brain.mode === "agent" ? `/api/memory/hindsight/${encodeURIComponent(n.id)}` : `/api/company/memory/${encodeURIComponent(n.id)}`, { method: "DELETE" });
    if (!r.ok) return void toast.error(r.error || "Could not remove that.");
    toast.success(brain.mode === "agent" ? "Your agent forgot it." : "Removed from the company brain.");
    onSel(null);
    await onChanged();
  };
  if (edit && n.entry) return <EntryForm brain={brain} entry={n.entry} onDone={() => { setEdit(false); void onChanged(); }} />;
  return (
    <div className="flex flex-col gap-3 p-3" data-testid="brain-detail">
      <Button variant="ghost" size="sm" className="-ml-2 w-fit gap-1.5 text-ink-2" onClick={() => onSel(null)}>
        <ArrowLeft className="size-4" strokeWidth={1.75} aria-hidden="true" />
        Everything
      </Button>
      <div className="flex items-center gap-2 text-xs text-ink-2"><Dot color={colorOf(brain, n)} ring={thing} />{kindWord(brain, n.kind)}</div>
      <p className={cn("break-words text-ink", thing ? "text-base font-medium" : "text-sm")}>{n.text ?? n.label}</p>
      {n.flag && n.facts[0] && <p role="status" className="rounded-lg border border-hairline bg-board p-2.5 text-sm text-ink" data-testid="brain-flag">{n.facts[0]}</p>}
      {n.facts.length > 0 && <ul className="flex flex-col gap-0.5 text-xs text-ink-2">{n.facts.slice(n.flag ? 1 : 0).map((f) => <li key={f}>{f}</li>)}</ul>}
      {manage && (sure ? (
        <div className="flex flex-col gap-2 rounded-lg border border-hairline p-2.5 text-sm text-ink">
          {brain.mode === "agent" ? "Your agent will forget this for good." : "This goes away for everyone who can see it."}
          <div className="flex gap-2">
            <Button size="sm" variant="destructive" onClick={() => void remove()}>{brain.mode === "agent" ? "Forget it" : "Remove it"}</Button>
            <Button size="sm" variant="outline" onClick={() => setSure(false)}>Keep it</Button>
          </div>
        </div>
      ) : (
        <div className="flex gap-2">
          {brain.mode === "company" && <Button size="sm" variant="outline" onClick={() => setEdit(true)}><Pencil className="size-4" strokeWidth={1.75} aria-hidden="true" />Edit</Button>}
          <Button size="sm" variant="outline" onClick={() => setSure(true)}><Trash2 className="size-4" strokeWidth={1.75} aria-hidden="true" />{brain.mode === "agent" ? "Forget this" : "Remove"}</Button>
        </div>
      ))}
      {links.length > 0 && (
        <div className="flex flex-col gap-1">
          <h3 className="text-sm font-medium text-ink">Connected to {links.length}</h3>
          <ul className="divide-y divide-hairline rounded-lg border border-hairline">
            {links.slice(0, 24).map((l, i) => {
              const o = other(l);
              return (
                <li key={i}>
                  <button type="button" onClick={() => onSel(o.id)} className="tactile-control flex w-full items-start gap-2.5 px-2.5 py-2 text-left hover:bg-board focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring">
                    <span className="mt-1.5"><Dot color={colorOf(brain, o)} ring={o.thing} /></span>
                    <span className="min-w-0 flex-1">
                      <span className="line-clamp-2 text-sm text-ink">{o.label}</span>
                      <span className="text-xs text-ink-2">{l.kind === "replaced" && l.b === n.id ? "replaced this" : LINKS[l.kind].label}</span>
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </div>
  );
}

/** The agent's memory and the company's shared memory, one click apart. */
export function BrainView({ agentName }: { agentName: string }) {
  const [mode, setMode] = useState<Mode>("agent");
  const [loaded, setLoaded] = useState<Partial<Record<Mode, Brain | string>>>({});
  const [query, setQuery] = useState("");
  const [hidden, setHidden] = useState<Set<string>>(new Set());
  const [sel, setSel] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const data = loaded[mode];
  const brain = typeof data === "object" ? data : null;

  const load = useCallback(async (m: Mode) => {
    const b = await (m === "agent" ? loadAgent() : loadCompany());
    setLoaded((p) => ({ ...p, [m]: b }));
  }, []);
  useEffect(() => {
    if (!loaded[mode]) void load(mode);
  }, [mode, loaded, load]);

  const tokens = useMemo(() => query.toLowerCase().split(/\s+/).filter(Boolean), [query]);
  const visible = useMemo(() => {
    const v = new Set<string>();
    for (const n of brain?.nodes ?? []) if (!hidden.has(n.kind)) v.add(n.id);
    // A person or topic stays only while something it is tied to is still showing.
    for (const n of brain?.nodes ?? []) if (v.has(n.id) && n.thing && n.deg > 0 && !(brain!.adj.get(n.id) ?? []).some((l) => v.has(l.a === n.id ? l.b : l.a))) v.delete(n.id);
    return v;
  }, [brain, hidden]);
  const found = useMemo(() => (tokens.length && brain ? brain.nodes.filter((n) => visible.has(n.id) && matches(n, tokens)) : null), [brain, visible, tokens]);
  const lit = useMemo(() => (found ? new Set(found.map((n) => n.id)) : null), [found]);
  // Memories first, newest first; the people and topics they mention follow.
  const list = useMemo(() => {
    const shown = found ?? (brain?.nodes ?? []).filter((n) => visible.has(n.id));
    return [...shown.filter((n) => !n.thing).reverse(), ...shown.filter((n) => n.thing)];
  }, [found, brain, visible]);
  const picked = sel ? brain?.byId.get(sel) : undefined;
  // On a phone the details sit under the map: bring them into view when something is picked.
  useEffect(() => {
    if (sel && window.innerWidth < 768) document.querySelector('[data-testid="brain-side"]')?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [sel]);

  const counts = useMemo(() => {
    const c = new globalThis.Map<string, number>();
    for (const n of brain?.nodes ?? []) c.set(n.kind, (c.get(n.kind) ?? 0) + 1);
    return c;
  }, [brain]);
  const switchTo = (m: Mode) => { setMode(m); setSel(null); setQuery(""); setHidden(new Set()); setAdding(false); };
  const empty = Boolean(brain) && (brain!.nodes.filter((n) => n.id !== "g:company").length === 0);

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        <SegmentedControl aria-label="Which brain">
          <SegmentedControlItem aria-pressed={mode === "agent"} data-pressed={mode === "agent" ? "" : undefined} onClick={() => switchTo("agent")}>
            <BrainIcon className="size-4" strokeWidth={1.75} aria-hidden="true" />{agentName === "Companion" ? "Your agent" : agentName}
          </SegmentedControlItem>
          <SegmentedControlItem aria-pressed={mode === "company"} data-pressed={mode === "company" ? "" : undefined} onClick={() => switchTo("company")}>
            <Building2 className="size-4" strokeWidth={1.75} aria-hidden="true" />Company
          </SegmentedControlItem>
        </SegmentedControl>
        {mode === "company" && brain?.canWrite && (
          <Button size="sm" variant="outline" className="ml-auto" onClick={() => { setAdding(true); setSel(null); }}>
            <Plus className="size-4" strokeWidth={1.75} aria-hidden="true" />Add to the company brain
          </Button>
        )}
      </div>
      <Input type="search" value={query} onChange={(e) => setQuery(e.target.value)} aria-label="Search the brain" placeholder={mode === "agent" ? "Search what your agent remembers" : "Search people, clients and rules"} />

      {brain && !empty && (
        <ul className="flex flex-wrap gap-1.5" aria-label="What is on the map">
          {brain.kinds.filter((k) => counts.get(k.id)).map((k) => (
            <li key={k.id}>
              <button type="button" aria-pressed={!hidden.has(k.id)} onClick={() => setHidden((h) => { const x = new Set(h); if (!x.delete(k.id)) x.add(k.id); return x; })}
                className={cn("tactile-control flex h-8 items-center gap-1.5 rounded-full border border-hairline bg-surface px-2.5 text-xs text-ink-2 hover:bg-board focus-visible:outline-2 focus-visible:outline-ring", hidden.has(k.id) && "opacity-50")}>
                <Dot color={k.color} ring={k.thing} />
                {k.label}
                <span className="tabular-nums text-ink">{counts.get(k.id)}</span>
              </button>
            </li>
          ))}
        </ul>
      )}

      {data === undefined && <div className="flex h-64 items-center justify-center gap-2 text-sm text-ink-2"><Spinner className="size-4" />Reading the brain…</div>}
      {typeof data === "string" && <p role="alert" className="rounded-lg border border-hairline p-3 text-sm text-ink">{data}</p>}
      {brain && empty && (
        <Empty
          icon={mode === "agent" ? BrainIcon : Building2}
          title={mode === "agent" ? "Nothing remembered yet" : "The company brain is empty"}
          description={mode === "agent" ? "As your agent finishes work and learns how you like things done, it shows up here as a map you can search." : "Shared facts, rules, people, clients and imported data show up here once your team starts using Ergon."}
        />
      )}
      {brain && !empty && (
        <div className="grid grid-cols-[minmax(0,1fr)] gap-3 md:h-[min(52dvh,520px)] md:grid-cols-[minmax(0,1fr)_21rem] md:grid-rows-[minmax(0,1fr)]">
          <div className="h-[46dvh] md:h-full">
            <Map brain={brain} visible={visible} lit={lit} sel={sel} onSel={setSel} />
          </div>
          <div className="min-h-0 overflow-y-auto rounded-xl border border-hairline bg-surface" data-testid="brain-side">
            {adding ? <EntryForm brain={brain} onDone={(id) => { setAdding(false); if (id) { void load(mode).then(() => setSel(id)); } }} />
              : picked ? <Detail key={picked.id} brain={brain} n={picked} onSel={setSel} onChanged={() => load(mode)} />
              : list.length === 0 ? <p className="p-3 text-sm text-ink-2">Nothing matches “{query}”.</p>
              : <><Rows brain={brain} nodes={list} onSel={setSel} /><Tidied brain={brain} onChanged={() => load(mode)} /></>}
          </div>
        </div>
      )}
    </div>
  );
}
