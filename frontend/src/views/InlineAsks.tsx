import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { ApprovalCard } from "@/components/kokonutui/approval-card";
import { ApprovalGroup, bundle } from "@/cards/ApprovalGroup";
import { call } from "@/lib/api";
import { scrubUserText } from "@/lib/v050";
import { decisionLook, type Decision } from "@/views/Today";

/** Questions the agent asked in this chat wait for the answer right here, under the conversation, unless the conversation already holds that question as a card. */
export function InlineAsks({ threadId, agentName, busy, shown }: { threadId: string; agentName: string; busy: boolean; shown: string[] }) {
  const [all, setAsks] = useState<Decision[]>([]);
  const asks = all.filter((d) => !shown.includes(d.id));
  const load = useCallback(async () => {
    const r = await call<{ pending_decisions?: Decision[] }>("/api/brief");
    if (r.ok) setAsks((r.data.pending_decisions ?? []).filter((d) => d.thread_id === threadId && d.kind !== "daily_brief" && d.kind !== "meeting_prep"));
  }, [threadId]);
  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), busy ? 3_000 : 10_000);
    return () => window.clearInterval(timer);
  }, [load, busy]);

  const answer = async (id: string, verb: "approve" | "deny", body?: unknown) => {
    const r = await call(`/api/decisions/${encodeURIComponent(id)}/${verb}`, { method: "POST", body });
    if (!r.ok) toast.error(r.error || "That did not go through. Please try again.");
    await load();
  };
  if (!asks.length) return null;
  return (
    <div className="flex w-full min-w-0 max-w-full flex-col gap-3" data-testid="inline-asks">
      {bundle(asks, (d) => d.group).map((g) => {
        if (g.length > 1) return <ApprovalGroup key={g[0]!.group} rows={g.map((d) => ({ id: d.id, summary: d.summary, state: "waiting" }))} onDone={load} />;
        const d = g[0]!;
        const look = decisionLook(d, agentName);
        return (
          <ApprovalCard
            key={d.id}
            {...look}
            detail={scrubUserText(d.summary)}
            onYes={() => answer(d.id, "approve")}
            onNo={() => answer(d.id, "deny")}
            choices={d.kind === "checkpoint" && d.input_mode === "choice" ? d.choices : undefined}
            onPick={(choice) => answer(d.id, "approve", { choice })}
          />
        );
      })}
    </div>
  );
}
