import { useCallback, useEffect, useState, type FormEvent } from "react";
import { toast } from "sonner";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { SegmentedControl, SegmentedControlItem } from "@/components/ui/segmented-control";
import {
  approveCatalogUpdates,
  disconnectPluginOAuth,
  listCatalogUpdates,
  rollBackCatalogUpdates,
  type CatalogUpdate,
  listConnections,
  savePluginOAuthApp,
  setConnectionAccess,
  startPluginOAuth,
  type Connection,
  type ConnectionsPayload,
} from "@/lib/api";

const RISK = { low: "success", medium: "warning", high: "error" } as const;

function SetupForm({ c, redirect, onDone }: { c: Connection; redirect: string | null; onDone: () => void }) {
  const [clientId, setClientId] = useState(c.client_id ?? "");
  const [tenant, setTenant] = useState(c.tenant ?? "");
  const [secret, setSecret] = useState("");
  const [busy, setBusy] = useState(false);
  const provider = c.provider!;

  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    const res = await savePluginOAuthApp({
      provider,
      client_id: clientId.trim(),
      ...(provider === "microsoft" ? { tenant: tenant.trim() } : {}),
      ...(secret.trim() ? { client_secret: secret.trim() } : {}),
    });
    setBusy(false);
    if (!res.ok) return toast.error(res.error || "Could not save.");
    setSecret("");
    toast.success("Saved. Now press Sign in.");
    onDone();
  };

  return (
    <div className="flex flex-col gap-3 rounded-md bg-board p-3 text-sm">
      <p className="font-medium text-ink">One-time setup for your company</p>
      <ol className="list-decimal space-y-1 pl-5 text-ink-2">
        {c.setup.map((s) => (
          <li key={s}>{s}</li>
        ))}
      </ol>
      {redirect && (
        <p className="text-xs text-ink-3">
          Redirect address: <code className="select-all font-mono text-ink-2">{redirect}</code>
        </p>
      )}
      {c.scopes && (
        <p className="text-xs text-ink-3">
          Permissions asked for ({c.access === "read_only" ? "read only" : "read and write"}):{" "}
          <span className="font-mono">{c.scopes}</span>
        </p>
      )}
      <form onSubmit={(e) => void save(e)} className="flex flex-col gap-2">
        <Input value={clientId} onChange={(e) => setClientId(e.target.value)} placeholder="Application (client) ID" aria-label="Application client ID" autoComplete="off" spellCheck={false} />
        {provider === "microsoft" && (
          <Input value={tenant} onChange={(e) => setTenant(e.target.value)} placeholder="Directory (tenant) ID or your company's domain" aria-label="Tenant" autoComplete="off" spellCheck={false} />
        )}
        <Input
          type="password"
          value={secret}
          onChange={(e) => setSecret(e.target.value)}
          placeholder={c.has_client_secret ? "Secret saved. Paste a new one to replace it" : "Client secret"}
          aria-label="Client secret"
          autoComplete="off"
          spellCheck={false}
        />
        <div>
          <Button type="submit" size="sm" loading={busy} disabled={!clientId.trim()}>
            Save
          </Button>
        </div>
      </form>
    </div>
  );
}

function ConnectionCard({ c, data, reload }: { c: Connection; data: ConnectionsPayload; reload: () => Promise<void> }) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const built = c.proof === "built";
  const oauth = c.provider !== null;

  const act = async (fn: () => Promise<{ ok: boolean; error?: string }>, done?: string) => {
    setBusy(true);
    const res = await fn();
    setBusy(false);
    if (!res.ok) return toast.error(res.error || "That did not work.");
    if (done) toast.success(done);
    await reload();
  };

  const signIn = async () => {
    setBusy(true);
    const res = await startPluginOAuth(c.provider!, "/");
    setBusy(false);
    if (!res.ok || !res.data.authorization_url) return toast.error(res.ok ? "No sign-in address came back." : res.error || "Could not start sign-in.");
    window.location.assign(res.data.authorization_url);
  };

  return (
    <li className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card" data-testid={`connection-${c.id}`}>
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <h3 className="text-ui font-medium text-ink">{c.name}</h3>
          <p className="text-sm text-ink-2">{c.blurb}</p>
        </div>
        <div className="flex shrink-0 items-center gap-1.5">
          <Badge variant={built ? "success" : "warning"}>{built ? "Built" : "Not yet proven"}</Badge>
          <Badge variant={RISK[c.risk]}>{c.risk} risk</Badge>
        </div>
      </div>

      <p className="text-xs text-ink-3">{c.proof_note}</p>

      <ul className="flex flex-wrap gap-1.5" aria-label="What it can do">
        {c.tools.map((t) => (
          <li key={t.name}>
            <Badge variant={t.write ? "warning" : "secondary"}>
              {t.label}
              {t.write ? (t.needs_approval ? " · asks you first" : " · writes") : " · read"}
            </Badge>
          </li>
        ))}
      </ul>
      <p className="text-xs text-ink-3">
        {c.risk_note} Signs in with: {c.auth}.
      </p>

      {built && data.can_manage && (
        <div className="flex flex-wrap items-center gap-2 text-sm">
          <span className="text-ink-2">Agents may</span>
          <SegmentedControl size="sm" aria-label={`${c.name} access`}>
            {(["read_only", "read_write"] as const).map((a) => (
              <SegmentedControlItem
                key={a}
                data-pressed={c.access === a ? "" : undefined}
                aria-pressed={c.access === a}
                onClick={() => void act(() => setConnectionAccess(c.id, a), a === "read_only" ? "Now read-only. Sign in again to apply it." : "Reading and writing allowed. Writes still ask first.")}
              >
                {a === "read_only" ? "Only read" : "Read and write"}
              </SegmentedControlItem>
            ))}
          </SegmentedControl>
        </div>
      )}

      <div className="flex flex-wrap items-center gap-2">
        <span className="text-sm text-ink-2" role="status">
          {c.status === "connected" ? `Connected${c.account ? ` as ${c.account}` : ""}` : c.status === "needs_setup" ? (c.configured ? "Ready to sign in" : "Not connected") : "Cannot be connected yet"}
        </span>
        {c.status === "not_available" && (
          <Button size="xs" variant="outline" disabled>
            Connect
          </Button>
        )}
        {oauth && c.status !== "connected" && data.can_manage && (
          <Button size="xs" variant="outline" onClick={() => setOpen((o) => !o)}>
            {open ? "Hide setup" : c.configured ? "Change setup" : "Connect"}
          </Button>
        )}
        {oauth && c.configured && c.status !== "connected" && (
          <Button size="xs" loading={busy} onClick={() => void signIn()}>
            Sign in
          </Button>
        )}
        {oauth && c.connected && (
          <Button size="xs" variant="outline" disabled={busy} onClick={() => void act(() => disconnectPluginOAuth(c.provider!), "Signed out.")}>
            Sign out
          </Button>
        )}
        {!oauth && built && (
          <span className="text-xs text-ink-3">The engine works; setting it up from this screen is not built yet.</span>
        )}
      </div>

      {open && oauth && <SetupForm c={c} redirect={data.redirect_uri} onDone={() => void reload()} />}
    </li>
  );
}

/** App catalog changes wait here until an administrator approves them; the last approval can be undone. */
function CatalogUpdates({ canManage }: { canManage: boolean }) {
  const [updates, setUpdates] = useState<CatalogUpdate[]>([]);
  const [canRollBack, setCanRollBack] = useState(false);
  const [busy, setBusy] = useState(false);
  const load = useCallback(async () => {
    const res = await listCatalogUpdates();
    if (res.ok) {
      setUpdates(res.data.updates);
      setCanRollBack(res.data.can_roll_back);
    }
  }, []);
  useEffect(() => {
    void load();
  }, [load]);
  const run = async (fn: typeof approveCatalogUpdates | typeof rollBackCatalogUpdates, done: string) => {
    setBusy(true);
    const res = await fn();
    setBusy(false);
    if (!res.ok) return toast.error(res.error || "That did not work.");
    toast.success(done);
    await load();
  };
  if (!updates.length && !canRollBack) return null;
  return (
    <div className="flex flex-col gap-2 rounded-lg border border-hairline bg-surface p-4 shadow-card" data-testid="catalog-updates">
      <h3 className="text-ui font-medium text-ink">{updates.length ? "App list updates are waiting for you" : "App list updates"}</h3>
      <ul className="flex flex-col gap-1 text-sm text-ink-2">
        {updates.map((u) => (
          <li key={u.id}>
            <span className="font-medium text-ink">{u.name}</span>: {u.changes.join(", ")}
            {u.refused && <span className="text-destructive-foreground"> Will not be applied, because {u.refused}.</span>}
          </li>
        ))}
      </ul>
      {canManage && (
        <div className="flex gap-2">
          {updates.length > 0 && (
            <Button size="sm" loading={busy} onClick={() => void run(approveCatalogUpdates, "Updates applied.")}>
              Approve updates
            </Button>
          )}
          {canRollBack && (
            <Button size="sm" variant="outline" disabled={busy} onClick={() => void run(rollBackCatalogUpdates, "Last update undone.")}>
              Undo last update
            </Button>
          )}
        </div>
      )}
    </div>
  );
}

/** The baseline apps in one standard shape. Anything that sends, posts or changes something still waits for approval. */
export function ConnectionsPanel() {
  const [data, setData] = useState<ConnectionsPayload | null>(null);
  const load = useCallback(async () => {
    const res = await listConnections();
    if (res.ok) setData(res.data);
    else toast.error(res.error || "Could not load connections.");
  }, []);
  useEffect(() => {
    void load();
  }, [load]);

  return (
    <section className="flex min-w-0 flex-col gap-3" data-testid="connections-panel">
      <div>
        <h2 className="text-ui font-medium text-ink">Connections</h2>
        <p className="text-xs text-ink-3">
          Connect the apps your agents work in. Reading is free; anything that sends, posts or changes something waits for a person to approve it. Each company approves each service once (for Microsoft and Google that is a one-time app registration, and your IT admin may need to consent).
        </p>
      </div>
      {data && <CatalogUpdates canManage={data.can_manage} />}
      {!data ? (
        <p className="text-sm text-ink-3">Loading…</p>
      ) : (
        <ul className="grid min-w-0 gap-3 lg:grid-cols-2">
          {data.connections.map((c) => (
            <ConnectionCard key={c.id} c={c} data={data} reload={load} />
          ))}
        </ul>
      )}
    </section>
  );
}
