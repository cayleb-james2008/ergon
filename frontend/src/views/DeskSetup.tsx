import { useCallback, useEffect, useState, type FormEvent } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { call } from "@/lib/api";

type Person = { id: string; name: string; area?: string; duties?: string[] };
type Setup = { estimator: string; signature: string; prices: string; change_fee_pct: number; restock_pct: number; sending: boolean; mail_send_on: boolean };
type Job = { id: string; customer: string; project?: string; total_cents: number };

const money = (c: number) => new Intl.NumberFormat("en-US", { style: "currency", currency: "USD" }).format(c / 100);
const field = "flex flex-col gap-1 text-xs font-medium text-ink";
const select = "h-9 rounded-md border border-hairline bg-surface px-2 text-sm text-ink";

/** Admin setup for the office desk: who prices changes, the price list, who handles what mail, and customer jobs. */
export function DeskSetup({ people, jobs, onSaved }: { people: Person[]; jobs: Job[]; onSaved: () => void }) {
  const [s, setS] = useState<Setup | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    const r = await call<Setup>("/api/desk/setup");
    if (r.ok) setS(r.data);
  }, []);
  useEffect(() => void load(), [load]);

  const save = async (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    const f = new FormData(e.currentTarget);
    const host = String(f.get("host") || "").trim();
    const port = Number(f.get("port") || 587);
    const body = {
      estimator: f.get("estimator"),
      signature: f.get("signature"),
      prices: f.get("prices"),
      change_fee_pct: Number(f.get("change_fee_pct") || 0),
      restock_pct: Number(f.get("restock_pct") || 0),
      smtp: host ? { host, port, security: port === 465 ? "smtps" : "starttls", username: f.get("username"), password: f.get("password"), from: f.get("from") || f.get("username") } : undefined,
    };
    setBusy(true);
    const r = await call<Setup>("/api/desk/setup", { method: "POST", body });
    setBusy(false);
    if (!r.ok) return toast.error(r.error);
    setS(r.data);
    toast.success("Estimating is set up.");
    onSaved();
  };

  const saveHandles = async (e: FormEvent<HTMLFormElement>, id: string) => {
    e.preventDefault();
    const f = new FormData(e.currentTarget);
    const r = await call("/api/desk/handles", { method: "POST", body: { id, area: f.get("area"), duties: f.get("duties") } });
    if (!r.ok) return toast.error(r.error);
    toast.success("Saved.");
    onSaved();
  };

  if (!s) return null;
  const estimatorName = people.find((p) => p.id === s.estimator)?.name;

  return (
    <div className="flex flex-col gap-5 rounded-lg border border-hairline bg-surface p-4" data-testid="desk-setup">
      <form onSubmit={(e) => void save(e)} className="flex flex-col gap-3">
        <h3 className="text-ui font-medium text-ink">Estimating</h3>
        <div className="grid gap-3 sm:grid-cols-2">
          <label className={field}>
            Who prices change requests
            <select name="estimator" defaultValue={s.estimator} required className={select}>
              <option value="">Pick a person</option>
              {people.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
            </select>
          </label>
          <label className={field}>
            Signature on replies
            <Textarea name="signature" rows={2} defaultValue={s.signature} placeholder={"Ana Cruz\nEstimating, Your Company"} />
          </label>
        </div>
        <label className={field}>
          Price list
          <span className="font-normal text-ink-2">One item per line: name, price, install price, other names customers use (split with /). Pasting from a spreadsheet works.</span>
          <Textarea name="prices" rows={5} defaultValue={s.prices} placeholder={"Task chair, 390, 45, office chair / chair\nBleacher section, 14,250, 2,100, bleachers"} className="font-mono text-xs" />
        </label>
        <div className="flex flex-wrap gap-3">
          <label className={field}>Change order fee (%)<Input name="change_fee_pct" type="number" min={0} max={100} step="0.1" defaultValue={s.change_fee_pct} className="w-28" /></label>
          <label className={field}>Restocking fee on returns (%)<Input name="restock_pct" type="number" min={0} max={100} step="0.1" defaultValue={s.restock_pct} className="w-28" /></label>
        </div>
        <details className="rounded-md border border-hairline p-3 text-sm text-ink-2">
          <summary className="inline-flex min-h-8 cursor-pointer items-center text-ink">
            {s.sending ? "Replies go out from a connected mailbox" : `Replies are drafted for ${estimatorName ?? "the estimator"} to send from their own mail`}
          </summary>
          <p className="mt-2">To let Ergon send replies itself (always after a yes, unless you switch on automatic sending), enter the mailbox it sends from. For Outlook this is smtp.office365.com, port 587.</p>
          {!s.mail_send_on && <p className="mt-1">Sending is also switched off on this server until whoever runs it turns it on.</p>}
          <div className="mt-2 grid gap-2 sm:grid-cols-2">
            <label className={field}>Mail server<Input name="host" placeholder="smtp.office365.com" autoComplete="off" /></label>
            <label className={field}>Port<Input name="port" type="number" defaultValue={587} /></label>
            <label className={field}>Username<Input name="username" autoComplete="off" /></label>
            <label className={field}>Password<Input name="password" type="password" autoComplete="new-password" /></label>
            <label className={field}>Send as (email)<Input name="from" type="email" /></label>
          </div>
        </details>
        <Button type="submit" size="sm" className="self-start" disabled={busy}>Save estimating</Button>
      </form>

      <section className="flex flex-col gap-2">
        <h3 className="text-ui font-medium text-ink">Who handles what</h3>
        <p className="text-xs text-ink-2">Mail that mentions these words goes to that person, even if it landed in someone else's inbox. For example, installs: install, crew, delivery window.</p>
        <ul className="flex flex-col divide-y divide-hairline">
          {people.map((p) => (
            <li key={p.id} className="py-2">
              <form onSubmit={(e) => void saveHandles(e, p.id)} className="grid items-end gap-2 sm:grid-cols-[10rem_1fr_2fr_auto]">
                <span className="self-center text-sm text-ink">{p.name}</span>
                <label className={field}>Area<Input name="area" defaultValue={p.area} placeholder="Not set yet" /></label>
                <label className={field}>Words that mean it's theirs<Input name="duties" defaultValue={(p.duties ?? []).join(", ")} placeholder="Words, split with commas" /></label>
                <Button type="submit" size="sm" variant="outline">Save</Button>
              </form>
            </li>
          ))}
        </ul>
      </section>

      <CustomerJobs jobs={jobs} onSaved={onSaved} />
    </div>
  );
}

/** Customer jobs: what each customer bought, so their change requests can be priced. Admins and the estimator add them. */
export function CustomerJobs({ jobs, onSaved }: { jobs: Job[]; onSaved: () => void }) {
  const addJob = async (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    const form = e.currentTarget;
    const r = await call("/api/desk/contracts", { method: "POST", body: Object.fromEntries(new FormData(form)) });
    if (!r.ok) return toast.error(r.error);
    form.reset();
    toast.success("Job added. Change requests from that email are priced against it.");
    onSaved();
  };
  return (
    <section className="flex flex-col gap-2">
      <h3 className="text-ui font-medium text-ink">Customer jobs</h3>
      <p className="text-xs text-ink-2">A change request is priced against the job of the customer who sent it.</p>
      {jobs.length > 0 && (
        <ul className="text-sm text-ink">
          {jobs.map((j) => <li key={j.id}>{j.customer}{j.project ? ` · ${j.project}` : ""} · <span className="font-mono tabular-nums">{money(j.total_cents)}</span></li>)}
        </ul>
      )}
      <form onSubmit={(e) => void addJob(e)} className="grid gap-2 sm:grid-cols-2">
        <label className={field}>Customer<Input name="customer" required placeholder="Harbor Dental" /></label>
        <label className={field}>Project<Input name="project" placeholder="Lobby refresh" /></label>
        <label className={field}>Contact name<Input name="contact" placeholder="Kim Park" /></label>
        <label className={field}>Contact email<Input name="contact_email" type="email" required placeholder="kim@harbordental.com" /></label>
        <label className={`${field} sm:col-span-2`}>What they bought<Input name="items" required placeholder="12 task chairs, 2 bleacher sections" /></label>
        <Button type="submit" size="sm" variant="outline" className="self-start">Add job</Button>
      </form>
    </section>
  );
}
