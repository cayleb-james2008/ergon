import { Download, Eye, FileText } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Tag } from "@/parts";
import { scrubUserText, type DeliverableCardData } from "@/lib/v050";

export function DeliverableCard({
  card,
  onOpenFile,
}: {
  card: DeliverableCardData;
  onOpenFile: (path: string) => void;
}) {
  const kindLabel = card.file_kind || card.kind_label || "deliverable";

  return (
    <section
      aria-label={`Deliverable: ${scrubUserText(card.title)}`}
      className="box-border w-full min-w-0 max-w-full overflow-hidden rounded-lg border border-hairline bg-surface p-4 shadow-card"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <FileText className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
          <Tag k="mint">{kindLabel}</Tag>
        </div>
        <span className="min-w-0 break-all font-mono text-xs text-ink-3">{card.path}</span>
      </div>

      <h3 className="mt-2.5 break-words text-ui font-medium text-ink [overflow-wrap:anywhere]">{scrubUserText(card.title)}</h3>
      {card.summary && (
        <p className="mt-1 break-words text-sm text-ink-2 [overflow-wrap:anywhere]">{scrubUserText(card.summary)}</p>
      )}

      {card.citations.length > 0 && (
        <div className="mt-2.5 flex flex-wrap gap-1.5">
          {card.citations.slice(0, 6).map((c) => (
            <span
              key={c}
              className="rounded-chip bg-track px-2 py-0.5 font-mono text-xs text-ink-2"
            >
              {c}
            </span>
          ))}
        </div>
      )}

      <div className="mt-3 flex flex-wrap items-center gap-2 border-t border-hairline pt-3">
        <Button variant="default" size="sm" onClick={() => onOpenFile(card.path)}>
          <Eye className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
          Preview file
        </Button>
        {card.download_url && (
          <a
            href={card.download_url}
            download
            className="inline-flex h-7 items-center gap-1.5 rounded-lg border border-input bg-surface px-2.5 text-sm font-medium text-ink transition-colors duration-(--dur-press) ease-(--ease-house) hover:bg-board"
          >
            <Download className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
            Download
          </a>
        )}
      </div>
    </section>
  );
}
