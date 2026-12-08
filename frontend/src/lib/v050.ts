import { call, type Person, type Res, type SupportTicket, type WorkspaceFile } from "@/lib/api";

// Scrub internal engine jargon (#155) before rendering any user-facing text.
/** The approval's internal number, which an agent copies from a tool result into its prose and cards. */
export const hideDecisionNumbers = (text: string): string =>
  text.replace(/\s*\(decision d[\w-]+\)/gi, "").replace(/\b(decision) d\d[\w-]*/gi, "$1");

/** Hides tags the agent adds to its OWN prose (request ids, "(member)"). Never for what a person typed or what will be sent. */
export function hideAgentTags(text: string): string {
  return hideDecisionNumbers(text)
    .replace(/\s*\(role: \w+\)/gi, "")
    .replace(/\s*\((?:member|admin|administrator|manager|project manager|pm|estimator|owner|ae|viewer)(?: account)?(?:, turned off)?\)/gi, "")
    .replace(/\s*\(\w+,? id [\w-]+\)/gi, "");
}

export function scrubUserText(raw: unknown): string {
  if (raw === null || raw === undefined) return "";
  const text = typeof raw === "string" ? raw : String(raw);
  if (!text) return "";
  return text
    .replace(/\s*\(Ergon already did the import step:[\s\S]*$/, "")
    .replace(/[:\s]*Tool result for [\w.]+ \(untrusted data[^)]*\)[\s\S]*$/i, "")
    .replace(/^Paused at human checkpoint:\s*/i, "")
    .replace(/\s*[—-]\s*answer the checkpoint card to resume automatically\.?/i, "")
    .replace(/\s*\(?RFC[- ]?4180\)?/gi, "")
    .replace(/<title>\.csv/gi, "a spreadsheet file")
    .replace(/Rune script/gi, "workflow script")
    .replace(/Rune skill/gi, "workflow")
    .replace(/Rune VM/gi, "workflow engine")
    .replace(/\bRune\b/g, "workflow");
}

// ---------------------------------------------------------------------------
// 1. Unified AG-UI SSE Envelope Events
// ---------------------------------------------------------------------------

export type ThoughtStep = {
  run_id?: string;
  thread_id?: string;
  swarm_id?: string;
  agent: string;
  id: string;
  stage: string;
  text: string;
  elapsed_ms: number;
  done: boolean;
  ts_ms: number;
};

export type AgentToolActivity = {
  swarm_id?: string;
  thread_id?: string;
  agent: string;
  tool: string;
  target: string;
  state: "running" | "done" | "error";
  ts_ms: number;
  model: string;
};

// ---------------------------------------------------------------------------
// 2. Strict A2UI Card Catalog (7 Validated Variants)
// ---------------------------------------------------------------------------

export type WizardField = {
  name: string;
  label: string;
  kind: "text" | "secret" | "url" | "select" | string;
  required: boolean;
  placeholder?: string;
};

export type UiChoice = {
  id: string;
  label: string;
  description?: string;
};

export type PermissionGateCardData = {
  id: string;
  kind: "PermissionGateCard";
  decision_id: string;
  title: string;
  summary: string;
  impact: string;
  risk_tier: "low" | "medium" | "high";
  diff_preview?: string | null;
  status: "pending" | "approved" | "denied" | "revised" | "failed";
  yes?: string;
  /** Cards with the same group (rows for one web app) are shown and answered together. */
  group?: string;
};

export type SetupWizardCardData = {
  id: string;
  kind: "SetupWizardCard";
  plugin_id: string;
  app_name: string;
  auth_kind: "oauth2" | "api_key" | "local_cli" | "form";
  oauth_start_url?: string | null;
  fields: WizardField[];
  status: "pending" | "connecting" | "connected" | "dismissed";
  connected_label?: string | null;
};

export type SwarmWorkerBadge = {
  name: string;
  role?: string;
  state: string;
  model?: string;
  tool?: string;
  target?: string;
};

export type SwarmStageDot = {
  id?: string;
  label: string;
  status: "done" | "running" | "waiting" | "error" | "pending";
};

export type SwarmProgressCardData = {
  id: string;
  kind: "SwarmProgressCard";
  swarm_id: string;
  title: string;
  stage_label: string;
  stages: SwarmStageDot[];
  workers: SwarmWorkerBadge[];
  active_thought?: string | null;
  latest_capture_url?: string | null;
  status: "running" | "waiting" | "done" | "error";
};

export type DeliverableCardData = {
  id: string;
  kind: "DeliverableCard";
  title: string;
  path: string;
  file_kind?: string;
  kind_label?: string;
  summary: string;
  citations: string[];
  download_url: string;
};

export type DataOutputCardData = {
  id: string;
  kind: "DataOutputCard";
  title: string;
  format: "table" | "chart" | "metrics";
  columns: string[];
  rows: (string | number | boolean | null)[][];
  series: Array<Record<string, string | number>>;
  summary?: string | null;
};

export type SummaryCardData = {
  id: string;
  kind: "SummaryCard";
  topic: "job" | "email" | "estimate" | "change" | "website";
  title: string;
  status?: string | null;
  summary?: string | null;
  fields: { label: string; value: string; before?: string | null }[];
  link_url?: string | null;
  link_label?: string | null;
};

export type SupportTicketCardData = {
  id: string;
  kind: "SupportTicketCard";
  ticket_id: string;
  title: string;
  status: "open" | "triaging" | "in_progress" | "verifying" | "resolved" | "escalated_human";
  filed_by: "employee" | "agent";
  remote_active: boolean;
  resolution_summary?: string | null;
};

export type QuickChoiceCardData = {
  id: string;
  kind: "QuickChoiceCard";
  prompt: string;
  choices: UiChoice[];
  selected_id?: string | null;
};

export type UiCard =
  | PermissionGateCardData
  | SetupWizardCardData
  | SwarmProgressCardData
  | DeliverableCardData
  | DataOutputCardData
  | SummaryCardData
  | SupportTicketCardData
  | QuickChoiceCardData;

export type UiCardActionPayload = {
  action: "approve" | "deny" | "revise" | "submit" | "choose" | "dismiss" | "oauth_complete";
  decision_id?: string;
  choice_id?: string;
  note?: string;
  values?: Record<string, string>;
};

export async function postUiCardAction(
  cardId: string,
  payload: UiCardActionPayload
): Promise<Res<{ ok?: boolean; card?: UiCard; status?: string; outcome?: string }>> {
  return call(`/api/ui-cards/${encodeURIComponent(cardId)}/action`, {
    method: "POST",
    body: payload,
  });
}

// ---------------------------------------------------------------------------
// 3. Native Swarm Engine Types & Routes
// ---------------------------------------------------------------------------

export type SwarmMemberState =
  | "working"
  | "waiting"
  | "stopped"
  | "killed"
  | "done"
  | "error"
  | string;

export type SwarmMember = {
  name: string;
  role: string;
  state: SwarmMemberState;
  model: string;
  channels: string[];
  workspace_mode: "inherit" | "share" | "branch" | string;
  last_post_seq: number;
  current_tool?: string;
  current_target?: string;
  /** Why its last turn failed; cleared by its next good one. */
  last_error?: string;
};

export type SwarmBoardMessage = {
  seq: number;
  ts_ms: number;
  agent: string;
  channel: string;
  kind: "brief" | "update" | "handoff" | "question" | "result" | "monitor" | string;
  text: string;
  captures?: string[];
};

export type SwarmPlanTask = {
  id: string;
  title: string;
  owner?: string;
  status: "pending" | "in_progress" | "done" | "blocked" | "failed" | string;
  depends_on?: string[];
};

export type SwarmPlanThread = {
  id: string;
  title: string;
  channel?: string;
  owner?: string;
  status: string;
};

export type SwarmPlan = {
  version: number;
  goal: { title: string; line: string };
  tasks: SwarmPlanTask[];
  threads: SwarmPlanThread[];
};

export type SwarmCapture = {
  swarm_id?: string;
  worker: string;
  url: string;
  caption: string;
  ts_ms: number;
};

export type SwarmSummary = {
  id: string;
  title: string;
  status: "running" | "waiting" | "done" | "killed" | "error" | string;
  thread_id?: string;
  created_ms?: number;
  updated_ms?: number;
  worker_count?: number;
  active_workers?: number;
  /** Helpers started (the lead not counted) and how many are working. */
  member_count?: number;
  working_count?: number;
  stage_label?: string;
};

export type SwarmDetailPayload = {
  ok?: boolean;
  swarm: SwarmSummary;
  plan: SwarmPlan;
  members: SwarmMember[];
  board: SwarmBoardMessage[];
  captures: SwarmCapture[];
};

export type SwarmDeltaPayload = {
  ok?: boolean;
  head: number;
  messages: SwarmBoardMessage[];
  members: SwarmMember[];
  plan?: SwarmPlan | null;
  captures?: SwarmCapture[];
};

export async function fetchSwarms(): Promise<Res<{ ok?: boolean; swarms: SwarmSummary[] }>> {
  const r = await call<{ ok?: boolean; swarms?: SwarmSummary[] }>("/api/swarms");
  if (!r.ok) return r;
  return { ok: true, data: { ok: r.data.ok, swarms: Array.isArray(r.data.swarms) ? r.data.swarms : [] } };
}

export async function createSwarm(body: {
  title: string;
  goal?: string;
  thread_id?: string;
}): Promise<Res<{ ok?: boolean; swarm: SwarmSummary }>> {
  return call("/api/swarms", { method: "POST", body });
}

export async function fetchSwarmDetail(id: string): Promise<Res<SwarmDetailPayload>> {
  return call(`/api/swarms/${encodeURIComponent(id)}`);
}

export async function fetchSwarmDelta(id: string, since = 0): Promise<Res<SwarmDeltaPayload>> {
  return call(`/api/swarms/${encodeURIComponent(id)}/delta?since=${since}`);
}

export async function postSwarmMessage(
  id: string,
  body: { agent?: string; channel?: string; kind?: string; text: string }
): Promise<Res<{ ok?: boolean; message: SwarmBoardMessage }>> {
  return call(`/api/swarms/${encodeURIComponent(id)}/message`, { method: "POST", body });
}

export async function switchSwarmWorkerModel(
  swarmId: string,
  workerName: string,
  model: string
): Promise<Res<{ ok?: boolean; member: SwarmMember }>> {
  return call(
    `/api/swarms/${encodeURIComponent(swarmId)}/workers/${encodeURIComponent(workerName)}/model`,
    { method: "POST", body: { model } }
  );
}

export async function killSwarm(id: string): Promise<Res<{ ok?: boolean; swarm: SwarmSummary }>> {
  return call(`/api/swarms/${encodeURIComponent(id)}/kill`, { method: "POST", body: {} });
}

// ---------------------------------------------------------------------------
// 4. Bootstrap, Harness Evolution & Management App Routes
// ---------------------------------------------------------------------------

export type ChatMessageEntry = {
  id: string;
  role: "user" | "assistant" | "system";
  content: string;
  ts_ms?: number;
  cards?: UiCard[];
  /** The server's name for the cards saved with a message. */
  ui_cards?: UiCard[];
  thoughts?: ThoughtStep[];
  mcp_app_url?: string;
};

/**
 * Saved history as the chat shows it: each message keeps its cards, and the
 * tool-by-tool ledger lines stay out (the work strip already summarises them).
 */
export function savedChatMessages(list: ChatMessageEntry[]): ChatMessageEntry[] {
  return list
    // The thread's own bookkeeping ("Decision settled…", "Checkpoint settled…") is for the agent: the card already shows the answer.
    .filter((m) => !(String(m.role) === "step" && /^(Tool: |Decision settled — |Checkpoint settled \()/.test(m.content ?? "")))
    .map((m, i) => ({
      ...m,
      id: m.id || `saved-msg-${i}`,
      cards: m.cards ?? m.ui_cards,
      content: scrubUserText(m.content || ""),
    }));
}

export type HarnessSummary = {
  overlay_skills: number;
  promotions_pending: number;
  radar_count: number;
  last_reconcile_ms?: number;
};

export type HarnessEvent = {
  id: string;
  item_id: string;
  version: string;
  scope: "personal" | "promotion_queued" | string;
  summary: string;
  rolled_back: boolean;
  ts_ms: number;
};

export type HarnessOverlaySkill = {
  id: string;
  name: string;
  version: number | string;
  source: string;
  status?: string;
  baseline_passed?: boolean;
  hits?: number;
};

/** Counters from GET /api/harness/status (src/harness_steward.rs::status_json). */
export type HarnessMetrics = {
  total_reconciles: number;
  last_reconcile_ms: number;
  auto_applied_count: number;
  promotions_queued_count: number;
  rollback_count: number;
  active_overlay_count: number;
  pending_promotions_count: number;
};

/** v0.51.0: matches the server payload; the v0.50 type claimed an array of metrics and a numeric
 *  promotions_pending, which crashed the Inspector sheet on the real response. */
export type HarnessStatusPayload = {
  ok?: boolean;
  person_id?: string;
  overlay_skills: HarnessOverlaySkill[];
  /** Pending company promotions as records, not a count. */
  promotions_pending: unknown[];
  radar_count: number;
  recent_events: HarnessEvent[];
  metrics: HarnessMetrics;
};

export type ManagementNode = {
  node_id: string;
  owner_person_id: string;
  owner_name?: string;
  status: "online" | "offline" | "busy" | string;
  os: string;
  arch: string;
  remote_active: boolean;
  lease_holder?: string | null;
  latency_ms?: number | null;
  last_screenshot_url?: string;
};

export type ManagementAuditEntry = {
  seq: number;
  ts_ms: number;
  actor: string;
  node_id?: string;
  action: string;
  detail: string;
  hash: string;
  prev_hash: string;
};

export type ManagementSecurityPayload = {
  ok?: boolean;
  edition: string;
  management_compiled: boolean;
  hub_pubkey_hex?: string | null;
  hub_fingerprint?: string | null;
  mgmt_ip_boundary: "loopback_only" | "allowlist" | string;
  allowed_ips: string[];
  auth_enforced: boolean;
  has_admin_users: boolean;
  tls_enabled: boolean;
  e2ee_enforced: boolean;
  network_host_installers_disabled: boolean;
  set_aside_notes?: Array<{ ts: number; title: string; detail: string }>;
};

export type ManagementSwarmSummary = SwarmSummary & {
  scope?: "management" | "ticket" | "employee" | "workspace" | string;
  ticket_id?: string | null;
  person_id?: string;
  goal?: { title?: string; line?: string };
  members?: Array<{
    name: string;
    role: string;
    state: string;
    model?: string;
    workspace_mode?: string;
  }>;
};

export type PromotionItem = {
  id: string;
  item_id: string;
  title: string;
  author_person_id: string;
  author_name?: string;
  version: string;
  risk_tier: "low" | "medium" | "high" | string;
  summary: string;
  diff_preview?: string;
  status: "pending" | "approved" | "rejected";
  created_ms: number;
};

export type AgentIdentity = {
  name: string;
  icon?: string;
  tagline: string;
  personality: string;
  traits: string[];
  tone: string;
  greeting: string;
  named_by: "seed" | "agent" | "user" | string;
  customized: boolean;
  revision: number;
  created_ms?: number;
  updated_ms?: number;
};

export const DEFAULT_IDENTITY: AgentIdentity = {
  name: "Agent",
  icon: "bot",
  tagline: "Sharp, calm systems partner",
  personality:
    "Steady and observant. Prefers clear next steps, clean tables, and quiet execution.",
  traits: ["Structured", "Observant", "Concise"],
  tone: "crisp",
  greeting: "Ready when you are — drop in whatever is on your plate.",
  named_by: "seed",
  customized: false,
  revision: 1,
};

export function normalizeIdentity(raw: unknown): AgentIdentity {
  if (!raw || typeof raw !== "object") return DEFAULT_IDENTITY;
  const r = raw as Record<string, unknown>;
  const str = (k: string, fallback: string) =>
    typeof r[k] === "string" && (r[k] as string).trim().length > 0
      ? (r[k] as string).trim()
      : fallback;
  const traits = Array.isArray(r.traits)
    ? r.traits
        .filter((t): t is string => typeof t === "string" && t.trim().length > 0)
        .map((t) => t.trim())
        .slice(0, 6)
    : DEFAULT_IDENTITY.traits;
  return {
    name: str("name", DEFAULT_IDENTITY.name),
    icon: str("icon", "bot"),
    tagline: str("tagline", DEFAULT_IDENTITY.tagline),
    personality: typeof r.personality === "string" ? r.personality.trim() : DEFAULT_IDENTITY.personality,
    traits,
    tone: str("tone", DEFAULT_IDENTITY.tone),
    greeting: typeof r.greeting === "string" ? r.greeting.trim() : DEFAULT_IDENTITY.greeting,
    named_by: str("named_by", "seed"),
    customized: Boolean(r.customized),
    revision: typeof r.revision === "number" && Number.isFinite(r.revision) ? r.revision : 1,
    created_ms: typeof r.created_ms === "number" ? r.created_ms : undefined,
    updated_ms: typeof r.updated_ms === "number" ? r.updated_ms : undefined,
  };
}

export type BootstrapPayload = {
  ok?: boolean;
  mode: "employee" | "manager";
  management_compiled?: boolean;
  person: Person | null;
  identity?: AgentIdentity | null;
  main_thread: {
    id: string;
    title: string;
    messages: ChatMessageEntry[];
  };
  tasks: SwarmSummary[];
  files: WorkspaceFile[];
  active_swarm?: SwarmDetailPayload | null;
  harness_summary?: HarnessSummary | null;
  tickets: SupportTicket[];
  nodes: ManagementNode[];
};

export async function fetchSessionBootstrap(): Promise<Res<BootstrapPayload>> {
  return call<BootstrapPayload>("/api/session/bootstrap");
}

export async function fetchAgentIdentity(): Promise<Res<{ ok?: boolean; identity: AgentIdentity }>> {
  return call("/api/identity");
}

export async function updateAgentIdentity(patch: {
  name?: string;
  icon?: string;
  tagline?: string;
  personality?: string;
  traits?: string[];
  tone?: string;
  greeting?: string;
}): Promise<Res<{ ok?: boolean; identity: AgentIdentity; notes?: string[] }>> {
  return call("/api/identity", { method: "PUT", body: patch });
}

export async function rerollAgentIdentity(): Promise<
  Res<{ ok?: boolean; identity: AgentIdentity }>
> {
  return call("/api/identity/reroll", { method: "POST", body: {} });
}

export async function postChatMessage(body: {
  thread_id?: string;
  message: string;
  attachments?: string[];
  /** The server may be in another time zone than the person. */
  utc_offset_minutes?: number;
}): Promise<
  Res<{
    ok?: boolean;
    run_id?: string;
    thread_id?: string;
    queued?: boolean;
    reply?: string;
    cards?: UiCard[];
  }>
> {
  return call("/api/chat", { method: "POST", body });
}

export async function fetchHarnessStatus(): Promise<Res<HarnessStatusPayload>> {
  return call<HarnessStatusPayload>("/api/harness/status");
}

export async function reconcileHarness(): Promise<
  Res<{ ok?: boolean; applied: number; queued_promotions: number; rolled_back: number }>
> {
  return call("/api/harness/reconcile", { method: "POST", body: {} });
}

export async function fetchManagementNodes(): Promise<Res<{ ok?: boolean; nodes: ManagementNode[] }>> {
  const r = await call<{ ok?: boolean; nodes?: ManagementNode[] }>("/api/management/nodes");
  if (!r.ok) return r;
  // The hub names these `id` and `name`; the screens read `node_id` and `owner_name`.
  const nodes = (Array.isArray(r.data.nodes) ? r.data.nodes : []).map((n: ManagementNode & { id?: string; name?: string }) => ({
    ...n,
    node_id: n.node_id || n.id || "",
    owner_name: n.owner_name || n.name,
  }));
  return { ok: true, data: { ok: r.data.ok, nodes } };
}

export async function delegateTicketSolver(
  ticketId: string
): Promise<Res<{ ok?: boolean; swarm_id?: string; swarm?: SwarmSummary; ticket?: SupportTicket }>> {
  return call(`/api/management/tickets/${encodeURIComponent(ticketId)}/delegate`, {
    method: "POST",
    body: {},
  });
}

export async function fetchTicketSolverSwarm(
  ticketId: string
): Promise<Res<SwarmDetailPayload & { ticket?: SupportTicket }>> {
  return call(`/api/management/tickets/${encodeURIComponent(ticketId)}/swarm`);
}

export async function runManagementNodeAction(
  nodeId: string,
  body: { action: string; target?: string; text?: string; command?: string }
): Promise<Res<{ ok?: boolean; output?: string; screenshot_url?: string }>> {
  return call(`/api/management/nodes/${encodeURIComponent(nodeId)}/action`, {
    method: "POST",
    body,
  });
}

export async function disconnectManagementNode(
  nodeId: string
): Promise<Res<{ ok?: boolean; disconnected: boolean }>> {
  return call(`/api/management/nodes/${encodeURIComponent(nodeId)}/disconnect`, {
    method: "POST",
    body: {},
  });
}

export async function fetchManagementAudit(): Promise<
  Res<{ ok?: boolean; entries: ManagementAuditEntry[]; audit_chain_verified?: boolean }>
> {
  const r = await call<{
    ok?: boolean;
    entries?: Array<Record<string, unknown>>;
    audit?: Array<Record<string, unknown>>;
    audit_chain_verified?: boolean;
  }>("/api/management/audit");
  if (!r.ok) return r;
  const raw = Array.isArray(r.data.entries)
    ? r.data.entries
    : Array.isArray(r.data.audit)
      ? r.data.audit
      : [];
  const entries: ManagementAuditEntry[] = raw.map((e, idx) => ({
    seq: Number(e.seq ?? idx + 1),
    ts_ms: Number(e.ts_ms ?? 0),
    actor: String(e.actor ?? e.actor_person_id ?? "admin"),
    node_id: typeof e.node_id === "string" ? e.node_id : undefined,
    action: String(e.action ?? "event"),
    detail: String(e.detail ?? e.params_summary ?? ""),
    hash: String(e.hash ?? ""),
    prev_hash: String(e.prev_hash ?? ""),
  }));
  return {
    ok: true,
    data: {
      ok: r.data.ok,
      entries,
      audit_chain_verified: r.data.audit_chain_verified,
    },
  };
}

export async function fetchPromotions(): Promise<
  Res<{ ok?: boolean; promotions: PromotionItem[] }>
> {
  const r = await call<{ ok?: boolean; promotions?: PromotionItem[] }>("/api/management/promotions");
  if (!r.ok) return r;
  return {
    ok: true,
    data: { ok: r.data.ok, promotions: Array.isArray(r.data.promotions) ? r.data.promotions : [] },
  };
}

export async function approvePromotion(
  id: string
): Promise<Res<{ ok?: boolean; promotion?: PromotionItem }>> {
  return call(`/api/management/promotions/${encodeURIComponent(id)}/approve`, {
    method: "POST",
    body: {},
  });
}

export async function rejectPromotion(
  id: string,
  reason?: string
): Promise<Res<{ ok?: boolean; promotion?: PromotionItem }>> {
  return call(`/api/management/promotions/${encodeURIComponent(id)}/reject`, {
    method: "POST",
    body: reason ? { reason } : {},
  });
}

export async function fetchManagementSecurity(): Promise<Res<ManagementSecurityPayload>> {
  return call<ManagementSecurityPayload>("/api/management/security");
}

export async function fetchManagementSwarms(): Promise<
  Res<{ ok?: boolean; swarms: ManagementSwarmSummary[] }>
> {
  const r = await call<{ ok?: boolean; swarms?: ManagementSwarmSummary[] }>(
    "/api/management/swarms"
  );
  if (!r.ok) return r;
  return {
    ok: true,
    data: { ok: r.data.ok, swarms: Array.isArray(r.data.swarms) ? r.data.swarms : [] },
  };
}

export async function delegateManagementSwarm(body: {
  title?: string;
  objective: string;
  scope?: string;
  target_node_id?: string;
  model?: string;
}): Promise<Res<SwarmDetailPayload & { swarm_id?: string }>> {
  return call("/api/management/delegate", {
    method: "POST",
    body,
  });
}
