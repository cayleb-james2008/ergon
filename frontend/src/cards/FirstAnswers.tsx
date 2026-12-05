import { useState } from "react";
import { ArrowRight, Check, Lock, TrendingUp } from "lucide-react";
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
  source?: "live" | "demo";
};

export type FirstDone = {
  id: string;
  title: string;
  date: string;
  check: "Passed" | "Not checked" | "Needs review";
  owner?: string;
  source?: "live" | "demo";
};

export type FirstCost = {
  spentUsd: number;
  runs: number;
  accepted: number;
  budgetUsd: number;
  modeledUsd: number;
  source?: "live" | "demo";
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

export function FirstAnswers({
  needs,
  done,
  cost,
  owner,
  donts,
  agentName,
  onAsk,
  blocked,
}: {
  needs: FirstNeed[];
  done: FirstDone[];
  cost: FirstCost;
  owner: string;
  donts: string;
  agentName: string;
  onAsk: () => void;
  blocked: string[];
}) {
  const [handled, setHandled] = useState<string[]>([]);
  const openNeeds = needs.filter((n) => !handled.includes(n.id)).slice(0, 3);

  return (
    <section aria-label="Today at a glance" className="flex min-w-0 flex-col gap-2 sm:gap-3">
      <div className="flex min-w-0 flex-wrap items-end justify-between gap-3">
        <div className="min-w-0">
          <h1 className="text-title font-medium text-ink">Your work today, {owner}</h1>
          <p className="hidden text-sm text-ink-2 sm:block">
            {agentName.charAt(0).toUpperCase() + agentName.slice(1)} works for you. Signed in as {owner}; this view only shows your work.
          </p>
        </div>
        <Button type="button" onClick={onAsk} className="shrink-0">
          Ask {agentName} for something
          <ArrowRight className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
        </Button>
      </div>

      <div className="flex min-w-0 flex-wrap items-center gap-1.5 text-xs text-ink-2">
        <span className="max-w-full whitespace-normal rounded-full border border-hairline bg-surface px-2.5 py-0.5 text-xs text-ink-2">Owner: {owner}</span>
        <span className="max-w-full whitespace-normal rounded-full border border-hairline bg-surface px-2.5 py-0.5 text-xs text-ink-2">Won’t do: {donts}</span>
        {blocked.map((b) => (
          <span
            key={b}
            role="status"
            className="flex min-w-0 items-center gap-1.5 rounded-md border border-hairline bg-board px-2.5 py-1"
          >
            <Lock className="size-3 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
            <span className="min-w-0">Blocked: {b}. Nothing sent or shared.</span>
          </span>
        ))}
      </div>

      <div className="grid min-w-0 gap-2 sm:gap-3 lg:grid-cols-[minmax(0,1.25fr)_minmax(0,1fr)_minmax(0,0.95fr)]">
        <article
          aria-labelledby="first-needs-heading"
          data-answers="1"
          className="flex min-w-0 flex-col gap-1.5 rounded-lg border border-hairline bg-surface p-3 shadow-card sm:gap-2 sm:p-4"
        >
          <div className="flex items-center justify-between gap-2">
            <h2 id="first-needs-heading" className="text-ui font-medium text-ink">
              Needs you now
            </h2>
            <Tag k="neutral">{openNeeds.length} ranked</Tag>
          </div>
          {openNeeds.length === 0 ? (
            <p className="text-sm text-ink-2">Nothing needs you right now. {agentName} is on it.</p>
          ) : (
            <ol className="flex min-w-0 flex-col gap-2">
              {openNeeds.map((n, i) => (
                <li key={n.id} className="flex min-w-0 items-start gap-2">
                  <span className="mt-0.5 font-mono text-xs tabular-nums text-ink-2">{i + 1}</span>
                  <div className="min-w-0 flex-1">
                    <div className="flex min-w-0 flex-wrap items-center gap-1.5">
                      <span className="text-sm font-medium text-ink">{n.title}</span>
                      {n.source === "demo" && <Tag k="neutral">DEMO</Tag>}
                    </div>
                    <p className="hidden text-xs text-ink-2 sm:block">{n.detail}</p>
                  </div>
                  <Button
                    type="button"
                    size="xs"
                    className="shrink-0"
                    onClick={() => {
                      setHandled((prev) => [...prev, n.id]);
                      n.onAction();
                    }}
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
          <h2 id="first-done-heading" className="text-ui font-medium text-ink">
            Agent work since you last looked
          </h2>
          {done.length === 0 && (
            <p className="text-sm text-ink-2">Nothing finished yet. Finished work shows up here with its check mark.</p>
          )}
          <ul className="flex min-w-0 flex-col gap-2">
            {done.slice(0, 3).map((d) => (
              <li key={d.id} className="flex min-w-0 items-start justify-between gap-2">
                <div className="min-w-0">
                  <div className="truncate text-sm text-ink">{d.title}</div>
                  <div className="font-mono text-xs tabular-nums text-ink-2">
                    {d.date}
                    {d.owner ? " · " + d.owner : ""}
                    {d.source === "demo" ? " · DEMO" : ""}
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

        <article
          aria-labelledby="first-cost-heading"
          data-answers="3"
          className="flex min-w-0 flex-col gap-1.5 rounded-lg border border-hairline bg-surface p-3 shadow-card sm:gap-2 sm:p-4"
        >
          <h2 id="first-cost-heading" className="text-ui font-medium text-ink">
            Cost and modeled value
          </h2>
          <div className="flex items-end gap-2">
            <span className="text-2xl font-semibold tabular-nums text-ink">
              <SlidingNumber value={cost.spentUsd} />
            </span>
            <span className="pb-1 text-xs text-ink-2">spent, {cost.runs} runs</span>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            <Tag k="neutral">MODELED</Tag>
            {cost.source === "demo" && <Tag k="ops">DEMO</Tag>}
            <span className="text-sm font-medium tabular-nums text-ink">{money(cost.modeledUsd)}</span>
            <span className="text-xs text-ink-2">modeled value, not earned</span>
          </div>
          <p className="text-xs text-ink-2">
            {cost.accepted} accepted results. {money(cost.budgetUsd)} budget today.
            <span className="hidden sm:inline"> Modeled at $150 per accepted result (a planning rate, not measured).</span>
          </p>
          <div className="flex items-center gap-1.5 text-xs text-ink-2">
            <TrendingUp className="size-3 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
            <span>
              {cost.source === "demo"
                ? "DEMO example data."
                : "Modeled value is an estimate, not revenue."}
            </span>
          </div>
        </article>
      </div>
    </section>
  );
}
