import { useState } from "react";
import { Check, ListChecks, Undo2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { PhasePill } from "@/parts";
import { scrubUserText, type QuickChoiceCardData, type UiCardActionPayload } from "@/lib/v050";

export function QuickChoiceCard({
  card,
  onAction,
}: {
  card: QuickChoiceCardData;
  onAction: (cardId: string, payload: UiCardActionPayload) => Promise<boolean>;
}) {
  const [savingId, setSavingId] = useState<string | null>(null);
  const undo = card.id.startsWith("undo-del-");

  const choose = async (choiceId: string) => {
    setSavingId(choiceId);
    await onAction(card.id, { action: "choose", choice_id: choiceId });
    setSavingId(null);
  };

  return (
    <section
      aria-label={scrubUserText(card.prompt)}
      className="box-border w-full min-w-0 max-w-full overflow-hidden rounded-lg border border-hairline bg-surface p-4 shadow-card"
    >
      <div className="flex items-center justify-between gap-2">
        <span className="inline-flex items-center gap-2 text-xs font-medium text-ink-2">
          {undo ? (
            <Undo2 className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
          ) : (
            <ListChecks className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
          )}
          <span>{undo ? "Done" : "Choose next step"}</span>
        </span>
        {card.selected_id && <PhasePill phase={undo ? "Put back" : "Selected"} tone="active" />}
      </div>

      <p className="mt-2 break-words text-ui font-medium text-ink [overflow-wrap:anywhere]">{scrubUserText(card.prompt)}</p>

      <div className="mt-3 flex flex-col gap-2">
        {card.choices.map((c) => {
          const selected = card.selected_id === c.id;
          return (
            <Button
              key={c.id}
              variant={selected ? "default" : "outline"}
              className="h-auto sm:h-auto w-full min-w-0 justify-between px-3 py-2 text-left whitespace-normal"
              loading={savingId === c.id}
              disabled={Boolean(card.selected_id && !selected)}
              onClick={() => void choose(c.id)}
            >
              <span className="flex min-w-0 flex-col items-start gap-0.5">
                <span className="break-words text-sm font-medium [overflow-wrap:anywhere]">{scrubUserText(c.label)}</span>
                {c.description && (
                  <span className="break-words text-xs opacity-80 [overflow-wrap:anywhere]">{scrubUserText(c.description)}</span>
                )}
              </span>
              {selected && <Check className="size-4 shrink-0" strokeWidth={1.5} aria-hidden="true" />}
            </Button>
          );
        })}
      </div>
    </section>
  );
}
