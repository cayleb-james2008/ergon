import { useCallback, useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { Copy, History, Laptop, MoreHorizontal, Smartphone, UserPlus, Users } from "lucide-react";
import { Dot, PersonAvatar, SectionTitle, TONES, initialsOf } from "@/parts";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { Input } from "@/components/ui/input";
import {
  assignEmployeeModelKey,
  call,
  checkEmployeeModelKey,
  listAuthUsers,
  listEmployeeModelKeys,
  mintInstallerBundle,
  revokeEmployeeModelKey,
  updateAuthUser,
  type AuthRole,
  type AuthUserRecord,
  type EmployeeModelKey,
} from "@/lib/api";
import { roleLabel } from "@/lib/words";


/** 14 characters, no look-alikes (0/O, 1/l/I), from the browser's secure random source. */
function generatePassword(): string {
  const alphabet = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
  const bytes = new Uint8Array(14);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => alphabet[b % alphabet.length]).join("");
}

type Parsed = { name: string; email: string };

/** One person per line: "Full Name, work email". */
function parseLines(text: string): Parsed[] {
  return text
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean)
    .map((line) => {
      const [name, email = ""] = line.split(",").map((s) => s.trim());
      return { name, email: email.toLowerCase() };
    });
}

type Step = { id: string; text: string; later: boolean };
/** A joiner, leaver or restore waiting for the admin's yes: the checklist Ergon will follow, exactly. */
type Pending = { decision_id: string; summary: string; steps: Step[]; email?: string };
type Created = { display_name: string; username: string; password?: string; link?: string };

/** A sign-in link: one tap, once, within a week; the person then stays signed in for 30 days. */
async function firstLink(userId: string): Promise<string> {
  const res = await call<{ token: string; public_url?: string | null }>("/api/management/people/invite", { method: "POST", body: { user_id: userId } });
  return res.ok ? `${(res.data.public_url || window.location.origin).replace(/\/$/, "")}/#invite=${res.data.token}` : "";
}
type Change = { kind?: string; state?: string; name?: string; summary?: string; ts?: number; user_id?: string; undo_until_ms?: number };

const ask = (body: Record<string, unknown>) => call<Pending>("/api/management/it/changes", { method: "POST", body });
const decide = (id: string, yes: boolean) =>
  call<{ outcome?: string }>(`/api/decisions/${encodeURIComponent(id)}/${yes ? "approve" : "deny"}`, { method: "POST" });

const when = (ms?: number | null) => (ms ? new Date(ms).toLocaleDateString(undefined, { month: "short", day: "numeric" }) : "");

const SETUP_URL = "https://github.com/cayleb-james2008/ergon/releases/latest/download/Ergon-Setup.exe";

/** Puts one person's computer or phone in touch with Ergon. `network` is the company network's address, when there is one. */
function AddDevice({ user, network }: { user: AuthUserRecord; network: string | null }) {
  const first = user.display_name.split(" ")[0];
  const [code, setCode] = useState("");
  const [link, setLink] = useState("");
  const [busy, setBusy] = useState(false);

  const makeCode = async () => {
    setBusy(true);
    const res = await mintInstallerBundle(`${user.display_name}'s computer`, undefined, user.person_id);
    setBusy(false);
    if (!res.ok) return toast.error(res.error || "Could not make a code.");
    setCode(res.data.pairing_code ?? "");
  };
  const copySteps = () => {
    void navigator.clipboard?.writeText(`1. Download and open ${SETUP_URL}\n2. Paste this code and press Install:\n${code}`);
    toast.success(`Copied. Send it to ${first}.`);
  };
  const addPhone = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    const res = await call<{ outcome: string }>("/api/management/people/phone", { method: "POST", body: { user_id: user.id, code: link } });
    setBusy(false);
    if (!res.ok) return toast.error(res.error || "Could not add that phone.");
    setLink("");
    toast.success(`${first}'s phone is on the company network.`);
  };

  return (
    <div className="flex flex-col gap-5 rounded-lg bg-board p-4 text-sm text-ink-2" data-testid="add-device">
      <div className="flex flex-col gap-2">
        <h3 className="flex items-center gap-2 text-ui font-medium text-ink">
          <Laptop className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />
          Windows computer
        </h3>
        {code ? (
          <>
            <p>
              On {first}&rsquo;s computer, open <a href={SETUP_URL} className="text-ink underline">Ergon-Setup.exe</a>, paste this code and press Install. It works once, within a day.
            </p>
            <div className="flex min-w-0 items-center gap-2">
              <Input readOnly value={code} aria-label={`Computer code for ${user.display_name}`} className="min-w-0 flex-1 font-mono" />
              <Button size="sm" onClick={copySteps}>
                <Copy className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                Copy steps
              </Button>
            </div>
          </>
        ) : (
          <div><Button size="sm" loading={busy} onClick={() => void makeCode()}>Make a code</Button></div>
        )}
      </div>
      <div className="flex flex-col gap-2">
        <h3 className="flex items-center gap-2 text-ui font-medium text-ink">
          <Smartphone className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />
          Phone
        </h3>
        {network ? (
          <form onSubmit={(e) => void addPhone(e)} className="flex flex-col gap-2">
            <ol className="list-decimal space-y-1 pl-5">
              <li>Install the Tailscale app on {first}&rsquo;s phone.</li>
              <li>In its account settings choose a custom server and enter <span className="font-mono break-all text-ink">{network}</span></li>
              <li>Press sign in. The phone opens a page with a link or code. Send it to yourself and paste it here.</li>
            </ol>
            <div className="flex min-w-0 items-center gap-2">
              <Input value={link} onChange={(e) => setLink(e.target.value)} autoComplete="off" spellCheck={false} placeholder="Paste what the phone shows" aria-label={`Phone link for ${user.display_name}`} className="min-w-0 flex-1" />
              <Button type="submit" size="sm" loading={busy} disabled={!link.trim()}>Add phone</Button>
            </div>
            <p>Then {first} opens <span className="font-mono break-all text-ink">{window.location.origin}</span> on the phone and signs in.</p>
          </form>
        ) : (
          <p>{first} opens <span className="font-mono break-all text-ink">{window.location.origin}</span> on the phone and signs in.</p>
        )}
      </div>
    </div>
  );
}

/** One "Manage" button that opens a short list of actions; closes after a pick, on Escape or on a click elsewhere. */
function Manage({ name, children }: { name: string; children: (close: () => void) => ReactNode }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const away = (e: Event) => { if (!box.current?.contains(e.target as Node)) setOpen(false); };
    const esc = (e: KeyboardEvent) => { if (e.key === "Escape") setOpen(false); };
    document.addEventListener("pointerdown", away);
    document.addEventListener("keydown", esc);
    return () => { document.removeEventListener("pointerdown", away); document.removeEventListener("keydown", esc); };
  }, [open]);
  return (
    <div ref={box} className="relative">
      <Button variant="outline" size="xs" aria-expanded={open} aria-label={`Manage ${name}`} onClick={() => setOpen(!open)}>
        <MoreHorizontal strokeWidth={1.75} aria-hidden="true" />
        Manage
      </Button>
      {open && (
        <div role="menu" aria-label={`Actions for ${name}`} className="absolute right-0 z-20 mt-1 flex min-w-44 flex-col rounded-lg border border-hairline bg-surface p-1 shadow-lift [&>button]:justify-start [&>button]:border-transparent">
          {children(() => setOpen(false))}
        </div>
      )}
    </div>
  );
}

/** The People page: everyone's account, setting people up and seeing them out, and their AI keys (assigned only here, stored encrypted, never shown back). */
export function PeoplePanel() {
  const [users, setUsers] = useState<AuthUserRecord[]>([]);
  const [roles, setRoles] = useState<AuthRole[]>(["member"]);
  const [keys, setKeys] = useState<Record<string, EmployeeModelKey>>({});
  const [changes, setChanges] = useState<Change[]>([]);
  const [loading, setLoading] = useState(true);
  const [lines, setLines] = useState("");
  const [role, setRole] = useState<AuthRole>("member");
  const [busy, setBusy] = useState(false);
  const [pending, setPending] = useState<Pending[]>([]);
  const [leaving, setLeaving] = useState<string | null>(null);
  const [successor, setSuccessor] = useState("");
  const [created, setCreated] = useState<Created[]>([]);
  const [problems, setProblems] = useState<string[]>([]);
  const [companyKey, setCompanyKey] = useState(false);
  const [keyFor, setKeyFor] = useState<string | null>(null);
  const [keyDraft, setKeyDraft] = useState("");
  const [deviceFor, setDeviceFor] = useState<string | null>(null);
  const [network, setNetwork] = useState<string | null>(null);

  // Questions, passwords and problems appear under a list that may be longer than the screen.
  const news = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (pending.length || created.length || problems.length) news.current?.scrollIntoView({ block: "nearest" });
  }, [pending, created, problems]);

  const reload = useCallback(async () => {
    const [res, k, c] = await Promise.all([
      listAuthUsers(),
      listEmployeeModelKeys(),
      call<{ changes: Change[]; network?: string | null }>("/api/management/it/changes"),
    ]);
    if (res.ok) {
      setUsers(res.data.users);
      if (res.data.roles?.length) setRoles(res.data.roles);
    }
    if (k.ok) {
      setKeys(Object.fromEntries(k.data.keys.map((r) => [r.user_id, r])));
      setCompanyKey(k.data.company_key);
    }
    if (c.ok) {
      setChanges(c.data.changes ?? []);
      setNetwork(c.data.network ?? null);
    }
    setLoading(false);
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  /** Adds people to the sheet; earlier rows stay until the admin says they saved it. */
  const addToSheet = (rows: Created[]) => setCreated((cur) => [...cur.filter((c) => !rows.some((r) => r.username === c.username)), ...rows]);

  const review = async (e: FormEvent) => {
    e.preventDefault();
    const people = parseLines(lines);
    if (!people.length) return;
    setBusy(true);
    const asked: Pending[] = [];
    const failed: string[] = [];
    for (const p of people) {
      const res = await ask({ kind: "joiner", name: p.name, email: p.email, role });
      if (res.ok) asked.push({ ...res.data, email: p.email });
      else failed.push(`${p.name}: ${res.error || "could not be set up"}`);
    }
    setBusy(false);
    setPending((cur) => [...cur, ...asked]);
    setProblems(failed);
    if (asked.length) setLines("");
  };

  const startLeaving = async (u: AuthUserRecord) => {
    if (!successor) return;
    setBusy(true);
    const res = await ask({ kind: "leaver", user: u.id, successor });
    setBusy(false);
    if (!res.ok) return toast.error(res.error || "Could not prepare that.");
    setPending((cur) => [...cur, res.data]);
    setLeaving(null);
    setSuccessor("");
  };

  const bringBack = async (u: AuthUserRecord) => {
    const res = await ask({ kind: "restore", user: u.id });
    if (!res.ok) return toast.error(res.error || "Could not prepare that.");
    setPending((cur) => [...cur, res.data]);
  };

  /** Settles every pending change; a new person also gets a sign-in link for the sheet. */
  const settleAll = async (yes: boolean) => {
    setBusy(true);
    const made: Created[] = [];
    const outcomes: string[] = [];
    for (const p of pending) {
      const res = await decide(p.decision_id, yes);
      if (!res.ok) {
        outcomes.push(`${p.summary}: ${res.error || "did not go through"}`);
        continue;
      }
      if (res.data.outcome && !res.data.outcome.startsWith("Done")) outcomes.push(res.data.outcome);
      if (!yes || !p.email) continue;
      const all = await listAuthUsers();
      const u = all.ok ? all.data.users.find((x) => x.username === p.email) : undefined;
      if (!u) continue;
      const link = await firstLink(u.id);
      if (link) made.push({ display_name: u.display_name, username: u.username, link });
      else outcomes.push(`${u.display_name}: no sign-in link yet. Use Manage, then New sign-in link.`);
    }
    setBusy(false);
    setPending([]);
    setProblems(outcomes);
    if (made.length) addToSheet(made);
    if (yes && !outcomes.length) toast.success("Done.");
    await reload();
  };

  const where = network ? "once your computer or phone has been added to the company network" : "on a computer or a phone";
  const message = (c: Created) =>
    c.link
      ? `Tap to open Ergon (works once, within a week): ${c.link}\nYou stay signed in for 30 days. After that, ask for a new link.`
      : `Sign in at ${window.location.origin} with username ${c.username} and password ${c.password}`;
  const copy = (text: string, done: string) => {
    void navigator.clipboard?.writeText(text);
    toast.success(done);
  };
  const copySheet = () =>
    copy([`Open Ergon ${where}`, ...created.map((c) => `${c.display_name}\n${message(c)}`)].join("\n\n"), "Sign-in sheet copied. It is not shown again.");

  const newLink = async (u: AuthUserRecord) => {
    const link = await firstLink(u.id);
    if (!link) return toast.error("Could not make a link.");
    addToSheet([{ display_name: u.display_name, username: u.username, link }]);
    toast.success(`New sign-in link for ${u.display_name}.`);
  };

  const resetPassword = async (u: AuthUserRecord) => {
    const password = generatePassword();
    const res = await updateAuthUser(u.id, { password });
    if (res.ok) {
      addToSheet([{ display_name: u.display_name, username: u.username, password }]);
      toast.success(`New password set for ${u.display_name}.`);
    } else {
      toast.error(res.error || "Could not reset the password.");
    }
  };

  const toggleDisabled = async (u: AuthUserRecord) => {
    const res = await updateAuthUser(u.id, { disabled: !u.disabled });
    if (res.ok) await reload();
    else toast.error(res.error || "Could not change this account.");
  };

  const keyText = (u: AuthUserRecord) => {
    const k = keys[u.id];
    if (!k?.has_key) return companyKey ? "" : "No AI key";
    if (!k.check) return `AI key ${k.key_hint} not tested`;
    return k.check.ok ? `AI key ${k.key_hint} works` : `AI key not working${k.check.error ? `: ${k.check.error}` : ""}`;
  };
  const keyAct = async (res: Promise<Awaited<ReturnType<typeof checkEmployeeModelKey>>>, done: string) => {
    setBusy(true);
    const r = await res;
    setBusy(false);
    if (!r.ok) return toast.error(r.error || "That did not work.");
    setKeys((cur) => ({ ...cur, [r.data.user_id]: r.data }));
    if (r.data.check && !r.data.check.ok) toast.error(`The AI company refused this key${r.data.check.error ? `: ${r.data.check.error}` : ""}. Check it and try again.`);
    else toast.success(done);
  };
  const saveKey = async (e: FormEvent, u: AuthUserRecord) => {
    e.preventDefault();
    if (!keyDraft.trim()) return;
    await keyAct(assignEmployeeModelKey({ user_id: u.id, api_key: keyDraft.trim() }), "Key saved and tested.");
    setKeyDraft("");
    setKeyFor(null);
  };
  const leaverOpen = (u: AuthUserRecord) =>
    changes.some((c) => c.kind === "leaver" && c.user_id === u.id && c.state !== "restored" && (c.undo_until_ms ?? 0) > Date.now());
  const count = parseLines(lines).length;
  const others = (u: AuthUserRecord) => users.filter((x) => x.id !== u.id && !x.disabled);

  return (
    <div className="mx-auto flex w-full min-w-0 max-w-[820px] flex-col gap-8" data-testid="people-page">
      <header>
        <h1 id="people-heading" className="text-title font-medium text-ink">People</h1>
        <p className="mt-1 max-w-[65ch] text-sm text-ink-2">
          Everyone who can sign in to Ergon. Setting someone up or seeing them out shows you a checklist first. AI keys are stored encrypted and never shown again.
        </p>
      </header>
      <section aria-labelledby="people-heading" className="flex min-w-0 flex-col gap-8" data-testid="people-panel">
        {(loading || users.length > 0) && <div className="flex min-w-0 flex-col gap-2.5">
          <SectionTitle icon={Users} title="Your team" count={users.length} />
          {loading ? (
            <p className="text-sm text-ink-2">Loading people…</p>
          ) : (
            <ul className="flex flex-col divide-y divide-hairline rounded-xl border border-hairline bg-surface">
              {users.map((u, i) => (
                <li key={u.id} className="flex flex-col gap-2 px-4 py-3.5">
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <div className="flex min-w-0 items-center gap-3">
                      <PersonAvatar p={{ initials: initialsOf(u.display_name), name: u.display_name, tone: u.disabled ? "grey" : TONES[i % TONES.length] }} size={32} />
                      <div className="min-w-0">
                        <div className="truncate text-ui font-medium text-ink">
                          {u.display_name}
                          {u.disabled && <span className="ml-2 text-sm font-normal text-ink-2">(turned off)</span>}
                        </div>
                        <div className="flex flex-wrap items-center gap-x-1.5 text-sm break-words text-ink-2 [overflow-wrap:anywhere]">
                          <Dot className={u.disabled ? "bg-track" : u.last_login_ms ? "bg-dot-green" : "bg-dot-amber"} />
                          {roleLabel(u.role)}, {u.last_login_ms ? `last signed in ${when(u.last_login_ms)}` : "has not signed in yet"}{keyText(u) && `. ${keyText(u)}`}
                        </div>
                      </div>
                    </div>
                    <div className="flex items-center gap-1.5">
                      {!u.disabled && !keys[u.id]?.has_key && !companyKey && (
                        <Button size="xs" onClick={() => { setKeyFor(u.id); setKeyDraft(""); }}>Set up AI key</Button>
                      )}
                      {u.disabled && u.role !== "admin" && (
                        leaverOpen(u) ? (
                          <Button variant="outline" size="xs" onClick={() => void bringBack(u)}>Bring back</Button>
                        ) : (
                          <Button variant="outline" size="xs" onClick={() => void toggleDisabled(u)} aria-label={`Turn on the account for ${u.display_name}`}>Turn on</Button>
                        )
                      )}
                      <Manage name={u.display_name}>
                        {(close) => (
                          <>
                            {!u.disabled && (
                              <Button variant="ghost" size="sm" aria-label={`Add a device for ${u.display_name}`} onClick={() => { setDeviceFor(deviceFor === u.id ? null : u.id); close(); }}>Add a device</Button>
                            )}
                            {!u.disabled && (
                              <Button variant="ghost" size="sm" onClick={() => { setKeyFor(keyFor === u.id ? null : u.id); setKeyDraft(""); close(); }}>AI key</Button>
                            )}
                            {!u.disabled && u.role !== "admin" && (!u.has_password || !u.last_login_ms) && (
                              <Button variant="ghost" size="sm" aria-label={`New sign-in link for ${u.display_name}`} onClick={() => { close(); void newLink(u); }}>New sign-in link</Button>
                            )}
                            <Button variant="ghost" size="sm" aria-label={`Set a new password for ${u.display_name}`} onClick={() => { close(); void resetPassword(u); }}>New password</Button>
                            {u.role !== "admin" && !u.disabled && (
                              <>
                                <Button variant="ghost" size="sm" aria-label={`Turn off the account for ${u.display_name}`} onClick={() => { close(); void toggleDisabled(u); }}>Turn off</Button>
                                <Button variant="ghost" size="sm" onClick={() => { setLeaving(leaving === u.id ? null : u.id); setSuccessor(""); close(); }}>Leaving</Button>
                              </>
                            )}
                          </>
                        )}
                      </Manage>
                    </div>
                  </div>
                  {deviceFor === u.id && <AddDevice user={u} network={network} />}
                  {keyFor === u.id && (
                    <form onSubmit={(e) => void saveKey(e, u)} className="flex flex-wrap items-center gap-2">
                      <Input
                        type="password"
                        value={keyDraft}
                        onChange={(e) => setKeyDraft(e.target.value)}
                        autoComplete="off"
                        spellCheck={false}
                        placeholder={keys[u.id]?.has_key ? "Paste a new key to replace it" : "Paste their AI key"}
                        aria-label={`AI key for ${u.display_name}`}
                        className="min-w-0 flex-1"
                      />
                      <Button type="submit" size="xs" loading={busy} disabled={!keyDraft.trim()}>Save and test</Button>
                      {keys[u.id]?.has_key && (
                        <>
                          <Button type="button" size="xs" variant="outline" disabled={busy} onClick={() => void keyAct(checkEmployeeModelKey(u.id), "Checked.")}>Test</Button>
                          <Button type="button" size="xs" variant="outline" disabled={busy} onClick={() => void keyAct(revokeEmployeeModelKey(u.id), "Key removed.")}>Remove</Button>
                        </>
                      )}
                    </form>
                  )}
                  {leaving === u.id && (
                    <div className="flex flex-wrap items-center gap-2 text-xs text-ink-2">
                      <label className="flex items-center gap-2">
                        Who takes over {u.display_name.split(" ")[0]}&rsquo;s files and mail?
                        <select value={successor} onChange={(e) => setSuccessor(e.target.value)} className="h-8 rounded-md border border-hairline bg-surface px-2 text-xs text-ink">
                          <option value="">Choose someone</option>
                          {others(u).map((o) => (
                            <option key={o.id} value={o.id}>{o.display_name}</option>
                          ))}
                        </select>
                      </label>
                      <Button size="xs" disabled={!successor} loading={busy} onClick={() => void startLeaving(u)}>Review</Button>
                    </div>
                  )}
                </li>
              ))}
            </ul>
          )}
        </div>}

        <form onSubmit={(e) => void review(e)} className="flex min-w-0 flex-col gap-2.5">
          <SectionTitle icon={UserPlus} title="Add people" />
          <div className="flex flex-col gap-2 rounded-xl border border-hairline bg-surface p-4">
            <label htmlFor="people-lines" className="text-sm text-ink-2">
              One person per line: full name, then a comma and their work email.
            </label>
            <Textarea
              id="people-lines"
              value={lines}
              onChange={(e) => setLines(e.target.value)}
              rows={3}
              placeholder={"Janis Stewart, janis@yourcompany.com\nJoe Alvarez, joe@yourcompany.com"}
              spellCheck={false}
            />
            <div className="flex flex-wrap items-center justify-between gap-2">
              <label className="flex items-center gap-2 text-sm text-ink-2">
                Role
                <select value={role} onChange={(e) => setRole(e.target.value as AuthRole)} className="h-9 rounded-md border border-hairline bg-surface px-2 text-sm text-ink">
                  {roles.map((r) => (
                    <option key={r} value={r}>{roleLabel(r)}</option>
                  ))}
                </select>
              </label>
              <Button type="submit" size="sm" loading={busy} disabled={count === 0}>
                <UserPlus className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                Review {count > 1 ? `${count} people` : ""}
              </Button>
            </div>
          </div>
        </form>

        <div ref={news} aria-live="polite" className="flex scroll-mb-6 flex-col gap-2">
          {problems.length > 0 && (
            <ul role="alert" className="rounded-md bg-tag-dev-bg px-3 py-2 text-xs font-medium text-destructive-foreground">
              {problems.map((p) => (
                <li key={p} className="whitespace-pre-line">{p}</li>
              ))}
            </ul>
          )}
          {pending.length > 0 && (
            <div className="flex flex-col gap-3 rounded-lg border border-hairline bg-surface p-3" data-testid="people-pending">
              {pending.map((p) => (
                <div key={p.decision_id} className="flex flex-col gap-1">
                  <span className="text-sm font-medium text-ink">{p.summary}</span>
                  <ul className="flex flex-col gap-0.5 text-xs text-ink-2">
                    {p.steps.map((s) => (
                      <li key={s.id}>{s.later ? "Left as it is: " : "✓ "}{s.text}</li>
                    ))}
                  </ul>
                </div>
              ))}
              <div className="flex flex-wrap gap-2">
                <Button size="sm" loading={busy} onClick={() => void settleAll(true)}>Yes, do it</Button>
                <Button size="sm" variant="outline" disabled={busy} onClick={() => void settleAll(false)}>Not now</Button>
              </div>
            </div>
          )}
          {created.length > 0 && (
            <div className="flex flex-col gap-2 rounded-lg border border-hairline bg-surface p-3" data-testid="people-created">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="text-xs font-medium text-ink">Sign-in sheet — shown once, copy it now</span>
                <div className="flex gap-1.5">
                  <Button variant="outline" size="xs" onClick={copySheet}>
                    <Copy className="size-3" strokeWidth={1.5} aria-hidden="true" />
                    Copy all
                  </Button>
                  <Button variant="ghost" size="xs" onClick={() => setCreated([])}>I saved it</Button>
                </div>
              </div>
              <p className="text-xs text-ink-2">
                Send each person their own message. Ergon opens at <span className="font-mono text-ink">{window.location.origin}</span> {where}.
              </p>
              <ul className="flex flex-col divide-y divide-hairline text-sm">
                {created.map((c) => (
                  <li key={c.username} className="flex flex-wrap items-center justify-between gap-2 py-1.5">
                    <span className="min-w-0 break-words text-ink">
                      {c.display_name} <span className="font-mono text-xs text-ink-2">{c.username}</span>
                      {c.password && <span className="ml-2 font-mono text-xs">{c.password}</span>}
                    </span>
                    <Button variant="ghost" size="xs" aria-label={`Copy the ${c.link ? "link" : "password"} for ${c.display_name}`} onClick={() => copy(message(c), "Message copied.")}>
                      <Copy className="size-3" strokeWidth={1.5} aria-hidden="true" />
                      Copy
                    </Button>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>

        {changes.length > 0 && (
          <details className="text-sm text-ink-2">
            <summary className="inline-flex min-h-8 cursor-pointer items-center gap-2 font-medium text-ink">
              <History className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />
              Recent changes
            </summary>
            <ul className="mt-2 flex flex-col gap-1">
              {changes.slice(0, 15).map((c, i) => (
                <li key={i}>
                  {when(c.ts)}: {c.summary || c.name}, {c.state === "done" ? "done" : c.state === "denied" ? "you said no" : c.state}
                </li>
              ))}
            </ul>
          </details>
        )}
      </section>
    </div>
  );
}
