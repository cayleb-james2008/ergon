import { useEffect, useState } from "react";
import { ChevronDown, ChevronRight, CheckCircle2, LoaderCircle } from "lucide-react";
import {
  Expandable,
  ExpandableContent,
  ExpandableTrigger,
} from "@/components/ui/expandable";
import { SlidingNumber } from "@/components/ui/sliding-number";
import { TextShimmer } from "@/components/ui/text-shimmer";
import { Dot } from "@/parts";
import { scrubUserText, type ThoughtStep } from "@/lib/v050";
import { cn } from "@/lib/utils";

/**
 * Compact ~34px single-line streaming thought strip (Cult Expandable + Motion Primitives
 * TextShimmer strictly while active + SlidingNumber elapsed seconds).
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
  // Open while the agent works so every step reads as it happens; the person can fold it.
  const [folded, setFolded] = useState<boolean | null>(null);
  const expanded = folded ?? busy;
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

  const headline = latest
    ? scrubUserText(latest.text || latest.stage)
    : "Working on your request";

  return (
    <Expandable
      expanded={expanded}
      onToggle={() => setFolded(!expanded)}
      expandDirection="vertical"
      expandBehavior="push"
      className="w-full min-w-0 max-w-full rounded-lg border border-hairline bg-board"
    >
      <ExpandableTrigger className="flex h-[34px] w-full items-center justify-between gap-2.5 px-3 text-left transition-colors duration-(--dur-press) ease-(--ease-house) hover:bg-track/60">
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
          <span className="inline-flex items-center">
            <span className="font-mono"><SlidingNumber value={elapsedSecs} /></span>
            <span>s</span>
          </span>
          {expanded ? (
            <ChevronDown className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
          ) : (
            <ChevronRight className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
          )}
        </span>
      </ExpandableTrigger>

      <ExpandableContent preset="fade">
        <div className="border-t border-hairline px-3 py-2">
          <ul className="flex flex-col gap-1.5">
            {thoughts.map((t) => (
              <li key={t.id} className="flex items-start justify-between gap-3 text-xs">
                <span className="flex min-w-0 items-start gap-2">
                  <Dot
                    className={cn(
                      "mt-1.5",
                      t.done ? "bg-dot-green" : "bg-blue"
                    )}
                  />
                  <span className="min-w-0 text-ink-2">
                    <span className="font-medium text-ink">{scrubUserText(t.stage)}: </span>
                    {scrubUserText(t.text)}
                  </span>
                </span>
                <span className="shrink-0 text-xs text-ink-3 tabular-nums">
                  {Math.max(0, Math.round((t.elapsed_ms || 0) / 1000))}s
                </span>
              </li>
            ))}
          </ul>
        </div>
      </ExpandableContent>
    </Expandable>
  );
}
