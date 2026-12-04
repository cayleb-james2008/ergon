import { useState } from "react";
import { ArrowUpRight, ChevronDown, ChevronRight, Users } from "lucide-react";
import { BorderTrail } from "@/components/ui/border-trail";
import { Button } from "@/components/ui/button";
import { Expandable, ExpandableContent, ExpandableTrigger } from "@/components/ui/expandable";
import { TextShimmer } from "@/components/ui/text-shimmer";
import { Tracker, type TrackerBlockProps } from "@/components/Tracker/Tracker";
import { People, PhasePill, type Person } from "@/parts";
import { scrubUserText, type SwarmProgressCardData } from "@/lib/v050";

export function SwarmProgressCard({
  card,
  onOpenLiveView,
}: {
  card: SwarmProgressCardData;
  onOpenLiveView: (swarmId: string) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const live = card.status === "running";

  const people: Person[] = (card.workers || []).map((w, i) => {
    const name = scrubUserText(String(w.name || `worker-${i + 1}`));
    const tones: Person["tone"][] = ["sky", "violet", "rose", "grey"];
    return {
      name,
      initials: name.slice(0, 2).toUpperCase(),
      tone: tones[i % tones.length],
    };
  });

  const trackerData: TrackerBlockProps[] = (card.stages || []).map((st) => ({
    tooltip: `${scrubUserText(st.label)} (${st.status})`,
    color:
      st.status === "done"
        ? "bg-dot-green"
        : st.status === "running"
          ? "bg-blue"
          : st.status === "error"
            ? "bg-unread"
            : "bg-track",
  }));

  return (
    <section
      aria-label={`Swarm progress: ${scrubUserText(card.title)}`}
      className="relative box-border w-full min-w-0 max-w-full overflow-hidden rounded-lg border border-hairline bg-surface p-4 shadow-card"
    >
      {live && <BorderTrail size={48} className="bg-blue" />}

      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <Users className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
          <span className="text-xs font-medium text-ink-2">
            {live ? (
              <TextShimmer as="span" className="text-xs font-medium">
                {scrubUserText(card.stage_label || "Coordinating")}
              </TextShimmer>
            ) : (
              scrubUserText(card.stage_label || "Completed")
            )}
          </span>
        </div>
        <PhasePill
          phase={card.status}
          tone={card.status === "done" ? "active" : card.status === "running" ? "info" : "warn"}
        />
      </div>

      <h3 className="mt-2 text-ui font-medium text-ink">{scrubUserText(card.title)}</h3>

      {trackerData.length > 0 && (
        <div className="mt-3">
          <Tracker data={trackerData} />
        </div>
      )}

      {card.active_thought && (
        <p className="mt-2.5 text-xs text-ink-2">{scrubUserText(card.active_thought)}</p>
      )}

      <Expandable
        expanded={expanded}
        onToggle={() => setExpanded((v) => !v)}
        expandDirection="vertical"
        expandBehavior="push"
        className="mt-3 border-t border-hairline pt-2.5"
      >
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2.5">
            <People people={people} size={24} />
            <ExpandableTrigger className="inline-flex items-center gap-1 rounded-md px-2 py-1 text-xs font-medium text-ink-2 hover:bg-board hover:text-ink">
              <span>{people.length} team workers</span>
              {expanded ? (
                <ChevronDown className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
              ) : (
                <ChevronRight className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
              )}
            </ExpandableTrigger>
          </div>
          <Button
            variant="outline"
            size="xs"
            onClick={() => onOpenLiveView(card.swarm_id)}
          >
            <span>Open Live View</span>
            <ArrowUpRight className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
          </Button>
        </div>

        <ExpandableContent preset="fade">
          <ul className="mt-2.5 flex flex-col gap-1.5 border-t border-hairline pt-2.5">
            {(card.workers || []).map((w, idx) => (
              <li key={`${w.name}-${idx}`} className="flex items-center justify-between gap-2 text-xs">
                <span className="font-mono text-ink">{scrubUserText(w.name)}</span>
                <span className="truncate text-ink-2">
                  {w.tool ? `${scrubUserText(w.tool)} ${w.target || ""}` : w.state}
                </span>
              </li>
            ))}
          </ul>
        </ExpandableContent>
      </Expandable>
    </section>
  );
}
