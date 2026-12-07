import { useCallback, useEffect, useState } from "react";
import { Rocket } from "lucide-react";
import { SectionTitle } from "@/parts";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { actOnFix, getShip, setShipRule, type Fix, type ShipOverview } from "@/lib/api";

const WORDS: Record<string, string> = {
  new: "Needs a fix written", written: "Fix written, not tested", building: "Testing", failed: "Did not pass",
  waiting: "Tested, waiting for you", approved: "Going out", rolling: "Going out", live: "Out on every computer",
  undone: "Taken back", undoing: "Taking it back", rejected: "Declined", "undo failed": "Could not take it back",
};
const RISK: Record<string, string> = { low: "Words and looks", normal: "How something works", guarded: "Safety parts" };

/** Fixes to Ergon itself. Shown only on the installation that releases Ergon. */
export function ShipPanel() {
  const [data, setData] = useState<ShipOverview | null>(null);
  const [busy, setBusy] = useState("");

  const load = useCallback(async () => {
    const res = await getShip();
    if (res.ok) setData(res.data);
  }, []);
  useEffect(() => {
    void load();
    const t = window.setInterval(() => void load(), 5000);
    return () => window.clearInterval(t);
  }, [load]);

  const act = async (f: Fix, action: "draft" | "build" | "approve" | "reject" | "undo") => {
    let confirm = false;
    if (action === "approve" && f.risk === "guarded") {
      confirm = window.confirm("This changes a part that keeps Ergon safe. Send it to every company anyway?");
      if (!confirm) return;
    }
    setBusy(f.id);
    const res = await actOnFix(f.id, action, confirm);
    setBusy("");
    if (!res.ok) toast.error(res.error || "That did not work.");
    void load();
  };

  if (!data?.operator) return null;
  const shown = data.tickets.filter((f) => f.status !== "rejected").slice(0, 8);
  return (
    <section aria-label="Fixes to Ergon" className="flex min-w-0 flex-col gap-2" data-testid="ship-panel">
      <SectionTitle icon={Rocket} title="Fixes to Ergon" />
      <div className="flex flex-wrap items-center gap-x-6 gap-y-2 rounded-xl border border-hairline bg-surface p-4 text-sm text-ink">
        {(["low", "normal", "guarded"] as const).map((r) => (
          <p key={r} className="flex items-center gap-2" data-rule={r}>
            {RISK[r]}
            {r === "guarded" ? <span className="text-xs text-ink-3">always asks</span> : (
              <Button size="sm" variant="outline" aria-label={`${RISK[r]}: change rule`} onClick={() => void setShipRule(r, data.policy[r] === "auto" ? "ask" : "auto").then(load)}>
                {data.policy[r] === "auto" ? "Sends by itself" : "Asks me"}
              </Button>
            )}
          </p>
        ))}
      </div>
      {shown.length === 0 && <p className="text-sm text-ink-3">Nothing reported.</p>}
      <ul className="flex flex-col gap-2">
        {shown.map((f) => (
          <li key={f.id} data-status={f.status} className="flex min-w-0 flex-wrap items-center justify-between gap-3 rounded-xl border border-hairline bg-surface p-4">
            <div className="min-w-0 flex-1">
              <p className="text-sm text-ink">{f.title}</p>
              <p className="text-xs text-ink-3">
                {WORDS[f.status] ?? f.status} · seen {f.times} {f.times === 1 ? "time" : "times"}
                {f.lines ? ` · ${f.lines} lines in ${f.files?.length ?? 0} ${f.files?.length === 1 ? "file" : "files"} · ${RISK[f.risk ?? "normal"]}` : ""}
                {f.result?.version ? ` · ${f.result.version}` : ""}
              </p>
              {(f.result?.error || f.undo?.reason) && <p className="text-xs break-words text-ink-3">{(f.result?.error ?? f.undo?.reason ?? "").split(" (")[0]}</p>}
              {f.patch && (
                <details className="mt-1 text-xs text-ink-3">
                  <summary>See the change</summary>
                  <pre className="mt-1 max-h-48 overflow-auto rounded-lg border border-hairline p-2 font-mono">{f.patch}</pre>
                </details>
              )}
            </div>
            <div className="flex gap-2">
              {(f.status === "new" || f.status === "failed") && <Button size="sm" loading={busy === f.id} onClick={() => void act(f, "draft")}>Write a fix</Button>}
              {f.status === "written" && <Button size="sm" loading={busy === f.id} onClick={() => void act(f, "build")}>Test it</Button>}
              {f.status === "waiting" && <Button size="sm" loading={busy === f.id} onClick={() => void act(f, "approve")}>Yes, send it</Button>}
              {["new", "written", "waiting", "failed"].includes(f.status) && <Button size="sm" variant="outline" onClick={() => void act(f, "reject")}>No thanks</Button>}
              {(f.status === "live" || f.status === "undo failed") && <Button size="sm" variant="outline" loading={busy === f.id} onClick={() => void act(f, "undo")}>Undo</Button>}
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}
