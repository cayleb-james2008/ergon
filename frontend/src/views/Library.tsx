import { useCallback, useEffect, useState, type ReactNode } from "react";
import { ArrowLeft, Check, ChevronDown, ChevronRight, FileText, GitBranch, Globe, Package, Search, Share2, Users } from "lucide-react";
import { toast } from "sonner";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Empty, SectionTitle } from "@/parts";
import { FilePreviewTrigger } from "@/shell/FilePreviewSheet";
import { call, type WorkspaceFile } from "@/lib/api";
import { scrubUserText } from "@/lib/v050";
import { ToolFrame } from "@/views/ToolFrame";
import { purposeOf } from "@/lib/purpose";
import { PinButton } from "@/components/PinButton";
import { takeOpenApp } from "@/lib/pins";
import { CompanyFiles } from "@/views/CompanyFiles";

type Item = {
  id: string;
  kind: string;
  name: string;
  description: string;
  author?: string;
  url?: string;
  version?: number;
  builtin?: boolean;
  test_report?: { all_passed?: boolean } | null;
  origin?: "baseline" | "improved" | "learned";
  proof?: "built" | "not_yet_proven" | null;
};

type WorkflowStep = {
  order: number;
  owner: string;
  tool_or_app: string;
  input: string;
  output: string;
  action: string;
};

type WorkflowHandoff = {
  to: string;
  condition: string;
};

type CompanyWorkflow = {
  id: string;
  name: string;
  trigger?: string;
  cadence?: string;
  steps?: WorkflowStep[];
  handoffs?: WorkflowHandoff[];
  systems?: string[];
  minutes_per_run?: number | null;
  state: "manual" | "assisted" | "automated" | string;
  library_tool_id?: string | null;
  source?: string;
};

const ORIGIN_LABEL = { baseline: null, improved: "Improved by agents", learned: "Learned by agents" } as const;
const STATE_LABEL: Record<string, string> = { manual: "Manual", assisted: "Assisted", automated: "Automated" };
const SOURCE_LABEL: Record<string, string> = { mapped: "Mapped", taught: "Taught", noticed: "Noticed", imported: "Imported", told: "Told" };

function workflowOwner(wf: CompanyWorkflow): string {
  const owners = Array.from(new Set((wf.steps ?? []).map((s) => s.owner?.trim()).filter(Boolean)));
  return owners.length > 0 ? owners.join(", ") : "Team";
}


/** `files` undefined: only the shared tools (the manager page). `children` sits under the heading. */
export function Library({ files, user, title = "Library", intro = "Tools and files your company shares.", children }: {
  files?: WorkspaceFile[]; user?: string; title?: string; intro?: string; children?: ReactNode;
}) {
  const [items, setItems] = useState<Item[] | null>(null);
  const [workflows, setWorkflows] = useState<CompanyWorkflow[]>([]);
  const [expandedWf, setExpandedWf] = useState<Set<string>>(new Set());
  const [installed, setInstalled] = useState<Set<string>>(new Set());
  const [failed, setFailed] = useState(false);
  const [fileHits, setFileHits] = useState<number | null>(null);
  const [open, setOpen] = useState<Item | null>(null);
  const [q, setQ] = useState("");
  const [tab, setTab] = useState<"apps" | "tools" | "workflows" | "files" | "builtin">("apps");

  const load = useCallback(async () => {
    const [lib, suite, wfRes] = await Promise.all([
      call<{ items?: Item[] }>("/api/library"),
      call<{ installed?: Item[] }>("/api/suite"),
      call<{ workflows?: CompanyWorkflow[] }>("/api/company/workflows"),
    ]);
    setFailed(!lib.ok);
    if (lib.ok) setItems(lib.data.items ?? []);
    if (suite.ok) setInstalled(new Set((suite.data.installed ?? []).map((i) => i.id)));
    if (wfRes.ok) setWorkflows(wfRes.data.workflows ?? []);
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  // A pinned app asked for from the sidebar opens right away.
  useEffect(() => {
    const go = () => {
      const p = takeOpenApp();
      if (p?.url) setOpen({ id: p.id, kind: "app", name: p.name, description: "", url: p.url });
    };
    go();
    window.addEventListener("ergon:open-app", go);
    return () => window.removeEventListener("ergon:open-app", go);
  }, []);

  const use = async (item: Item) => {
    const r = await call("/api/suite/install", { method: "POST", body: { item_id: item.id } });
    if (r.ok) toast.success(`${item.name} is yours now.`);
    else toast.error(r.error || "Could not add that.");
    await load();
  };

  // The company's own apps (they have a page of their own) come first and open right here.
  const needle = q.trim().toLowerCase();
  useEffect(() => setFileHits(null), [needle]);
  const found = (items ?? []).filter((i) => !needle || `${i.name} ${i.description}`.toLowerCase().includes(needle));
  const apps = found.filter((i) => !i.builtin && i.url);
  const shared = found.filter((i) => !i.builtin && !i.url);
  const builtin = found.filter((i) => i.builtin);
  const matchedWorkflows = workflows.filter((w) => {
    if (!needle) return true;
    const hay = [
      w.name,
      w.trigger ?? "",
      w.state,
      ...(w.systems ?? []),
      ...(w.steps ?? []).map((s) => `${s.owner} ${s.tool_or_app} ${s.action} ${s.input} ${s.output}`),
      ...(w.handoffs ?? []).map((h) => `${h.to} ${h.condition}`),
    ].join(" ").toLowerCase();
    return hay.includes(needle);
  });

  const toggleWorkflow = (id: string) => {
    setExpandedWf((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  // Open on the first section that has something in it.
  useEffect(() => { if (items && !items.some((i) => !i.builtin && i.url)) setTab((t) => (t === "apps" ? "tools" : t)); }, [items]);

  const grid = (list: Item[]) => (
    <ul className="grid min-w-0 gap-3 sm:grid-cols-2 lg:grid-cols-3">
      {list.map((item) => {
        const { Icon, tone } = purposeOf(item);
        const has = item.builtin || installed.has(item.id);
        return (
          <li key={item.id} className="flex min-w-0 flex-col gap-2 rounded-xl border border-hairline bg-surface p-4">
            <div className="flex items-center gap-2.5">
              <span className={`flex size-9 shrink-0 items-center justify-center rounded-lg ${tone}`}>
                <Icon className="size-5" strokeWidth={1.75} aria-hidden="true" />
              </span>
              <h3 className="min-w-0 flex-1 break-words text-ui font-medium text-ink">{scrubUserText(item.name)}</h3>
              {files && <PinButton user={user} pin={{ kind: item.url ? "app" : "tool", id: item.id, name: item.name, url: item.url }} />}
            </div>
            {item.url && (
              <div aria-hidden="true" inert className="pointer-events-none relative aspect-[16/10] overflow-hidden rounded-lg border border-hairline bg-canvas">
                <ToolFrame name={`${item.name} preview`} url={item.url} className="absolute left-0 top-0 h-[400%] w-[400%] origin-top-left scale-[.25]" />
              </div>
            )}
            {/* The stretch goes on a wrapper: a stretched clamped paragraph shows a fourth line, cut in half. */}
            <div className="flex-1"><p className="line-clamp-3 text-sm text-ink-2">{scrubUserText(item.description)}</p></div>
            {!item.url && (() => { const meta = [item.origin && ORIGIN_LABEL[item.origin], item.proof === "built" ? "Built and tested" : null].filter(Boolean).join(", "); return meta && <p className="text-sm text-ink-2">{meta}</p>; })()}
            {item.test_report?.all_passed && <p className="text-sm text-ink-2">Passed its tests</p>}
            {has ? (
              item.url ? (
                <Button variant="outline" onClick={() => setOpen(item)}>Open</Button>
              ) : (
                <p className="flex h-9 items-center gap-1.5 text-sm text-ink-2">
                  <Check className="size-4" strokeWidth={1.5} aria-hidden="true" />
                  Ready to use
                </p>
              )
            ) : (
              <Button variant="outline" onClick={() => void use(item)}>Use this</Button>
            )}
          </li>
        );
      })}
    </ul>
  );

  if (open?.url) {
    return (
      <section aria-label={open.name} className="flex min-h-0 w-full min-w-0 flex-1 flex-col gap-2 bg-canvas p-3 sm:p-4" data-testid="company-app">
        <div className="flex items-center justify-between gap-2">
          <h1 className="min-w-0 truncate text-base font-medium text-ink">{scrubUserText(open.name)}</h1>
          <Button size="sm" variant="outline" onClick={() => setOpen(null)}>
            <ArrowLeft className="size-4" strokeWidth={1.5} aria-hidden="true" />
            Back to library
          </Button>
        </div>
        <ToolFrame name={open.name} url={open.url} className="min-h-[calc(100dvh-9rem)] w-full flex-1 rounded-xl border border-hairline bg-surface" />
      </section>
    );
  }

  return (
    <section id="library-view" aria-label="Library" className="min-h-0 w-full min-w-0 flex-1 overflow-y-auto bg-canvas px-4 py-5 sm:px-8 sm:py-8">
      <div className="mx-auto flex w-full max-w-[960px] min-w-0 flex-col gap-8">
        <header>
          <h1 className="text-title font-medium text-ink">{title}</h1>
          <p className="mt-1 max-w-[65ch] text-sm text-ink-2" role="status">
            {failed ? "Can't reach the library right now." : intro}
          </p>
        </header>
        {children}

        <div className="relative">
          <Search className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-icon" strokeWidth={1.75} aria-hidden="true" />
          <Input type="search" value={q} onChange={(e) => setQ(e.target.value)} aria-label="Search the library" placeholder="Search apps, tools and files" className="pl-9" />
        </div>

        {!needle && (
          <div role="tablist" aria-label="Library sections" className="-mt-3 flex flex-wrap gap-2">
            {([["apps", "Apps", apps.length], ["tools", "Tools", shared.length], ["workflows", "Workflows", workflows.length], ["files", "Files", null], ["builtin", "Built in", builtin.length]] as const).map(([id, label, n]) => (
              <Button key={id} role="tab" aria-selected={tab === id} size="sm" variant="ghost" onClick={() => setTab(id)}
                className={cn("rounded-full border border-hairline px-3 text-sm font-normal text-ink-2", tab === id && "border-transparent bg-board font-medium text-ink")}>
                {label}{n ? <span className="ml-1.5 tabular-nums text-ink-2">{n}</span> : null}
              </Button>
            ))}
          </div>
        )}

        {needle && apps.length + shared.length + matchedWorkflows.length + builtin.length === 0 && fileHits === 0 && (
          <Empty icon={Search} title="Nothing matches" description="Try another word, like invoice, report or summary." />
        )}

        {(needle || tab === "apps") && apps.length > 0 && (
          <section aria-label="Company apps" className="flex flex-col gap-2.5">
            <SectionTitle icon={Globe} title="Company apps" />
            {grid(apps)}
          </section>
        )}

        {(needle ? shared.length > 0 : tab === "tools") && <section aria-label="Shared by your company" className="flex flex-col gap-2.5">
          <SectionTitle icon={Users} title="Shared by your company" />
          {items && shared.length === 0 ? <Empty icon={Share2} title="Nothing shared yet" description="Tools your company shares with everyone show up here." /> : grid(shared)}
        </section>}

        {(needle ? matchedWorkflows.length > 0 : tab === "workflows") && (
          <section aria-label="Workflows" className="flex flex-col gap-2.5">
            <SectionTitle icon={GitBranch} title="Workflows" />
            {matchedWorkflows.length === 0 ? (
              <Empty icon={GitBranch} title="No workflows yet" description="Mapped or taught company workflows appear here." />
            ) : (
              <ul className="divide-y divide-hairline rounded-xl border border-hairline bg-surface">
                {matchedWorkflows.map((wf) => {
                  const isExpanded = expandedWf.has(wf.id);
                  const linkedItem = wf.library_tool_id ? (items ?? []).find((i) => i.id === wf.library_tool_id) : undefined;
                  const stateText = STATE_LABEL[wf.state] ?? wf.state;
                  const ownerText = workflowOwner(wf);
                  const steps = wf.steps ?? [];
                  const handoffs = wf.handoffs ?? [];
                  const systems = wf.systems ?? [];
                  return (
                    <li key={wf.id} className="min-w-0">
                      <button
                        type="button"
                        aria-expanded={isExpanded}
                        onClick={() => toggleWorkflow(wf.id)}
                        className="flex w-full min-w-0 items-center gap-3 px-4 py-3 text-left hover:bg-canvas/50"
                      >
                        {isExpanded
                          ? <ChevronDown className="size-4 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
                          : <ChevronRight className="size-4 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />}
                        <span className="min-w-0 flex-1 truncate text-ui font-medium text-ink">{scrubUserText(wf.name)}</span>
                        <span className="hidden shrink-0 text-sm text-ink-2 sm:inline">{scrubUserText(ownerText)}</span>
                        <span className="shrink-0 rounded-full border border-hairline px-2.5 py-0.5 text-xs text-ink-2">{stateText}</span>
                      </button>
                      {isExpanded && (
                        <div className="flex flex-col gap-3 border-t border-hairline bg-canvas/40 px-4 py-3 text-sm text-ink-2">
                          <div className="flex flex-wrap gap-x-4 gap-y-1">
                            <span className="sm:hidden"><strong className="font-medium text-ink">Owner:</strong> {scrubUserText(ownerText)}</span>
                            {wf.trigger && <span><strong className="font-medium text-ink">Trigger:</strong> {scrubUserText(wf.trigger)}</span>}
                            {wf.cadence && <span><strong className="font-medium text-ink">Cadence:</strong> {wf.cadence}</span>}
                            {typeof wf.minutes_per_run === "number" && <span><strong className="font-medium text-ink">Time by hand:</strong> {wf.minutes_per_run} min</span>}
                            {wf.source && <span><strong className="font-medium text-ink">Source:</strong> {SOURCE_LABEL[wf.source] ?? wf.source}</span>}
                          </div>
                          {steps.length > 0 && (
                            <ol className="flex list-decimal flex-col gap-1.5 pl-5">
                              {steps.map((s) => (
                                <li key={`${wf.id}-s-${s.order}`} className="text-ink">
                                  <span>{scrubUserText(s.action || `${s.input || "input"} -> ${s.output || "output"}`)}</span>
                                  {(s.owner || s.tool_or_app) && (
                                    <span className="ml-1.5 text-ink-2">
                                      ({[s.owner, s.tool_or_app].filter(Boolean).map(scrubUserText).join(", ")})
                                    </span>
                                  )}
                                </li>
                              ))}
                            </ol>
                          )}
                          {handoffs.length > 0 && (
                            <div className="flex flex-wrap items-center gap-2">
                              <strong className="font-medium text-ink">Handoffs:</strong>
                              {handoffs.map((h, i) => (
                                <span key={`${wf.id}-h-${i}`} className="rounded-md border border-hairline bg-surface px-2 py-0.5 text-xs text-ink">
                                  {"-> "} {scrubUserText(h.to)}{h.condition ? ` (${scrubUserText(h.condition)})` : ""}
                                </span>
                              ))}
                            </div>
                          )}
                          {systems.length > 0 && (
                            <div className="flex flex-wrap items-center gap-2">
                              <strong className="font-medium text-ink">Systems:</strong>
                              {systems.map((sys) => (
                                <span key={sys} className="rounded-md border border-hairline bg-surface px-2 py-0.5 text-xs text-ink-2">{scrubUserText(sys)}</span>
                              ))}
                            </div>
                          )}
                          {wf.library_tool_id && (
                            <div>
                              <strong className="font-medium text-ink">Linked tool:</strong>{" "}
                              <span className="text-ink">{scrubUserText(linkedItem?.name ?? wf.library_tool_id)}</span>
                            </div>
                          )}
                        </div>
                      )}
                    </li>
                  );
                })}
              </ul>
            )}
          </section>
        )}

        {builtin.length > 0 && (needle || tab === "builtin") && (
          <section aria-label="Built in" className="flex flex-col gap-2.5">
            <SectionTitle icon={Package} title="Built in" />
            {grid(builtin)}
          </section>
        )}

        {files && !needle && tab === "files" && (
        <section aria-label="Your files" className="flex flex-col gap-2.5">
          <SectionTitle icon={FileText} title="Your files" />
          {files!.length === 0 ? (
            <Empty icon={FileText} title="No files yet" description="Files your agent makes for you show up here." />
          ) : (
            <ul className="rounded-xl border border-hairline bg-surface p-2">
              {files!.map((f) => (
                <li key={f.path}>
                  <FilePreviewTrigger file={f} />
                </li>
              ))}
            </ul>
          )}
        </section>
        )}
        {(needle || tab === "files") && <CompanyFiles user={user} query={q} onCount={setFileHits} />}
      </div>
    </section>
  );
}
