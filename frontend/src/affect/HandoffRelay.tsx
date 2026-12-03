import { Check, Circle } from "lucide-react";
import { Spinner } from "@/components/ui/spinner";
import { cn } from "@/lib/utils";
import type { LiveRunStep } from "@/lib/api";

export type RelayStage = {
  id: string;
  label: string;
  state: "done" | "active" | "pending";
};

function deriveStages(steps: LiveRunStep[], allDone: boolean): RelayStage[] {
  const hasTools = steps.length > 0;
  const anyRunning = steps.some((s) => s.status === "running");
  const hasVerifyOrDoc = steps.some((s) => {
    const t = `${s.tool} ${s.label} ${s.raw}`.toLowerCase();
    return t.includes("verify") || t.includes("check") || t.includes("write") || t.includes("save") || t.includes("export");
  });

  if (allDone) {
    return [
      { id: "understand", label: "Understand", state: "done" },
      { id: "tools", label: "Workspace tools", state: "done" },
      { id: "verify", label: "Verify", state: "done" },
      { id: "deliver", label: "Deliver", state: "done" },
    ];
  }

  return [
    { id: "understand", label: "Understand", state: hasTools ? "done" : "active" },
    { id: "tools", label: "Workspace tools", state: hasTools ? (hasVerifyOrDoc && !anyRunning ? "done" : "active") : "pending" },
    { id: "verify", label: "Verify", state: hasVerifyOrDoc ? (anyRunning ? "active" : "done") : "pending" },
    { id: "deliver", label: "Deliver", state: "pending" },
  ];
}

/**
 * affectUI-inspired 4-stage horizontal agent relay indicator inside LiveRunTimeline.
 */
export function HandoffRelay({
  steps,
  allDone = false,
}: {
  steps: LiveRunStep[];
  allDone?: boolean;
}) {
  const stages = deriveStages(steps, allDone);

  return (
    <div
      data-handoff-relay
      aria-label="Execution stage relay"
      className="flex items-center gap-1.5 overflow-x-auto pb-0.5"
    >
      {stages.map((st, idx) => (
        <div key={st.id} className="flex shrink-0 items-center gap-1.5">
          <span
            data-relay-pill
            className={cn(
              "inline-flex min-h-7 items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-xs font-medium",
              st.state === "active"
                ? "border-blue/40 bg-blue-soft text-ink"
                : st.state === "done"
                  ? "border-hairline bg-board text-ink-2"
                  : "border-hairline/70 bg-surface text-ink-2",
            )}
          >
            {st.state === "done" ? (
              <Check className="size-3.5 shrink-0 text-dot-green" strokeWidth={2} aria-hidden />
            ) : st.state === "active" ? (
              <Spinner className="size-3.5 shrink-0 text-blue" />
            ) : (
              <Circle className="size-3 shrink-0 text-ink-2" strokeWidth={1.5} aria-hidden />
            )}
            <span>{st.label}</span>
          </span>
          {idx < stages.length - 1 && (
            <span
              aria-hidden
              className={cn(
                "h-px w-3 shrink-0",
                st.state === "done" ? "bg-dot-green/50" : st.state === "active" ? "bg-blue/60" : "bg-hairline",
              )}
            />
          )}
        </div>
      ))}
    </div>
  );
}
