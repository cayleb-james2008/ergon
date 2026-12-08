import { useCallback, useEffect, useState, type ReactNode } from "react";
import type { LucideIcon } from "lucide-react";
import { AppWindow, Bot, CalendarClock, CircleCheck, Brain, CheckCheck, Eye, FileCheck2, Mail, MailCheck, Inbox, Lightbulb, LoaderCircle, Send, ShieldAlert, ShieldQuestion, Sun, PackageCheck, Trash2, UserCheck, UserMinus, UserPlus, Wrench } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { TextShimmer } from "@/components/ui/text-shimmer";
import { ApprovalCard } from "@/components/kokonutui/approval-card";
import { ApprovalGroup, bundle } from "@/cards/ApprovalGroup";
import { Empty, SectionTitle, Tag, WorkFlow } from "@/parts";
import { ToolFrame } from "@/views/ToolFrame";
import { FilePreviewTrigger } from "@/shell/FilePreviewSheet";
import { call, listConnections, signInWith, type Connection, type WorkspaceFile } from "@/lib/api";
import { SkyArt } from "@/views/SkyArt";
import { useSkyline } from "@/lib/skyline";
import { workTitle } from "@/lib/words";
import { flatTables } from "@/lib/flat";
import { scrubUserText, type SwarmSummary } from "@/lib/v050";

type ChangeStep = { id: string; text: string; later: boolean };
export type Decision = {
  id: string;
  /** "Not now" on a question: hidden until this time (ms), still waiting. */
  snoozed_until?: number;
  kind: string;
  summary: string;
  /** A people change (new person, leaver): the plain checklist it will follow, and how its card reads. */
  steps?: ChangeStep[];
  title?: string;
  yes?: string;
  no?: string;
  hold?: boolean;
  /** The words of a held message, so the person can change them before saying yes. */
  draft?: string;
  /** A new tool: what it does and what its try-out on the person's files made. A promise to a customer: the note ready to send. */
  detail?: string;
  path?: string;
  /** The chat a question came from: asked in your own chat, it is answered in that chat. */
  thread_id?: string;
  /** A paused question with named answers. */
  input_mode?: string;
  choices?: string[];
  /** A new company app: its draft page, shown on the card before the yes. */
  preview_url?: string;
  /** Plain rows for one web app share a group and are answered with one tap. */
  group?: string | null;
};
type Offer = { id: string; title: string; detail: string };
type Done = {
  task: string;
  summary: string;
  files?: string[];
  ts: number;
  quality_bar?: { status?: string };
};
type Brief = {
  finished: Done[];
  pending_decisions: Decision[];
  pending_offers: Offer[];
  learned_recently: string[];
  learning?: { this_week: { corrections: number }; last_week: { corrections: number } };
};

// Setup notes written for the agent (tool names, folders, "helpers") are not something a person learned about themselves.
const agentNote = (l: string) => /\b[a-z]+_[a-z_]+\b|[\w-]+\/|\bhelpers?\b|\bconnector\b|\bworkspace\b/i.test(l);

const EMPTY: Brief = { finished: [], pending_decisions: [], pending_offers: [], learned_recently: [] };

export function decisionLook(d: Decision, agent: string) {
  if (d.kind === "trust_offer") return { icon: MailCheck, title: d.title ?? "Stop asking?", yes: d.yes ?? "Yes", no: d.no ?? "Keep asking me", hold: false };
  if (d.kind === "it_change") {
    const icon = d.hold ? UserMinus : /back/i.test(d.title ?? "") ? UserCheck : UserPlus;
    return { icon, title: d.title ?? "Make this change?", yes: d.yes ?? "Yes", no: "Not now", hold: !!d.hold };
  }
  if (d.kind === "phish_hold" || d.kind === "it_finding" || d.kind === "daily_brief" || d.kind === "meeting_prep" || d.kind === "improvement") {
    return { icon: d.kind === "phish_hold" ? ShieldAlert : ShieldQuestion, title: d.title ?? "Take a look", yes: d.yes ?? "Got it", no: d.no ?? "Not now", hold: false };
  }
  if (d.kind === "app_note") return { icon: AppWindow, title: d.title ?? "A note from an app", yes: d.yes ?? "Got it", no: d.no ?? "Not now", hold: false };
  if (d.kind === "promise") return { icon: CalendarClock, title: d.title ?? "A promise to a customer", yes: d.yes ?? "Done", no: d.no ?? "Not needed", hold: false };
  if (d.kind === "order_task" || d.kind === "order_note") {
    return { icon: PackageCheck, title: d.title ?? "Order", yes: d.yes ?? "Done", no: d.no ?? "Not now", hold: false };
  }
  if (d.kind === "delete") return { icon: Trash2, title: "Delete a file?", yes: "Delete it", no: "Keep it", hold: true };
  if (d.kind === "tool_offer") return { icon: d.preview_url ? AppWindow : Wrench, title: "Would this help?", yes: "Yes, use it", no: "No thanks", hold: false };
  if (/mail|send|message/.test(d.kind)) return { icon: Send, title: "Send this?", yes: "Send it", no: "Not now", hold: false };
  // A parked send brings its own question and buttons.
  return { icon: d.yes === "Send it" ? Send : ShieldQuestion, title: d.title ?? `Can ${agent} go ahead?`, yes: d.yes ?? "Yes", no: d.no ?? "No", hold: false };
}

/** The page before the yes: one button, nothing loads until it is pressed, and it stays open once opened. */
function Peek({ name, url }: { name: string; url: string }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="mt-2">
      <Button variant="outline" size="sm" onClick={() => setOpen((o) => !o)} aria-expanded={open}>
        <Eye aria-hidden="true" /> {open ? "Hide preview" : "Preview"}
      </Button>
      {open && <ToolFrame name={name} url={url} className="mt-2 h-72 w-full rounded-xl border border-hairline bg-surface" />}
    </div>
  );
}

function DraftEditor({ id, text, onSaved }: { id: string; text: string; onSaved: () => Promise<void> }) {
  const [value, setValue] = useState(text);
  const save = async () => {
    const r = await call(`/api/decisions/${encodeURIComponent(id)}/edit`, { method: "POST", body: { body: value } });
    if (!r.ok) return void toast.error(r.error || "That did not save. Please try again.");
    toast.success("Saved. This is what will be sent.");
    await onSaved();
  };
  return (
    <details className="mt-3 text-sm">
      <summary className="cursor-pointer text-ink-2">Change the message</summary>
      <textarea
        value={value}
        onChange={(e) => setValue(e.target.value)}
        aria-label="Message"
        rows={8}
        className="mt-2 w-full rounded-lg border border-hairline bg-canvas p-2 text-sm text-ink"
      />
      <Button variant="outline" size="sm" className="mt-2" disabled={!value.trim() || value === text} onClick={() => void save()}>Save my changes</Button>
    </details>
  );
}

/** The short note Ergon wrote for a promise that is due: one click to read it, one to copy it into the reply. */
function PromiseNote({ text }: { text: string }) {
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      toast.success("Copied. Paste it into your reply.");
    } catch {
      toast.error("That did not copy. Select the note and copy it instead.");
    }
  };
  return (
    <details className="mt-3 text-sm">
      <summary className="cursor-pointer text-ink-2">A note is ready to send</summary>
      <p className="mt-2 whitespace-pre-wrap rounded-lg border border-hairline bg-canvas p-3 text-ink">{text}</p>
      <Button variant="outline" size="sm" className="mt-2" onClick={() => void copy()}>Copy the note</Button>
    </details>
  );
}

const LEARNED_TAGS = ["plan", "ops", "design", "research", "mint", "sky"] as const;

/** A learned note can arrive as raw JSON or a quoted string: show it as plain words with an optional label. */
function learnedParts(line: string): { label?: string; text: string } {
  const raw = scrubUserText(line).trim();
  let obj: unknown = null;
  try { obj = JSON.parse(raw); } catch { /* plain text */ }
  if (obj && typeof obj === "object" && !Array.isArray(obj)) {
    const v = Object.entries(obj as Record<string, unknown>).filter(([, x]) => typeof x === "string" || typeof x === "number");
    const label = v.find(([k]) => /^(kind|type|category|topic|area)$/i.test(k))?.[1];
    const rest = v.filter(([, x]) => x !== label).map(([, x]) => String(x));
    return { label: label ? String(label) : undefined, text: rest.join(". ") || raw };
  }
  const plain = raw.replace(/^["'\u201c\u2018{[]+|["'\u201d\u2019}\]]+$/g, "").replace(/\\"/g, '"').trim();
  const m = /^([A-Za-z][\w ]{1,20}):\s+(.+)$/.exec(plain);
  return m ? { label: m[1], text: m[2]! } : { text: plain };
}

function Section({ icon, title, count, children }: { icon: LucideIcon; title: string; count?: number; children: ReactNode }) {
  return (
    <section aria-label={title} className="flex min-w-0 flex-col gap-2.5">
      <SectionTitle icon={icon} title={title} count={count} />
      {children}
    </section>
  );
}

const ACCOUNT = { microsoft: "Microsoft", google: "Google" } as const;

/** Until the person signs in once, their agent cannot see mail or calendar: the most useful first step. */
function ConnectMail({ agentName }: { agentName: string }) {
  const [open, setOpen] = useState<Connection[]>([]);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    void listConnections().then((r) => {
      if (!r.ok) return;
      const mail = r.data.connections.filter((c) => c.provider && c.configured);
      if (!mail.some((c) => c.connected)) setOpen(mail);
    });
  }, []);
  if (!open.length) return null;
  const providers = [...new Set(open.map((c) => c.provider!))];
  const go = async (provider: "google" | "microsoft") => {
    setBusy(true);
    const error = await signInWith(provider);
    setBusy(false);
    if (error) toast.error(error);
  };
  return (
    <section aria-label="Connect your mail and calendar" data-testid="connect-mail" className={`${row} flex flex-wrap items-center gap-3`}>
      <Mail className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
      <div className="min-w-0 flex-1 basis-56">
        <h2 className="text-ui font-medium text-ink">Connect your mail and calendar</h2>
        <p className="mt-0.5 text-sm text-ink-2">Sign in once with your work account so {agentName} can help with them. Nothing is sent without your yes.</p>
      </div>
      {providers.map((p) => (
        <Button key={p} loading={busy} onClick={() => void go(p)}>Sign in with {ACCOUNT[p]}</Button>
      ))}
    </section>
  );
}

const row = "min-w-0 rounded-xl border border-hairline bg-surface p-4";

export function Today({
  personName,
  agentName,
  busy,
  tasks,
  files,
  onWatch,
}: {
  personName: string;
  agentName: string;
  busy: boolean;
  tasks: SwarmSummary[];
  files: WorkspaceFile[];
  onWatch: (swarmId: string) => void;
}) {
  const [brief, setBrief] = useState<Brief | null>(null);
  const [failed, setFailed] = useState(false);
  const [hour, setHour] = useState(() => new Date().getHours());
  useEffect(() => {
    const t = setInterval(() => setHour(new Date().getHours()), 30_000);
    return () => clearInterval(t);
  }, []);

  const load = useCallback(async () => {
    const r = await call<Partial<Brief>>("/api/brief");
    setFailed(!r.ok);
    if (r.ok) setBrief({ ...EMPTY, ...r.data });
  }, []);

  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), 15_000);
    return () => window.clearInterval(timer);
  }, [load, busy]);

  const answer = async (path: string, body?: unknown) => {
    const r = await call(path, { method: "POST", body });
    if (!r.ok) toast.error(r.error || "That did not go through. Please try again.");
    await load();
  };

  const [showSky] = useSkyline();
  const data = brief ?? EMPTY;
  // The morning brief and meeting notes are news, not questions: they never count as waiting on you.
  const isNote = (d: Decision) => d.kind === "daily_brief" || d.kind === "meeting_prep" || d.kind === "app_note";
  const notes = data.pending_decisions.filter(isNote);
  // Asked in your own chat, answered in your own chat: Today keeps only background, scheduled and company items.
  const asks = data.pending_decisions.filter((d) => !isNote(d) && !(d.thread_id && d.thread_id === "main") && !((d.snoozed_until ?? 0) > Date.now()));
  // Rows for one web app are one card, so they are one thing that needs you.
  const cards = bundle(asks, (d) => d.group);
  const needs = cards.length + data.pending_offers.length;
  const working = tasks.filter((t) => t.status === "running");
  const greeting = hour < 12 ? "Good morning" : hour < 18 ? "Good afternoon" : "Good evening";

  const card = (d: Decision) => {
    const look = decisionLook(d, agentName);
    const path = `/api/decisions/${encodeURIComponent(d.id)}`;
    const offer = d.kind === "tool_offer";
    const tried = offer ? files.find((f) => f.path === d.path) : undefined;
    return (
      <ApprovalCard
        key={d.id}
        {...look}
        detail={scrubUserText(offer && d.detail ? `${d.summary.replace(/^Would this help\? (New tool: )?/, "")}: ${d.detail}` : d.kind === "plugin_action" && d.detail ? d.detail : d.summary)}
        onYes={() => answer(`${path}/approve`)}
        choices={d.kind === "checkpoint" && d.input_mode === "choice" ? d.choices : undefined}
        onPick={(choice) => answer(`${path}/approve`, { choice })}
        // On a question with named answers, "Not now" is not a no: it asks again later.
        onNo={() => answer(`${path}/${d.kind === "checkpoint" && d.input_mode === "choice" ? "later" : "deny"}`)}
      >
        {d.preview_url && <Peek name={d.summary} url={d.preview_url} />}
        {tried && (
          <div className="-mx-2 mt-1">
            <FilePreviewTrigger file={tried} />
          </div>
        )}
        {d.draft && <DraftEditor key={d.draft} id={d.id} text={d.draft} onSaved={load} />}
        {d.kind === "promise" && d.detail && <PromiseNote text={d.detail} />}
        {d.steps && d.steps.length > 0 && (
          <details className="mt-3 text-sm text-ink-2">
            <summary className="cursor-pointer">{d.kind === "it_finding" ? "What we found" : "What will happen"}</summary>
            <ul className="mt-2 flex flex-col gap-1.5" aria-label="What will happen">
              {d.steps.map((step) => (
                <li key={step.id} className="flex gap-2">
                  <span className="shrink-0 text-ink-3" aria-hidden="true">{step.later ? "Left as it is" : "•"}</span>
                  <span className="min-w-0 break-words [overflow-wrap:anywhere]">{scrubUserText(step.text)}</span>
                </li>
              ))}
            </ul>
          </details>
        )}
      </ApprovalCard>
    );
  };

  return (
    <section id="today-view" aria-label="Today" className="flex min-h-0 w-full min-w-0 flex-1 flex-col bg-canvas">
      <div className="min-h-0 flex-1 overflow-y-auto px-4 py-5 sm:px-8 sm:py-8">
        <div className="mx-auto flex w-full max-w-[760px] min-w-0 flex-col gap-6">
          <header>
            {showSky && <SkyArt />}
            <h1 className="text-title font-medium text-ink">
              {greeting}
              {personName === "You" ? "" : `, ${personName.split(" ")[0]}`}
            </h1>
            <p className="mt-1 text-sm text-ink-2" role="status">
              {failed
                ? "Can't reach Ergon right now. Trying again."
                : !brief
                  ? "Getting your day…"
                  : needs
                    ? `${needs} ${needs === 1 ? "thing needs" : "things need"} you.`
                    : "Nothing needs you right now."}
            </p>
          </header>

          <ConnectMail agentName={agentName} />

          {brief && (
            <WorkFlow
              stages={[
                { label: "Working on now", value: working.length, context: working.length ? `${agentName} is on it` : "Nothing running", tone: "info" },
                { label: "Needs your yes", value: needs, context: needs ? "Waiting on you" : "Nothing waiting", tone: "warning" },
                { label: "Done for you", value: data.finished.length, context: "In the last two days", tone: "success" },
              ]}
            />
          )}

          <div className="flex min-w-0 flex-col gap-8">
            {notes.length > 0 && (
              <Section icon={Sun} title="Your day" count={notes.length}>
                {notes.slice(0, 4).map(card)}
                {notes.length > 4 && (
                  <details className="text-sm text-ink-2">
                    <summary className="cursor-pointer">Show {notes.length - 4} more</summary>
                    <div className="mt-2.5 flex flex-col gap-2.5">{notes.slice(4).map(card)}</div>
                  </details>
                )}
              </Section>
            )}
            <Section icon={Inbox} title="Needs your yes" count={needs}>
              {brief && needs === 0 && <Empty icon={CheckCheck} title="You're all caught up" description={`When ${agentName} needs a yes from you, it waits here.`} />}
              {cards.map((g) =>
                g.length > 1 ? <ApprovalGroup key={g[0]!.group} rows={g.map((d) => ({ id: d.id, summary: d.summary, state: "waiting" }))} onDone={load} /> : card(g[0]!),
              )}
              {data.pending_offers.map((o) => {
                const path = `/api/offers/${encodeURIComponent(o.id)}`;
                return (
                  <ApprovalCard
                    key={o.id}
                    icon={Lightbulb}
                    title="Would this help?"
                    detail={`${scrubUserText(o.title).replace(/^Would this help\?\s*/, "")}. ${scrubUserText(o.detail)}`}
                    yes="Yes, use it"
                    no="No thanks"
                    onYes={() => answer(`${path}/accept`)}
                    onNo={() => answer(`${path}/dismiss`)}
                  />
                );
              })}
            </Section>

            <div className="flex min-w-0 flex-col gap-8">
              {working.length > 0 && (
                <Section icon={Bot} title="Working on now" count={working.length}>
                  {working.slice(0, 3).map((t) => (
                    <div key={t.id} className={`${row} flex items-center gap-3`}>
                      <LoaderCircle className="size-4 shrink-0 animate-spin text-icon motion-reduce:animate-none" aria-hidden="true" />
                      <TextShimmer className="min-w-0 flex-1 truncate text-sm">{scrubUserText(t.title) || "A task"}</TextShimmer>
                      <Button variant="outline" size="sm" onClick={() => onWatch(t.id)}>Watch</Button>
                    </div>
                  ))}
                </Section>
              )}

              <Section icon={FileCheck2} title="Done for you">
                {brief && data.finished.length === 0 && <Empty icon={FileCheck2} title="Nothing finished yet" description={`Work ${agentName} finishes for you shows up here, with its files.`} />}
                {data.finished.length > 0 && (
                  <div className="flex min-w-0 flex-col divide-y divide-hairline rounded-xl border border-hairline bg-surface">
                    {data.finished.slice(0, 5).map((d) => {
                      const file = files.find((f) => d.files?.includes(f.path));
                      return (
                        <article key={`${d.ts}-${d.task}`} className="flex min-w-0 gap-3 px-4 py-3.5">
                          <CircleCheck className="mt-0.5 size-[18px] shrink-0 text-pill-active-fg" strokeWidth={1.75} aria-hidden="true" />
                          <div className="min-w-0 flex-1">
                            <h3 className="line-clamp-1 text-ui font-medium text-ink">{workTitle(scrubUserText(d.task))}</h3>
                            <p className="mt-0.5 line-clamp-2 text-sm text-ink-2">{flatTables(scrubUserText(d.summary))}</p>
                            {d.quality_bar?.status === "accepted_good_enough" && (
                              <p className="mt-1 text-xs text-ink-2">Meets the standard you accepted</p>
                            )}
                            {file && (
                              <div className="-mx-2 mt-1">
                                <FilePreviewTrigger file={file} />
                              </div>
                            )}
                          </div>
                        </article>
                      );
                    })}
                  </div>
                )}
              </Section>

              {data.learned_recently.filter((l) => !agentNote(l)).length > 0 && (
                <Section icon={Brain} title={`What ${agentName} learned about you`}>
                  {(data.learning?.this_week.corrections || data.learning?.last_week.corrections) ? (
                    <p className="text-sm text-ink-2">
                      You changed {agentName}'s work {data.learning.this_week.corrections} {data.learning.this_week.corrections === 1 ? "time" : "times"} this week, {data.learning.last_week.corrections} last week.
                    </p>
                  ) : null}
                  <ul className={`${row} flex flex-col gap-2 text-sm text-ink`}>
                    {data.learned_recently.filter((l) => !agentNote(l)).slice(0, 3).map((line) => {
                      const { label, text } = learnedParts(line);
                      return (
                        <li key={line} className="flex items-start gap-2.5">
                          <span className="mt-0.5 flex size-6 shrink-0 items-center justify-center rounded-full bg-av-sky-bg text-av-sky-fg">
                            <Bot className="size-3.5" strokeWidth={1.75} aria-hidden="true" />
                          </span>
                          <span className="min-w-0 flex-1">
                            {label && <span className="mr-2 inline-block align-middle"><Tag k={LEARNED_TAGS[[...label].reduce((a, c) => a + c.charCodeAt(0), 0) % LEARNED_TAGS.length]!}>{label}</Tag></span>}
                            {text}
                          </span>
                        </li>
                      );
                    })}
                  </ul>
                </Section>
              )}
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}
