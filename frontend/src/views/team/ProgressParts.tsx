// Fleet's progress tab, in Ergon's words: questions waiting on the person, a visual reel of what the team saw
// (scrub + before/after compare) and plain check chips. All derived from the team's own board; nothing is preset.
import { AlertCircle, Image as ImageIcon, Maximize2, MessageSquare } from "lucide-react";
import { useState, type FormEvent } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { SectionTitle } from "@/parts";
import { scrubUserText, type SwarmBoardMessage, type SwarmCapture, type SwarmMember } from "@/lib/v050";
import { HelperAvatar } from "./HelperAvatar";
import { cleanUpdate, timeAgo } from "./humanize";

const TO_PERSON = /^@(you|user|person|manager|boss)\b/i;

/** A helper's question that nobody has answered yet: addressed to the person, or kind "question" / [blocked]. */
export function openQuestions(board: SwarmBoardMessage[]): SwarmBoardMessage[] {
  return board.filter((m, i) => {
    if (m.agent === "coordinator" && !TO_PERSON.test(m.text)) return false;
    if (!(m.kind === "question" || TO_PERSON.test(m.text) || /\[blocked\]/i.test(m.text))) return false;
    return !board.slice(i + 1).some((later) => new RegExp(`^@${m.agent}\\b`, "i").test(later.text));
  });
}

export function NeedsYourCall({ items, members, onAnswer }: { items: SwarmBoardMessage[]; members: SwarmMember[]; onAnswer: (agent: string, text: string) => Promise<void> }) {
  const [drafts, setDrafts] = useState<Record<number, string>>({});
  const [sending, setSending] = useState<number | null>(null);
  if (!items.length) return null;
  const send = async (e: FormEvent, m: SwarmBoardMessage) => {
    e.preventDefault();
    const text = (drafts[m.seq] || "").trim();
    if (!text || sending !== null) return;
    setSending(m.seq);
    await onAnswer(m.agent, text);
    setDrafts((d) => ({ ...d, [m.seq]: "" }));
    setSending(null);
  };
  return (
    <section aria-label="Needs your call" className="flex flex-col gap-2.5">
      <SectionTitle icon={MessageSquare} title="Needs your call" count={items.length} />
      <ul className="divide-y divide-hairline overflow-hidden rounded-card border border-warning/40 bg-surface shadow-card">
        {items.slice(0, 3).map((m) => (
          <li key={m.seq} className="flex flex-col gap-3 px-4 py-3.5">
            <div className="flex items-start gap-3">
              <HelperAvatar name={m.agent} role={members.find((x) => x.name === m.agent)?.role ?? ""} size={32} />
              <div className="min-w-0 flex-1">
                <p className="text-base font-medium text-ink">{m.agent}</p>
                <p className="mt-0.5 break-words text-[15px] text-ink-2 [overflow-wrap:anywhere]">{cleanUpdate(m.text.replace(TO_PERSON, ""))}</p>
              </div>
            </div>
            <form onSubmit={(e) => void send(e, m)} className="flex min-w-0 items-center gap-2">
              <Input value={drafts[m.seq] || ""} onChange={(e) => setDrafts((d) => ({ ...d, [m.seq]: e.target.value }))} aria-label={`Answer ${m.agent}`} placeholder="Type your answer…" disabled={sending === m.seq} className="min-w-0 flex-1" />
              <Button type="submit" size="sm" loading={sending === m.seq} disabled={!(drafts[m.seq] || "").trim()}>Answer</Button>
            </form>
          </li>
        ))}
      </ul>
    </section>
  );
}

/** What the team saw, newest first; scrub back through earlier captures or compare the first with the latest. */
export function VisualProgress({ captures }: { captures: SwarmCapture[] }) {
  const [pick, setPick] = useState<number | null>(null);
  const [compare, setCompare] = useState(false);
  const [split, setSplit] = useState(50);
  if (!captures.length) return null;
  const last = captures.length - 1;
  const idx = Math.min(last, Math.max(0, pick ?? last));
  const cur = captures[idx]!;
  const first = captures[0]!;
  return (
    <section className="flex flex-col gap-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <SectionTitle icon={ImageIcon} title="What the team sees" count={captures.length} />
        <div className="flex items-center gap-1.5">
          {captures.length > 1 && (
            <Button variant={compare ? "secondary" : "outline"} size="sm" aria-pressed={compare} onClick={() => setCompare((v) => !v)}>{compare ? "Hide compare" : "Compare"}</Button>
          )}
          <Button variant="ghost" size="sm" onClick={() => window.open(cur.url, "_blank", "noopener")}><Maximize2 className="size-3.5" strokeWidth={1.5} aria-hidden="true" />Expand</Button>
        </div>
      </div>
      <div className="flex flex-col gap-2.5 rounded-card border border-hairline bg-surface p-3 shadow-card">
        {compare ? (
          <>
            <div className="relative aspect-[16/10] w-full overflow-hidden rounded-md bg-board">
              <img src={first.url} alt="Earlier capture" className="absolute inset-0 size-full object-contain" />
              <div className="absolute inset-0 overflow-hidden" style={{ clipPath: `inset(0 ${100 - split}% 0 0)` }}>
                <img src={captures[last]!.url} alt="Latest capture" className="size-full bg-board object-contain" />
              </div>
              <span className="absolute left-2 top-2 rounded-full bg-surface/90 px-2 py-0.5 text-[13px] font-medium text-ink">Earlier</span>
              <span className="absolute right-2 top-2 rounded-full bg-ink px-2 py-0.5 text-[13px] font-medium text-canvas">Now</span>
            </div>
            <input type="range" min={0} max={100} value={split} aria-label="Compare earlier and latest capture" onChange={(e) => setSplit(Number(e.target.value))} />
          </>
        ) : (
          <>
            <img src={cur.url} alt={scrubUserText(cur.caption || "Capture")} className="aspect-[16/10] w-full rounded-md border border-hairline bg-board object-contain" />
            {captures.length > 1 && (
              <input type="range" min={0} max={last} step={1} value={idx} aria-label="Scrub through captures" onChange={(e) => setPick(Number(e.target.value) === last ? null : Number(e.target.value))} />
            )}
          </>
        )}
        <div className="flex items-center justify-between gap-2 text-[15px]">
          <p className="min-w-0 flex-1 truncate text-ink-2">{scrubUserText(cur.caption || "")}</p>
          <span className="shrink-0 text-[13px] tabular-nums text-ink-2">{timeAgo(cur.ts_ms)} · {idx + 1} / {captures.length}</span>
        </div>
      </div>
    </section>
  );
}

/** Quiet state chips: how many finished, and whether a checker has looked. Hidden until a helper has finished. */
export function CheckChips({ members, board }: { members: SwarmMember[]; board: SwarmBoardMessage[] }) {
  const helpers = members.filter((m) => m.role !== "coordinator" && m.name !== "coordinator");
  const finished = helpers.filter((m) => m.state === "done").length;
  if (!helpers.length) return null;
  const checkers = helpers.filter((m) => m.role === "verifier" || /verif|check|review/i.test(m.name));
  const checked = board.some((m) => /\[verified\]/i.test(m.text));
  const chip = "inline-flex items-center gap-1.5 rounded-full border border-hairline bg-surface px-2.5 py-1 text-[13px] text-ink-2";
  return (
    <div className="flex flex-wrap items-center gap-1.5" aria-label="Team status">
      <span className={chip}>{finished} of {helpers.length} helpers finished</span>
      {checkers.length > 0 && <span className={chip}>{checked ? "Checked by a second helper" : "Not checked yet"}</span>}
      {board.some((m) => /\[blocked\]/i.test(m.text)) && <span className={chip}><AlertCircle className="size-3.5" strokeWidth={1.75} aria-hidden="true" />Someone is stuck</span>}
    </div>
  );
}

