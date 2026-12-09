import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Download, Eye, FileText, FolderOpen, History, ListTree, LoaderCircle, Radio, Undo2, type LucideIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { PopItem, PopMenu } from "@/components/PopMenu";
import { Empty, initialsOf, PersonAvatar, TONES } from "@/parts";
import { ago, said, type SpaceChange, type SpaceMember, type SpaceState } from "@/lib/spaces";
import { cn } from "@/lib/utils";
import { CodeLines } from "./CodeLines";
import { DocPage } from "./DocPage";
import { CanvasPicture, Elsewhere } from "./Elsewhere";
import { SheetGrid } from "./SheetGrid";
import { headingsOf, kb, kindOf, showable } from "./kinds";

const WRITES = new Set(["write_file", "patch_file", "edit_cells", "move_file", "delete_file", "write_document", "make_spreadsheet"]);
const DOING: Record<string, string> = { read_file: "reading", query_table: "reading", write_file: "writing", write_document: "writing", patch_file: "editing", edit_cells: "editing", make_spreadsheet: "building", delete_file: "deleting", move_file: "moving", list_dir: "looking through the folder" };
/** A step this recent still counts as what the agent is on, so a quick write is not lost behind the read after it. */
const RECENT_MS = 12_000;

type View = "latest" | "all" | "final";
const VIEWS: { id: View; title: string; hint: string }[] = [
  { id: "latest", title: "Latest change", hint: "Marks what changed last" },
  { id: "all", title: "All changes", hint: "Everything since the space began" },
  { id: "final", title: "Final", hint: "The file as it reads now" },
];
const VERB = { create: "Added", edit: "Changed", delete: "Deleted", revert: "Put back" } as const;

type Shown = { text: string; base: string | null };
const json = (url: string) => fetch(url, { credentials: "same-origin" }).then((r) => (r.ok ? r.json() : null)).catch(() => null);

/** The thing being worked on, live, in the middle: the file as a page, sheet or code, with every change marked in place. */
export function Canvas({ st, nameOf, pinned, setPinned, picked, back, open, history, undo }: {
  st: SpaceState;
  nameOf: (id: string | null | undefined) => string;
  pinned: string;
  setPinned: (p: string) => void;
  /** A version of the file chosen from the history: shown with its own changes marked. */
  picked: string;
  back: () => void;
  open: (path: string, change?: string) => void;
  history: () => void;
  undo: { may: (c: SpaceChange) => boolean; off?: string; run: (c: SpaceChange) => void };
}) {
  const { space, members, files, changes } = st;
  const [view, setView] = useState<View>("latest");
  const [lines, setLines] = useState(false);
  const [side, setSide] = useState<"after" | "before">("after");
  const [shown, setShown] = useState<Shown | null | undefined>(undefined);
  const page = useRef<HTMLDivElement>(null);
  const loaded = useRef("");
  const now = st.now_ms ?? Date.now();

  const exists = (p: string) => files.some((f) => f.path === p);
  const agents = members.filter((m) => m.working);
  const steps = (m: SpaceMember) => {
    const d = m.doing;
    return [...(d?.tool && d.path && d.since != null ? [{ tool: d.tool, path: d.path, since: d.since, live: !d.done }] : []), ...(d?.earlier ?? []).map((e) => ({ ...e, live: false }))];
  };
  const busyOn = agents
    .flatMap(steps)
    .filter((s) => exists(s.path) && (s.live || now - s.since < RECENT_MS))
    .sort((a, b) => Number(WRITES.has(b.tool)) - Number(WRITES.has(a.tool)) || b.since - a.since)[0]?.path;
  const lastTouched = changes.find((c) => c.op !== "revert" && !c.undone_by && exists(c.path))?.path;
  const focus = pinned && exists(pinned) ? pinned : busyOn ?? lastTouched ?? (files.find((f) => showable(f.path, f.size)) ?? files[0])?.path ?? "";
  const following = !pinned || !exists(pinned);
  const entry = files.find((f) => f.path === focus);
  const kind = kindOf(focus);
  const stamp = entry ? `${entry.mtime_ms}-${entry.size}` : "";
  const last = changes.find((c) => c.path === focus && c.op !== "revert" && !c.undone_by);
  const version = picked ? changes.find((c) => c.id === picked && c.path === focus) : undefined;
  const shownChange = version ?? last;
  const url = `/api/spaces/${space.id}/file?path=${encodeURIComponent(focus)}`;
  const words = !!entry && kind !== "picture" && showable(focus, entry.size);
  const compare = kind === "picture" && view !== "final" && shownChange && shownChange.op !== "create" && shownChange.op !== "delete" ? shownChange : undefined;

  const here = agents.filter((m) => steps(m).some((s) => s.path === focus));
  const sentence = (m: SpaceMember) => {
    const d = m.doing;
    const who = m.person === space.you ? "Your agent" : `${m.name}'s agent`;
    return d?.tool && !d.done ? `${who} is ${DOING[d.tool] ?? "working"}${d.path ? ` ${d.path}` : ""}` : `${who} is working${steps(m)[0] ? ` on ${steps(m)[0].path}` : ""}`;
  };

  useEffect(() => {
    if (!words) return void setShown(null);
    let stop = false;
    const key = `${space.id}|${focus}`;
    if (loaded.current !== key) setShown(undefined); // a new file's name never sits over the old file's words
    void (async () => {
      let text: string, base: string | null = null;
      if (version) {
        const v = await json(`${url}&change=${encodeURIComponent(version.id)}`);
        text = typeof v?.after === "string" ? v.after : "";
        base = version.op !== "create" && typeof v?.before === "string" ? v.before : null;
      } else {
        const t = await fetch(`${url}&words=1`, { credentials: "same-origin" }).then((r) => (r.ok ? r.text() : null)).catch(() => null);
        if (t === null || t.includes("\u0000")) return void (!stop && (setShown(null), (loaded.current = key)));
        text = t;
        // The server says what the file was before its newest change, or before the first one, so the marks survive a reload.
        if (view !== "final" && last && (view === "all" || last.op !== "create")) {
          const was = await json(`${url}&${view === "all" ? "since" : "before"}=1`);
          if (typeof was?.was === "string" && (view === "all" || was.was)) base = was.was;
        }
      }
      if (stop) return;
      loaded.current = key;
      setShown({ text, base });
    })();
    return () => { stop = true; };
    // `last?.id` and the stamp say the file moved on; the file's words are not a reason to ask again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focus, stamp, space.id, view, version?.id, last?.id, words]);

  // In a long file the change may be far below: bring the first marked place into view.
  useEffect(() => {
    const box = page.current;
    const mark = box?.querySelector<HTMLElement>("[data-change]");
    if (box && mark) box.scrollTop += mark.getBoundingClientRect().top - box.getBoundingClientRect().top - box.clientHeight / 3;
  }, [shown, lines]);

  useEffect(() => setSide("after"), [focus, picked]);

  const outline = useMemo(() => (kind === "doc" && shown ? headingsOf(shown.text) : []), [kind, shown]);
  const jump = (title: string) => {
    const hit = [...(page.current?.querySelectorAll<HTMLElement>("h1,h2,h3,h4,h5,h6,[role=heading]") ?? [])].find((h) => h.textContent?.includes(title));
    hit?.scrollIntoView({ block: "start", behavior: "smooth" });
  };

  const body = (() => {
    if (!entry) return null;
    if (kind === "picture") {
      const old = compare && side === "before";
      const src = version || old ? `${url}&view=1&change=${(compare ?? version)!.id}${old ? "&side=before" : ""}` : `${url}&view=1&v=${stamp}`;
      return <CanvasPicture src={src} name={focus} />;
    }
    if (!words || shown === null) return <Elsewhere path={focus} size={kb(entry.size)} href={url} computer={space.computer?.name} />;
    if (shown === undefined) return <p className="text-sm text-ink-2" role="status">Opening…</p>;
    if (kind === "sheet") return <SheetGrid text={shown.text} base={shown.base} path={focus} />;
    if (kind === "code" || lines) return <CodeLines text={shown.text} base={shown.base} />;
    return <DocPage text={shown.text} base={shown.base} />;
  })();
  const marked = !!shown && shown.base !== null;
  const by = (c: SpaceChange) => (c.name === "outside Ergon" ? "someone outside Ergon" : said(nameOf(c.by)));
  const caption = version
    ? `${VERB[version.op]} by ${by(version)} ${ago(version.ts)}`
    : last ? `${VERB[last.op]} by ${by(last)} ${ago(last.ts)}` : "Not changed here yet";

  return (
    <div className="flex h-full min-h-0 flex-col" data-testid="space-canvas" data-pop-bounds="">
      <ul aria-label="Working now" className="sr-only">{agents.map((m) => <li key={m.person} role="status">{sentence(m)}</li>)}</ul>
      {files.length === 0 || !entry ? (
        <div className="p-5"><Empty icon={FolderOpen} title="Nothing here yet" description="When an agent adds a file, you watch it appear here." /></div>
      ) : (
        <>
          <div className="flex shrink-0 flex-wrap items-center justify-between gap-x-3 gap-y-2 border-b border-hairline px-5 py-2.5">
            <div className="min-w-0 flex-1 basis-48">
              <div className="flex items-center gap-2">
                <h2 className="flex min-w-0 items-center gap-2 text-ui font-medium text-ink" title={focus}><FileText className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" /><span className="truncate">{focus}</span></h2>
                {here.length > 0 && (
                  <span className="flex shrink-0 items-center gap-1.5">
                    <span className="flex shrink-0 -space-x-1.5">
                      {here.map((m) => (
                        <span key={m.person} className="relative rounded-full ring-2 ring-blue/40" title={sentence(m)}>
                          <PersonAvatar p={{ initials: m.person === space.you ? "ME" : initialsOf(m.name), name: m.name, tone: TONES[Math.max(0, members.indexOf(m)) % TONES.length] }} size={22} />
                        </span>
                      ))}
                    </span>
                    <LoaderCircle className="size-3.5 shrink-0 animate-spin text-blue motion-reduce:animate-none" strokeWidth={1.75} aria-hidden="true" />
                  </span>
                )}
              </div>
              <p className="pl-[26px] text-xs text-ink-2">{caption}</p>
            </div>
            <div className="flex flex-wrap items-center gap-1">
              {words && (
                <Tool label="View" Icon={Eye}>
                  {(close) => (
                    <>
                      {VIEWS.map((v) => <PopItem key={v.id} title={v.title} hint={v.hint} checked={view === v.id} onSelect={() => { setView(v.id); back(); close(); }} />)}
                      {kind === "doc" && <PopItem role="menuitemcheckbox" title="Show as lines" hint="Plain text, line by line" checked={lines} onSelect={() => { setLines((v) => !v); close(); }} />}
                    </>
                  )}
                </Tool>
              )}
              {compare && (
                <div role="group" aria-label="Which picture" className="flex h-8 items-center rounded-lg border border-hairline p-0.5 text-sm">
                  {([["Before", "before"], ["After", "after"]] as const).map(([label, to]) => (
                    <button key={to} type="button" aria-pressed={side === to} onClick={() => setSide(to)} className={cn("focus-ring tactile-control h-full rounded-md px-2 text-ink-2 hover:text-ink", side === to && "bg-board font-medium text-ink")}>{label}</button>
                  ))}
                </div>
              )}
              {outline.length > 1 && (
                <Tool label="Outline" Icon={ListTree} width="w-72">
                  {(close) => outline.map((h) => <PopItem key={h.line} role="menuitem" title={h.title} checked={false} onSelect={() => { jump(h.title); close(); }} />)}
                </Tool>
              )}
              <button type="button" onClick={history} className="focus-ring tactile-control flex h-8 items-center gap-1.5 rounded-lg px-2 text-sm text-ink-2 hover:bg-board hover:text-ink"><History className="size-4 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />History</button>
              <button type="button" aria-pressed={following} title="Follow the agent from file to file, or stay on this one" onClick={() => { back(); setPinned(following ? focus : ""); }}
                className={cn("focus-ring tactile-control flex h-8 items-center gap-1.5 rounded-lg border border-hairline px-2.5 text-sm text-ink-2 hover:text-ink", following && "bg-board text-ink")}>
                <Radio className={cn("size-3.5 shrink-0", following ? "text-blue" : "text-icon")} strokeWidth={1.75} aria-hidden="true" />Follow the work
              </button>
              <a href={url} download={focus.split("/").pop()} aria-label="Download this file" title="Download this file" className="focus-ring tactile-control flex size-8 shrink-0 items-center justify-center rounded-lg text-icon hover:bg-board hover:text-ink"><Download className="size-4 shrink-0" strokeWidth={1.75} aria-hidden="true" /></a>
            </div>
          </div>
          {version && (
            <p role="status" className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1 bg-board px-5 py-2 text-sm text-ink">
              <span>You are looking at the change {by(version)} made {ago(version.ts)}.</span>
              <button type="button" onClick={back} className="focus-ring tactile-control rounded-sm font-medium underline underline-offset-2">Back to now</button>
              {version.op !== "revert" && !version.undone_by && version.kept !== false && undo.may(version) && (
                <Button variant="outline" size="xs" disabled={!!undo.off} title={undo.off} onClick={() => undo.run(version)} aria-label={`Put back ${version.path}`}><Undo2 className="size-3.5" strokeWidth={1.75} aria-hidden="true" />Put back</Button>
              )}
            </p>
          )}
          <div ref={page} aria-label="File contents" role="group" className={cn("min-h-0 flex-1 overflow-auto px-5 py-5", kind === "doc" && !lines ? "bg-board" : "")}>
            {kind === "doc" && !lines && words ? <div className="mx-auto max-w-[800px] rounded-lg border border-hairline bg-surface px-10 py-8 shadow-card max-sm:px-5 max-sm:py-5">{body}</div> : body}
            {marked && <p className="sr-only" role="note">Changes are marked: added is underlined, removed is struck through.</p>}
          </div>
        </>
      )}
    </div>
  );
}

function Tool({ label, Icon, width, children }: { label: string; Icon: LucideIcon; width?: string; children: (close: () => void) => ReactNode }) {
  return (
    <PopMenu label={label} width={width} align="right" className="flex h-8 items-center gap-1.5 rounded-lg px-2 text-sm text-ink-2 hover:bg-board hover:text-ink" trigger={<><Icon className="size-4 text-icon" strokeWidth={1.75} aria-hidden="true" />{label}</>}>
      {children}
    </PopMenu>
  );
}
