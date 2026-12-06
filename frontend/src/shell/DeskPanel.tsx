// Office desk: company-wide mail routing and automatic estimating, on the shared company database.
// Talks to /api/desk/* (mail view per person, inbound demo mail, estimates) and settles approvals via /api/decisions.
import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { PanelModal } from "@/shell/PanelModal";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";

type Employee = { id: string; name: string; role: string; email: string };
type MailItem = { id: string; from?: string; to?: string; subject: string; body?: string; action: string; owner: string; recipient?: string; reason: string; access: string; unsure?: boolean };
type Case = {
  id: string; status: string; mode: string; from: string; subject: string; contract_id: string;
  estimate?: { total_change_cents: number; new_total_cents: number } | null;
  reply?: { body: string; decision_id?: string | null; delivery: string };
  amendment?: { version: number; signoff_decision_id?: string };
};
type Contract = { id: string; customer: string; project: string; version: number; status: string; total_cents: number };

const money = (c: number) => `${c < 0 ? "-" : ""}$${(Math.abs(c) / 100).toLocaleString("en-US", { minimumFractionDigits: 2 })}`;

const SCENARIOS: { label: string; hint: string; mail: Record<string, string> }[] = [
  { label: "Customer asks Joe for a price change", hint: "Estimating work in the wrong inbox; Joe's agent hands it to Dana and the quote starts.", mail: { from: "kdoyle@maplegrove-schools.example", to: "joe@demo-furnishings.example", subject: "Change request: library order", body: "Hi Joe,\n\nWe need to change the chairs from 120 to 150 and add 2 more shelving units for the library. How much would that cost?\n\nThanks,\nKaren" } },
  { label: "Install date lands with Joe", hint: "Sasha's job; routed to Sasha.", mail: { from: "principal@oakridge-elem.example", to: "joe@demo-furnishings.example", subject: "Install date for library shelving", body: "Hi Joe, can your crew install the shelving the week of Jan 12? Site access is through the loading dock and the elevator is reserved Tuesday." } },
  { label: "Past-due invoice lands with Marcus", hint: "Lena's job; routed to Lena.", mail: { from: "ap@riverton-ps.example", to: "marcus@demo-furnishings.example", subject: "Invoice 4471 is past due", body: "Hello, our records show invoice 4471 unpaid. Please send a remittance advice." } },
  { label: "Damaged pallets land with Lena", hint: "Marcus's job; routed to Marcus.", mail: { from: "carrier@northeast-freight.example", to: "lena@demo-furnishings.example", subject: "Pallets arrived damaged at the dock", body: "Two pallets of shelving arrived damaged. Bill of lading attached." } },
];

async function api<T = unknown>(method: string, path: string, body?: unknown): Promise<{ ok: boolean; data: T; error?: string }> {
  try {
    const r = await fetch(path, { method, credentials: "same-origin", headers: body ? { "Content-Type": "application/json" } : undefined, body: body ? JSON.stringify(body) : undefined });
    const data = await r.json().catch(() => ({}));
    return r.ok ? { ok: true, data } : { ok: false, data, error: (data as { error?: string }).error || `HTTP ${r.status}` };
  } catch {
    return { ok: false, data: {} as T, error: "Could not reach the server" };
  }
}

export function DeskPanel({ open, onOpenChange, activePersonId }: { open: boolean; onOpenChange: (o: boolean) => void; activePersonId: string }) {
  const [tab, setTab] = useState<"mail" | "estimates">("mail");
  const [people, setPeople] = useState<Employee[]>([]);
  const [who, setWho] = useState("");
  const [audit, setAudit] = useState(false);
  const [mail, setMail] = useState<MailItem[]>([]);
  const [cases, setCases] = useState<Case[]>([]);
  const [contracts, setContracts] = useState<Record<string, Contract>>({});
  const [mode, setMode] = useState<"draft" | "auto">("draft");
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    const d = await api<{ employees: Employee[] }>("GET", "/api/desk/directory");
    const emps = d.data.employees || [];
    setPeople(emps);
    const who2 = who || emps[0]?.id || "";
    if (!who && who2) setWho(who2);
    if (who2) {
      const m = await api<{ mail: MailItem[] }>("GET", `/api/desk/mail?as=${encodeURIComponent(who2)}${audit ? "&view=audit" : ""}`);
      setMail(m.data.mail || []);
    }
    const e = await api<{ cases: Case[]; contracts: Record<string, Contract> }>("GET", "/api/desk/estimates");
    setCases(e.data.cases || []);
    setContracts(e.data.contracts || {});
  }, [who, audit]);

  useEffect(() => {
    if (open) void load();
  }, [open, load]);

  const send = async (m: Record<string, string>) => {
    setBusy(true);
    const r = await api("POST", "/api/desk/inbound", { ...m, mode });
    setBusy(false);
    if (r.ok) toast.success("Email delivered to the shared inbox"); else toast.error(r.error || "Failed");
    void load();
  };

  const settle = async (decisionId: string, approve: boolean) => {
    const r = await api<{ outcome?: string }>("POST", `/api/decisions/${decisionId}/${approve ? "approve" : "deny"}`);
    if (r.ok) toast.success(r.data.outcome || "Done"); else toast.error(r.error || "Switch to the estimator to settle this");
    void load();
  };

  const nameOf = (id: string) => people.find((p) => p.id === id)?.name || id;
  const estimator = "dana-whitfield";

  return (
    <PanelModal open={open} onOpenChange={onOpenChange} title="Office desk" description="Everyone's agent reads the same company mail log, and estimating runs on the shared price book." panelId="desk-panel" className="max-w-3xl">
      <div className="mb-4 flex gap-2" role="tablist">
        {(["mail", "estimates"] as const).map((t) => (
          <Button key={t} role="tab" aria-selected={tab === t} variant={tab === t ? "default" : "outline"} size="sm" onClick={() => setTab(t)}>
            {t === "mail" ? "Company mail" : "Estimates"}
          </Button>
        ))}
        <div className="ml-auto flex items-center gap-2 text-sm text-ink-2">
          Replies:
          <Button size="sm" variant={mode === "draft" ? "default" : "outline"} onClick={() => setMode("draft")}>Draft for approval</Button>
          <Button size="sm" variant={mode === "auto" ? "default" : "outline"} onClick={() => setMode("auto")}>Send automatically</Button>
        </div>
      </div>

      <section aria-label="Demo emails" className="mb-5">
        <h3 className="mb-2 text-sm font-medium text-ink">Send a demo email</h3>
        <div className="grid gap-2 sm:grid-cols-2">
          {SCENARIOS.map((s) => (
            <button key={s.label} type="button" disabled={busy} onClick={() => void send(s.mail)} className="focus-ring rounded-sm border border-hairline p-2.5 text-left hover:bg-board">
              <span className="block text-sm text-ink">{s.label}</span>
              <span className="block text-sm text-ink-2">{s.hint}</span>
            </button>
          ))}
        </div>
      </section>

      {tab === "mail" ? (
        <section aria-label="Mail view">
          <div className="mb-3 flex flex-wrap items-center gap-2">
            <label className="text-sm text-ink-2" htmlFor="desk-who">Viewing as</label>
            <select id="desk-who" value={who} onChange={(e) => setWho(e.target.value)} className="focus-ring rounded-sm border border-hairline bg-surface px-2 py-1.5 text-sm text-ink">
              {people.map((p) => <option key={p.id} value={p.id}>{p.name} ({p.role})</option>)}
            </select>
            <label className="flex items-center gap-1.5 text-sm text-ink-2"><input type="checkbox" checked={audit} onChange={(e) => setAudit(e.target.checked)} /> Audit view (admin)</label>
          </div>
          {people.length === 0 && <p className="text-sm text-ink-2">No demo data yet. An admin can load it with POST /api/desk/demo/seed.</p>}
          {mail.length === 0 && people.length > 0 && <p className="text-sm text-ink-2">Nothing for {nameOf(who)} yet. They only see mail that is theirs.</p>}
          <ul className="space-y-2">
            {mail.map((m) => (
              <li key={m.id} className="rounded-sm border border-hairline p-3">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="text-sm font-medium text-ink">{m.subject}</span>
                  <Badge variant="outline">{m.access}</Badge>
                  {m.action === "routed" && <Badge>Routed to {nameOf(m.owner)}</Badge>}
                  {m.unsure && <Badge variant="outline">Agent unsure</Badge>}
                </div>
                {m.from && <p className="mt-1 text-sm text-ink-2">From {m.from} to {m.to}</p>}
                <p className="mt-1 text-sm text-ink-2">{m.reason}</p>
                {m.body && <p className="mt-2 whitespace-pre-wrap text-sm text-ink">{m.body}</p>}
              </li>
            ))}
          </ul>
        </section>
      ) : (
        <section aria-label="Estimates">
          {Object.values(contracts).length > 0 && (
            <div className="mb-4 grid gap-2 sm:grid-cols-2">
              {Object.values(contracts).map((c) => (
                <div key={c.id} className="rounded-sm border border-hairline p-3">
                  <p className="text-sm font-medium text-ink">{c.id} · v{c.version}</p>
                  <p className="text-sm text-ink-2">{c.customer}</p>
                  <p className="text-sm text-ink">{money(c.total_cents)} <Badge variant="outline">{c.status}</Badge></p>
                </div>
              ))}
            </div>
          )}
          {cases.length === 0 && <p className="text-sm text-ink-2">No estimates yet. Send the customer change request above.</p>}
          <ul className="space-y-2">
            {cases.map((c) => {
              const pending = c.status === "reply_held" ? c.reply?.decision_id : c.status === "amended" ? c.amendment?.signoff_decision_id : null;
              return (
                <li key={c.id} className="rounded-sm border border-hairline p-3">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-sm font-medium text-ink">{c.id} · {c.subject}</span>
                    <Badge>{c.status.replace("_", " ")}</Badge>
                    <Badge variant="outline">{c.mode}</Badge>
                  </div>
                  {c.estimate && <p className="mt-1 text-sm text-ink-2">Change {money(c.estimate.total_change_cents)} → contract {money(c.estimate.new_total_cents)}</p>}
                  {c.reply?.body && <pre className="mt-2 max-h-48 overflow-auto whitespace-pre-wrap rounded-sm bg-board p-2 text-sm text-ink">{c.reply.body}</pre>}
                  {pending && (
                    activePersonId === estimator ? (
                      <div className="mt-2 flex gap-2">
                        <Button size="sm" onClick={() => void settle(pending, true)}>{c.status === "amended" ? "Verify" : "Approve and send"}</Button>
                        <Button size="sm" variant="outline" onClick={() => void settle(pending, false)}>Deny</Button>
                      </div>
                    ) : <p className="mt-2 text-sm text-ink-2">Waiting on Dana Whitfield. Switch to Dana to approve or deny.</p>
                  )}
                </li>
              );
            })}
          </ul>
        </section>
      )}
    </PanelModal>
  );
}
