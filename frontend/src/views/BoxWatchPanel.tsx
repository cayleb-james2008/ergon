import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Activity, AlertTriangle, ArchiveRestore, CheckCircle2, ChevronDown, DatabaseBackup, EyeOff, HardDrive, KeyRound, Lock, MemoryStick, MinusCircle, RefreshCw, ShieldCheck, XCircle, type LucideIcon } from "lucide-react";
import { confirmProviderNoTraining, confirmRecoverySaved, getBoxWatch, type BoxWatch, type WatchStatus } from "@/lib/api";
import { cn } from "@/lib/utils";

const STATUS_ICON: Record<WatchStatus, { Icon: LucideIcon; tone: string }> = {
  ok: { Icon: CheckCircle2, tone: "text-pill-active-fg" },
  warn: { Icon: AlertTriangle, tone: "text-pill-warn-fg" },
  bad: { Icon: XCircle, tone: "text-destructive-foreground" },
  na: { Icon: MinusCircle, tone: "text-ink-3" },
};
const WORD: Record<WatchStatus, string> = { ok: "All good", warn: "Needs a look", bad: "Needs attention", na: "Not covered" };
const COVER = {
  covered: { label: "Covered", Icon: CheckCircle2, tone: "text-pill-active-fg" },
  partly: { label: "Partly", Icon: AlertTriangle, tone: "text-pill-warn-fg" },
  not_covered: { label: "Not covered", Icon: MinusCircle, tone: "text-ink-3" },
} as const;
const ICON: Record<string, LucideIcon> = { backup: DatabaseBackup, restore: ArchiveRestore, disk: HardDrive, memory: MemoryStick, update: RefreshCw, signins: KeyRound, cert: Lock, recovery: ShieldCheck, provider: EyeOff };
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
  const [open, setOpen] = useState<boolean | null>(null);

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

  const confirm = async (ask: typeof confirmRecoverySaved) => {
    setBusy(true);
    const res = await ask();
    setBusy(false);
    if (res.ok) setWatch(res.data);
    else toast.error(res.error || "Could not save that.");
  };

  if (!watch) return <p className="text-[15px] leading-[22px] text-ink-2">Loading…</p>;
  const rank = { bad: 0, warn: 1, ok: 2, na: 3 };
  const seen = watch.checks.filter((c) => c.status !== "na").sort((a, b) => rank[a.status] - rank[b.status]);
  const fine = watch.status === "ok";
  const expanded = open ?? !fine;
  const blind = watch.checks.filter((c) => c.status === "na");

  return (
    <section className="flex min-w-0 flex-col gap-4" data-testid="box-watch" data-status={watch.status}>
      <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-hairline bg-surface p-4">
        <div className="flex items-center gap-3">
          <ShieldCheck aria-hidden className={cn("size-7 shrink-0", watch.status === "ok" ? "text-pill-active-fg" : "text-pill-warn-fg")} strokeWidth={1.75} />
          <div>
            <h3 className="text-[15px] leading-[22px] font-medium text-ink" role="status">{HEADLINE[watch.status]}</h3>
            <p className="text-sm text-ink-2">{seen.filter((c) => c.status === "ok").length} of {seen.length} checks fine</p>
          </div>
        </div>
        <div className="flex items-center gap-2">
          <Button size="sm" variant="ghost" aria-expanded={expanded} onClick={() => setOpen(!expanded)}>
            {expanded ? "Hide details" : "See details"}
            <ChevronDown aria-hidden className={cn("size-4 transition-transform duration-(--dur-press) ease-(--ease-house) motion-reduce:transition-none", expanded && "rotate-180")} strokeWidth={1.75} />
          </Button>
          <Button size="sm" variant="outline" loading={busy} onClick={() => void load()}>Check now</Button>
        </div>
      </div>

      {expanded && (<>

      <ul className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-3">
        {seen.map((c) => {
          const Icon = ICON[c.id] ?? Activity;
          const StatusIcon = STATUS_ICON[c.status].Icon;
          return (
          <li key={c.id} data-check={c.id} data-status={c.status} className="flex min-w-0 flex-col gap-1 rounded-xl border border-hairline bg-surface p-4">
            <div className="flex items-center justify-between gap-2 text-sm text-ink-2">
              <span className="flex min-w-0 items-center gap-2"><Icon className="size-4 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />{c.title}</span>
              <span className="inline-flex shrink-0 items-center gap-1.5">
                <StatusIcon aria-hidden="true" className={cn("size-3.5 shrink-0", STATUS_ICON[c.status].tone)} strokeWidth={1.75} />
                {WORD[c.status]}
              </span>
            </div>
            <div className="text-[15px] leading-[22px] font-medium text-ink tabular-nums">{c.big}</div>
            <p className="text-sm text-ink-2">{c.detail}</p>
            {c.id === "recovery" && c.status === "warn" && c.big !== "Cannot read" && (
              <Button size="sm" variant="outline" className="mt-2 self-start" loading={busy} onClick={() => void confirm(confirmRecoverySaved)}>
                I've saved the recovery code
              </Button>
            )}
            {c.id === "provider" && c.status === "warn" && (
              <Button size="sm" variant="outline" className="mt-2 self-start" loading={busy} onClick={() => void confirm(confirmProviderNoTraining)}>
                Data training is off
              </Button>
            )}
          </li>
          );
        })}
      </ul>

      <div className="flex flex-col gap-2 rounded-xl border border-hairline bg-surface p-4" data-testid="it-desk">
        <div>
          <h3 className="text-base font-medium text-ink">What Ergon looks after</h3>
          <p className="text-sm text-ink-2">Area by area. Nothing is marked covered unless it really is.</p>
        </div>
        <ul className="flex flex-col divide-y divide-hairline">
          {watch.it_desk.map((r) => {
            const cover = COVER[r.status];
            const CoverIcon = cover.Icon;
            return (
              <li key={r.area} data-area={r.area} data-cover={r.status} className="flex flex-wrap items-start gap-x-4 gap-y-1 py-2 text-sm">
                <span className="w-56 shrink-0 font-medium text-ink">{r.area}</span>
                <span className="inline-flex w-28 shrink-0 items-center gap-1.5 text-sm text-ink-2">
                  <CoverIcon aria-hidden="true" className={cn("size-3.5 shrink-0", cover.tone)} strokeWidth={1.75} />
                  {cover.label}
                </span>
                <span className="min-w-0 flex-1 text-ink-2">{r.detail}</span>
              </li>
            );
          })}
        </ul>
      </div>

      {blind.length > 0 && (
        <div className="flex flex-col gap-2 rounded-xl border border-hairline bg-surface p-4">
          <h3 className="flex items-center gap-2 text-base font-medium text-ink"><EyeOff className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />What Ergon cannot see</h3>
          <div>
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
      </>)}
    </section>
  );
}
