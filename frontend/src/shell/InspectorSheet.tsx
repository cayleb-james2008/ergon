import { useEffect, useState } from "react";
import { RefreshCw, ShieldCheck, X } from "lucide-react";
import { Drawer, VaulSideDrawer } from "@/chrome/FocusSheet";
import { Button } from "@/components/ui/button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { BarList } from "@/components/BarList/BarList";
import { NativeDialog } from "@/chrome/NativePrimitives";
import { PhasePill, Tag } from "@/parts";
import { call, type FileDiffPayload, type ReceiptRecord, type WorkspaceFile } from "@/lib/api";
import { scrubUserText, type HarnessStatusPayload } from "@/lib/v050";

export function InspectorSheet({
  open,
  onOpenChange,
  files,
  harnessStatus,
  onLoadHarness,
  onReconcileHarness,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  files: WorkspaceFile[];
  harnessStatus: HarnessStatusPayload | null;
  onLoadHarness: () => Promise<void>;
  onReconcileHarness: () => Promise<void>;
}) {
  const [tab, setTab] = useState("harness");
  const [receipts, setReceipts] = useState<ReceiptRecord[]>([]);
  const [selectedDiff, setSelectedDiff] = useState<FileDiffPayload | null>(null);
  const [reconciling, setReconciling] = useState(false);

  useEffect(() => {
    if (!open) return;
    void onLoadHarness();
    void call<{ receipts?: ReceiptRecord[] }>("/api/receipts").then((r) => {
      if (r.ok) setReceipts(r.data.receipts ?? []);
    });
  }, [open, onLoadHarness]);

  const loadDiff = async (path: string) => {
    const r = await call<FileDiffPayload>(`/api/files/diff?path=${encodeURIComponent(path)}`);
    if (r.ok) setSelectedDiff(r.data);
  };

  // Defensive reads: a shape change on the server must degrade this sheet, never blank the app.
  const overlaySkills = Array.isArray(harnessStatus?.overlay_skills) ? harnessStatus.overlay_skills : [];
  const recentEvents = Array.isArray(harnessStatus?.recent_events) ? harnessStatus.recent_events : [];
  const pendingPromotions = Array.isArray(harnessStatus?.promotions_pending)
    ? harnessStatus.promotions_pending.length
    : Number(harnessStatus?.promotions_pending ?? 0) || 0;
  const metrics = harnessStatus?.metrics ?? null;
  const metricTiles = metrics
    ? [
        { label: "Active overlays", value: metrics.active_overlay_count ?? 0 },
        { label: "Pending promotions", value: metrics.pending_promotions_count ?? pendingPromotions },
        { label: "Auto-applied", value: metrics.auto_applied_count ?? 0 },
        { label: "Rollbacks", value: metrics.rollback_count ?? 0 },
        { label: "Reconciles", value: metrics.total_reconciles ?? 0 },
      ]
    : [];

  const barData = overlaySkills.slice(0, 6).map((sk) => ({
    name: scrubUserText(sk.name),
    value: sk.hits || 1,
  }));

  return (
    <>
      <VaulSideDrawer open={open} onOpenChange={onOpenChange} side="right">
        <div className="flex items-start justify-between gap-3 border-b border-hairline px-5 py-4">
          <div>
            <Drawer.Title className="text-title font-medium text-ink">
              Workspace Inspector
            </Drawer.Title>
            <Drawer.Description className="mt-0.5 text-sm text-ink-2">
              File revisions, SHA-256 receipts, and harness auto-updates.
            </Drawer.Description>
          </div>
          <Drawer.Close asChild>
            <Button variant="ghost" size="icon-sm" aria-label="Close inspector">
              <X className="size-4" strokeWidth={1.5} aria-hidden="true" />
            </Button>
          </Drawer.Close>
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">
              <Tabs value={tab} onValueChange={setTab}>
                <TabsList variant="underline" className="w-full justify-start">
                  <TabsTrigger value="harness">Harness Evolution</TabsTrigger>
                  <TabsTrigger value="diffs">File Diffs</TabsTrigger>
                  <TabsTrigger value="receipts">SHA-256 Receipts</TabsTrigger>
                </TabsList>

                <TabsContent value="harness" className="mt-4 flex flex-col gap-4">
                  <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-board p-3">
                    <div>
                      <p className="text-sm font-medium text-ink">
                        Personal harness &amp; radar
                      </p>
                      <p className="text-xs text-ink-2">
                        {overlaySkills.length} overlay skills, {pendingPromotions} pending company
                        promotions
                      </p>
                    </div>
                    <Button
                      size="sm"
                      loading={reconciling}
                      onClick={async () => {
                        setReconciling(true);
                        await onReconcileHarness();
                        setReconciling(false);
                      }}
                    >
                      <RefreshCw className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                      Check updates
                    </Button>
                  </div>

                  {metricTiles.length > 0 && (
                    <div className="grid grid-cols-2 gap-2 sm:grid-cols-3">
                      {metricTiles.map((tile) => (
                        <div
                          key={tile.label}
                          className="flex flex-col gap-0.5 rounded-lg border border-hairline px-3 py-2"
                        >
                          <span className="font-mono text-sm text-ink tabular-nums">{tile.value}</span>
                          <span className="text-xs text-ink-2">{tile.label}</span>
                        </div>
                      ))}
                    </div>
                  )}

                  {barData.length > 0 && (
                    <div className="flex flex-col gap-2 rounded-lg border border-hairline p-3">
                      <span className="text-xs font-medium text-ink-3">
                        Active harness skills
                      </span>
                      <BarList data={barData} />
                    </div>
                  )}

                  <div className="flex flex-col gap-2">
                    <span className="text-xs font-medium text-ink-3">
                      Recent evolution events
                    </span>
                    {recentEvents.length === 0 ? (
                      <p className="rounded-lg bg-board px-3 py-3 text-xs text-ink-2">
                        No automated updates recorded yet.
                      </p>
                    ) : (
                      <ul className="flex flex-col gap-2">
                        {recentEvents.map((ev) => (
                          <li
                            key={ev.id}
                            className="flex items-start justify-between gap-3 rounded-lg border border-hairline px-3 py-2.5"
                          >
                            <div className="min-w-0">
                              <div className="flex items-center gap-2">
                                <Tag k={ev.scope === "promotion_queued" ? "ops" : "mint"}>
                                  {ev.scope === "promotion_queued" ? "Promotion queued" : "Applied"}
                                </Tag>
                                <span className="text-xs text-ink-3 tabular-nums">
                                  v{ev.version}
                                </span>
                              </div>
                              <p className="mt-1 text-sm text-ink">{scrubUserText(ev.summary)}</p>
                            </div>
                            {ev.rolled_back && <PhasePill phase="Rolled back" tone="warn" />}
                          </li>
                        ))}
                      </ul>
                    )}
                  </div>
                </TabsContent>

                <TabsContent value="diffs" className="mt-4 flex flex-col gap-3">
                  {files.length === 0 ? (
                    <p className="rounded-lg bg-board px-3 py-4 text-sm text-ink-2">
                      No modified workspace files yet.
                    </p>
                  ) : (
                    <ul className="flex flex-col gap-1.5">
                      {files.slice(0, 12).map((f) => (
                        <li key={f.path} className="flex items-center justify-between gap-2 rounded-lg border border-hairline px-3 py-2">
                          <span className="min-w-0 truncate font-mono text-xs text-ink">{f.path}</span>
                          <Button variant="outline" size="xs" onClick={() => void loadDiff(f.path)}>
                            View diff
                          </Button>
                        </li>
                      ))}
                    </ul>
                  )}
                </TabsContent>

                <TabsContent value="receipts" className="mt-4">
                  {receipts.length === 0 ? (
                    <p className="rounded-lg bg-board px-3 py-4 text-sm text-ink-2">
                      Completed runs generate SHA-256 receipts here.
                    </p>
                  ) : (
                    <Table>
                      <TableHeader>
                        <TableRow>
                          <TableHead className="text-xs font-medium text-ink-3">
                            Task
                          </TableHead>
                          <TableHead className="text-xs font-medium text-ink-3">
                            SHA-256
                          </TableHead>
                        </TableRow>
                      </TableHeader>
                      <TableBody>
                        {receipts.slice(0, 15).map((rec) => (
                          <TableRow key={rec.id}>
                            <TableCell className="max-w-[240px] truncate text-sm text-ink">
                              {scrubUserText(rec.task)}
                            </TableCell>
                            <TableCell className="font-mono text-xs text-ink-2">
                              <span className="inline-flex items-center gap-1">
                                <ShieldCheck className="size-3.5 text-dot-green" strokeWidth={1.5} aria-hidden="true" />
                                {(rec.sha256 || rec.id).slice(0, 12)}
                              </span>
                            </TableCell>
                          </TableRow>
                        ))}
                      </TableBody>
                    </Table>
                  )}
                </TabsContent>
              </Tabs>
        </div>
      </VaulSideDrawer>

      <NativeDialog
        open={Boolean(selectedDiff)}
        onClose={() => setSelectedDiff(null)}
        title={selectedDiff?.path || "File diff"}
        description={
          selectedDiff
            ? `+${selectedDiff.added} added / -${selectedDiff.removed} removed`
            : undefined
        }
      >
        <pre className="overflow-auto rounded-lg bg-board p-3 font-mono text-xs text-ink whitespace-pre-wrap">
          {selectedDiff?.unified || "No line differences recorded."}
        </pre>
      </NativeDialog>
    </>
  );
}
