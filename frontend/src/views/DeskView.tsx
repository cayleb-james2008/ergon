import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { MetricCard } from "@/components/arc/metric-card/metric-card";
import "@/components/arc/tokens.css";
import { Illo } from "@/components/illos/Illo";
import { Inbox, Mail, Package, Receipt } from "lucide-react";
import { Empty, SectionTitle } from "@/parts";
import { Button } from "@/components/ui/button";
import { Pill } from "@/components/kibo-ui/pill";
import { call } from "@/lib/api";

type Employee = { id: string; name: string; role: string };
type MailItem = { id: string; from?: string; to?: string; subject: string; body?: string; action: string; owner: string; reason: string; access: string; unsure?: boolean };
type Case = {
  id: string; status: string; mode: string; subject: string;
  estimate?: { total_change_cents: number; new_total_cents: number } | null;
  reply?: { body: string; decision_id?: string | null };
  amendment?: { signoff_decision_id?: string };
};
type Contract = { id: string; customer: string; version: number; status: string; total_cents: number };
type Order = { id: string; customer: string; status: string; total_cents: number; version: number; parts: Record<string, { label: string; owner: string; status: string }> };
type Estimates = { cases: Case[]; contracts: Record<string, Contract>; config?: { default_mode?: string; estimator?: string } };

const money = (c: number) => new Intl.NumberFormat("en-US", { style: "currency", currency: "USD" }).format(c / 100);
const STATUS: Record<string, string> = { reply_held: "Reply waiting for approval", amended: "Contract waiting for sign-off", needs_review: "Needs a person", verified: "Signed off" };

const ORDER_STATUS: Record<string, string> = { open: "In progress", blocked: "Has a problem", complete: "Complete" };

/** The office desk: company mail routed to whoever owns it, and customer change requests priced for the estimator to approve. */
export function DeskView({ isAdmin }: { isAdmin: boolean }) {
  const [people, setPeople] = useState<Employee[]>([]);
  const [who, setWho] = useState("");
  const [audit, setAudit] = useState(false);
  const [mail, setMail] = useState<MailItem[]>([]);
  const [est, setEst] = useState<Estimates | null>(null);
  const [orders, setOrders] = useState<Order[]>([]);
  const [loaded, setLoaded] = useState(false);

  const load = useCallback(async () => {
    const d = await call<{ employees: Employee[] }>("/api/desk/directory");
    const emps = d.ok ? d.data.employees : [];
    setPeople(emps);
    const me = who || emps[0]?.id || "";
    if (!who && me) setWho(me);
    if (me) {
      const m = await call<{ mail: MailItem[] }>(`/api/desk/mail?as=${encodeURIComponent(me)}${audit ? "&view=audit" : ""}`);
      setMail(m.ok ? m.data.mail : []);
    }
    const e = await call<Estimates>("/api/desk/estimates");
    setEst(e.ok ? e.data : null);
    const o = await call<{ orders: Order[] }>("/api/desk/orders");
    setOrders(o.ok ? o.data.orders : []);
    setLoaded(true);
  }, [who, audit]);

  useEffect(() => void load(), [load]);

  const settle = async (id: string, approve: boolean) => {
    const r = await call<{ outcome?: string }>(`/api/decisions/${id}/${approve ? "approve" : "deny"}`, { method: "POST" });
    if (r.ok) toast.success(r.data.outcome || "Done");
    else toast.error("Only the estimator can settle this. Switch to them first.");
    void load();
  };

  const setMode = async (mode: "draft" | "auto") => {
    const r = await call("/api/desk/estimating/mode", { method: "POST", body: { mode, confirm: mode === "auto" } });
    if (!r.ok) return toast.error(r.error);
    toast.success(mode === "auto" ? "Replies now send automatically." : "Replies wait for approval.");
    void load();
  };

  const nameOf = (id: string) => people.find((p) => p.id === id)?.name || id;
  const cases = est?.cases ?? [];
  const contracts = Object.values(est?.contracts ?? {});
  const waiting = cases.filter((c) => c.status === "reply_held" || c.status === "amended").length;
  const routed = mail.filter((m) => m.action === "routed").length;
  const auto = est?.config?.default_mode === "auto";

  if (loaded && people.length === 0)
    return (
      <section aria-label="Office desk" className="mx-auto flex w-full min-w-0 max-w-[820px] flex-col gap-8" data-testid="desk-view">
        <h1 className="text-title font-medium text-ink">Office desk</h1>
        <div className="rounded-xl border border-dashed border-hairline p-6">
          <Illo name="team">Set your people up under People and connect Outlook in Settings. Company mail is then routed to its owner here.</Illo>
        </div>
      </section>
    );

  return (
    <section aria-label="Office desk" className="arc-scope mx-auto flex w-full min-w-0 max-w-[820px] flex-col gap-8" data-testid="desk-view">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <h1 className="text-title font-medium text-ink">Office desk</h1>
        {isAdmin && est && (
          <div className="flex items-center gap-2 text-sm text-ink-2">
            Estimate replies
            <Button size="xs" variant={auto ? "outline" : "default"} onClick={() => void setMode("draft")}>Wait for approval</Button>
            <Button size="xs" variant={auto ? "default" : "outline"} onClick={() => void setMode("auto")}>Send automatically</Button>
          </div>
        )}
      </div>

      <div className="grid min-w-0 gap-2 sm:grid-cols-3 sm:gap-3">
        <MetricCard label="Waiting on you" value={waiting} context={waiting ? "Estimates to approve" : "Nothing waiting"} />
        <MetricCard label="Mail routed" value={routed} context={`In ${nameOf(who)}'s view`} />
        <MetricCard label="Contracts" value={contracts.length} context="Live from the price book" />
      </div>

      <section aria-label="Estimates" className="flex flex-col gap-2">
        <SectionTitle icon={Receipt} title="Estimates" count={waiting} />
        {cases.length === 0 ? (
          <Empty icon={Receipt} title="No change requests yet" description="When a customer asks for a change, the estimate and its reply wait here." />
        ) : (
          <ul className="flex flex-col divide-y divide-hairline rounded-xl border border-hairline bg-surface px-4 [&>li]:py-3.5">
            {cases.map((c) => {
              const pending = c.status === "reply_held" ? c.reply?.decision_id : c.status === "amended" ? c.amendment?.signoff_decision_id : null;
              return (
                <li key={c.id} className="flex min-w-0 flex-col gap-2">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-ui font-medium text-ink">{c.subject}</span>
                    <Pill>{STATUS[c.status] ?? c.status.replace("_", " ")}</Pill>
                  </div>
                  {c.estimate && (
                    <p className="text-sm tabular-nums text-ink-2">
                      Change {money(c.estimate.total_change_cents)}, contract now {money(c.estimate.new_total_cents)}
                    </p>
                  )}
                  {c.reply?.body && <pre className="max-h-40 overflow-auto whitespace-pre-wrap rounded-md bg-board p-2 text-sm text-ink">{c.reply.body}</pre>}
                  {pending && (
                    <div className="flex gap-2">
                      <Button size="sm" onClick={() => void settle(pending, true)}>{c.status === "amended" ? "Sign off" : "Approve and send"}</Button>
                      <Button size="sm" variant="outline" onClick={() => void settle(pending, false)}>Deny</Button>
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </section>

      {orders.length > 0 && (
        <section aria-label="Orders" className="flex flex-col gap-2">
          <SectionTitle icon={Package} title="Orders" />
          <ul className="flex flex-col divide-y divide-hairline rounded-xl border border-hairline bg-surface px-4 [&>li]:py-3.5">
            {orders.map((o) => (
              <li key={o.id} className="flex min-w-0 flex-col gap-1">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="text-ui font-medium text-ink">{o.customer}</span>
                  <Pill>{ORDER_STATUS[o.status] ?? o.status}</Pill>
                  <span className="text-sm tabular-nums text-ink-2">{money(o.total_cents)}</span>
                </div>
                <p className="text-sm text-ink-2">
                  {Object.values(o.parts).map((p) => `${p.label}: ${nameOf(p.owner)} (${p.status === "done" ? "done" : p.status === "blocked" ? "problem" : "waiting"})`).join(", ")}
                </p>
              </li>
            ))}
          </ul>
        </section>
      )}

      <section aria-label="Company mail" className="flex flex-col gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <SectionTitle icon={Mail} title="Company mail" />
          <select aria-label="Viewing as" value={who} onChange={(e) => setWho(e.target.value)} className="focus-ring rounded-md border border-hairline bg-surface px-2 py-1 text-sm text-ink">
            {people.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
          {isAdmin && (
            <label className="flex items-center gap-1.5 text-sm text-ink-2">
              <input type="checkbox" checked={audit} onChange={(e) => setAudit(e.target.checked)} /> Audit everything
            </label>
          )}
        </div>
        {mail.length === 0 ? (
          <Empty icon={Inbox} title={`Nothing for ${nameOf(who)} yet`} description="Mail routed to them shows up here." />
        ) : (
          <ul className="flex flex-col divide-y divide-hairline rounded-xl border border-hairline bg-surface px-4 [&>li]:py-3.5">
            {mail.map((m) => (
              <li key={m.id} className="flex min-w-0 flex-col gap-1">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="text-ui font-medium text-ink">{m.subject}</span>
                  <Pill>{m.access}</Pill>
                  {m.action === "routed" && <Pill>Routed to {nameOf(m.owner)}</Pill>}
                  {m.unsure && <Pill>Agent unsure</Pill>}
                </div>
                {m.from && <p className="text-sm text-ink-2">From {m.from} to {m.to}</p>}
                <p className="text-sm text-ink-2">{m.reason}</p>
                {m.body && <p className="whitespace-pre-wrap text-sm text-ink">{m.body}</p>}
              </li>
            ))}
          </ul>
        )}
      </section>
    </section>
  );
}
