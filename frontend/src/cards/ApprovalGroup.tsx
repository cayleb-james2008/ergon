import { useState } from "react";
import { CircleCheck, Send } from "lucide-react";
import { toast } from "sonner";
import { ApprovalCard } from "@/components/kokonutui/approval-card";
import { Button } from "@/components/ui/button";
import { call } from "@/lib/api";
import { scrubUserText, type PermissionGateCardData } from "@/lib/v050";

export type GroupRow = { id: string; summary: string; state: "waiting" | "sent" | "no" | "failed" };

/** Items that share a group key come out together, at the place of the first; everything else stands alone. */
export function bundle<T>(items: T[], group: (item: T) => string | null | undefined): T[][] {
  const out: T[][] = [];
  const open = new Map<string, T[]>();
  for (const item of items) {
    const key = group(item);
    const found = key ? open.get(key) : undefined;
    if (found) found.push(item);
    else {
      out.push([item]);
      if (key) open.set(key, out[out.length - 1]!);
    }
  }
  return out;
}

const STATE = { pending: "waiting", approved: "sent", failed: "failed" } as const;
export const rowOf = (c: PermissionGateCardData): GroupRow => ({ id: c.decision_id, summary: c.summary, state: STATE[c.status as keyof typeof STATE] ?? "no" });

const WORDS = { waiting: "Waiting", sent: "Sent", no: "Not sent", failed: "Did not go through" };

/** "Send to shop.example/api/receive: po PO-7, qty 3" is the app, then what the row holds. */
const parts = (summary: string) => {
  const at = summary.indexOf(": ");
  return summary.startsWith("Send to ") && at > 8 ? { app: summary.slice(8, at).split("/")[0]!, row: summary.slice(at + 2) } : { app: "", row: summary };
};

const rows = (n: number) => `${n} ${n === 1 ? "row" : "rows"}`;

/**
 * Rows for one web app, answered with one tap. Each row is still its own decision: a yes here is a yes to every row
 * still waiting, one after the other, through the same routes a single card uses. The rows sit one click behind.
 */
export function ApprovalGroup({ rows: all, onDone }: { rows: GroupRow[]; onDone?: () => Promise<void> }) {
  const [busy, setBusy] = useState(false);
  const waiting = all.filter((r) => r.state === "waiting");
  const { app } = parts(all[0]?.summary ?? "");
  const where = app ? ` to ${app}` : "";

  const answer = async (verb: "approve" | "deny", ids: string[]) => {
    setBusy(true);
    let done = 0;
    for (const id of ids) {
      const r = await call(`/api/decisions/${encodeURIComponent(id)}/${verb}`, { method: "POST" });
      if (!r.ok) {
        toast.error(`${done} of ${ids.length} went through. ${r.error || "The rest are still waiting."}`);
        break;
      }
      done++;
    }
    setBusy(false);
    await onDone?.();
  };

  const list = (
    <ul className="mt-2 flex flex-col divide-y divide-hairline rounded-lg border border-hairline bg-surface" data-testid="group-rows">
      {all.map((r) => (
        <li key={r.id} className="flex items-center gap-3 px-3 py-2 text-sm">
          <span className="min-w-0 flex-1 break-words text-ink [overflow-wrap:anywhere]">{scrubUserText(parts(r.summary).row)}</span>
          {r.state === "waiting" ? (
            <Button variant="ghost" size="sm" disabled={busy} onClick={() => void answer("deny", [r.id])}>Skip</Button>
          ) : (
            <span className="shrink-0 text-ink-2">{WORDS[r.state]}</span>
          )}
        </li>
      ))}
    </ul>
  );

  if (!waiting.length) {
    const sent = all.filter((r) => r.state === "sent").length;
    const failed = all.filter((r) => r.state === "failed").length;
    const no = all.length - sent - failed;
    return (
      <details className="w-full min-w-0 rounded-xl border border-hairline bg-surface px-4 py-3" data-testid="approval-group-done">
        <summary className="flex cursor-pointer items-center gap-2.5 text-sm text-ink">
          <CircleCheck className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
          <span className="min-w-0 flex-1">
            {sent ? `${rows(sent)} sent${where}` : `Nothing sent${where}`}
            {no > 0 && sent > 0 ? `, ${no} not sent` : ""}
            {failed > 0 ? `, ${failed} did not go through` : ""}
          </span>
        </summary>
        {list}
      </details>
    );
  }

  const first = parts(waiting[0]!.summary).row;
  return (
    <div className="w-full min-w-0" data-testid="approval-group">
      <ApprovalCard
        icon={Send}
        title={`Send ${rows(waiting.length)}${where}?`}
        detail={scrubUserText(waiting.length > 1 ? `${first} and ${waiting.length - 1} more` : first)}
        yes={waiting.length > 1 ? `Yes, send all ${waiting.length}` : "Yes, send it"}
        no="Not now"
        onYes={() => answer("approve", waiting.map((r) => r.id))}
        onNo={() => answer("deny", waiting.map((r) => r.id))}
      >
        <details className="mt-3 text-sm">
          <summary className="cursor-pointer text-ink-2">{all.length > 1 ? `See all ${all.length} rows` : "See the row"}</summary>
          {list}
        </details>
      </ApprovalCard>
    </div>
  );
}
