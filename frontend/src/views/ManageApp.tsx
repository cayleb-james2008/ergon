import { useCallback, useEffect, useMemo, useState, type FormEvent } from "react";
import {
  Award,
  Bell,
  Bot,
  Brain,
  FlaskConical,
  Target,
  Check,
  DollarSign,
  Eye,
  Gauge,
  GitBranch,
  Laptop,
  Lock,
  Monitor,
  LifeBuoy,
  Play,
  Share2,
  Plus,
  RefreshCw,
  Rocket,
  Send,
  ShieldCheck,
  Terminal,
  TrendingUp,
  Users,
  X,
  CheckCheck,
  HeartPulse,
  Inbox,
  MessageSquareText,
  UserPlus,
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
import {
  KanbanBoard,
  KanbanCard,
  KanbanCards,
  KanbanHeader,
  KanbanProvider,
} from "@/components/kibo-ui/kanban";
import { Pill, PillIndicator } from "@/components/kibo-ui/pill";
import { ConfirmMorph } from "@/chrome/ConfirmMorph";
import { Library } from "@/views/Library";
import { ApprovalCard } from "@/components/kokonutui/approval-card";
import "@/components/arc/tokens.css";
import { PeoplePanel } from "@/shell/PeoplePanel";
import { BoxWatchPanel } from "@/views/BoxWatchPanel";
import { ImprovePanel } from "@/views/ImprovePanel";
import { ADVANCED_TABS, EnrollEmployeeSheet, type ManagementSection } from "@/shell/ManagementShell";
import { Count, Dot, Empty, PersonAvatar, PhasePill, SectionTitle, Tag, TONES, WorkFlow, initialsOf } from "@/parts";
import {
  createManagementEval,
  listAuthUsers,
  resolveManagementTicket,
  type AuthUserRecord,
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
  { id: "open", name: "New" },
  { id: "triaging", name: "Looking into it" },
  { id: "in_progress", name: "Being fixed" },
  { id: "verifying", name: "Checking the fix" },
  { id: "resolved", name: "Solved" },
];

const WORKER_MODELS = ["default", "claude-sonnet-4-5", "gpt-5.2", "gemini-3-flash"];

const DELEGATION_PLAYBOOKS = [
  {
    label: "Check every computer",
    scope: "fleet",
    objective: "Check every computer for low disk space, stuck tasks and slow connections.",
  },
  {
    label: "Security check",
    scope: "audit",
    objective: "Review the company rules, workflows waiting for approval and the latest audit log entries.",
  },
  {
    label: "Workflow readiness",
    scope: "company",
    objective: "Check the company workflows and sum up how ready each team is to use them.",
  },
  {
    label: "Sort help requests",
    scope: "company",
    objective: "Sort the open help requests, group them by cause and draft the fix for each.",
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

const ticketWhen = (t: SupportTicket) =>
  t.created_ms ? new Date(t.created_ms).toLocaleString(undefined, { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" }) : "";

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
  const [people, setPeople] = useState<AuthUserRecord[]>([]);
  const [solveNote, setSolveNote] = useState("");
  useEffect(() => {
    if (section === "command") void listAuthUsers().then((r) => r.ok && setPeople(r.data.users.filter((u) => !u.disabled)));
  }, [section]);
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
  const [showDigitalDrilldown, setShowDigitalDrilldown] = useState(false);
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
    void loadGrowth();
  }, [loadGrowth]);

  // New help requests and joins arrive from other people's desks: refresh on every page change and every 30s.
  useEffect(() => {
    void onLoad();
    const t = window.setInterval(() => void onLoad(), 30_000);
    return () => window.clearInterval(t);
  }, [onLoad, section]);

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
  const needsCount = pendingPromos.length + Math.min(openTickets.length, 3);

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
          <h2 className="text-ui font-medium text-ink">Ask your agent team for something</h2>
        </div>
        <span className="text-sm text-ink-2">
          Your agents split it up and check each other
        </span>
      </div>

      {!compact && (
        <div className="flex flex-wrap gap-1.5">
          {DELEGATION_PLAYBOOKS.map((pb) => (
            <Button
              key={pb.label}
              type="button"
              variant="outline"
              size="sm"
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
          aria-label="What should your agents do"
          placeholder="What should your agents do? For example, chase every invoice over 30 days late"
          className={cn("min-w-0", compact ? "sm:col-span-4" : "sm:col-span-2")}
        />
        <select
          aria-label="Kind of work"
          value={delegateScope}
          onChange={(e) => setDelegateScope(e.target.value)}
          className={cn("h-9 rounded-md border border-hairline bg-surface px-2.5 text-sm text-ink focus-visible:outline-2 focus-visible:outline-ring", compact && "hidden")}
        >
          <option value="company">Company work</option>
          <option value="fleet">Every computer</option>
          <option value="node">Fix one computer</option>
          <option value="audit">Checks and rules</option>
        </select>
        <select
          aria-label="Which computer"
          value={delegateNodeId}
          onChange={(e) => setDelegateNodeId(e.target.value)}
          className={cn("h-9 rounded-md border border-hairline bg-surface px-2.5 text-sm text-ink focus-visible:outline-2 focus-visible:outline-ring", compact && "hidden")}
        >
          <option value="">All computers</option>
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
          aria-label="Run title"
          placeholder="Name this run (optional)"
          className={cn("min-w-0 flex-1 sm:max-w-sm", compact && "hidden")}
        />
        <Button type="submit" size="sm" loading={delegating} disabled={!delegateObjective.trim()}>
          <Play className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
          Ask the team
        </Button>
      </div>
    </form>
  );

  const runningSwarms = managementSwarms.filter((sw) => sw.status === "running").length;
  const digitalScore = Math.round(readiness?.digital_score ?? readiness?.overall_score ?? 0);
  const digitalSummary =
    readiness?.summary_line ||
    (readiness?.workflows?.total
      ? `Digital score: ${digitalScore}% (${readiness.workflows.automated} automated, ${readiness.workflows.assisted} assisted, ${readiness.workflows.manual} manual · ${readiness.minutes_per_week?.total ?? 0} min/wk)`
      : `Digital score: ${digitalScore}% (no company workflows mapped yet)`);
  const byRoleScores = readiness?.by_role ?? [];
  const byPersonScores = readiness?.by_person ?? [];

  const renderDigitalDrilldown = () => (
    <div className="mt-3 flex flex-col gap-3 border-t border-hairline pt-3 text-xs">
      {readiness?.workflows && (
        <div className="flex flex-wrap gap-4 text-ink-2">
          <span>
            <strong className="font-medium text-ink">Workflows:</strong>{" "}
            {readiness.workflows.shares.automated}% automated ({readiness.workflows.automated}),{" "}
            {readiness.workflows.shares.assisted}% assisted ({readiness.workflows.assisted}),{" "}
            {readiness.workflows.shares.manual}% manual ({readiness.workflows.manual})
          </span>
          {readiness.minutes_per_week && (
            <span>
              <strong className="font-medium text-ink">Time/wk:</strong>{" "}
              {readiness.minutes_per_week.shares.automated}% automated ({readiness.minutes_per_week.automated}m),{" "}
              {readiness.minutes_per_week.shares.assisted}% assisted ({readiness.minutes_per_week.assisted}m),{" "}
              {readiness.minutes_per_week.shares.manual}% manual ({readiness.minutes_per_week.manual}m)
            </span>
          )}
        </div>
      )}
      <div className="grid min-w-0 gap-3 sm:grid-cols-2">
        <div className="min-w-0 rounded-md border border-hairline bg-board p-3">
          <div className="mb-1.5 font-medium text-ink">By role</div>
          {byRoleScores.length === 0 ? (
            <p className="text-ink-2">No role breakdown yet.</p>
          ) : (
            <ul className="flex flex-col gap-1">
              {byRoleScores.map((r) => (
                <li key={r.role} className="flex items-center justify-between gap-2 text-ink-2">
                  <span className="truncate font-medium text-ink">{scrubUserText(r.role)}</span>
                  <span className="shrink-0 font-mono tabular-nums">
                    {r.digital_score}% · {r.workflows.automated}/{r.workflows.assisted}/{r.workflows.manual} · {r.minutes_per_week.total}m
                  </span>
                </li>
              ))}
            </ul>
          )}
        </div>
        <div className="min-w-0 rounded-md border border-hairline bg-board p-3">
          <div className="mb-1.5 font-medium text-ink">By person</div>
          {byPersonScores.length === 0 ? (
            <p className="text-ink-2">No person breakdown yet.</p>
          ) : (
            <ul className="flex flex-col gap-1">
              {byPersonScores.map((p) => (
                <li key={p.person_id} className="flex items-center justify-between gap-2 text-ink-2">
                  <span className="truncate font-medium text-ink">
                    {scrubUserText(p.name)}
                    {p.role ? ` (${scrubUserText(p.role)})` : ""}
                  </span>
                  <span className="shrink-0 font-mono tabular-nums">
                    {p.digital_score}% · {p.workflows.automated}/{p.workflows.assisted}/{p.workflows.manual} · {p.minutes_per_week.total}m
                  </span>
                </li>
              ))}
            </ul>
          )}
        </div>
      </div>
    </div>
  );

  const renderCompany = () => (
    <div className="mx-auto flex w-full min-w-0 max-w-[820px] flex-col gap-8">
      <header>
        <h1 className="text-title font-medium text-ink">Your company today</h1>
        <p className="mt-1 text-[15px] leading-[22px] text-ink-2" role="status">
          {signedInName ? `Hi ${signedInName}. ` : ""}
          {needsCount ? `${needsCount} ${needsCount === 1 ? "thing needs" : "things need"} you.` : "Nothing needs you right now."}
        </p>
      </header>

      <section aria-label="Digital score" className="rounded-xl border border-hairline bg-surface px-4 py-3 shadow-card">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex min-w-0 items-center gap-2">
            <Gauge className="size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
            <span className="truncate text-sm font-medium text-ink">{digitalSummary}</span>
          </div>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            aria-expanded={showDigitalDrilldown}
            onClick={() => setShowDigitalDrilldown((v) => !v)}
          >
            {showDigitalDrilldown ? "Hide breakdown" : "By role & person"}
          </Button>
        </div>
        {showDigitalDrilldown && renderDigitalDrilldown()}
      </section>

      <WorkFlow
        stages={[
          { label: "Agents working", value: runningSwarms, context: runningSwarms ? "Running right now" : "Nothing running", tone: "info" },
          { label: "Needs your yes", value: needsCount, context: needsCount ? "Waiting on you" : "Nothing waiting", tone: "warning" },
          { label: "Jobs finished", value: finishedTasks.length, context: "By your agents", tone: "success" },
        ]}
      />

      <section aria-label="Needs your yes" className="flex min-w-0 flex-col gap-2.5">
        <SectionTitle icon={Inbox} title="Needs your yes" count={needsCount} />
        {needsCount === 0 && <Empty icon={CheckCheck} title="You're all caught up" description="Tool approvals and help requests from your team show up here." />}
        {pendingPromos.map((p) => (
          <ApprovalCard
            key={p.id}
            icon={Share2}
            title={`Share “${scrubUserText(p.title || p.item_id)}” with everyone?`}
            detail={scrubUserText(p.summary) || `Built by ${p.author_name || "one person"}.`}
            yes="Share it"
            no="Not yet"
            onYes={() => onApprovePromotion(p.id)}
            onNo={() => onRejectPromotion(p.id)}
          />
        ))}
        {openTickets.slice(0, 3).map((t) => (
          <ApprovalCard
            key={t.id}
            icon={LifeBuoy}
            title={t.person_name === "You" ? "You asked for help" : `${t.person_name || "Someone"} needs help`}
            detail={scrubUserText(t.title || t.summary || t.id)}
            yes="Fix it for them"
            no="Open"
            onYes={() => onDelegateTicket(t.id)}
            onNo={async () => onSelectSection?.("tickets")}
          />
        ))}
      </section>

      <section aria-label="People" className="flex min-w-0 flex-col gap-2.5">
        <SectionTitle
          icon={Users}
          title="People"
          count={people.length}
          action={people.length > 1 && <Button variant="ghost" size="sm" onClick={() => onSelectSection?.("people")}>See everyone</Button>}
        />
        {people.length <= 1 ? (
          <div className="flex flex-col items-center gap-3 rounded-xl border border-dashed border-hairline p-6">
            <Users className="size-6 text-icon" strokeWidth={1.75} aria-hidden="true" />
            <p className="text-center text-[15px] leading-[22px] text-ink-2">Add your team and each person gets their own agent.</p>
            <Button size="sm" onClick={() => onSelectSection?.("people")}>
              <UserPlus className="size-4" strokeWidth={1.75} aria-hidden="true" />
              Add people
            </Button>
          </div>
        ) : (
          <ul className="flex min-w-0 flex-col divide-y divide-hairline rounded-xl border border-hairline bg-surface">
            {people.slice(0, 5).map((u, i) => (
              <li key={u.id} className="flex min-w-0 items-center gap-3 px-4 py-3">
                <PersonAvatar p={{ initials: initialsOf(u.display_name), name: u.display_name, tone: TONES[i % TONES.length] }} size={32} />
                <span className="min-w-0 flex-1 truncate text-ui font-medium text-ink">{u.display_name}</span>
                <span className="flex shrink-0 items-center gap-1.5 text-sm text-ink-2">
                  <Dot className={u.last_login_ms ? "bg-dot-green" : "bg-dot-amber"} />
                  {u.last_login_ms ? "Signed in" : "Not signed in yet"}
                </span>
              </li>
            ))}
          </ul>
        )}
      </section>

      <ImprovePanel />

      <section aria-label="Health of the box" className="flex min-w-0 flex-col gap-2.5">
        <SectionTitle icon={HeartPulse} title="Health of the box" />
        <BoxWatchPanel />
      </section>

      <section aria-label="Ask your agent team" className="flex min-w-0 flex-col gap-2.5">
        <SectionTitle icon={MessageSquareText} title="Ask your agent team" />
        {renderDelegationComposer(true)}
      </section>
    </div>
  );

  const renderLibrary = () => (
    <Library title="Company library" intro="Everything your company's agents share. It grows as they find better ways to work.">
      {pendingPromos.length > 0 && (
        <section aria-label="Waiting to be shared" className="flex min-w-0 flex-col gap-2.5">
          <SectionTitle icon={Inbox} title="Waiting for your yes" count={pendingPromos.length} />
          {pendingPromos.map((p) => (
            <ApprovalCard
              key={p.id}
              icon={Share2}
              title={`Share “${scrubUserText(p.title || p.item_id)}” with everyone?`}
              detail={scrubUserText(p.summary) || `Built by ${p.author_name || "one person"}.`}
              yes="Share it"
              no="Not yet"
              onYes={() => onApprovePromotion(p.id)}
              onNo={() => onRejectPromotion(p.id)}
            />
          ))}
        </section>
      )}
    </Library>
  );

  const renderDelegations = () => (
    <div className="flex min-w-0 flex-col gap-5">
      {renderDelegationComposer(false)}

      <div className="grid min-w-0 gap-4 lg:grid-cols-3">
        <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
          <div className="flex items-center justify-between gap-2">
            <h2 className="flex items-center gap-2 text-ui font-medium text-ink"><Bot className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />All agent runs</h2>
            <Count n={managementSwarms.length} />
          </div>
          {managementSwarms.length === 0 ? (
            <p className="rounded-md bg-board px-3 py-6 text-center text-sm text-ink-2">
              No agent runs yet.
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
              Pick a run on the left, or ask your agent team above, to see its agents and their messages.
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
                    label="Stop this run"
                    prompt="Stop every agent in this run?"
                    confirmLabel="Stop run"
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
                <span className="text-sm font-medium text-ink-2">
                  Messages between agents ({activeSwarm.board.length})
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
                      aria-label="Message the agents"
                      placeholder="Message the agents…"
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
            <LifeBuoy className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
            <h2 className="text-base font-medium text-ink">Help requests</h2>
            <Count n={filteredTickets.length} />
          </div>

          {tickets.length > 0 && <div className="flex flex-wrap items-center gap-2">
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
                    {f === "all" ? "All" : f === "employee" ? "From people" : "Filed by agents"}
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
          </div>}
        </div>

        {tickets.length === 0 ? (
          <Empty icon={LifeBuoy} title="No help requests" description="When someone on your team asks for help, or an agent gets stuck, it shows up here so you can fix it for them." />
        ) : viewKind === "kanban" ? (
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
                              <span className="min-w-0 truncate text-xs text-ink-2">{ticketWhen(t)}</span>
                              {t.severity && t.severity !== "normal" && <Tag k="ops">{t.severity}</Tag>}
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
                  <TableHead className="text-xs text-ink-2">When</TableHead>
                  <TableHead className="text-xs text-ink-2">Summary</TableHead>
                  <TableHead className="text-xs text-ink-2">Person</TableHead>
                  <TableHead className="text-xs text-ink-2">Status</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {filteredTickets.map((t) => (
                  <TableRow key={t.id}>
                    <TableCell className="text-xs text-ink-2">{ticketWhen(t)}</TableCell>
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

      {tickets.length > 0 && (
      <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
        <div className="flex min-w-0 flex-wrap items-start justify-between gap-3">
          <div className="min-w-0 flex-1">
            <h2 className="break-words text-ui font-medium text-ink [overflow-wrap:anywhere]">
              {selectedTicket
                ? scrubUserText(selectedTicket.title || selectedTicket.summary || selectedTicket.id)
                : "Pick a request above"}
            </h2>
          </div>

          {selectedTicket && selectedTicket.status !== "resolved" && (
            <Button variant="outline" size="sm" onClick={() => void onDelegateTicket(selectedTicket.id)}>
              <Play className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
              Let an agent try to fix it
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

            {selectedTicket.status === "resolved" ? (
              <p className="rounded-md bg-board px-3 py-2 text-sm text-ink-2">
                Solved{selectedTicket.resolution_note || selectedTicket.resolution ? `: ${selectedTicket.resolution_note || selectedTicket.resolution}` : "."}
              </p>
            ) : (
              <form
                className="flex flex-wrap items-center gap-2"
                onSubmit={(e) => {
                  e.preventDefault();
                  // Read the note from the form itself, so a re-render mid-typing can never send a stale empty note.
                  const note = String(new FormData(e.currentTarget).get("note") ?? "").trim();
                  void resolveManagementTicket(selectedTicket.id, note || undefined).then((r) => {
                    if (!r.ok) return void toast.error(r.error || "Could not mark it solved.");
                    setSolveNote("");
                    toast.success(`Marked solved. ${selectedTicket.person_name?.split(" ")[0] || "They"} will see it in Need help.`);
                    void onLoad();
                  });
                }}
              >
                <Input
                  name="note"
                  value={solveNote}
                  onChange={(e) => setSolveNote(e.target.value)}
                  placeholder="Note for them (optional), e.g. Reset your Outlook password, it works now"
                  aria-label="Note for the person who asked"
                  className="min-w-0 flex-1"
                />
                <Button type="submit" size="sm">Mark solved</Button>
              </form>
            )}

            {solverSwarm && (
              <div className="flex min-w-0 flex-col gap-2 border-t border-hairline pt-3">
                <div className="flex items-center justify-between gap-2">
                  <span className="min-w-0 truncate text-xs font-medium text-ink-2">
                    Agent working on it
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
      )}
    </div>
  );

  const renderFleet = () => (
    <div className="flex min-w-0 flex-col gap-5">
      <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Laptop className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
            <h2 className="text-ui font-medium text-ink">Computers</h2>
            <Count n={nodes.length} />
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <EnrollEmployeeSheet
              hubFingerprint={managementSecurity?.hub_fingerprint}
              triggerLabel="Add a computer"
              triggerVariant="default"
            />
            <Button variant="outline" size="xs" onClick={() => void onLoad()}>
              Refresh
            </Button>
          </div>
        </div>

        {nodes.length === 0 ? (
          <p className="rounded-md bg-board px-3 py-4 text-xs text-ink-2">
            No computers connected yet. Ergon works in the browser on any computer or phone. Use &ldquo;Add a computer&rdquo; only when IT needs to reach an employee&rsquo;s PC to fix it.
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
      {!!managementSecurity?.set_aside_notes?.length && (
        <div className="flex min-w-0 flex-col gap-2 rounded-lg border border-hairline bg-surface p-4 shadow-card">
          <h2 className="flex items-center gap-2 text-ui font-medium text-ink"><Brain className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />Memory notes not kept</h2>
          <ul className="flex min-w-0 flex-col gap-2">
            {managementSecurity.set_aside_notes.map((note) => (
              <li key={`${note.ts}-${note.title}`} className="min-w-0 break-words rounded-md bg-board px-3 py-2 text-xs text-ink-2">
                <span className="block font-medium text-ink">{scrubUserText(note.title)}</span>
                {scrubUserText(note.detail)}
              </li>
            ))}
          </ul>
        </div>
      )}
      <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Lock className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
            <h2 className="text-ui font-medium text-ink">Security and separation</h2>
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
            <Empty icon={CheckCheck} title="Nothing to review" description="Tools people ask to share with everyone wait here." />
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
              <h2 className="text-ui font-medium text-ink">Company pulse</h2>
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
                <Empty icon={Share2} title="No shared wins yet" description="Wins your team shares show up here." />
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
              <h2 className="flex items-center gap-2 text-ui font-medium text-ink"><Target className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />Priorities</h2>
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
                  className={cn("h-9 rounded-md border border-hairline bg-surface px-2.5 text-sm text-ink focus-visible:outline-2 focus-visible:outline-ring")}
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
              <h2 className="flex items-center gap-2 text-ui font-medium text-ink"><FlaskConical className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />Experiments</h2>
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
                  className={cn("h-9 rounded-md border border-hairline bg-surface px-2.5 text-sm text-ink focus-visible:outline-2 focus-visible:outline-ring")}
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
              <h2 className="text-ui font-medium text-ink">AI spending</h2>
            </div>
            <PhasePill
              phase={
                sovereigntyMode === "local_only"
                  ? "Local Only"
                  : sovereigntyMode === "zero_retention"
                    ? economics?.provider_confirmed ? "Zero Data Retention" : "Zero Data Retention: not confirmed yet"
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
                <h2 className="text-ui font-medium text-ink">Automatic triggers</h2>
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
                  className={cn("h-9 rounded-md border border-hairline bg-surface px-2.5 text-sm text-ink focus-visible:outline-2 focus-visible:outline-ring")}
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
                <h2 className="text-ui font-medium text-ink">Team assistants</h2>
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
    const overallScore = Math.round(readiness?.digital_score ?? readiness?.overall_score ?? 0);

    return (
      <div className="flex min-w-0 flex-col gap-5">
        {/* Digital Score & Champions */}
        <div className="grid min-w-0 gap-4 lg:grid-cols-3">
          <div className="flex min-w-0 flex-col gap-4 rounded-lg border border-hairline bg-surface p-4 shadow-card lg:col-span-2">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex flex-col gap-0.5">
                <div className="flex items-center gap-2">
                  <Gauge className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
                  <h2 className="text-ui font-medium text-ink">Readiness</h2>
                </div>
                <p className="text-xs text-ink-2">{digitalSummary}</p>
              </div>
              <ProgressCircle value={overallScore} radius={22} strokeWidth={5} variant="success">
                <span className="font-mono text-xs font-medium text-ink tabular-nums">
                  {overallScore}%
                </span>
              </ProgressCircle>
            </div>

            {dims.length === 0 ? (
              <p className="rounded-md bg-board px-3 py-6 text-center text-xs text-ink-2">
                Digital score will populate as company workflows are mapped, told, or automated.
              </p>
            ) : (
              <>
                <BarList
                  data={dims.map((d) => ({
                    name: d.label,
                    value: Math.round(d.score),
                  }))}
                  valueFormatter={(v) => `${v}%`}
                />
                {renderDigitalDrilldown()}
              </>
            )}
          </div>

          <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Award className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
                <h2 className="text-ui font-medium text-ink">Team champions</h2>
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
              <h2 className="text-ui font-medium text-ink">Private tests</h2>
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
        {ADVANCED_TABS.some((t) => t.id === section) && (
          <nav aria-label="Advanced" className="flex min-w-0 flex-wrap gap-1 border-b border-hairline">
            {ADVANCED_TABS.map((t) => (
              <button
                key={t.id}
                type="button"
                aria-current={section === t.id ? "page" : undefined}
                onClick={() => onSelectSection?.(t.id)}
                className={cn(
                  "-mb-px h-10 border-b-2 px-3 text-sm focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring",
                  section === t.id ? "border-ink font-medium text-ink" : "border-transparent text-ink-2 hover:text-ink"
                )}
              >
                {t.label}
              </button>
            ))}
          </nav>
        )}
        {section === "command" && renderCompany()}
        {section === "library" && renderLibrary()}
        {section === "delegations" && renderDelegations()}
        {section === "tickets" && renderTickets()}
        {section === "fleet" && renderFleet()}
        {section === "growth" && renderGrowthPulse()}
        {section === "readiness" && renderReadinessEvals()}
        {section === "people" && <PeoplePanel />}
        {section === "governance" && renderGovernance()}
      </div>
    </section>
  );
}
