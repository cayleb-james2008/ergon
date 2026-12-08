import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { Activity, ArrowUp, Check, ChevronRight, Download, FileText, FolderOpen, History, Laptop, Lightbulb, Link2, MessageSquare, PanelsTopLeft, Share2, Sparkles, StickyNote, Undo2, Users, type LucideIcon } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Composer } from "@/components/Composer";
import { Prose } from "@/components/Prose";
import { UiCardRenderer } from "@/cards/UiCardRenderer";
import { Count, Empty, initialsOf, PersonAvatar, TONES } from "@/parts";
import { useMediaQuery } from "@/lib/useMediaQuery";
import { postUiCardAction, scrubUserText, type UiCard } from "@/lib/v050";
import {
  ago, coworkers, fullLink, getSpace, onSpaceChanged, ROLE_WORDS, said, sendToSpace, spaceAct, spaceAudit,
  type AuditLine, type Doing, type HeldVersion, type SpaceChange, type SpaceMember, type SpaceMessage, type SpaceRole, type SpaceState,
} from "@/lib/spaces";
import { cn } from "@/lib/utils";

type Tab = "chat" | "live" | "people" | "files" | "changes" | "activity";
const TABS: { id: Tab; label: string; Icon: LucideIcon }[] = [
  { id: "chat", label: "Chat", Icon: MessageSquare },
  { id: "live", label: "Live", Icon: PanelsTopLeft },
  { id: "changes", label: "Changes", Icon: History },
  { id: "files", label: "Files", Icon: FolderOpen },
  { id: "people", label: "People", Icon: Users },
  { id: "activity", label: "Activity", Icon: Activity },
];
const VERB = { create: "added", edit: "changed", delete: "deleted", revert: "put back" } as const;
/** What the record says for each kind of line; the rest already read as a sentence. */
const PHRASE: Record<string, string> = { joined: "joined", said: "said", shared: "shared the folder", left: "left", closed: "stopped sharing", suggested: "suggested a change", accepted: "accepted a suggestion", declined: "declined a suggestion" };
const kb = (n: number) => (n < 1024 ? `${n} B` : n < 1048576 ? `${Math.round(n / 1024)} KB` : `${(n / 1048576).toFixed(1)} MB`);

/** One shared folder: its chat, who is in, what changed, and the way to put any of it back. */
export function SpaceView({ spaceId, onGone, onShareMore }: { spaceId: string; onGone: () => void; onShareMore: () => void }) {
  const [st, setSt] = useState<SpaceState | null>(null);
  const [problem, setProblem] = useState("");
  const wide = useMediaQuery("(min-width: 1024px)");
  // Four panels (the app's sidebar, the chat, the canvas, the rest of the space) whenever the room beside the app's own sidebar
  // allows, so a laptop at 1280 gets them too, and a collapsed sidebar gives the canvas more.
  const rootRef = useRef<HTMLElement>(null);
  const [room, setRoom] = useState(0);
  const four = wide && (room ? room >= 1040 : window.innerWidth >= 1360);
  const roomy = room >= 1200;
  const [tab, setTab] = useState<Tab>("chat");
  const [pinned, setPinned] = useState("");
  // Wide: the chat beside the canvas; very wide: the canvas in the middle and the rest of the space in a panel on the right.
  const side: Tab = four ? (tab === "chat" || tab === "live" ? "changes" : tab) : wide ? (tab === "chat" ? "live" : tab) : tab;
  const busyRef = useRef(false);
  const goneRef = useRef(onGone);
  goneRef.current = onGone;

  const refresh = useCallback(async () => {
    const r = await getSpace(spaceId);
    if (r.ok) {
      setSt(r.data);
      setProblem("");
      busyRef.current = r.data.members.some((m) => m.working);
    } else if (r.status === 404) goneRef.current();
    else setProblem(r.error || "Could not reach this space.");
  }, [spaceId]);

  // The server says at once when anything here changes. The timer only covers a dropped stream and keeps "here" fresh.
  useEffect(() => {
    let stop = false;
    let timer = 0;
    setSt(null);
    const loop = async () => {
      if (!document.hidden) await refresh();
      if (!stop) timer = window.setTimeout(() => void loop(), busyRef.current ? 4000 : 12000);
    };
    void loop();
    const hear = onSpaceChanged(spaceId, () => void refresh());
    return () => { stop = true; window.clearTimeout(timer); hear(); };
  }, [refresh, spaceId]);

  const ready = st !== null;
  useEffect(() => {
    const el = rootRef.current;
    if (!el) return;
    const watch = new ResizeObserver(([e]) => setRoom(Math.round(e.contentRect.width)));
    watch.observe(el);
    setRoom(el.clientWidth);
    return () => watch.disconnect();
  }, [ready]);

  if (!st) {
    return <div className="grid min-h-0 flex-1 place-items-center text-sm text-ink-2" role="status">{problem || "Opening the space…"}</div>;
  }
  const { space, members, conflicts } = st;
  const me = space.you;
  const nameOf = (id: string | null | undefined) => (id === me ? "You" : members.find((m) => m.person === id)?.name ?? "Someone");
  const present = members.filter((m) => m.here || m.working);
  const needPick = conflicts.length;

  const canvas = <Canvas st={st} nameOf={nameOf} pinned={pinned} setPinned={setPinned} />;
  // Picking a file anywhere in the space shows it in the canvas.
  const open = (path: string) => { setPinned(path); if (!four) setTab("live"); };
  const chat = <Chat st={st} nameOf={nameOf} refresh={refresh} />;
  const panel = (
    <>
      {side === "live" && canvas}
      {side === "changes" && <Changes st={st} nameOf={nameOf} refresh={refresh} open={open} />}
      {side === "files" && <Files st={st} nameOf={nameOf} open={open} />}
      {side === "people" && <People st={st} refresh={refresh} onGone={onGone} />}
      {side === "activity" && <ActivityList spaceId={space.id} />}
    </>
  );

  return (
    <section id="space-view" ref={rootRef} aria-label={`Space: ${space.title}`} className="flex min-h-0 min-w-0 flex-1 flex-col bg-canvas">
      <header className="shrink-0 border-b border-hairline bg-surface px-3 py-3 sm:px-6">
        <div className="flex items-center justify-between gap-3">
          <div className="min-w-0">
            <h1 className="truncate text-title font-medium text-ink">{space.title}</h1>
            <p className="truncate text-sm text-ink-2">
              {space.you_host ? "Shared by you" : `Shared by ${space.host_name}`} · you can {ROLE_WORDS[space.you_can].label.toLowerCase()}
            </p>
            {space.computer && (
              <p className="flex items-center gap-1.5 truncate text-sm text-ink-2" data-testid="space-computer">
                <Laptop className="size-4 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
                <span className="truncate">Kept on {space.computer.name}{space.computer.folder ? ` · ${space.computer.folder}` : ""}</span>
                <span className={cn("size-2 shrink-0 rounded-full", space.computer.online ? "bg-dot-green" : "bg-track")} aria-hidden="true" />
                <span className="shrink-0">{space.computer.online ? "connected" : "off right now"}</span>
              </p>
            )}
          </div>
          <div className="flex shrink-0 items-center gap-3">
            <ul aria-label="Here now" className="flex items-center gap-2">
              {present.map((m, i) => (
                <li key={m.person} className="flex items-center gap-1.5 text-xs text-ink-2" title={m.working ? (m.person === me ? "Your agent is working" : `${m.name}'s agent is working`) : m.person === me ? "You are here" : `${m.name} is here`}>
                  <PersonAvatar p={{ initials: m.name === "You" ? "ME" : initialsOf(m.name), name: m.name, tone: TONES[i % TONES.length] }} size={26} />
                  <span className="hidden sm:inline">{m.working ? "working" : "here"}</span>
                </li>
              ))}
            </ul>
            <Button variant="outline" size="sm" onClick={onShareMore} aria-label="Share another folder"><Share2 className="size-4 text-icon" strokeWidth={1.75} aria-hidden="true" /><span className="hidden sm:inline">Share another</span></Button>
          </div>
        </div>
      </header>

      {space.computer && !space.computer.online && (
        <p role="status" className="shrink-0 bg-board px-6 py-2 text-sm text-ink-2">
          {space.computer.name} is off or not connected. You can read the last copy{space.computer.synced_ms ? ` (from ${ago(space.computer.synced_ms)})` : ""}, but nothing can be saved until it is back.
        </p>
      )}

      {problem && <p role="alert" className="shrink-0 bg-board px-6 py-2 text-sm text-ink-2">{problem} Showing the last view.</p>}

      <div role="tablist" aria-label="Space" className={cn("flex shrink-0 gap-1 overflow-x-auto border-b border-hairline bg-surface p-2", wide && "hidden")}>
        {TABS.map(({ id, label, Icon }) => <TabButton key={id} id={id} label={label} Icon={Icon} on={tab === id} set={setTab} n={id === "changes" ? needPick : 0} />)}
      </div>

      <div className="flex min-h-0 flex-1">
        {wide ? (
          <>
            <div aria-label="Chat" className={cn("flex min-h-0 shrink-0 flex-col border-r border-hairline", four ? (roomy ? "w-[340px]" : "w-[300px]") : "w-[380px]")}>{chat}</div>
            {four && <div className="min-h-0 min-w-0 flex-1 overflow-hidden bg-surface">{canvas}</div>}
            <aside aria-label="About this space" className={cn("flex min-h-0 flex-col bg-surface", four ? cn("shrink-0 border-l border-hairline", roomy ? "w-[300px]" : "w-[264px]") : "min-w-0 flex-1")}>
              <div role="tablist" aria-label="Panels" className="flex shrink-0 flex-wrap gap-1 border-b border-hairline p-2">
                {TABS.filter((t) => t.id !== "chat" && (!four || t.id !== "live")).map(({ id, label, Icon }) => <TabButton key={id} id={id} label={label} Icon={Icon} on={side === id} set={setTab} n={id === "changes" ? needPick : 0} compact={four} />)}
              </div>
              <div className={cn("min-h-0 flex-1", side === "live" ? "overflow-hidden" : "overflow-y-auto p-4")}>{panel}</div>
            </aside>
          </>
        ) : tab === "chat" ? (
          <div className="flex min-h-0 min-w-0 flex-1 flex-col">{chat}</div>
        ) : (
          <div className={cn("min-h-0 min-w-0 flex-1", tab === "live" ? "overflow-hidden" : "overflow-y-auto p-4")}>{panel}</div>
        )}
      </div>
    </section>
  );
}

/** `compact`: only the open tab shows its name, so four tabs fit a narrow panel on one row. */
function TabButton({ id, label, Icon, on, set, n, compact = false }: { id: Tab; label: string; Icon: LucideIcon; on: boolean; set: (t: Tab) => void; n: number; compact?: boolean }) {
  return (
    <Button role="tab" aria-selected={on} title={compact && !on ? label : undefined} variant="ghost" size="sm" onClick={() => set(id)} className={cn("gap-2 text-sm font-normal text-ink-2", on && "bg-board font-medium text-ink")}>
      <Icon className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />
      <span className={compact && !on ? "sr-only" : undefined}>{label}</span>
      {n > 0 && <Count n={n} />}
    </Button>
  );
}

// ---------------------------------------------------------------- live canvas

const WRITES = new Set(["write_file", "patch_file", "edit_cells", "move_file", "delete_file", "write_document", "make_spreadsheet"]);
const DOING: Record<string, string> = { read_file: "reading", query_table: "reading", write_file: "writing", write_document: "writing", patch_file: "editing", edit_cells: "editing", make_spreadsheet: "building", delete_file: "deleting", move_file: "moving", list_dir: "looking through the folder" };
const WAS: Record<string, string> = { read_file: "read", query_table: "read", write_file: "wrote", write_document: "wrote", patch_file: "edited", edit_cells: "edited", make_spreadsheet: "built", delete_file: "deleted", move_file: "moved" };
const CODEY = /\.(csv|json|js|ts|py|rs|html|css|xml|ya?ml|sql|log)$/i;
const NOT_TEXT = /\.(dwg|png|jpe?g|gif|webp|pdf|zip|xlsx?|docx?|pptx?|mp[34]|mov|exe|bin|dll)$/i;
const SHOWN_MAX = 200_000;
/** A document with headings or tables reads better formatted; plain notes stay as lines, where a change is exact. */
const STRUCTURED = /^(#{1,6}\s|\s*\|.*\|\s*$)/m;

/** A document cut into paragraphs, lists and tables, each with the lines it came from, so a changed one can be marked. */
function blocksOf(lines: string[]) {
  const out: { start: number; end: number; text: string }[] = [];
  let start = 0;
  for (let i = 0; i <= lines.length; i++) {
    if (i < lines.length && lines[i].trim()) continue;
    if (i > start) out.push({ start, end: i - 1, text: lines.slice(start, i).join("\n") });
    start = i + 1;
  }
  return out;
}
/** A step this recent still counts as what the agent is on, so a quick write is not lost behind the read after it. */
const RECENT_MS = 12_000;

/** The thing being worked on, live: what each agent is doing this moment, and the file itself as it changes. */
function Canvas({ st, nameOf, pinned, setPinned }: { st: SpaceState; nameOf: (id: string | null | undefined) => string; pinned: string; setPinned: (p: string) => void }) {
  const { space, members, files, changes } = st;
  const [text, setText] = useState<string | null | undefined>(undefined);
  const [fresh, setFresh] = useState<Set<number>>(new Set());
  // One line per agent is what you see at a glance; its recent steps are one click away.
  const [raw, setRaw] = useState(false);
  const [stepsOpen, setStepsOpen] = useState<Set<string>>(new Set());
  const seen = useRef<{ path: string; lines: Set<string> } | null>(null);
  const list = useRef<HTMLDivElement>(null);
  const exists = (p: string) => files.some((f) => f.path === p);
  // Following the work never lands on a file that cannot be shown here (a drawing, a huge sheet).
  const showable = (p: string) => files.some((f) => f.path === p && f.size <= SHOWN_MAX && !NOT_TEXT.test(p));
  const now = st.now_ms ?? Date.now();

  const agents = members.filter((m) => m.working);
  const busyOn = agents
    .flatMap((m) => {
      const d = m.doing;
      const here = d?.tool && d.path && d.since != null ? [{ tool: d.tool, path: d.path, since: d.since, live: !d.done }] : [];
      return [...here, ...(d?.earlier ?? []).map((e) => ({ ...e, live: false }))];
    })
    .filter((s) => showable(s.path) && (s.live || now - s.since < RECENT_MS))
    .sort((a, b) => Number(WRITES.has(b.tool)) - Number(WRITES.has(a.tool)) || b.since - a.since)[0]?.path;
  const lastTouched = changes.find((c) => c.op !== "revert" && !c.undone_by && showable(c.path))?.path;
  const focus = pinned && exists(pinned) ? pinned : busyOn ?? lastTouched ?? (files.find((f) => showable(f.path)) ?? files[0])?.path ?? "";
  const entry = files.find((f) => f.path === focus);
  const stamp = entry ? `${entry.mtime_ms}-${entry.size}` : "";
  const last = changes.find((c) => c.path === focus && c.op !== "revert" && !c.undone_by);
  const changedAt = entry && now - entry.mtime_ms < 20_000 ? entry.mtime_ms : 0;

  useEffect(() => {
    if (!entry || entry.size > SHOWN_MAX) return void setText(null);
    let stop = false;
    if (seen.current?.path !== focus) setText(undefined); // a new file's name never sits over the old file's words
    const url = `/api/spaces/${space.id}/file?path=${encodeURIComponent(focus)}`;
    const get = (u: string) => fetch(u, { credentials: "same-origin" }).then((r) => (r.ok ? r.text() : null)).catch(() => null);
    void (async () => {
      const t = await get(url);
      if (stop) return;
      const body = t !== null && !t.includes("\u0000") ? t : null;
      const lines = (body ?? "").split("\n");
      // New lines are lit for a few seconds, so a change made by someone else can be seen happening. A file opened just after
      // it changed (the view followed the agent there) has nothing to compare with here, so the server says what it was before.
      let before = seen.current?.path === focus ? seen.current.lines : null;
      if (!before && body !== null && changedAt) {
        const was: { was: string | null } | null = await fetch(`${url}&before=1`, { credentials: "same-origin" }).then((r) => (r.ok ? r.json() : null)).catch(() => null);
        if (stop) return;
        if (typeof was?.was === "string") before = new Set(was.was.split("\n"));
      }
      const added = new Set<number>();
      if (before && body !== null) lines.forEach((l, i) => l.trim() && !before.has(l) && added.add(i));
      seen.current = { path: focus, lines: new Set(lines) };
      setText(body);
      setFresh(added);
      if (added.size) window.setTimeout(() => !stop && setFresh(new Set()), 9000);
    })();
    return () => { stop = true; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focus, stamp, space.id]);

  // In a long file the change may be far below: bring the first new line into view.
  useEffect(() => {
    const box = list.current;
    const line = box?.querySelector<HTMLElement>("[data-fresh]");
    if (box && line) box.scrollTop = Math.max(0, line.offsetTop - box.clientHeight / 3);
  }, [fresh]);

  const who = (m: SpaceMember) => (m.person === space.you ? "Your agent" : `${m.name}'s agent`);
  // The headline always says which file the agent is on: what it is doing there while it does it, "working on" it in between.
  const named = (d: SpaceMember["doing"]) => {
    const file = d?.path && d.tool ? d.path : d?.earlier?.[0]?.path;
    if (d?.tool && !d.done) return <>is {DOING[d.tool] ?? "working"}{d.path ? <> <span className="break-all font-medium">{d.path}</span></> : ""}</>;
    if (file) return <>is working on <span className="break-all font-medium">{file}</span></>;
    return d?.done ? "is thinking about the next step" : "is getting started";
  };
  const lines = (text ?? "").split("\n");
  const doc = text != null && /\.md$/i.test(focus) && STRUCTURED.test(text);
  const formatted = doc && !raw;
  const blocks = formatted ? blocksOf(lines) : [];
  return (
    <div className="flex h-full min-h-0 flex-col overflow-y-auto" data-testid="space-canvas">
      <section aria-label="Right now" className="shrink-0 border-b border-hairline px-5 py-3.5">
        <div className="flex flex-wrap items-center gap-x-3">
          <h2 className="flex items-center gap-2 text-ui font-medium text-ink"><Activity className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />Right now</h2>
          {agents.length === 0 && <p className="text-sm text-ink-2">No agent is working{space.you_can === "drive" ? ". Ask yours in the chat." : ""}</p>}
        </div>
        {agents.length > 0 && (
          <ul className="flex flex-col gap-2 pt-2.5">
            {agents.map((m) => {
              const d = m.doing;
              const before = [...(d?.done && d.tool && d.path ? [{ tool: d.tool, path: d.path }] : []), ...(d?.earlier ?? [])].slice(0, 3);
              return (
                <li key={m.person} role="status" className="flex items-start gap-2.5 text-sm text-ink">
                  <span className="mt-1.5 size-2 shrink-0 rounded-full bg-dot-green motion-safe:animate-pulse" aria-hidden="true" />
                  <span className="min-w-0">
                    <span className="font-medium">{who(m)}</span>{" "}
                    {named(d)}
                    {d?.task && <span className="block truncate text-xs text-ink-2" title={d.task}>Asked: {d.task}</span>}
                    {before.length > 0 && (
                      <button type="button" aria-expanded={stepsOpen.has(m.person)} onClick={() => setStepsOpen((o) => { const n = new Set(o); if (!n.delete(m.person)) n.add(m.person); return n; })} className="focus-ring mt-0.5 flex items-center gap-1 rounded-sm text-xs text-ink-2 hover:text-ink">
                        <ChevronRight className={cn("size-3.5 transition-transform", stepsOpen.has(m.person) && "rotate-90")} strokeWidth={1.75} aria-hidden="true" />Recent steps
                      </button>
                    )}
                    {before.length > 0 && stepsOpen.has(m.person) && <span className="mt-1 ml-[18px] flex flex-col gap-0.5 text-xs text-ink-2">{before.map((b, i) => <span key={i}>{WAS[b.tool] ?? "worked on"} <span className="break-all">{b.path}</span></span>)}</span>}
                  </span>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      <section aria-label="Shown now" className="flex min-h-0 flex-1 flex-col px-5 py-4">
        {files.length === 0 ? (
          <Empty icon={FolderOpen} title="Nothing here yet" description="When an agent adds a file, you watch it appear here." />
        ) : (
          <>
            <div className="flex shrink-0 flex-wrap items-center justify-between gap-3 pb-3">
              <div className="min-w-0 flex-1 basis-48">
                <h2 className="flex items-center gap-2 text-ui font-medium text-ink" title={focus}><FileText className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" /><span className="truncate">{focus}</span></h2>
                <p className="pl-[26px] text-xs text-ink-2">{last ? `Last changed by ${said(nameOf(last.by))} ${ago(last.ts)}` : changedAt ? "Being changed now" : "Not changed here yet"}{fresh.size ? " · new lines are marked" : ""}</p>
              </div>
              <div className="flex flex-wrap items-center gap-1.5">
                {doc && (
                  <div role="group" aria-label="How the file is shown" className="flex h-8 items-center rounded-lg border border-hairline p-0.5 text-sm">
                    {([["Formatted", false], ["Lines", true]] as const).map(([label, to]) => (
                      <button key={label} type="button" aria-pressed={raw === to} onClick={() => setRaw(to)} className={cn("focus-ring h-full rounded-md px-2 text-ink-2 hover:text-ink", raw === to && "bg-board font-medium text-ink")}>{label}</button>
                    ))}
                  </div>
                )}
                <button type="button" aria-pressed={!pinned || !exists(pinned)} title="Follow the agent from file to file, or stay on this one" onClick={() => setPinned(pinned && exists(pinned) ? "" : focus)}
                  className={cn("focus-ring flex h-8 items-center gap-1.5 rounded-lg border border-hairline px-2.5 text-sm text-ink-2 hover:text-ink", (!pinned || !exists(pinned)) && "bg-board text-ink")}>
                  <span className={cn("size-2 rounded-full", !pinned || !exists(pinned) ? "bg-dot-green" : "bg-track")} aria-hidden="true" />Follow the work
                </button>
                <a href={`/api/spaces/${space.id}/file?path=${encodeURIComponent(focus)}`} download={focus.split("/").pop()} aria-label="Download this file" title="Download this file" className="focus-ring flex size-8 shrink-0 items-center justify-center rounded-lg text-icon hover:bg-board hover:text-ink"><Download className="size-4" strokeWidth={1.75} aria-hidden="true" /></a>
              </div>
            </div>
            {text === undefined ? (
              <p className="text-sm text-ink-2" role="status">Opening…</p>
            ) : text === null ? (
              <p className="rounded-lg bg-board px-4 py-3 text-sm text-ink-2">This file can't be shown here (it is not plain text, or it is large). Download it to open it.</p>
            ) : (
              <div ref={list} aria-label="File contents" role="group" className={cn("relative min-h-0 overflow-auto rounded-lg border border-hairline bg-canvas leading-6 text-ink", formatted ? "py-3 text-[15px]" : cn("py-2", CODEY.test(focus) ? "font-mono text-[13px]" : "text-[15px]"))}>
                {formatted ? (
                  blocks.map((b) => {
                    let lit = false;
                    for (let i = b.start; i <= b.end && !lit; i++) lit = fresh.has(i);
                    return (
                      <div key={b.start} data-fresh={lit ? "" : undefined} className={cn("border-l-2 px-4 py-1.5 transition-colors", lit ? "border-dot-green bg-board" : "border-transparent")}>
                        <Prose text={b.text} headings />
                      </div>
                    );
                  })
                ) : (
                  <ol>
                    {lines.map((l, i) => (
                      <li key={i} data-fresh={fresh.has(i) ? "" : undefined} className={cn("flex gap-3 border-l-2 px-3 whitespace-pre-wrap break-words transition-colors", fresh.has(i) ? "border-dot-green bg-board" : "border-transparent")}>
                        <span className="w-6 shrink-0 select-none text-right text-xs leading-6 text-ink-2 tabular-nums" aria-hidden="true">{i + 1}</span>
                        <span className="min-w-0 [overflow-wrap:anywhere]">{l || " "}</span>
                      </li>
                    ))}
                  </ol>
                )}
              </div>
            )}
          </>
        )}
      </section>
    </div>
  );
}

// ---------------------------------------------------------------- chat

function Chat({ st, nameOf, refresh }: { st: SpaceState; nameOf: (id: string | null | undefined) => string; refresh: () => Promise<void> }) {
  const { space, members } = st;
  const role = space.you_can;
  const [draft, setDraft] = useState("");
  const [mode, setMode] = useState<Mode>(role === "drive" ? "ask" : "suggest");
  const [sending, setSending] = useState(false);
  const endRef = useRef<HTMLDivElement>(null);
  const messages = useMemo(() => st.messages.filter((m) => !(m.role === "step" && m.content?.startsWith("Tool: "))), [st.messages]);
  const working = members.filter((m) => m.working);
  useEffect(() => { endRef.current?.scrollIntoView({ block: "end" }); }, [messages.length, working.length]);

  const modes: { id: Mode; label: string; hint: string }[] = [
    ...(role === "drive" ? [{ id: "ask" as const, label: "Ask agent", hint: "Your agent works on the files" }] : []),
    { id: "suggest", label: "Suggest", hint: "Your agent only proposes; the person sharing accepts" },
    { id: "note", label: "Note", hint: "Leave a note for the others" },
  ];
  const send = async () => {
    const text = draft.trim();
    if (!text || sending) return;
    setSending(true);
    const r = await sendToSpace(space.id, text, mode);
    setSending(false);
    if (!r.ok) return void toast.error(r.error || "Could not send that.");
    setDraft("");
    await refresh();
  };
  const key = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      void send();
    }
  };
  const act = async (cardId: string, payload: Parameters<typeof postUiCardAction>[1]) => {
    const r = await postUiCardAction(cardId, payload);
    if (!r.ok) toast.error(r.error || "That did not go through.");
    await refresh();
    return r.ok;
  };

  return (
    <>
      <div className="min-h-0 flex-1 overflow-y-auto px-4 py-5">
        <ol className="mx-auto flex w-full max-w-[760px] flex-col gap-5" aria-label="Space chat">
          {messages.length === 0 && (
            <li><Empty icon={MessageSquare} title="Nothing said yet" description="Ask your agent to work on the files here, or leave a note for the others." /></li>
          )}
          {messages.map((m) => <Message key={m.id} m={m} space={st} nameOf={nameOf} act={act} />)}
          {working.length > 0 && (
            <li role="status" className="flex items-center gap-2 text-sm text-ink-2">
              <span className="size-2 shrink-0 rounded-full bg-dot-green motion-safe:animate-pulse" aria-hidden="true" />
              {working.map((w) => (w.person === space.you ? "Your agent" : `${w.name}'s agent`)).join(" and ")} {working.length > 1 ? "are" : "is"} working…
            </li>
          )}
          <div ref={endRef} />
        </ol>
      </div>
      <div className="w-full min-w-0 shrink-0 px-4 pt-2 pb-4">
        <div className="mx-auto w-full min-w-0 max-w-[760px]">
          {role === "view" ? (
            <p className="rounded-lg bg-board px-4 py-3 text-sm text-ink-2">You can look at this space. Ask {space.host_name} if you should be able to suggest or edit.</p>
          ) : (
            <Composer
              aria-label="Message"
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              onKeyDown={key}
              placeholder={MODE_LOOK[mode].ask}
              lead={<ModePicker modes={modes} mode={mode} setMode={setMode} />}
              action={<Button size="icon" className="shrink-0 rounded-full" aria-label="Send" title="Send" disabled={!draft.trim()} loading={sending} onClick={() => void send()}><ArrowUp className="size-4" strokeWidth={2} aria-hidden="true" /></Button>}
            />
          )}
        </div>
      </div>
    </>
  );
}

type Mode = "ask" | "suggest" | "note";
const MODE_LOOK: Record<Mode, { Icon: LucideIcon; ask: string }> = {
  ask: { Icon: Sparkles, ask: "Ask your agent…" },
  suggest: { Icon: Lightbulb, ask: "Suggest a change…" },
  note: { Icon: StickyNote, ask: "Leave a note…" },
};

/** What a message does (ask, suggest, note) is one tap away: the icon shows the current one, the box says it in words. */
function ModePicker({ modes, mode, setMode }: { modes: { id: Mode; label: string; hint: string }[]; mode: Mode; setMode: (m: Mode) => void }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const away = (e: Event) => { if (!box.current?.contains(e.target as Node)) setOpen(false); };
    const esc = (e: globalThis.KeyboardEvent) => { if (e.key === "Escape") setOpen(false); };
    document.addEventListener("pointerdown", away);
    document.addEventListener("keydown", esc);
    return () => { document.removeEventListener("pointerdown", away); document.removeEventListener("keydown", esc); };
  }, [open]);
  const Icon = MODE_LOOK[mode].Icon;
  const now = modes.find((m) => m.id === mode);
  return (
    <div ref={box} className="relative shrink-0">
      <button type="button" aria-haspopup="menu" aria-expanded={open} aria-label="What to do with this message" title={now ? `${now.label}: ${now.hint}` : undefined} onClick={() => setOpen((v) => !v)}
        className="focus-ring inline-flex size-8 items-center justify-center rounded-full text-icon hover:bg-board hover:text-ink max-sm:size-10">
        <Icon className="size-4" strokeWidth={1.75} aria-hidden="true" />
      </button>
      {open && (
        <div role="menu" aria-label="What to do with this message" className="absolute bottom-full left-0 z-20 mb-2 flex w-64 max-w-[calc(100vw-2rem)] flex-col rounded-xl border border-hairline bg-surface p-1 shadow-lg">
          {modes.map((o) => {
            const I = MODE_LOOK[o.id].Icon;
            return (
              <button key={o.id} type="button" role="menuitemradio" aria-checked={mode === o.id} onClick={() => { setMode(o.id); setOpen(false); }}
                className="focus-ring flex items-start gap-2.5 rounded-lg px-2.5 py-2 text-left hover:bg-board">
                <I className="mt-0.5 size-4 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
                <span className="min-w-0 flex-1"><span className="block text-sm font-medium text-ink">{o.label}</span><span className="block text-xs text-ink-2">{o.hint}</span></span>
                {mode === o.id && <Check className="mt-0.5 size-4 shrink-0 text-ink" strokeWidth={1.75} aria-hidden="true" />}
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}

function Message({ m, space: st, nameOf, act }: { m: SpaceMessage; space: SpaceState; nameOf: (id: string | null | undefined) => string; act: (id: string, p: Parameters<typeof postUiCardAction>[1]) => Promise<boolean> }) {
  const me = st.space.you;
  const text = scrubUserText(m.content || "");
  const cards = (m.ui_cards ?? []) as UiCard[];
  if (m.role === "step") return <li className="flex items-center gap-2 text-xs text-ink-2"><History className="size-3.5 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />{text}</li>;
  if (m.role === "error") return <li role="alert" className="rounded-lg bg-board px-4 py-3 text-sm text-ink">{text}</li>;
  const user = m.role === "user";
  const who = user ? nameOf(m.by) : m.by === me ? "Your agent" : `${nameOf(m.by)}'s agent`;
  return (
    <li className={cn("flex min-w-0 flex-col gap-1.5", user && m.by === me ? "items-end" : "items-start")}>
      {(text || cards.length === 0) && !(user && m.by === me) && <span className="text-xs text-ink-2">{who}</span>}
      {text && (
        <div className={cn("min-w-0 max-w-full text-sm leading-6 break-words [overflow-wrap:anywhere]", user ? "max-w-[85%] whitespace-pre-wrap rounded-panel border border-hairline bg-board px-4 py-2.5 text-ink" : "w-full text-ink")}>
          {user ? text : <Prose text={text} />}
        </div>
      )}
      {cards.map((c) =>
        // Only the person sharing can answer a suggestion; everyone else sees that it is waiting.
        c.kind === "QuickChoiceCard" && c.id.startsWith("space-") && !c.selected_id && !st.space.you_host ? (
          <p key={c.id} className="rounded-lg border border-hairline bg-surface px-4 py-3 text-sm text-ink-2">Waiting for {st.space.host_name} to make this change.</p>
        ) : (
          <div key={c.id} className="w-full"><UiCardRenderer card={c} onAction={act} onOpenFile={() => {}} onOpenLiveView={() => {}} /></div>
        )
      )}
    </li>
  );
}

// ---------------------------------------------------------------- changes

function Changes({ st, nameOf, refresh, open }: { st: SpaceState; nameOf: (id: string | null | undefined) => string; refresh: () => Promise<void>; open: (path: string) => void }) {
  const { space, changes, conflicts } = st;
  const mayPutBack = (c: SpaceChange) => space.you_can === "drive" && (space.you_host || c.by === space.you);
  const off = space.computer?.online === false ? `${space.computer.name} is off` : undefined;
  const putBack = async (c: SpaceChange, force = false) => {
    const r = await spaceAct<{ put_back?: unknown[]; left_alone?: { path: string }[] }>({ action: "revert", space: space.id, change: c.id, force });
    if (!r.ok) return void toast.error(r.error || "Could not put that back.");
    const left = r.data.left_alone ?? [];
    if (left.length) toast(`${left[0].path} was changed again after this.`, { action: { label: "Put back anyway", onClick: () => void putBack(c, true) } });
    else toast.success("Put back.");
    await refresh();
  };
  return (
    <div className="flex flex-col gap-6">
      {conflicts.length > 0 && (
        <section aria-label="Needs a pick">
          <h2 className="flex items-center gap-2 pb-2.5 text-ui font-medium text-ink"><FileText className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />Needs a pick<Count n={conflicts.length} /></h2>
          <ul className="flex flex-col gap-3">{conflicts.map((c) => <Held key={c.id} c={c} st={st} nameOf={nameOf} refresh={refresh} />)}</ul>
        </section>
      )}
      <section aria-label="Changes">
        <h2 className="flex items-center gap-2 pb-2.5 text-ui font-medium text-ink"><History className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />Changes</h2>
        {changes.length === 0 ? (
          <Empty icon={History} title="No changes yet" description="Every change to these files shows here, with who made it." />
        ) : (
          <ul className="divide-y divide-hairline rounded-lg border border-hairline bg-surface">
            {changes.map((c) => (
              <li key={c.id} className="px-4 py-3">
                <p className={cn("text-sm text-ink", c.undone_by && "text-ink-2 line-through decoration-hairline")}>
                  <span className="font-medium">{c.name === "outside Ergon" ? "Someone outside Ergon" : nameOf(c.by)}</span> {VERB[c.op]} {c.op === "delete" ? <span className="break-all">{c.path}</span> : <button type="button" onClick={() => open(c.path)} className="focus-ring break-all rounded-sm text-left underline decoration-hairline underline-offset-2 hover:decoration-ink">{c.path}</button>}
                </p>
                <p className="flex min-h-6 items-center gap-1 text-xs text-ink-2">
                  <span>{c.undone_by ? "Put back · " : ""}{ago(c.ts)}</span>
                  {c.op !== "revert" && !c.undone_by && c.kept !== false && mayPutBack(c) && (
                    <Button variant="ghost" size="xs" className="-my-1 text-ink-2 hover:text-ink" disabled={!!off} title={off} onClick={() => void putBack(c)} aria-label={`Put back ${c.path}`}><Undo2 className="size-3.5" strokeWidth={1.75} aria-hidden="true" />Put back</Button>
                  )}
                </p>
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}

/** Two versions of one file, side by side: nobody's work is overwritten until someone picks. */
function Held({ c, st, nameOf, refresh }: { c: HeldVersion; st: SpaceState; nameOf: (id: string | null | undefined) => string; refresh: () => Promise<void> }) {
  const pick = async (use: "mine" | "theirs") => {
    const r = await spaceAct({ action: "resolve", space: st.space.id, conflict: c.id, use });
    if (!r.ok) return void toast.error(r.error || "Could not settle that.");
    await refresh();
  };
  const box = (title: string, text: string | null | undefined) => (
    <div className="min-w-0 flex-1">
      <p className="pb-1 text-xs font-medium text-ink">{title}</p>
      <pre className="max-h-44 overflow-auto whitespace-pre-wrap break-words rounded-md bg-board p-2.5 font-mono text-xs text-ink">{text ?? "(too large to show here)"}</pre>
    </div>
  );
  return (
    <li className="rounded-lg border border-hairline bg-surface p-3.5">
      <p className="pb-2.5 text-sm text-ink"><span className="font-medium">{c.by === st.space.you ? "Your agent" : `${nameOf(c.by)}'s agent`}</span> tried to save <span className="break-all font-medium">{c.path}</span> over a newer version. It is held until someone picks.{c.changed_since ? " The file was saved again after that, so only what is there now can be kept." : ""}</p>
      <div className="flex flex-col gap-3 sm:flex-row">{box(c.by === st.space.you ? "Held (yours)" : `Held (${nameOf(c.by)}'s)`, c.mine_text)}{box("What is there now", c.theirs_text)}</div>
      {st.space.you_can === "drive" && (
        <div className="flex flex-wrap gap-2 pt-3">
          <Button size="sm" disabled={st.space.computer?.online === false || c.changed_since} title={c.changed_since ? "The file was saved again since this was held" : st.space.computer?.online === false ? `${st.space.computer.name} is off` : undefined} onClick={() => void pick("mine")}>Use the held version</Button>
          <Button size="sm" variant="outline" onClick={() => void pick("theirs")}>Keep what is there</Button>
        </div>
      )}
    </li>
  );
}

// ---------------------------------------------------------------- files, people, activity

function Files({ st, nameOf, open }: { st: SpaceState; nameOf: (id: string | null | undefined) => string; open: (path: string) => void }) {
  const last = new Map<string, SpaceChange>();
  for (const c of [...st.changes].reverse()) if (c.op !== "revert" && !c.undone_by) last.set(c.path, c);
  return (
    <section aria-label="Files">
      <h2 className="flex items-center gap-2 pb-2.5 text-ui font-medium text-ink"><FolderOpen className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />Files<Count n={st.files.length} /></h2>
      {!!st.space.computer?.left_out?.length && (
        <p className="mb-2.5 text-sm text-ink-2">
          {st.space.computer.left_out.length === 1 ? "1 file is over 10 MB, so it stays" : `${st.space.computer.left_out.length} files are over 10 MB, so they stay`} on {st.space.computer.name} and {st.space.computer.left_out.length === 1 ? "is" : "are"} not shared here: {st.space.computer.left_out.slice(0, 3).join(", ")}{st.space.computer.left_out.length > 3 ? " and more" : ""}.
        </p>
      )}
      {st.files.length === 0 ? (
        <Empty icon={FolderOpen} title="No files yet" description={`Files in ${st.space.folder} show here.`} />
      ) : (
        <ul className="divide-y divide-hairline rounded-lg border border-hairline bg-surface">
          {st.files.map((f) => {
            const name = f.path.split("/").pop() ?? f.path;
            const where = f.path.slice(0, f.path.length - name.length).replace(/\/$/, "");
            return (
            <li key={f.path} className="flex items-center justify-between gap-3 px-4 py-3">
              <div className="min-w-0">
                <button type="button" onClick={() => open(f.path)} className="focus-ring block max-w-full truncate rounded-sm text-left text-sm font-medium text-ink hover:underline" title={f.path}>{name}</button>
                <p className="truncate text-xs text-ink-2 tabular-nums" title={f.path}>{where ? `${where} · ` : ""}{kb(f.size)}{last.get(f.path) ? ` · changed by ${said(nameOf(last.get(f.path)!.by))}` : ""}</p>
              </div>
              <a href={`/api/spaces/${st.space.id}/file?path=${encodeURIComponent(f.path)}`} download={f.path.split("/").pop()} className="focus-ring shrink-0 rounded-md px-2 py-1 text-sm text-ink-2 hover:bg-board hover:text-ink">Download</a>
            </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

function RoleSelect({ value, onChange, label, off }: { value: SpaceRole | "none"; onChange: (r: SpaceRole | "none") => void; label: string; off: string }) {
  return (
    <select aria-label={label} value={value} onChange={(e) => onChange(e.target.value as SpaceRole | "none")} className="focus-ring h-9 rounded-md border border-hairline bg-surface px-2 text-sm text-ink">
      <option value="none">{off}</option>
      {(["view", "comment", "drive"] as const).map((r) => <option key={r} value={r}>{ROLE_WORDS[r].label}</option>)}
    </select>
  );
}

function People({ st, refresh, onGone }: { st: SpaceState; refresh: () => Promise<void>; onGone: () => void }) {
  const { space, members } = st;
  const [others, setOthers] = useState<{ id: string; name: string }[]>([]);
  const [confirm, setConfirm] = useState(false);
  useEffect(() => { if (space.you_host) void coworkers().then((r) => r.ok && setOthers(r.data.people)); }, [space.you_host]);
  const out = others.filter((p) => !members.some((m) => m.person === p.id));
  const run = async (body: Record<string, unknown>, done?: () => void) => {
    const r = await spaceAct({ space: space.id, ...body });
    if (!r.ok) return void toast.error(r.error || "That did not work.");
    done?.();
    await refresh();
  };
  const link = space.link;
  const copy = () => link?.path && void navigator.clipboard.writeText(fullLink(link.path)).then(() => toast.success("Link copied."));
  return (
    <div className="flex flex-col gap-6">
      <section aria-label="People">
        <h2 className="flex items-center gap-2 pb-2.5 text-ui font-medium text-ink"><Users className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />People<Count n={members.length} /></h2>
        <ul className="divide-y divide-hairline rounded-lg border border-hairline bg-surface">
          {members.map((m: SpaceMember) => (
            <li key={m.person} className="flex items-center justify-between gap-3 px-4 py-3">
              <div className="min-w-0">
                <p className="truncate text-sm font-medium text-ink">{m.person === space.you ? `${m.name} (you)` : m.name}</p>
                <p className="text-xs text-ink-2">{m.host ? "Sharing this folder" : ROLE_WORDS[m.role].hint}{m.working ? " · agent working" : m.here ? " · here" : ""}</p>
              </div>
              {space.you_host && !m.host && <RoleSelect label={`What ${m.name} can do`} off="Remove" value={m.role} onChange={(r) => void run({ action: "invite", who: [m.person], role: r })} />}
              {!m.host && !space.you_host && <span className="text-xs text-ink-2">{ROLE_WORDS[m.role].label}</span>}
            </li>
          ))}
        </ul>
      </section>
      {space.you_host && (
        <>
          {out.length > 0 && (
            <section aria-label="Add someone">
              <h2 className="pb-2.5 text-ui font-medium text-ink">Add someone</h2>
              <ul className="divide-y divide-hairline rounded-lg border border-hairline bg-surface">
                {out.map((p) => (
                  <li key={p.id} className="flex items-center justify-between gap-3 px-4 py-3">
                    <span className="min-w-0 truncate text-sm text-ink">{p.name}</span>
                    <RoleSelect label={`Share with ${p.name}`} off="Not shared" value="none" onChange={(r) => r !== "none" && void run({ action: "invite", who: [p.id], role: r })} />
                  </li>
                ))}
              </ul>
            </section>
          )}
          <section aria-label="Link">
            <h2 className="flex items-center gap-2 pb-2.5 text-ui font-medium text-ink"><Link2 className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />Link</h2>
            <div className="flex flex-col gap-2.5 rounded-lg border border-hairline bg-surface p-4">
              <div className="flex items-center justify-between gap-3">
                <span className="text-sm text-ink">Anyone in the company with the link can</span>
                <RoleSelect label="What the link allows" off="Do nothing (link off)" value={link?.role ?? "none"} onChange={(r) => void run({ action: "link", role: r === "none" ? "off" : r })} />
              </div>
              {link?.path && (
                <div className="flex gap-2"><Input readOnly aria-label="Link to join" value={fullLink(link.path)} onFocus={(e) => e.currentTarget.select()} className="text-xs" /><Button variant="outline" size="sm" onClick={copy}>Copy</Button></div>
              )}
            </div>
          </section>
        </>
      )}
      <div>
        {space.you_host ? (
          confirm ? (
            <div className="flex flex-wrap items-center gap-2"><span className="text-sm text-ink">Stop sharing? {space.computer ? `The files stay on ${space.computer.name}.` : "The files stay in your workspace."}</span>
              <Button size="sm" variant="destructive-outline" onClick={() => void run({ action: "close" }, onGone)}>Yes, stop sharing</Button>
              <Button size="sm" variant="ghost" onClick={() => setConfirm(false)}>Keep sharing</Button></div>
          ) : (
            <Button variant="outline" size="sm" onClick={() => setConfirm(true)}>Stop sharing</Button>
          )
        ) : (
          <Button variant="outline" size="sm" onClick={() => void run({ action: "leave" }, onGone)}>Leave this space</Button>
        )}
      </div>
    </div>
  );
}

function ActivityList({ spaceId }: { spaceId: string }) {
  const [lines, setLines] = useState<AuditLine[] | null>(null);
  useEffect(() => {
    const load = () => void spaceAudit(spaceId).then((r) => r.ok && setLines([...r.data.audit].reverse()));
    load();
    const t = window.setInterval(load, 30000);
    const hear = onSpaceChanged(spaceId, load);
    return () => { window.clearInterval(t); hear(); };
  }, [spaceId]);
  return (
    <section aria-label="Activity">
      <h2 className="flex items-center gap-2 pb-2.5 text-ui font-medium text-ink"><Activity className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />Activity</h2>
      {!lines || lines.length === 0 ? (
        <Empty icon={Activity} title="Nothing yet" description="Who joined, who asked for what and what was put back shows here." />
      ) : (
        <ul className="divide-y divide-hairline rounded-lg border border-hairline bg-surface">
          {lines.map((l, i) => (
            <li key={`${l.ts}-${i}`} className="px-4 py-3">
              <p className="text-sm text-ink">{PHRASE[l.action] ? <><span className="font-medium">{l.name}</span> {PHRASE[l.action]}{l.detail ? `: ${l.detail}` : ""}</> : l.detail}</p>
              <p className="text-xs text-ink-2">{ago(l.ts)}</p>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
