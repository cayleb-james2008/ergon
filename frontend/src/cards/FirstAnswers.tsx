import { ArrowRight, Bell, Check, CircleCheck } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Pill } from "@/components/kibo-ui/pill";
import { SlidingNumber } from "@/components/ui/sliding-number";
import { Tag } from "@/parts";
import { cn } from "@/lib/utils";

export type FirstNeed = {
  id: string;
  title: string;
  detail: string;
  action: string;
  onAction: () => void;
  source?: "live" | "unavailable";
};

export type FirstDone = {
  id: string;
  title: string;
  date: string;
  check: "Passed" | "Not checked" | "Needs review";
  owner?: string;
  source?: "live" | "unavailable";
};

export type FirstCost = {
  spentUsd: number;
  runs: number;
  accepted: number;
  budgetUsd: number;
  modeledUsd: number;
  source?: "live" | "unavailable";
};

export function plainDate(value?: number | string): string {
  const match = String(value ?? "").match(/20\d\d-\d\d-\d\d/);
  if (match) {
    return new Date(match[0] + "T12:00:00Z").toLocaleDateString("en-US", {
      month: "short", day: "numeric", year: "numeric", timeZone: "UTC",
    });
  }
  if (typeof value === "number" && value > 0) {
    return new Date(value).toLocaleDateString("en-US", {
      month: "short", day: "numeric", year: "numeric", timeZone: "UTC",
    });
  }
  return "Date not recorded";
}

const money = (n: number) =>
  new Intl.NumberFormat("en-US", { style: "currency", currency: "USD", maximumFractionDigits: 2 }).format(
    Number.isFinite(n) ? n : 0
  );

/** Big count in a tinted disc: the answer reads before the words do. */
function Stat({ n, icon: Icon, tone, label }: { n: number; icon: typeof Bell; tone: "warn" | "ok"; label: string }) {
  return (
    <div className="flex items-center gap-3">
      <span
        aria-hidden="true"
        className={cn(
          "grid size-10 shrink-0 place-items-center rounded-full",
          tone === "warn" ? "bg-[var(--pill-warn-bg)] text-[var(--pill-warn-fg)]" : "bg-[var(--pill-active-bg)] text-[var(--pill-active-fg)]"
        )}
      >
        <Icon className="size-5" strokeWidth={1.5} />
      </span>
      <span className="flex items-baseline gap-2">
        <span className="text-3xl font-semibold tabular-nums text-ink">{n}</span>
        <span className="text-ui font-medium text-ink">{label}</span>
      </span>
    </div>
  );
}

export function FirstAnswers({
  needs,
  done,
  cost,
  owner,
  agentName,
  onAsk,
}: {
  needs: FirstNeed[];
  done: FirstDone[];
  /** Company spend and value; the management console passes it, the employee screen does not. */
  cost?: FirstCost;
  owner: string;
  agentName: string;
  onAsk: () => void;
}) {
  const openNeeds = needs.slice(0, 3);
  const agent = agentName.charAt(0).toUpperCase() + agentName.slice(1);

  return (
    <section aria-label="Today at a glance" className="flex min-w-0 flex-col gap-2 sm:gap-3">
      <div className="flex min-w-0 flex-wrap items-end justify-between gap-3">
        <div className="min-w-0">
          <h1 className="text-title font-medium text-ink">Your work today, {owner}</h1>
        </div>
        <Button type="button" onClick={onAsk} className="shrink-0">
          Ask {agentName} for something
          <ArrowRight className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
        </Button>
      </div>

      <div
        className={cn(
          "grid min-w-0 gap-2 sm:gap-3",
          cost
            ? "lg:grid-cols-[minmax(0,1.25fr)_minmax(0,1fr)_minmax(0,0.95fr)]"
            : "sm:grid-cols-2"
        )}
      >
        <article
          aria-labelledby="first-needs-heading"
          data-answers="1"
          className="flex min-w-0 flex-col gap-1.5 rounded-lg border border-hairline bg-surface p-3 shadow-card sm:gap-2 sm:p-4"
        >
          <h2 id="first-needs-heading" className="sr-only">Needs you now</h2>
          <Stat n={needs.length} icon={needs.length ? Bell : CircleCheck} tone={needs.length ? "warn" : "ok"} label="need you now" />
          {openNeeds.length === 0 ? (
            <p className="text-sm text-ink-2">{agent} is on it.</p>
          ) : (
            <ol className="flex min-w-0 flex-col gap-2">
              {openNeeds.map((n, i) => (
                <li key={n.id} className="flex min-w-0 items-start gap-2">
                  <span className="mt-0.5 font-mono text-xs tabular-nums text-ink-2">{i + 1}</span>
                  <div className="min-w-0 flex-1">
                    <div className="flex min-w-0 flex-wrap items-center gap-1.5">
                      <span className="text-sm font-medium text-ink">{n.title}</span>
                    </div>
                    <p className="hidden text-xs text-ink-2 sm:block">{n.detail}</p>
                  </div>
                  <Button
                    type="button"
                    size="xs"
                    className="shrink-0"
                    onClick={n.onAction}
                  >
                    {n.action}
                  </Button>
                </li>
              ))}
            </ol>
          )}
        </article>

        <article
          aria-labelledby="first-done-heading"
          data-answers="2"
          className="flex min-w-0 flex-col gap-1.5 rounded-lg border border-hairline bg-surface p-3 shadow-card sm:gap-2 sm:p-4"
        >
          <h2 id="first-done-heading" className="sr-only">Agent work since you last looked</h2>
          <Stat n={done.length} icon={CircleCheck} tone="ok" label="finished since you looked" />
          {done.length === 0 && (
            <p className="text-sm text-ink-2">Finished work shows up here.</p>
          )}
          <ul className="flex min-w-0 flex-col gap-2">
            {done.slice(0, 3).map((d) => (
              <li key={d.id} className="flex min-w-0 items-start justify-between gap-2">
                <div className="min-w-0">
                  <div className="truncate text-sm text-ink">{d.title}</div>
                  <div className="font-mono text-xs tabular-nums text-ink-2">
                    {d.date}
                    {d.owner ? " · " + d.owner : ""}
                  </div>
                </div>
                <Pill
                  className={cn(
                    "h-6 shrink-0 px-2 text-xs",
                    d.check === "Passed" ? "text-ink" : "text-ink-2"
                  )}
                >
                  {d.check === "Passed" ? <Check className="size-3" strokeWidth={1.5} aria-hidden="true" /> : null}
                  {d.check}
                </Pill>
              </li>
            ))}
          </ul>
        </article>

        {cost && (
          <article
            aria-labelledby="first-cost-heading"
            data-answers="3"
            className="flex min-w-0 flex-col gap-1.5 rounded-lg border border-hairline bg-surface p-3 shadow-card sm:gap-2 sm:p-4"
          >
            <h2 id="first-cost-heading" className="text-ui font-medium text-ink">
              Cost and modeled value
            </h2>
            {cost.source === "unavailable" ? (
              <p className="text-sm text-ink-2">Cost information is not available yet.</p>
            ) : (
              <>
                <div className="flex items-end gap-2">
                  <span className="flex items-center text-2xl font-semibold tabular-nums text-ink">
                    $<SlidingNumber value={cost.spentUsd} />
                  </span>
                  <span className="pb-1 text-xs text-ink-2">spent, {cost.runs} runs</span>
                </div>
                <div className="flex flex-wrap items-center gap-1.5">
                  <Tag k="neutral">MODELED</Tag>
                  <span className="text-sm font-medium tabular-nums text-ink">{money(cost.modeledUsd)}</span>
                  <span className="text-xs text-ink-2">value, estimated at $150 per accepted result</span>
                </div>
              </>
            )}
          </article>
        )}
      </div>
    </section>
  );
}
