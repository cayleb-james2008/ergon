import { Suspense, useEffect, useState, type ReactNode } from "react";
import { ArrowLeft, Eye, FolderOpen, Globe, LayoutGrid, RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Empty } from "@/parts";
import { FilePreviewTrigger } from "@/shell/FilePreviewSheet";
import { ToolFrame } from "@/views/ToolFrame";
import { call, type WorkspaceFile } from "@/lib/api";
import { scrubUserText } from "@/lib/v050";
import { purposeOf } from "@/lib/purpose";
import { cn } from "@/lib/utils";

type CompanyApp = { id: string; name: string; description?: string; url?: string };
const TABS = [
  { id: "watch", label: "Watching", Icon: Eye },
  { id: "files", label: "Files", Icon: FolderOpen },
  { id: "apps", label: "Apps", Icon: LayoutGrid },
  { id: "site", label: "Website", Icon: Globe },
] as const;

/** The right-hand side of the desk: watch the agent work, browse its files, open the company's apps. */
export function WorkPanel({ watch, files }: { watch: ReactNode; files: WorkspaceFile[] }) {
  const [tab, setTab] = useState<(typeof TABS)[number]["id"]>("watch");
  const [apps, setApps] = useState<CompanyApp[] | null>(null);
  const [open, setOpen] = useState<CompanyApp | null>(null);
  const [site, setSite] = useState(false);
  const [siteKey, setSiteKey] = useState(0);

  // The agent's website shows here once it has one; "Refresh" shows its latest edits.
  useEffect(() => {
    void call<{ exists?: boolean }>("/api/site/status").then((r) => setSite(r.ok && Boolean(r.data.exists)));
  }, [files]);

  useEffect(() => {
    if (tab !== "apps" || apps) return;
    void call<{ items?: CompanyApp[] }>("/api/library").then((r) => setApps(r.ok ? (r.data.items ?? []).filter((i) => i.url) : []));
  }, [tab, apps]);

  return (
    <div data-testid="work-panel" className="flex h-full min-h-0 min-w-0 flex-col bg-surface">
      <div role="tablist" aria-label="Workspace" className="flex shrink-0 gap-1 border-b border-hairline p-2">
        {TABS.filter((t) => t.id !== "site" || site).map(({ id, label, Icon }) => (
          <Button key={id} role="tab" aria-selected={tab === id} variant="ghost" size="sm" onClick={() => setTab(id)}
            className={cn("gap-2 text-sm font-normal text-ink-2", tab === id && "bg-board font-medium text-ink")}>
            <Icon className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />
            {label}
          </Button>
        ))}
      </div>
      <div className="flex min-h-0 flex-1 flex-col overflow-y-auto">
        {tab === "watch" && <div className="flex min-h-full flex-1 flex-col bg-canvas"><Suspense fallback={null}>{watch}</Suspense></div>}
        {tab === "files" && (
          <div className="p-3">
            {files.length === 0 ? (
              <Empty icon={FolderOpen} title="No files yet" description="Files your agent makes for you show up here." />
            ) : (
              <ul>{files.map((f) => <li key={f.path}><FilePreviewTrigger file={f} /></li>)}</ul>
            )}
          </div>
        )}
        {tab === "site" && (
          <div className="flex h-full flex-col gap-2 p-3">
            <div className="flex items-center justify-between gap-2">
              <h2 className="text-base font-medium text-ink">Your website</h2>
              <Button size="sm" variant="outline" onClick={() => setSiteKey((k) => k + 1)}>
                <RefreshCw className="size-4" strokeWidth={1.75} aria-hidden="true" />
                Refresh
              </Button>
            </div>
            <iframe key={siteKey} title="Website preview" src="/api/site/preview/index.html" sandbox="allow-scripts allow-forms" className="min-h-[60vh] w-full flex-1 rounded-xl border border-hairline bg-white" />
          </div>
        )}
        {tab === "apps" && (open?.url ? (
          <div className="flex h-full flex-col gap-2 p-3">
            <div className="flex items-center justify-between gap-2">
              <h2 className="min-w-0 truncate text-base font-medium text-ink">{scrubUserText(open.name)}</h2>
              <Button size="sm" variant="outline" onClick={() => setOpen(null)}>
                <ArrowLeft className="size-4" strokeWidth={1.75} aria-hidden="true" />
                Apps
              </Button>
            </div>
            <ToolFrame name={open.name} url={open.url} className="min-h-0 w-full flex-1 rounded-xl border border-hairline bg-surface" />
          </div>
        ) : (
          <div className="p-3">
            {apps && apps.length === 0 ? (
              <Empty icon={Globe} title="No company apps yet" description="Apps your company shares, like a board or a mailbox, open right here." />
            ) : (
              <ul className="flex flex-col gap-2">
                {(apps ?? []).map((a) => {
                  const { Icon, tone } = purposeOf({ kind: "app", name: a.name, description: a.description ?? "" });
                  return (
                    <li key={a.id}>
                      <button type="button" onClick={() => setOpen(a)} className="focus-ring flex w-full min-w-0 items-start gap-3 rounded-xl border border-hairline bg-surface p-3 text-left transition-colors hover:bg-board">
                        <span className={`flex size-9 shrink-0 items-center justify-center rounded-lg ${tone}`}>
                          <Icon className="size-5" strokeWidth={1.75} aria-hidden="true" />
                        </span>
                        <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                          <span className="break-words text-[15px] font-medium leading-[22px] text-ink [overflow-wrap:anywhere]">{scrubUserText(a.name)}</span>
                          {a.description && <span className="line-clamp-2 text-sm text-ink-2 [overflow-wrap:anywhere]">{scrubUserText(a.description)}</span>}
                        </span>
                      </button>
                    </li>
                  );
                })}
              </ul>
            )}
          </div>
        ))}
      </div>
    </div>
  );
}
