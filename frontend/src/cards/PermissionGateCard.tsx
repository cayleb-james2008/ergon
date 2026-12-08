import { useState } from "react";
import { ShieldAlert, Check, X, MessageSquare } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { PhasePill, Tag } from "@/parts";
import { scrubUserText, type PermissionGateCardData, type UiCardActionPayload } from "@/lib/v050";

const STATUS_WORDS: Record<string, string> = { approved: "Approved", denied: "Not now", revised: "Sent back with changes", failed: "Did not go through", expired: "No longer needed" };

export function PermissionGateCard({
  card,
  onAction,
}: {
  card: PermissionGateCardData;
  onAction: (cardId: string, payload: UiCardActionPayload) => Promise<boolean>;
}) {
  const [revising, setRevising] = useState(false);
  const [note, setNote] = useState("");
  const [submitting, setSubmitting] = useState(false);

  const pending = card.status === "pending";
  const phaseTone =
    card.status === "approved"
      ? "active"
      : card.status === "denied"
        ? "inactive"
        : "warn";

  const preview = card.diff_preview && (
    <pre className="mt-2.5 max-h-[70vh] overflow-auto whitespace-pre-wrap break-words rounded-md border border-hairline bg-board p-2.5 font-mono text-xs text-ink">
      {scrubUserText(card.diff_preview)}
    </pre>
  );

  const act = async (payload: UiCardActionPayload) => {
    setSubmitting(true);
    await onAction(card.id, { ...payload, decision_id: card.decision_id });
    setSubmitting(false);
    setRevising(false);
  };

  return (
    <section
      aria-label={`Approval request: ${scrubUserText(card.title)}`}
      className="box-border w-full min-w-0 max-w-full overflow-hidden rounded-lg border border-hairline bg-surface p-4 shadow-card"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <ShieldAlert className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
          {card.risk_tier === "high" && <Tag k="dev">Big step</Tag>}
        </div>
        {!pending && <PhasePill phase={STATUS_WORDS[card.status] ?? card.status} tone={phaseTone} />}
      </div>

      <h3 className="mt-2.5 break-words text-ui font-medium text-ink [overflow-wrap:anywhere]">{pending || !/^(approval required|needs your yes|approved|not approved)$/i.test(card.title.trim()) ? scrubUserText(card.title) : "Answered"}</h3>
      <p className="mt-1 whitespace-pre-line break-words text-sm text-ink-2 [overflow-wrap:anywhere]">{scrubUserText(card.summary)}</p>
      {pending && card.impact && (
        <p className="mt-2 break-words rounded-md bg-board px-3 py-2 text-xs text-ink-2 [overflow-wrap:anywhere]">
          {scrubUserText(card.impact)}
        </p>
      )}

      {card.diff_preview &&
        // A command is code: it stays one click away instead of filling the card a person reads.
        (/^Run .+\?/.test(card.summary) || card.title === "Approve new workspace tool" ? (
          <details className="mt-2.5">
            <summary className="cursor-pointer text-sm text-ink-2">Show exactly what will run</summary>
            {preview}
          </details>
        ) : (
          preview
        ))}

      {pending && (
        <div className="mt-3 border-t border-hairline pt-3">
          {revising ? (
            <div className="flex flex-col gap-2 sm:flex-row">
              <Input
                value={note}
                onChange={(e) => setNote(e.target.value)}
                aria-label="Revision instructions"
                placeholder="Explain what to adjust before continuing"
                className="flex-1"
              />
              <div className="flex items-center gap-1.5">
                <Button
                  size="sm"
                  disabled={submitting || !note.trim()}
                  onClick={() => void act({ action: "revise", note: note.trim() })}
                >
                  Send revision
                </Button>
                <Button variant="ghost" size="sm" onClick={() => setRevising(false)}>
                  Cancel
                </Button>
              </div>
            </div>
          ) : (
            <div className="flex flex-wrap items-center gap-2">
              <Button
                size="sm"
                loading={submitting}
                onClick={() => void act({ action: "approve" })}
              >
                <Check className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                {card.yes || "Yes, go ahead"}
              </Button>
              <Button
                variant="outline"
                size="sm"
                disabled={submitting}
                onClick={() => setRevising(true)}
              >
                <MessageSquare className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                Change something
              </Button>
              <Button
                variant="ghost"
                size="sm"
                disabled={submitting}
                onClick={() => void act({ action: "deny" })}
              >
                <X className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                Not now
              </Button>
            </div>
          )}
        </div>
      )}
    </section>
  );
}
