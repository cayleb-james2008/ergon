import { useEffect, useMemo, useState } from "react";
import { Check, Copy, Download, Laptop, Monitor, Play, Plus, ShieldCheck, Smartphone, Terminal, X } from "lucide-react";
import { toast } from "sonner";
import { AnimatedBackground } from "@/components/ui/animated-background";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import {
  KanbanBoard,
  KanbanCard,
  KanbanCards,
  KanbanHeader,
  KanbanProvider,
} from "@/components/kibo-ui/kanban";
import { Pill, PillIndicator } from "@/components/kibo-ui/pill";
import { ConfirmMorph } from "@/chrome/ConfirmMorph";
import { FocusSheet } from "@/chrome/FocusSheet";
import { Count, PhasePill, Tag } from "@/parts";
import { mintInstallerBundle, type InstallerBundlePayload, type SupportTicket } from "@/lib/api";
import {
  scrubUserText,
  type ManagementAuditEntry,
  type ManagementNode,
  type PromotionItem,
  type SwarmDetailPayload,
} from "@/lib/v050";
import { cn } from "@/lib/utils";

type TicketColumn = { id: string; name: string };
const TICKET_COLUMNS: TicketColumn[] = [
  { id: "open", name: "Open" },
  { id: "triaging", name: "Triaging" },
  { id: "in_progress", name: "In Progress" },
  { id: "verifying", name: "Verifying" },
  { id: "resolved", name: "Resolved" },
];

function mapTicketColumn(status: unknown): string {
  const s = String(status ?? "open").toLowerCase();
  if (s === "resolved" || s === "closed" || s === "fixed") return "resolved";
  if (s === "verifying") return "verifying";
  if (s === "in_progress" || s === "being_fixed") return "in_progress";
  if (s === "triaging" || s === "investigating") return "triaging";
  return "open";
}

export function ManageApp({
  nodes,
  tickets,
  auditEntries,
  promotions,
  solverSwarm,
  onLoad,
  onDelegateTicket,
  onSelectTicketSwarm,
  onNodeAction,
  onDisconnectNode,
  onApprovePromotion,
  onRejectPromotion,
}: {
  nodes: ManagementNode[];
  tickets: SupportTicket[];
  auditEntries: ManagementAuditEntry[];
  promotions: PromotionItem[];
  solverSwarm: SwarmDetailPayload | null;
  onLoad: () => Promise<void>;
  onDelegateTicket: (ticketId: string) => Promise<void>;
  onSelectTicketSwarm: (ticketId: string) => Promise<void>;
  onNodeAction: (nodeId: string, action: string, command?: string) => Promise<{ output?: string; screenshot_url?: string } | null>;
  onDisconnectNode: (nodeId: string) => Promise<void>;
  onApprovePromotion: (id: string) => Promise<void>;
  onRejectPromotion: (id: string) => Promise<void>;
}) {
  const [filerFilter, setFilerFilter] = useState<"all" | "employee" | "agent">("all");
  const [viewKind, setViewKind] = useState<"kanban" | "table">("kanban");
  const [selectedTicketId, setSelectedTicketId] = useState<string | null>(null);
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null);
  const [remoteCommand, setRemoteCommand] = useState("");
  const [remoteOutput, setRemoteOutput] = useState("");
  const [remoteImage, setRemoteImage] = useState<string | null>(null);
  const [installerBundle, setInstallerBundle] = useState<InstallerBundlePayload | null>(null);
  const [mintingInstaller, setMintingInstaller] = useState(false);

  const handleMintInstaller = async () => {
    setMintingInstaller(true);
    const res = await mintInstallerBundle("workstation", 8787);
    setMintingInstaller(false);
    if (res.ok) {
      setInstallerBundle(res.data);
    } else {
      toast.error(res.error);
    }
  };

  const copyText = (text: string, label: string) => {
    if (typeof navigator !== "undefined" && navigator.clipboard) {
      void navigator.clipboard.writeText(text);
      toast.success(`Copied ${label}`);
    }
  };

  useEffect(() => {
    void onLoad();
  }, [onLoad]);

  const filteredTickets = useMemo(() => {
    return tickets.filter((t) => {
      if (filerFilter === "all") return true;
      const byAgent = Boolean((t as SupportTicket & { filed_by?: string }).filed_by === "agent");
      return filerFilter === "agent" ? byAgent : !byAgent;
    });
  }, [filerFilter, tickets]);

  const selectedTicket = useMemo(
    () => tickets.find((t) => t.id === selectedTicketId) || filteredTickets[0] || null,
    [filteredTickets, selectedTicketId, tickets]
  );

  const activeNode = useMemo(
    () => nodes.find((n) => n.node_id === (selectedNodeId || selectedTicket?.node_id)) || nodes[0] || null,
    [nodes, selectedNodeId, selectedTicket?.node_id]
  );

  const kanbanData = useMemo(
    () =>
      filteredTickets.map((t) => ({
        id: t.id,
        name: scrubUserText(t.title || t.summary || t.id),
        column: mapTicketColumn(t.status),
        ticket: t,
      })),
    [filteredTickets]
  );

  const selectTicket = (t: SupportTicket) => {
    setSelectedTicketId(t.id);
    if (t.node_id) setSelectedNodeId(t.node_id);
    void onSelectTicketSwarm(t.id);
  };

  return (
    <section
      id="manage-app-view"
      aria-label="IT and swarm management console"
      className="min-h-0 w-full min-w-0 max-w-full flex-1 overflow-y-auto overflow-x-hidden bg-canvas px-3 py-4 sm:px-4 sm:py-5"
      data-answers="3"
    >
      <div className="mx-auto flex w-full min-w-0 max-w-[1320px] flex-col gap-5">
        {/* 1. Connected Employee Nodes Bar */}
        <div className="flex min-w-0 flex-col gap-2.5 rounded-lg border border-hairline bg-surface p-4 shadow-card">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <Laptop className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
              <h1 className="text-ui font-medium text-ink">Connected employee nodes</h1>
              <Count n={nodes.length} />
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <FocusSheet
                thing="installer"
                onOpen={() => {
                  if (!installerBundle) void handleMintInstaller();
                }}
                trigger={
                  <span className="inline-flex h-7 items-center gap-1.5 rounded-md bg-board px-2.5 text-xs font-medium text-ink hover:bg-track">
                    <Plus className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
                    <span>Add machine</span>
                  </span>
                }
                body={(s) => (
                  <div className="flex min-w-0 flex-col gap-4">
                    <div className="flex items-start justify-between gap-3">
                      <div className="min-w-0">
                        <s.Title className="text-title font-medium text-ink">
                          Turn any device into an Ergon node
                        </s.Title>
                        <s.Desc className="mt-0.5 text-sm text-ink-2">
                          Download a 1-click Windows installer or copy a setup command for an Employee workstation or a Company Host box.
                        </s.Desc>
                      </div>
                      <s.Close />
                    </div>

                    <div className="flex flex-wrap items-center justify-between gap-2 border-t border-hairline pt-3">
                      <span className="text-xs text-ink-2">
                        {installerBundle?.windows_setup_exe_ready
                          ? "Standalone Ergon-Setup.exe ready — pre-configured with a single-use pairing code."
                          : installerBundle?.windows_binary_ready
                            ? "Windows runtime (ergon.exe) staged and ready for 1-click download."
                            : "PowerShell setup will download from this host once ergon.exe is staged."}
                      </span>
                      <Button
                        variant="outline"
                        size="xs"
                        loading={mintingInstaller}
                        onClick={() => void handleMintInstaller()}
                      >
                        Mint fresh token
                      </Button>
                    </div>

                    {installerBundle && (
                      <div className="flex min-w-0 flex-col gap-3">
                        <div className="flex flex-col gap-2 border-t border-hairline pt-3">
                          <div className="flex items-center justify-between gap-2">
                            <span className="text-sm font-medium text-ink">Employee Windows PC / VM</span>
                            <div className="flex items-center gap-1.5">
                              {installerBundle.windows_setup_exe_ready &&
                                installerBundle.installers.windows_employee_exe_url && (
                                  <a
                                    href={installerBundle.installers.windows_employee_exe_url}
                                    download="Ergon-Setup.exe"
                                    className="inline-flex h-7 items-center gap-1.5 rounded-md bg-ink px-2.5 text-xs font-medium text-canvas hover:opacity-90"
                                  >
                                    <Download className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                                    Download Ergon-Setup.exe
                                  </a>
                                )}
                              <a
                                href={installerBundle.installers.windows_employee_url}
                                download="Ergon-Install-employee.ps1"
                                className={
                                  installerBundle.windows_setup_exe_ready
                                    ? "inline-flex h-7 items-center gap-1.5 rounded-md bg-board px-2.5 text-xs font-medium text-ink hover:bg-track"
                                    : "inline-flex h-7 items-center gap-1.5 rounded-md bg-ink px-2.5 text-xs font-medium text-canvas hover:opacity-90"
                                }
                              >
                                <Download className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                                .ps1
                              </a>
                            </div>
                          </div>
                          <div className="flex min-w-0 items-center gap-2">
                            <Input
                              readOnly
                              aria-label="Employee Windows PowerShell command"
                              value={installerBundle.installers.windows_employee_cmd}
                              className="min-w-0 flex-1 font-mono text-xs"
                            />
                            <Button
                              variant="outline"
                              size="xs"
                              aria-label="Copy employee PowerShell command"
                              onClick={() =>
                                copyText(installerBundle.installers.windows_employee_cmd, "Employee command")
                              }
                            >
                              <Copy className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                            </Button>
                          </div>
                        </div>

                        <div className="flex flex-col gap-2 border-t border-hairline pt-3">
                          <div className="flex items-center justify-between gap-2">
                            <span className="text-sm font-medium text-ink">Company Host / Management Box</span>
                            <div className="flex items-center gap-1.5">
                              {installerBundle.windows_setup_exe_ready &&
                                installerBundle.installers.windows_host_exe_url && (
                                  <a
                                    href={installerBundle.installers.windows_host_exe_url}
                                    download="Ergon-Host-Setup.exe"
                                    className="inline-flex h-7 items-center gap-1.5 rounded-md bg-ink px-2.5 text-xs font-medium text-canvas hover:opacity-90"
                                  >
                                    <Download className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                                    Download .exe
                                  </a>
                                )}
                              <a
                                href={installerBundle.installers.windows_host_url}
                                download="Ergon-Install-host.ps1"
                                className="inline-flex h-7 items-center gap-1.5 rounded-md bg-board px-2.5 text-xs font-medium text-ink hover:bg-track"
                              >
                                <Download className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                                .ps1
                              </a>
                            </div>
                          </div>
                          <div className="flex min-w-0 items-center gap-2">
                            <Input
                              readOnly
                              aria-label="Host Windows PowerShell command"
                              value={installerBundle.installers.windows_host_cmd}
                              className="min-w-0 flex-1 font-mono text-xs"
                            />
                            <Button
                              variant="outline"
                              size="xs"
                              aria-label="Copy host PowerShell command"
                              onClick={() =>
                                copyText(installerBundle.installers.windows_host_cmd, "Host command")
                              }
                            >
                              <Copy className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                            </Button>
                          </div>
                        </div>

                        {installerBundle.phone_urls.length > 0 && (
                          <div className="flex flex-col gap-1.5 border-t border-hairline pt-3">
                            <span className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-3">
                              <Smartphone className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                              Open on employee phone or LAN browser
                            </span>
                            {installerBundle.phone_urls.map((u) => (
                              <div key={u} className="flex min-w-0 items-center gap-2">
                                <Input
                                  readOnly
                                  aria-label={`Network URL ${u}`}
                                  value={u}
                                  className="min-w-0 flex-1 font-mono text-xs"
                                />
                                <Button
                                  variant="outline"
                                  size="xs"
                                  aria-label={`Copy ${u}`}
                                  onClick={() => copyText(u, "phone URL")}
                                >
                                  <Copy className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                                </Button>
                              </div>
                            ))}
                          </div>
                        )}
                      </div>
                    )}
                  </div>
                )}
              />
              <Button variant="outline" size="xs" onClick={() => void onLoad()}>
                Refresh fleet
              </Button>
            </div>
          </div>

          {nodes.length === 0 ? (
            <p className="rounded-md bg-board px-3 py-2 text-xs text-ink-2">
              No remote employee nodes paired yet.
            </p>
          ) : (
            <div className="flex flex-wrap gap-2">
              {nodes.map((node) => {
                const selected = activeNode?.node_id === node.node_id;
                const online = node.status === "online" || node.remote_active;
                return (
                  <div
                    key={node.node_id}
                    className={cn(
                      "flex max-w-full min-w-0 flex-wrap items-center gap-2 rounded-lg border px-3 py-1.5",
                      selected ? "border-blue bg-blue-soft" : "border-hairline bg-board"
                    )}
                  >
                    <Button
                      variant="ghost"
                      size="xs"
                      onClick={() => setSelectedNodeId(node.node_id)}
                      className="h-auto sm:h-auto max-w-full min-w-0 flex-wrap justify-start px-1 py-0.5 text-left whitespace-normal hover:bg-transparent"
                    >
                      <Pill className="h-5 sm:h-5 max-w-full min-w-0">
                        <PillIndicator variant={online ? "success" : "warning"} pulse={node.remote_active} />
                        <span className="truncate font-mono text-xs">{node.owner_name || node.node_id}</span>
                      </Pill>
                      <span className="truncate font-mono text-xs text-ink-2">
                        {node.os}/{node.arch}
                        {typeof node.latency_ms === "number" ? ` · ${node.latency_ms}ms` : ""}
                      </span>
                    </Button>
                    {node.remote_active && (
                      <ConfirmMorph
                        label="Cut session"
                        prompt="Disconnect tunnel?"
                        confirmLabel="Disconnect"
                        size="xs"
                        onConfirm={() => onDisconnectNode(node.node_id)}
                      />
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </div>

        {/* 2. Ticket Triage Queue */}
        <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2">
              <h2 className="text-ui font-medium text-ink">Ticket triage queue</h2>
              <Count n={filteredTickets.length} />
            </div>

            <div className="flex flex-wrap items-center gap-2">
              <div className="inline-flex rounded-lg bg-track p-0.5">
                <AnimatedBackground
                  defaultValue={filerFilter}
                  onValueChange={(v) => {
                    if (v === "all" || v === "employee" || v === "agent") setFilerFilter(v);
                  }}
                  className="rounded-md bg-raised shadow-raised"
                >
                  {(["all", "employee", "agent"] as const).map((f) => (
                    <Button
                      key={f}
                      data-id={f}
                      variant="ghost"
                      size="xs"
                      onClick={() => setFilerFilter(f)}
                      className="border-0 bg-transparent hover:bg-transparent"
                    >
                      {f === "all" ? "All" : f === "employee" ? "Employee" : "Agent-filed"}
                    </Button>
                  ))}
                </AnimatedBackground>
              </div>

              <Button
                variant="outline"
                size="xs"
                onClick={() => setViewKind((v) => (v === "kanban" ? "table" : "kanban"))}
              >
                {viewKind === "kanban" ? "Table view" : "Board view"}
              </Button>
            </div>
          </div>

          {viewKind === "kanban" ? (
            <div className="w-full min-w-0 overflow-x-auto pb-1">
              <KanbanProvider
                columns={TICKET_COLUMNS}
                data={kanbanData}
                onDataChange={() => {}}
                className="min-w-[820px] grid-cols-5"
              >
                {(column) => (
                  <KanbanBoard key={column.id} id={column.id} className="bg-board">
                    <KanbanHeader className="flex items-center justify-between">
                      <span className="text-xs font-medium text-ink">{column.name}</span>
                      <Count n={kanbanData.filter((d) => d.column === column.id).length} />
                    </KanbanHeader>
                    <KanbanCards id={column.id}>
                      {(item) => {
                        const t = (item as typeof kanbanData[number]).ticket;
                        const isSel = selectedTicket?.id === t.id;
                        return (
                          <KanbanCard
                            key={item.id}
                            id={item.id}
                            name={item.name}
                            column={item.column}
                            className={cn(isSel && "border-blue")}
                          >
                            <Button
                              variant="ghost"
                              className="h-auto sm:h-auto w-full min-w-0 flex-col items-start justify-start gap-1.5 p-0 text-left whitespace-normal hover:bg-transparent"
                              onClick={() => selectTicket(t)}
                            >
                              <div className="flex w-full min-w-0 items-center justify-between gap-2">
                                <span className="truncate font-mono text-xs text-ink-3">{t.id}</span>
                                <Tag k="ops">{t.severity || "normal"}</Tag>
                              </div>
                              <span className="w-full break-words text-sm font-medium text-ink [overflow-wrap:anywhere]">{item.name}</span>
                              {t.person_name && (
                                <span className="w-full truncate text-xs text-ink-2">{t.person_name}</span>
                              )}
                            </Button>
                          </KanbanCard>
                        );
                      }}
                    </KanbanCards>
                  </KanbanBoard>
                )}
              </KanbanProvider>
            </div>
          ) : (
            <div className="w-full min-w-0 overflow-x-auto">
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead className="text-xs text-ink-3">ID</TableHead>
                  <TableHead className="text-xs text-ink-3">Summary</TableHead>
                  <TableHead className="text-xs text-ink-3">Person</TableHead>
                  <TableHead className="text-xs text-ink-3">Status</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {filteredTickets.map((t) => (
                  <TableRow key={t.id}>
                    <TableCell className="font-mono text-xs text-ink-3">{t.id}</TableCell>
                    <TableCell>
                      <Button variant="link" size="sm" className="h-auto sm:h-auto p-0 text-left whitespace-normal" onClick={() => selectTicket(t)}>
                        {scrubUserText(t.title || t.summary || t.id)}
                      </Button>
                    </TableCell>
                    <TableCell className="text-sm text-ink-2">{t.person_name || t.person_id || "—"}</TableCell>
                    <TableCell>
                      <PhasePill phase={t.status} tone={t.status === "resolved" ? "active" : "info"} />
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
            </div>
          )}
        </div>

        {/* 3. Ticket Detail + Solver Swarm + Remote Node Control */}
        <div className="grid min-w-0 gap-4 lg:grid-cols-2">
          <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
            <div className="flex min-w-0 flex-wrap items-start justify-between gap-3">
              <div className="min-w-0 flex-1">
                <h2 className="break-words text-ui font-medium text-ink [overflow-wrap:anywhere]">
                  {selectedTicket
                    ? scrubUserText(selectedTicket.title || selectedTicket.summary || selectedTicket.id)
                    : "Select a ticket above"}
                </h2>
              </div>

              {selectedTicket && (
                <Button
                  variant="default"
                  size="sm"
                  onClick={() => void onDelegateTicket(selectedTicket.id)}
                >
                  <Play className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                  Delegate to Ticket Solver
                </Button>
              )}
            </div>

            {selectedTicket && (
              <>
                <p className="break-words text-sm text-ink-2 [overflow-wrap:anywhere]">
                  {scrubUserText(selectedTicket.details || selectedTicket.description || "No additional details attached.")}
                </p>

                {solverSwarm && (
                  <div className="flex min-w-0 flex-col gap-2 border-t border-hairline pt-3">
                    <div className="flex items-center justify-between gap-2">
                      <span className="min-w-0 truncate text-xs font-medium text-ink-3">
                        Solver swarm ({solverSwarm.swarm.id})
                      </span>
                      <PhasePill phase={solverSwarm.swarm.status} tone="info" />
                    </div>
                    <ul className="flex max-h-40 flex-col gap-1.5 overflow-y-auto">
                      {solverSwarm.board.map((msg) => (
                        <li key={msg.seq} className="break-words rounded-md bg-board px-3 py-1.5 text-xs [overflow-wrap:anywhere]">
                          <span className="font-mono font-medium text-ink">@{msg.agent}: </span>
                          <span className="text-ink-2">{scrubUserText(msg.text)}</span>
                        </li>
                      ))}
                    </ul>
                  </div>
                )}
              </>
            )}
          </div>

          {/* Remote Screen / Terminal */}
          <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
            <div className="flex items-center justify-between gap-2">
              <span className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-3">
                <Monitor className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
                <span>Remote screen &amp; terminal</span>
              </span>
              {activeNode && (
                <span className="truncate font-mono text-xs text-ink-3">{activeNode.node_id}</span>
              )}
            </div>

            {activeNode ? (
              <>
                <div className="flex flex-wrap gap-2">
                  <Button
                    variant="outline"
                    size="xs"
                    onClick={async () => {
                      const res = await onNodeAction(activeNode.node_id, "screenshot");
                      if (res?.screenshot_url) setRemoteImage(res.screenshot_url);
                      if (res?.output) setRemoteOutput(res.output);
                    }}
                  >
                    Capture screen
                  </Button>
                  <Button
                    variant="outline"
                    size="xs"
                    onClick={async () => {
                      const res = await onNodeAction(activeNode.node_id, "a11y_tree");
                      if (res?.output) setRemoteOutput(res.output);
                    }}
                  >
                    Inspect accessibility tree
                  </Button>
                </div>

                {remoteImage && (
                  <img
                    src={remoteImage}
                    alt={`Remote screen of ${activeNode.node_id}`}
                    className="h-40 w-full rounded-md border border-hairline object-cover"
                  />
                )}

                <form
                  onSubmit={async (e) => {
                    e.preventDefault();
                    if (!remoteCommand.trim()) return;
                    const res = await onNodeAction(activeNode.node_id, "exec", remoteCommand.trim());
                    if (res?.output) setRemoteOutput(res.output);
                    setRemoteCommand("");
                  }}
                  className="flex min-w-0 items-center gap-2"
                >
                  <Terminal className="size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
                  <Input
                    value={remoteCommand}
                    onChange={(e) => setRemoteCommand(e.target.value)}
                    aria-label="Run remote diagnostic command"
                    placeholder="Run diagnostic command on node…"
                    className="min-w-0 flex-1 font-mono text-xs"
                  />
                  <Button type="submit" size="xs" disabled={!remoteCommand.trim()}>
                    Run
                  </Button>
                </form>

                {remoteOutput && (
                  <pre className="max-h-36 overflow-auto rounded-md bg-board p-2.5 font-mono text-xs text-ink whitespace-pre-wrap break-words [overflow-wrap:anywhere]">
                    {remoteOutput}
                  </pre>
                )}
              </>
            ) : (
              <p className="rounded-md bg-board px-3 py-6 text-center text-xs text-ink-3">
                Select an employee node above to inspect screen or run diagnostics.
              </p>
            )}
          </div>
        </div>

        {/* 4. Promotion Queue & Audit Log */}
        <div className="grid min-w-0 gap-4 lg:grid-cols-2">
          <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
            <div className="flex items-center justify-between">
              <span className="text-xs font-medium text-ink-3">
                Company library promotion queue
              </span>
              <Count n={promotions.filter((p) => p.status === "pending").length} />
            </div>

            {promotions.length === 0 ? (
              <p className="rounded-md bg-board px-3 py-4 text-xs text-ink-2">
                No proposed harness upgrades waiting for review.
              </p>
            ) : (
              <ul className="flex flex-col gap-2">
                {promotions.map((p) => (
                  <li key={p.id} className="flex min-w-0 flex-col gap-2 rounded-md border border-hairline bg-board p-3">
                    <div className="flex items-center justify-between gap-2">
                      <span className="min-w-0 break-words text-sm font-medium text-ink [overflow-wrap:anywhere]">{scrubUserText(p.title)}</span>
                      <Tag k={p.risk_tier === "high" ? "dev" : "mint"}>{p.risk_tier} risk</Tag>
                    </div>
                    <p className="break-words text-xs text-ink-2 [overflow-wrap:anywhere]">{scrubUserText(p.summary)}</p>
                    {p.status === "pending" ? (
                      <div className="flex items-center gap-2 pt-1">
                        <Button size="xs" onClick={() => void onApprovePromotion(p.id)}>
                          <Check className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                          Approve upgrade
                        </Button>
                        <Button variant="ghost" size="xs" onClick={() => void onRejectPromotion(p.id)}>
                          <X className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                          Reject
                        </Button>
                      </div>
                    ) : (
                      <PhasePill phase={p.status} tone={p.status === "approved" ? "active" : "inactive"} />
                    )}
                  </li>
                ))}
              </ul>
            )}
          </div>

          <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
            <div className="flex items-center justify-between">
              <span className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-3">
                <ShieldCheck className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
                <span>Hash-chained audit log</span>
              </span>
              <Count n={auditEntries.length} />
            </div>

            {auditEntries.length === 0 ? (
              <p className="rounded-md bg-board px-3 py-4 text-xs text-ink-2">
                No remote or ticket audit events recorded yet.
              </p>
            ) : (
              <div className="max-h-72 w-full min-w-0 overflow-x-auto overflow-y-auto">
                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead className="text-xs text-ink-3">#</TableHead>
                      <TableHead className="text-xs text-ink-3">Action</TableHead>
                      <TableHead className="text-xs text-ink-3">Hash</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {auditEntries.slice(0, 20).map((entry) => (
                      <TableRow key={entry.seq}>
                        <TableCell className="font-mono text-xs text-ink-3 tabular-nums">{entry.seq}</TableCell>
                        <TableCell className="text-xs text-ink">
                          <span className="font-medium">{entry.actor}</span>: {scrubUserText(entry.action)}
                        </TableCell>
                        <TableCell className="font-mono text-xs text-ink-3">
                          {String(entry.hash ?? "").slice(0, 10)}
                        </TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </div>
            )}
          </div>
        </div>
      </div>
    </section>
  );
}
