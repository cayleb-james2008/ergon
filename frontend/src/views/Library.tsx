import { useCallback, useEffect, useState, type ReactNode } from "react";
import { ArrowLeft, BarChart3, Bot, Check, FileText, Globe, LayoutGrid, Mail, Package, Receipt, Search, Share2, Sparkles, Users, Wrench, type LucideIcon } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Empty, SectionTitle } from "@/parts";
import { FilePreviewTrigger } from "@/shell/FilePreviewSheet";
import { call, type WorkspaceFile } from "@/lib/api";
import { scrubUserText } from "@/lib/v050";
import { ToolFrame } from "@/views/ToolFrame";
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

const ORIGIN_LABEL = { baseline: null, improved: "Improved by agents", learned: "Learned by agents" } as const;

const ICONS: Record<string, LucideIcon> = { app: Globe, skill: Sparkles, tool: Wrench, subagent: Bot };

// What an item is for, read from its words, so the library scans by colour and shape instead of by reading.
const PURPOSES: { re: RegExp; Icon: LucideIcon; tone: string }[] = [
  { re: /mail|inbox|outlook|reply|draft/i, Icon: Mail, tone: "bg-tag-sky-bg text-tag-sky-fg" },
  { re: /estimat|quote|price|pricing|invoice|order|payment|cost/i, Icon: Receipt, tone: "bg-tag-mint-bg text-tag-mint-fg" },
  { re: /board|warehouse|production|schedule|job|line\b|kanban/i, Icon: LayoutGrid, tone: "bg-tag-plan-bg text-tag-plan-fg" },
  { re: /report|data|analytic|dashboard|chart|metric/i, Icon: BarChart3, tone: "bg-tag-research-bg text-tag-research-fg" },
  { re: /web ?site|web ?page|\bsite\b|landing/i, Icon: Globe, tone: "bg-tag-design-bg text-tag-design-fg" },
  { re: /people|onboard|leaver|employee|team|hr\b/i, Icon: Users, tone: "bg-tag-ops-bg text-tag-ops-fg" },
];
const KIND_TONE: Record<string, string> = { app: "bg-tag-neutral-bg text-tag-neutral-fg", skill: "bg-tag-dev-bg text-tag-dev-fg", tool: "bg-tag-ops-bg text-tag-ops-fg", subagent: "bg-tag-design-bg text-tag-design-fg" };
const purposeOf = (i: { kind: string; name: string; description: string }) =>
  PURPOSES.find((p) => p.re.test(`${i.name} ${i.description}`)) ?? { Icon: ICONS[i.kind] ?? Sparkles, tone: KIND_TONE[i.kind] ?? KIND_TONE.tool! };

/** `files` undefined: only the shared tools (the manager page). `children` sits under the heading. */
export function Library({ files, user, title = "Library", intro = "Tools and files your company shares.", children }: {
  files?: WorkspaceFile[]; user?: string; title?: string; intro?: string; children?: ReactNode;
}) {
  const [items, setItems] = useState<Item[] | null>(null);
  const [installed, setInstalled] = useState<Set<string>>(new Set());
  const [failed, setFailed] = useState(false);
  const [open, setOpen] = useState<Item | null>(null);
  const [q, setQ] = useState("");

  const load = useCallback(async () => {
    const [lib, suite] = await Promise.all([
      call<{ items?: Item[] }>("/api/library"),
      call<{ installed?: Item[] }>("/api/suite"),
    ]);
    setFailed(!lib.ok);
    if (lib.ok) setItems(lib.data.items ?? []);
    if (suite.ok) setInstalled(new Set((suite.data.installed ?? []).map((i) => i.id)));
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
  const found = (items ?? []).filter((i) => !needle || `${i.name} ${i.description}`.toLowerCase().includes(needle));
  const apps = found.filter((i) => !i.builtin && i.url);
  const shared = found.filter((i) => !i.builtin && !i.url);
  const builtin = found.filter((i) => i.builtin);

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
              {files && !item.builtin && <PinButton user={user} pin={{ kind: item.url ? "app" : "tool", id: item.id, name: item.name, url: item.url }} />}
            </div>
            {item.url && (
              <div aria-hidden="true" inert className="pointer-events-none relative aspect-[16/10] overflow-hidden rounded-lg border border-hairline bg-canvas">
                <ToolFrame name={`${item.name} preview`} url={item.url} className="absolute left-0 top-0 h-[400%] w-[400%] origin-top-left scale-[.25]" />
              </div>
            )}
            <p className="line-clamp-3 flex-1 text-sm text-ink-2">{scrubUserText(item.description)}</p>
            {!item.url && (() => { const meta = [item.origin && ORIGIN_LABEL[item.origin], item.proof === "built" ? "Built and tested" : item.proof === "not_yet_proven" ? "Not yet proven" : null].filter(Boolean).join(", "); return meta && <p className="text-sm text-ink-2">{meta}</p>; })()}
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
          <p className="mt-1 text-sm text-ink-2" role="status">
            {failed ? "Can't reach the library right now." : intro}
          </p>
        </header>
        {children}

        <div className="relative">
          <Search className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-icon" strokeWidth={1.75} aria-hidden="true" />
          <Input type="search" value={q} onChange={(e) => setQ(e.target.value)} aria-label="Search the library" placeholder="Search apps, tools and files" className="pl-9" />
        </div>

        {needle && apps.length + shared.length + builtin.length === 0 && (
          <Empty icon={Search} title="Nothing matches" description="Try another word, like quote, mail or board." />
        )}

        {apps.length > 0 && (
          <section aria-label="Company apps" className="flex flex-col gap-2.5">
            <SectionTitle icon={Globe} title="Company apps" />
            {grid(apps)}
          </section>
        )}

        <CompanyFiles user={user} query={q} />

        {(!needle || shared.length > 0) && <section aria-label="Shared by your company" className="flex flex-col gap-2.5">
          <SectionTitle icon={Users} title="Shared by your company" />
          {items && shared.length === 0 ? <Empty icon={Share2} title="Nothing shared yet" description="Tools your company shares with everyone show up here." /> : grid(shared)}
        </section>}

        {builtin.length > 0 && (
          <section aria-label="Built in" className="flex flex-col gap-2.5">
            <SectionTitle icon={Package} title="Built in" />
            {grid(builtin)}
          </section>
        )}

        {files && !needle && (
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
      </div>
    </section>
  );
}
