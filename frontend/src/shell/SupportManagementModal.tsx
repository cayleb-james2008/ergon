import { useCallback, useEffect, useState } from "react";
import {
  AppWindow,
  Bot,
  CheckCircle2,
  Eye,
  KeyRound,
  Keyboard,
  Laptop,
  LifeBuoy,
  MousePointerClick,
  RefreshCw,
  ShieldAlert,
  Terminal,
} from "lucide-react";
import { toast } from "sonner";
import { PanelModal } from "@/shell/PanelModal";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import {
  createDesktopPairToken,
  fetchDesktopNodeScreen,
  fetchDesktopNodes,
  fetchManagementTickets,
  resolveManagementTicket,
  runDesktopNodeAction,
  runSupportAgentOnTicket,
  type DesktopNode,
  type DesktopPairTokenPayload,
  type DesktopScreenPayload,
  type DesktopWindowItem,
  type Person,
  type SupportTicket,
} from "@/lib/api";
import { cn } from "@/lib/utils";
import { relTime } from "@/lib/words";

type MgmtTab = "tickets" | "computers";

function formatStepItem(step: unknown): string {
  if (typeof step === "string") return step;
  if (step && typeof step === "object") {
    const o = step as Record<string, unknown>;
    const label = o.detail || o.message || o.summary || o.step || o.tool || o.action;
    if (typeof label === "string" && label.trim()) return label;
    return JSON.stringify(o);
  }
  return String(step ?? "");
}

function windowTitleOf(w: DesktopWindowItem): string {
  if (typeof w === "string") return w;
  return w?.title || w?.app || w?.id || "Window";
}

function formatDiagnosticsText(t: SupportTicket): string {
  if (t.diagnostics_summary) return t.diagnostics_summary;
  if (t.diagnostics && typeof t.diagnostics === "object") {
    const d = t.diagnostics as Record<string, unknown>;
    const parts = [
      typeof d.app_version === "string" ? `v${d.app_version}` : "",
      typeof d.os === "string" ? d.os : "",
      typeof d.summary === "string" ? d.summary : "",
    ].filter(Boolean);
    return parts.length > 0 ? parts.join(" · ") : "Health check attached";
  }
  return "";
}

function ticketBadge(status: string): { label: string; cls: string } {
  const s = String(status || "open").toLowerCase();
  if (s === "fixed" || s === "resolved" || s === "closed") {
    return { label: "Fixed", cls: "bg-status-running-bg text-status-running-fg" };
  }
  if (s === "being_fixed" || s === "in_progress" || s === "investigating") {
    return { label: "Being Fixed", cls: "bg-status-waiting-bg text-status-waiting-fg" };
  }
  return { label: "Open", cls: "bg-board text-ink" };
}

export function SupportManagementModal({
  open,
  onOpenChange,
  people = [],
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  people?: Person[];
}) {
  const [tab, setTab] = useState<MgmtTab>("tickets");
  const [tickets, setTickets] = useState<SupportTicket[]>([]);
  const [loadingTickets, setLoadingTickets] = useState(false);
  const [ticketsErr, setTicketsErr] = useState("");
  const [agentBusyId, setAgentBusyId] = useState<string | null>(null);
  const [resolveBusyId, setResolveBusyId] = useState<string | null>(null);
  const [agentStepsById, setAgentStepsById] = useState<Record<string, unknown[]>>({});
  const [resolveNotesById, setResolveNotesById] = useState<Record<string, string>>({});

  const [nodes, setNodes] = useState<DesktopNode[]>([]);
  const [loadingNodes, setLoadingNodes] = useState(false);
  const [nodesErr, setNodesErr] = useState("");
  const [pairOwnerId, setPairOwnerId] = useState("");
  const [creatingPair, setCreatingPair] = useState(false);
  const [pairTokenInfo, setPairTokenInfo] = useState<DesktopPairTokenPayload | null>(null);

  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null);
  const [screenData, setScreenData] = useState<DesktopScreenPayload | null>(null);
  const [loadingScreen, setLoadingScreen] = useState(false);
  const [actionBusy, setActionBusy] = useState(false);
  const [actionOutput, setActionOutput] = useState("");

  const [focusWindowName, setFocusWindowName] = useState("");
  const [clickX, setClickX] = useState("240");
  const [clickY, setClickY] = useState("180");
  const [typeInput, setTypeInput] = useState("");
  const [hotkeyInput, setHotkeyInput] = useState("ctrl+s");

  const loadTickets = useCallback(async () => {
    setLoadingTickets(true);
    setTicketsErr("");
    const r = await fetchManagementTickets();
    setLoadingTickets(false);
    if (!r.ok) {
      setTicketsErr(r.error || "Could not load support tickets.");
      return;
    }
    setTickets(r.data.tickets);
  }, []);

  const loadNodes = useCallback(async () => {
    setLoadingNodes(true);
    setNodesErr("");
    const r = await fetchDesktopNodes();
    setLoadingNodes(false);
    if (!r.ok) {
      setNodesErr(r.error || "Could not load paired computers.");
      return;
    }
    setNodes(r.data.nodes);
  }, []);

  useEffect(() => {
    if (!open) return;
    void loadTickets();
    void loadNodes();
    if (!pairOwnerId && people.length > 0) {
      setPairOwnerId(people[0].id);
    }
  }, [open, loadTickets, loadNodes, people, pairOwnerId]);

  const handleRunSupportAgent = async (ticketId: string) => {
    setAgentBusyId(ticketId);
    const r = await runSupportAgentOnTicket(ticketId);
    setAgentBusyId(null);
    if (!r.ok) {
      toast.error(r.error || "Support agent could not run on this ticket.");
      return;
    }
    const steps =
      r.data.steps ||
      r.data.support_agent_steps ||
      r.data.ticket?.support_agent_steps ||
      r.data.ticket?.agent_steps ||
      [];
    if (steps.length > 0) {
      setAgentStepsById((prev) => ({ ...prev, [ticketId]: steps }));
    }
    toast.success("Support agent finished reviewing the ticket.");
    await loadTickets();
  };

  const handleResolveTicket = async (ticketId: string) => {
    setResolveBusyId(ticketId);
    const note = (resolveNotesById[ticketId] || "").trim();
    const r = await resolveManagementTicket(ticketId, note || "Marked fixed by admin.");
    setResolveBusyId(null);
    if (!r.ok) {
      toast.error(r.error || "Could not mark ticket fixed.");
      return;
    }
    toast.success("Ticket marked Fixed.");
    await loadTickets();
  };

  const handleCreatePairToken = async () => {
    setCreatingPair(true);
    const r = await createDesktopPairToken(pairOwnerId || undefined);
    setCreatingPair(false);
    if (!r.ok) {
      toast.error(r.error || "Could not create pairing code.");
      return;
    }
    setPairTokenInfo(r.data);
    toast.success("Created one-time workstation pairing code.");
  };

  const handleViewScreen = async (nodeId: string) => {
    setSelectedNodeId(nodeId);
    setLoadingScreen(true);
    setActionOutput("");
    const r = await fetchDesktopNodeScreen(nodeId);
    setLoadingScreen(false);
    if (!r.ok) {
      toast.error(r.error || "Could not read workstation screen.");
      return;
    }
    setScreenData(r.data);
    if (r.data.active_window || r.data.window_title) {
      setFocusWindowName(r.data.active_window || r.data.window_title || "");
    }
  };

  const handleRemoteAction = async (
    action: "focus_window" | "click" | "type_text" | "hotkey"
  ) => {
    if (!selectedNodeId) return;
    setActionBusy(true);
    setActionOutput("");

    const payload =
      action === "focus_window"
        ? { action, window: focusWindowName.trim(), title: focusWindowName.trim() }
        : action === "click"
          ? { action, x: Number(clickX) || 0, y: Number(clickY) || 0 }
          : action === "type_text"
            ? { action, text: typeInput }
            : { action, keys: hotkeyInput.trim(), hotkey: hotkeyInput.trim() };

    const r = await runDesktopNodeAction(selectedNodeId, payload);
    setActionBusy(false);
    if (!r.ok) {
      toast.error(r.error || "Remote action failed.");
      return;
    }
    const rawOut = r.data.output || r.data.result;
    const msg =
      typeof rawOut === "string"
        ? rawOut
        : rawOut && typeof rawOut === "object"
          ? JSON.stringify(rawOut)
          : `Sent ${action} to workstation.`;
    setActionOutput(msg);
    if (r.data.screen) {
      setScreenData(r.data.screen);
    } else {
      await handleViewScreen(selectedNodeId);
    }
    toast.success("Remote action logged and sent.");
  };

  const selectedNode = nodes.find((n) => n.id === selectedNodeId) ?? null;
  const screenImgSrc = screenData?.image_base64
    ? screenData.image_base64.startsWith("data:")
      ? screenData.image_base64
      : `data:${screenData.mime_type || "image/png"};base64,${screenData.image_base64}`
    : screenData?.screenshot_url || "";

  return (
    <PanelModal
      open={open}
      onOpenChange={onOpenChange}
      title="Ergon Management"
      description="Admin-only console for incoming employee support tickets and paired remote computers."
      panelId="support-management-modal"
      className="max-w-3xl"
    >
      <Tabs value={tab} onValueChange={(v) => setTab(v as MgmtTab)} className="flex flex-col gap-3">
        <TabsList aria-label="Management sections" className="w-full sm:w-fit">
          <TabsTrigger value="tickets" data-id="mgmt-tickets" className="max-md:min-h-11 gap-1.5">
            <LifeBuoy className="size-3.5" strokeWidth={1.5} aria-hidden />
            <span>Support Tickets</span>
            <span className="mono rounded-chip bg-track px-1.5 py-0.5 text-xs text-ink-2">
              {tickets.length}
            </span>
          </TabsTrigger>
          <TabsTrigger value="computers" data-id="mgmt-computers" className="max-md:min-h-11 gap-1.5">
            <Laptop className="size-3.5" strokeWidth={1.5} aria-hidden />
            <span>Remote Computers</span>
            <span className="mono rounded-chip bg-track px-1.5 py-0.5 text-xs text-ink-2">
              {nodes.length}
            </span>
          </TabsTrigger>
        </TabsList>

        {/* TAB 1: SUPPORT TICKETS */}
        <TabsContent value="tickets" className="flex flex-col gap-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <p className="text-xs text-ink-2">
              Review employee help requests, run the Support Agent to diagnose and fix, or mark fixed manually.
            </p>
            <Button
              type="button"
              size="xs"
              variant="outline"
              disabled={loadingTickets}
              className="max-md:min-h-11 gap-1.5"
              onClick={() => void loadTickets()}
            >
              <RefreshCw className={cn("size-3.5", loadingTickets && "motion-safe:animate-spin")} strokeWidth={1.5} aria-hidden />
              <span>Refresh</span>
            </Button>
          </div>

          {ticketsErr && (
            <p role="alert" className="rounded-sm border border-hairline bg-status-stopped-bg px-3 py-2 text-xs text-status-stopped-fg">
              {ticketsErr}
            </p>
          )}

          {tickets.length === 0 && !loadingTickets ? (
            <div className="rounded-card border border-hairline bg-board/40 p-4 text-sm text-ink-2">
              No incoming support tickets right now.
            </div>
          ) : (
            <div className="flex flex-col gap-3">
              {tickets.map((t) => {
                const badge = ticketBadge(t.status);
                const steps = agentStepsById[t.id] || t.support_agent_steps || t.agent_steps || [];
                const resolution = t.resolution_note || t.resolution || t.agent_summary;
                const diagText = formatDiagnosticsText(t);
                const bodyText = t.description || t.details;
                const isFixed = badge.label === "Fixed";
                return (
                  <article
                    key={t.id}
                    data-mgmt-ticket={t.id}
                    className="flex flex-col gap-2.5 rounded-card border border-hairline bg-board/40 p-3.5"
                  >
                    <div className="flex flex-wrap items-start justify-between gap-2">
                      <div className="min-w-0 flex-1">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className={cn("rounded-chip px-2 py-0.5 text-xs font-medium", badge.cls)}>
                            {badge.label}
                          </span>
                          {(t.person_name || t.person_id) && (
                            <span className="text-xs font-medium text-ink-2">
                              {t.person_name || t.person_id}
                            </span>
                          )}
                          {t.created_ms && (
                            <span className="mono text-xs text-ink-3">{relTime(t.created_ms)}</span>
                          )}
                        </div>
                        <h3 className="mt-1 text-sm font-medium text-ink [overflow-wrap:anywhere]">
                          {t.title || t.summary || "Support Ticket"}
                        </h3>
                      </div>
                    </div>

                    {bodyText && (
                      <p className="whitespace-pre-wrap rounded-sm border border-hairline bg-surface px-3 py-2 text-xs leading-5 text-ink-2">
                        {bodyText}
                      </p>
                    )}

                    {diagText && (
                      <p className="mono rounded-sm bg-surface px-2.5 py-1.5 text-xs text-ink-2 [overflow-wrap:anywhere]">
                        Diagnostics: {diagText}
                      </p>
                    )}

                    {steps.length > 0 && (
                      <div className="flex flex-col gap-1 rounded-sm border border-hairline bg-surface px-3 py-2 text-xs">
                        <span className="font-medium text-ink">Support Agent steps</span>
                        <ul className="list-disc pl-4 text-ink-2">
                          {steps.map((s, idx) => (
                            <li key={`${t.id}-step-${idx}`} className="[overflow-wrap:anywhere]">
                              {formatStepItem(s)}
                            </li>
                          ))}
                        </ul>
                      </div>
                    )}

                    {resolution && (
                      <div className="rounded-sm border border-hairline bg-surface px-3 py-2 text-xs text-ink">
                        <span className="font-medium">Fix / Resolution: </span>
                        <span className="text-ink-2">{resolution}</span>
                      </div>
                    )}

                    {!isFixed && (
                      <div className="flex flex-wrap items-center gap-2 pt-1">
                        <Button
                          type="button"
                          size="sm"
                          variant="default"
                          data-action="run-support-agent"
                          disabled={agentBusyId === t.id}
                          className="min-h-11 gap-1.5 md:min-h-9"
                          onClick={() => void handleRunSupportAgent(t.id)}
                        >
                          <Bot className="size-3.5" strokeWidth={1.5} aria-hidden />
                          <span>{agentBusyId === t.id ? "Running Support Agent…" : "Run Support Agent"}</span>
                        </Button>

                        <Input
                          value={resolveNotesById[t.id] ?? ""}
                          onChange={(e) =>
                            setResolveNotesById((prev) => ({ ...prev, [t.id]: e.target.value }))
                          }
                          placeholder="Optional resolution note…"
                          aria-label={`Resolution note for ${t.summary}`}
                          className="min-h-11 min-w-40 flex-1 bg-surface text-xs md:min-h-9"
                        />

                        <Button
                          type="button"
                          size="sm"
                          variant="outline"
                          data-action="mark-fixed"
                          disabled={resolveBusyId === t.id}
                          className="min-h-11 gap-1.5 md:min-h-9"
                          onClick={() => void handleResolveTicket(t.id)}
                        >
                          <CheckCircle2 className="size-3.5 text-dot-green" strokeWidth={1.5} aria-hidden />
                          <span>{resolveBusyId === t.id ? "Saving…" : "Mark Fixed"}</span>
                        </Button>
                      </div>
                    )}
                  </article>
                );
              })}
            </div>
          )}
        </TabsContent>

        {/* TAB 2: REMOTE COMPUTERS */}
        <TabsContent value="computers" className="flex flex-col gap-3">
          {/* Pair new employee computer */}
          <section className="flex flex-col gap-2.5 rounded-card border border-hairline bg-board/40 p-3.5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <KeyRound className="size-4 text-icon" strokeWidth={1.5} aria-hidden />
                <h3 className="text-sm font-medium text-ink">Pair a new employee computer</h3>
              </div>
              <div className="flex flex-wrap items-center gap-2">
                {people.length > 0 && (
                  <select
                    aria-label="Employee owner for pairing code"
                    value={pairOwnerId}
                    onChange={(e) => setPairOwnerId(e.target.value)}
                    className="min-h-11 rounded-sm border border-hairline bg-surface px-2.5 text-xs text-ink md:min-h-9"
                  >
                    {people.map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.name}
                      </option>
                    ))}
                  </select>
                )}
                <Button
                  id="mgmt-create-pair-token-btn"
                  type="button"
                  size="sm"
                  disabled={creatingPair}
                  className="min-h-11 gap-1.5 md:min-h-9"
                  onClick={() => void handleCreatePairToken()}
                >
                  <KeyRound className="size-3.5" strokeWidth={1.5} aria-hidden />
                  <span>{creatingPair ? "Creating…" : "Create Pairing Code"}</span>
                </Button>
              </div>
            </div>

            {pairTokenInfo && (
              <div
                id="mgmt-pair-token-result"
                role="status"
                className="flex flex-col gap-1 rounded-sm border border-hairline bg-surface p-3 text-xs"
              >
                <p className="font-medium text-ink">One-time pairing token (shown once):</p>
                <p className="mono break-all font-medium text-blue">{pairTokenInfo.token}</p>
                <p className="mono break-all text-ink-2">
                  {pairTokenInfo.command ||
                    `ergon pair-desktop --server ${window.location.origin} --token ${pairTokenInfo.token}`}
                </p>
              </div>
            )}
          </section>

          {/* Paired workstations list */}
          <div className="flex items-center justify-between gap-2">
            <h3 className="text-sm font-medium text-ink">Paired computers ({nodes.length})</h3>
            <Button
              type="button"
              size="xs"
              variant="outline"
              disabled={loadingNodes}
              className="max-md:min-h-11 gap-1.5"
              onClick={() => void loadNodes()}
            >
              <RefreshCw className={cn("size-3.5", loadingNodes && "motion-safe:animate-spin")} strokeWidth={1.5} aria-hidden />
              <span>Refresh</span>
            </Button>
          </div>

          {nodesErr && (
            <p role="alert" className="rounded-sm border border-hairline bg-status-stopped-bg px-3 py-2 text-xs text-status-stopped-fg">
              {nodesErr}
            </p>
          )}

          {nodes.length === 0 && !loadingNodes ? (
            <div className="rounded-card border border-hairline bg-board/40 p-4 text-sm text-ink-2">
              No workstations paired yet. Create a pairing code above to connect an employee computer.
            </div>
          ) : (
            <div className="flex flex-col gap-2">
              {nodes.map((node) => {
                const isSelected = selectedNodeId === node.id;
                const displayName = node.name || node.label || node.hostname || node.id;
                const isOnline = node.online !== false && node.status !== "offline";
                return (
                  <div
                    key={node.id}
                    data-desktop-node={node.id}
                    className={cn(
                      "flex flex-wrap items-center justify-between gap-2 rounded-card border p-3",
                      isSelected ? "border-blue bg-blue-soft/30" : "border-hairline bg-board/40"
                    )}
                  >
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="text-sm font-medium text-ink [overflow-wrap:anywhere]">
                          {displayName}
                        </span>
                        <span
                          className={cn(
                            "rounded-chip px-2 py-0.5 text-xs font-medium",
                            isOnline ? "bg-status-running-bg text-status-running-fg" : "bg-board text-ink-2"
                          )}
                        >
                          {isOnline ? "Online" : "Offline"}
                        </span>
                      </div>
                      <p className="text-xs text-ink-2">
                        {node.owner_name || node.owner_person_id || "Workstation"}
                        {node.os ? ` · ${node.os}` : ""}
                        {node.active_window ? ` · ${node.active_window}` : ""}
                      </p>
                    </div>
                    <Button
                      type="button"
                      size="sm"
                      variant={isSelected ? "default" : "outline"}
                      data-action="view-screen"
                      className="min-h-11 gap-1.5 md:min-h-9"
                      onClick={() => void handleViewScreen(node.id)}
                    >
                      <Eye className="size-3.5" strokeWidth={1.5} aria-hidden />
                      <span>View Screen</span>
                    </Button>
                  </div>
                );
              })}
            </div>
          )}

          {/* Active Remote Control & Screen Viewer */}
          {selectedNodeId && (
            <section
              id="mgmt-remote-screen-panel"
              aria-label="Remote screen and control"
              className="flex flex-col gap-3 rounded-card border border-hairline bg-surface p-3.5"
            >
              <div
                role="status"
                data-remote-control-banner="true"
                className="flex flex-wrap items-center justify-between gap-2 rounded-sm border border-hairline bg-pill-warn-bg px-3 py-2 text-xs font-medium text-pill-warn-fg"
              >
                <span className="inline-flex items-center gap-1.5">
                  <ShieldAlert className="size-4 shrink-0" strokeWidth={1.75} aria-hidden />
                  <span>Remote control active — logged</span>
                </span>
                <span className="mono">
                  {selectedNode?.name || selectedNode?.hostname || selectedNodeId}
                </span>
              </div>

              <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-ink-2">
                <span>
                  Active window:{" "}
                  <strong className="font-medium text-ink">
                    {screenData?.active_window || screenData?.window_title || "Desktop"}
                  </strong>
                </span>
                <Button
                  type="button"
                  size="xs"
                  variant="outline"
                  disabled={loadingScreen}
                  className="max-md:min-h-11 gap-1"
                  onClick={() => void handleViewScreen(selectedNodeId)}
                >
                  <RefreshCw className={cn("size-3", loadingScreen && "motion-safe:animate-spin")} strokeWidth={1.5} aria-hidden />
                  <span>Refresh screen</span>
                </Button>
              </div>

              {screenImgSrc ? (
                <div className="overflow-hidden rounded-sm border border-hairline bg-canvas">
                  <img
                    src={screenImgSrc}
                    alt={`Remote screen for ${selectedNode?.name || selectedNodeId}`}
                    className="max-h-72 w-full object-contain"
                  />
                </div>
              ) : (
                <div className="rounded-sm border border-hairline bg-canvas p-3 text-xs text-ink-2">
                  {loadingScreen
                    ? "Loading screen snapshot…"
                    : screenData?.preview_text ||
                      screenData?.note ||
                      "Connected to workstation screen. Use the controls below to focus a window, click, type, or send a shortcut."}
                </div>
              )}

              {Array.isArray(screenData?.windows) && screenData.windows.length > 0 && (
                <div className="flex flex-wrap items-center gap-1.5 text-xs">
                  <span className="text-ink-2">Windows:</span>
                  {screenData.windows.slice(0, 6).map((w, idx) => {
                    const wt = windowTitleOf(w);
                    return (
                      <button
                        key={`${wt}-${idx}`}
                        type="button"
                        onClick={() => setFocusWindowName(wt)}
                        className="focus-ring rounded-chip border border-hairline bg-board px-2 py-0.5 text-xs text-ink hover:bg-surface"
                      >
                        {wt}
                      </button>
                    );
                  })}
                </div>
              )}

              {/* Remote Control Actions */}
              <div className="grid gap-2.5 border-t border-hairline pt-2.5 sm:grid-cols-2">
                <div className="flex items-end gap-1.5">
                  <div className="flex min-w-0 flex-1 flex-col gap-1">
                    <label htmlFor="remote-focus-window" className="text-xs font-medium text-ink-2">
                      Focus window
                    </label>
                    <Input
                      id="remote-focus-window"
                      value={focusWindowName}
                      onChange={(e) => setFocusWindowName(e.target.value)}
                      placeholder="Window title…"
                      className="min-h-11 bg-canvas text-xs md:min-h-9"
                    />
                  </div>
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    disabled={actionBusy}
                    className="min-h-11 shrink-0 gap-1 md:min-h-9"
                    onClick={() => void handleRemoteAction("focus_window")}
                  >
                    <AppWindow className="size-3.5" strokeWidth={1.5} aria-hidden />
                    <span>Focus</span>
                  </Button>
                </div>

                <div className="flex items-end gap-1.5">
                  <div className="flex flex-col gap-1">
                    <label htmlFor="remote-click-x" className="text-xs font-medium text-ink-2">
                      Click X
                    </label>
                    <Input
                      id="remote-click-x"
                      value={clickX}
                      onChange={(e) => setClickX(e.target.value)}
                      inputMode="numeric"
                      className="min-h-11 w-20 bg-canvas text-xs md:min-h-9"
                    />
                  </div>
                  <div className="flex flex-col gap-1">
                    <label htmlFor="remote-click-y" className="text-xs font-medium text-ink-2">
                      Y
                    </label>
                    <Input
                      id="remote-click-y"
                      value={clickY}
                      onChange={(e) => setClickY(e.target.value)}
                      inputMode="numeric"
                      className="min-h-11 w-20 bg-canvas text-xs md:min-h-9"
                    />
                  </div>
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    disabled={actionBusy}
                    className="min-h-11 shrink-0 gap-1 md:min-h-9"
                    onClick={() => void handleRemoteAction("click")}
                  >
                    <MousePointerClick className="size-3.5" strokeWidth={1.5} aria-hidden />
                    <span>Click</span>
                  </Button>
                </div>

                <div className="flex items-end gap-1.5">
                  <div className="flex min-w-0 flex-1 flex-col gap-1">
                    <label htmlFor="remote-type-text" className="text-xs font-medium text-ink-2">
                      Type text
                    </label>
                    <Input
                      id="remote-type-text"
                      value={typeInput}
                      onChange={(e) => setTypeInput(e.target.value)}
                      placeholder="Text to type…"
                      className="min-h-11 bg-canvas text-xs md:min-h-9"
                    />
                  </div>
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    disabled={actionBusy || !typeInput}
                    className="min-h-11 shrink-0 gap-1 md:min-h-9"
                    onClick={() => void handleRemoteAction("type_text")}
                  >
                    <Keyboard className="size-3.5" strokeWidth={1.5} aria-hidden />
                    <span>Type</span>
                  </Button>
                </div>

                <div className="flex items-end gap-1.5">
                  <div className="flex min-w-0 flex-1 flex-col gap-1">
                    <label htmlFor="remote-hotkey" className="text-xs font-medium text-ink-2">
                      Hotkey
                    </label>
                    <Input
                      id="remote-hotkey"
                      value={hotkeyInput}
                      onChange={(e) => setHotkeyInput(e.target.value)}
                      placeholder="ctrl+s"
                      className="min-h-11 bg-canvas text-xs md:min-h-9"
                    />
                  </div>
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    disabled={actionBusy || !hotkeyInput.trim()}
                    className="min-h-11 shrink-0 gap-1 md:min-h-9"
                    onClick={() => void handleRemoteAction("hotkey")}
                  >
                    <Terminal className="size-3.5" strokeWidth={1.5} aria-hidden />
                    <span>Hotkey</span>
                  </Button>
                </div>
              </div>

              {actionOutput && (
                <p role="status" className="mono rounded-sm border border-hairline bg-board/50 px-2.5 py-1.5 text-xs text-ink">
                  {actionOutput}
                </p>
              )}
            </section>
          )}
        </TabsContent>
      </Tabs>
    </PanelModal>
  );
}
