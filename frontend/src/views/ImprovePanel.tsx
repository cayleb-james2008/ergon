import { useCallback, useEffect, useState } from "react";
import { BookOpen, Lightbulb } from "lucide-react";
import { SectionTitle } from "@/parts";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { actOnProposal, getImprove, getLibraryCare, restoreLibraryItem, setAutoPropose, type ImproveOverview, type LibraryCare } from "@/lib/api";

const WORDS: Record<string, string> = {
  proposed: "Being tested", ready: "Waiting for you", failed: "Tested, did not help", canary: "Trying with a few people",
  adopted: "In use", undone: "Undone", denied: "Declined", accepted: "Sent to the Ergon team", expired: "Expired",
};

const CARED: Record<string, string> = {
  library_rested: "Set aside", library_shared: "Shared with everyone", library_unshared: "No longer shared with everyone",
  library_undone: "Went back to the earlier version", library_restored: "Brought back",
};

/** What the shared library changed by itself, with a way back. */
function LibraryChanges() {
  const [care, setCare] = useState<LibraryCare | null>(null);
  useEffect(() => { void getLibraryCare().then((r) => { if (r.ok) setCare(r.data); }); }, []);
  if (!care?.changes.length) return null;
  const back = async (id: string) => {
    const res = await restoreLibraryItem(id);
    if (res.ok) setCare(res.data);
    else toast.error(res.error || "That did not work.");
  };
  const latest = [...new Map(care.changes.map((c) => [c.id, c])).values()].reverse().slice(0, 8);
  return (
    <section aria-label="What the library changed" className="flex min-w-0 flex-col gap-2" data-testid="library-changes">
      <SectionTitle icon={BookOpen} title="What the library changed" />
      <ul className="divide-y divide-hairline rounded-xl border border-hairline bg-surface">
        {latest.map((c) => {
          const rested = care.resting.some((i) => i.id === c.id);
          return (
            <li key={c.id} className="flex min-w-0 flex-wrap items-center justify-between gap-3 px-4 py-3.5">
              <div className="min-w-0">
                <p className="text-[15px] leading-[22px] text-ink">{c.name}</p>
                <p className="text-sm text-ink-2">{CARED[c.what] ?? c.what}: {c.why}</p>
              </div>
              {(rested || care.shared.some((i) => i.id === c.id)) && (
                <Button size="sm" variant="outline" onClick={() => void back(c.id)}>{rested ? "Bring back" : "Undo"}</Button>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}

const FIRST = /^Ergon this week: (\d+) change\(s\) proposed, (\d+) adopted, (\d+) declined, (\d+) undone\.\s*/;
const CALM = "Ergon is watching for ways to help. Nothing proposed yet.";
/** The server's first line is a row of counts: say only the non-zero ones, in words. */
function tidy(text: string) {
  const m = FIRST.exec(text);
  if (!m) return text;
  const [proposed, adopted, declined, undone] = m.slice(1).map(Number);
  const parts = [
    proposed && `${proposed} ${proposed === 1 ? "change" : "changes"} proposed`,
    adopted && `${adopted} adopted`, declined && `${declined} declined`, undone && `${undone} undone`,
  ].filter(Boolean);
  const rest = text.slice(m[0].length);
  const head = parts.length ? `${parts.join(", ")}.` : CALM;
  return [head, rest].filter(Boolean).join("\n");
}

/** "Ergon this week": the weekly page and the list of suggestions, with a yes, a no and an undo. */
export function ImprovePanel() {
  const [data, setData] = useState<ImproveOverview | null>(null);
  const [busy, setBusy] = useState("");

  const load = useCallback(async () => {
    const res = await getImprove();
    if (res.ok) setData(res.data);
  }, []);
  useEffect(() => { void load(); }, [load]);

  const act = async (id: string, action: "approve" | "deny" | "undo") => {
    setBusy(id);
    const res = await actOnProposal(id, action);
    setBusy("");
    if (!res.ok) toast.error(res.error || "That did not work.");
    void load();
  };

  if (!data) return null;
  const shown = data.proposals.filter((p) => !["expired", "denied"].includes(p.status)).slice(0, 8);
  // "Got better" only when a change was really taken on.
  const title = data.report.adopted ? "Ergon got better this week" : "Ergon this week";
  return (
    <section aria-label={title} className="flex min-w-0 flex-col gap-2" data-testid="improve-panel">
      <SectionTitle icon={Lightbulb} title={title} />
      <div className="min-w-0 rounded-xl border border-hairline bg-surface p-4">
        <p className="max-w-[65ch] whitespace-pre-line text-[15px] leading-[22px] text-ink">{tidy(data.report.text)}</p>
        {data.report.paused && <p className="mt-2 text-sm text-ink-2">Improvements are paused.</p>}
        <p className="mt-2 flex max-w-[65ch] flex-wrap items-center gap-2 text-sm text-ink-2">
          {data.report.auto_propose ? "Ergon looks for improvements by itself. It asks before changing its own wording, and lists what it changed in the shared library." : "Ergon is not looking for improvements by itself."}
          <Button size="sm" variant="outline" onClick={() => void setAutoPropose(!data.report.auto_propose).then(load)}>
            {data.report.auto_propose ? "Turn off" : "Turn on"}
          </Button>
        </p>
      </div>
      {shown.length > 0 && (
        <ul className="flex flex-col gap-2">
          {shown.map((p) => (
            <li key={p.id} data-status={p.status} className="flex min-w-0 flex-wrap items-center justify-between gap-3 rounded-xl border border-hairline bg-surface p-4">
              <div className="min-w-0">
                <p className="text-[15px] leading-[22px] text-ink">{p.title}</p>
                <p className="text-sm text-ink-2">{WORDS[p.status] ?? p.status}{p.result?.reason ? `. ${p.result.reason}` : ""}</p>
              </div>
              <div className="flex gap-2">
                {p.status === "ready" && (<>
                  <Button size="sm" loading={busy === p.id} onClick={() => void act(p.id, "approve")}>Yes, try it</Button>
                  <Button size="sm" variant="outline" onClick={() => void act(p.id, "deny")}>No thanks</Button>
                </>)}
                {(p.status === "adopted" || p.status === "canary") && (
                  <Button size="sm" variant="outline" loading={busy === p.id} onClick={() => void act(p.id, "undo")}>Undo</Button>
                )}
              </div>
            </li>
          ))}
        </ul>
      )}
      <LibraryChanges />
    </section>
  );
}
