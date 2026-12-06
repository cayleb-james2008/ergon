import { useCallback, useEffect, useState, type FormEvent } from "react";
import { AlertTriangle, CheckCircle2, DatabaseZap, RefreshCw, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { call } from "@/lib/api";

type Saved = { kind: string; every_hours?: number; last_ok_ms?: number; last_error?: string };
type Dataset = { source: string; rows: number; imported_ms?: number; saved?: Saved | null };

const KINDS: { id: string; kind?: string; app?: string; label: string; hint: string; needs: "file" | "connection" | "sheet" | "none" }[] = [
  { id: "file", label: "A spreadsheet or export in Ergon's files", hint: "File name, for example old-invoices.csv", needs: "file" },
  { id: "outlook", label: "Your Outlook mail (Microsoft 365)", hint: "", needs: "none" },
  { id: "googlesheet", label: "A Google Sheet (your own Google account)", hint: "Link to the sheet", needs: "sheet" },
  { id: "hubspot-contacts", kind: "rest", app: "hubspot-contacts", label: "HubSpot contacts", hint: "HubSpot private app access token", needs: "connection" },
  { id: "hubspot-companies", kind: "rest", app: "hubspot-companies", label: "HubSpot companies", hint: "HubSpot private app access token", needs: "connection" },
  { id: "hubspot-deals", kind: "rest", app: "hubspot-deals", label: "HubSpot deals", hint: "HubSpot private app access token", needs: "connection" },
  { id: "postgres", label: "PostgreSQL database", hint: "postgres://user:password@host:5432/database", needs: "connection" },
  { id: "mysql", label: "MySQL or MariaDB database", hint: "mysql://user:password@host:3306/database", needs: "connection" },
  { id: "sqlserver", label: "SQL Server database", hint: "server=tcp:host,1433;user=name;password=...;database=name", needs: "connection" },
  { id: "sqlite", label: "SQLite database file", hint: "File name, for example company.db", needs: "file" },
  { id: "access", label: "Access database file", hint: "File name, for example jobs.mdb", needs: "file" },
];
const EVERY = [
  { label: "Only once", hours: 0 },
  { label: "Every day", hours: 24 },
  { label: "Every week", hours: 168 },
];

const rowsOf = (n: number) => `${n.toLocaleString()} ${n === 1 ? "row" : "rows"}`;
const when = (ms?: number) => (ms ? new Date(ms).toLocaleString() : "never");

/** Admin only: bring in what the company used before, and keep it fresh. Ergon only reads. */
export function ImportPanel() {
  const [sets, setSets] = useState<Dataset[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [kind, setKind] = useState("file");
  const [name, setName] = useState("");
  const [where, setWhere] = useState("");
  const [query, setQuery] = useState("");
  const [hours, setHours] = useState(0);
  const k = KINDS.find((x) => x.id === kind)!;

  const load = useCallback(async () => {
    const res = await call<{ sources: Dataset[] }>("/api/import/sources");
    if (res.ok) setSets(res.data.sources);
  }, []);
  useEffect(() => {
    void load();
  }, [load]);

  const add = async (e: FormEvent) => {
    e.preventDefault();
    setBusy("add");
    const res = await call<{ rows: number }>("/api/import/sources", {
      method: "POST",
      body: { name: name.trim(), kind: k.kind ?? kind, ...(k.app ? { app: k.app } : {}), every_hours: hours, ...(k.needs === "none" ? {} : { [k.needs]: where.trim() }), ...(query.trim() ? { query: query.trim() } : {}) },
    });
    setBusy(null);
    if (!res.ok) return toast.error(res.error || "Could not bring that in.");
    toast.success(`Brought in ${rowsOf(res.data.rows)}. Your agents can search them now.`);
    setName("");
    setWhere("");
    setQuery("");
    await load();
  };
  const act = async (id: string, path: string, method: string, done: string) => {
    setBusy(id);
    const res = await call(path, { method, ...(method === "POST" ? { body: {} } : {}) });
    setBusy(null);
    if (!res.ok) toast.error(res.error || "That did not work.");
    else toast.success(done);
    await load();
  };

  if (!sets) return null;
  const saved = sets.filter((s) => s.saved);
  const partOf = (n: string) => sets.filter((s) => s.source === n || s.source.startsWith(`${n}-`));
  const loose = sets.filter((s) => !s.saved && !saved.some((v) => s.source.startsWith(`${v.source}-`)));

  return (
    <section aria-labelledby="import-heading" className="flex flex-col gap-3 border-t border-hairline pt-4" data-testid="import-panel">
      <div>
        <h3 id="import-heading" className="inline-flex items-center gap-2 text-base font-medium text-ink">
          <DatabaseZap className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />
          Bring in old data
          <span className="text-sm font-normal text-ink-2">{rowsOf(sets.reduce((n, s) => n + s.rows, 0))}</span>
        </h3>
        <p className="text-sm text-ink-2">
          Pull in what the company used before, so every agent knows it. Ergon only reads; use an account that can only read.
        </p>
      </div>

      {(saved.length > 0 || loose.length > 0) && (
        <ul className="flex flex-col divide-y divide-hairline rounded-lg border border-hairline">
          {saved.map((s) => {
            const err = s.saved?.last_error;
            const rows = partOf(s.source).reduce((n, d) => n + d.rows, 0);
            return (
              <li key={s.source} className="flex flex-wrap items-center gap-3 px-4 py-3.5">
                {err ? <AlertTriangle className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-label="Needs a look" /> : <CheckCircle2 className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-label="Up to date" />}
                <div className="min-w-0 flex-1">
                  <p className="truncate text-base font-medium text-ink">{s.source}</p>
                  <p className="text-sm text-ink-2">
                    {rowsOf(rows)}, updated {when(s.saved?.last_ok_ms)}
                    {s.saved?.every_hours ? `, refreshed every ${s.saved.every_hours === 24 ? "day" : s.saved.every_hours === 168 ? "week" : `${s.saved.every_hours} hours`}` : ""}
                  </p>
                  {err && <p role="alert" className="text-sm text-destructive-foreground">Last refresh failed: {err}. The old data is still there.</p>}
                </div>
                <Button variant="outline" size="sm" loading={busy === s.source} onClick={() => void act(s.source, `/api/import/sources/${encodeURIComponent(s.source)}/run`, "POST", "Refreshed.")}>
                  <RefreshCw className="size-3.5" strokeWidth={1.75} aria-hidden="true" />
                  Refresh now
                </Button>
                <Button variant="ghost" size="sm" aria-label={`Stop refreshing ${s.source}`} disabled={busy === s.source} onClick={() => void act(s.source, `/api/import/sources/${encodeURIComponent(s.source)}`, "DELETE", "Stopped. What was brought in stays.")}>
                  <Trash2 className="size-3.5" strokeWidth={1.75} aria-hidden="true" />
                </Button>
              </li>
            );
          })}
          {loose.map((s) => (
            <li key={s.source} className="flex items-center gap-3 px-4 py-3.5">
              <CheckCircle2 className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
              <div className="min-w-0 flex-1">
                <p className="truncate text-base font-medium text-ink">{s.source}</p>
                <p className="text-sm text-ink-2">{rowsOf(s.rows)}, brought in {when(s.imported_ms)}</p>
              </div>
            </li>
          ))}
        </ul>
      )}

      <form onSubmit={(e) => void add(e)} className="flex flex-col gap-2.5 rounded-lg bg-board p-4">
        <label className="flex flex-col gap-1 text-sm text-ink-2">
          Where is it?
          <select value={kind} onChange={(e) => { setKind(e.target.value); setWhere(""); }} className="min-h-10 rounded-md border border-hairline bg-surface px-3 text-base text-ink">
            {KINDS.map((x) => <option key={x.id} value={x.id}>{x.label}</option>)}
          </select>
        </label>
        <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="What to call it, for example old-accounting" aria-label="Name" autoComplete="off" spellCheck={false} />
        {k.needs === "none" ? (
          <p className="text-sm text-ink-2">Brings in your own inbox, read only. Sign in to Microsoft 365 under Connections first. Other people's mail is never pulled in this way.</p>
        ) : (
        <Input type={k.needs === "connection" ? "password" : "text"} value={where} onChange={(e) => setWhere(e.target.value)} placeholder={k.hint} aria-label={k.needs === "connection" ? "Connection" : k.needs === "sheet" ? "Sheet link" : "File name"} autoComplete="off" spellCheck={false} />
        )}
        {k.needs === "connection" && (
          <Input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Only part of it? One SELECT here. Empty brings in everything" aria-label="Only this part" autoComplete="off" spellCheck={false} />
        )}
        <label className="flex flex-col gap-1 text-sm text-ink-2">
          Keep it fresh
          <select value={hours} onChange={(e) => setHours(Number(e.target.value))} className="min-h-10 rounded-md border border-hairline bg-surface px-3 text-base text-ink">
            {EVERY.map((x) => <option key={x.hours} value={x.hours}>{x.label}</option>)}
          </select>
        </label>
        <div>
          <Button type="submit" loading={busy === "add"} disabled={!name.trim() || (k.needs !== "none" && !where.trim())}>
            Bring it in
          </Button>
        </div>
        {k.needs === "connection" && <p className="text-sm text-ink-2">The connection is stored encrypted and never shown again.</p>}
        {k.needs === "sheet" && <p className="text-sm text-ink-2">Sign in to Google under Connections first. The first row is read as the column names.</p>}
      </form>
    </section>
  );
}
