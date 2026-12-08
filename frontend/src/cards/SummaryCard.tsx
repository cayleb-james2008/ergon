import { useState } from "react";
import { ArrowRight, Briefcase, ExternalLink, Globe, Mail, Receipt, Replace, type LucideIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { Tag } from "@/parts";
import { ToolFrame } from "@/views/ToolFrame";
import { hideDecisionNumbers, scrubUserText, type SummaryCardData } from "@/lib/v050";

const say = (text: unknown) => hideDecisionNumbers(scrubUserText(text));

const ICON: Record<SummaryCardData["topic"], LucideIcon> = { job: Briefcase, email: Mail, estimate: Receipt, change: Replace, website: Globe };

/** One answer at a glance: a job, an email draft, a quote, a changed record or a website change. */
export function SummaryCard({ card }: { card: SummaryCardData }) {
  const Icon = ICON[card.topic] ?? Replace;
  const [open, setOpen] = useState(false);
  return (
    <section aria-label={say(card.title)} className="box-border w-full min-w-0 max-w-full overflow-hidden rounded-xl border border-hairline bg-surface p-4">
      <div className="flex items-center justify-between gap-2">
        <h3 className="flex min-w-0 items-center gap-2 text-ui font-medium text-ink">
          <Icon className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
          <span className="min-w-0 break-words [overflow-wrap:anywhere]">{say(card.title)}</span>
        </h3>
        {card.status && <Tag k="sky">{say(card.status)}</Tag>}
      </div>
      {card.summary && <p className="mt-1.5 text-sm text-ink-2">{say(card.summary)}</p>}
      {card.fields.length > 0 && (
        <dl className="mt-3 flex flex-col divide-y divide-hairline border-t border-hairline text-sm">
          {card.fields.map((f) => (
            <div key={f.label} className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-0.5 py-2">
              <dt className="text-ink-2">{say(f.label)}</dt>
              <dd className="flex min-w-0 flex-wrap items-baseline gap-1.5 text-ink [overflow-wrap:anywhere]">
                {f.before && (
                  <>
                    <span className="text-ink-2 line-through">{say(f.before)}</span>
                    <ArrowRight className="size-3.5 self-center text-icon" strokeWidth={1.75} aria-hidden="true" />
                  </>
                )}
                <span className="font-medium">{say(f.value)}</span>
              </dd>
            </div>
          ))}
        </dl>
      )}
      {card.link_url && (
        <>
          <Button variant="outline" size="sm" className="mt-3" onClick={() => setOpen(true)}>
            <ExternalLink className="size-3.5 text-icon" strokeWidth={1.75} aria-hidden="true" />
            {say(card.link_label || "Open")}
          </Button>
          <Dialog open={open} onOpenChange={setOpen}>
            <DialogContent className="flex h-[85vh] max-w-4xl flex-col gap-3 p-4">
              <DialogTitle className="pr-8 text-base font-medium text-ink">{say(card.title)}</DialogTitle>
              {card.link_url.startsWith("/api/site/preview/")
                ? <iframe title={card.title} src={card.link_url} sandbox="allow-scripts allow-forms" className="min-h-0 w-full flex-1 rounded-lg border border-hairline bg-white" />
                : <ToolFrame name={card.title} url={card.link_url} className="min-h-0 w-full flex-1 rounded-lg border border-hairline bg-surface" />}
            </DialogContent>
          </Dialog>
        </>
      )}
    </section>
  );
}
