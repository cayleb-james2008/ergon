import { useCallback, useEffect, useState } from "react";
import { MailCheck } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { call } from "@/lib/api";

type Trust = {
  enabled: boolean;
  can_switch: boolean;
  rules: { key: string; to: string }[];
  sent: { ts: number; summary: string }[];
};

/** Who your assistant may email, and which web apps it may enter plain rows in, without asking; what went that way, and one tap to stop it. */
export function TrustPanel() {
  const [trust, setTrust] = useState<Trust | null>(null);
  const load = useCallback(async () => {
    const r = await call<Trust>("/api/trust");
    if (r.ok) setTrust(r.data);
  }, []);
  useEffect(() => void load(), [load]);

  const post = async (path: string, body: Record<string, unknown>) => {
    const r = await call(path, { method: "POST", body });
    if (!r.ok) toast.error(r.error || "That did not work.");
    await load();
  };

  // Nothing to show, and nothing to decide: stay out of the way.
  if (!trust || (!trust.can_switch && !trust.rules.length && !trust.sent.length)) return null;
  return (
    <section aria-labelledby="trust-heading" data-testid="trust-panel" className="flex flex-col gap-3 border-t border-hairline pt-4">
      <div>
        <h3 id="trust-heading" className="inline-flex items-center gap-2 text-base font-medium text-ink">
          <MailCheck className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />
          Sent without asking
        </h3>
        <p className="text-sm text-ink-2">
          {!trust.enabled
            ? "Turned off for the company: every email waits for a yes."
            : trust.rules.length
              ? "Plain emails to these people and plain rows for these apps go without asking. Money, files and addresses still ask."
              : "After five yeses in a row to the same person or app, you are asked whether to stop asking."}
        </p>
      </div>
      {trust.rules.length > 0 && (
        <ul className="flex flex-col divide-y divide-hairline rounded-lg border border-hairline">
          {trust.rules.map((r) => (
            <li key={r.key} className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
              <span className="min-w-0 break-all text-sm text-ink">{r.to}</span>
              <Button variant="outline" size="sm" onClick={() => void post("/api/trust/revoke", { key: r.key })}>
                Ask me again
              </Button>
            </li>
          ))}
        </ul>
      )}
      {trust.sent.length > 0 && (
        <ul className="flex flex-col gap-1 text-sm text-ink-2" aria-label="Recently handled without asking">
          {trust.sent.map((s) => (
            <li key={`${s.ts}-${s.summary}`}>
              {new Date(s.ts).toLocaleString()}: {s.summary}
            </li>
          ))}
        </ul>
      )}
      {trust.can_switch && (
        <div>
          <Button variant="ghost" size="sm" onClick={() => void post("/api/trust/switch", { enabled: !trust.enabled })}>
            {trust.enabled ? "Turn this off for the company" : "Turn this on for the company"}
          </Button>
        </div>
      )}
    </section>
  );
}
