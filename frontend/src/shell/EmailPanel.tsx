import { useCallback, useEffect, useState, type FormEvent } from "react";
import { CheckCircle2, Mail } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { call } from "@/lib/api";

type Status = { connected: boolean; address: string | null; host: string | null; allowed_domains: string[]; guess_host: string | null; microsoft: boolean };

/** Connect your own mailbox. Ergon keeps just the mail from your company's domains and sends only after an Approve. */
export function EmailPanel({ admin }: { admin: boolean }) {
  const [status, setStatus] = useState<Status | null>(null);
  const [address, setAddress] = useState("");
  const [password, setPassword] = useState("");
  const [host, setHost] = useState("");
  const [domains, setDomains] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const load = useCallback(async (typed: string) => {
    const res = await call<Status>(`/api/connectors/email?address=${encodeURIComponent(typed)}`);
    if (res.ok) {
      setStatus(res.data);
      setDomains((d) => d || res.data.allowed_domains.join(", "));
    }
  }, []);
  useEffect(() => {
    void load("");
  }, [load]);

  const connect = async (e: FormEvent) => {
    e.preventDefault();
    setError("");
    setBusy(true);
    const res = await call("/api/connectors/email", {
      method: "POST",
      body: { address, password, ...(host ? { host } : {}), ...(admin ? { allowed_domains: domains } : {}) },
    });
    setBusy(false);
    if (!res.ok) return setError(res.error || "Could not connect that mailbox.");
    setPassword("");
    toast.success("Connected. Your work email shows up in a few minutes.");
    await load("");
  };
  const disconnect = async () => {
    setBusy(true);
    await call("/api/connectors/email", { method: "DELETE" });
    setBusy(false);
    toast.success("Disconnected. The password is forgotten.");
    await load("");
  };

  // Microsoft work accounts have no app passwords, so once Microsoft is signed in this form could only fail.
  if (!status || (status.microsoft && !status.connected)) return null;
  const kept = status.allowed_domains.map((d) => d.trim()).filter(Boolean).join(", ");
  const guess = status.guess_host;
  const needsHost = address.includes("@") && !guess;

  return (
    <section aria-labelledby="email-heading" className="flex flex-col gap-3 border-t border-hairline pt-4" data-testid="email-panel">
      <div>
        <h3 id="email-heading" className="inline-flex items-center gap-2 text-base font-medium text-ink">
          <Mail className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />
          Work email
        </h3>
        <p className="text-sm text-ink-2">
          Ergon reads just the mail from {kept || "your company's addresses"}; everything else is ignored. It can write emails for you, but only sends one after you press Approve.
        </p>
      </div>

      {status.connected ? (
        <div className="flex flex-wrap items-center gap-3 rounded-lg border border-hairline px-4 py-3.5">
          <CheckCircle2 className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-label="Connected" />
          <div className="min-w-0 flex-1">
            <p className="truncate text-base font-medium text-ink">{status.address}</p>
            <p className="text-sm text-ink-2">Keeping mail from {kept}</p>
          </div>
          <Button variant="outline" size="sm" loading={busy} onClick={() => void disconnect()}>
            Disconnect
          </Button>
        </div>
      ) : (
        <form onSubmit={(e) => void connect(e)} className="flex flex-col gap-2 rounded-lg bg-board p-3">
          <label htmlFor="email-address" className="text-sm font-medium text-ink">
            Email address
          </label>
          <Input
            id="email-address"
            type="email"
            autoComplete="email"
            placeholder="you@gmail.com"
            value={address}
            onChange={(e) => setAddress(e.target.value)}
            onBlur={() => void load(address)}
          />
          {guess && <p className="text-sm text-ink-2">Mail server: {guess}</p>}
          {needsHost && (
            <>
              <label htmlFor="email-host" className="text-sm font-medium text-ink">
                Mail server
              </label>
              <Input id="email-host" placeholder="imap.example.com" value={host} onChange={(e) => setHost(e.target.value)} />
            </>
          )}
          <label htmlFor="email-password" className="text-sm font-medium text-ink">
            App password
          </label>
          <Input id="email-password" type="password" autoComplete="off" value={password} onChange={(e) => setPassword(e.target.value)} />
          <p className="text-sm text-ink-2">Make one in your email account's security settings. It is not your normal password, and you can cancel it there any time.</p>
          {admin && (
            <>
              <label htmlFor="email-domains" className="text-sm font-medium text-ink">
                Keep mail from
              </label>
              <Input id="email-domains" value={domains} onChange={(e) => setDomains(e.target.value)} />
            </>
          )}
          {error && (
            <p role="alert" className="rounded-md bg-tag-dev-bg px-3 py-2 text-sm font-medium text-destructive-foreground">
              {error}
            </p>
          )}
          <div className="flex justify-end">
            <Button type="submit" size="sm" loading={busy} disabled={!address || !password || (needsHost && !host)}>
              Connect
            </Button>
          </div>
        </form>
      )}
    </section>
  );
}
