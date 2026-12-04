import { useState, type FormEvent } from "react";
import { Download, ExternalLink, Eye, FileText, Globe, MessageSquarePlus, X } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Tag } from "@/parts";
import {
  annotateDeliverable,
  publishInteractiveArtifact,
  type DeliverableAnnotation,
  type InteractiveArtifactPayload,
} from "@/lib/api";
import { scrubUserText, type DeliverableCardData } from "@/lib/v050";

export function DeliverableCard({
  card,
  onOpenFile,
}: {
  card: DeliverableCardData;
  onOpenFile: (path: string) => void;
}) {
  const kindLabel = card.file_kind || card.kind_label || "deliverable";
  const [publishing, setPublishing] = useState(false);
  const [published, setPublished] = useState<InteractiveArtifactPayload | null>(null);
  const [commentOpen, setCommentOpen] = useState(false);
  const [commentDraft, setCommentDraft] = useState("");
  const [savingComment, setSavingComment] = useState(false);
  const [annotations, setAnnotations] = useState<DeliverableAnnotation[]>([]);

  const handlePublishInteractive = async () => {
    setPublishing(true);
    const md = [
      `# ${scrubUserText(card.title)}`,
      card.summary ? scrubUserText(card.summary) : "",
      card.citations.length > 0 ? `Sources: ${card.citations.join(", ")}` : "",
    ]
      .filter(Boolean)
      .join("\n\n");
    const res = await publishInteractiveArtifact({
      title: scrubUserText(card.title),
      summary: scrubUserText(card.summary),
      markdown: md,
      source_path: card.path,
    });
    setPublishing(false);
    if (res.ok) {
      setPublished(res.data);
      toast.success("Published interactive page.");
    } else {
      toast.error(res.error || "Could not publish interactive page.");
    }
  };

  const handleSubmitComment = async (e: FormEvent) => {
    e.preventDefault();
    const note = commentDraft.trim();
    if (!note) return;
    setSavingComment(true);
    const res = await annotateDeliverable({
      path: card.path,
      comment: note,
      target_label: scrubUserText(card.title),
    });
    setSavingComment(false);
    if (res.ok) {
      setAnnotations((prev) => [...prev, res.data.annotation]);
      setCommentDraft("");
      setCommentOpen(false);
      toast.success("Added review note.");
    } else {
      toast.error(res.error || "Could not save review note.");
    }
  };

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

      {published && (
        <div className="mt-3 flex flex-wrap items-center justify-between gap-2 rounded-md border border-hairline bg-board px-3 py-2 text-xs">
          <span className="font-medium text-ink">Interactive page ready</span>
          <div className="flex flex-wrap items-center gap-3">
            <a
              href={published.live_url}
              target="_blank"
              rel="noreferrer"
              className="inline-flex items-center gap-1 font-medium text-blue hover:underline"
            >
              <span>Open page</span>
              <ExternalLink className="size-3" strokeWidth={1.5} aria-hidden="true" />
            </a>
            <a
              href={published.markdown_url}
              target="_blank"
              rel="noreferrer"
              className="inline-flex items-center gap-1 text-xs text-ink-2 hover:text-ink hover:underline"
            >
              <span>Markdown copy</span>
            </a>
          </div>
        </div>
      )}

      {annotations.length > 0 && (
        <ul className="mt-2.5 flex flex-col gap-1.5">
          {annotations.map((ann, idx) => (
            <li
              key={ann.id || `ann-${idx}`}
              className="rounded-md bg-board px-2.5 py-1.5 text-xs text-ink-2"
            >
              <span className="font-medium text-ink">{ann.author_name || "Note"}: </span>
              <span>{scrubUserText(ann.comment)}</span>
            </li>
          ))}
        </ul>
      )}

      {commentOpen && (
        <form
          onSubmit={(e) => void handleSubmitComment(e)}
          className="mt-3 flex flex-wrap items-center gap-2 rounded-md border border-hairline bg-board p-2"
        >
          <Input
            value={commentDraft}
            onChange={(e) => setCommentDraft(e.target.value)}
            aria-label="Comment on deliverable"
            placeholder="Add an inline review comment or revision note…"
            className="min-w-0 flex-1 text-sm"
          />
          <Button type="submit" size="xs" loading={savingComment} disabled={!commentDraft.trim()}>
            Post note
          </Button>
          <Button
            variant="ghost"
            size="icon-xs"
            aria-label="Close comment input"
            onClick={() => setCommentOpen(false)}
          >
            <X className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
          </Button>
        </form>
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
        <Button
          variant="outline"
          size="sm"
          loading={publishing}
          onClick={() => void handlePublishInteractive()}
        >
          <Globe className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
          Publish as interactive page
        </Button>
        <Button
          variant="ghost"
          size="sm"
          onClick={() => setCommentOpen((v) => !v)}
        >
          <MessageSquarePlus className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
          Comment
        </Button>
      </div>
    </section>
  );
}
