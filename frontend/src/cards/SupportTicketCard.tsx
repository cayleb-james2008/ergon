import { LifeBuoy, Monitor } from "lucide-react";
import { Pill, PillIndicator } from "@/components/kibo-ui/pill";
import { PhasePill, Tag } from "@/parts";
import { scrubUserText, type SupportTicketCardData } from "@/lib/v050";

export function SupportTicketCard({ card }: { card: SupportTicketCardData }) {
  const resolved = card.status === "resolved";
  const phaseTone = resolved ? "active" : card.status === "escalated_human" ? "warn" : "info";

  return (
    <section
      aria-label={`Support ticket: ${scrubUserText(card.title)}`}
      className="box-border w-full min-w-0 max-w-full overflow-hidden rounded-lg border border-hairline bg-surface p-4 shadow-card"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <LifeBuoy className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
          <Tag k={card.filed_by === "agent" ? "ops" : "neutral"}>
            {card.filed_by === "agent" ? "Agent-filed" : "Employee ticket"}
          </Tag>
          <span className="font-mono text-xs text-ink-3">{card.ticket_id}</span>
        </div>
        <PhasePill phase={card.status.replace("_", " ")} tone={phaseTone} />
      </div>

      <h3 className="mt-2.5 text-ui font-medium text-ink">{scrubUserText(card.title)}</h3>

      {card.remote_active && (
        <div className="mt-2">
          <Pill className="h-6 sm:h-6">
            <PillIndicator pulse variant="info" />
            <Monitor className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
            <span>Remote assistance active</span>
          </Pill>
        </div>
      )}

      {card.resolution_summary && (
        <p className="mt-2.5 border-t border-hairline pt-2.5 text-sm text-ink-2">
          {scrubUserText(card.resolution_summary)}
        </p>
      )}
    </section>
  );
}
