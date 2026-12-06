import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Illo } from "@/components/illos/Illo";
import { confirmRecoverySaved, getBoxWatch, type BoxWatch, type WatchStatus } from "@/lib/api";
import { cn } from "@/lib/utils";

const DOT: Record<WatchStatus, string> = { ok: "bg-dot-green", warn: "bg-dot-amber", bad: "bg-dot-red", na: "bg-track" };
const WORD: Record<WatchStatus, string> = { ok: "All good", warn: "Needs a look", bad: "Needs attention", na: "Not covered" };
const COVER = { covered: ["Covered", "bg-dot-green"], partly: ["Partly", "bg-dot-amber"], not_covered: ["Not covered", "bg-track"] } as const;
const HEADLINE: Record<WatchStatus, string> = {
  ok: "The box is healthy",
  warn: "The box needs a look",
  bad: "The box needs attention",
  na: "The box",
};

/** One screen for the admin: green, amber or red for everything Ergon can see about the machine it runs on. */
export function BoxWatchPanel() {
  const [watch, setWatch] = useState<BoxWatch | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setBusy(true);
    const res = await getBoxWatch();
    setBusy(false);
    if (res.ok) setWatch(res.data);
    else toast.error(res.error || "Could not load the box health.");
  }, []);

  useEffect(() => {
    void load();
    const t = window.setInterval(() => void load(), 60_000);
    return () => window.clearInterval(t);
  }, [load]);

  const saveRecovery = async () => {
    setBusy(true);
    const res = await confirmRecoverySaved();
    setBusy(false);
    if (res.ok) setWatch(res.data);
    else toast.error(res.error || "Could not save that.");
  };

  if (!watch) return <p className="text-sm text-ink-3">Loading…</p>;
  const seen = watch.checks.filter((c) => c.status !== "na");
  const blind = watch.checks.filter((c) => c.status === "na");

  return (
    <section className="flex min-w-0 flex-col gap-4" data-testid="box-watch" data-status={watch.status}>
      <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-hairline bg-surface p-4">
        <div className="flex items-center gap-3">
          <span aria-hidden className={cn("size-4 rounded-full", DOT[watch.status])} />
          <div>
            <h2 className="text-lg font-medium text-ink" role="status">{HEADLINE[watch.status]}</h2>
            <p className="text-xs text-ink-3">Checked just now, and again every few minutes. Nothing here sends email or messages anyone but you.</p>
          </div>
        </div>
        <Button size="sm" variant="outline" loading={busy} onClick={() => void load()}>Check now</Button>
      </div>

      <ul className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-3">
        {seen.map((c) => (
          <li key={c.id} data-check={c.id} data-status={c.status} className="flex min-w-0 flex-col gap-1 rounded-xl border border-hairline bg-surface p-4">
            <div className="flex items-center justify-between gap-2 text-xs text-ink-2">
              <span>{c.title}</span>
              <span className="inline-flex items-center gap-1.5">
                <span aria-hidden className={cn("size-2 rounded-full", DOT[c.status])} />
                {WORD[c.status]}
              </span>
            </div>
            <div className="font-mono text-2xl font-medium text-ink">{c.big}</div>
            <p className="text-xs text-ink-3">{c.detail}</p>
            {c.id === "recovery" && c.status === "warn" && c.big !== "Cannot read" && (
              <Button size="sm" variant="outline" className="mt-2 self-start" loading={busy} onClick={() => void saveRecovery()}>
                I've saved the recovery code
              </Button>
            )}
          </li>
        ))}
      </ul>

      <div className="flex flex-col gap-2 rounded-xl border border-hairline bg-surface p-4" data-testid="it-desk">
        <div>
          <h3 className="text-ui font-medium text-ink">What the IT job covers</h3>
          <p className="text-xs text-ink-3">Where Ergon stands today, area by area. Nothing is marked covered unless it really is.</p>
        </div>
        <ul className="flex flex-col divide-y divide-hairline">
          {watch.it_desk.map((r) => (
            <li key={r.area} data-area={r.area} data-cover={r.status} className="flex flex-wrap items-start gap-x-4 gap-y-1 py-2 text-sm">
              <span className="w-56 shrink-0 font-medium text-ink">{r.area}</span>
              <span className="inline-flex w-28 shrink-0 items-center gap-1.5 text-xs text-ink-2">
                <span aria-hidden className={cn("size-2 rounded-full", COVER[r.status][1])} />
                {COVER[r.status][0]}
              </span>
              <span className="min-w-0 flex-1 text-ink-2">{r.detail}</span>
            </li>
          ))}
        </ul>
      </div>

      {blind.length > 0 && (
        <div className="flex flex-col gap-2 rounded-xl border border-hairline bg-surface p-4">
          <h3 className="text-ui font-medium text-ink">What Ergon cannot see</h3>
          <div className="flex flex-wrap items-center gap-4">
            <div className="w-28 shrink-0"><Illo name="inbox" /></div>
            <ul className="flex min-w-0 flex-1 flex-col gap-2">
              {blind.map((c) => (
                <li key={c.id} data-check={c.id} data-status="na" className="text-sm">
                  <span className="font-medium text-ink">{c.title}.</span> <span className="text-ink-2">{c.detail}</span>
                </li>
              ))}
            </ul>
          </div>
        </div>
      )}
    </section>
  );
}
