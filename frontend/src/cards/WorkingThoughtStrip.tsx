import { useEffect, useState } from "react";
import { ChevronDown, ChevronRight, CheckCircle2, LoaderCircle } from "lucide-react";
import {
  Expandable,
  ExpandableContent,
  ExpandableTrigger,
} from "@/components/ui/expandable";
import { TextShimmer } from "@/components/ui/text-shimmer";
import { Dot } from "@/parts";
import { scrubUserText, type ThoughtStep } from "@/lib/v050";
import { cn } from "@/lib/utils";
import { collapseRepeats } from "@/lib/thinking";

/**
 * One quiet line of what the agent is doing, with no box around it (Cult Expandable + Motion Primitives
 * TextShimmer while active). Opens to every step.
 */
export function WorkingThoughtStrip({
  thoughts,
  busy,
  startedMs,
}: {
  thoughts: ThoughtStep[];
  busy: boolean;
  startedMs: number;
}) {
  // One quiet line by default; the person opens it to watch every step as it happens.
  const [open, setOpen] = useState(false);
  const expanded = open;
  const [nowMs, setNowMs] = useState(() => Date.now());

  useEffect(() => {
    if (!busy) return;
    const id = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, [busy]);

  if (!busy && thoughts.length === 0) return null;

  const latest = thoughts[thoughts.length - 1];
  const elapsedSecs = busy && startedMs > 0
    ? Math.max(0, Math.floor((nowMs - startedMs) / 1000))
    : Math.max(0, Math.round((latest?.elapsed_ms ?? 0) / 1000));

  // The quiet line names what is being done; the model's own thinking stays in the expanded detail.
  const doing = [...thoughts].reverse().find((t) => t.stage !== "Thinking");
  const headline = doing ? scrubUserText(doing.text || doing.stage) : "Working on it…";

  return (
    <Expandable
      expanded={expanded}
      onToggle={() => setOpen(!open)}
      expandDirection="vertical"
      expandBehavior="push"
      className="w-full min-w-0 max-w-full"
    >
      <ExpandableTrigger className="flex h-8 w-full items-center justify-between gap-2.5 text-left text-ink-2 transition-colors duration-(--dur-press) ease-(--ease-house) hover:text-ink">
        <span className="flex min-w-0 flex-1 items-center gap-2">
          {busy ? (
            <LoaderCircle className="size-3.5 shrink-0 animate-spin text-blue motion-reduce:animate-none" strokeWidth={1.5} aria-hidden="true" />
          ) : (
            <CheckCircle2 className="size-3.5 shrink-0 text-dot-green" strokeWidth={1.5} aria-hidden="true" />
          )}
          <span className="min-w-0 flex-1 truncate text-xs font-medium text-ink-2">
            {busy ? (
              <TextShimmer as="span" className="text-xs font-medium">
                {headline}
              </TextShimmer>
            ) : (
              <span>{headline}</span>
            )}
          </span>
        </span>
        <span className="flex shrink-0 items-center gap-2 text-xs text-ink-3 tabular-nums">
          {elapsedSecs >= 1 && <span>{elapsedSecs}s</span>}
          {expanded ? (
            <ChevronDown className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
          ) : (
            <ChevronRight className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
          )}
        </span>
      </ExpandableTrigger>

      <ExpandableContent preset="fade">
        <div className="ml-[7px] border-l border-hairline py-1 pl-4">
          <ul className="flex flex-col gap-1.5">
            {collapseRepeats(thoughts).map((t) => (
              <li key={t.id} className="flex items-start justify-between gap-3 text-xs">
                <span className="flex min-w-0 items-start gap-2">
                  <Dot
                    className={cn(
                      "mt-1.5",
                      t.done ? "bg-dot-green" : "bg-blue"
                    )}
                  />
                  <span className="min-w-0 text-ink-2">
                    {scrubUserText(t.text)}
                    {t.times > 1 && <span className="text-ink-3"> ×{t.times}</span>}
                  </span>
                </span>
                {(t.elapsed_ms || 0) >= 2000 && (
                  <span className="shrink-0 text-xs text-ink-3 tabular-nums">{Math.round(t.elapsed_ms / 1000)}s</span>
                )}
              </li>
            ))}
          </ul>
        </div>
      </ExpandableContent>
    </Expandable>
  );
}
