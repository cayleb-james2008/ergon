import { useCallback, useEffect, useState, type FormEvent } from "react";
import { toast } from "sonner";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { SegmentedControl, SegmentedControlItem } from "@/components/ui/segmented-control";
import {
  approveCatalogUpdates,
  createDesktopPairToken,
  fetchDesktopNodes,
  type DesktopNode,
  disconnectPluginOAuth,
  getDeskInbox,
  setDeskInbox,
  type DeskInbox,
  listCatalogUpdates,
  rollBackCatalogUpdates,
  type CatalogUpdate,
  listConnections,
  savePluginOAuthApp,
  setConnectionAccess,
  signInWith,
  type Connection,
  type ConnectionsPayload,
} from "@/lib/api";
import { splitUpdates } from "@/lib/catalog";

/** What a permission means, in plain words. Anything not listed is shown as the provider names it. */
const SCOPE_WORDS: Record<string, string> = {
  "User.Read": "See who you are",
  "Mail.Read": "Read your mail",
  "Mail.ReadWrite": "Read and organise your mail",
  "Mail.Send": "Send mail as you (always asks you first)",
  "Calendars.Read": "Read your calendar",
  "Calendars.ReadWrite": "Read and change your calendar",
  "Files.Read": "Read your files",
  "Files.ReadWrite": "Read and change your files",
  "ChannelMessage.Read.All": "Read Teams channel messages",
  "ChannelMessage.Send": "Post in Teams channels (always asks you first)",
  "Team.ReadBasic.All": "See which teams you are in",
  "gmail.readonly": "Read your Gmail",
  "gmail.modify": "Read and organise your Gmail",
  "calendar.readonly": "Read your calendar",
  "calendar": "Read and change your calendar",
  "drive.readonly": "Read your Drive files",
  "drive.file": "Add and change files Ergon makes in Drive",
  "documents.readonly": "Read your documents",
  "documents": "Read and change your documents",
  "spreadsheets.readonly": "Read your spreadsheets",
  "spreadsheets": "Read and change your spreadsheets",
  "presentations.readonly": "Read your presentations",
  "presentations": "Read and change your presentations",
};
const HIDDEN_SCOPES = new Set(["openid", "email", "profile", "offline_access"]);

function scopeWords(scopes: string | null): string[] {
  const out = new Set<string>();
  for (const raw of (scopes ?? "").split(/\s+/)) {
    const key = raw.split("/").pop() ?? raw;
    if (raw && !HIDDEN_SCOPES.has(raw)) out.add(SCOPE_WORDS[key] ?? key);
  }
  return [...out];
}

const BRAND = { microsoft: "Microsoft", google: "Google" } as const;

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
      <p className="font-medium text-ink">One-time setup, done once for the whole company</p>
      <p className="text-ink-2">
        {BRAND[provider]} only lets an app sign people in after it is registered with them. You do that once here; after that, everyone just signs in on {BRAND[provider]}'s own page, and no password is ever typed into Ergon.
      </p>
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

/** Admin switch on the Microsoft 365 card: new mail in each person's connected inbox goes through the office desk. Read-only; nothing is sent. */
function EmailRouting({ connected }: { connected: boolean }) {
  const [inbox, setInbox] = useState<DeskInbox | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    void getDeskInbox().then((r) => r.ok && setInbox(r.data));
  }, []);
  if (!inbox) return null;
  const flip = async () => {
    setBusy(true);
    const res = await setDeskInbox(!inbox.enabled);
    setBusy(false);
    if (res.ok) {
      setInbox(res.data);
      toast.success(res.data.enabled ? "Email routing is on." : "Email routing is off.");
    } else toast.error(res.error || "Could not change email routing.");
  };
  return (
    <div className="flex flex-wrap items-center gap-2 rounded-md bg-board p-3 text-sm" data-testid="email-routing">
      <div className="min-w-0 flex-1">
        <p className="font-medium text-ink">Email routing</p>
        <p className="text-xs text-ink-3">
          Check each person's connected Outlook inbox and send new mail to whoever owns it in the office desk. It also reads sent mail to remind people of promises they made to customers before they are due. It only reads, and replies still wait for approval.
          {!connected && " It starts working for each person once they sign in."}
          {inbox.enabled && inbox.checked_ms ? ` Last checked ${new Date(inbox.checked_ms).toLocaleTimeString()}.` : ""}
        </p>
      </div>
      <Button size="xs" variant={inbox.enabled ? "default" : "outline"} loading={busy} aria-pressed={inbox.enabled} onClick={() => void flip()}>
        {inbox.enabled ? "On" : "Off"}
      </Button>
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
    const error = await signInWith(c.provider!);
    setBusy(false);
    if (error) toast.error(error);
  };

  return (
    <li className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card" data-testid={`connection-${c.id}`}>
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <h3 className="text-ui font-medium text-ink">{c.name}</h3>
          <p className="text-sm text-ink-2">{c.blurb}</p>
        </div>
        {data.can_manage && <div className="flex shrink-0 items-center gap-1.5">
          <Badge variant={built ? "success" : "warning"}>{built ? "Built" : "Not yet proven"}</Badge>
          <Badge variant={RISK[c.risk]}>{c.risk} risk</Badge>
        </div>}
      </div>

      {data.can_manage && <p className="text-xs text-ink-3">{c.proof_note}</p>}

      {data.can_manage && <ul className="flex flex-wrap gap-1.5" aria-label="What it can do">
        {c.tools.map((t) => (
          <li key={t.name}>
            <Badge variant={t.write ? "warning" : "secondary"}>
              {t.label}
              {t.write ? (t.needs_approval ? " · asks you first" : " · writes") : " · read"}
            </Badge>
          </li>
        ))}
      </ul>}
      {data.can_manage && <p className="text-xs text-ink-3">
        {c.risk_note} How it signs in: {c.auth}.
      </p>}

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

      {oauth && c.connected && (
        <div className="flex flex-col gap-1 text-xs text-ink-3">
          <p className="font-medium text-ink-2">What Ergon can do on your account</p>
          <ul className="list-disc pl-5">
            {scopeWords(c.scopes).map((w) => (
              <li key={w}>{w}</li>
            ))}
          </ul>
        </div>
      )}

      <div className="flex flex-wrap items-center gap-2">
        <span className="text-sm text-ink-2" role="status">
          {c.status === "connected"
            ? `Signed in${c.account ? ` as ${c.account}` : ""}`
            : c.status === "not_available"
              ? "Cannot be connected yet"
              : oauth && !c.configured
                ? data.can_manage ? "Needs one-time company setup" : "Ask your administrator to set this up once"
                : "Not signed in"}
        </span>
        {c.status === "not_available" && (
          <Button size="xs" variant="outline" disabled>
            Connect
          </Button>
        )}
        {oauth && c.configured && c.status !== "connected" && (
          <Button size="xs" loading={busy} onClick={() => void signIn()}>
            Sign in with {BRAND[c.provider!]}
          </Button>
        )}
        {oauth && c.status !== "connected" && data.can_manage && (
          <Button size="xs" variant="outline" onClick={() => setOpen((o) => !o)}>
            {open ? "Hide setup" : c.configured ? "Change company setup" : "Set up sign-in"}
          </Button>
        )}
        {oauth && c.connected && (
          <Button size="xs" variant="outline" disabled={busy} onClick={() => void act(() => disconnectPluginOAuth(c.provider!), "Disconnected. You can also remove Ergon under your account's app permissions.")}>
            Disconnect
          </Button>
        )}
        {!oauth && built && (
          <span className="text-xs text-ink-3">The engine works; setting it up from this screen is not built yet.</span>
        )}
      </div>

      {c.id === "m365" && data.can_manage && <EmailRouting connected={c.connected} />}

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
  const { listed, reworded } = splitUpdates(updates);
  return (
    <div className="flex flex-col gap-2 rounded-lg border border-hairline bg-surface p-4 shadow-card" data-testid="catalog-updates">
      <h3 className="text-ui font-medium text-ink">{updates.length ? "App list updates are waiting for you" : "App list updates"}</h3>
      <ul className="flex flex-col gap-1 text-sm text-ink-2">
        {listed.map((u) => (
          <li key={u.id}>
            <span className="font-medium text-ink">{u.name}</span>: {u.changes.join(", ")}
            {u.refused && <span className="text-destructive-foreground"> Will not be applied, because {u.refused}.</span>}
          </li>
        ))}
        {reworded > 0 && <li>{reworded === 1 ? "1 app has" : `${reworded} apps have`} small wording or setting changes.</li>}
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
const SETUP_URL = "https://github.com/cayleb-james2008/ergon/releases/latest/download/Ergon-Setup.exe";

/** The person's own Windows computer: what their agent works in, in the background. */
function YourComputer() {
  const [nodes, setNodes] = useState<DesktopNode[]>([]);
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    void fetchDesktopNodes().then((r) => {
      if (r.ok) setNodes(r.data.nodes);
    });
  }, []);
  const makeCode = async () => {
    setBusy(true);
    const res = await createDesktopPairToken();
    setBusy(false);
    if (!res.ok || !res.data.pairing_code) return toast.error((!res.ok && res.error) || "Could not make a code.");
    setCode(res.data.pairing_code);
  };
  return (
    <div className="flex min-w-0 flex-col gap-2 rounded-lg bg-board p-4 text-sm text-ink-2" data-testid="your-computer">
      <h3 className="text-ui font-medium text-ink">Your computer</h3>
      <p>Connect your Windows computer and your agent can work in its apps while you carry on. Anything that sends, deletes or buys waits for your yes.</p>
      {nodes.length > 0 && <p>Connected: {nodes.map((n) => n.name).join(", ")}</p>}
      {code ? (
        <>
          <p>
            On that computer, <a className="underline" href={SETUP_URL}>download Ergon setup</a>, open it, paste this code and press Install. The code works once.
          </p>
          <Input readOnly value={code} aria-label="Connection code" onFocus={(e) => e.currentTarget.select()} />
          <Button size="sm" variant="outline" className="self-start" onClick={() => void navigator.clipboard?.writeText(code).then(() => toast.success("Code copied."))}>
            Copy code
          </Button>
        </>
      ) : (
        <Button size="sm" className="self-start" disabled={busy} onClick={() => void makeCode()}>
          Connect a computer
        </Button>
      )}
    </div>
  );
}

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

  // Only an administrator can set an app up; everyone else sees the ones they can sign in to.
  const shown = data?.connections.filter((c) => data.can_manage || c.connected || (c.provider && c.configured)) ?? [];

  return (
    <section className="flex min-w-0 flex-col gap-3" data-testid="connections-panel">
      <div>
        <h2 className="text-ui font-medium text-ink">Connections</h2>
        <p className="text-xs text-ink-3">
          {data && !data.can_manage ? "Sign in once and your agent can work with your mail, calendar and files. Nothing is sent without your yes." : <>Connect the apps your agents work in. Sign in on the service's own page; no passwords or keys are typed into Ergon. Reading is free; anything that sends, posts or changes something waits for a person to approve it. Each service still needs a one-time company setup (for Microsoft and Google, registering the app once), and your IT admin may need to consent.</>}
        </p>
      </div>
      <YourComputer />
      {data?.can_manage && <CatalogUpdates canManage />}
      {!data ? (
        <p className="text-sm text-ink-3">Loading…</p>
      ) : shown.length === 0 ? (
        <p className="text-sm text-ink-2">No apps to sign in to yet. Your administrator adds them.</p>
      ) : (
        <ul className="flex min-w-0 flex-col gap-3">
          {shown.map((c) => (
            <ConnectionCard key={c.id} c={c} data={data} reload={load} />
          ))}
        </ul>
      )}
    </section>
  );
}
