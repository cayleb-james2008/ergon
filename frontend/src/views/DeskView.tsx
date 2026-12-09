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
import { CustomerJobs, DeskSetup } from "./DeskSetup";

type Employee = { id: string; name: string; role: string; area?: string; duties?: string[] };
type MailItem = { id: string; from?: string; to?: string; subject: string; body?: string; action: string; owner: string; reason: string; access: string; unsure?: boolean };
type Case = {
  id: string; status: string; mode: string; subject: string;
  estimate?: { total_change_cents: number; new_total_cents: number } | null;
  reply?: { body: string; decision_id?: string | null };
  amendment?: { signoff_decision_id?: string };
};
type Contract = { id: string; customer: string; project?: string; version: number; status: string; total_cents: number };
type Order = { id: string; customer: string; status: string; total_cents: number; version: number; parts: Record<string, { label: string; owner: string; status: string }> };
type Estimates = { cases: Case[]; contracts: Record<string, Contract>; config?: { default_mode?: string; estimator?: string } };

const money = (c: number) => new Intl.NumberFormat("en-US", { style: "currency", currency: "USD" }).format(c / 100);
const STATUS: Record<string, string> = { reply_held: "Reply waiting for approval", reply_ready: "Reply drafted: send it from your mail", amended: "Contract waiting for sign-off", needs_review: "Needs a person", verified: "Signed off" };

const ACCESS: Record<string, string> = { owner: "Owner", "handed over": "Handed over", audit: "Audit copy", "heads-up": "Heads-up" };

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
  const [setupOpen, setSetupOpen] = useState(false);
  const [notInstalled, setNotInstalled] = useState(false);
  const [me, setMe] = useState("");

  const load = useCallback(async () => {
    const d = await call<{ employees: Employee[]; sees_estimates?: boolean; me?: string }>("/api/desk/directory");
    if (!d.ok && d.status === 404) {
      setNotInstalled(true);
      setLoaded(true);
      return;
    }
    setNotInstalled(false);
    const emps = d.ok ? d.data.employees : [];
    setPeople(emps);
    // Employees read their own mail; an admin can look through anyone's.
    const self = d.ok ? emps.find((e) => e.id === d.data.me)?.id : undefined;
    setMe(self ?? "");
    const me = (isAdmin && who) || self || (isAdmin ? emps[0]?.id : "") || "";
    if (!who && me) setWho(me);
    if (me) {
      const m = await call<{ mail: MailItem[] }>(`/api/desk/mail?as=${encodeURIComponent(me)}${audit ? "&view=audit" : ""}`);
      setMail(m.ok ? m.data.mail : []);
    }
    // Estimates and orders are for the estimator, project managers and admins; everyone else sees their mail.
    if (d.ok && d.data.sees_estimates) {
      const e = await call<Estimates>("/api/desk/estimates");
      setEst(e.ok ? e.data : null);
      // A new company lands on setup, and it stays open while they fill it in.
      if (e.ok && !e.data.config) setSetupOpen(true);
      const o = await call<{ orders: Order[] }>("/api/desk/orders");
      setOrders(o.ok ? o.data.orders : []);
    }
    setLoaded(true);
  }, [who, audit, isAdmin]);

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
  const waiting = cases.filter((c) => c.status === "reply_held" || c.status === "amended" || c.status === "reply_ready").length;
  const routed = mail.filter((m) => m.action === "routed").length;
  const auto = est?.config?.default_mode === "auto";
  const showSetup = isAdmin && setupOpen;

  const installDesk = async () => {
    const r = await call("/api/suite/install", { method: "POST", body: { item_id: "desk-suite" } });
    if (r.ok) {
      toast.success("Office desk turned on.");
      void load();
    } else toast.error(r.error || "Could not turn on Office desk.");
  };

  if (loaded && notInstalled)
    return (
      <section aria-label="Office desk" className="mx-auto flex w-full min-w-0 max-w-[820px] flex-col gap-6" data-testid="desk-view">
        <h1 className="text-title font-medium text-ink">Office desk</h1>
        <div className="flex flex-col items-start gap-4 rounded-xl border border-dashed border-hairline p-6">
          <Illo name="team">Office desk is an optional app for estimating, price books, leads, and mail routing.</Illo>
          {isAdmin && (
            <Button size="sm" onClick={() => void installDesk()}>Turn on Office desk</Button>
          )}
        </div>
      </section>
    );

  if (loaded && people.length === 0)
    return (
      <section aria-label="Office desk" className="mx-auto flex w-full min-w-0 max-w-[820px] flex-col gap-8" data-testid="desk-view">
        <h1 className="text-title font-medium text-ink">Office desk</h1>
        <div className="rounded-xl border border-dashed border-hairline p-6">
          <Illo name="team">Add people under People first, then set up estimating and who handles what here.</Illo>
        </div>
      </section>
    );

  return (
    <section aria-label="Office desk" className="arc-scope mx-auto flex w-full min-w-0 max-w-[820px] flex-col gap-8" data-testid="desk-view">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <h1 className="text-title font-medium text-ink">Office desk</h1>
        {isAdmin && (
          <div className="flex flex-wrap items-center gap-2 text-sm text-ink-2">
            {est?.config && (
              <>
                Estimate replies
                <Button size="xs" variant={auto ? "outline" : "default"} onClick={() => void setMode("draft")}>Wait for approval</Button>
                <Button size="xs" variant={auto ? "default" : "outline"} onClick={() => void setMode("auto")}>Send automatically</Button>
                <Button size="xs" variant="outline" aria-expanded={showSetup} onClick={() => setSetupOpen(!showSetup)}>{showSetup ? "Close setup" : "Set up"}</Button>
              </>
            )}
          </div>
        )}
      </div>

      {showSetup && <DeskSetup people={people} jobs={contracts} onSaved={() => void load()} />}

      {est && <div className="grid min-w-0 gap-2 sm:grid-cols-3 sm:gap-3">
        <MetricCard label="Waiting on you" value={waiting} context={waiting ? "Estimates to approve or send" : "Nothing waiting"} />
        <MetricCard label="Mail routed" value={routed} context={who ? `In ${nameOf(who)}'s view` : "Across the company"} />
        <MetricCard label="Customer jobs" value={contracts.length} context="Priced from your price list" />
      </div>}

      {est && <section aria-label="Estimates" className="flex flex-col gap-2">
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
      </section>}

      {!isAdmin && me && est?.config?.estimator === me && (
        <div className="rounded-lg border border-hairline bg-surface p-4"><CustomerJobs jobs={contracts} onSaved={() => void load()} /></div>
      )}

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
          <SectionTitle icon={Mail} title={isAdmin ? "Company mail" : "Your mail"} />
          {isAdmin && <select aria-label="Viewing as" value={who} onChange={(e) => setWho(e.target.value)} className="focus-ring rounded-md border border-hairline bg-surface px-2 py-1 text-sm text-ink">
            {people.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>}
          {isAdmin && (
            <label className="flex min-h-11 items-center gap-1.5 text-sm text-ink-2 sm:min-h-8">
              <input type="checkbox" checked={audit} onChange={(e) => setAudit(e.target.checked)} /> Audit everything
            </label>
          )}
        </div>
        {mail.length === 0 ? (
          <Empty icon={Inbox} title={isAdmin ? `Nothing for ${nameOf(who)} yet` : "Nothing for you yet"} description={isAdmin ? "Mail routed to them shows up here." : "Mail that is yours shows up here, even when it lands in someone else's inbox."} />
        ) : (
          <ul className="flex flex-col divide-y divide-hairline rounded-xl border border-hairline bg-surface px-4 [&>li]:py-3.5">
            {mail.map((m) => (
              <li key={m.id} className="flex min-w-0 flex-col gap-1">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="text-ui font-medium text-ink">{m.subject}</span>
                  <Pill>{m.access === "owner" && !isAdmin ? "Yours to handle" : (ACCESS[m.access] ?? m.access)}</Pill>
                  {m.action === "routed" && <Pill>{!isAdmin && m.owner === who ? "Passed on to you" : `Passed on to ${nameOf(m.owner)}`}</Pill>}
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
