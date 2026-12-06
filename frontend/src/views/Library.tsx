import { useCallback, useEffect, useState } from "react";
import { Bot, Check, FileText, Globe, Sparkles, Wrench, type LucideIcon } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Illo } from "@/components/illos/Illo";
import { FilePreviewTrigger } from "@/shell/FilePreviewSheet";
import { call, type WorkspaceFile } from "@/lib/api";
import { scrubUserText } from "@/lib/v050";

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

const KIND_LABEL: Record<string, string> = { skill: "Skill", subagent: "Helper", app: "One-tap task", tool: "Tool" };
const ORIGIN_LABEL = { baseline: "Baseline", improved: "Improved by agents", learned: "Learned by agents" } as const;

const ICONS: Record<string, LucideIcon> = { app: Globe, skill: Sparkles, tool: Wrench, subagent: Bot };

/** `files` undefined: only the shared tools, for the manager page that has its own heading. */
export function Library({ files }: { files?: WorkspaceFile[] }) {
  const [items, setItems] = useState<Item[] | null>(null);
  const [installed, setInstalled] = useState<Set<string>>(new Set());
  const [failed, setFailed] = useState(false);
  const [open, setOpen] = useState<Item | null>(null);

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

  const use = async (item: Item) => {
    const r = await call("/api/suite/install", { method: "POST", body: { item_id: item.id } });
    if (r.ok) toast.success(`${item.name} is yours now.`);
    else toast.error(r.error || "Could not add that.");
    await load();
  };

  const shared = (items ?? []).filter((i) => !i.builtin);
  const builtin = (items ?? []).filter((i) => i.builtin);

  const grid = (list: Item[]) => (
    <ul className="grid min-w-0 gap-3 sm:grid-cols-2 lg:grid-cols-3">
      {list.map((item) => {
        const Icon = ICONS[item.kind] ?? Sparkles;
        const has = item.builtin || installed.has(item.id);
        return (
          <li key={item.id} className="flex min-w-0 flex-col gap-2 rounded-xl border border-hairline bg-surface p-4">
            <div className="flex items-center gap-2">
              <span className="grid size-9 shrink-0 place-items-center rounded-lg bg-board">
                <Icon className="size-4.5 text-ink" strokeWidth={1.5} aria-hidden="true" />
              </span>
              <h3 className="min-w-0 break-words text-ui font-medium text-ink">{scrubUserText(item.name)}</h3>
            </div>
            <p className="line-clamp-3 flex-1 text-sm text-ink-2">{scrubUserText(item.description)}</p>
            <p className="text-xs text-ink-2">
              {[KIND_LABEL[item.kind], item.origin && ORIGIN_LABEL[item.origin], item.proof === "built" ? "Built and tested" : item.proof === "not_yet_proven" ? "Not yet proven" : null].filter(Boolean).join(" · ")}
            </p>
            {item.test_report?.all_passed && <p className="text-xs text-ink-2">Passed its tests</p>}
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

  return (
    <section id="library-view" aria-label="Library" className="min-h-0 w-full min-w-0 flex-1 overflow-y-auto bg-canvas px-4 py-5 sm:px-8 sm:py-8">
      <div className="mx-auto flex w-full max-w-[960px] min-w-0 flex-col gap-6">
        {files && <header>
          <h1 className="text-title font-medium text-ink">Library</h1>
          <p className="mt-1 text-sm text-ink-2" role="status">
            {failed ? "Can't reach the library right now." : "Tools your company shares. One tap to use any of them."}
          </p>
        </header>}

        {open?.url && (
          <section aria-label={open.name} className="flex min-w-0 flex-col gap-2" data-testid="company-app">
            <div className="flex items-center justify-between gap-2">
              <h2 className="text-sm font-medium text-ink-2">{scrubUserText(open.name)}</h2>
              <Button size="sm" variant="outline" onClick={() => setOpen(null)}>Close</Button>
            </div>
            <iframe title={open.name} src={open.url} sandbox="allow-scripts allow-forms allow-same-origin allow-popups" className="h-[70vh] w-full rounded-xl border border-hairline bg-surface" />
          </section>
        )}

        <section aria-label="Shared by your company" className="flex flex-col gap-2">
          <h2 className="text-sm font-medium text-ink-2">Shared by your company</h2>
          {items && shared.length === 0 ? <Illo name="team">Shared tools show up here</Illo> : grid(shared)}
        </section>

        {builtin.length > 0 && (
          <section aria-label="Built in" className="flex flex-col gap-2">
            <h2 className="text-sm font-medium text-ink-2">Built in</h2>
            {grid(builtin)}
          </section>
        )}

        {files && (
        <section aria-label="Your files" className="flex flex-col gap-2">
          <h2 className="flex items-center gap-1.5 text-sm font-medium text-ink-2">
            <FileText className="size-4" strokeWidth={1.5} aria-hidden="true" />
            Your files
          </h2>
          {files!.length === 0 ? (
            <p className="text-sm text-ink-2">Files your agent makes show up here.</p>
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
