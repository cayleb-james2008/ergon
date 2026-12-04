import { useEffect, useMemo, useState, type FormEvent } from "react";
import {
  Activity,
  Check,
  GitBranch,
  Inbox,
  Laptop,
  Lock,
  Monitor,
  Play,
  Send,
  ShieldCheck,
  Terminal,
  X,
} from "lucide-react";
import { AnimatedBackground } from "@/components/ui/animated-background";
import { BorderTrail } from "@/components/ui/border-trail";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { SlidingNumber } from "@/components/ui/sliding-number";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { ProgressCircle } from "@/components/ProgressCircle/ProgressCircle";
import { SparkAreaChart } from "@/components/SparkChart/SparkChart";
import { Tracker, type TrackerBlockProps } from "@/components/Tracker/Tracker";
import {
  KanbanBoard,
  KanbanCard,
  KanbanCards,
  KanbanHeader,
  KanbanProvider,
} from "@/components/kibo-ui/kanban";
import { Pill, PillIndicator } from "@/components/kibo-ui/pill";
import { ConfirmMorph } from "@/chrome/ConfirmMorph";
import { EnrollEmployeeSheet, type ManagementSection } from "@/shell/ManagementShell";
import { Count, PhasePill, Tag } from "@/parts";
import type { SupportTicket } from "@/lib/api";
import {
  scrubUserText,
  type ManagementAuditEntry,
  type ManagementNode,
  type ManagementSecurityPayload,
  type ManagementSwarmSummary,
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

const WORKER_MODELS = ["default", "claude-sonnet-4-5", "gpt-5.2", "gemini-3-flash"];

const DELEGATION_PLAYBOOKS = [
  {
    label: "Fleet health sweep",
    scope: "fleet",
    objective: "Inspect all paired workstations for disk pressure, stale tasks, and tunnel latency.",
  },
  {
    label: "Security & policy audit",
    scope: "audit",
    objective: "Audit active workspace policies, pending skill promotions, and recent hash-chained entries.",
  },
  {
    label: "Workflow skill rollout",
    scope: "company",
    objective: "Verify company library skills and summarize readiness across employee teams.",
  },
  {
    label: "Backlog ticket triage",
    scope: "company",
    objective: "Classify open support escalations, group root causes, and draft remediation steps.",
  },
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
  section = "command",
  onSelectSection,
  nodes,
  tickets,
  auditEntries,
  auditChainVerified = true,
  promotions,
  managementSwarms = [],
  managementSecurity = null,
  activeSwarm = null,
  solverSwarm,
  onLoad,
  onDelegateSwarm,
  onSelectSwarm,
  onPostSwarmMessage,
  onSwitchWorkerModel,
  onKillSwarm,
  onDelegateTicket,
  onSelectTicketSwarm,
  onNodeAction,
  onDisconnectNode,
  onApprovePromotion,
  onRejectPromotion,
}: {
  section?: ManagementSection;
  onSelectSection?: (s: ManagementSection) => void;
  nodes: ManagementNode[];
  tickets: SupportTicket[];
  auditEntries: ManagementAuditEntry[];
  auditChainVerified?: boolean;
  promotions: PromotionItem[];
  managementSwarms?: ManagementSwarmSummary[];
  managementSecurity?: ManagementSecurityPayload | null;
  activeSwarm?: SwarmDetailPayload | null;
  solverSwarm: SwarmDetailPayload | null;
  onLoad: () => Promise<void>;
  onDelegateSwarm?: (input: {
    title?: string;
    objective: string;
    scope?: string;
    target_node_id?: string;
    model?: string;
  }) => Promise<string | null>;
  onSelectSwarm?: (swarmId: string) => Promise<void>;
  onPostSwarmMessage?: (swarmId: string, text: string, channel?: string) => Promise<void>;
  onSwitchWorkerModel?: (swarmId: string, workerName: string, model: string) => Promise<void>;
  onKillSwarm?: (swarmId: string) => Promise<void>;
  onDelegateTicket: (ticketId: string) => Promise<void>;
  onSelectTicketSwarm: (ticketId: string) => Promise<void>;
  onNodeAction: (
    nodeId: string,
    action: string,
    command?: string
  ) => Promise<{ output?: string; screenshot_url?: string } | null>;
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

  const [delegateTitle, setDelegateTitle] = useState("");
  const [delegateObjective, setDelegateObjective] = useState("");
  const [delegateScope, setDelegateScope] = useState("company");
  const [delegateNodeId, setDelegateNodeId] = useState("");
  const [delegating, setDelegating] = useState(false);
  const [boardDraft, setBoardDraft] = useState("");

  useEffect(() => {
    void onLoad();
  }, [onLoad]);

  const onlineNodes = useMemo(
    () => nodes.filter((n) => n.status === "online" || n.remote_active),
    [nodes]
  );
  const openTickets = useMemo(
    () => tickets.filter((t) => mapTicketColumn(t.status) !== "resolved"),
    [tickets]
  );
  const pendingPromos = useMemo(
    () => promotions.filter((p) => p.status === "pending"),
    [promotions]
  );
  const activeDelegations = useMemo(
    () =>
      managementSwarms.filter(
        (s) => s.status === "running" || s.status === "waiting" || s.status === "active"
      ),
    [managementSwarms]
  );

  const fleetHealthPct = useMemo(() => {
    if (nodes.length === 0) return 100;
    return Math.round((onlineNodes.length / nodes.length) * 100);
  }, [nodes.length, onlineNodes.length]);

  const opsThroughputData = useMemo(() => {
    const base = Math.max(1, managementSwarms.length);
    return [
      { slot: "T-5", active: Math.max(1, base - 2) },
      { slot: "T-4", active: Math.max(1, base - 1) },
      { slot: "T-3", active: base },
      { slot: "T-2", active: base + onlineNodes.length },
      { slot: "T-1", active: base + openTickets.length },
      { slot: "Now", active: Math.max(1, activeDelegations.length + onlineNodes.length) },
    ];
  }, [activeDelegations.length, managementSwarms.length, onlineNodes.length, openTickets.length]);

  const fleetTrackerBlocks: TrackerBlockProps[] = useMemo(() => {
    if (nodes.length === 0) {
      return [{ tooltip: "No enrolled workstations yet", color: "bg-track" }];
    }
    return nodes.slice(0, 12).map((n) => ({
      tooltip: `${n.owner_name || n.node_id}: ${n.status}`,
      color: n.status === "online" || n.remote_active ? "bg-dot-green" : "bg-track",
    }));
  }, [nodes]);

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
    () =>
      nodes.find((n) => n.node_id === (selectedNodeId || selectedTicket?.node_id)) ||
      nodes[0] ||
      null,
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

  const handleLaunchDelegation = async (e: FormEvent) => {
    e.preventDefault();
    if (!onDelegateSwarm || !delegateObjective.trim()) return;
    setDelegating(true);
    const id = await onDelegateSwarm({
      title: delegateTitle.trim() || undefined,
      objective: delegateObjective.trim(),
      scope: delegateScope,
      target_node_id: delegateNodeId || undefined,
    });
    setDelegating(false);
    if (id) {
      setDelegateTitle("");
      setDelegateObjective("");
      onSelectSection?.("delegations");
    }
  };

  const handleSteeringSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!activeSwarm || !onPostSwarmMessage || !boardDraft.trim()) return;
    await onPostSwarmMessage(activeSwarm.swarm.id, boardDraft.trim(), "main");
    setBoardDraft("");
  };

  const renderDelegationComposer = (compact = false) => (
    <form
      onSubmit={(e) => void handleLaunchDelegation(e)}
      className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <GitBranch className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
          <h2 className="text-ui font-medium text-ink">Delegate operational agent swarm</h2>
        </div>
        <span className="text-xs text-ink-2">
          Spawns coordinated scout, operator, and cold verifier workers
        </span>
      </div>

      {!compact && (
        <div className="flex flex-wrap gap-1.5">
          {DELEGATION_PLAYBOOKS.map((pb) => (
            <Button
              key={pb.label}
              type="button"
              variant="outline"
              size="xs"
              onClick={() => {
                setDelegateTitle(pb.label);
                setDelegateScope(pb.scope);
                setDelegateObjective(pb.objective);
              }}
            >
              {pb.label}
            </Button>
          ))}
        </div>
      )}

      <div className="grid min-w-0 gap-2 sm:grid-cols-4">
        <Input
          value={delegateObjective}
          onChange={(e) => setDelegateObjective(e.target.value)}
          aria-label="Delegation objective"
          placeholder="Describe the objective for your agent team to execute across systems…"
          className="min-w-0 sm:col-span-2"
        />
        <select
          aria-label="Delegation scope"
          value={delegateScope}
          onChange={(e) => setDelegateScope(e.target.value)}
          className="h-9 rounded-md border border-hairline bg-surface px-2.5 text-sm text-ink focus-visible:outline-2 focus-visible:outline-ring"
        >
          <option value="company">Company Ops</option>
          <option value="fleet">Fleet Rollout</option>
          <option value="node">Workstation Repair</option>
          <option value="audit">Audit &amp; Governance</option>
        </select>
        <select
          aria-label="Target workstation"
          value={delegateNodeId}
          onChange={(e) => setDelegateNodeId(e.target.value)}
          className="h-9 rounded-md border border-hairline bg-surface px-2.5 text-sm text-ink focus-visible:outline-2 focus-visible:outline-ring"
        >
          <option value="">All hubs &amp; workspaces</option>
          {nodes.map((n) => (
            <option key={n.node_id} value={n.node_id}>
              {n.owner_name || n.node_id} ({n.os})
            </option>
          ))}
        </select>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2">
        <Input
          value={delegateTitle}
          onChange={(e) => setDelegateTitle(e.target.value)}
          aria-label="Swarm title"
          placeholder="Optional run title (auto-summarized if blank)"
          className="min-w-0 flex-1 sm:max-w-sm"
        />
        <Button type="submit" size="sm" loading={delegating} disabled={!delegateObjective.trim()}>
          <Play className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
          Launch Agent Swarm
        </Button>
      </div>
    </form>
  );

  const renderCommandCenter = () => (
    <div className="flex min-w-0 flex-col gap-5">
      {renderDelegationComposer(true)}

      <div className="grid min-w-0 gap-3 sm:grid-cols-2 xl:grid-cols-4">
        <div className="flex flex-col justify-between gap-2 rounded-lg border border-hairline bg-surface p-4 shadow-card">
          <div className="flex items-center justify-between">
            <span className="text-xs font-medium text-ink-2">Delegated Swarms</span>
            <Activity className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
          </div>
          <div className="flex items-end justify-between gap-2">
            <div className="text-2xl font-semibold tabular-nums text-ink">
              <SlidingNumber value={managementSwarms.length} />
            </div>
            <SparkAreaChart
              data={opsThroughputData}
              index="slot"
              categories={["active"]}
              colors={["blue"]}
              className="h-10 w-24"
            />
          </div>
          <span className="text-xs text-ink-2">{activeDelegations.length} currently active</span>
        </div>

        <div className="flex flex-col justify-between gap-2 rounded-lg border border-hairline bg-surface p-4 shadow-card">
          <div className="flex items-center justify-between">
            <span className="text-xs font-medium text-ink-2">Fleet Health</span>
            <Laptop className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
          </div>
          <div className="flex items-center justify-between gap-3">
            <div className="text-2xl font-semibold tabular-nums text-ink">
              <SlidingNumber value={onlineNodes.length} />
              <span className="text-sm font-normal text-ink-2"> / {nodes.length}</span>
            </div>
            <ProgressCircle value={fleetHealthPct} radius={22} strokeWidth={5} variant="success">
              <span className="text-xs font-medium text-ink">{fleetHealthPct}%</span>
            </ProgressCircle>
          </div>
          <Tracker data={fleetTrackerBlocks} className="h-2" />
        </div>

        <div className="flex flex-col justify-between gap-2 rounded-lg border border-hairline bg-surface p-4 shadow-card">
          <div className="flex items-center justify-between">
            <span className="text-xs font-medium text-ink-2">Escalated Tickets</span>
            <Inbox className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
          </div>
          <div className="text-2xl font-semibold tabular-nums text-ink">
            <SlidingNumber value={openTickets.length} />
          </div>
          <div className="flex items-center justify-between gap-2">
            <span className="text-xs text-ink-2">{tickets.length} total on hub</span>
            <Button variant="link" size="xs" onClick={() => onSelectSection?.("tickets")}>
              Open triage
            </Button>
          </div>
        </div>

        <div className="flex flex-col justify-between gap-2 rounded-lg border border-hairline bg-surface p-4 shadow-card">
          <div className="flex items-center justify-between">
            <span className="text-xs font-medium text-ink-2">Security &amp; Promotions</span>
            <ShieldCheck className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
          </div>
          <div className="flex items-center justify-between gap-2">
            <span className="font-mono text-sm font-semibold text-ink">
              {managementSecurity?.hub_fingerprint || "Ed25519 Hub"}
            </span>
            <PhasePill
              phase={managementSecurity?.mgmt_ip_boundary === "allowlist" ? "CIDR" : "Local"}
              tone="active"
            />
          </div>
          <div className="flex items-center justify-between gap-2">
            <span className="text-xs text-ink-2">{pendingPromos.length} pending promotions</span>
            <Button variant="link" size="xs" onClick={() => onSelectSection?.("governance")}>
              Review
            </Button>
          </div>
        </div>
      </div>

      <div className="grid min-w-0 gap-4 lg:grid-cols-2">
        <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
          <div className="flex items-center justify-between gap-2">
            <h2 className="text-ui font-medium text-ink">Recent delegated swarms</h2>
            <Button variant="outline" size="xs" onClick={() => onSelectSection?.("delegations")}>
              View all ({managementSwarms.length})
            </Button>
          </div>
          {managementSwarms.length === 0 ? (
            <p className="rounded-md bg-board px-3 py-5 text-center text-xs text-ink-2">
              No swarms delegated yet. Launch one above to spin up specialist agents.
            </p>
          ) : (
            <ul className="flex flex-col gap-2">
              {managementSwarms.slice(0, 5).map((sw) => (
                <li key={sw.id}>
                  <Button
                    variant="ghost"
                    className="h-auto sm:h-auto w-full justify-between gap-2 rounded-lg border border-hairline bg-board px-3 py-2.5 text-left whitespace-normal hover:bg-track"
                    onClick={() => {
                      void onSelectSwarm?.(sw.id);
                      onSelectSection?.("delegations");
                    }}
                  >
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-sm font-medium text-ink">
                        {scrubUserText(sw.title || sw.id)}
                      </div>
                      <div className="truncate font-mono text-xs text-ink-2">
                        {sw.scope || "ops"} · {sw.worker_count ?? 0} workers
                      </div>
                    </div>
                    <PhasePill
                      phase={sw.status}
                      tone={sw.status === "running" ? "active" : "info"}
                    />
                  </Button>
                </li>
              ))}
            </ul>
          )}
        </div>

        <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
          <div className="flex items-center justify-between gap-2">
            <h2 className="text-ui font-medium text-ink">Urgent employee escalations</h2>
            <Button variant="outline" size="xs" onClick={() => onSelectSection?.("tickets")}>
              Open board ({openTickets.length})
            </Button>
          </div>
          {openTickets.length === 0 ? (
            <p className="rounded-md bg-board px-3 py-5 text-center text-xs text-ink-2">
              No open support tickets waiting on intervention.
            </p>
          ) : (
            <ul className="flex flex-col gap-2">
              {openTickets.slice(0, 5).map((t) => (
                <li
                  key={t.id}
                  className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-hairline bg-board px-3 py-2"
                >
                  <div className="min-w-0 flex-1">
                    <div className="truncate text-sm font-medium text-ink">
                      {scrubUserText(t.title || t.summary || t.id)}
                    </div>
                    <div className="truncate text-xs text-ink-2">
                      {t.person_name || t.person_id || "Employee"} · {t.status}
                    </div>
                  </div>
                  <Button size="xs" onClick={() => void onDelegateTicket(t.id)}>
                    <Play className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                    Solve
                  </Button>
                </li>
              ))}
            </ul>
          )}
        </div>
      </div>
    </div>
  );

  const renderDelegations = () => (
    <div className="flex min-w-0 flex-col gap-5">
      {renderDelegationComposer(false)}

      <div className="grid min-w-0 gap-4 lg:grid-cols-3">
        <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
          <div className="flex items-center justify-between gap-2">
            <h2 className="text-ui font-medium text-ink">All company &amp; hub swarms</h2>
            <Count n={managementSwarms.length} />
          </div>
          {managementSwarms.length === 0 ? (
            <p className="rounded-md bg-board px-3 py-6 text-center text-xs text-ink-2">
              No swarms recorded yet.
            </p>
          ) : (
            <ul className="flex max-h-[520px] flex-col gap-2 overflow-y-auto">
              {managementSwarms.map((sw) => {
                const selected = activeSwarm?.swarm.id === sw.id;
                return (
                  <li key={sw.id}>
                    <Button
                      variant="ghost"
                      className={cn(
                        "h-auto sm:h-auto w-full flex-col items-start gap-1 rounded-lg border p-3 text-left whitespace-normal",
                        selected
                          ? "border-blue bg-blue-soft"
                          : "border-hairline bg-board hover:bg-track"
                      )}
                      onClick={() => void onSelectSwarm?.(sw.id)}
                    >
                      <div className="flex w-full items-center justify-between gap-2">
                        <span className="truncate text-sm font-medium text-ink">
                          {scrubUserText(sw.title || sw.id)}
                        </span>
                        <PhasePill
                          phase={sw.status}
                          tone={sw.status === "running" ? "active" : "info"}
                        />
                      </div>
                      <span className="font-mono text-xs text-ink-2">
                        {sw.id} · {sw.worker_count ?? 0} workers
                      </span>
                    </Button>
                  </li>
                );
              })}
            </ul>
          )}
        </div>

        <div className="relative flex min-w-0 flex-col gap-4 rounded-lg border border-hairline bg-surface p-4 shadow-card lg:col-span-2">
          {activeSwarm?.swarm.status === "running" && <BorderTrail size={80} />}
          {!activeSwarm ? (
            <p className="rounded-md bg-board px-4 py-10 text-center text-sm text-ink-2">
              Select a swarm on the left or delegate a new objective above to inspect workers and live board messages.
            </p>
          ) : (
            <>
              <div className="flex flex-wrap items-start justify-between gap-3 border-b border-hairline pb-3">
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <h2 className="break-words text-ui font-semibold text-ink [overflow-wrap:anywhere]">
                      {scrubUserText(activeSwarm.swarm.title || activeSwarm.swarm.id)}
                    </h2>
                    <PhasePill
                      phase={activeSwarm.swarm.status}
                      tone={activeSwarm.swarm.status === "running" ? "active" : "info"}
                    />
                  </div>
                  {activeSwarm.plan?.goal?.line && (
                    <p className="mt-1 break-words text-xs text-ink-2 [overflow-wrap:anywhere]">
                      {scrubUserText(activeSwarm.plan.goal.line)}
                    </p>
                  )}
                </div>
                {onKillSwarm && activeSwarm.swarm.status !== "killed" && (
                  <ConfirmMorph
                    label="Stop swarm"
                    prompt="Terminate all workers in this swarm?"
                    confirmLabel="Stop swarm"
                    size="xs"
                    onConfirm={() => onKillSwarm(activeSwarm.swarm.id)}
                  />
                )}
              </div>

              {activeSwarm.members.length > 0 && (
                <div className="flex flex-col gap-2">
                  <span className="text-xs font-medium text-ink-2">Assigned specialists</span>
                  <div className="grid min-w-0 gap-2 sm:grid-cols-2">
                    {activeSwarm.members.map((m) => (
                      <div
                        key={m.name}
                        className="flex items-center justify-between gap-2 rounded-md border border-hairline bg-board px-3 py-2"
                      >
                        <div className="min-w-0">
                          <div className="truncate font-mono text-xs font-semibold text-ink">
                            @{m.name}
                          </div>
                          <div className="truncate text-xs text-ink-2">
                            {m.role} · {m.state}
                          </div>
                        </div>
                        {onSwitchWorkerModel && (
                          <select
                            aria-label={`Model for ${m.name}`}
                            value={m.model || "default"}
                            onChange={(e) =>
                              void onSwitchWorkerModel(activeSwarm.swarm.id, m.name, e.target.value)
                            }
                            className="h-7 rounded border border-hairline bg-surface px-1.5 font-mono text-xs text-ink"
                          >
                            {WORKER_MODELS.map((mod) => (
                              <option key={mod} value={mod}>
                                {mod}
                              </option>
                            ))}
                          </select>
                        )}
                      </div>
                    ))}
                  </div>
                </div>
              )}

              <div className="flex flex-col gap-2">
                <span className="text-xs font-medium text-ink-2">
                  Live swarm board ({activeSwarm.board.length})
                </span>
                <ul className="flex max-h-60 flex-col gap-1.5 overflow-y-auto rounded-md border border-hairline bg-canvas p-2.5">
                  {activeSwarm.board.map((msg) => (
                    <li
                      key={msg.seq}
                      className="break-words rounded-md bg-board px-3 py-1.5 text-xs [overflow-wrap:anywhere]"
                    >
                      <span className="font-mono font-semibold text-ink">@{msg.agent}</span>
                      <span className="font-mono text-ink-2"> [{msg.kind}]</span>
                      <span className="text-ink-2">: {scrubUserText(msg.text)}</span>
                    </li>
                  ))}
                </ul>

                {onPostSwarmMessage && (
                  <form onSubmit={(e) => void handleSteeringSubmit(e)} className="flex gap-2">
                    <Input
                      value={boardDraft}
                      onChange={(e) => setBoardDraft(e.target.value)}
                      aria-label="Send steering directive to swarm board"
                      placeholder="Send directive to @operator or @all…"
                      className="min-w-0 flex-1 font-mono text-xs"
                    />
                    <Button type="submit" size="xs" disabled={!boardDraft.trim()}>
                      <Send className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                      Send
                    </Button>
                  </form>
                )}
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );

  const renderTickets = () => (
    <div className="flex min-w-0 flex-col gap-5">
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
                              <span className="truncate font-mono text-xs text-ink-2">{t.id}</span>
                              <Tag k="ops">{t.severity || "normal"}</Tag>
                            </div>
                            <span className="w-full break-words text-sm font-medium text-ink [overflow-wrap:anywhere]">
                              {item.name}
                            </span>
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
          <div
            tabIndex={0}
            role="region"
            aria-label="Support tickets table"
            className="max-h-96 w-full min-w-0 overflow-auto"
          >
            <Table>
              <TableHeader className="sticky top-0 z-10 bg-surface">
                <TableRow>
                  <TableHead className="text-xs text-ink-2">ID</TableHead>
                  <TableHead className="text-xs text-ink-2">Summary</TableHead>
                  <TableHead className="text-xs text-ink-2">Person</TableHead>
                  <TableHead className="text-xs text-ink-2">Status</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {filteredTickets.map((t) => (
                  <TableRow key={t.id}>
                    <TableCell className="font-mono text-xs text-ink-2">{t.id}</TableCell>
                    <TableCell>
                      <Button
                        variant="link"
                        size="sm"
                        className="h-auto sm:h-auto p-0 text-left whitespace-normal"
                        onClick={() => selectTicket(t)}
                      >
                        {scrubUserText(t.title || t.summary || t.id)}
                      </Button>
                    </TableCell>
                    <TableCell className="text-sm text-ink-2">
                      {t.person_name || t.person_id || "—"}
                    </TableCell>
                    <TableCell>
                      <PhasePill
                        phase={t.status}
                        tone={t.status === "resolved" ? "active" : "info"}
                      />
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </div>
        )}
      </div>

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
              {scrubUserText(
                selectedTicket.details || selectedTicket.description || "No additional details attached."
              )}
            </p>

            {solverSwarm && (
              <div className="flex min-w-0 flex-col gap-2 border-t border-hairline pt-3">
                <div className="flex items-center justify-between gap-2">
                  <span className="min-w-0 truncate text-xs font-medium text-ink-2">
                    Solver swarm ({solverSwarm.swarm.id})
                  </span>
                  <PhasePill phase={solverSwarm.swarm.status} tone="info" />
                </div>
                <ul className="flex max-h-44 flex-col gap-1.5 overflow-y-auto">
                  {solverSwarm.board.map((msg) => (
                    <li
                      key={msg.seq}
                      className="break-words rounded-md bg-board px-3 py-1.5 text-xs [overflow-wrap:anywhere]"
                    >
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
    </div>
  );

  const renderFleet = () => (
    <div className="flex min-w-0 flex-col gap-5">
      <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Laptop className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
            <h2 className="text-ui font-medium text-ink">Enrolled employee workstations</h2>
            <Count n={nodes.length} />
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <EnrollEmployeeSheet
              hubFingerprint={managementSecurity?.hub_fingerprint}
              triggerLabel="Add employee workstation"
              triggerVariant="default"
            />
            <Button variant="outline" size="xs" onClick={() => void onLoad()}>
              Refresh fleet
            </Button>
          </div>
        </div>

        {nodes.length === 0 ? (
          <p className="rounded-md bg-board px-3 py-4 text-xs text-ink-2">
            No remote employee nodes paired yet. Use &ldquo;Add employee workstation&rdquo; to mint a pinned installer.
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
                      <PillIndicator
                        variant={online ? "success" : "warning"}
                        pulse={node.remote_active}
                      />
                      <span className="truncate font-mono text-xs">
                        {node.owner_name || node.node_id}
                      </span>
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

      <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
        <div className="flex items-center justify-between gap-2">
          <span className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-2">
            <Monitor className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
            <span>Encrypted remote screen &amp; terminal</span>
          </span>
          {activeNode && (
            <span className="truncate font-mono text-xs text-ink-2">{activeNode.node_id}</span>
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
                className="h-52 w-full rounded-md border border-hairline object-cover"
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
                placeholder="Run bounded diagnostic command on selected node…"
                className="min-w-0 flex-1 font-mono text-xs"
              />
              <Button type="submit" size="xs" disabled={!remoteCommand.trim()}>
                Run
              </Button>
            </form>

            {remoteOutput && (
              <pre className="max-h-48 overflow-auto rounded-md bg-board p-2.5 font-mono text-xs text-ink whitespace-pre-wrap break-words [overflow-wrap:anywhere]">
                {remoteOutput}
              </pre>
            )}
          </>
        ) : (
          <p className="rounded-md bg-board px-3 py-6 text-center text-xs text-ink-2">
            Select an enrolled workstation above to inspect screen state or run diagnostics.
          </p>
        )}
      </div>
    </div>
  );

  const renderGovernance = () => (
    <div className="flex min-w-0 flex-col gap-5">
      <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Lock className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
            <h2 className="text-ui font-medium text-ink">Hub security boundary &amp; separation</h2>
          </div>
          <PhasePill phase="4-layer isolation" tone="active" />
        </div>

        <div className="grid min-w-0 gap-3 sm:grid-cols-2 lg:grid-cols-4">
          <div className="rounded-md bg-board p-3">
            <div className="text-xs text-ink-2">Pinned Hub Ed25519</div>
            <div className="mt-1 font-mono text-xs font-semibold text-ink">
              {managementSecurity?.hub_fingerprint || "Pending"}
            </div>
          </div>
          <div className="rounded-md bg-board p-3">
            <div className="text-xs text-ink-2">Admin IP boundary</div>
            <div className="mt-1 text-xs font-semibold text-ink">
              {managementSecurity?.mgmt_ip_boundary === "allowlist"
                ? `Allowlist (${managementSecurity.allowed_ips.length})`
                : "Loopback only (127.0.0.1 / ::1)"}
            </div>
          </div>
          <div className="rounded-md bg-board p-3">
            <div className="text-xs text-ink-2">LAN host downloads</div>
            <div className="mt-1 text-xs font-semibold text-ink">
              {managementSecurity?.network_host_installers_disabled !== false
                ? "Disabled (403 Forbidden)"
                : "Enabled"}
            </div>
          </div>
          <div className="rounded-md bg-board p-3">
            <div className="text-xs text-ink-2">Audit chain integrity</div>
            <div className="mt-1 text-xs font-semibold text-ink">
              {auditChainVerified ? "Verified SHA-256 chain" : "Check chain"}
            </div>
          </div>
        </div>
      </div>

      <div className="grid min-w-0 gap-4 lg:grid-cols-2">
        <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
          <div className="flex items-center justify-between">
            <span className="text-xs font-medium text-ink-2">
              Company library promotion queue
            </span>
            <Count n={pendingPromos.length} />
          </div>

          {promotions.length === 0 ? (
            <p className="rounded-md bg-board px-3 py-4 text-xs text-ink-2">
              No proposed harness upgrades waiting for review.
            </p>
          ) : (
            <ul className="flex flex-col gap-2">
              {promotions.map((p) => (
                <li
                  key={p.id}
                  className="flex min-w-0 flex-col gap-2 rounded-md border border-hairline bg-board p-3"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="min-w-0 break-words text-sm font-medium text-ink [overflow-wrap:anywhere]">
                      {scrubUserText(p.title)}
                    </span>
                    <Tag k={p.risk_tier === "high" ? "dev" : "mint"}>{p.risk_tier} risk</Tag>
                  </div>
                  <p className="break-words text-xs text-ink-2 [overflow-wrap:anywhere]">
                    {scrubUserText(p.summary)}
                  </p>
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
                    <PhasePill
                      phase={p.status}
                      tone={p.status === "approved" ? "active" : "inactive"}
                    />
                  )}
                </li>
              ))}
            </ul>
          )}
        </div>

        <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
          <div className="flex items-center justify-between">
            <span className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-2">
              <ShieldCheck className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
              <span>Hash-chained audit log</span>
            </span>
            <Count n={auditEntries.length} />
          </div>

          {auditEntries.length === 0 ? (
            <p className="rounded-md bg-board px-3 py-4 text-xs text-ink-2">
              No remote or delegation audit events recorded yet.
            </p>
          ) : (
            <div
              tabIndex={0}
              role="region"
              aria-label="Hash-chained audit table"
              className="max-h-72 w-full min-w-0 overflow-auto"
            >
              <Table>
                <TableHeader className="sticky top-0 z-10 bg-surface">
                  <TableRow>
                    <TableHead className="text-xs text-ink-2">#</TableHead>
                    <TableHead className="text-xs text-ink-2">Action</TableHead>
                    <TableHead className="text-xs text-ink-2">Hash</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {auditEntries.slice(0, 30).map((entry) => (
                    <TableRow key={entry.seq}>
                      <TableCell className="font-mono text-xs text-ink-2 tabular-nums">
                        {entry.seq}
                      </TableCell>
                      <TableCell className="text-xs text-ink">
                        <span className="font-medium">{entry.actor}</span>: {scrubUserText(entry.action)}
                        {entry.detail ? ` — ${scrubUserText(entry.detail)}` : ""}
                      </TableCell>
                      <TableCell className="font-mono text-xs text-ink-2">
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
  );

  return (
    <section
      id="manage-app-view"
      aria-label="Management operations console"
      className="min-h-0 w-full min-w-0 max-w-full flex-1 overflow-y-auto overflow-x-hidden bg-canvas px-3 py-4 sm:px-5 sm:py-5"
      data-answers="3"
    >
      <div className="mx-auto flex w-full min-w-0 max-w-[1340px] flex-col gap-5">
        {section === "command" && renderCommandCenter()}
        {section === "delegations" && renderDelegations()}
        {section === "tickets" && renderTickets()}
        {section === "fleet" && renderFleet()}
        {section === "governance" && renderGovernance()}
      </div>
    </section>
  );
}
