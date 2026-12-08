import { Button } from "@/components/ui/button";
import { PhasePill } from "@/parts";
import { scrubUserText } from "@/lib/v050";
import type { Routine } from "@/lib/api";

/** "every 1h" reads "every hour", "every 7d" reads "every week"; anything else is shown as the server says it. */
function plainSchedule(label: string): string {
  const m = /^every (\d+)([mhd])$/.exec(label);
  if (!m) return label;
  const n = Number(m[1]);
  if (m[2] === "d" && n % 7 === 0) return n === 7 ? "every week" : `every ${n / 7} weeks`;
  const unit = { m: "minute", h: "hour", d: "day" }[m[2] as "m" | "h" | "d"];
  return n === 1 ? `every ${unit}` : `every ${n} ${unit}s`;
}

function when(ms: number): string {
  return new Date(ms).toLocaleString([], { weekday: "short", hour: "numeric", minute: "2-digit" });
}

/** One repeating job on the Track work list: what it is, how often, when next, and a Pause/Resume. */
export function RepeatingRow({ r, onToggle }: { r: Routine; onToggle: (r: Routine) => void }) {
  const failed = r.last_status === "error";
  const parts = [
    r.company ? "Company" : null,
    plainSchedule(r.cadence_label || r.schedule),
    !r.enabled ? "paused" : r.next_run_ms ? `next ${when(r.next_run_ms)}` : null,
    failed ? "last run failed" : null,
  ].filter(Boolean);
  return (
    <li className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-3 text-[15px]">
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-2">
          <span className="font-medium text-ink">{scrubUserText(r.name)}</span>
          <PhasePill phase={r.enabled ? "Repeating" : "Paused"} tone={r.enabled ? "info" : "inactive"} />
        </div>
        <p className="mt-0.5 text-[13px] text-ink-2">{parts.join(" · ")}</p>
      </div>
      <Button variant="ghost" size="xs" onClick={() => onToggle(r)}>
        {r.enabled ? "Pause" : "Resume"}
      </Button>
    </li>
  );
}
