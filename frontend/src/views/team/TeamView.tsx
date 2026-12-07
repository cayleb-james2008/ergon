// Ergon's Fleet: the team view ported from Cayleb's Fleet (roster, message the team, updates feed,
// communication map with replay), tuned to Ergon's look and plain words.
import { ChevronDown, ChevronUp, Network, Newspaper, Search, Send, Users } from "lucide-react";
import { useMemo, useState, type FormEvent } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { InputGroup, InputGroupAddon, InputGroupInput } from "@/components/ui/input-group";
import { Empty, SectionTitle } from "@/parts";
import { cn } from "@/lib/utils";
import type { SwarmBoardMessage, SwarmMember } from "@/lib/v050";
import { HelperAvatar } from "./HelperAvatar";
import { cleanUpdate, describeWork, isKeyUpdate, timeAgo } from "./humanize";
import { inferRole, ROLE_META, ROLE_ORDER } from "./roles";

type Props = {
  swarmId: string;
  members: SwarmMember[];
  board: SwarmBoardMessage[];
  onPost: (swarmId: string, text: string) => Promise<void>;
};

function Say({ placeholder, label, onSend }: { placeholder: string; label: string; onSend: (text: string) => Promise<void> }) {
  const [text, setText] = useState("");
  const [sending, setSending] = useState(false);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const clean = text.trim();
    if (!clean || sending) return;
    setSending(true);
    await onSend(clean);
    setText("");
    setSending(false);
  };
  return (
    <form onSubmit={(e) => void submit(e)} className="flex min-w-0 items-center gap-2">
      <Input value={text} onChange={(e) => setText(e.target.value)} aria-label={label} placeholder={placeholder} disabled={sending} className="min-w-0 flex-1" />
      <Button type="submit" size="sm" loading={sending} disabled={!text.trim()}>
        <Send className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
        Send
      </Button>
    </form>
  );
}

function HelperRow({ m, updates, swarmId, onPost }: { m: SwarmMember; updates: string[]; swarmId: string; onPost: Props["onPost"] }) {
  const [open, setOpen] = useState(false);
  const working = m.state === "working";
  const role = ROLE_META[inferRole(m.name, m.role)];
  return (
    <li>
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
        className="flex w-full items-center gap-3 px-4 py-3.5 text-left transition-colors hover:bg-board focus-visible:outline-2 focus-visible:outline-ring"
      >
        <HelperAvatar name={m.name} role={m.role} size={32} working={working} />
        <span className="min-w-0 flex-1">
          <span className="flex flex-wrap items-center gap-2">
            <span className="truncate text-base font-medium text-ink">{m.name}</span>
            <span className="text-[13px] text-ink-2">{role.label}</span>
          </span>
          <span className="block truncate text-[15px] text-ink-2">{describeWork(m)}</span>
        </span>
        {open ? <ChevronUp className="size-4 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" /> : <ChevronDown className="size-4 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />}
      </button>
      {open && (
        <div className="flex flex-col gap-3 border-t border-hairline bg-board px-4 py-3.5">
          {updates.length > 0 ? (
            <ul className="flex flex-col gap-2">
              {updates.map((u, i) => (
                <li key={i} className="line-clamp-3 text-[15px] leading-snug text-ink">{u}</li>
              ))}
            </ul>
          ) : (
            <p className="text-[15px] text-ink-2">Nothing posted yet.</p>
          )}
          <Say label={`Message ${m.name}`} placeholder={`Message ${m.name}…`} onSend={(t) => onPost(swarmId, `@${m.name} ${t}`)} />
        </div>
      )}
    </li>
  );
}

function CommunicationMap({ squad, board }: { squad: SwarmMember[]; board: SwarmBoardMessage[] }) {
  const [open, setOpen] = useState(false);
  const [replay, setReplay] = useState<number | null>(null);
  const messages = useMemo(() => board.filter((m) => m.seq > 0), [board]);
  const maxSeq = messages.at(-1)?.seq ?? 0;
  const upTo = replay ?? maxSeq;

  const layout = useMemo(() => {
    const nodes = squad.slice(0, 12);
    const cx = 180;
    const cy = 96;
    const lead = nodes[0] && inferRole(nodes[0].name, nodes[0].role) === "lead";
    const ring = Math.max(1, nodes.length - (lead ? 1 : 0));
    const at = new Map<string, { x: number; y: number }>();
    nodes.forEach((m, i) => {
      if (i === 0 && lead) return void at.set(m.name, { x: cx, y: cy });
      const a = -Math.PI / 2 + ((lead ? i - 1 : i) * 2 * Math.PI) / ring;
      at.set(m.name, { x: Math.round(cx + Math.cos(a) * 110), y: Math.round(cy + Math.sin(a) * 66) });
    });
    const edges = new Map<string, { from: string; to: string; count: number }>();
    for (const m of messages) {
      if (m.seq > upTo || !at.has(m.agent)) continue;
      for (const to of at.keys()) {
        if (to === m.agent || !(m.text.includes(`@${to}`) || m.text.includes("@all"))) continue;
        const k = `${m.agent}>${to}`;
        edges.set(k, { from: m.agent, to, count: (edges.get(k)?.count ?? 0) + 1 });
      }
    }
    return { nodes: nodes.map((m) => ({ m, ...at.get(m.name)! })), edges: [...edges.values()].map((e) => ({ ...e, a: at.get(e.from)!, b: at.get(e.to)! })), };
  }, [squad, messages, upTo]);

  if (layout.nodes.length < 2) return null;
  return (
    <section className="overflow-hidden rounded-card border border-hairline bg-surface shadow-card">
      <button type="button" aria-expanded={open} onClick={() => setOpen((v) => !v)} className="flex w-full items-center gap-2 px-4 py-3 text-left transition-colors hover:bg-board focus-visible:outline-2 focus-visible:outline-ring">
        <Network className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />
        <h2 className="text-base font-medium text-ink">Who talks to whom</h2>
        <span className="ml-auto text-[13px] text-ink-2 tabular-nums">{layout.edges.length} links</span>
        {open ? <ChevronUp className="size-4 text-icon" strokeWidth={1.75} aria-hidden="true" /> : <ChevronDown className="size-4 text-icon" strokeWidth={1.75} aria-hidden="true" />}
      </button>
      {open && (
        <div className="flex flex-col gap-3 border-t border-hairline p-4">
          <svg viewBox="0 0 360 192" role="img" aria-label="Which helpers wrote to which" className="w-full rounded-md border border-hairline bg-board">
            {layout.edges.map((e) => (
              <line key={`${e.from}>${e.to}`} x1={e.a.x} y1={e.a.y} x2={e.b.x} y2={e.b.y} stroke="currentColor" strokeOpacity={Math.min(0.85, 0.25 + e.count * 0.12)} strokeWidth={Math.min(3, 1 + e.count * 0.35)} className="text-blue" />
            ))}
            {layout.nodes.map(({ m, x, y }) => (
              <g key={m.name} transform={`translate(${x},${y})`}>
                <circle r={14} className={cn("fill-surface", m.state === "working" ? "stroke-blue" : "stroke-hairline")} strokeWidth={m.state === "working" ? 2 : 1.25} />
                <text y={26} textAnchor="middle" className="fill-ink text-[10px] font-medium">{m.name.slice(0, 14)}</text>
              </g>
            ))}
          </svg>
          {maxSeq > 1 && (
            <label className="flex flex-col gap-1 text-[13px] text-ink-2">
              <span className="flex justify-between"><span>Replay</span><span className="tabular-nums">{replay === null ? "Live" : `Message ${upTo} of ${maxSeq}`}</span></span>
              <input type="range" min={1} max={maxSeq} value={upTo} onChange={(e) => setReplay(Number(e.target.value) >= maxSeq ? null : Number(e.target.value))} />
            </label>
          )}
        </div>
      )}
    </section>
  );
}

export function TeamView({ swarmId, members, board, onPost }: Props) {
  const [query, setQuery] = useState("");
  const [keyOnly, setKeyOnly] = useState(true);
  const [expanded, setExpanded] = useState<Record<number, boolean>>({});

  const squad = useMemo(
    () =>
      members
        .filter((m) => m.state !== "killed")
        .sort((a, b) => Number(b.state === "working") - Number(a.state === "working") || ROLE_ORDER.indexOf(inferRole(a.name, a.role)) - ROLE_ORDER.indexOf(inferRole(b.name, b.role)) || a.name.localeCompare(b.name)),
    [members]
  );
  const feed = useMemo(() => {
    const q = query.trim().toLowerCase();
    return board
      .filter((m) => m.kind !== "control" && m.seq > 0)
      .map((m) => ({ m, text: cleanUpdate(m.text) }))
      .filter(({ m, text }) => text && (!keyOnly || isKeyUpdate(m)) && (!q || `${m.agent} ${text}`.toLowerCase().includes(q)))
      .reverse()
      .slice(0, 25);
  }, [board, keyOnly, query]);
  const roleOf = (name: string) => members.find((m) => m.name === name)?.role;
  const lastUpdates = (name: string) => board.filter((m) => m.agent === name).slice(-3).reverse().map((m) => cleanUpdate(m.text)).filter(Boolean);

  return (
    <div className="flex flex-col gap-8" data-testid="team-view">
      <section className="flex flex-col gap-2.5">
        <SectionTitle icon={Users} title="Your team" count={squad.length} />
        {squad.length === 0 ? (
          <Empty icon={Users} title="No helpers yet" description="When your assistant brings in helpers for a task, they show here with what each is doing." />
        ) : (
          <ul className="divide-y divide-hairline overflow-hidden rounded-card border border-hairline bg-surface shadow-card">
            {squad.map((m) => <HelperRow key={m.name} m={m} updates={lastUpdates(m.name)} swarmId={swarmId} onPost={onPost} />)}
          </ul>
        )}
        {squad.length > 0 && <Say label="Message your team" placeholder="Steer the team, or give feedback…" onSend={(t) => onPost(swarmId, `@all ${t}`)} />}
      </section>

      <section className="flex flex-col gap-2.5">
        <SectionTitle icon={Newspaper} title="Updates" />
        <div className="flex items-center gap-2">
          <InputGroup className="min-w-0 flex-1">
            <InputGroupAddon align="inline-start"><Search className="size-4 text-icon" strokeWidth={1.75} aria-hidden="true" /></InputGroupAddon>
            <InputGroupInput type="search" value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search updates…" aria-label="Search updates" />
          </InputGroup>
          <div role="group" aria-label="Which updates" className="inline-flex shrink-0 rounded-md border border-hairline bg-track p-0.5">
            {([["Key", true], ["All", false]] as const).map(([label, v]) => (
              <button key={label} type="button" aria-pressed={keyOnly === v} onClick={() => setKeyOnly(v)} className={cn("rounded-[5px] px-2.5 py-1 text-[13px] font-medium transition-colors", keyOnly === v ? "bg-surface text-ink shadow-raised" : "text-ink-2 hover:text-ink")}>{label}</button>
            ))}
          </div>
        </div>
        {feed.length === 0 ? (
          <Empty icon={Newspaper} title={query ? "No updates match" : "No updates yet"} description="Results and questions from your helpers show here as they come in." />
        ) : (
          <ul className="divide-y divide-hairline overflow-hidden rounded-card border border-hairline bg-surface shadow-card">
            {feed.map(({ m, text }) => {
              const long = text.length > 220 && !expanded[m.seq];
              return (
                <li key={m.seq} className="flex gap-3 px-4 py-3.5">
                  <HelperAvatar name={m.agent} role={roleOf(m.agent)} size={28} />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-baseline justify-between gap-2">
                      <span className="truncate text-[15px] font-medium text-ink">{m.agent}</span>
                      <span className="shrink-0 text-[13px] text-ink-2 tabular-nums">{timeAgo(m.ts_ms)}</span>
                    </div>
                    <p className="whitespace-pre-wrap break-words text-[15px] leading-snug text-ink [overflow-wrap:anywhere]">{long ? `${text.slice(0, 217).trimEnd()}…` : text}</p>
                    {text.length > 220 && (
                      <button type="button" onClick={() => setExpanded((p) => ({ ...p, [m.seq]: !p[m.seq] }))} className="mt-1 text-[13px] font-medium text-blue hover:underline">
                        {long ? "Show all" : "Show less"}
                      </button>
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      <CommunicationMap squad={squad} board={board} />
    </div>
  );
}

