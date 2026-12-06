import { useEffect, useState, type FormEvent } from "react";
import { ShieldCheck } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { twoStepBegin, twoStepConfirm, twoStepDisable, twoStepStatus } from "@/lib/api";

/** Turn on a second step at sign-in: a six-digit code from an authenticator app. */
export function TwoStepPanel() {
  const [enabled, setEnabled] = useState<boolean | null>(null);
  const [secret, setSecret] = useState("");
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    void twoStepStatus().then((r) => r.ok && setEnabled(r.data.enabled));
  }, []);

  const start = async () => {
    setError("");
    const r = await twoStepBegin();
    if (r.ok) setSecret(r.data.secret);
    else setError(r.error || "Could not start.");
  };

  const finish = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError("");
    const r = await (enabled ? twoStepDisable(code) : twoStepConfirm(code));
    setBusy(false);
    if (!r.ok) {
      setError(r.error || "That code did not work.");
      return;
    }
    setEnabled(!enabled);
    setSecret("");
    setCode("");
    toast.success(enabled ? "Two-step sign-in is off." : "Two-step sign-in is on.");
  };

  if (enabled === null) return null;
  return (
    <section aria-labelledby="two-step-heading" className="flex flex-col gap-2.5 border-t border-hairline pt-4" data-testid="two-step-panel">
      <span id="two-step-heading" className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-3">
        <ShieldCheck className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
        Two-step sign-in
      </span>
      <div className="flex flex-col gap-2 rounded-lg bg-board p-3 text-sm">
        {!enabled && !secret && (
          <>
            <p className="text-xs text-ink-2">Adds a code from an authenticator app to your password, so a stolen password is not enough.</p>
            <div className="flex justify-end"><Button size="sm" onClick={() => void start()}>Set up</Button></div>
          </>
        )}
        {(secret || enabled) && (
          <form onSubmit={(e) => void finish(e)} className="flex flex-col gap-2">
            {secret && (
              <p className="text-xs text-ink-2">
                In your authenticator app, add an account by entering this key by hand: <span className="select-all font-mono text-ink">{secret}</span>. Then type the six digits it shows.
              </p>
            )}
            <label htmlFor="two-step-code" className="text-xs font-medium text-ink">{enabled ? "A current code, to turn it off" : "Six-digit code"}</label>
            <Input id="two-step-code" inputMode="numeric" autoComplete="one-time-code" value={code} onChange={(e) => setCode(e.target.value)} className="font-mono" />
            {error && <p role="alert" className="rounded-md bg-tag-dev-bg px-3 py-2 text-xs font-medium text-destructive-foreground">{error}</p>}
            <div className="flex justify-end">
              <Button type="submit" size="sm" loading={busy} disabled={!code}>{enabled ? "Turn off" : "Turn on"}</Button>
            </div>
          </form>
        )}
        {error && !secret && !enabled && <p role="alert" className="text-xs text-destructive-foreground">{error}</p>}
      </div>
    </section>
  );
}
