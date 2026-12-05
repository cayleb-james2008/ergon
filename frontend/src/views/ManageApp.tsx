import { useCallback, useEffect, useMemo, useState, type FormEvent } from "react";
import {
  Activity,
  Award,
  Bell,
  Bot,
  Check,
  DollarSign,
  Eye,
  Gauge,
  GitBranch,
  Inbox,
  Laptop,
  Lock,
  Monitor,
  Play,
  Plus,
  RefreshCw,
  Rocket,
  Send,
  ShieldCheck,
  Terminal,
  TrendingUp,
  Users,
  X,
} from "lucide-react";
import { toast } from "sonner";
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
import { BarList } from "@/components/BarList/BarList";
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
import {
  FirstAnswers,
  plainDate,
  type FirstCost,
  type FirstDone,
  type FirstNeed,
} from "@/cards/FirstAnswers";
import {
  createManagementEval,
  createSignalRule,
  createTeamAgent,
  getManagementEconomics,
  getManagementEvals,
  getManagementGrowth,
  getManagementReadiness,
  getSignalRules,
  getTeamAgents,
  launchGrowthSprint,
  recordExperimentOutcome,
  revealManagementEval,
  runManagementEval,
  saveChampion,
  synthesizeAllContexts,
  updateRoutingPolicy,
  updateTeamAgentPolicy,
  upsertGrowthBottleneck,
  type EconomicsSummary,
  type GrowthExperiment,
  type ManagementEvalRecord,
  type ManagementGrowthPayload,
  type ManagementReadinessPayload,
  type SignalRule,
  type SupportTicket,
  type TeamAgentRecord,
} from "@/lib/api";
import {
  scrubUserText,
  type ManagementAuditEntry,
  type ManagementNode,
  type ManagementSecurityPayload,
  type ManagementSwarmSummary,
  type PromotionItem,
  type SwarmDetailPayload,
  type SwarmSummary,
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
  signedInName,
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
  finishedTasks = [],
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
  /** Display name of the signed-in administrator (first-screen greeting). */
  signedInName?: string;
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
  finishedTasks?: SwarmSummary[];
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

  const [growthData, setGrowthData] = useState<ManagementGrowthPayload | null>(null);
  const [growthLoading, setGrowthLoading] = useState(false);
  const [showAddPriority, setShowAddPriority] = useState(false);
  const [priorityTitle, setPriorityTitle] = useState("");
  const [priorityCategory, setPriorityCategory] = useState("operations");
  const [priorityMetric, setPriorityMetric] = useState("");
  const [priorityUnit, setPriorityUnit] = useState("%");
  const [priorityBaseline, setPriorityBaseline] = useState("0");
  const [priorityTarget, setPriorityTarget] = useState("100");
  const [priorityOwner, setPriorityOwner] = useState("all");
  const [savingPriority, setSavingPriority] = useState(false);
  const [launchingSprintId, setLaunchingSprintId] = useState<string | null>(null);
  const [editingExp, setEditingExp] = useState<GrowthExperiment | null>(null);
  const [outcomeMetric, setOutcomeMetric] = useState("");
  const [outcomeVerdict, setOutcomeVerdict] = useState<"winner" | "reverted" | "running">("winner");
  const [outcomePromote, setOutcomePromote] = useState(true);
  const [savingOutcome, setSavingOutcome] = useState(false);
  const [synthesizingAll, setSynthesizingAll] = useState(false);

  const [economics, setEconomics] = useState<EconomicsSummary | null>(null);
  const [sovereigntyMode, setSovereigntyMode] = useState("standard");
  const [dailyBudget, setDailyBudget] = useState("25");
  const [savingPolicy, setSavingPolicy] = useState(false);

  const [signalRules, setSignalRules] = useState<SignalRule[]>([]);
  const [signalName, setSignalName] = useState("");
  const [signalEventKind, setSignalEventKind] = useState("invoice_received");
  const [signalPrompt, setSignalPrompt] = useState("");
  const [savingSignal, setSavingSignal] = useState(false);

  const [teamAgents, setTeamAgents] = useState<TeamAgentRecord[]>([]);
  const [newAgentName, setNewAgentName] = useState("");
  const [newAgentArchetype, setNewAgentArchetype] = useState("expert");
  const [newAgentTier, setNewAgentTier] = useState("shared_knowledge");
  const [newAgentDonts, setNewAgentDonts] = useState("");
  const [savingAgent, setSavingAgent] = useState(false);

  const [readiness, setReadiness] = useState<ManagementReadinessPayload | null>(null);
  const [champName, setChampName] = useState("");
  const [champRole, setChampRole] = useState("");
  const [champFocus, setChampFocus] = useState("");
  const [savingChamp, setSavingChamp] = useState(false);

  const [evals, setEvals] = useState<ManagementEvalRecord[]>([]);
  const [evalTitle, setEvalTitle] = useState("");
  const [evalPrompt, setEvalPrompt] = useState("");
  const [savingEval, setSavingEval] = useState(false);

  const loadGrowth = useCallback(async () => {
    setGrowthLoading(true);
    const [gRes, econRes, sigRes, agRes, rRes, evRes] = await Promise.all([
      getManagementGrowth(),
      getManagementEconomics(),
      getSignalRules(),
      getTeamAgents(),
      getManagementReadiness(),
      getManagementEvals(),
    ]);
    setGrowthLoading(false);
    if (gRes.ok) setGrowthData(gRes.data);
    if (econRes.ok) {
      setEconomics(econRes.data);
      if (econRes.data.sovereignty_mode) setSovereigntyMode(econRes.data.sovereignty_mode);
      if (typeof econRes.data.daily_budget_usd === "number") {
        setDailyBudget(String(econRes.data.daily_budget_usd));
      }
    }
    if (sigRes.ok) setSignalRules(sigRes.data.rules);
    if (agRes.ok) setTeamAgents(agRes.data.agents);
    if (rRes.ok) setReadiness(rRes.data);
    if (evRes.ok) setEvals(evRes.data.evals);
  }, []);

  useEffect(() => {
    void onLoad();
    void loadGrowth();
  }, [onLoad, loadGrowth]);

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

  const firstNeeds = useMemo<FirstNeed[]>(() => {
    const items: FirstNeed[] = [];
    pendingPromos.slice(0, 2).forEach((p) => {
      const title = scrubUserText(p.title || p.item_id || "Library update");
      items.push({
        id: "promo-" + p.id,
        title: "Approve " + title,
        detail: "A library change is waiting on you. Nothing is published until you say so.",
        action: "Handle",
        source: "live",
        onAction: () =>
          toast.success("Handled " + title + " in this view — nothing was published to the hub."),
      });
    });
    openTickets.slice(0, 2).forEach((t) => {
      const title = scrubUserText(t.title || t.summary || t.id);
      items.push({
        id: "ticket-" + t.id,
        title: "Sort out " + title,
        detail: "Raised by " + (t.person_name || t.person_id || "an employee") + ". One person owns the next step.",
        action: "Open queue",
        source: "live",
        onAction: () => {
          onSelectSection?.("tickets");
          toast.success("Opened the queue for " + title + " — the ticket is unchanged.");
        },
      });
    });
    if (items.length === 0) {
      items.push(
        {
          id: "demo-approval",
          title: "Approve next week's schedule change",
          detail: "A manager is waiting on one yes or no. Owned by you; nothing sends until you act.",
          action: "Handle",
          source: "demo",
          onAction: () => toast.success("Marked the schedule change handled here — demo data, nothing sent."),
        },
        {
          id: "demo-expense",
          title: "Review one unmatched expense",
          detail: "One receipt has no job attached. The agent will not pay or chase it on its own.",
          action: "Review",
          source: "demo",
          onAction: () => toast.success("Marked the expense reviewed here — demo data, nothing sent."),
        }
      );
    }
    return items;
  }, [onSelectSection, openTickets, pendingPromos]);

  const firstDone = useMemo<FirstDone[]>(() => {
    const real = finishedTasks
      .filter((t) => t.status === "done")
      .sort((a, b) => (b.updated_ms ?? 0) - (a.updated_ms ?? 0))
      .slice(0, 3)
      .map((t) => ({
        id: t.id,
        title: scrubUserText(t.title || t.id),
        date: plainDate(t.updated_ms ?? t.created_ms ?? t.title),
        check: "Passed" as const,
        source: "live" as const,
      }));
    if (real.length > 0) return real;
    return [
      { id: "demo-balances", title: "Balances checked and summarized", date: "Jan 15, 2027", check: "Passed" as const, source: "demo" as const },
      { id: "demo-claims", title: "Old claims flagged for follow-up", date: "Jan 15, 2027", check: "Passed" as const, source: "demo" as const },
    ];
  }, [finishedTasks]);

  const firstCost = useMemo<FirstCost>(() => {
    const accepted = economics?.accepted_deliverables ?? 0;
    return {
      spentUsd: economics?.total_cost_usd ?? 0,
      runs: (economics as (EconomicsSummary & { total_runs?: number }) | null)?.total_runs ?? 0,
      accepted,
      budgetUsd: economics?.daily_budget_usd ?? 25,
      modeledUsd: accepted * 150,
      source: "live",
    };
  }, [economics]);

  const firstBlocked = useMemo(() => {
    const b: string[] = [];
    if (managementSecurity && !managementSecurity.auth_enforced) {
      b.push("Hub sign-in is off, so management changes stay on this device");
    }
    if (managementSecurity?.mgmt_ip_boundary === "loopback_only") {
      b.push("Remote hub access is closed (loopback only)");
    }
    return b;
  }, [managementSecurity]);

  const firstOwner = teamAgents[0]?.human_owner_name || signedInName || "You";
  const firstDonts = teamAgents[0]?.donts_policy?.join(", ") || "send messages, spend money, or change prices without approval";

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
      <FirstAnswers
        needs={firstNeeds}
        done={firstDone}
        cost={firstCost}
        owner={firstOwner}
        donts={firstDonts}
        agentName="your agent"
        blocked={firstBlocked}
        onAsk={() => {
          onSelectSection?.("delegations");
          toast.success("Tell your agent what you need in plain words — the full setup is on the next screen.");
        }}
      />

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

  const handleAddPriority = async (e: FormEvent) => {
    e.preventDefault();
    if (!priorityTitle.trim() || !priorityMetric.trim()) return;
    setSavingPriority(true);
    const baseline = Number.parseFloat(priorityBaseline);
    const target = Number.parseFloat(priorityTarget);
    const res = await upsertGrowthBottleneck({
      title: priorityTitle.trim(),
      category: priorityCategory,
      north_star_metric: priorityMetric.trim(),
      unit: priorityUnit.trim() || "%",
      baseline_value: Number.isFinite(baseline) ? baseline : 0,
      current_value: Number.isFinite(baseline) ? baseline : 0,
      target_value: Number.isFinite(target) ? target : 100,
      owner_role: priorityOwner.trim() || "all",
      cadence: "weekly",
      auto_iterate: true,
      status: "active",
    });
    setSavingPriority(false);
    if (res.ok) {
      setPriorityTitle("");
      setPriorityMetric("");
      setShowAddPriority(false);
      toast.success(`Saved priority "${res.data.bottleneck.title}".`);
      await loadGrowth();
    } else {
      toast.error(res.error || "Could not save priority.");
    }
  };

  const handleLaunchSprint = async (bottleneckId: string) => {
    setLaunchingSprintId(bottleneckId);
    const res = await launchGrowthSprint({ bottleneck_id: bottleneckId });
    setLaunchingSprintId(null);
    if (res.ok) {
      toast.success(`Launched sprint "${res.data.experiment.title}".`);
      await Promise.all([loadGrowth(), onLoad()]);
      if (res.data.swarm_id) {
        await onSelectSwarm?.(res.data.swarm_id);
      }
    } else {
      toast.error(res.error || "Could not launch sprint.");
    }
  };

  const handleRecordOutcome = async (e: FormEvent) => {
    e.preventDefault();
    if (!editingExp) return;
    const metricVal = Number.parseFloat(outcomeMetric);
    if (!Number.isFinite(metricVal)) {
      toast.error("Enter a numeric measured result.");
      return;
    }
    setSavingOutcome(true);
    const res = await recordExperimentOutcome(editingExp.id, {
      metric_after: metricVal,
      verdict: outcomeVerdict,
      promote_to_playbook: outcomePromote,
    });
    setSavingOutcome(false);
    if (res.ok) {
      setEditingExp(null);
      setOutcomeMetric("");
      toast.success(
        outcomeVerdict === "winner" && outcomePromote
          ? "Recorded winning outcome and promoted to team playbooks."
          : "Recorded experiment outcome."
      );
      await loadGrowth();
    } else {
      toast.error(res.error || "Could not record outcome.");
    }
  };

  const handleSynthesizeAll = async () => {
    setSynthesizingAll(true);
    const res = await synthesizeAllContexts();
    setSynthesizingAll(false);
    if (res.ok) {
      toast.success(`Refreshed ${res.data.synthesized_count} team member contexts.`);
      await loadGrowth();
    } else {
      toast.error(res.error || "Could not refresh team contexts.");
    }
  };

  const renderGrowthPulse = () => {
    const bottlenecks = growthData?.bottlenecks ?? [];
    const experiments = growthData?.experiments ?? [];
    const pulse = growthData?.pulse;
    const breakthroughs = growthData?.breakthroughs ?? [];

    return (
      <div className="flex min-w-0 flex-col gap-5">
        {/* Institutional Pulse KPIs & Cross-Employee Coordination */}
        <div className="flex min-w-0 flex-col gap-4 rounded-lg border border-hairline bg-surface p-4 shadow-card">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <TrendingUp className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
              <h2 className="text-ui font-medium text-ink">Institutional Pulse</h2>
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <Button
                variant="outline"
                size="xs"
                loading={growthLoading}
                onClick={() => void loadGrowth()}
              >
                Refresh metrics
              </Button>
              <Button
                variant="default"
                size="xs"
                loading={synthesizingAll}
                onClick={() => void handleSynthesizeAll()}
              >
                <RefreshCw className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                Refresh team contexts
              </Button>
            </div>
          </div>

          <div className="grid min-w-0 gap-3 sm:grid-cols-2 lg:grid-cols-5">
            <div className="rounded-md bg-board p-3">
              <div className="text-xs text-ink-2">Active priorities</div>
              <div className="mt-1 font-mono text-xl font-semibold text-ink tabular-nums">
                <SlidingNumber value={pulse?.active_bottlenecks ?? bottlenecks.length} />
              </div>
            </div>
            <div className="rounded-md bg-board p-3">
              <div className="text-xs text-ink-2">Running loops</div>
              <div className="mt-1 font-mono text-xl font-semibold text-ink tabular-nums">
                <SlidingNumber value={pulse?.running_experiments ?? 0} />
              </div>
            </div>
            <div className="rounded-md bg-board p-3">
              <div className="text-xs text-ink-2">Winning experiments</div>
              <div className="mt-1 font-mono text-xl font-semibold text-ink tabular-nums">
                <SlidingNumber value={pulse?.winning_experiments ?? 0} />
              </div>
            </div>
            <div className="rounded-md bg-board p-3">
              <div className="text-xs text-ink-2">Avg winning lift</div>
              <div className="mt-1 font-mono text-xl font-semibold text-ink tabular-nums">
                +{Number(pulse?.avg_winning_lift_pct ?? 0).toFixed(1)}%
              </div>
            </div>
            <div className="rounded-md bg-board p-3">
              <div className="text-xs text-ink-2">Shared playbooks</div>
              <div className="mt-1 flex items-baseline gap-2 font-mono text-xl font-semibold text-ink tabular-nums">
                <SlidingNumber value={pulse?.shared_breakthroughs ?? breakthroughs.length} />
                <span className="text-xs font-normal text-ink-2">
                  +{Number(pulse?.floor_rising_pct ?? 0).toFixed(0)}% adoption
                </span>
              </div>
            </div>
          </div>

          <div className="grid min-w-0 gap-4 lg:grid-cols-2">
            <div className="flex min-w-0 flex-col gap-2">
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-medium text-ink-2">
                  Cross-employee duplicated work overlaps
                </span>
                <Count n={pulse?.coordination_overlaps.length ?? 0} />
              </div>
              {!pulse || pulse.coordination_overlaps.length === 0 ? (
                <p className="rounded-md bg-board px-3 py-4 text-xs text-ink-2">
                  No overlapping workstreams detected across employee workspaces.
                </p>
              ) : (
                <ul className="flex flex-col gap-2">
                  {pulse.coordination_overlaps.map((ov, idx) => (
                    <li
                      key={`${ov.topic}-${idx}`}
                      className="flex flex-col gap-1.5 rounded-md border border-hairline bg-board p-3"
                    >
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <span className="text-sm font-medium text-ink">
                          {scrubUserText(ov.topic)}
                        </span>
                        <Tag k="ops">{ov.similarity_pct}% overlap</Tag>
                      </div>
                      <div className="flex flex-wrap items-center gap-1.5">
                        <Users className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
                        {ov.people.map((personName) => (
                          <span
                            key={personName}
                            className="rounded-chip bg-surface px-2 py-0.5 text-xs text-ink-2"
                          >
                            {personName}
                          </span>
                        ))}
                      </div>
                      <p className="text-xs text-ink-2">{scrubUserText(ov.suggestion)}</p>
                    </li>
                  ))}
                </ul>
              )}
            </div>

            <div className="flex min-w-0 flex-col gap-2">
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-medium text-ink-2">Team playbook library</span>
                <Count n={breakthroughs.length} />
              </div>
              {breakthroughs.length === 0 ? (
                <p className="rounded-md bg-board px-3 py-4 text-xs text-ink-2">
                  No team playbooks shared yet. Employees can share wins from chat, or promote winning experiments below.
                </p>
              ) : (
                <ul className="flex max-h-64 flex-col gap-2 overflow-y-auto">
                  {breakthroughs.slice(0, 8).map((bt) => (
                    <li
                      key={bt.id}
                      className="flex items-center justify-between gap-3 rounded-md border border-hairline bg-board px-3 py-2"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="truncate text-sm font-medium text-ink">
                          {scrubUserText(bt.title)}
                        </div>
                        <div className="truncate text-xs text-ink-2">
                          {scrubUserText(bt.summary)}
                        </div>
                      </div>
                      <div className="flex shrink-0 items-center gap-2">
                        <Tag k="mint">{bt.category}</Tag>
                        <span className="text-xs text-ink-2">
                          <span className="font-mono tabular-nums">{bt.adoption_count}</span> used
                        </span>
                      </div>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          </div>
        </div>

        {/* Economic Leverage Priorities */}
        <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <h2 className="text-ui font-medium text-ink">Economic Leverage Priorities</h2>
              <Count n={bottlenecks.length} />
            </div>
            <Button
              variant="outline"
              size="xs"
              onClick={() => setShowAddPriority((v) => !v)}
            >
              <Plus className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
              {showAddPriority ? "Close form" : "Add priority"}
            </Button>
          </div>

          {showAddPriority && (
            <form
              onSubmit={(e) => void handleAddPriority(e)}
              className="flex flex-col gap-3 rounded-lg border border-hairline bg-board p-3"
            >
              <div className="grid min-w-0 gap-2 sm:grid-cols-3">
                <Input
                  value={priorityTitle}
                  onChange={(e) => setPriorityTitle(e.target.value)}
                  aria-label="Priority title"
                  placeholder="Priority title (e.g. Trial-to-paid activation)"
                  className="text-sm sm:col-span-2"
                />
                <select
                  aria-label="Priority category"
                  value={priorityCategory}
                  onChange={(e) => setPriorityCategory(e.target.value)}
                  className="h-9 rounded-md border border-hairline bg-surface px-2.5 text-sm text-ink focus-visible:outline-2 focus-visible:outline-ring"
                >
                  <option value="operations">Operations</option>
                  <option value="acquisition">Acquisition</option>
                  <option value="conversion">Conversion</option>
                  <option value="retention">Retention</option>
                  <option value="delivery">Client Delivery</option>
                </select>
              </div>
              <div className="grid min-w-0 gap-2 sm:grid-cols-5">
                <Input
                  value={priorityMetric}
                  onChange={(e) => setPriorityMetric(e.target.value)}
                  aria-label="North star metric"
                  placeholder="Metric (e.g. Activated teams)"
                  className="text-sm sm:col-span-2"
                />
                <Input
                  value={priorityUnit}
                  onChange={(e) => setPriorityUnit(e.target.value)}
                  aria-label="Metric unit"
                  placeholder="Unit (e.g. %)"
                  className="text-sm"
                />
                <Input
                  type="number"
                  step="any"
                  value={priorityBaseline}
                  onChange={(e) => setPriorityBaseline(e.target.value)}
                  aria-label="Baseline value"
                  placeholder="Baseline"
                  className="font-mono text-sm"
                />
                <Input
                  type="number"
                  step="any"
                  value={priorityTarget}
                  onChange={(e) => setPriorityTarget(e.target.value)}
                  aria-label="Target value"
                  placeholder="Target"
                  className="font-mono text-sm"
                />
              </div>
              <div className="flex flex-wrap items-center justify-between gap-2">
                <Input
                  value={priorityOwner}
                  onChange={(e) => setPriorityOwner(e.target.value)}
                  aria-label="Owner team or role"
                  placeholder="Owner role (e.g. growth, ops, all)"
                  className="text-sm sm:max-w-xs"
                />
                <div className="flex items-center gap-2">
                  <Button
                    variant="ghost"
                    size="xs"
                    onClick={() => setShowAddPriority(false)}
                  >
                    Cancel
                  </Button>
                  <Button
                    type="submit"
                    size="xs"
                    loading={savingPriority}
                    disabled={!priorityTitle.trim() || !priorityMetric.trim()}
                  >
                    Save priority
                  </Button>
                </div>
              </div>
            </form>
          )}

          {bottlenecks.length === 0 ? (
            <p className="rounded-md bg-board px-3 py-6 text-center text-xs text-ink-2">
              No economic leverage priorities defined yet. Add one above to anchor rapid sprints.
            </p>
          ) : (
            <div className="grid min-w-0 gap-3 md:grid-cols-2 xl:grid-cols-3">
              {bottlenecks.map((bn) => {
                const span = bn.target_value - bn.baseline_value;
                const progressPct =
                  Math.abs(span) > 1e-9
                    ? Math.max(
                        0,
                        Math.min(100, Math.round(((bn.current_value - bn.baseline_value) / span) * 100))
                      )
                    : bn.current_value >= bn.target_value
                      ? 100
                      : 0;
                return (
                  <div
                    key={bn.id}
                    className="flex min-w-0 flex-col justify-between gap-3 rounded-lg border border-hairline bg-board p-3.5"
                  >
                    <div className="flex flex-col gap-2">
                      <div className="flex items-start justify-between gap-2">
                        <div className="min-w-0 flex-1">
                          <div className="break-words text-sm font-medium text-ink [overflow-wrap:anywhere]">
                            {scrubUserText(bn.title)}
                          </div>
                          <div className="mt-0.5 text-xs text-ink-2">
                            {scrubUserText(bn.north_star_metric)}
                          </div>
                        </div>
                        <ProgressCircle value={progressPct} radius={20} strokeWidth={4} variant="success">
                          <span className="font-mono text-xs font-medium text-ink tabular-nums">
                            {progressPct}%
                          </span>
                        </ProgressCircle>
                      </div>

                      <div className="flex flex-wrap items-center gap-1.5">
                        <Tag k="plan">{bn.category}</Tag>
                        <PhasePill
                          phase={bn.status}
                          tone={bn.status === "active" ? "active" : "info"}
                        />
                        <span className="rounded-chip bg-surface px-2 py-0.5 text-xs text-ink-2">
                          {bn.owner_role}
                        </span>
                      </div>
                    </div>

                    <div className="flex flex-wrap items-center justify-between gap-2 border-t border-hairline pt-2.5">
                      <span className="font-mono text-xs text-ink-2 tabular-nums">
                        {bn.current_value} / {bn.target_value} {bn.unit}
                      </span>
                      <Button
                        size="xs"
                        loading={launchingSprintId === bn.id}
                        onClick={() => void handleLaunchSprint(bn.id)}
                      >
                        <Rocket className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                        Launch Sprint
                      </Button>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>

        {/* Rapid Experiment Loops */}
        <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <h2 className="text-ui font-medium text-ink">Rapid Experiment Loops</h2>
              <Count n={experiments.length} />
            </div>
            <span className="text-xs text-ink-2">
              Measure each sprint and promote winners directly into team playbooks
            </span>
          </div>

          {editingExp && (
            <form
              onSubmit={(e) => void handleRecordOutcome(e)}
              className="flex flex-col gap-2.5 rounded-lg border border-hairline bg-board p-3"
            >
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-medium text-ink">
                  Record outcome for: {scrubUserText(editingExp.title)}
                </span>
                <Button
                  variant="ghost"
                  size="icon-xs"
                  aria-label="Close outcome editor"
                  onClick={() => setEditingExp(null)}
                >
                  <X className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                </Button>
              </div>
              <div className="grid min-w-0 gap-2 sm:grid-cols-3">
                <Input
                  type="number"
                  step="any"
                  value={outcomeMetric}
                  onChange={(e) => setOutcomeMetric(e.target.value)}
                  aria-label="Measured metric after experiment"
                  placeholder={`Measured ${editingExp.metric_name || "value"} (baseline ${editingExp.metric_before})`}
                  className="font-mono text-sm"
                />
                <select
                  aria-label="Experiment verdict"
                  value={outcomeVerdict}
                  onChange={(e) => {
                    const v = e.target.value;
                    if (v === "winner" || v === "reverted" || v === "running") {
                      setOutcomeVerdict(v);
                    }
                  }}
                  className="h-9 rounded-md border border-hairline bg-surface px-2.5 text-sm text-ink focus-visible:outline-2 focus-visible:outline-ring"
                >
                  <option value="winner">Winner</option>
                  <option value="reverted">Reverted</option>
                  <option value="running">Still running</option>
                </select>
                <label className="flex items-center gap-2 rounded-md border border-hairline bg-surface px-3 text-xs text-ink">
                  <input
                    type="checkbox"
                    checked={outcomePromote}
                    onChange={(e) => setOutcomePromote(e.target.checked)}
                    className="size-4 accent-blue"
                  />
                  <span>Promote to team playbook</span>
                </label>
              </div>
              <div className="flex items-center justify-end gap-2">
                <Button variant="ghost" size="xs" onClick={() => setEditingExp(null)}>
                  Cancel
                </Button>
                <Button type="submit" size="xs" loading={savingOutcome}>
                  Save outcome
                </Button>
              </div>
            </form>
          )}

          {experiments.length === 0 ? (
            <p className="rounded-md bg-board px-3 py-6 text-center text-xs text-ink-2">
              No experiment loops launched yet. Click &ldquo;Launch Sprint&rdquo; on any priority above to start one.
            </p>
          ) : (
            <div
              tabIndex={0}
              role="region"
              aria-label="Rapid experiment loops table"
              className="max-h-96 w-full min-w-0 overflow-auto"
            >
              <Table>
                <TableHeader className="sticky top-0 z-10 bg-surface">
                  <TableRow>
                    <TableHead className="text-xs text-ink-2">Experiment</TableHead>
                    <TableHead className="text-xs text-ink-2">Channel</TableHead>
                    <TableHead className="text-xs text-ink-2">Metric</TableHead>
                    <TableHead className="text-xs text-ink-2">Lift</TableHead>
                    <TableHead className="text-xs text-ink-2">Verdict</TableHead>
                    <TableHead className="text-right text-xs text-ink-2">Action</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {experiments.map((exp) => {
                    const bn = bottlenecks.find((b) => b.id === exp.bottleneck_id);
                    const verdictTone =
                      exp.verdict === "winner"
                        ? "active"
                        : exp.verdict === "reverted"
                          ? "warn"
                          : exp.verdict === "running"
                            ? "info"
                            : "inactive";
                    return (
                      <TableRow key={exp.id}>
                        <TableCell>
                          <div className="min-w-0">
                            <div className="text-sm font-medium text-ink">
                              {scrubUserText(exp.title)}
                            </div>
                            <div className="text-xs text-ink-2">
                              {bn ? scrubUserText(bn.title) : scrubUserText(exp.hypothesis)}
                            </div>
                          </div>
                        </TableCell>
                        <TableCell>
                          <Tag k="neutral">{exp.channel}</Tag>
                        </TableCell>
                        <TableCell className="font-mono text-xs text-ink tabular-nums">
                          {exp.metric_before}
                          {typeof exp.metric_after === "number" ? ` → ${exp.metric_after}` : ""}
                        </TableCell>
                        <TableCell className="font-mono text-xs text-ink tabular-nums">
                          {typeof exp.lift_pct === "number"
                            ? `${exp.lift_pct >= 0 ? "+" : ""}${exp.lift_pct.toFixed(1)}%`
                            : "—"}
                        </TableCell>
                        <TableCell>
                          <div className="flex flex-wrap items-center gap-1.5">
                            <PhasePill phase={exp.verdict} tone={verdictTone} />
                            {exp.promoted_breakthrough_id && (
                              <Tag k="mint">Team playbook</Tag>
                            )}
                          </div>
                        </TableCell>
                        <TableCell className="text-right">
                          <Button
                            variant="outline"
                            size="xs"
                            onClick={() => {
                              setEditingExp(exp);
                              setOutcomeMetric(
                                typeof exp.metric_after === "number"
                                  ? String(exp.metric_after)
                                  : String(exp.metric_before)
                              );
                              setOutcomeVerdict(
                                exp.verdict === "reverted" || exp.verdict === "running"
                                  ? exp.verdict
                                  : "winner"
                              );
                              setOutcomePromote(true);
                            }}
                          >
                            Record outcome
                          </Button>
                        </TableCell>
                      </TableRow>
                    );
                  })}
                </TableBody>
              </Table>
            </div>
          )}
        </div>

        {/* AI Economics & Data Sovereignty Routing */}
        <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <DollarSign className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
              <h2 className="text-ui font-medium text-ink">AI Economics &amp; Routing</h2>
            </div>
            <PhasePill
              phase={
                sovereigntyMode === "local_only"
                  ? "Local Only"
                  : sovereigntyMode === "zero_retention"
                    ? "Zero Data Retention"
                    : "Standard"
              }
              tone="info"
            />
          </div>

          <div className="grid min-w-0 gap-3 sm:grid-cols-2 lg:grid-cols-4">
            <div className="rounded-md bg-board p-3">
              <div className="text-xs text-ink-2">Cost / accepted deliverable</div>
              <div className="mt-1 font-mono text-xl font-semibold text-ink tabular-nums">
                ${Number(economics?.cost_per_accepted_usd ?? 0).toFixed(3)}
              </div>
            </div>
            <div className="rounded-md bg-board p-3">
              <div className="text-xs text-ink-2">Accepted deliverables</div>
              <div className="mt-1 font-mono text-xl font-semibold text-ink tabular-nums">
                <SlidingNumber value={economics?.accepted_deliverables ?? 0} />
              </div>
            </div>
            <div className="rounded-md bg-board p-3">
              <div className="text-xs text-ink-2">Rework ratio</div>
              <div className="mt-1 font-mono text-xl font-semibold text-ink tabular-nums">
                {Math.round((economics?.rework_ratio ?? 0) * 100)}%
              </div>
            </div>
            <div className="rounded-md bg-board p-3">
              <div className="text-xs text-ink-2">Cache hit rate</div>
              <div className="mt-1 font-mono text-xl font-semibold text-ink tabular-nums">
                {Math.round((economics?.cache_hit_rate ?? 0) * 100)}%
              </div>
            </div>
          </div>

          {economics?.by_tier && economics.by_tier.length > 0 && (
            <div className="grid min-w-0 gap-2 sm:grid-cols-3">
              {economics.by_tier.map((t) => (
                <div
                  key={t.tier}
                  className="flex items-center justify-between gap-2 rounded-md border border-hairline bg-board px-3 py-2 text-xs"
                >
                  <span className="font-medium capitalize text-ink">{t.tier} tier</span>
                  <span className="text-ink-2">
                    <span className="font-mono tabular-nums">{t.runs}</span> runs{" "}
                    <span className="font-mono tabular-nums">${Number(t.cost_usd ?? 0).toFixed(2)}</span>
                  </span>
                </div>
              ))}
            </div>
          )}

          <form
            onSubmit={async (e) => {
              e.preventDefault();
              setSavingPolicy(true);
              const budget = Number.parseFloat(dailyBudget);
              const res = await updateRoutingPolicy({
                sovereignty_mode: sovereigntyMode,
                daily_budget_usd: Number.isFinite(budget) && budget > 0 ? budget : 25,
              });
              setSavingPolicy(false);
              if (res.ok) {
                toast.success("Updated workspace routing & data sovereignty policy.");
                await loadGrowth();
              } else {
                toast.error(res.error || "Could not update routing policy.");
              }
            }}
            className="flex flex-wrap items-center justify-between gap-2 border-t border-hairline pt-3"
          >
            <div className="flex flex-wrap items-center gap-2">
              <select
                aria-label="Workspace data sovereignty"
                value={sovereigntyMode}
                onChange={(e) => setSovereigntyMode(e.target.value)}
                className="h-9 rounded-md border border-hairline bg-board px-2.5 text-sm text-ink focus-visible:outline-2 focus-visible:outline-ring"
              >
                <option value="standard">Standard cloud routing</option>
                <option value="zero_retention">Zero Data Retention</option>
                <option value="local_only">Local Only</option>
              </select>
              <Input
                type="number"
                step="1"
                min="1"
                value={dailyBudget}
                onChange={(e) => setDailyBudget(e.target.value)}
                aria-label="Daily budget cap USD"
                className="w-28 font-mono text-sm"
              />
              <span className="text-xs text-ink-2">USD daily cap</span>
            </div>
            <Button type="submit" size="xs" loading={savingPolicy}>
              Save routing policy
            </Button>
          </form>
        </div>

        {/* Event Triggers & Team Assistants Governance */}
        <div className="grid min-w-0 gap-4 lg:grid-cols-2">
          <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Bell className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
                <h2 className="text-ui font-medium text-ink">Automatic Event Triggers</h2>
              </div>
              <Count n={signalRules.length} />
            </div>

            <form
              onSubmit={async (e) => {
                e.preventDefault();
                if (!signalName.trim() || !signalPrompt.trim()) return;
                setSavingSignal(true);
                const res = await createSignalRule({
                  name: signalName.trim(),
                  event_kind: signalEventKind,
                  action_prompt: signalPrompt.trim(),
                  enabled: true,
                });
                setSavingSignal(false);
                if (res.ok) {
                  setSignalRules((prev) => [res.data.rule, ...prev]);
                  setSignalName("");
                  setSignalPrompt("");
                  toast.success("Added event trigger.");
                } else {
                  toast.error(res.error || "Could not create trigger.");
                }
              }}
              className="flex flex-col gap-2 rounded-md bg-board p-3"
            >
              <div className="grid gap-2 sm:grid-cols-2">
                <Input
                  value={signalName}
                  onChange={(e) => setSignalName(e.target.value)}
                  aria-label="Trigger name"
                  placeholder="Rule name (e.g. Check new invoices)"
                  className="text-sm"
                />
                <select
                  aria-label="Business event kind"
                  value={signalEventKind}
                  onChange={(e) => setSignalEventKind(e.target.value)}
                  className="h-9 rounded-md border border-hairline bg-surface px-2.5 text-sm text-ink focus-visible:outline-2 focus-visible:outline-ring"
                >
                  <option value="invoice_received">Invoice received</option>
                  <option value="support_spike">Support spike</option>
                  <option value="renewal_window">Renewal window</option>
                  <option value="sla_breach">SLA breach</option>
                  <option value="file_dropped">File dropped</option>
                </select>
              </div>
              <div className="flex gap-2">
                <Input
                  value={signalPrompt}
                  onChange={(e) => setSignalPrompt(e.target.value)}
                  aria-label="Trigger action instructions"
                  placeholder="Action to run automatically when triggered"
                  className="min-w-0 flex-1 text-sm"
                />
                <Button
                  type="submit"
                  size="xs"
                  loading={savingSignal}
                  disabled={!signalName.trim() || !signalPrompt.trim()}
                >
                  Add
                </Button>
              </div>
            </form>

            {signalRules.length === 0 ? (
              <p className="rounded-md bg-board px-3 py-4 text-xs text-ink-2">
                No event triggers configured yet.
              </p>
            ) : (
              <ul className="flex max-h-56 flex-col gap-1.5 overflow-y-auto">
                {signalRules.map((rule) => (
                  <li
                    key={rule.id}
                    className="flex items-center justify-between gap-2 rounded-md border border-hairline bg-board px-3 py-2 text-xs"
                  >
                    <div className="min-w-0 flex-1">
                      <div className="truncate font-medium text-ink">{scrubUserText(rule.name)}</div>
                      <div className="truncate text-ink-2">{scrubUserText(rule.action_prompt)}</div>
                    </div>
                    <Tag k="ops">{rule.event_kind}</Tag>
                  </li>
                ))}
              </ul>
            )}
          </div>

          <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Bot className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
                <h2 className="text-ui font-medium text-ink">Team Assistants Governance</h2>
              </div>
              <Count n={teamAgents.length} />
            </div>

            <form
              onSubmit={async (e) => {
                e.preventDefault();
                if (!newAgentName.trim()) return;
                setSavingAgent(true);
                const donts = newAgentDonts
                  .split(",")
                  .map((s) => s.trim())
                  .filter(Boolean);
                const res = await createTeamAgent({
                  name: newAgentName.trim(),
                  archetype: newAgentArchetype,
                  sharing_tier: newAgentTier,
                  donts_policy: donts,
                });
                setSavingAgent(false);
                if (res.ok) {
                  setTeamAgents((prev) => [res.data.agent, ...prev]);
                  setNewAgentName("");
                  setNewAgentDonts("");
                  toast.success("Registered team assistant.");
                } else {
                  toast.error(res.error || "Could not register team assistant.");
                }
              }}
              className="flex flex-col gap-2 rounded-md bg-board p-3"
            >
              <div className="grid gap-2 sm:grid-cols-3">
                <Input
                  value={newAgentName}
                  onChange={(e) => setNewAgentName(e.target.value)}
                  aria-label="Team assistant name"
                  placeholder="Assistant name"
                  className="text-sm"
                />
                <select
                  aria-label="Assistant archetype"
                  value={newAgentArchetype}
                  onChange={(e) => setNewAgentArchetype(e.target.value)}
                  className="h-9 rounded-md border border-hairline bg-surface px-2 text-sm text-ink"
                >
                  <option value="expert">Subject expert</option>
                  <option value="common_work">Common work</option>
                  <option value="bridge">Cross-team bridge</option>
                  <option value="coordinator">Coordinator</option>
                </select>
                <select
                  aria-label="Sharing tier"
                  value={newAgentTier}
                  onChange={(e) => setNewAgentTier(e.target.value)}
                  className="h-9 rounded-md border border-hairline bg-surface px-2 text-sm text-ink"
                >
                  <option value="private">Private</option>
                  <option value="shared_knowledge">Shared knowledge</option>
                  <option value="shared_agent">Shared assistant</option>
                </select>
              </div>
              <div className="flex gap-2">
                <Input
                  value={newAgentDonts}
                  onChange={(e) => setNewAgentDonts(e.target.value)}
                  aria-label="Hard boundary rules"
                  placeholder="Hard boundaries (comma-separated, e.g. Never send external contracts)"
                  className="min-w-0 flex-1 text-sm"
                />
                <Button type="submit" size="xs" loading={savingAgent} disabled={!newAgentName.trim()}>
                  Create
                </Button>
              </div>
            </form>

            {teamAgents.length === 0 ? (
              <p className="rounded-md bg-board px-3 py-4 text-xs text-ink-2">
                No team assistants registered yet.
              </p>
            ) : (
              <ul className="flex max-h-56 flex-col gap-1.5 overflow-y-auto">
                {teamAgents.map((ag) => (
                  <li
                    key={ag.id}
                    className="flex flex-col gap-1.5 rounded-md border border-hairline bg-board p-2.5 text-xs"
                  >
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span className="font-medium text-ink">{scrubUserText(ag.name)}</span>
                      <div className="flex items-center gap-1.5">
                        <Tag k="neutral">{ag.archetype}</Tag>
                        <select
                          aria-label={`Sharing tier for ${ag.name}`}
                          value={ag.sharing_tier}
                          onChange={async (e) => {
                            const tier = e.target.value;
                            const r = await updateTeamAgentPolicy(ag.id, { sharing_tier: tier });
                            if (r.ok) {
                              setTeamAgents((prev) => prev.map((x) => (x.id === ag.id ? r.data.agent : x)));
                              toast.success("Updated assistant sharing tier.");
                            }
                          }}
                          className="rounded border border-hairline bg-surface px-1.5 py-0.5 text-xs text-ink"
                        >
                          <option value="private">Private</option>
                          <option value="shared_knowledge">Shared knowledge</option>
                          <option value="shared_agent">Shared assistant</option>
                        </select>
                      </div>
                    </div>
                    <div className="text-ink-2">
                      Owner: <span className="font-medium text-ink">{ag.human_owner_name || ag.human_owner_id}</span>
                    </div>
                    {ag.donts_policy.length > 0 && (
                      <div className="text-ink-2">
                        Boundaries: {ag.donts_policy.map(scrubUserText).join("; ")}
                      </div>
                    )}
                  </li>
                ))}
              </ul>
            )}
          </div>
        </div>
      </div>
    );
  };

  const renderReadinessEvals = () => {
    const dims = readiness?.dimensions ?? [];
    const champions = readiness?.champions ?? [];
    const overallScore = Math.round(readiness?.overall_score ?? 0);

    return (
      <div className="flex min-w-0 flex-col gap-5">
        {/* 6-Dimension Readiness Scorecard & Champions */}
        <div className="grid min-w-0 gap-4 lg:grid-cols-3">
          <div className="flex min-w-0 flex-col gap-4 rounded-lg border border-hairline bg-surface p-4 shadow-card lg:col-span-2">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Gauge className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
                <h2 className="text-ui font-medium text-ink">6-Dimension Workspace Readiness</h2>
              </div>
              <ProgressCircle value={overallScore} radius={22} strokeWidth={5} variant="success">
                <span className="font-mono text-xs font-medium text-ink tabular-nums">
                  {overallScore}%
                </span>
              </ProgressCircle>
            </div>

            {dims.length === 0 ? (
              <p className="rounded-md bg-board px-3 py-6 text-center text-xs text-ink-2">
                Readiness scorecard will populate as context, verification checks, and playbooks grow.
              </p>
            ) : (
              <BarList
                data={dims.map((d) => ({
                  name: d.label,
                  value: Math.round(d.score),
                }))}
                valueFormatter={(v) => `${v}%`}
              />
            )}
          </div>

          <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Award className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
                <h2 className="text-ui font-medium text-ink">Team Champions</h2>
              </div>
              <Count n={champions.length} />
            </div>

            <form
              onSubmit={async (e) => {
                e.preventDefault();
                if (!champName.trim()) return;
                setSavingChamp(true);
                const res = await saveChampion({
                  name: champName.trim(),
                  role: champRole.trim() || undefined,
                  focus_area: champFocus.trim() || undefined,
                });
                setSavingChamp(false);
                if (res.ok) {
                  setChampName("");
                  setChampRole("");
                  setChampFocus("");
                  toast.success("Added team champion.");
                  await loadGrowth();
                } else {
                  toast.error(res.error || "Could not save champion.");
                }
              }}
              className="flex flex-col gap-2 rounded-md bg-board p-3"
            >
              <Input
                value={champName}
                onChange={(e) => setChampName(e.target.value)}
                aria-label="Champion name"
                placeholder="Champion name"
                className="text-sm"
              />
              <div className="flex gap-2">
                <Input
                  value={champRole}
                  onChange={(e) => setChampRole(e.target.value)}
                  aria-label="Champion team or role"
                  placeholder="Team (e.g. Ops)"
                  className="min-w-0 flex-1 text-sm"
                />
                <Input
                  value={champFocus}
                  onChange={(e) => setChampFocus(e.target.value)}
                  aria-label="Champion focus area"
                  placeholder="Focus area"
                  className="min-w-0 flex-1 text-sm"
                />
              </div>
              <Button type="submit" size="xs" loading={savingChamp} disabled={!champName.trim()}>
                <Plus className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                Add champion
              </Button>
            </form>

            {champions.length === 0 ? (
              <p className="rounded-md bg-board px-3 py-4 text-xs text-ink-2">
                No team champions named yet.
              </p>
            ) : (
              <ul className="flex max-h-56 flex-col gap-1.5 overflow-y-auto">
                {champions.map((c) => (
                  <li
                    key={c.id}
                    className="flex items-center justify-between gap-2 rounded-md border border-hairline bg-board px-3 py-2 text-xs"
                  >
                    <div className="min-w-0">
                      <div className="truncate font-medium text-ink">{scrubUserText(c.name)}</div>
                      {c.focus_area && (
                        <div className="truncate text-ink-2">{scrubUserText(c.focus_area)}</div>
                      )}
                    </div>
                    {c.role && <Tag k="mint">{c.role}</Tag>}
                  </li>
                ))}
              </ul>
            )}
          </div>
        </div>

        {/* Private Blind Benchmarks */}
        <div className="flex min-w-0 flex-col gap-4 rounded-lg border border-hairline bg-surface p-4 shadow-card">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <Eye className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
              <h2 className="text-ui font-medium text-ink">Private Blind Benchmarks</h2>
              <Count n={evals.length} />
            </div>
            <span className="text-xs text-ink-2">
              Compare anonymized candidate outputs (Candidate A vs B) before revealing model winners
            </span>
          </div>

          <form
            onSubmit={async (e) => {
              e.preventDefault();
              if (!evalTitle.trim() || !evalPrompt.trim()) return;
              setSavingEval(true);
              const res = await createManagementEval({
                title: evalTitle.trim(),
                task_prompt: evalPrompt.trim(),
              });
              setSavingEval(false);
              if (res.ok) {
                setEvals((prev) => [res.data.eval, ...prev]);
                setEvalTitle("");
                setEvalPrompt("");
                toast.success("Created blind benchmark.");
              } else {
                toast.error(res.error || "Could not create benchmark.");
              }
            }}
            className="grid min-w-0 gap-2 rounded-md bg-board p-3 sm:grid-cols-4"
          >
            <Input
              value={evalTitle}
              onChange={(e) => setEvalTitle(e.target.value)}
              aria-label="Benchmark title"
              placeholder="Benchmark name (e.g. Client brief clarity)"
              className="text-sm"
            />
            <Input
              value={evalPrompt}
              onChange={(e) => setEvalPrompt(e.target.value)}
              aria-label="Benchmark task prompt"
              placeholder="Real workspace task to compare across candidates"
              className="text-sm sm:col-span-2"
            />
            <Button
              type="submit"
              size="sm"
              loading={savingEval}
              disabled={!evalTitle.trim() || !evalPrompt.trim()}
            >
              <Plus className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
              New benchmark
            </Button>
          </form>

          {evals.length === 0 ? (
            <p className="rounded-md bg-board px-3 py-6 text-center text-xs text-ink-2">
              No private blind benchmarks created yet.
            </p>
          ) : (
            <div className="flex flex-col gap-3">
              {evals.map((ev) => (
                <div
                  key={ev.id}
                  className="flex flex-col gap-3 rounded-lg border border-hairline bg-board p-3.5"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="text-sm font-medium text-ink">
                          {scrubUserText(ev.title)}
                        </span>
                        <PhasePill
                          phase={ev.status}
                          tone={ev.status === "revealed" ? "active" : "info"}
                        />
                        {ev.revealed_winner_model && (
                          <Tag k="mint">Winner: {ev.revealed_winner_model}</Tag>
                        )}
                      </div>
                      <p className="mt-0.5 text-xs text-ink-2">{scrubUserText(ev.task_prompt)}</p>
                    </div>
                    <div className="flex items-center gap-2">
                      {ev.status !== "revealed" && (
                        <Button
                          variant="outline"
                          size="xs"
                          onClick={async () => {
                            const r = await runManagementEval(ev.id);
                            if (r.ok) {
                              setEvals((prev) => prev.map((x) => (x.id === ev.id ? r.data.eval : x)));
                              toast.success("Ran blind comparison.");
                            } else {
                              toast.error(r.error || "Could not run benchmark.");
                            }
                          }}
                        >
                          <Play className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                          Run comparison
                        </Button>
                      )}
                      {ev.candidates.length > 0 && ev.status !== "revealed" && (
                        <Button
                          size="xs"
                          onClick={async () => {
                            const r = await revealManagementEval(ev.id);
                            if (r.ok) {
                              setEvals((prev) => prev.map((x) => (x.id === ev.id ? r.data.eval : x)));
                              toast.success("Revealed benchmark winner.");
                            }
                          }}
                        >
                          Reveal winner
                        </Button>
                      )}
                    </div>
                  </div>

                  {ev.candidates.length > 0 && (
                    <div className="grid min-w-0 gap-2 sm:grid-cols-2">
                      {ev.candidates.map((cand) => (
                        <div
                          key={cand.label}
                          className="flex flex-col gap-1.5 rounded-md border border-hairline bg-surface p-3 text-xs"
                        >
                          <div className="flex items-center justify-between gap-2">
                            <span className="font-mono font-medium text-ink">
                              {cand.label}
                              {cand.revealed_model ? ` (${cand.revealed_model})` : ""}
                            </span>
                            {typeof cand.score === "number" && (
                              <span className="text-ink-2">
                                Score <span className="font-mono tabular-nums">{cand.score}</span>
                              </span>
                            )}
                          </div>
                          <p className="whitespace-pre-wrap text-ink-2">
                            {scrubUserText(cand.output_preview)}
                          </p>
                          {ev.status !== "revealed" && (
                            <div className="pt-1">
                              <Button
                                variant="outline"
                                size="xs"
                                onClick={async () => {
                                  const r = await revealManagementEval(ev.id, cand.label);
                                  if (r.ok) {
                                    setEvals((prev) =>
                                      prev.map((x) => (x.id === ev.id ? r.data.eval : x))
                                    );
                                    toast.success(`Picked ${cand.label} and revealed model.`);
                                  }
                                }}
                              >
                                Pick {cand.label} &amp; reveal
                              </Button>
                            </div>
                          )}
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              ))}
            </div>
          )}
        </div>
      </div>
    );
  };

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
        {section === "growth" && renderGrowthPulse()}
        {section === "readiness" && renderReadinessEvals()}
        {section === "governance" && renderGovernance()}
      </div>
    </section>
  );
}
