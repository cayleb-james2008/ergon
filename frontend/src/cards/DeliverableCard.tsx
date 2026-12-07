import { useState, type FormEvent } from "react";
import { Download, Eye, FileText, FolderOpen, MessageSquarePlus, X } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Tag } from "@/parts";
import { annotateDeliverable, call, type DeliverableAnnotation } from "@/lib/api";
import { scrubUserText, type DeliverableCardData } from "@/lib/v050";

export function DeliverableCard({
  card,
  onOpenFile,
}: {
  card: DeliverableCardData;
  onOpenFile: (path: string) => void;
}) {
  const kindLabel = card.file_kind || card.kind_label || "deliverable";
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const [commentOpen, setCommentOpen] = useState(false);
  const [commentDraft, setCommentDraft] = useState("");
  const [savingComment, setSavingComment] = useState(false);
  const [annotations, setAnnotations] = useState<DeliverableAnnotation[]>([]);

  const saveToCompanyFiles = async () => {
    setSaving(true);
    const res = await call("/api/company/files", { method: "POST", body: { from_workspace: card.path } });
    setSaving(false);
    if (res.ok) {
      setSaved(true);
      toast.success("Saved to the company files.");
    } else {
      toast.error(res.error || "Could not save it to the company files.");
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
          loading={saving}
          onClick={() => void saveToCompanyFiles()}
        >
          <FolderOpen className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
          {saved ? "Saved to company files" : "Save to company files"}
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
