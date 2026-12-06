import { useCallback, useEffect, useState, type FormEvent } from "react";
import { toast } from "sonner";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { MetricCard } from "@/components/arc/metric-card/metric-card";
import { Illo } from "@/components/illos/Illo";
import {
  disconnectPluginOAuth,
  listConnections,
  savePluginOAuthApp,
  startPluginOAuth,
  type ConnectionApp,
} from "@/lib/api";

const BADGE = { proven: "success", built: "info", defined: "warning" } as const;

function SignIn({ app, onChange }: { app: ConnectionApp; onChange: () => void }) {
  const suite = app.sign_in!;
  const provider = app.provider!;
  const [clientId, setClientId] = useState(suite.client_id);
  const [secret, setSecret] = useState("");
  const [tenant, setTenant] = useState(suite.tenant ?? "");
  const [access, setAccess] = useState<"read" | "write">(suite.configured ? suite.access : "read");
  const [busy, setBusy] = useState(false);

  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    const res = await savePluginOAuthApp({
      provider,
      client_id: clientId.trim(),
      access,
      ...(secret.trim() ? { client_secret: secret.trim() } : {}),
      ...(provider === "microsoft" && tenant.trim() ? { tenant: tenant.trim() } : {}),
    });
    setBusy(false);
    if (!res.ok) return toast.error(res.error || "Could not save.");
    setSecret("");
    toast.success(suite.configured && suite.access !== access ? "Saved. Employees sign in again to use the new permission." : "Saved.");
    onChange();
  };

  const signIn = async () => {
    const res = await startPluginOAuth(provider, "/manage");
    if (res.ok && res.data.authorization_url) window.location.assign(res.data.authorization_url);
    else toast.error(res.ok ? "No sign-in address came back." : res.error || "Could not start sign-in.");
  };

  const signOut = async () => {
    const res = await disconnectPluginOAuth(provider);
    if (!res.ok) return toast.error(res.error || "Could not sign out.");
    onChange();
  };

  return (
    <div className="flex flex-col gap-3 rounded-md bg-board p-3 text-sm">
      <form onSubmit={(e) => void save(e)} className="flex flex-col gap-2">
        <div className="grid gap-2 sm:grid-cols-2">
          <label className="flex flex-col gap-1 text-xs text-ink-2">
            Client ID
            <Input value={clientId} onChange={(e) => setClientId(e.target.value)} autoComplete="off" spellCheck={false} />
          </label>
          <label className="flex flex-col gap-1 text-xs text-ink-2">
            Client secret {suite.has_client_secret && <span className="text-ink-3">(saved, never shown)</span>}
            <Input type="password" value={secret} onChange={(e) => setSecret(e.target.value)} autoComplete="off" placeholder={suite.has_client_secret ? "Leave blank to keep it" : "Paste the secret"} />
          </label>
          {provider === "microsoft" && (
            <label className="flex flex-col gap-1 text-xs text-ink-2">
              Directory (tenant) ID
              <Input value={tenant} onChange={(e) => setTenant(e.target.value)} autoComplete="off" spellCheck={false} placeholder="common" />
            </label>
          )}
        </div>
        <fieldset className="flex flex-col gap-1.5">
          <legend className="mb-1 text-xs text-ink-2">What the agent may do here</legend>
          {(
            [
              ["read", "Read only", "It can look things up. It cannot send, post or change anything."],
              ["write", "Read and change", "It can also send, post and save, but each one still waits for a yes."],
            ] as const
          ).map(([value, label, hint]) => (
            <label key={value} className="flex cursor-pointer items-start gap-2">
              <input type="radio" name={`access-${app.id}`} checked={access === value} onChange={() => setAccess(value)} className="mt-1" />
              <span>
                <span className="font-medium text-ink">{label}</span> <span className="text-ink-3">{hint}</span>
              </span>
            </label>
          ))}
        </fieldset>
        <div className="flex flex-wrap items-center gap-2">
          <Button type="submit" size="sm" loading={busy} disabled={!clientId.trim()}>
            Save
          </Button>
          <span className="text-xs text-ink-3">Redirect address to register: <code className="font-mono">{suite.redirect_uri}</code></span>
        </div>
      </form>
      <div className="flex flex-wrap items-center gap-2 border-t border-hairline pt-3">
        {suite.connected ? (
          <>
            <span className="text-xs text-ink-2" role="status">Signed in as {suite.account_email || suite.account_name || "you"}</span>
            <Button size="xs" variant="outline" onClick={() => void signOut()}>Sign out</Button>
          </>
        ) : (
          <Button size="sm" variant="outline" disabled={!suite.configured} onClick={() => void signIn()}>
            Sign in as me
          </Button>
        )}
        {!suite.configured && <span className="text-xs text-ink-3">Save the company app first. Then each employee signs in once.</span>}
      </div>
      <details className="text-xs text-ink-3">
        <summary className="cursor-pointer">Permissions requested</summary>
        <p className="mt-1 break-words font-mono">{suite.scopes}</p>
      </details>
    </div>
  );
}

function AppCard({ app, primary, onChange }: { app: ConnectionApp; primary: boolean; onChange: () => void }) {
  return (
    <li className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card" data-testid={`connection-${app.id}`}>
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <h3 className="text-ui font-medium text-ink">{app.name}</h3>
          <p className="text-xs text-ink-3">{app.blurb}</p>
        </div>
        <Badge variant={BADGE[app.status]}>{app.status_label}</Badge>
      </div>
      <p className="text-xs text-ink-2">{app.proof}</p>
      <p className="text-xs text-ink-3">Signs in with: {app.auth}</p>
      <p className="text-xs text-ink-2">{app.risk_note}</p>
      <ul className="flex flex-col gap-1" aria-label={`${app.name} tools`}>
        {app.tools.map((t) => (
          <li key={t.name} className="flex flex-wrap items-center justify-between gap-2 text-sm">
            <span className="text-ink">{t.label}</span>
            <Badge size="sm" variant={t.access === "write" ? "warning" : "outline"}>
              {t.access === "write" ? "Needs your yes" : "Read only"}
            </Badge>
          </li>
        ))}
      </ul>
      {app.can_connect && primary && <SignIn app={app} onChange={onChange} />}
      {!app.can_connect && <p className="text-xs text-ink-3">{app.status === "defined" ? "Cannot be connected yet." : "Setup form coming."}</p>}
      <details className="text-xs text-ink-2">
        <summary className="cursor-pointer font-medium text-ink">What your admin does</summary>
        <ol className="mt-2 flex list-decimal flex-col gap-1.5 pl-4">
          {app.admin_steps.map((s) => <li key={s}>{s}</li>)}
        </ol>
      </details>
    </li>
  );
}

/** The company's app library: what Ergon can connect to, how far each is proven, and who may do what. */
export function ConnectionsPanel() {
  const [apps, setApps] = useState<ConnectionApp[] | null>(null);

  const load = useCallback(async () => {
    const res = await listConnections();
    if (res.ok) setApps(res.data.apps);
    else toast.error(res.error || "Could not load connections.");
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  if (!apps) return <p className="text-sm text-ink-3">Loading…</p>;
  const count = (s: ConnectionApp["status"]) => apps.filter((a) => a.status === s).length;
  const firstOf = (a: ConnectionApp) => apps.find((x) => x.provider === a.provider)?.id === a.id;

  return (
    <section className="flex min-w-0 flex-col gap-4" data-testid="connections-panel">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-ui font-medium text-ink">Connections</h2>
          <p className="text-xs text-ink-3">
            Apps your agents can work in. Anything that sends, posts, spends or deletes waits for an approval first. Each company approves each app once.
          </p>
        </div>
        <div className="w-28 sm:w-36"><Illo name="team" /></div>
      </div>
      <div className="grid gap-3 sm:grid-cols-3">
        <MetricCard label="Proven" value={count("proven")} context="Tried on a real account" />
        <MetricCard label="Built" value={count("built")} context="Works against a stand-in, not yet a real account" />
        <MetricCard label="Not yet proven" value={count("defined")} context="Described, cannot run yet" />
      </div>
      <ul className="grid gap-3 lg:grid-cols-2">
        {apps.map((a) => <AppCard key={a.id} app={a} primary={firstOf(a)} onChange={() => void load()} />)}
      </ul>
    </section>
  );
}
