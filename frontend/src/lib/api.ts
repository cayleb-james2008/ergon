// Ergon server JSON API client. Every failed or malformed call resolves to { ok: false }, never an uncaught throw.
export type Msg = { role: string; content: string };
export type Person = { id: string; name: string; role?: string };
export type ServerCapabilities = {
  sse?: boolean;
  skills?: boolean;
  routines?: boolean;
  playbooks?: boolean;
  search?: boolean;
  receipts_export?: boolean;
  cancel?: boolean;
  file_history?: boolean;
  scheduler?: boolean;
  audit_bundle?: boolean;
  backups?: boolean;
  people_switch?: boolean;
  tripwire?: boolean;
  pipelines?: boolean;
  file_edit?: boolean;
  table_query?: boolean;
  pdf_export?: boolean;
  connectors?: boolean;
  mcp?: boolean;
  clients?: boolean;
  metering?: boolean;
  vault_search?: boolean;
  client_crm?: boolean;
  time_entries?: boolean;
  invoicing?: boolean;
  diagnostics?: boolean;
  help?: boolean;
  auth?: boolean;
  oidc?: boolean;
  tls?: boolean;
};

export type AdminContactConfig = {
  name: string;
  email: string;
  phone: string;
  channel_url: string;
  notes: string;
  configured: boolean;
  source?: string;
  updated_ms?: number;
};

export type HelpConfigPayload = {
  onboarding_completed: boolean;
  onboarding_completed_at_ms?: number | null;
  admin_contact: AdminContactConfig;
  can_edit_admin_contact: boolean;
  diagnostics_url?: string;
};

export type DiagnosticsSummary = {
  app_version: string;
  os: string;
  arch: string;
  uptime_secs: number;
  workspace_count: number;
  model_configured: boolean;
  log_files: number;
  crash_reports: number;
};

export type ClientContact = {
  id: string;
  name: string;
  email?: string;
  role?: string;
  primary?: boolean;
};

export type Client = {
  id: string;
  name: string;
  brand_header?: string;
  billing_currency?: string;
  default_rate_usd?: number;
  contacts?: ClientContact[];
  notes_md?: string;
  tax_rate_pct?: number;
  payment_terms?: string;
  created_ms?: number;
  updated_ms?: number;
};

export type RolloverMode = "none" | "carry_hours";

export type Engagement = {
  id: string;
  client_id: string;
  person_id?: string;
  name: string;
  retainer_hours?: number;
  retainer_budget_usd?: number;
  hourly_rate_usd?: number;
  period?: string;
  status?: string;
  workspace_prefix?: string;
  sow_rules?: string[];
  rollover_mode?: RolloverMode;
  period_start_ms?: number;
  period_end_ms?: number;
  archived_ms?: number | null;
  created_ms?: number;
  updated_ms?: number;
};

export type TimeExpenseKind = "time" | "expense" | "adjustment";

export type TimeExpenseEntry = {
  id: string;
  ts_ms: number;
  client_id: string;
  engagement_id: string;
  thread_id?: string | null;
  receipt_id?: string | null;
  kind: TimeExpenseKind;
  description: string;
  hours: number;
  rate_usd: number;
  amount_usd: number;
  billable: boolean;
  invoiced_id?: string | null;
};

export type InvoiceStatus = "draft" | "issued" | "paid" | "void";

export type InvoiceLineItem = {
  id?: string;
  kind?: string;
  description: string;
  quantity?: number;
  hours?: number;
  unit_price_usd?: number;
  rate_usd?: number;
  amount_usd: number;
};

export type InvoiceRecord = {
  id: string;
  invoice_number: string;
  client_id: string;
  engagement_id: string;
  period_label: string;
  issued_ms: number;
  due_ms?: number | null;
  status: InvoiceStatus;
  line_items: InvoiceLineItem[];
  llm_cost_usd: number;
  billable_subtotal_usd: number;
  tax_usd: number;
  total_usd: number;
  deliverable_paths: string[];
  pdf_path?: string | null;
  xlsx_path?: string | null;
  json_path?: string | null;
  sha256: string;
};

export type EngagementContext = {
  engagement: Engagement;
  client?: Client | null;
  scoped_file_count: number;
  workspace_prefix?: string;
  sow_rules: string[];
  contacts: ClientContact[];
  burn_metrics?: {
    runs?: number;
    cost_usd?: number;
    retainer_budget_usd?: number;
    retainer_burn_pct?: number;
    billable_value_usd?: number;
    minutes_saved?: number;
  };
  unbilled_entries: TimeExpenseEntry[];
  unbilled_total_usd?: number;
};

export type RunUsage = {
  model_id?: string;
  prompt_tokens: number;
  completion_tokens: number;
  cached_tokens?: number;
  total_tokens: number;
  cost_usd: number;
  latency_ms?: number;
  estimated_minutes_saved?: number;
  billable_value_usd?: number;
  engagement_id?: string;
};

export type ModelPricingEntry = {
  input_per_1m_usd: number;
  output_per_1m_usd: number;
  cached_input_per_1m_usd?: number;
};

export type ModelPricingMap = Record<string, ModelPricingEntry>;

export type MeteringTotals = {
  runs: number;
  prompt_tokens: number;
  completion_tokens: number;
  cached_tokens?: number;
  total_tokens: number;
  cost_usd: number;
  minutes_saved: number;
  billable_value_usd: number;
  retainer_burn_pct: number;
  retainer_budget_usd?: number;
  net_roi_usd?: number;
  roi_multiple?: number;
};

export type MeteringByEngagement = {
  engagement_id: string;
  engagement_name?: string;
  client_id?: string;
  client_name?: string;
  runs: number;
  total_tokens: number;
  cost_usd: number;
  minutes_saved: number;
  billable_value_usd: number;
  retainer_budget_usd?: number;
  retainer_burn_pct?: number;
};

export type MeteringByModel = {
  model_id: string;
  runs: number;
  prompt_tokens: number;
  completion_tokens: number;
  total_tokens: number;
  cost_usd: number;
};

export type MeteringDailyPoint = {
  date: string;
  runs: number;
  total_tokens: number;
  cost_usd: number;
  minutes_saved: number;
  billable_value_usd: number;
};

export type MeteringSummary = {
  totals: MeteringTotals;
  by_engagement: MeteringByEngagement[];
  by_model: MeteringByModel[];
  daily_series: MeteringDailyPoint[];
  active_engagement?: Engagement | null;
  active_client?: Client | null;
};
export type SchedulerStatus = {
  running?: boolean;
  enabled?: boolean;
  disabled_by_env?: boolean;
  tick_secs?: number;
  active_routines?: number;
  paused_routines?: number;
  due_count?: number;
  missed_windows_total?: number;
  next_due_ms?: number | null;
  last_tick_ms?: number | null;
};
export type Status = {
  version: string;
  model_configured: boolean;
  model?: string;
  model_base_url?: string;
  is_loopback_model?: boolean;
  auto_detected?: boolean;
  management_compiled?: boolean;
  engine_mode?: "native" | "browser" | "byok";
  capabilities?: ServerCapabilities;
  scheduler?: SchedulerStatus;
  scheduler_enabled?: boolean;
  person?: Person;
  store_recovered?: string[];
  network_urls?: string[];
};

export type InstallerBundlePayload = {
  ok: boolean;
  token: string;
  token_id: string;
  expires_ms: number;
  hub_url: string;
  hub_urls: string[];
  hub_pubkey_hex?: string;
  hub_fingerprint?: string;
  /** One line (`ergonpair1.…`) with hub address, one-time token and hub key: paste it into Ergon-Setup.exe. */
  pairing_code?: string;
  /** The port the employee PC will use; never the hub's own port. */
  employee_port?: number;
  windows_binary_ready: boolean;
  windows_setup_exe_ready?: boolean;
  phone_urls: string[];
  installers: {
    windows_employee_exe_url?: string;
    windows_employee_url: string;
    windows_employee_cmd: string;
    unix_employee_url: string;
    unix_employee_cmd: string;
  };
};

export async function mintInstallerBundle(
  label = "workstation",
  port?: number,
  ownerPersonId?: string
): Promise<{ ok: true; data: InstallerBundlePayload } | { ok: false; error: string }> {
  try {
    const res = await fetch("/api/management/installer/token", {
      method: "POST",
      credentials: "same-origin",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ label, ...(port ? { port } : {}), ...(ownerPersonId ? { owner_person_id: ownerPersonId } : {}) }),
    });
    const data = (await res.json().catch(() => ({}))) as InstallerBundlePayload & { error?: string };
    if (!res.ok) return { ok: false, error: data?.error || `HTTP ${res.status}` };
    return { ok: true, data };
  } catch (err) {
    return { ok: false, error: err instanceof Error ? err.message : "Network error" };
  }
}
export type DetectedGateway = {
  base_url: string;
  model_id: string;
  label: string;
  models?: string[];
};
export type ModelConfigPayload = {
  model_base_url: string;
  model_id: string;
  has_api_key: boolean;
  model_configured: boolean;
  is_loopback: boolean;
  auto_detected?: boolean;
  engine_mode?: "native" | "browser" | "byok";
  detected_gateways?: DetectedGateway[];
  model_pricing?: ModelPricingMap;
};
export type PersonalModelConfigPayload = {
  has_personal_key: boolean;
  personal_base_url: string | null;
  personal_model_id: string | null;
  using_personal: boolean;
  effective_base_url: string;
  effective_model_id: string;
  effective_configured: boolean;
  company_configured: boolean;
  company_base_url: string;
  company_model_id: string;
};
export type WorkspaceFile = {
  path: string;
  name: string;
  size: number;
  mtime_ms: number;
  ext: string;
};
export type WorkspaceFileContent = {
  path: string;
  name: string;
  size: number;
  mtime_ms: number;
  ext: string;
  is_binary: boolean;
  content: string;
  sha256?: string;
  /** PDF, Word, Excel and PowerPoint files preview as their extracted text (v0.9.0+). */
  extracted?: { kind: string; format: "markdown" | "csv"; sheets?: string[]; sheet?: string | null; pages?: number };
  extract_error?: string;
};

/** Largest file the desk uploads (matches the server). */
export const MAX_UPLOAD_BYTES = 25 * 1024 * 1024;

/** A file as an upload body, byte-exact: every file travels base64-encoded,
 *  so PDFs, Office files, images and non-UTF-8 CSVs arrive uncorrupted. */
export async function fileUploadBody(file: File): Promise<{ content: string; encoding: "base64" }> {
  const buf = new Uint8Array(await file.arrayBuffer());
  let bin = "";
  const chunk = 0x8000;
  for (let i = 0; i < buf.length; i += chunk) {
    bin += String.fromCharCode(...buf.subarray(i, i + chunk));
  }
  return { content: btoa(bin), encoding: "base64" };
}

/** Whether a workspace file can be saved as Word (.md/.txt) or Excel (.csv/.tsv). */
export function exportTarget(path: string): "docx" | "xlsx" | null {
  const ext = (path.split(".").pop() || "").toLowerCase();
  if (ext === "md" || ext === "markdown" || ext === "txt") return "docx";
  if (ext === "csv" || ext === "tsv") return "xlsx";
  return null;
}
export type LiveRunStep = {
  id?: string;
  step_id?: string;
  tool: string;
  label?: string;
  plugin_id?: string;
  plugin_name?: string;
  mode?: "local" | "cloud";
  status: "running" | "done" | "error" | "waiting";
  elapsed_ms?: number;
  started_ms?: number;
  finished_ms?: number;
  raw: string;
  file?: string;
  depends_on?: string[];
  child_items?: PipelineChildItemState[];
};
export type RecoverableRun = {
  run_id: string;
  thread_id: string;
  person_id: string;
  task: string;
  started_ms: number;
  updated_ms: number;
  steps: string[];
  written_files?: string[];
  status: string;
  error?: string | null;
  resume_count?: number;
  can_resume?: boolean;
};
export type LiveRun = {
  active: boolean;
  run_id: string;
  thread_id: string;
  task: string;
  started_ms: number;
  elapsed_ms?: number;
  steps: (string | LiveRunStep)[];
  cancelled?: boolean;
  kind?: string;
  routine_id?: string | null;
  routine_name?: string | null;
};
export type LiveRunStatus = {
  active: boolean;
  status?: string;
  run_id?: string;
  thread_id: string;
  task: string;
  started_ms: number;
  elapsed_ms?: number;
  steps: (string | LiveRunStep)[];
  cancelled?: boolean;
  model_configured?: boolean;
  recoverable_runs?: RecoverableRun[];
  runs?: LiveRun[];
};
export type FileRevision = {
  rev_id: string;
  path: string;
  ts: number;
  size: number;
  sha256?: string;
  reason?: string;
  content?: string;
  preview?: string;
};
export type FileDiffLine = {
  kind: "context" | "add" | "del" | "hunk";
  text: string;
  old_line?: number | null;
  new_line?: number | null;
};
export type FileDiffHunk = {
  header?: string;
  old_start?: number;
  old_count?: number;
  new_start?: number;
  new_count?: number;
  lines: FileDiffLine[];
};
export type FileDiffPayload = {
  path?: string;
  rev_a?: string;
  rev_b?: string;
  added: number;
  removed: number;
  unchanged?: number;
  hunks: FileDiffHunk[];
  unified?: string;
};
export type PipelineStepKind = "skill" | "agent" | "checkpoint" | "export" | "deliver" | "subpipeline";
export type PipelineCheckpointInputMode = "approve_reject" | "choice" | "text";
export type PipelineWhen = "always" | "on_anomaly" | "on_previous_ok" | "on_all_ok" | (string & {});
export type PipelineOnError = "fail" | "continue" | `goto:${string}`;

export type PipelineCheckpointSpec = {
  prompt: string;
  input_mode: PipelineCheckpointInputMode;
  choices?: string[];
  inspect_files?: string[];
};

export type PipelineExportSpec = {
  path: string;
  format: "docx" | "xlsx" | "pdf";
  output?: string | null;
};

export type PipelineDeliverSpec = {
  connector_id: string;
  payload?: unknown;
  file?: string;
};

export type PipelineStepSpec = {
  id: string;
  label: string;
  kind: PipelineStepKind;
  skill_id?: string;
  args?: Record<string, unknown>;
  prompt?: string;
  checkpoint?: PipelineCheckpointSpec;
  export?: PipelineExportSpec;
  deliver?: PipelineDeliverSpec;
  routine_id?: string;
  inputs?: Record<string, string>;
  when?: PipelineWhen;
  depends_on?: string[];
  for_each?: string;
  timeout_secs?: number;
  retry_max?: number;
  retry_backoff_ms?: number;
  on_error?: PipelineOnError;
};

export type PipelineChildItemState = {
  step_id: string;
  index?: number;
  item?: string;
  status: "ok" | "waiting_human" | "failed" | "skipped" | "pending" | "running";
  started_ms?: number;
  finished_ms?: number;
  output?: string;
  files?: string[];
  metrics?: Record<string, unknown>;
  error?: string | null;
};

export type PipelineStepState = {
  step_id: string;
  label?: string;
  kind: PipelineStepKind | string;
  status: "ok" | "waiting_human" | "failed" | "skipped" | "pending" | "running";
  started_ms?: number;
  finished_ms?: number;
  output?: string;
  files?: string[];
  metrics?: Record<string, unknown>;
  checkpoint_id?: string | null;
  human_answer?: string | null;
  human_action?: "approve" | "reject" | "answer" | null;
  error?: string | null;
  usage?: RunUsage;
  depends_on?: string[];
  child_items?: PipelineChildItemState[];
  attempts?: number;
  subpipeline_run_id?: string;
};

export type PipelinePendingCheckpoint = {
  checkpoint_id: string;
  step_index: number;
  step_id?: string;
  prompt: string;
  input_mode: PipelineCheckpointInputMode;
  choices?: string[];
  inspect_files?: string[];
  created_ms?: number;
  kind?: string;
  deliver?: PipelineDeliverSpec;
  connector_id?: string;
  connector_name?: string;
  delivery_url?: string;
  payload_preview?: string;
};

export type PendingCheckpoint = PipelinePendingCheckpoint;

export type PipelineAgentSnapshot = {
  messages: unknown[];
  written: string[];
  budget_used: number;
};

export type AgentSnapshot = PipelineAgentSnapshot;

export type PipelineRunStatus =
  | "running"
  | "paused_checkpoint"
  | "interrupted"
  | "completed"
  | "failed"
  | "cancelled";

export type PipelineRun = {
  run_id: string;
  routine_id?: string | null;
  routine_name?: string;
  thread_id?: string;
  status: PipelineRunStatus;
  current_step_index: number;
  created_ms: number;
  updated_ms: number;
  inputs?: Record<string, string>;
  steps?: PipelineStepSpec[];
  steps_v2?: PipelineStepSpec[];
  step_states: PipelineStepState[];
  pending_checkpoint?: PipelinePendingCheckpoint | null;
  pending_checkpoints?: PipelinePendingCheckpoint[];
  agent_snapshot?: PipelineAgentSnapshot | null;
  step_snapshots?: Record<string, PipelineAgentSnapshot>;
  error?: string | null;
  engagement_id?: string | null;
  usage?: RunUsage;
};

export function getPendingCheckpoints(run: PipelineRun): PipelinePendingCheckpoint[] {
  const list: PipelinePendingCheckpoint[] = [];
  const seen = new Set<string>();
  const add = (cp: PipelinePendingCheckpoint | null | undefined) => {
    if (!cp || typeof cp !== "object" || !cp.checkpoint_id) return;
    if (seen.has(cp.checkpoint_id)) return;
    seen.add(cp.checkpoint_id);
    list.push(cp);
  };
  if (Array.isArray(run.pending_checkpoints)) {
    for (const cp of run.pending_checkpoints) add(cp);
  }
  add(run.pending_checkpoint);
  return list;
}

export type PipelineValidationResult = {
  ok: boolean;
  valid: boolean;
  errors: string[];
  topological_order: string[];
  stages?: string[][];
};

export type PipelineResumePayload = {
  checkpoint_id?: string;
  decision?: "approve" | "reject" | "answer";
  text?: string;
  action?: "approve" | "reject" | "answer";
  answer?: string;
  choice?: string;
  override_args?: Record<string, unknown>;
};

export type RoutineRunRecord = {
  run_id: string;
  routine_id: string;
  started_ms: number;
  finished_ms?: number | null;
  status: string;
  receipt_id?: string | null;
  thread_id?: string | null;
  summary?: string;
};
export type Routine = {
  id: string;
  name: string;
  prompt: string;
  schedule: string;
  cadence?: string;
  interval_secs?: number | null;
  tz?: string;
  tz_offset_mins?: number | null;
  skill_id?: string;
  enabled: boolean;
  last_run_ts?: number | null;
  next_run_ms?: number | null;
  missed_windows?: number;
  last_status?: string;
  last_run_verified?: "verified" | "drift" | null;
  last_run_receipt_sha256?: string | null;
  last_run_receipt_id?: string | null;
  run_count?: number;
  created_ts?: number;
  steps?: string[];
  steps_v2?: PipelineStepSpec[];
  expected_inputs?: string[];
  pack_deliverables?: boolean;
  recent_runs?: RoutineRunRecord[];
  /** How the server reads the schedule ("weekdays 08:30", "every 1h"). */
  cadence_label?: string;
  /** One of the company's own standing jobs, shown to whoever manages the company. */
  company?: boolean;
};

export function isDeterministicRoutine(rt: Pick<Routine, "skill_id" | "steps_v2">): boolean {
  if (Array.isArray(rt.steps_v2) && rt.steps_v2.length > 0) {
    return rt.steps_v2.every(
      (s) => s.kind === "skill" || s.kind === "export" || s.kind === "checkpoint" || s.kind === "subpipeline"
    );
  }
  return Boolean(rt.skill_id && rt.skill_id.trim());
}
export type MemoryIssue = {
  line: number;
  kind: "conflict" | "duplicate" | "stale_ref";
  text: string;
  detail: string;
  related_line?: number | null;
  removable?: boolean;
};
export type MemoryHealth = {
  status: "healthy" | "issues";
  learned_count: number;
  issue_count: number;
  conflicts: number;
  duplicates: number;
  stale_refs: number;
  issues: MemoryIssue[];
};
export type WorkspacePolicyProfile = "fast_internal" | "strict_client" | "air_gapped";
export type WorkspacePolicy = {
  person_id?: string;
  profile: WorkspacePolicyProfile;
  label: string;
  summary: string;
  strict_citation_gate: boolean;
  approval_gate_mode: string;
  redact_host_paths: boolean;
  block_outbound_fetch: boolean;
  isolate_active_engagement?: boolean;
  updated_ms?: number;
};
export type HandoffLeakFinding = {
  kind: string;
  severity: string;
  file: string;
  line: number;
  excerpt: string;
  fix: string;
};
export type HandoffLeakScan = {
  clean: boolean;
  leak_count: number;
  host_path_count: number;
  secret_count: number;
  env_snippet_count: number;
  pii_count: number;
  findings: HandoffLeakFinding[];
};
export type HandoffDryRunResult = {
  ok: boolean;
  dry_run: boolean;
  would_block: boolean;
  policy: WorkspacePolicy;
  scan: HandoffLeakScan;
};
export type PlaybookPreviewStep = {
  step: number;
  prompt: string;
  skill_id?: string | null;
  mode: "read_only" | "read_and_write";
  referenced_paths: string[];
  predicted_outputs: string[];
};
export type PlaybookFileImpact = {
  path: string;
  role: string;
  step?: string | null;
  exists_in_workspace: boolean;
  history_revisions: number;
  reversible: boolean;
};
export type PlaybookPreviewResult = {
  routine_id: string;
  name: string;
  schedule: string;
  dry_run: boolean;
  zero_side_effects: boolean;
  step_count: number;
  steps: PlaybookPreviewStep[];
  expected_inputs: string[];
  matched_workspace_files: string[];
  file_impacts: PlaybookFileImpact[];
  pack_deliverables: boolean;
  rollback: {
    safe: boolean;
    badge: string;
    history_snapshots_enabled: boolean;
    existing_snapshots: number;
    reversible_paths: number;
    note: string;
  };
  generated_ms: number;
};
export type StarterPlaybook = {
  id: string;
  name: string;
  summary: string;
  schedule: string;
  skill_id: string;
  prompt: string;
  steps: string[];
  steps_v2?: PipelineStepSpec[];
  expected_inputs: string[];
  pack_deliverables: boolean;
  sample_title?: string;
  sample_sections?: string[];
  sha256?: string;
  verified?: boolean;
};
export type StarterLaunchResult = {
  ok: boolean;
  starter_id: string;
  sha256?: string;
  routine?: Routine;
  run?: PipelineRun;
  created_files?: string[];
  seeded_inputs?: string[];
  summary?: string;
  preview?: PlaybookPreviewResult | null;
};
export type VaultSearchMode = "hybrid" | "bm25" | "exact";
export type VaultSearchScope = "all" | "files" | "receipts" | "memory";

export type VaultChunkHit = {
  chunk_id: string;
  score: number;
  bm25_score?: number;
  semantic_score?: number;
  page?: number | null;
  sheet?: string | null;
  line_start: number;
  line_end: number;
  heading?: string | null;
  excerpt: string;
};

export type VaultFileHit = {
  path: string;
  name?: string;
  ext?: string;
  size?: number;
  mtime_ms?: number;
  score?: number;
  chunks: VaultChunkHit[];
};

export type VaultIndexStats = {
  total_files: number;
  total_chunks: number;
  indexed_bytes: number;
  semantic_enabled: boolean;
};

export type VaultSearchResponse = {
  query?: string;
  mode?: VaultSearchMode;
  scope?: VaultSearchScope;
  total?: number;
  results?: SearchHit[];
  files?: Array<{
    path?: string;
    name?: string;
    size?: number;
    mtime_ms?: number;
    ext?: string;
    chunks?: VaultChunkHit[];
  }>;
  file_hits?: VaultFileHit[];
  receipts?: Array<{ id?: string; thread_id?: string; task?: string; summary?: string; ts?: number }>;
  memory?: Array<{ line?: number | string; text?: string }>;
  index_stats?: VaultIndexStats;
};

export type VaultReindexResult = {
  ok: boolean;
  indexed_files: number;
  total_chunks: number;
  indexed_bytes?: number;
  semantic_enabled?: boolean;
  elapsed_ms: number;
  index_stats?: VaultIndexStats;
};

export type VaultAggregateRequest = {
  glob: string;
  sheet?: string;
  where?: TableWhereFilter[];
  group_by?: string[];
  aggregates: TableAggregateSpec[];
  sort?: { col: string; dir: "asc" | "desc" };
  limit?: number;
  save_as?: string;
  client_id?: string;
  engagement_id?: string;
};

export type VaultAggregateResult = {
  ok: boolean;
  columns: string[];
  rows: string[][];
  source_files: string[];
  row_count: number;
  saved_path?: string;
};

export type SearchHit = {
  kind: "file" | "receipt" | "skill" | "routine" | "memory" | "thread";
  id: string;
  title: string;
  subtitle?: string;
  path?: string;
  thread_id?: string;
  ts?: number;
  score?: number;
  chunks?: VaultChunkHit[];
  line_start?: number;
  line_end?: number;
  page?: number;
  sheet?: string;
};
export type ReceiptRecord = {
  id: string;
  thread_id?: string;
  task: string;
  summary?: string;
  status: "finished" | "waiting" | "stopped";
  files: string[];
  date?: string;
  ts: number;
  sha256?: string;
  prev_sha256?: string;
  engagement_id?: string;
  usage?: RunUsage;
};
export type ThreadRow = {
  id: string;
  title?: string;
  messages?: number;
  state?: "waiting" | "finished" | "none";
  kind?: "main" | "sub_chat" | string;
  parent_session_id?: string | null;
  rank?: "commander" | "knight" | "scout" | "sentinel" | "tactician" | string | null;
  status?: "active" | "waiting" | "done" | "paused" | string;
  summary?: string;
  scope?: string;
};
export type Thread = { id: string; title?: string; messages: Msg[] };
export type Update = {
  current?: string;
  latest?: string;
  available?: boolean;
  staged?: string;
  applied?: string;
  installed?: string;
  mode?: "off" | "notify" | "auto" | string;
  can_apply?: boolean;
  can_manage?: boolean;
  is_admin?: boolean;
  gated?: boolean;
  dev_build?: boolean;
  notes?: string;
  release_url?: string;
  error?: string;
  checked_at?: number;
};
export type Decision = {
  id: string;
  kind: string;
  summary: string;
  status: string;
  outcome?: string;
  thread_id?: string;
  path?: string;
  ts?: number;
  resolved_ts?: number;
  /** Tripwire decisions: plain-language detail, severity and the likely source. */
  detail?: string;
  severity?: string;
  stopped?: boolean;
  source?: { kind?: string; value?: string } | null;
  run_id?: string;
  input_mode?: PipelineCheckpointInputMode;
  choices?: string[];
  inspect_files?: string[];
  answer?: string;
  connector_id?: string;
  connector_name?: string;
  connector_kind?: string;
  target_url?: string;
  url?: string;
  method?: string;
  payload_preview?: string;
  payload_sha256?: string;
  server_id?: string;
  server_name?: string;
  tool_name?: string;
  arguments_preview?: string;
  args_preview?: string;
  engagement_id?: string;
  engagement_name?: string;
  client_name?: string;
  retainer_budget_usd?: number;
  spent_usd?: number;
  projected_usd?: number;
  estimated_cost_usd?: number;
  tool_package_id?: string;
  description?: string;
  params?: string[];
  test_report?: ToolTestReport;
};
export type Offer = {
  id: string;
  title: string;
  detail: string;
  status: string;
  item_id?: string;
  ts?: number;
  kind?: string;
  key?: string;
  template?: string;
  author?: string;
  plugin_id?: string;
  setup_kind?: string;
  setup_label?: string;
};
export type SuiteItem = {
  id: string;
  kind: string;
  name: string;
  description: string;
  fields?: string[];
  params?: string[];
  template?: string;
  url?: string;
  agent_tools_url?: string;
  auto_install?: boolean;
};
export type LibraryItem = {
  id: string;
  kind: string;
  name: string;
  description: string;
  author: string;
  builtin?: boolean;
  params?: string[];
  tests?: ToolTestCase[];
  test_report?: ToolTestReport | null;
  version?: number;
  template?: string;
  url?: string;
  agent_tools_url?: string;
  auto_install?: boolean;
};
export type BriefJob = {
  id?: string;
  task: string;
  date?: string;
  summary?: string;
  files?: string[];
  thread_id?: string;
  ts?: number;
  sha256?: string;
  engagement_id?: string;
  usage?: RunUsage;
  task_family?: string;
  quality_bar?: {
    task_family: string;
    status: string;
    score: number;
    best_score: number;
  } | null;
};
export type Brief = {
  date?: string;
  person?: string;
  headline?: string;
  finished?: BriefJob[];
  stopped?: BriefJob[];
  suite_size?: number;
  library_size?: number;
  learned_recently?: string[];
  quality_bars?: QualityBar[];
};
export type TodayEvent = { ts?: number; kind?: string; title?: string; detail?: string; files?: string[]; severity?: string; action?: string };
export type SecurityEvent = {
  id: string;
  ts: number;
  code: string;
  severity: "info" | "notice" | "warning" | "critical" | string;
  title: string;
  detail: string;
  action: string;
  repeats?: number;
};
export type SecurityPayload = {
  armed: { id: string; label: string; detail: string }[];
  events: SecurityEvent[];
  last_24h: { events: number; critical: number; blocked: number };
  log: { verified: boolean; length: number; head_hash: string };
  bans: { ip: string; until_ms: number; bans: number; probed?: string[] }[];
  policy: { allow_hosts: string[]; block_hosts: string[]; allow_private_env?: boolean };
  can_edit: boolean;
};

/** Tripwire honeytraps exist on native Ergon v0.8.0+ (never in the browser edition). */
export function hasTripwire(status: Status | null | "error" | undefined): boolean {
  if (isWebStandalone() || !status || status === "error") return false;
  return status.capabilities?.tripwire === true;
}

export type BackupOffsiteConfig = {
  kind: "none" | "folder" | "s3";
  folder_path: string;
  s3_endpoint: string;
  s3_bucket: string;
  s3_region: string;
  s3_prefix: string;
  s3_path_style: boolean;
  s3_credentials_configured?: boolean;
};

export type BackupConfig = {
  enabled: boolean;
  interval_hours: number;
  retention_count: number;
  local_dir: string;
  effective_local_dir?: string;
  offsite: BackupOffsiteConfig;
};

export type BackupRuntimeState = {
  last_run_ms: number | null;
  last_backup_name: string | null;
  last_backup_sha256: string | null;
  last_file_count: number | null;
  last_zip_bytes: number | null;
  last_offsite_status: string | null;
  last_error: string | null;
};

export type BackupListEntry = {
  name: string;
  size_bytes: number;
  modified_ms: number;
  sha256: string | null;
  created_at_utc: string | null;
  file_count: number | null;
  kind: "backup" | "pre_restore";
};

export type BackupsPayload = {
  config: BackupConfig;
  state: BackupRuntimeState;
  backups: BackupListEntry[];
  can_edit: boolean;
};

export type BackupRunResponse = {
  ok: boolean;
  backup: {
    filename: string;
    sha256: string;
    manifest_sha256: string;
    file_count: number;
    total_bytes: number;
    zip_bytes: number;
    created_at_utc: string;
    pruned_local: string[];
    offsite?: { kind: string; ok: boolean; target: string; detail: string } | null;
  };
  state: BackupRuntimeState;
  backups: BackupListEntry[];
};

export type BackupRestoreResponse = {
  ok: boolean;
  restore: {
    archive: string;
    restored_files: number;
    total_bytes: number;
    archive_sha256: string;
    manifest_sha256: string;
    verified_on_disk: boolean;
    pre_restore_snapshot: string | null;
  };
  backups: BackupListEntry[];
};

/** Full-instance backups exist on native Ergon (never in standalone browser mode). */
export function hasBackups(status: Status | null | "error" | undefined): boolean {
  if (isWebStandalone() || !status || status === "error") return false;
  return status.capabilities?.backups === true;
}
export type TodayPayload = { date?: string; events?: TodayEvent[] };
export type GraphNode = { id: string; kind: string; label?: string; detail?: string };
export type GraphEdge = { from: string; to: string; kind?: string };
export type GraphPayload = { nodes?: GraphNode[]; edges?: GraphEdge[] };

export type Res<T> =
  | { ok: true; data: T }
  | { ok: false; error: string; status: number; current_sha256?: string };

export function isWebStandalone(): boolean {
  return typeof window !== "undefined" && Boolean((window as unknown as { __ERGON_WEB_ENGINE__?: boolean }).__ERGON_WEB_ENGINE__);
}

function isAtLeastMinor(version: string | undefined, minMinor: number): boolean {
  if (!version) return false;
  const m = /^v?(\d+)\.(\d+)/.exec(version.trim());
  if (!m) return false;
  const major = Number(m[1]);
  const minor = Number(m[2]);
  return major > 0 || minor >= minMinor;
}

/** Progressive v0.5.0 API detector: avoids 404 console noise against v0.4.0 servers while
 *  lighting up live SSE, /api/skills, /api/routines, /api/search, and /api/receipts automatically on v0.5.0+. */
export function hasV050Api(
  status: Status | null | "error" | undefined,
  cap?: keyof ServerCapabilities
): boolean {
  if (isWebStandalone()) return true;
  if (!status || status === "error") return false;
  if (cap && typeof status.capabilities?.[cap] === "boolean") {
    return Boolean(status.capabilities[cap]);
  }
  return isAtLeastMinor(status.version, 5);
}

/** Progressive v0.7.0 API detector: activates file history/diff/restore, background scheduler
 *  controls/run history, audit bundle export, and /api/people/switch automatically on v0.7.0+
 *  while keeping pre-v0.7.0 servers completely free of 404 console errors. */
export function hasV070Api(
  status: Status | null | "error" | undefined,
  cap?: keyof ServerCapabilities
): boolean {
  if (isWebStandalone()) return true;
  if (!status || status === "error") return false;
  if (cap && typeof status.capabilities?.[cap] === "boolean") {
    return Boolean(status.capabilities[cap]);
  }
  if (!cap && status.capabilities) {
    if (
      status.capabilities.file_history ||
      status.capabilities.audit_bundle ||
      typeof status.capabilities.scheduler === "boolean"
    ) {
      return true;
    }
  }
  return isAtLeastMinor(status.version, 7);
}

const CRON_MONTHS: Record<string, number> = {
  jan: 1, feb: 2, mar: 3, apr: 4, may: 5, jun: 6,
  jul: 7, aug: 8, sep: 9, oct: 10, nov: 11, dec: 12,
};
const CRON_DOW: Record<string, number> = {
  sun: 0, mon: 1, tue: 2, wed: 3, thu: 4, fri: 5, sat: 6,
};

function parseCronToken(token: string, min: number, max: number, names?: Record<string, number>): number | null {
  const clean = token.trim().toLowerCase();
  if (!clean) return null;
  if (names && clean in names) return names[clean];
  if (!/^\d+$/.test(clean)) return null;
  const n = Number(clean);
  if (!Number.isInteger(n) || n < min || n > max) return null;
  return n;
}

function parseCronField(
  raw: string,
  min: number,
  max: number,
  names?: Record<string, number>,
  wrapSevenToZero = false
): Set<number> | null {
  const field = raw.trim().toLowerCase();
  if (!field) return null;
  const out = new Set<number>();
  for (const part of field.split(",")) {
    const seg = part.trim();
    if (!seg) return null;
    const slashParts = seg.split("/");
    if (slashParts.length > 2) return null;
    const [rangePart, stepPart] = slashParts;
    let step = 1;
    if (stepPart !== undefined) {
      if (!/^\d+$/.test(stepPart)) return null;
      step = Number(stepPart);
      if (!Number.isInteger(step) || step <= 0) return null;
    }
    let start = min;
    let end = max;
    if (rangePart === "*") {
      start = min;
      end = max;
    } else if (rangePart.includes("-")) {
      const dashParts = rangePart.split("-");
      if (dashParts.length !== 2) return null;
      const a = parseCronToken(dashParts[0], min, max, names);
      const b = parseCronToken(dashParts[1], min, max, names);
      if (a === null || b === null || a > b) return null;
      start = a;
      end = b;
    } else {
      const single = parseCronToken(rangePart, min, max, names);
      if (single === null) return null;
      start = single;
      end = stepPart !== undefined ? max : single;
    }
    for (let v = start; v <= end; v += step) {
      out.add(wrapSevenToZero && v === 7 ? 0 : v);
    }
  }
  return out.size > 0 ? out : null;
}

export type ParsedCron = {
  minutes: Set<number>;
  hours: Set<number>;
  dom: Set<number>;
  months: Set<number>;
  dow: Set<number>;
  domWildcard: boolean;
  dowWildcard: boolean;
};

export function parseCronExpression(expr: string): ParsedCron | null {
  const parts = String(expr || "").trim().split(/\s+/);
  if (parts.length !== 5) return null;
  const minutes = parseCronField(parts[0], 0, 59);
  const hours = parseCronField(parts[1], 0, 23);
  const dom = parseCronField(parts[2], 1, 31);
  const months = parseCronField(parts[3], 1, 12, CRON_MONTHS);
  const dow = parseCronField(parts[4], 0, 7, CRON_DOW, true);
  if (!minutes || !hours || !dom || !months || !dow) return null;
  return {
    minutes,
    hours,
    dom,
    months,
    dow,
    domWildcard: parts[2].trim() === "*",
    dowWildcard: parts[4].trim() === "*",
  };
}

export function isCronExpression(expr: string): boolean {
  return String(expr || "").trim().split(/\s+/).length === 5;
}

export function validateCronExpression(expr: string): { valid: boolean; error?: string; summary?: string } {
  const trimmed = String(expr || "").trim();
  if (!trimmed) return { valid: false, error: "Schedule cannot be empty." };
  const parts = trimmed.split(/\s+/);
  if (parts.length !== 5) {
    return { valid: false, error: "Cron expression must have 5 fields: min hour day month weekday." };
  }
  const parsed = parseCronExpression(trimmed);
  if (!parsed) {
    return { valid: false, error: "Invalid 5-field cron syntax (check ranges like 0-59, 0-23, 1-31, 1-12, 0-6)." };
  }
  return { valid: true, summary: `Valid 5-field cron (${parts.join(" ")})` };
}

export function validateRoutineSchedule(schedule: string): { valid: boolean; error?: string } {
  const trimmed = String(schedule || "").trim();
  if (!trimmed) return { valid: false, error: "Schedule cannot be empty." };
  const raw = trimmed.toLowerCase();
  if (raw === "manual" || raw === "hourly" || raw === "every hour") {
    return { valid: true };
  }
  const everyMatch = /^every\s+(\d+)\s*(s|sec|secs|seconds?|m|min|mins|minutes?|h|hr|hrs|hours?|d|day|days?)$/.exec(raw);
  if (everyMatch) {
    return Number(everyMatch[1]) >= 1
      ? { valid: true }
      : { valid: false, error: "Interval must be at least 1." };
  }
  const dailyMatch = /^(?:daily|every\s+day|every\s+weekday)(?:\s+(\d{1,2}):(\d{2}))?$/.exec(raw);
  if (dailyMatch) {
    if (dailyMatch[1] !== undefined) {
      const hh = Number(dailyMatch[1]);
      const mm = Number(dailyMatch[2]);
      if (hh > 23 || mm > 59) {
        return { valid: false, error: "Time must use 24-hour HH:MM (00:00 to 23:59)." };
      }
    }
    return { valid: true };
  }
  const weeklyMatch = /^(?:weekly|every)\s+(sun|mon|tue|wed|thu|fri|sat)[a-z]*(?:\s+(\d{1,2}):(\d{2}))?$/.exec(raw);
  if (weeklyMatch) {
    if (weeklyMatch[2] !== undefined) {
      const hh = Number(weeklyMatch[2]);
      const mm = Number(weeklyMatch[3]);
      if (hh > 23 || mm > 59) {
        return { valid: false, error: "Time must use 24-hour HH:MM (00:00 to 23:59)." };
      }
    }
    return { valid: true };
  }
  return validateCronExpression(trimmed);
}

export function validateRoutineTimezone(tz: string): { valid: boolean; error?: string } {
  const zone = String(tz || "").trim();
  if (!zone) return { valid: false, error: "Select a timezone." };
  if (zone.toUpperCase() === "UTC") return { valid: true };
  try {
    new Intl.DateTimeFormat("en-US", { timeZone: zone }).format(0);
    return { valid: true };
  } catch {
    return { valid: false, error: `Unknown IANA timezone "${zone}".` };
  }
}

export function resolveTzOffsetMins(tz?: string, tzOffsetMins?: number | null, atMs = Date.now()): number {
  if (typeof tzOffsetMins === "number" && Number.isFinite(tzOffsetMins)) {
    return Math.round(tzOffsetMins);
  }
  const zone = String(tz || "").trim();
  if (zone.toUpperCase() === "UTC") return 0;
  if (zone && typeof Intl !== "undefined" && Intl.DateTimeFormat) {
    try {
      const parts = new Intl.DateTimeFormat("en-US", {
        timeZone: zone,
        timeZoneName: "shortOffset",
      }).formatToParts(new Date(atMs));
      const tzPart = parts.find((p) => p.type === "timeZoneName")?.value ?? "";
      if (tzPart === "GMT" || tzPart === "UTC") return 0;
      const m = /^GMT([+-])(\d{1,2})(?::?(\d{2}))?$/i.exec(tzPart);
      if (m) {
        const sign = m[1] === "-" ? -1 : 1;
        return sign * (Number(m[2]) * 60 + Number(m[3] || 0));
      }
    } catch {
      // Fallback to local offset below
    }
  }
  return -new Date(atMs).getTimezoneOffset();
}

function nextCronRunMs(cron: ParsedCron, fromMs: number, offsetMins: number): number | null {
  const offsetMs = offsetMins * 60_000;
  const startMinute = Math.floor((fromMs + offsetMs) / 60_000) + 1;
  const cursor = new Date(startMinute * 60_000);
  const limitMs = startMinute * 60_000 + 366 * 86_400_000;
  while (cursor.getTime() <= limitMs) {
    const mon = cursor.getUTCMonth() + 1;
    if (!cron.months.has(mon)) {
      cursor.setUTCMonth(cursor.getUTCMonth() + 1, 1);
      cursor.setUTCHours(0, 0, 0, 0);
      continue;
    }
    const dom = cursor.getUTCDate();
    const dow = cursor.getUTCDay();
    const dayMatches =
      cron.domWildcard && cron.dowWildcard
        ? true
        : cron.domWildcard
          ? cron.dow.has(dow)
          : cron.dowWildcard
            ? cron.dom.has(dom)
            : cron.dom.has(dom) || cron.dow.has(dow);
    if (!dayMatches) {
      cursor.setUTCDate(dom + 1);
      cursor.setUTCHours(0, 0, 0, 0);
      continue;
    }
    const hr = cursor.getUTCHours();
    if (!cron.hours.has(hr)) {
      cursor.setUTCHours(hr + 1, 0, 0, 0);
      continue;
    }
    const min = cursor.getUTCMinutes();
    if (!cron.minutes.has(min)) {
      cursor.setUTCMinutes(min + 1, 0, 0);
      continue;
    }
    return cursor.getTime() - offsetMs;
  }
  return null;
}

/** Parses routine cadence strings ("every 15m", "hourly", "daily 09:00", "weekly mon",
 *  5-field cron, or interval_secs) with optional timezone offset to estimate next execution epoch ms. */
export function estimateNextRunMs(
  schedule: string,
  fromMs = Date.now(),
  intervalSecs?: number | null,
  tzOffsetMins?: number | null,
  tz?: string
): number | null {
  if (typeof intervalSecs === "number" && Number.isFinite(intervalSecs) && intervalSecs > 0) {
    return fromMs + intervalSecs * 1000;
  }
  const trimmed = String(schedule || "").trim();
  const raw = trimmed.toLowerCase();
  if (!raw || raw === "manual") return null;
  const cron = parseCronExpression(trimmed);
  if (cron) {
    const offset = resolveTzOffsetMins(tz, tzOffsetMins, fromMs);
    return nextCronRunMs(cron, fromMs, offset);
  }
  const everyMatch = /^every\s+(\d+)\s*(s|sec|secs|seconds?|m|min|mins|minutes?|h|hr|hrs|hours?|d|day|days?)$/.exec(raw);
  if (everyMatch) {
    const n = Math.max(1, Number(everyMatch[1]));
    const unit = everyMatch[2];
    const mult = unit.startsWith("s")
      ? 1000
      : unit.startsWith("m")
        ? 60_000
        : unit.startsWith("h")
          ? 3_600_000
          : 86_400_000;
    return fromMs + n * mult;
  }
  if (raw === "hourly" || raw === "every hour") return fromMs + 3_600_000;
  const dailyMatch = /^(?:daily|every\s+day|every\s+weekday)(?:\s+(\d{1,2}):(\d{2}))?$/.exec(raw);
  if (dailyMatch) {
    const hh = Math.min(23, Number(dailyMatch[1] ?? 9));
    const mm = Math.min(59, Number(dailyMatch[2] ?? 0));
    const offset = tz || typeof tzOffsetMins === "number" ? resolveTzOffsetMins(tz, tzOffsetMins, fromMs) : null;
    if (offset !== null) {
      const offsetMs = offset * 60_000;
      const next = new Date(fromMs + offsetMs);
      next.setUTCSeconds(0, 0);
      next.setUTCHours(hh, mm, 0, 0);
      if (next.getTime() <= fromMs + offsetMs) next.setUTCDate(next.getUTCDate() + 1);
      if (raw.includes("weekday")) {
        while (next.getUTCDay() === 0 || next.getUTCDay() === 6) next.setUTCDate(next.getUTCDate() + 1);
      }
      return next.getTime() - offsetMs;
    }
    const next = new Date(fromMs);
    next.setSeconds(0, 0);
    next.setHours(hh, mm, 0, 0);
    if (next.getTime() <= fromMs) next.setDate(next.getDate() + 1);
    if (raw.includes("weekday")) {
      while (next.getDay() === 0 || next.getDay() === 6) next.setDate(next.getDate() + 1);
    }
    return next.getTime();
  }
  const weeklyMatch = /^(?:weekly|every)\s+(sun|mon|tue|wed|thu|fri|sat)[a-z]*(?:\s+(\d{1,2}):(\d{2}))?$/.exec(raw);
  if (weeklyMatch) {
    const days = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
    const targetDay = days.indexOf(weeklyMatch[1]);
    const hh = Math.min(23, Number(weeklyMatch[2] ?? 9));
    const mm = Math.min(59, Number(weeklyMatch[3] ?? 0));
    const next = new Date(fromMs);
    next.setSeconds(0, 0);
    next.setHours(hh, mm, 0, 0);
    let delta = (targetDay - next.getDay() + 7) % 7;
    if (delta === 0 && next.getTime() <= fromMs) delta = 7;
    next.setDate(next.getDate() + delta);
    return next.getTime();
  }
  return fromMs + 3_600_000;
}

export function formatCountdown(targetMs: number | null | undefined, nowMs = Date.now()): string {
  if (!targetMs || !Number.isFinite(targetMs)) return "Scheduled";
  const diffSec = Math.round((targetMs - nowMs) / 1000);
  if (diffSec <= 0) return "Due now";
  if (diffSec < 60) return `in ${diffSec}s`;
  const mins = Math.floor(diffSec / 60);
  if (mins < 60) return `in ${mins}m`;
  const hrs = Math.floor(mins / 60);
  const remM = mins % 60;
  if (hrs < 24) return remM > 0 ? `in ${hrs}h ${remM}m` : `in ${hrs}h`;
  const days = Math.floor(hrs / 24);
  const remH = hrs % 24;
  return remH > 0 ? `in ${days}d ${remH}h` : `in ${days}d`;
}

export async function call<T>(
  path: string,
  opts: { method?: string; body?: unknown; signal?: AbortSignal; headers?: Record<string, string> } = {}
): Promise<Res<T>> {
  try {
    const headers: Record<string, string> = { ...(opts.headers ?? {}) };
    if (opts.body !== undefined && !("Content-Type" in headers)) {
      headers["Content-Type"] = "application/json";
    }
    const r = await fetch(path, {
      method: opts.method ?? "GET",
      cache: "no-store",
      signal: opts.signal,
      headers: Object.keys(headers).length > 0 ? headers : undefined,
      body: opts.body !== undefined ? JSON.stringify(opts.body) : undefined,
    });
    const raw = await r.text();
    let parsed: unknown = null;
    try {
      parsed = raw ? JSON.parse(raw) : {};
    } catch {
      return { ok: false, error: r.ok ? "The server returned an unreadable reply." : "", status: r.status };
    }
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      return { ok: false, error: "The server returned an unexpected data format.", status: r.status };
    }
    const data = parsed as T & { error?: unknown; current_sha256?: unknown };
    if (!r.ok) {
      return {
        ok: false,
        error: typeof data.error === "string" ? data.error : "",
        status: r.status,
        ...(typeof data.current_sha256 === "string" ? { current_sha256: data.current_sha256 } : {}),
      };
    }
    return { ok: true, data };
  } catch (e) {
    if (e instanceof DOMException && e.name === "AbortError") {
      return { ok: false, error: "Run cancelled.", status: 499 };
    }
    return { ok: false, error: e instanceof TypeError ? "Could not reach the Ergon server." : String(e), status: 0 };
  }
}

export async function downloadWorkspaceFile(filePath: string): Promise<boolean> {
  const url = "/api/files/content?path=" + encodeURIComponent(filePath) + "&download=1";
  try {
    const r = await fetch(url, { cache: "no-store" });
    if (!r.ok) return false;
    const blob = await r.blob();
    const dlUrl = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = dlUrl;
    a.download = filePath.split("/").pop() || "workspace-file";
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(dlUrl), 1500);
    return true;
  } catch {
    return false;
  }
}

export type EvidenceVerificationItem = {
  label: string;
  status: string;
  sha256?: string;
  detail?: string;
};

export type EvidenceVerificationResult = {
  valid: boolean;
  kind: "audit_bundle" | "deliverable_pack" | "playbook_pack" | "unknown";
  title: string;
  receipt_chain_valid: boolean | null;
  bundle_hash_valid: boolean | null;
  manifest_valid: boolean | null;
  citations_valid: boolean | null;
  workspace_valid: boolean | null;
  receipt_count: number;
  deliverable_count: number;
  citation_count: number;
  stale_citations: number;
  broken_citations: number;
  expected_sha256: string;
  actual_sha256: string;
  summary: string;
  errors: string[];
  items: EvidenceVerificationItem[];
};

export type HandoffZipDownloadResult =
  | { ok: true; sha256: string; leaks: number }
  | { ok: false; blocked: boolean; status: number; error: string; scan?: HandoffLeakScan };

export async function exportHandoffBundleZip(
  opts: { title?: string; force?: boolean; engagement_id?: string; client_id?: string } = {}
): Promise<HandoffZipDownloadResult> {
  const resp = await fetch("/api/export/handoff", {
    method: "POST",
    cache: "no-store",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      title: opts.title || "Client Handoff",
      force: Boolean(opts.force),
      ...(opts.engagement_id ? { engagement_id: opts.engagement_id } : {}),
      ...(opts.client_id ? { client_id: opts.client_id } : {}),
    }),
  });
  if (resp.status === 409) {
    const errJson = (await resp.json().catch(() => ({}))) as {
      error?: string;
      scan?: HandoffLeakScan;
    };
    return {
      ok: false,
      blocked: true,
      status: 409,
      error: errJson.error || "Handoff blocked by Strict Client policy.",
      scan: errJson.scan,
    };
  }
  if (!resp.ok) {
    return {
      ok: false,
      blocked: false,
      status: resp.status,
      error: `Handoff export failed (HTTP ${resp.status}).`,
    };
  }
  const blob = await resp.blob();
  const sha256 = resp.headers.get("X-Ergon-Handoff-SHA256") ?? "";
  const leaks = Number(resp.headers.get("X-Ergon-Handoff-Leaks") ?? "0") || 0;
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = "ergon-client-handoff.zip";
  document.body.appendChild(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  return { ok: true, sha256, leaks };
}

export function hasPipelinesApi(status: Status | null | "error" | undefined): boolean {
  if (isWebStandalone()) return true;
  if (!status || status === "error") return false;
  if (typeof status.capabilities?.pipelines === "boolean") {
    return Boolean(status.capabilities.pipelines);
  }
  return isAtLeastMinor(status.version, 29);
}

export async function startPipelineRun(body: {
  routine_id?: string;
  name?: string;
  steps_v2?: PipelineStepSpec[];
  inputs?: Record<string, string>;
  thread_id?: string;
}): Promise<Res<{ run: PipelineRun }>> {
  return call<{ run: PipelineRun }>("/api/pipelines/run", { method: "POST", body });
}

export async function validatePipeline(
  steps: PipelineStepSpec[]
): Promise<Res<PipelineValidationResult> & { validation?: PipelineValidationResult }> {
  try {
    const r = await fetch("/api/pipelines/validate", {
      method: "POST",
      cache: "no-store",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ steps_v2: steps }),
    });
    const raw = await r.text();
    let parsed: (Partial<PipelineValidationResult> & { error?: unknown }) | null = null;
    try {
      parsed = raw ? (JSON.parse(raw) as Partial<PipelineValidationResult> & { error?: unknown }) : {};
    } catch {
      return { ok: false, error: "The server returned an unreadable validation reply.", status: r.status };
    }
    const errors = Array.isArray(parsed?.errors)
      ? parsed.errors.map(String)
      : typeof parsed?.error === "string" && parsed.error
        ? [parsed.error]
        : [];
    const topologicalOrder = Array.isArray(parsed?.topological_order)
      ? parsed.topological_order.map(String)
      : [];
    const stages = Array.isArray(parsed?.stages)
      ? parsed.stages.map((stage) => (Array.isArray(stage) ? stage.map(String) : []))
      : undefined;
    const valid = Boolean(parsed?.valid ?? (r.ok && errors.length === 0));
    const validation: PipelineValidationResult = {
      ok: Boolean(parsed?.ok ?? (r.ok && valid)),
      valid,
      errors,
      topological_order: topologicalOrder,
      ...(stages ? { stages } : {}),
    };
    if (!r.ok && r.status !== 400) {
      return {
        ok: false,
        error: errors[0] || `Pipeline validation failed (HTTP ${r.status}).`,
        status: r.status,
      };
    }
    return {
      ok: true,
      data: validation,
      validation,
    };
  } catch (e) {
    return {
      ok: false,
      error: e instanceof TypeError ? "Could not reach the Ergon server." : String(e),
      status: 0,
    };
  }
}

export async function listPipelineRuns(opts: { status?: string; limit?: number } = {}): Promise<Res<{ runs: PipelineRun[] }>> {
  const params = new URLSearchParams();
  if (opts.status) params.set("status", opts.status);
  if (typeof opts.limit === "number") params.set("limit", String(opts.limit));
  const qs = params.toString();
  return call<{ runs: PipelineRun[] }>(`/api/pipelines/runs${qs ? `?${qs}` : ""}`);
}

export async function getPipelineRun(runId: string): Promise<Res<{ run: PipelineRun }>> {
  return call<{ run: PipelineRun }>(`/api/pipelines/runs/${encodeURIComponent(runId)}`);
}

export async function cancelLiveRun(runId: string): Promise<Res<{ cancelled?: boolean; run_id?: string }>> {
  return call<{ cancelled?: boolean; run_id?: string }>(`/api/runs/${encodeURIComponent(runId || "active")}/cancel`, {
    method: "POST",
    body: {},
  });
}

export async function resumePipelineRun(
  runId: string,
  body: PipelineResumePayload
): Promise<Res<{ run: PipelineRun }>> {
  const decision = body.decision ?? body.action ?? "approve";
  const text = body.text ?? body.choice ?? body.answer;
  return call<{ run: PipelineRun }>(`/api/pipelines/runs/${encodeURIComponent(runId)}/resume`, {
    method: "POST",
    body: {
      ...(body.checkpoint_id ? { checkpoint_id: body.checkpoint_id } : {}),
      decision,
      ...(text !== undefined ? { text } : {}),
      action: body.action ?? decision,
      ...(body.answer !== undefined ? { answer: body.answer } : text !== undefined ? { answer: text } : {}),
      ...(body.choice !== undefined ? { choice: body.choice } : {}),
      ...(body.override_args !== undefined ? { override_args: body.override_args } : {}),
    },
  });
}

export async function retryPipelineRun(
  runId: string,
  body: { from_step_index?: number } = {}
): Promise<Res<{ run: PipelineRun }>> {
  return call<{ run: PipelineRun }>(`/api/pipelines/runs/${encodeURIComponent(runId)}/retry`, {
    method: "POST",
    body,
  });
}

export async function cancelPipelineRun(runId: string): Promise<Res<{ run: PipelineRun }>> {
  return call<{ run: PipelineRun }>(`/api/pipelines/runs/${encodeURIComponent(runId)}/cancel`, {
    method: "POST",
    body: {},
  });
}

export type SaveFileContentPayload = {
  path: string;
  content: string;
  expected_sha256?: string;
  reason?: string;
};

export type SaveFileContentResult = {
  path: string;
  size: number;
  mtime_ms: number;
  sha256: string;
  rev_id?: string;
};

export async function saveFileContent(body: SaveFileContentPayload): Promise<Res<SaveFileContentResult>> {
  return call<SaveFileContentResult>("/api/files/content", { method: "PUT", body });
}

export type PatchFileOp = {
  op: "replace" | "replace_lines";
  find?: string;
  replace: string;
  start_line?: number;
  end_line?: number;
  replace_all?: boolean;
};

export type PatchFilePayload = {
  path: string;
  ops: PatchFileOp[];
  expected_sha256?: string;
};

export type PatchFileResult = {
  path: string;
  applied: number;
  size: number;
  sha256: string;
  diff?: FileDiffPayload;
};

export async function patchFileContent(body: PatchFilePayload): Promise<Res<PatchFileResult>> {
  return call<PatchFileResult>("/api/files/content", { method: "PATCH", body });
}

export type TableWhereOp = "eq" | "neq" | "contains" | "gt" | "gte" | "lt" | "lte";

export type TableWhereFilter = {
  col: string;
  op: TableWhereOp;
  value: string;
};

export type TableAggregateFn = "sum" | "avg" | "min" | "max" | "count";

export type TableAggregateSpec = {
  col: string;
  fn: TableAggregateFn;
  as: string;
};

export type TableQueryRequest = {
  path: string;
  sheet?: string;
  where?: TableWhereFilter[];
  group_by?: string[];
  aggregates?: TableAggregateSpec[];
  sort?: { col: string; dir: "asc" | "desc" };
  limit?: number;
  save_as?: string;
};

export type TableQueryResult = {
  columns: string[];
  rows: string[][];
  total_rows: number;
  matched_rows: number;
  saved_path?: string;
};

export async function queryTable(body: TableQueryRequest): Promise<Res<TableQueryResult>> {
  return call<TableQueryResult>("/api/tables/query", { method: "POST", body });
}

export type ExportXlsxSheet = {
  name: string;
  path?: string;
  rows?: string[][];
  totals_row?: boolean;
};

export type ExportFileRequest = {
  path?: string;
  format: "pdf" | "docx" | "xlsx";
  title?: string;
  brand_header?: string;
  output?: string;
  sheets?: ExportXlsxSheet[];
};

export type ExportFileResult = {
  path: string;
  size: number;
  format?: string;
  sha256?: string;
};

export async function exportFile(body: ExportFileRequest): Promise<Res<ExportFileResult>> {
  return call<ExportFileResult>("/api/files/export", { method: "POST", body });
}

export function canExportPdf(path: string, _extractedFormat?: "markdown" | "csv"): boolean {
  const ext = (path.split(".").pop() || "").toLowerCase();
  return ext === "md" || ext === "markdown" || ext === "txt" || ext === "csv" || ext === "tsv";
}

export type TriggerKind = "webhook" | "folder_watch" | "imap_poll";

export type ImapSecurity = "imaps" | "starttls" | "plain_loopback_test" | (string & {});

export type ImapConfig = {
  host: string;
  port: number;
  security: ImapSecurity;
  folder: string;
  poll_interval_secs: number;
  mark_seen: boolean;
  username_secret_key: string;
  password_secret_key: string;
  subject_filter?: string;
};

export type TriggerRule = {
  id: string;
  name: string;
  kind: TriggerKind;
  enabled: boolean;
  routine_id: string | null;
  target_kind?: "routine" | "pipeline";
  hook_id?: string | null;
  hook_path?: string | null;
  webhook_url?: string | null;
  has_secret?: boolean;
  /** Ephemeral: returned once on create or secret rotation; never persisted in client state after dismissal. */
  signing_secret?: string;
  hook_token?: string;
  watch_dir?: string | null;
  glob?: string | null;
  folder_path?: string | null;
  glob_filter?: string | null;
  max_bytes?: number;
  imap_config?: ImapConfig;
  last_triggered_ms?: number | null;
  trigger_count?: number;
  created_ms?: number;
  updated_ms?: number;
};

export type OutboundConnectorKind = "http_webhook" | "rest_api" | "smtp_relay";

export type SmtpSecurity = "smtps" | "starttls" | "plain_loopback_test";

export type SmtpConfig = {
  host: string;
  port: number;
  security: SmtpSecurity;
  username_secret_key: string;
  password_secret_key: string;
  from_addr: string;
  default_to: string[];
};

export type OAuthConfig = {
  token_url: string;
  client_id: string;
  client_secret_key: string;
  refresh_token_secret_key: string;
  scopes: string[];
  access_token_expires_ms?: number;
};

export type OutboundConnector = {
  id: string;
  name: string;
  kind: OutboundConnectorKind;
  url: string;
  method: "POST" | "PUT";
  headers_template?: Record<string, string>;
  secret_keys?: string[];
  has_secret?: boolean;
  smtp_config?: SmtpConfig;
  oauth_config?: OAuthConfig;
  require_approval: boolean;
  effective_require_approval?: boolean;
  blocked_by_policy?: boolean;
  enabled?: boolean;
  last_delivery_ms?: number | null;
  last_status?: string | null;
  created_ms?: number;
  updated_ms?: number;
};

export type DeliveryLog = {
  id: string;
  connector_id: string;
  connector_name?: string;
  kind?: string;
  method?: string;
  url?: string;
  ts?: number;
  ts_ms?: number;
  status: "ok" | "error" | "held" | "blocked" | "denied" | "pending_approval" | string;
  http_status?: number | null;
  summary?: string;
  response_preview?: string | null;
  payload_sha256?: string;
  payload_bytes?: number;
  error?: string | null;
  decision_id?: string | null;
  thread_id?: string | null;
  test?: boolean;
};

export type ConnectorSecretMeta = {
  key: string;
  has_secret: boolean;
  updated_ms?: number;
};

export type ConnectorsSnapshot = {
  triggers: TriggerRule[];
  outbound: OutboundConnector[];
  deliveries: DeliveryLog[];
  secrets?: ConnectorSecretMeta[];
  policy_profile?: WorkspacePolicyProfile;
};

export function hasConnectorsApi(status: Status | null | "error" | undefined): boolean {
  if (isWebStandalone()) return true;
  if (!status || status === "error") return false;
  if (typeof status.capabilities?.connectors === "boolean") {
    return Boolean(status.capabilities.connectors);
  }
  return isAtLeastMinor(status.version, 31);
}

export async function listConnectors(): Promise<Res<ConnectorsSnapshot>> {
  const r = await call<{
    triggers?: TriggerRule[];
    outbound?: OutboundConnector[];
    deliveries?: DeliveryLog[];
    delivery_log?: DeliveryLog[];
    logs?: DeliveryLog[];
    secrets?: ConnectorSecretMeta[];
    policy_profile?: WorkspacePolicyProfile;
  }>("/api/connectors");
  if (!r.ok) return r;
  const rawLogs = Array.isArray(r.data.delivery_log)
    ? r.data.delivery_log
    : Array.isArray(r.data.deliveries)
      ? r.data.deliveries
      : Array.isArray(r.data.logs)
        ? r.data.logs
        : [];
  return {
    ok: true,
    data: {
      triggers: Array.isArray(r.data.triggers) ? r.data.triggers : [],
      outbound: Array.isArray(r.data.outbound) ? r.data.outbound : [],
      deliveries: rawLogs.map((d) => ({
        ...d,
        ts: typeof d.ts_ms === "number" ? d.ts_ms : typeof d.ts === "number" ? d.ts : Date.now(),
      })),
      secrets: Array.isArray(r.data.secrets) ? r.data.secrets : undefined,
      policy_profile: r.data.policy_profile,
    },
  };
}

export async function saveTriggerRule(body: {
  id?: string;
  name: string;
  kind: TriggerKind;
  routine_id?: string | null;
  target_kind?: "routine" | "pipeline";
  enabled?: boolean;
  watch_dir?: string;
  glob?: string;
  imap_config?: ImapConfig;
  secrets?: Record<string, string>;
}): Promise<
  Res<{
    trigger?: TriggerRule;
    signing_secret?: string;
    hook_token?: string;
    hook_path?: string;
  }>
> {
  return call("/api/connectors/triggers", {
    method: "POST",
    body,
  });
}

export async function rotateTriggerSecret(
  id: string
): Promise<Res<{ trigger?: TriggerRule; signing_secret?: string; hook_token?: string; hook_path?: string }>> {
  return call(`/api/connectors/triggers/${encodeURIComponent(id)}/rotate`, {
    method: "POST",
    body: {},
  });
}

export async function deleteTriggerRule(id: string): Promise<Res<{ deleted?: string }>> {
  return call<{ deleted?: string }>(`/api/connectors/triggers/${encodeURIComponent(id)}`, {
    method: "DELETE",
  });
}

async function hmacSha256Hex(secret: string, bodyText: string): Promise<string | null> {
  try {
    if (typeof crypto === "undefined" || !crypto.subtle) return null;
    const enc = new TextEncoder();
    const key = await crypto.subtle.importKey(
      "raw",
      enc.encode(secret),
      { name: "HMAC", hash: "SHA-256" },
      false,
      ["sign"]
    );
    const sig = await crypto.subtle.sign("HMAC", key, enc.encode(bodyText));
    return Array.from(new Uint8Array(sig))
      .map((b) => b.toString(16).padStart(2, "0"))
      .join("");
  } catch {
    return null;
  }
}

export async function simulateWebhookTrigger(
  hookId: string,
  payloadText: string,
  secretOrToken?: string
): Promise<Res<{ accepted?: boolean; trigger_file?: string; run_id?: string; thread_id?: string; message?: string }>> {
  const headers: Record<string, string> = { "Content-Type": "application/json" };
  const trimmedSecret = (secretOrToken ?? "").trim();
  if (trimmedSecret) {
    const hex = await hmacSha256Hex(trimmedSecret, payloadText);
    if (hex) headers["X-Ergon-Signature"] = `sha256=${hex}`;
    headers["X-Ergon-Hook-Token"] = trimmedSecret;
  } else {
    headers["X-Ergon-Simulate"] = "1";
  }
  try {
    const r = await fetch(`/api/hooks/${encodeURIComponent(hookId)}`, {
      method: "POST",
      cache: "no-store",
      headers,
      body: payloadText,
    });
    const raw = await r.text();
    let parsed: Record<string, unknown> = {};
    try {
      parsed = raw ? (JSON.parse(raw) as Record<string, unknown>) : {};
    } catch {
      parsed = {};
    }
    if (!r.ok) {
      return {
        ok: false,
        status: r.status,
        error: typeof parsed.error === "string" ? parsed.error : `Webhook test returned HTTP ${r.status}.`,
      };
    }
    return {
      ok: true,
      data: parsed as { accepted?: boolean; trigger_file?: string; run_id?: string; thread_id?: string; message?: string },
    };
  } catch (e) {
    return { ok: false, status: 0, error: String(e) };
  }
}

export async function saveOutboundConnector(body: {
  id?: string;
  name: string;
  kind: OutboundConnectorKind;
  url: string;
  method: "POST" | "PUT";
  headers_template?: Record<string, string>;
  secrets?: Record<string, string>;
  secret_key?: string;
  secret_value?: string;
  smtp_config?: SmtpConfig;
  oauth_config?: OAuthConfig;
  require_approval: boolean;
  enabled?: boolean;
}): Promise<Res<{ connector?: OutboundConnector }>> {
  return call<{ connector?: OutboundConnector }>("/api/connectors/outbound", {
    method: "POST",
    body,
  });
}

export type McpTransport = "stdio" | "http_sse";

export type McpToolSpec = {
  name: string;
  description?: string;
  input_schema?: unknown;
};

export type McpServerSpec = {
  id: string;
  name: string;
  transport: McpTransport;
  command_or_url: string;
  args: string[];
  env_secret_keys: string[];
  require_approval_by_default: boolean;
  enabled: boolean;
  cached_tools?: McpToolSpec[];
  last_discovered_ms?: number | null;
  last_error?: string | null;
  created_ms?: number;
  updated_ms?: number;
};

export function hasMcpApi(status: Status | null | "error" | undefined): boolean {
  if (isWebStandalone()) return true;
  if (!status || status === "error") return false;
  if (typeof status.capabilities?.mcp === "boolean") {
    return Boolean(status.capabilities.mcp);
  }
  return isAtLeastMinor(status.version, 38);
}

export async function listMcpServers(): Promise<Res<{ servers: McpServerSpec[] }>> {
  const r = await call<{ servers?: McpServerSpec[] }>("/api/mcp/servers");
  if (!r.ok) return r;
  return {
    ok: true,
    data: {
      servers: Array.isArray(r.data.servers) ? r.data.servers : [],
    },
  };
}

export async function saveMcpServer(body: {
  id?: string;
  name: string;
  transport: McpTransport;
  command_or_url: string;
  args: string[];
  env_secret_keys: string[];
  require_approval_by_default: boolean;
  enabled: boolean;
}): Promise<Res<{ server?: McpServerSpec; servers?: McpServerSpec[] }>> {
  return call<{ server?: McpServerSpec; servers?: McpServerSpec[] }>("/api/mcp/servers", {
    method: "POST",
    body,
  });
}

export async function discoverMcpServer(id: string): Promise<
  Res<{
    server?: McpServerSpec;
    tools?: McpToolSpec[];
    cached_tools?: McpToolSpec[];
    discovered_count?: number;
  }>
> {
  return call(`/api/mcp/servers/${encodeURIComponent(id)}/discover`, {
    method: "POST",
    body: {},
  });
}

export async function deleteMcpServer(id: string): Promise<Res<{ deleted?: string }>> {
  return call<{ deleted?: string }>(`/api/mcp/servers/${encodeURIComponent(id)}`, {
    method: "DELETE",
  });
}

export async function deleteOutboundConnector(id: string): Promise<Res<{ deleted?: string }>> {
  return call<{ deleted?: string }>(`/api/connectors/outbound/${encodeURIComponent(id)}`, {
    method: "DELETE",
  });
}

export async function testOutboundConnector(
  id: string,
  payload: Record<string, unknown> = {}
): Promise<
  Res<{
    ok?: boolean;
    held?: boolean;
    status?: string;
    http_status?: number | null;
    decision_id?: string | null;
    delivery?: DeliveryLog;
    message?: string;
    error?: string;
  }>
> {
  return call(`/api/connectors/outbound/${encodeURIComponent(id)}/test`, {
    method: "POST",
    body: { payload },
  });
}

export function hasClientsApi(status: Status | null | "error" | undefined): boolean {
  if (isWebStandalone()) return true;
  if (!status || status === "error") return false;
  if (typeof status.capabilities?.clients === "boolean") {
    return Boolean(status.capabilities.clients);
  }
  return isAtLeastMinor(status.version, 33);
}

export function hasMeteringApi(status: Status | null | "error" | undefined): boolean {
  if (isWebStandalone()) return true;
  if (!status || status === "error") return false;
  if (typeof status.capabilities?.metering === "boolean") {
    return Boolean(status.capabilities.metering);
  }
  return isAtLeastMinor(status.version, 33);
}

export function hasClientCrmInvoicingApi(status: Status | null | "error" | undefined): boolean {
  if (isWebStandalone()) return true;
  if (!status || status === "error") return false;
  if (typeof status.capabilities?.invoicing === "boolean") {
    return Boolean(status.capabilities.invoicing);
  }
  if (typeof status.capabilities?.client_crm === "boolean") {
    return Boolean(status.capabilities.client_crm);
  }
  return isAtLeastMinor(status.version, 37);
}

export type ClientsPayload = {
  clients: Client[];
  engagements: Engagement[];
  active_engagement_id?: string | null;
};

export async function fetchClients(): Promise<Res<ClientsPayload>> {
  const r = await call<ClientsPayload>("/api/clients");
  if (!r.ok) return r;
  return {
    ok: true,
    data: {
      clients: Array.isArray(r.data.clients) ? r.data.clients : [],
      engagements: Array.isArray(r.data.engagements) ? r.data.engagements : [],
      active_engagement_id: typeof r.data.active_engagement_id === "string" ? r.data.active_engagement_id : null,
    },
  };
}

export async function createClient(body: {
  name: string;
  brand_header?: string;
  default_rate_usd?: number;
  billing_currency?: string;
  contacts?: ClientContact[];
  notes_md?: string;
  tax_rate_pct?: number;
  payment_terms?: string;
}): Promise<Res<{ client: Client }>> {
  return call<{ client: Client }>("/api/clients", {
    method: "POST",
    body,
  });
}

export async function updateClient(
  id: string,
  body: {
    name?: string;
    brand_header?: string;
    billing_currency?: string;
    default_rate_usd?: number;
    contacts?: ClientContact[];
    notes_md?: string;
    tax_rate_pct?: number;
    payment_terms?: string;
  }
): Promise<Res<{ client: Client }>> {
  return call<{ client: Client }>(`/api/clients/${encodeURIComponent(id)}`, {
    method: "PATCH",
    body,
  });
}

export async function createEngagement(body: {
  client_id: string;
  name: string;
  person_id?: string;
  retainer_hours?: number;
  retainer_budget_usd?: number;
  hourly_rate_usd?: number;
  period?: string;
  workspace_prefix?: string;
  sow_rules?: string[];
  rollover_mode?: RolloverMode;
}): Promise<Res<{ engagement: Engagement; active_engagement_id?: string }>> {
  return call<{ engagement: Engagement; active_engagement_id?: string }>("/api/engagements", {
    method: "POST",
    body,
  });
}

export async function updateEngagement(
  id: string,
  body: {
    name?: string;
    retainer_hours?: number;
    retainer_budget_usd?: number;
    hourly_rate_usd?: number;
    period?: string;
    workspace_prefix?: string;
    sow_rules?: string[];
    rollover_mode?: RolloverMode;
    status?: "active" | "paused" | "archived" | string;
    archived_ms?: number | null;
  }
): Promise<Res<{ engagement: Engagement }>> {
  return call<{ engagement: Engagement }>(`/api/engagements/${encodeURIComponent(id)}`, {
    method: "PATCH",
    body,
  });
}

export async function fetchEngagementContext(id: string): Promise<Res<EngagementContext>> {
  const r = await call<Record<string, unknown>>(`/api/engagements/${encodeURIComponent(id)}/context`);
  if (!r.ok) return r;
  const raw = r.data || {};
  const client = (raw.client as Client | null | undefined) ?? null;
  const primaryContact = raw.primary_contact as ClientContact | null | undefined;
  const contacts = Array.isArray(raw.contacts)
    ? (raw.contacts as ClientContact[])
    : Array.isArray(client?.contacts)
      ? client.contacts
      : primaryContact
        ? [primaryContact]
        : [];
  const rawEntries = Array.isArray(raw.unbilled_entries)
    ? raw.unbilled_entries
    : Array.isArray(raw.recent_time_entries)
      ? raw.recent_time_entries.filter((e: unknown) => {
          const obj = (e || {}) as Record<string, unknown>;
          return !obj.invoiced_id && !obj.invoiced_invoice_id;
        })
      : [];
  const retainer = (raw.retainer as Record<string, unknown> | undefined) ?? undefined;
  const burnMetrics =
    (raw.burn_metrics as EngagementContext["burn_metrics"] | undefined) ??
    (retainer
      ? {
          cost_usd: Number(retainer.llm_cost_usd ?? 0),
          retainer_budget_usd: Number(retainer.retainer_budget_usd ?? 0),
          retainer_burn_pct: Number(retainer.burn_pct ?? 0),
        }
      : undefined);
  return {
    ok: true,
    data: {
      engagement: raw.engagement as Engagement,
      client,
      scoped_file_count: Number(raw.scoped_file_count ?? raw.scoped_files_count ?? 0),
      workspace_prefix: typeof raw.workspace_prefix === "string" ? raw.workspace_prefix : undefined,
      sow_rules: Array.isArray(raw.sow_rules) ? (raw.sow_rules as string[]) : [],
      contacts,
      burn_metrics: burnMetrics,
      unbilled_entries: rawEntries.map((e) => normalizeTimeEntry(e as Record<string, unknown>)),
      unbilled_total_usd:
        typeof raw.unbilled_total_usd === "number"
          ? raw.unbilled_total_usd
          : typeof retainer?.unbilled_amount_usd === "number"
            ? retainer.unbilled_amount_usd
            : undefined,
    },
  };
}

function normalizeTimeEntry(raw: Record<string, unknown>): TimeExpenseEntry {
  const invoicedId =
    typeof raw.invoiced_id === "string"
      ? raw.invoiced_id
      : typeof raw.invoiced_invoice_id === "string"
        ? raw.invoiced_invoice_id
        : null;
  return {
    ...(raw as unknown as TimeExpenseEntry),
    invoiced_id: invoicedId,
  };
}

function normalizeInvoiceRecord(raw: Record<string, unknown>): InvoiceRecord {
  const lineItems = Array.isArray(raw.line_items) ? (raw.line_items as InvoiceLineItem[]) : [];
  const deliverables = Array.isArray(raw.deliverable_paths)
    ? raw.deliverable_paths.map(String)
    : [];
  const llmFromItems = lineItems
    .filter((li) => li.kind === "llm_usage")
    .reduce((acc, li) => acc + (Number(li.amount_usd) || 0), 0);
  return {
    ...(raw as unknown as InvoiceRecord),
    issued_ms: typeof raw.issued_ms === "number" ? raw.issued_ms : Number(raw.created_ms ?? 0),
    line_items: lineItems,
    llm_cost_usd: typeof raw.llm_cost_usd === "number" ? raw.llm_cost_usd : Math.round(llmFromItems * 100) / 100,
    billable_subtotal_usd: Number(raw.billable_subtotal_usd ?? raw.subtotal_usd ?? 0),
    tax_usd: Number(raw.tax_usd ?? raw.tax_amount_usd ?? 0),
    total_usd: Number(raw.total_usd ?? 0),
    deliverable_paths: deliverables,
    pdf_path:
      typeof raw.pdf_path === "string"
        ? raw.pdf_path
        : deliverables.find((p) => p.toLowerCase().endsWith(".pdf")) ?? null,
    xlsx_path:
      typeof raw.xlsx_path === "string"
        ? raw.xlsx_path
        : deliverables.find((p) => p.toLowerCase().endsWith(".xlsx")) ?? null,
    json_path:
      typeof raw.json_path === "string"
        ? raw.json_path
        : deliverables.find((p) => p.toLowerCase().endsWith(".json")) ?? null,
    sha256: typeof raw.sha256 === "string" ? raw.sha256 : "",
  };
}

export async function switchEngagement(
  engagementId: string
): Promise<Res<{ active_engagement_id: string; engagement?: Engagement | null }>> {
  return call<{ active_engagement_id: string; engagement?: Engagement | null }>("/api/engagements/switch", {
    method: "POST",
    body: { engagement_id: engagementId },
  });
}

export async function fetchTimeEntries(opts: {
  engagement_id?: string;
  client_id?: string;
  unbilled_only?: boolean;
} = {}): Promise<Res<{ entries: TimeExpenseEntry[]; total_usd?: number }>> {
  const params = new URLSearchParams();
  if (opts.engagement_id) params.set("engagement_id", opts.engagement_id);
  if (opts.client_id) params.set("client_id", opts.client_id);
  if (typeof opts.unbilled_only === "boolean") params.set("unbilled", opts.unbilled_only ? "1" : "0");
  const qs = params.toString();
  const r = await call<{
    entries?: Record<string, unknown>[];
    time_entries?: Record<string, unknown>[];
    total_usd?: number;
    totals?: { billable_amount_usd?: number; amount_usd?: number };
  }>(`/api/time-entries${qs ? `?${qs}` : ""}`);
  if (!r.ok) return r;
  const rawList = Array.isArray(r.data.entries)
    ? r.data.entries
    : Array.isArray(r.data.time_entries)
      ? r.data.time_entries
      : [];
  const totalUsd =
    typeof r.data.total_usd === "number"
      ? r.data.total_usd
      : typeof r.data.totals?.billable_amount_usd === "number"
        ? r.data.totals.billable_amount_usd
        : typeof r.data.totals?.amount_usd === "number"
          ? r.data.totals.amount_usd
          : undefined;
  return {
    ok: true,
    data: {
      entries: rawList.map(normalizeTimeEntry),
      total_usd: totalUsd,
    },
  };
}

export async function createTimeEntry(body: {
  client_id?: string;
  engagement_id: string;
  kind: TimeExpenseKind;
  description: string;
  hours?: number;
  rate_usd?: number;
  amount_usd?: number;
  billable?: boolean;
  thread_id?: string;
  receipt_id?: string;
}): Promise<Res<{ entry: TimeExpenseEntry }>> {
  const r = await call<{ entry: Record<string, unknown> }>("/api/time-entries", {
    method: "POST",
    body,
  });
  if (!r.ok) return r;
  return { ok: true, data: { entry: normalizeTimeEntry(r.data.entry) } };
}

export async function deleteTimeEntry(id: string): Promise<Res<{ deleted?: string; id?: string }>> {
  const r = await call<{ deleted?: string; deleted_id?: string; id?: string }>(
    `/api/time-entries/${encodeURIComponent(id)}`,
    { method: "DELETE" }
  );
  if (!r.ok) return r;
  return {
    ok: true,
    data: {
      deleted: r.data.deleted ?? r.data.deleted_id ?? r.data.id,
      id: r.data.id ?? r.data.deleted_id ?? r.data.deleted,
    },
  };
}

export async function fetchInvoices(opts: {
  engagement_id?: string;
  client_id?: string;
} = {}): Promise<Res<{ invoices: InvoiceRecord[] }>> {
  const params = new URLSearchParams();
  if (opts.engagement_id) params.set("engagement_id", opts.engagement_id);
  if (opts.client_id) params.set("client_id", opts.client_id);
  const qs = params.toString();
  const r = await call<{ invoices?: Record<string, unknown>[] }>(`/api/invoices${qs ? `?${qs}` : ""}`);
  if (!r.ok) return r;
  return {
    ok: true,
    data: {
      invoices: Array.isArray(r.data.invoices) ? r.data.invoices.map(normalizeInvoiceRecord) : [],
    },
  };
}

export async function generateInvoice(body: {
  engagement_id: string;
  period_label: string;
  include_llm_cost: boolean;
  include_time_entries: boolean;
  export_formats: Array<"pdf" | "xlsx" | "json">;
}): Promise<Res<{ invoice: InvoiceRecord; exported_paths?: Record<string, string> }>> {
  const r = await call<{
    invoice: Record<string, unknown>;
    exported_paths?: Record<string, string>;
    deliverables?: string[];
  }>("/api/invoices/generate", {
    method: "POST",
    body,
  });
  if (!r.ok) return r;
  const invoice = normalizeInvoiceRecord(r.data.invoice);
  const exportedPaths: Record<string, string> | undefined =
    r.data.exported_paths ??
    (Array.isArray(r.data.deliverables) || invoice.deliverable_paths.length > 0
      ? {
          ...(invoice.pdf_path ? { pdf: invoice.pdf_path } : {}),
          ...(invoice.xlsx_path ? { xlsx: invoice.xlsx_path } : {}),
          ...(invoice.json_path ? { json: invoice.json_path } : {}),
        }
      : undefined);
  return { ok: true, data: { invoice, exported_paths: exportedPaths } };
}

export async function updateInvoiceStatus(
  id: string,
  body: { status: InvoiceStatus }
): Promise<Res<{ invoice: InvoiceRecord }>> {
  const r = await call<{ invoice: Record<string, unknown> }>(`/api/invoices/${encodeURIComponent(id)}`, {
    method: "PATCH",
    body,
  });
  if (!r.ok) return r;
  return { ok: true, data: { invoice: normalizeInvoiceRecord(r.data.invoice) } };
}

export async function fetchMeteringSummary(opts: {
  engagement_id?: string;
  client_id?: string;
  window_days?: number;
} = {}): Promise<Res<MeteringSummary>> {
  const params = new URLSearchParams();
  if (opts.engagement_id) params.set("engagement_id", opts.engagement_id);
  if (opts.client_id) params.set("client_id", opts.client_id);
  if (typeof opts.window_days === "number") params.set("window_days", String(opts.window_days));
  const qs = params.toString();
  return call<MeteringSummary>(`/api/metering/summary${qs ? `?${qs}` : ""}`);
}

export function hasVaultSearchApi(status: Status | null | "error" | undefined): boolean {
  if (isWebStandalone()) return true;
  if (!status || status === "error") return false;
  if (typeof status.capabilities?.vault_search === "boolean") {
    return Boolean(status.capabilities.vault_search);
  }
  return isAtLeastMinor(status.version, 34);
}

export async function searchVault(opts: {
  q: string;
  scope?: VaultSearchScope;
  mode?: VaultSearchMode;
  limit?: number;
  path_prefix?: string;
  client_id?: string;
  engagement_id?: string;
  signal?: AbortSignal;
}): Promise<Res<VaultSearchResponse>> {
  const params = new URLSearchParams();
  params.set("q", opts.q);
  if (opts.scope) params.set("scope", opts.scope);
  if (opts.mode) params.set("mode", opts.mode);
  if (typeof opts.limit === "number") params.set("limit", String(opts.limit));
  if (opts.path_prefix) params.set("path_prefix", opts.path_prefix);
  if (opts.client_id) params.set("client_id", opts.client_id);
  if (opts.engagement_id) params.set("engagement_id", opts.engagement_id);
  return call<VaultSearchResponse>(`/api/search?${params.toString()}`, { signal: opts.signal });
}

export async function searchWorkspace(
  q: string,
  opts: { limit?: number; scope?: VaultSearchScope; mode?: VaultSearchMode; client_id?: string; engagement_id?: string; signal?: AbortSignal } = {}
): Promise<Res<VaultSearchResponse>> {
  return searchVault({ q, ...opts });
}

export async function reindexVault(): Promise<Res<VaultReindexResult>> {
  return call<VaultReindexResult>("/api/vault/reindex", { method: "POST", body: {} });
}

export function engagementWorkspacePrefix(eng?: Engagement | null): string {
  if (!eng) return "";
  const raw = String(eng.workspace_prefix ?? "").trim().replace(/^\/+|\/+$/g, "");
  if (raw) return raw;
  if (eng.client_id && eng.id) return `clients/${eng.client_id}/${eng.id}`;
  return "";
}

export function isPathInEngagementScope(path: string, eng?: Engagement | null): boolean {
  const prefix = engagementWorkspacePrefix(eng);
  if (!prefix) return true;
  const clean = String(path ?? "").trim().replace(/^\/+/, "");
  return clean === prefix || clean.startsWith(`${prefix}/`) || clean.startsWith("shared/");
}

export async function aggregateVault(body: VaultAggregateRequest): Promise<Res<VaultAggregateResult>> {
  return call<VaultAggregateResult>("/api/vault/aggregate", { method: "POST", body });
}

const LOCAL_HELP_PREFS_KEY = "ergon-help-prefs-v1";

function loadLocalHelpFallback(): HelpConfigPayload {
  try {
    const raw = localStorage.getItem(LOCAL_HELP_PREFS_KEY);
    if (raw) {
      const parsed = JSON.parse(raw);
      return {
        onboarding_completed: Boolean(parsed?.onboarding_completed),
        onboarding_completed_at_ms: typeof parsed?.onboarding_completed_at_ms === "number" ? parsed.onboarding_completed_at_ms : null,
        admin_contact: {
          name: String(parsed?.admin_contact?.name ?? ""),
          email: String(parsed?.admin_contact?.email ?? ""),
          phone: String(parsed?.admin_contact?.phone ?? ""),
          channel_url: String(parsed?.admin_contact?.channel_url ?? ""),
          notes: String(parsed?.admin_contact?.notes ?? ""),
          configured: Boolean(
            parsed?.admin_contact?.name ||
            parsed?.admin_contact?.email ||
            parsed?.admin_contact?.phone ||
            parsed?.admin_contact?.channel_url ||
            parsed?.admin_contact?.notes
          ),
          source: "local",
        },
        can_edit_admin_contact: true,
        diagnostics_url: "/api/diagnostics/bundle",
      };
    }
  } catch { /* ignore */ }
  return {
    onboarding_completed: false,
    onboarding_completed_at_ms: null,
    admin_contact: {
      name: "",
      email: "",
      phone: "",
      channel_url: "",
      notes: "",
      configured: false,
      source: "default",
    },
    can_edit_admin_contact: true,
    diagnostics_url: "/api/diagnostics/bundle",
  };
}

export async function fetchHelpConfig(): Promise<Res<HelpConfigPayload>> {
  if (isWebStandalone()) {
    return { ok: true, data: loadLocalHelpFallback() };
  }
  return call<HelpConfigPayload>("/api/help/config");
}

export async function saveHelpConfig(body: {
  onboarding_completed?: boolean;
  admin_contact?: Partial<Pick<AdminContactConfig, "name" | "email" | "phone" | "channel_url" | "notes">>;
}): Promise<Res<HelpConfigPayload>> {
  if (isWebStandalone()) {
    const cur = loadLocalHelpFallback();
    const nextContact = {
      ...cur.admin_contact,
      ...(body.admin_contact ?? {}),
    };
    nextContact.configured = Boolean(
      nextContact.name.trim() ||
      nextContact.email.trim() ||
      nextContact.phone.trim() ||
      nextContact.channel_url.trim() ||
      nextContact.notes.trim()
    );
    const next: HelpConfigPayload = {
      ...cur,
      onboarding_completed:
        typeof body.onboarding_completed === "boolean" ? body.onboarding_completed : cur.onboarding_completed,
      onboarding_completed_at_ms:
        typeof body.onboarding_completed === "boolean"
          ? body.onboarding_completed
            ? Date.now()
            : null
          : cur.onboarding_completed_at_ms,
      admin_contact: nextContact,
    };
    try {
      localStorage.setItem(LOCAL_HELP_PREFS_KEY, JSON.stringify(next));
    } catch { /* ignore */ }
    return { ok: true, data: next };
  }
  return call<HelpConfigPayload>("/api/help/config", { method: "POST", body });
}

export async function fetchDiagnosticsSummary(): Promise<Res<DiagnosticsSummary>> {
  if (isWebStandalone()) {
    return {
      ok: true,
      data: {
        app_version: "0.38.0",
        os: "browser",
        arch: "web",
        uptime_secs: 0,
        workspace_count: 1,
        model_configured: false,
        log_files: 0,
        crash_reports: 0,
      },
    };
  }
  return call<DiagnosticsSummary>("/api/diagnostics/summary");
}

export async function downloadDiagnosticBundle(): Promise<
  | { ok: true; filename: string; sha256: string; bytes: number }
  | { ok: false; error: string }
> {
  if (isWebStandalone()) {
    return { ok: false, error: "Diagnostic bundles are generated by the local Ergon desktop/server binary." };
  }
  try {
    const resp = await fetch("/api/diagnostics/bundle", {
      method: "GET",
      credentials: "same-origin",
    });
    if (!resp.ok) {
      let msg = `Download failed (HTTP ${resp.status})`;
      try {
        const j = await resp.json();
        if (typeof j?.error === "string" && j.error.trim()) msg = j.error;
      } catch { /* ignore */ }
      return { ok: false, error: msg };
    }
    const blob = await resp.blob();
    const cd = resp.headers.get("content-disposition") || "";
    const match = /filename="?([^";\r\n]+)"?/i.exec(cd);
    const filename = match?.[1] || `ergon-diagnostics-${new Date().toISOString().slice(0, 10)}.zip`;
    const sha256 = resp.headers.get("x-ergon-diagnostics-sha256") || "";
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = filename;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1500);
    return { ok: true, filename, sha256, bytes: blob.size };
  } catch (e) {
    return {
      ok: false,
      error: e instanceof Error ? e.message : "Could not download diagnostic bundle.",
    };
  }
}

// ---------------------------------------------------------------------------
// Multi-user Auth, Sessions, OIDC & RBAC API
// ---------------------------------------------------------------------------

export type AuthRole = "admin" | "pm" | "ae" | "office" | "installer" | "member";

export type AuthPrincipal = {
  id: string;
  username: string;
  display_name: string;
  email?: string | null;
  role: AuthRole;
  person_id: string;
  active_person_id: string;
  auth_method?: string;
  is_admin: boolean;
  break_glass?: boolean;
};

export type AuthMePayload = {
  authenticated: boolean;
  auth_required: boolean;
  needs_setup: boolean;
  /** True on a fresh, network-reachable install: the Admin setup needs the code from the server log. */
  setup_code_required?: boolean;
  oidc_enabled: boolean;
  tls: boolean;
  user: AuthPrincipal | null;
  roles?: AuthRole[];
};

export type AuthUserRecord = {
  id: string;
  username: string;
  email?: string | null;
  display_name: string;
  role: AuthRole;
  person_id: string;
  has_password: boolean;
  oidc_linked: boolean;
  disabled: boolean;
  created_ms?: number;
  updated_ms?: number;
  last_login_ms?: number | null;
};

export type OidcConfigPayload = {
  enabled: boolean;
  configured: boolean;
  issuer: string;
  client_id: string;
  has_client_secret: boolean;
  redirect_uri: string;
  scopes: string;
  default_role: AuthRole;
  role_claim: string;
  auto_provision: boolean;
  role_map?: Record<string, AuthRole>;
};

export async function fetchAuthMe(): Promise<Res<AuthMePayload>> {
  return call<AuthMePayload>("/api/auth/me");
}

export async function setupInitialAdmin(body: {
  username: string;
  password: string;
  setup_code?: string;
  display_name?: string;
  email?: string;
}): Promise<Res<{ ok: boolean; user: AuthUserRecord; token: string; expires_at_ms: number }>> {
  return call("/api/auth/setup", { method: "POST", body });
}

export async function loginLocal(body: {
  username: string;
  password: string;
  code?: string;
}): Promise<Res<{ ok: boolean; user: AuthUserRecord; token: string; expires_at_ms: number }>> {
  return call("/api/auth/login", { method: "POST", body });
}

export async function logoutSession(): Promise<Res<{ ok: boolean }>> {
  return call("/api/auth/logout", { method: "POST", body: {} });
}

export async function changeOwnPassword(body: {
  current_password: string;
  new_password: string;
}): Promise<Res<{ ok: boolean }>> {
  return call("/api/auth/password", { method: "POST", body });
}

export async function listAuthUsers(): Promise<Res<{ users: AuthUserRecord[]; roles: AuthRole[] }>> {
  return call("/api/auth/users");
}

export async function createAuthUser(body: {
  username: string;
  password: string;
  role: AuthRole;
  display_name?: string;
  email?: string;
}): Promise<Res<{ user: AuthUserRecord }>> {
  return call("/api/auth/users", { method: "POST", body });
}

export async function updateAuthUser(
  id: string,
  patch: {
    role?: AuthRole;
    display_name?: string;
    email?: string;
    disabled?: boolean;
    password?: string;
  }
): Promise<Res<{ user: AuthUserRecord }>> {
  return call(`/api/auth/users/${encodeURIComponent(id)}`, { method: "PATCH", body: patch });
}

export async function deleteAuthUser(id: string): Promise<Res<{ ok: boolean }>> {
  return call(`/api/auth/users/${encodeURIComponent(id)}`, { method: "DELETE" });
}

export async function fetchOidcConfig(): Promise<Res<OidcConfigPayload>> {
  return call<OidcConfigPayload>("/api/auth/oidc/config");
}

export async function saveOidcConfig(body: {
  enabled?: boolean;
  issuer?: string;
  client_id?: string;
  client_secret?: string;
  clear_client_secret?: boolean;
  redirect_uri?: string;
  scopes?: string;
  default_role?: AuthRole;
  role_claim?: string;
  auto_provision?: boolean;
}): Promise<Res<OidcConfigPayload>> {
  return call<OidcConfigPayload>("/api/auth/oidc/config", { method: "PUT", body });
}

// ---------------------------------------------------------------------------
// Wave 2: Company Memory & Database, Tool Builder, Notifications & Proactive Offers
// ---------------------------------------------------------------------------

export type CompanyMemoryCategory = "fact" | "procedure" | "preference" | "policy";

export type CompanyMemoryEntry = {
  id: string;
  category: CompanyMemoryCategory | string;
  scope: string;
  content: string;
  author_person_id: string;
  created_ms: number;
  updated_ms: number;
};

export type CompanyDbTable =
  | "people"
  | "roles"
  | "clients"
  | "work"
  | "receipts"
  | "tools"
  | "outcomes"
  | "memory"
  | "summary";

export type CompanyDbQueryResult = {
  table: string;
  total?: number;
  limit?: number;
  rows?: Record<string, unknown>[];
  engagements?: Record<string, unknown>[];
  counts?: Record<string, number | null>;
  role?: string;
  person_id?: string;
};

export type ToolTestCase = {
  name: string;
  setup_files?: Record<string, string>;
  args?: string[];
  expect_ok?: boolean;
  expect_output_contains?: string | null;
  expect_files?: Record<string, string>;
};

export type ToolTestCaseResult = {
  name: string;
  passed: boolean;
  ok: boolean;
  output: string;
  error?: string | null;
};

export type ToolTestReport = {
  passed: number;
  total: number;
  all_passed: boolean;
  duration_ms: number;
  source_sha256: string;
  ran_at_ms: number;
  cases: ToolTestCaseResult[];
};

export type ToolPackage = {
  id: string;
  name: string;
  description: string;
  author: string;
  params: string[];
  source: string;
  tests: ToolTestCase[];
  test_report: ToolTestReport;
  status: string;
  decision_id: string;
  created_ms: number;
  updated_ms: number;
};

export type NotificationItem = {
  id: string;
  ts_ms: number;
  kind: string;
  title: string;
  body: string;
  card_type: string;
  card_id: string;
  read: boolean;
};

export type PushSubscriptionItem = {
  id: string;
  channel: "web_push" | "webhook" | string;
  endpoint: string;
  label: string;
  created_ms: number;
};

export type ProactiveOfferAnalysis = {
  generated: Offer[];
  all_offers: Offer[];
  proposed_tool?: Record<string, unknown> | null;
  staged_package?: ToolPackage | null;
};

export async function fetchCompanyMemory(): Promise<Res<{ entries: CompanyMemoryEntry[] }>> {
  const r = await call<{ entries?: CompanyMemoryEntry[] }>("/api/company/memory");
  if (!r.ok) return r;
  return {
    ok: true,
    data: {
      entries: Array.isArray(r.data.entries) ? r.data.entries : [],
    },
  };
}

export async function addCompanyMemory(body: {
  category: CompanyMemoryCategory | string;
  scope: string;
  content: string;
}): Promise<Res<{ entry?: CompanyMemoryEntry }>> {
  return call<{ entry?: CompanyMemoryEntry }>("/api/company/memory", {
    method: "POST",
    body,
  });
}

export async function deleteCompanyMemory(id: string): Promise<Res<{ deleted?: boolean }>> {
  return call<{ deleted?: boolean }>(`/api/company/memory/${encodeURIComponent(id)}`, {
    method: "DELETE",
  });
}

export async function queryCompanyDb(
  table: CompanyDbTable | string,
  query?: string,
  limit?: number
): Promise<Res<CompanyDbQueryResult>> {
  return call<CompanyDbQueryResult>("/api/company/db/query", {
    method: "POST",
    body: {
      table,
      ...(query ? { query } : {}),
      ...(typeof limit === "number" ? { limit } : {}),
    },
  });
}

export async function fetchTools(): Promise<Res<{ tools: LibraryItem[]; packages: ToolPackage[] }>> {
  const r = await call<{ tools?: LibraryItem[]; items?: LibraryItem[]; packages?: ToolPackage[] }>("/api/tools");
  if (!r.ok) return r;
  const tools = Array.isArray(r.data.tools)
    ? r.data.tools
    : Array.isArray(r.data.items)
      ? r.data.items
      : [];
  const packages = Array.isArray(r.data.packages) ? r.data.packages : [];
  return { ok: true, data: { tools, packages } };
}

export async function testTool(body: {
  params: string[];
  source: string;
  tests: ToolTestCase[];
}): Promise<Res<{ report?: ToolTestReport; test_report?: ToolTestReport }>> {
  return call("/api/tools/test", { method: "POST", body });
}

export async function buildTool(body: {
  name: string;
  description: string;
  params: string[];
  source: string;
  tests: ToolTestCase[];
  thread_id?: string;
}): Promise<Res<{ package?: ToolPackage; decision_id?: string }>> {
  return call("/api/tools/build", { method: "POST", body });
}

export async function runTool(
  id: string,
  args: string[] = []
): Promise<Res<{ ok?: boolean; output?: string; error?: string; files?: string[] }>> {
  return call(`/api/tools/${encodeURIComponent(id)}/run`, {
    method: "POST",
    body: { args },
  });
}

export async function fetchNotifications(): Promise<
  Res<{ notifications: NotificationItem[]; unread_count: number }>
> {
  const r = await call<{ notifications?: NotificationItem[]; unread_count?: number }>("/api/notifications");
  if (!r.ok) return r;
  const notifications = Array.isArray(r.data.notifications) ? r.data.notifications : [];
  const unread_count =
    typeof r.data.unread_count === "number"
      ? r.data.unread_count
      : notifications.filter((n) => !n.read).length;
  return { ok: true, data: { notifications, unread_count } };
}

export async function markNotificationRead(
  id: string
): Promise<Res<{ notification?: NotificationItem }>> {
  return call<{ notification?: NotificationItem }>(
    `/api/notifications/${encodeURIComponent(id)}/read`,
    { method: "POST", body: {} }
  );
}

export async function subscribePush(body: {
  channel: "web_push" | "webhook";
  endpoint: string;
  label?: string;
}): Promise<Res<{ subscription?: PushSubscriptionItem }>> {
  return call<{ subscription?: PushSubscriptionItem }>("/api/push/subscribe", {
    method: "POST",
    body,
  });
}

export async function analyzeOffers(): Promise<Res<ProactiveOfferAnalysis>> {
  const r = await call<Partial<ProactiveOfferAnalysis>>("/api/offers/analyze", {
    method: "POST",
    body: {},
  });
  if (!r.ok) return r;
  return {
    ok: true,
    data: {
      generated: Array.isArray(r.data.generated) ? r.data.generated : [],
      all_offers: Array.isArray(r.data.all_offers) ? r.data.all_offers : [],
      proposed_tool: r.data.proposed_tool ?? null,
      staged_package: r.data.staged_package ?? null,
    },
  };
}

export async function resolveOffer(
  id: string,
  action: "accept" | "dismiss" | "approve" | "deny"
): Promise<Res<{ offer?: Offer; outcome?: string }>> {
  return call<{ offer?: Offer; outcome?: string }>(
    `/api/offers/${encodeURIComponent(id)}/${action}`,
    { method: "POST", body: {} }
  );
}

export type QualityRunRecord = {
  run_id: string;
  ts_ms: number;
  task: string;
  summary: string;
  files: string[];
  score: number;
  delta_vs_prev: number;
  criteria_met: number;
  criteria_total: number;
  feedback_action?: string | null;
  feedback_note?: string | null;
};

export type QualityBar = {
  task_family: string;
  label: string;
  status: "improving" | "accepted_good_enough" | string;
  criteria: string[];
  runs: QualityRunRecord[];
  best_run_id?: string | null;
  best_score: number;
  accepted_run_id?: string | null;
  accepted_digest?: string | null;
  accepted_recipe?: string | null;
  accepted_ts_ms?: number | null;
  updated_ms: number;
};

export type EvolutionArtifactVersion = {
  version: number;
  status: string;
  replay_score: number;
  author: string;
  note: string;
  created_ms: number;
};

export type EvolutionArtifactScore = {
  id: string;
  kind: string;
  active_version: number;
  previous_stable_version?: number | null;
  baseline_live_score: number;
  active_replay_score: number;
  live_mean_score?: number | null;
  live_outcome_count: number;
  total_outcomes: number;
  approval_rate?: number | null;
  versions_count: number;
  versions?: EvolutionArtifactVersion[];
};

export type EvolutionLogEntry = {
  ts_ms: number;
  event: string;
  artifact_id: string;
  kind: string;
  from_version?: number | null;
  to_version?: number | null;
  champion_score?: number | null;
  candidate_score?: number | null;
  detail?: string;
};

export type EvolutionScoreSummary = {
  artifacts: EvolutionArtifactScore[];
  total_outcomes: number;
  recent_log: EvolutionLogEntry[];
};

const QUALITY_STOPWORDS = new Set([
  "the", "a", "an", "my", "please", "into", "and", "of", "to", "for", "me", "in", "on", "with",
  "from", "this", "write", "create", "make", "draft",
]);

export function qualityFamilyKey(task: string): string {
  const tokens = task
    .toLowerCase()
    .split(/[^a-z0-9]+/)
    .filter((w) => w.length >= 2 && !QUALITY_STOPWORDS.has(w));
  if (tokens.length >= 2) return tokens.slice(0, 3).join("-");
  const slug = task
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 48);
  return slug || "general";
}

export async function fetchQualityBars(): Promise<Res<{ quality_bars: QualityBar[] }>> {
  const r = await call<{ quality_bars?: QualityBar[]; bars?: QualityBar[] } | QualityBar[]>(
    "/api/quality-bars"
  );
  if (!r.ok) return r;
  const raw = Array.isArray(r.data)
    ? r.data
    : Array.isArray(r.data?.quality_bars)
      ? r.data.quality_bars
      : Array.isArray(r.data?.bars)
        ? r.data.bars
        : [];
  return {
    ok: true,
    data: {
      quality_bars: raw.filter((x): x is QualityBar => !!x && typeof x === "object"),
    },
  };
}

export async function submitQualityFeedback(
  family: string,
  action: "accept_good_enough" | "improve",
  note?: string,
  addCriteria?: string[]
): Promise<Res<{ quality_bar?: QualityBar; bar?: QualityBar }>> {
  const cleanNote = note?.trim();
  const cleanCriteria = (addCriteria ?? []).map((c) => c.trim()).filter(Boolean);
  const r = await call<{ quality_bar?: QualityBar; bar?: QualityBar }>(
    `/api/quality-bars/${encodeURIComponent(family)}/feedback`,
    {
      method: "POST",
      body: {
        action,
        ...(cleanNote ? { note: cleanNote } : {}),
        ...(cleanCriteria.length > 0 ? { add_criteria: cleanCriteria } : {}),
      },
    }
  );
  if (!r.ok) return r;
  const bar = r.data.quality_bar ?? r.data.bar;
  return { ok: true, data: { quality_bar: bar, bar } };
}

export async function fetchEvolutionScores(): Promise<Res<EvolutionScoreSummary>> {
  const r = await call<Partial<EvolutionScoreSummary>>("/api/evolution/scores");
  if (!r.ok) return r;
  return {
    ok: true,
    data: {
      artifacts: Array.isArray(r.data.artifacts) ? r.data.artifacts : [],
      total_outcomes: typeof r.data.total_outcomes === "number" ? r.data.total_outcomes : 0,
      recent_log: Array.isArray(r.data.recent_log) ? r.data.recent_log : [],
    },
  };
}

export type PluginActionSpec = {
  name: string;
  label: string;
  description: string;
  access: "read" | "write";
  requires_approval: boolean;
};

export type PluginConnectPreset = {
  api_base_url?: string | null;
  oauth_token_url?: string | null;
  oauth_scopes?: string | null;
  smtp_host?: string | null;
  smtp_port?: number | null;
  smtp_security?: string | null;
  imap_host?: string | null;
  imap_port?: number | null;
  imap_security?: string | null;
  connector_tab?: string;
};

export type PluginCredentialField = {
  key: string;
  label: string;
  description?: string;
  is_secret?: boolean;
  is_required?: boolean;
  kind?: "env" | "bearer" | string;
};

export type PluginInstallSpec = {
  transport: "http_sse" | "stdio" | string;
  command_or_url: string;
  args: string[];
  credential_fields: PluginCredentialField[];
};

export type PluginSpecItem = {
  id: string;
  suite: "google" | "microsoft" | "business" | "local" | "community" | string;
  suite_label: string;
  name: string;
  tagline: string;
  description: string;
  mode: "local" | "cloud" | "hybrid";
  transport: string;
  local_ready: boolean;
  default_enabled: boolean;
  version?: string;
  source?: string;
  installed?: boolean;
  enabled: boolean;
  preferred_mode: "auto" | "local" | "cloud";
  effective_mode: "local" | "cloud" | "hybrid";
  status: "active_local" | "connected_cloud" | "connected_hybrid" | "enabled_needs_auth" | "available";
  cloud_connected: boolean;
  oauth_provider?: "google" | "microsoft" | null;
  oauth_connected?: boolean;
  connected_via?: string | null;
  linked_connector_id?: string | null;
  linked_trigger_id?: string | null;
  linked_mcp_server_id?: string | null;
  actions: PluginActionSpec[];
  connect_preset?: PluginConnectPreset | null;
  install_spec?: PluginInstallSpec | null;
  website_url?: string | null;
  repository_url?: string | null;
};

export type PluginRegistrySource = {
  id: string;
  name: string;
  kind: "ergon_manifest" | "mcp_registry_v01" | string;
  url: string;
  enabled: boolean;
  builtin?: boolean;
  last_sync_ms?: number;
  item_count?: number;
  status?: string;
  error?: string | null;
};

export type PluginRegistryStatus = {
  auto_update: "auto" | "manual" | "off" | string;
  sync_interval_secs: number;
  last_sync_ms: number;
  catalog_sha256?: string | null;
  curated_count: number;
  community_count: number;
  sources_count: number;
  sources: PluginRegistrySource[];
};

export type PluginRegistrySearchResult = {
  query: string;
  count: number;
  live_error?: string | null;
  results: PluginSpecItem[];
};

export type PluginOAuthSuite = {
  provider: "google" | "microsoft";
  label: string;
  configured: boolean;
  source: "saved" | "env" | "unconfigured" | "demo";
  client_id: string;
  has_client_secret: boolean;
  tenant?: string | null;
  scopes: string;
  redirect_uri: string;
  connected: boolean;
  account_email?: string | null;
  account_name?: string | null;
  expires_at_ms?: number | null;
  connected_at_ms?: number | null;
  plugin_ids: string[];
};

export type PluginRecommendation = {
  plugin_id: string;
  name: string;
  suite: string;
  suite_label: string;
  tagline: string;
  score: number;
  confidence: "high" | "medium" | string;
  sources: string[];
  reasons: string[];
  reason_summary: string;
  setup_kind:
    | "oauth_google"
    | "oauth_google_setup"
    | "oauth_microsoft"
    | "oauth_microsoft_setup"
    | "one_click_connect"
    | "enable_local"
    | "connector"
    | string;
  setup_label: string;
  setup_note?: string | null;
  oauth_provider?: "google" | "microsoft" | null;
  has_install_spec?: boolean;
  local_ready?: boolean;
};

export type PluginsResponse = {
  plugins: PluginSpecItem[];
  recommendations?: PluginRecommendation[];
  summary: {
    total: number;
    enabled_count: number;
    local_active: number;
    cloud_connected: number;
    recommended_count?: number;
  };
  registry?: PluginRegistryStatus;
};

export async function listPlugins(): Promise<Res<PluginsResponse>> {
  const r = await call<Partial<PluginsResponse>>("/api/plugins");
  if (!r.ok) return r;
  const plugins = Array.isArray(r.data.plugins) ? r.data.plugins : [];
  const recommendations = Array.isArray(r.data.recommendations) ? r.data.recommendations : [];
  const summary = r.data.summary ?? {
    total: plugins.length,
    enabled_count: plugins.filter((p) => p.enabled).length,
    local_active: plugins.filter((p) => p.status === "active_local" || p.status === "connected_hybrid").length,
    cloud_connected: plugins.filter((p) => p.cloud_connected).length,
    recommended_count: recommendations.length,
  };
  return {
    ok: true,
    data: {
      plugins,
      recommendations,
      summary,
      ...(r.data.registry ? { registry: r.data.registry } : {}),
    },
  };
}

export async function listPluginRecommendations(): Promise<
  Res<{ recommendations: PluginRecommendation[]; count: number; dismissed_count: number }>
> {
  return call<{ recommendations: PluginRecommendation[]; count: number; dismissed_count: number }>(
    "/api/plugins/recommendations"
  );
}

export async function scanPluginRecommendations(): Promise<
  Res<{ recommendations: PluginRecommendation[]; count: number; dismissed_count: number }>
> {
  return call<{ recommendations: PluginRecommendation[]; count: number; dismissed_count: number }>(
    "/api/plugins/recommendations/scan",
    { method: "POST", body: {} }
  );
}

export async function dismissPluginRecommendation(
  pluginId: string
): Promise<Res<{ recommendations: PluginRecommendation[]; count: number; dismissed_count: number }>> {
  return call<{ recommendations: PluginRecommendation[]; count: number; dismissed_count: number }>(
    "/api/plugins/recommendations/dismiss",
    { method: "POST", body: { plugin_id: pluginId } }
  );
}

export async function fetchPersonalModelConfig(): Promise<Res<PersonalModelConfigPayload>> {
  return call<PersonalModelConfigPayload>("/api/config/personal");
}

export type EmployeeModelKey = {
  user_id: string;
  username: string;
  display_name: string;
  disabled: boolean;
  has_key: boolean;
  key_hint: string | null;
  model_base_url: string | null;
  model_id: string | null;
  check: { ok: boolean; error: string | null; checked_ms: number } | null;
};

export async function listEmployeeModelKeys(): Promise<Res<{ keys: EmployeeModelKey[]; company_key: boolean }>> {
  return call("/api/management/model-keys");
}

export async function assignEmployeeModelKey(payload: {
  user_id: string;
  api_key: string;
  model_base_url?: string;
  model_id?: string;
}): Promise<Res<EmployeeModelKey>> {
  return call("/api/management/model-keys", { method: "POST", body: payload });
}

export async function revokeEmployeeModelKey(user_id: string): Promise<Res<EmployeeModelKey>> {
  return call("/api/management/model-keys/revoke", { method: "POST", body: { user_id } });
}

export async function checkEmployeeModelKey(user_id: string): Promise<Res<EmployeeModelKey>> {
  return call("/api/management/model-keys/check", { method: "POST", body: { user_id } });
}

export async function resetDismissedPluginRecommendations(): Promise<
  Res<{ recommendations: PluginRecommendation[]; count: number; dismissed_count: number }>
> {
  return call<{ recommendations: PluginRecommendation[]; count: number; dismissed_count: number }>(
    "/api/plugins/recommendations/dismiss",
    { method: "POST", body: { reset: true } }
  );
}

export async function getPluginRegistry(): Promise<Res<PluginRegistryStatus>> {
  return call<PluginRegistryStatus>("/api/plugins/registry");
}

export async function updatePluginRegistryConfig(payload: {
  auto_update?: "auto" | "manual" | "off";
  sync_interval_secs?: number;
  sources?: PluginRegistrySource[];
  add_source?: { id?: string; name?: string; kind?: string; url: string; enabled?: boolean };
  remove_source_id?: string;
}): Promise<Res<PluginRegistryStatus>> {
  return call<PluginRegistryStatus>("/api/plugins/registry/config", {
    method: "PUT",
    body: payload,
  });
}

export async function syncPluginRegistry(): Promise<Res<PluginRegistryStatus>> {
  return call<PluginRegistryStatus>("/api/plugins/registry/sync", {
    method: "POST",
    body: {},
  });
}

export async function searchPluginRegistry(query: string): Promise<Res<PluginRegistrySearchResult>> {
  const q = encodeURIComponent(query.trim());
  return call<PluginRegistrySearchResult>(`/api/plugins/registry/search?q=${q}`);
}

export async function installRegistryPlugin(payload: {
  plugin_id?: string;
  spec?: Partial<PluginSpecItem>;
  credentials?: Record<string, string>;
}): Promise<Res<{ ok: boolean; plugin: PluginSpecItem; mcp_server_id: string }>> {
  return call<{ ok: boolean; plugin: PluginSpecItem; mcp_server_id: string }>(
    "/api/plugins/registry/install",
    {
      method: "POST",
      body: payload,
    }
  );
}

export async function uninstallRegistryPlugin(
  pluginId: string
): Promise<Res<{ ok: boolean; plugin_id: string; plugins: PluginSpecItem[] }>> {
  return call<{ ok: boolean; plugin_id: string; plugins: PluginSpecItem[] }>(
    "/api/plugins/registry/uninstall",
    {
      method: "POST",
      body: { plugin_id: pluginId },
    }
  );
}

export async function togglePlugin(
  pluginId: string,
  opts: { enabled?: boolean; preferred_mode?: "auto" | "local" | "cloud" }
): Promise<Res<{ plugin: PluginSpecItem }>> {
  return call<{ plugin: PluginSpecItem }>("/api/plugins/toggle", {
    method: "POST",
    body: {
      plugin_id: pluginId,
      ...(typeof opts.enabled === "boolean" ? { enabled: opts.enabled } : {}),
      ...(opts.preferred_mode ? { preferred_mode: opts.preferred_mode } : {}),
    },
  });
}

export async function runPluginAction(
  pluginId: string,
  action: string,
  opts?: { mode?: "auto" | "local" | "cloud"; args?: Record<string, unknown>; thread_id?: string }
): Promise<Res<{ ok: boolean; mode: "local" | "cloud"; output: string }>> {
  return call<{ ok: boolean; mode: "local" | "cloud"; output: string }>("/api/plugins/action", {
    method: "POST",
    body: {
      plugin_id: pluginId,
      action,
      ...(opts?.mode ? { mode: opts.mode } : {}),
      ...(opts?.args ? { args: opts.args } : {}),
      ...(opts?.thread_id ? { thread_id: opts.thread_id } : {}),
    },
  });
}

export async function listPluginOAuthSuites(): Promise<Res<{ suites: PluginOAuthSuite[] }>> {
  const r = await call<{ suites?: PluginOAuthSuite[] }>("/api/plugins/oauth/apps");
  if (!r.ok) return r;
  return { ok: true, data: { suites: Array.isArray(r.data.suites) ? r.data.suites : [] } };
}

export async function savePluginOAuthApp(payload: {
  provider: "google" | "microsoft";
  client_id: string;
  client_secret?: string;
  clear_client_secret?: boolean;
  tenant?: string;
}): Promise<Res<{ suites: PluginOAuthSuite[] }>> {
  return call<{ suites: PluginOAuthSuite[] }>("/api/plugins/oauth/apps", {
    method: "PUT",
    body: payload,
  });
}

export async function startPluginOAuth(
  provider: "google" | "microsoft",
  returnTo = "/"
): Promise<Res<{ ok: boolean; authorization_url?: string; demo_connected?: boolean; provider?: string }>> {
  return call<{ ok: boolean; authorization_url?: string; demo_connected?: boolean; provider?: string }>(
    "/api/plugins/oauth/start",
    { method: "POST", body: { provider, return_to: returnTo } }
  );
}

/** Opens the provider's own sign-in page in this window; it comes back here. Answers what went wrong, if anything. */
export async function signInWith(provider: "google" | "microsoft"): Promise<string | null> {
  const res = await startPluginOAuth(provider, "/");
  if (!res.ok) return res.error || "Could not open the sign-in page.";
  if (!res.data.authorization_url) return "Could not open the sign-in page.";
  window.location.assign(res.data.authorization_url);
  return null;
}

export async function disconnectPluginOAuth(
  provider: "google" | "microsoft"
): Promise<Res<{ suites: PluginOAuthSuite[] }>> {
  return call<{ suites: PluginOAuthSuite[] }>("/api/plugins/oauth/disconnect", {
    method: "POST",
    body: { provider },
  });
}

// ---------------------------------------------------------------------------
// Voice Calls, 1-Click Support Tickets, Remote Desktop & Recorded Workflows
// ---------------------------------------------------------------------------

export type VoiceConfigPayload = {
  ok?: boolean;
  enabled: boolean;
  person_id?: string;
  person_name?: string;
  default_voice?: string;
  supports_browser_speech?: boolean;
};

export type VoiceTurnPayload = {
  ok?: boolean;
  thread_id?: string;
  reply_text: string;
  spoken_text: string;
  steps?: string[];
  actions_taken?: string[];
};

export async function fetchVoiceConfig(): Promise<Res<VoiceConfigPayload>> {
  return call<VoiceConfigPayload>("/api/voice/config");
}

export async function sendVoiceTurn(body: {
  transcript: string;
  thread_id?: string;
}): Promise<Res<VoiceTurnPayload>> {
  return call<VoiceTurnPayload>("/api/voice/turn", {
    method: "POST",
    body,
  });
}

export type SupportTicketStatus =
  | "open"
  | "being_fixed"
  | "in_progress"
  | "investigating"
  | "fixed"
  | "resolved"
  | "closed"
  | string;

export type SupportTicketComment = {
  id?: string;
  author?: string;
  role?: string;
  text: string;
  ts_ms?: number;
};

export type SupportTicket = {
  id: string;
  title?: string;
  summary?: string;
  description?: string;
  details?: string;
  category?: string;
  severity?: string;
  status: SupportTicketStatus;
  person_id?: string;
  person_name?: string;
  node_id?: string | null;
  include_diagnostics?: boolean;
  include_screen?: boolean;
  diagnostics?: Record<string, unknown> | null;
  diagnostics_summary?: string;
  resolution?: string | null;
  resolution_note?: string | null;
  resolved_by?: string | null;
  resolved_ms?: number | null;
  agent_summary?: string;
  agent_steps?: unknown[];
  support_agent_steps?: unknown[];
  comments?: SupportTicketComment[];
  created_ms?: number;
  updated_ms?: number;
};

export async function fetchSupportTickets(): Promise<Res<{ tickets: SupportTicket[] }>> {
  const r = await call<{ tickets?: SupportTicket[] }>("/api/support/tickets");
  if (!r.ok) return r;
  return { ok: true, data: { tickets: Array.isArray(r.data.tickets) ? r.data.tickets : [] } };
}

export async function createSupportTicket(body: {
  summary: string;
  title?: string;
  details?: string;
  description?: string;
  include_diagnostics?: boolean;
  include_screen?: boolean;
}): Promise<Res<{ ok?: boolean; ticket: SupportTicket }>> {
  return call<{ ok?: boolean; ticket: SupportTicket }>("/api/support/tickets", {
    method: "POST",
    body: {
      title: body.title ?? body.summary,
      summary: body.summary,
      description: body.description ?? body.details,
      details: body.details,
      include_diagnostics: body.include_diagnostics,
      include_screen: body.include_screen,
    },
  });
}

export async function commentSupportTicket(
  ticketId: string,
  text: string
): Promise<Res<{ ok?: boolean; ticket?: SupportTicket }>> {
  return call<{ ok?: boolean; ticket?: SupportTicket }>(
    `/api/support/tickets/${encodeURIComponent(ticketId)}/comment`,
    { method: "POST", body: { body: text, text } }
  );
}

export async function fetchManagementTickets(): Promise<Res<{ tickets: SupportTicket[] }>> {
  const r = await call<{ tickets?: SupportTicket[] }>("/api/management/tickets");
  if (!r.ok) return r;
  return { ok: true, data: { tickets: Array.isArray(r.data.tickets) ? r.data.tickets : [] } };
}

export async function runSupportAgentOnTicket(ticketId: string): Promise<
  Res<{
    ok?: boolean;
    ticket?: SupportTicket;
    steps?: unknown[];
    support_agent_steps?: unknown[];
    resolution?: string;
    summary?: string;
  }>
> {
  return call(`/api/management/tickets/${encodeURIComponent(ticketId)}/run-support-agent`, {
    method: "POST",
    body: {},
  });
}

export async function resolveManagementTicket(
  ticketId: string,
  resolution?: string
): Promise<Res<{ ok?: boolean; ticket?: SupportTicket }>> {
  return call(`/api/management/tickets/${encodeURIComponent(ticketId)}/resolve`, {
    method: "POST",
    body: resolution ? { resolution, resolution_note: resolution } : {},
  });
}

export type DesktopWindowItem =
  | string
  | { id?: string; title?: string; app?: string; focused?: boolean };

export type DesktopNode = {
  id: string;
  name?: string;
  label?: string;
  hostname?: string;
  os?: string;
  arch?: string;
  status?: string;
  driver?: string;
  owner_person_id?: string;
  owner_name?: string;
  online?: boolean;
  last_seen_ms?: number;
  active_window?: string | null;
  windows?: DesktopWindowItem[];
};

export type DesktopScreenPayload = {
  ok?: boolean;
  node_id?: string;
  window_title?: string;
  active_window?: string;
  windows?: DesktopWindowItem[];
  image_base64?: string;
  screenshot_url?: string;
  mime_type?: string;
  preview_text?: string;
  note?: string;
  captured_ms?: number;
  result?: unknown;
};

export type DesktopActionPayload = {
  action:
    | "focus_window"
    | "click"
    | "double_click"
    | "type_text"
    | "hotkey"
    | "scroll"
    | "screenshot"
    | "list_windows"
    | "status";
  window?: string;
  title?: string;
  x?: number;
  y?: number;
  text?: string;
  keys?: string;
  hotkey?: string;
  direction?: string;
};

export type DesktopPairTokenPayload = {
  ok?: boolean;
  token: string;
  token_id?: string;
  expires_ms?: number;
  expires_at_ms?: number;
  owner_person_id?: string;
  command?: string;
};

export type DesktopSessionAudit = {
  id?: string;
  node_id?: string;
  actor?: string;
  action?: string;
  detail?: string;
  ts_ms?: number;
};

export async function fetchDesktopNodes(): Promise<Res<{ nodes: DesktopNode[] }>> {
  const r = await call<{ nodes?: DesktopNode[] }>("/api/desktop/nodes");
  if (!r.ok) return r;
  return { ok: true, data: { nodes: Array.isArray(r.data.nodes) ? r.data.nodes : [] } };
}

/** The window the agent last worked in on this person's computer. */
export async function fetchDesktopLive(): Promise<Res<{ image_base64?: string; ts_ms?: number } | null>> {
  return call("/api/desktop/live");
}

export async function createDesktopPairToken(
  ownerPersonId?: string
): Promise<Res<DesktopPairTokenPayload>> {
  return call<DesktopPairTokenPayload>("/api/desktop/pair-token", {
    method: "POST",
    body: ownerPersonId ? { owner_person_id: ownerPersonId } : {},
  });
}

export async function fetchDesktopNodeScreen(
  nodeId: string
): Promise<Res<DesktopScreenPayload>> {
  return call<DesktopScreenPayload>(
    `/api/desktop/nodes/${encodeURIComponent(nodeId)}/screen`
  );
}

export async function runDesktopNodeAction(
  nodeId: string,
  body: DesktopActionPayload
): Promise<Res<{ ok?: boolean; result?: unknown; output?: string; screen?: DesktopScreenPayload }>> {
  return call(`/api/desktop/nodes/${encodeURIComponent(nodeId)}/action`, {
    method: "POST",
    body,
  });
}

export async function fetchDesktopSessions(): Promise<Res<{ sessions: DesktopSessionAudit[] }>> {
  const r = await call<{ sessions?: DesktopSessionAudit[] }>("/api/desktop/sessions");
  if (!r.ok) return r;
  return { ok: true, data: { sessions: Array.isArray(r.data.sessions) ? r.data.sessions : [] } };
}

export type RecordedWorkflow = {
  id: string;
  title: string;
  trigger_pattern?: string;
  steps: string[];
  conventions?: string[];
  confirmation_count?: number;
  auto_takeover?: boolean;
  dismissed?: boolean;
  updated_ms?: number;
};

export async function fetchRecordedWorkflows(): Promise<Res<{ workflows: RecordedWorkflow[] }>> {
  const r = await call<{ workflows?: RecordedWorkflow[] }>("/api/workflows/recorded");
  if (!r.ok) return r;
  return { ok: true, data: { workflows: Array.isArray(r.data.workflows) ? r.data.workflows : [] } };
}

export async function toggleRecordedWorkflow(
  workflowId: string,
  body: { auto_takeover?: boolean; dismissed?: boolean }
): Promise<Res<{ ok?: boolean; workflow?: RecordedWorkflow }>> {
  return call(`/api/workflows/recorded/${encodeURIComponent(workflowId)}/toggle`, {
    method: "POST",
    body,
  });
}

// ---------------------------------------------------------------------------
// Persistent Main Session, Managed Sub-Chats/Board, Hindsight, Lessons & Economy
// ---------------------------------------------------------------------------

export type SessionRank = "commander" | "knight" | "scout" | "sentinel" | "tactician" | string;
export type SessionStatus = "active" | "waiting" | "done" | "paused" | string;

export type ManagedSession = {
  id: string;
  title?: string;
  kind?: "main" | "sub_chat" | string;
  parent_session_id?: string | null;
  rank?: SessionRank | null;
  status?: SessionStatus;
  summary?: string;
  scope?: string;
  messages?: number;
};

export type SessionBoardMessage = {
  seq: number;
  from_session?: string;
  to_session?: string;
  rank?: SessionRank;
  tag?: string;
  text: string;
  ts_ms?: number;
};

export type SessionsOverviewPayload = {
  ok?: boolean;
  main_session: ManagedSession | null;
  sub_sessions: ManagedSession[];
  board_messages: SessionBoardMessage[];
};

export async function fetchSessionsOverview(): Promise<Res<SessionsOverviewPayload>> {
  const r = await call<Partial<SessionsOverviewPayload>>("/api/sessions/overview");
  if (!r.ok) return r;
  return {
    ok: true,
    data: {
      ok: r.data.ok,
      main_session: r.data.main_session ?? null,
      sub_sessions: Array.isArray(r.data.sub_sessions) ? r.data.sub_sessions : [],
      board_messages: Array.isArray(r.data.board_messages) ? r.data.board_messages : [],
    },
  };
}

export async function createSubSession(body: {
  title?: string;
  scope?: string;
  rank?: SessionRank;
  task?: string;
}): Promise<Res<{ ok?: boolean; id?: string; session?: ManagedSession }>> {
  return call("/api/sessions/sub", { method: "POST", body });
}

export async function fetchSessionBoard(
  since?: number
): Promise<Res<{ ok?: boolean; head: number; messages: SessionBoardMessage[] }>> {
  const qs = typeof since === "number" ? `?since=${since}` : "";
  const r = await call<{ ok?: boolean; head?: number; messages?: SessionBoardMessage[] }>(
    `/api/sessions/board${qs}`
  );
  if (!r.ok) return r;
  return {
    ok: true,
    data: {
      ok: r.data.ok,
      head: typeof r.data.head === "number" ? r.data.head : 0,
      messages: Array.isArray(r.data.messages) ? r.data.messages : [],
    },
  };
}

export async function postSessionBoard(body: {
  from_session?: string;
  to_session?: string;
  rank?: SessionRank;
  tag?: string;
  text: string;
}): Promise<Res<{ ok?: boolean; message?: SessionBoardMessage }>> {
  return call("/api/sessions/board", { method: "POST", body });
}

export type HindsightKind = "world" | "experience" | "opinion" | "mental_model";

export type HindsightMemoryItem = {
  id: string;
  kind: HindsightKind | string;
  content: string;
  entities?: string[];
  confidence?: number;
  source_session_id?: string | null;
  created_ms?: number;
  updated_ms?: number;
};

export type HindsightCounts = {
  world: number;
  experience: number;
  opinion: number;
  mental_model: number;
};

export async function fetchHindsightMemory(opts?: {
  query?: string;
  kind?: string;
  top?: number;
}): Promise<Res<{ ok?: boolean; items: HindsightMemoryItem[]; counts: HindsightCounts }>> {
  const params = new URLSearchParams();
  if (opts?.query?.trim()) params.set("query", opts.query.trim());
  if (opts?.kind?.trim()) params.set("kind", opts.kind.trim());
  if (typeof opts?.top === "number") params.set("top", String(opts.top));
  const qs = params.toString() ? `?${params.toString()}` : "";
  const r = await call<{
    ok?: boolean;
    items?: HindsightMemoryItem[];
    counts?: Partial<HindsightCounts>;
  }>(`/api/memory/hindsight${qs}`);
  if (!r.ok) return r;
  const c = r.data.counts ?? {};
  return {
    ok: true,
    data: {
      ok: r.data.ok,
      items: Array.isArray(r.data.items) ? r.data.items : [],
      counts: {
        world: Number(c.world ?? 0),
        experience: Number(c.experience ?? 0),
        opinion: Number(c.opinion ?? 0),
        mental_model: Number(c.mental_model ?? 0),
      },
    },
  };
}

export async function retainHindsightMemory(body: {
  kind: HindsightKind;
  content: string;
  entities?: string[];
  confidence?: number;
  source_session_id?: string;
}): Promise<Res<{ ok?: boolean; item?: HindsightMemoryItem }>> {
  return call("/api/memory/hindsight/retain", { method: "POST", body });
}

export async function reflectHindsightMemory(body?: {
  topic?: string;
  query?: string;
}): Promise<Res<{ ok?: boolean; mental_model?: HindsightMemoryItem | string; source_count?: number }>> {
  return call("/api/memory/hindsight/reflect", { method: "POST", body: body ?? {} });
}

export type CompanyLesson = {
  id: string;
  domain?: string;
  slug?: string;
  cue: string;
  lesson: string;
  evidence?: string;
  confidence?: number;
  verdict?: string;
  author_person_id?: string;
  created_ms?: number;
};

export async function fetchCompanyLessons(opts?: {
  query?: string;
  domain?: string;
  top?: number;
}): Promise<Res<{ ok?: boolean; count?: number; lessons: CompanyLesson[] }>> {
  const params = new URLSearchParams();
  if (opts?.query?.trim()) params.set("query", opts.query.trim());
  if (opts?.domain?.trim()) params.set("domain", opts.domain.trim());
  if (typeof opts?.top === "number") params.set("top", String(opts.top));
  const qs = params.toString() ? `?${params.toString()}` : "";
  const r = await call<{ ok?: boolean; count?: number; lessons?: CompanyLesson[] }>(
    `/api/company/lessons${qs}`
  );
  if (!r.ok) return r;
  return {
    ok: true,
    data: {
      ok: r.data.ok,
      count: r.data.count,
      lessons: Array.isArray(r.data.lessons) ? r.data.lessons : [],
    },
  };
}

export async function createCompanyLesson(body: {
  cue: string;
  lesson: string;
  domain?: string;
  evidence?: string;
}): Promise<Res<{ ok?: boolean; lesson?: CompanyLesson }>> {
  return call("/api/company/lessons", { method: "POST", body });
}

export type EconomyStatsPayload = {
  ok?: boolean;
  chars_saved: number;
  est_tokens_saved: number;
  cache_hits: number;
  loop_redirects: number;
  active_micro_skills: string[] | number;
  advisor_model_id?: string | null;
};

export async function fetchEconomyStats(): Promise<Res<EconomyStatsPayload>> {
  const r = await call<Partial<EconomyStatsPayload>>("/api/economy/stats");
  if (!r.ok) return r;
  return {
    ok: true,
    data: {
      ok: r.data.ok,
      chars_saved: Number(r.data.chars_saved ?? 0),
      est_tokens_saved: Number(r.data.est_tokens_saved ?? 0),
      cache_hits: Number(r.data.cache_hits ?? 0),
      loop_redirects: Number(r.data.loop_redirects ?? 0),
      active_micro_skills: Array.isArray(r.data.active_micro_skills)
        ? r.data.active_micro_skills
        : Number(r.data.active_micro_skills ?? 0),
      advisor_model_id: r.data.advisor_model_id ?? null,
    },
  };
}

export async function sendAppAgentMessage(
  appId: string,
  body: { message: string; context?: unknown }
): Promise<
  Res<{
    ok?: boolean;
    mode?: string;
    app_id?: string;
    reply?: string;
    actions?: unknown[];
    latency_ms?: number;
  }>
> {
  return call(`/api/apps/${encodeURIComponent(appId)}/agent-message`, {
    method: "POST",
    body,
  });
}

export async function relayAppSession(
  appId: string,
  body: { session_id: string; actions: unknown[]; summary?: string },
  opts?: { keepalive?: boolean }
): Promise<
  Res<{
    ok?: boolean;
    relayed?: boolean;
    duplicate?: boolean;
    reason?: string;
    session_id?: string;
    action_count?: number;
  }>
> {
  const url = `/api/apps/${encodeURIComponent(appId)}/relay`;
  if (opts?.keepalive) {
    try {
      const r = await fetch(url, {
        method: "POST",
        cache: "no-store",
        keepalive: true,
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body),
      });
      const raw = await r.text();
      let parsed: Record<string, unknown> = {};
      try {
        parsed = raw ? (JSON.parse(raw) as Record<string, unknown>) : {};
      } catch {
        parsed = {};
      }
      if (!r.ok) {
        return {
          ok: false,
          error: typeof parsed.error === "string" ? parsed.error : "Could not relay app session.",
          status: r.status,
        };
      }
      return {
        ok: true,
        data: parsed as {
          ok?: boolean;
          relayed?: boolean;
          duplicate?: boolean;
          reason?: string;
          session_id?: string;
          action_count?: number;
        },
      };
    } catch {
      return { ok: false, error: "Could not reach the Ergon server.", status: 0 };
    }
  }
  return call(url, { method: "POST", body });
}

// ---------------------------------------------------------------------------
// Institutional AI: Team Playbooks, Living Context, Self-Heal & Management Growth
// ---------------------------------------------------------------------------

export type PlaybookRecommendation = {
  id: string;
  title: string;
  prompt: string;
  why_for_you: string;
  kind: "breakthrough" | "starter" | string;
  category: string;
  cadence_hint?: string | null;
  adoption_count: number;
  author_name: string;
  score: number;
  build_pattern?: "automate" | "upgrade" | "invent" | string;
  lifecycle_stage?: "personal" | "team_verified" | "production" | string;
};

export type CompanyBreakthrough = {
  id: string;
  title: string;
  summary: string;
  prompt_template: string;
  category: string;
  target_roles: string[];
  required_tools: string[];
  author_person_id: string;
  author_name: string;
  adoption_count: number;
  adopted_by: string[];
  source_experiment_id?: string | null;
  created_ms: number;
  build_pattern?: "automate" | "upgrade" | "invent" | string;
  lifecycle_stage?: "personal" | "team_verified" | "production" | string;
};

export type ShareBreakthroughPayload = {
  title: string;
  summary: string;
  prompt_template?: string;
  prompt?: string;
  category?: string;
  target_roles?: string[];
  required_tools?: string[];
  source_experiment_id?: string;
};

export async function getPlaybookRecommendations(
  limit?: number
): Promise<
  Res<{
    ok?: boolean;
    recommendations: PlaybookRecommendation[];
    breakthroughs: CompanyBreakthrough[];
  }>
> {
  const qs = typeof limit === "number" && Number.isFinite(limit) ? `?limit=${Math.max(1, Math.floor(limit))}` : "";
  const r = await call<{
    ok?: boolean;
    recommendations?: PlaybookRecommendation[];
    breakthroughs?: CompanyBreakthrough[];
  }>(`/api/playbooks/recommendations${qs}`);
  if (!r.ok) return r;
  return {
    ok: true,
    data: {
      ok: r.data.ok,
      recommendations: Array.isArray(r.data.recommendations) ? r.data.recommendations : [],
      breakthroughs: Array.isArray(r.data.breakthroughs) ? r.data.breakthroughs : [],
    },
  };
}

export async function shareBreakthrough(
  payload: ShareBreakthroughPayload
): Promise<Res<{ ok?: boolean; breakthrough: CompanyBreakthrough }>> {
  return call("/api/playbooks/breakthroughs", { method: "POST", body: payload });
}

export async function adoptBreakthrough(
  breakthroughId: string
): Promise<Res<{ ok?: boolean; breakthrough: CompanyBreakthrough }>> {
  return call("/api/playbooks/adopt", {
    method: "POST",
    body: { breakthrough_id: breakthroughId },
  });
}

export type ContextDigestSummary = {
  available?: boolean;
  version?: number;
  person_id?: string;
  synthesized_at_ms: number;
  next_due_ms: number;
  active_projects: string[];
  key_collaborators?: string[];
  connected_apps: string[];
  recent_outcomes: string[];
  open_questions?: string[];
  stale_pruned: number;
  summary_markdown: string;
};

export type ContextLayerFile = {
  name: string;
  title: string;
  markdown: string;
  updated_ms: number;
  read_only: boolean;
};

export type ContextPinnedEntry =
  | string
  | {
      section?: string;
      note?: string;
      text?: string;
      ts_ms?: number;
    };

export type ContextFilesPayload = {
  ok?: boolean;
  worm?: boolean;
  synthesized_at_ms: number;
  next_due_ms: number;
  files: ContextLayerFile[];
  pinned: ContextPinnedEntry[];
  forgotten: string[];
};

export async function getContextDigest(): Promise<
  Res<{ ok?: boolean; digest: ContextDigestSummary }>
> {
  return call("/api/context/digest");
}

export async function synthesizeContext(): Promise<
  Res<{ ok?: boolean; digest: ContextDigestSummary }>
> {
  return call("/api/context/synthesize", { method: "POST", body: {} });
}

export async function getContextFiles(): Promise<Res<ContextFilesPayload>> {
  const r = await call<Partial<ContextFilesPayload>>("/api/context/files");
  if (!r.ok) return r;
  return {
    ok: true,
    data: {
      ok: r.data.ok,
      worm: r.data.worm,
      synthesized_at_ms: Number(r.data.synthesized_at_ms ?? 0),
      next_due_ms: Number(r.data.next_due_ms ?? 0),
      files: Array.isArray(r.data.files) ? r.data.files : [],
      pinned: Array.isArray(r.data.pinned) ? r.data.pinned : [],
      forgotten: Array.isArray(r.data.forgotten) ? r.data.forgotten : [],
    },
  };
}

export async function pinContextNote(
  section: string,
  note: string
): Promise<
  Res<{ ok?: boolean; digest?: ContextDigestSummary; pinned?: ContextPinnedEntry[] }>
> {
  return call("/api/context/pin", { method: "POST", body: { section, note } });
}

export async function forgetContextItem(
  item: string
): Promise<Res<{ ok?: boolean; digest?: ContextDigestSummary; forgotten?: string[] }>> {
  return call("/api/context/forget", { method: "POST", body: { item } });
}

export type QuickSchedulePayload = {
  prompt: string;
  cadence: "daily" | "weekdays" | "weekly" | string;
  name?: string;
};

export async function quickScheduleRoutine(
  payload: QuickSchedulePayload
): Promise<Res<{ ok?: boolean; routine: Record<string, unknown> }>> {
  return call("/api/routines/quick-schedule", { method: "POST", body: payload });
}

export type SelfHealEvent = {
  id?: string;
  integration?: string;
  category?: string;
  recoverable?: boolean;
  recovered?: boolean;
  status?: string;
  plain_english?: string;
  recommended_action?: string;
  ticket_id?: string | null;
  ts_ms?: number;
};

export type SelfHealStatusPayload = {
  ok?: boolean;
  healthy: boolean;
  auto_recovered_24h: number;
  needs_attention: SelfHealEvent[];
  events: SelfHealEvent[];
};

export async function getSelfHealStatus(): Promise<Res<SelfHealStatusPayload>> {
  const r = await call<Partial<SelfHealStatusPayload>>("/api/self-heal/status");
  if (!r.ok) return r;
  return {
    ok: true,
    data: {
      ok: r.data.ok,
      healthy: r.data.healthy !== false,
      auto_recovered_24h: Number(r.data.auto_recovered_24h ?? 0),
      needs_attention: Array.isArray(r.data.needs_attention) ? r.data.needs_attention : [],
      events: Array.isArray(r.data.events) ? r.data.events : [],
    },
  };
}

export type GrowthBottleneck = {
  id: string;
  title: string;
  category: string;
  north_star_metric: string;
  unit: string;
  baseline_value: number;
  current_value: number;
  target_value: number;
  owner_role: string;
  cadence: string;
  auto_iterate: boolean;
  status: string;
  created_ms: number;
  updated_ms: number;
};

export type GrowthExperiment = {
  id: string;
  bottleneck_id: string;
  title: string;
  hypothesis: string;
  channel: string;
  variants: string[];
  metric_name: string;
  metric_before: number;
  metric_after?: number | null;
  lift_pct?: number | null;
  verdict: "winner" | "reverted" | "running" | "draft" | string;
  swarm_id?: string | null;
  deliverables: string[];
  promoted_breakthrough_id?: string | null;
  created_by: string;
  created_ms: number;
  updated_ms: number;
};

export type CoordinationOverlap = {
  topic: string;
  people: string[];
  similarity_pct: number;
  suggestion: string;
};

export type InstitutionalPulse = {
  active_bottlenecks: number;
  running_experiments: number;
  winning_experiments: number;
  avg_winning_lift_pct: number;
  shared_breakthroughs: number;
  floor_rising_pct: number;
  coordination_overlaps: CoordinationOverlap[];
};

export type ManagementGrowthPayload = {
  ok?: boolean;
  bottlenecks: GrowthBottleneck[];
  experiments: GrowthExperiment[];
  pulse: InstitutionalPulse;
  breakthroughs: CompanyBreakthrough[];
};

export type UpsertGrowthBottleneckPayload = {
  id?: string;
  title: string;
  category?: string;
  north_star_metric: string;
  unit?: string;
  baseline_value?: number;
  current_value?: number;
  target_value?: number;
  owner_role?: string;
  cadence?: string;
  auto_iterate?: boolean;
  status?: string;
};

export type LaunchGrowthSprintPayload = {
  bottleneck_id: string;
  title?: string;
  hypothesis?: string;
  channel?: string;
  variants?: string[];
  model?: string;
};

export type RecordExperimentOutcomePayload = {
  metric_after: number;
  verdict?: "winner" | "reverted" | "running" | "draft" | string;
  promote_to_playbook?: boolean;
  deliverables?: string[];
};

export async function getManagementGrowth(): Promise<Res<ManagementGrowthPayload>> {
  const r = await call<Partial<ManagementGrowthPayload>>("/api/management/growth");
  if (!r.ok) return r;
  const p = r.data.pulse ?? ({} as Partial<InstitutionalPulse>);
  return {
    ok: true,
    data: {
      ok: r.data.ok,
      bottlenecks: Array.isArray(r.data.bottlenecks) ? r.data.bottlenecks : [],
      experiments: Array.isArray(r.data.experiments) ? r.data.experiments : [],
      pulse: {
        active_bottlenecks: Number(p.active_bottlenecks ?? 0),
        running_experiments: Number(p.running_experiments ?? 0),
        winning_experiments: Number(p.winning_experiments ?? 0),
        avg_winning_lift_pct: Number(p.avg_winning_lift_pct ?? 0),
        shared_breakthroughs: Number(p.shared_breakthroughs ?? 0),
        floor_rising_pct: Number(p.floor_rising_pct ?? 0),
        coordination_overlaps: Array.isArray(p.coordination_overlaps) ? p.coordination_overlaps : [],
      },
      breakthroughs: Array.isArray(r.data.breakthroughs) ? r.data.breakthroughs : [],
    },
  };
}

export async function upsertGrowthBottleneck(
  payload: UpsertGrowthBottleneckPayload
): Promise<Res<{ ok?: boolean; bottleneck: GrowthBottleneck }>> {
  return call("/api/management/growth/bottlenecks", { method: "POST", body: payload });
}

export async function launchGrowthSprint(
  payload: LaunchGrowthSprintPayload
): Promise<
  Res<{
    ok?: boolean;
    experiment: GrowthExperiment;
    swarm_id: string;
    swarm?: Record<string, unknown>;
  }>
> {
  return call("/api/management/growth/sprint", { method: "POST", body: payload });
}

export async function recordExperimentOutcome(
  id: string,
  payload: RecordExperimentOutcomePayload
): Promise<Res<{ ok?: boolean; experiment: GrowthExperiment }>> {
  return call(`/api/management/growth/experiments/${encodeURIComponent(id)}/outcome`, {
    method: "POST",
    body: payload,
  });
}

export async function synthesizeAllContexts(): Promise<
  Res<{ ok?: boolean; synthesized_count: number }>
> {
  return call("/api/management/context/synthesize-all", { method: "POST", body: {} });
}

// ---------------------------------------------------------------------------
// Wave 2 Workflows: Goals, Delegation Audit, Interactive Pages, Team Assistants,
// Decision Precedents, Event Triggers, Economics, Readiness & Blind Evals
// ---------------------------------------------------------------------------

export type GoalCriterion = {
  metric: string;
  target: number;
  current: number;
  passed: boolean;
};

export type GoalLoop = {
  id: string;
  title: string;
  objective: string;
  output_artifact?: string;
  finish_criteria: GoalCriterion[];
  max_cycles: number;
  max_cost_usd: number;
  status: "active" | "achieved" | "stopped" | "budget_capped" | string;
  cycles_run: number;
  cost_usd: number;
  history?: Array<{ cycle?: number; note?: string; cost_usd?: number; ts_ms?: number }>;
  /** The chat thread where the main agent works on it. */
  thread_id?: string;
  created_ms?: number;
  updated_ms?: number;
};

/** Start a goal: the main agent runs it in its own thread, so the person keeps chatting. */
export async function startGoalRun(goalId: string, message: string): Promise<Res<{ thread_id: string }>> {
  return call("/api/chat", { method: "POST", body: { message, goal_id: goalId } });
}

/** Everything that repeats: your own routines, plus the company's standing jobs when you manage the company. `brief` leaves out each run's receipt check, which the list in a chat does not show. */
export async function getRoutines(): Promise<Res<{ routines: Routine[] }>> {
  const r = await call<{ routines?: Routine[] }>("/api/routines?brief=1");
  if (!r.ok) return r;
  return { ok: true, data: { routines: Array.isArray(r.data.routines) ? r.data.routines : [] } };
}

/** Pause or resume one repeating job. */
export async function setRoutineEnabled(id: string, enabled: boolean): Promise<Res<{ routine: Routine }>> {
  return call(`/api/routines/${encodeURIComponent(id)}`, { method: "PATCH", body: { enabled } });
}

export async function getGoals(): Promise<Res<{ ok?: boolean; goals: GoalLoop[] }>> {
  const r = await call<{ ok?: boolean; goals?: GoalLoop[] }>("/api/goals");
  if (!r.ok) return r;
  return { ok: true, data: { ok: r.data.ok, goals: Array.isArray(r.data.goals) ? r.data.goals : [] } };
}

export async function createGoal(payload: {
  title: string;
  objective: string;
  output_artifact?: string;
  finish_criteria: Array<{ metric: string; target: number; current?: number }>;
  max_cycles?: number;
  max_cost_usd?: number;
}): Promise<Res<{ ok?: boolean; goal: GoalLoop }>> {
  return call("/api/goals", { method: "POST", body: payload });
}

export async function tickGoal(
  id: string,
  payload?: { note?: string; cost_usd?: number; current_values?: Record<string, number> }
): Promise<Res<{ ok?: boolean; goal: GoalLoop }>> {
  return call(`/api/goals/${encodeURIComponent(id)}/tick`, {
    method: "POST",
    body: payload ?? {},
  });
}

export async function stopGoal(id: string): Promise<Res<{ ok?: boolean; goal: GoalLoop }>> {
  return call(`/api/goals/${encodeURIComponent(id)}/stop`, { method: "POST", body: {} });
}

export type DelegationAuditItem = {
  id: string;
  title: string;
  value_frequency: number;
  teachability: number;
  verifiability: number;
  reversibility: number;
  low_personal_taste: number;
  total_score: number;
  tier: "auto_delegate" | "collaborative" | "human_led" | string;
  blockers: string[];
  converted?: boolean;
  routine_id?: string | null;
  created_ms?: number;
};

export async function getDelegationAudit(): Promise<
  Res<{ ok?: boolean; items: DelegationAuditItem[] }>
> {
  const r = await call<{ ok?: boolean; items?: DelegationAuditItem[] }>("/api/delegation/audit");
  if (!r.ok) return r;
  return { ok: true, data: { ok: r.data.ok, items: Array.isArray(r.data.items) ? r.data.items : [] } };
}

export async function saveDelegationAudit(payload: {
  title: string;
  value_frequency: number;
  teachability: number;
  verifiability: number;
  reversibility: number;
  low_personal_taste: number;
  blockers?: string[];
}): Promise<Res<{ ok?: boolean; item: DelegationAuditItem }>> {
  return call("/api/delegation/audit", { method: "POST", body: payload });
}

export async function convertDelegationItem(
  id: string,
  payload?: { cadence?: string }
): Promise<Res<{ ok?: boolean; item?: DelegationAuditItem; routine?: Record<string, unknown> }>> {
  return call(`/api/delegation/audit/${encodeURIComponent(id)}/convert`, {
    method: "POST",
    body: payload ?? { cadence: "weekdays" },
  });
}

export type DeliverableAnnotation = {
  id?: string;
  path: string;
  comment: string;
  target_label?: string;
  author_name?: string;
  ts_ms?: number;
};

export async function annotateDeliverable(payload: {
  path: string;
  comment: string;
  target_label?: string;
}): Promise<Res<{ ok?: boolean; annotation: DeliverableAnnotation }>> {
  return call("/api/deliverables/annotate", { method: "POST", body: payload });
}

export type SharedProposal = {
  id: string;
  title: string;
  summary: string;
  artifact_url?: string;
  status: string;
  author_name?: string;
  created_ms?: number;
};

export async function getSharedProposals(): Promise<
  Res<{ ok?: boolean; proposals: SharedProposal[] }>
> {
  const r = await call<{ ok?: boolean; proposals?: SharedProposal[] }>("/api/proposals/shared");
  if (!r.ok) return r;
  return {
    ok: true,
    data: { ok: r.data.ok, proposals: Array.isArray(r.data.proposals) ? r.data.proposals : [] },
  };
}

export async function submitSharedProposal(payload: {
  title: string;
  summary: string;
  artifact_url?: string;
}): Promise<Res<{ ok?: boolean; proposal: SharedProposal }>> {
  return call("/api/proposals/shared", { method: "POST", body: payload });
}

export type TeamAgentRecord = {
  id: string;
  name: string;
  archetype: "expert" | "common_work" | "bridge" | "coordinator" | string;
  sharing_tier: "private" | "shared_knowledge" | "shared_agent" | string;
  human_owner_id: string;
  human_owner_name?: string;
  description?: string;
  donts_policy: string[];
  member_ids?: string[];
  created_ms?: number;
};

export async function getTeamAgents(): Promise<Res<{ ok?: boolean; agents: TeamAgentRecord[] }>> {
  const r = await call<{ ok?: boolean; agents?: TeamAgentRecord[] }>("/api/team-agents");
  if (!r.ok) return r;
  return { ok: true, data: { ok: r.data.ok, agents: Array.isArray(r.data.agents) ? r.data.agents : [] } };
}

export async function createTeamAgent(payload: {
  name: string;
  archetype: string;
  sharing_tier: string;
  human_owner_id?: string;
  description?: string;
  donts_policy?: string[];
}): Promise<Res<{ ok?: boolean; agent: TeamAgentRecord }>> {
  return call("/api/team-agents", { method: "POST", body: payload });
}

export async function updateTeamAgentPolicy(
  id: string,
  payload: { sharing_tier?: string; donts_policy?: string[]; human_owner_id?: string }
): Promise<Res<{ ok?: boolean; agent: TeamAgentRecord }>> {
  return call(`/api/team-agents/${encodeURIComponent(id)}/policy`, {
    method: "POST",
    body: payload,
  });
}

export type DecisionPrecedent = {
  id: string;
  title: string;
  rationale: string;
  scope?: string;
  category?: string;
  author_name?: string;
  created_ms?: number;
};

export async function getDecisionPrecedents(): Promise<
  Res<{ ok?: boolean; precedents: DecisionPrecedent[] }>
> {
  const r = await call<{ ok?: boolean; precedents?: DecisionPrecedent[] }>(
    "/api/decisions/precedents"
  );
  if (!r.ok) return r;
  return {
    ok: true,
    data: { ok: r.data.ok, precedents: Array.isArray(r.data.precedents) ? r.data.precedents : [] },
  };
}

export async function createDecisionPrecedent(payload: {
  title: string;
  rationale: string;
  scope?: string;
  category?: string;
}): Promise<Res<{ ok?: boolean; precedent: DecisionPrecedent }>> {
  return call("/api/decisions/precedents", { method: "POST", body: payload });
}

export type SignalRule = {
  id: string;
  name: string;
  event_kind: "invoice_received" | "support_spike" | "renewal_window" | "sla_breach" | "file_dropped" | string;
  action_prompt: string;
  enabled: boolean;
  last_triggered_ms?: number | null;
};

export async function getSignalRules(): Promise<Res<{ ok?: boolean; rules: SignalRule[] }>> {
  const r = await call<{ ok?: boolean; rules?: SignalRule[] }>("/api/signals/rules");
  if (!r.ok) return r;
  return { ok: true, data: { ok: r.data.ok, rules: Array.isArray(r.data.rules) ? r.data.rules : [] } };
}

export async function createSignalRule(payload: {
  name: string;
  event_kind: string;
  action_prompt: string;
  enabled?: boolean;
}): Promise<Res<{ ok?: boolean; rule: SignalRule }>> {
  return call("/api/signals/rules", { method: "POST", body: payload });
}

export type EconomicsSummary = {
  ok?: boolean;
  cost_per_accepted_usd: number;
  accepted_deliverables: number;
  total_cost_usd: number;
  rework_ratio: number;
  cache_hit_rate: number;
  sovereignty_mode: "standard" | "zero_retention" | "local_only" | string;
  /** An admin confirmed the AI provider's own no-training setting (Ergon cannot see it). */
  provider_confirmed?: boolean;
  daily_budget_usd?: number;
  budget_alert?: boolean;
  by_tier?: Array<{ tier: string; runs: number; cost_usd: number; share_pct?: number }>;
};

export async function getEconomicsSummary(): Promise<Res<EconomicsSummary>> {
  return call("/api/economics/summary");
}

export async function getManagementEconomics(): Promise<Res<EconomicsSummary>> {
  return call("/api/management/economics");
}

export async function updateRoutingPolicy(payload: {
  sovereignty_mode: "standard" | "zero_retention" | "local_only" | string;
  daily_budget_usd?: number;
  default_tier?: string;
}): Promise<Res<{ ok?: boolean; policy: Record<string, unknown> }>> {
  return call("/api/management/routing-policy", { method: "POST", body: payload });
}

export type ReadinessDimension = {
  key: string;
  label: string;
  score: number;
  note?: string;
};

export type TeamChampion = {
  id: string;
  name: string;
  role?: string;
  focus_area?: string;
  impact_note?: string;
  created_ms?: number;
};

export type ManagementReadinessPayload = {
  ok?: boolean;
  overall_score: number;
  dimensions: ReadinessDimension[];
  champions: TeamChampion[];
};

export async function getManagementReadiness(): Promise<Res<ManagementReadinessPayload>> {
  const r = await call<Partial<ManagementReadinessPayload>>("/api/management/readiness");
  if (!r.ok) return r;
  return {
    ok: true,
    data: {
      ok: r.data.ok,
      overall_score: Number(r.data.overall_score ?? 0),
      dimensions: Array.isArray(r.data.dimensions) ? r.data.dimensions : [],
      champions: Array.isArray(r.data.champions) ? r.data.champions : [],
    },
  };
}

export async function saveChampion(payload: {
  name: string;
  role?: string;
  focus_area?: string;
  impact_note?: string;
}): Promise<Res<{ ok?: boolean; champion: TeamChampion }>> {
  return call("/api/management/champions", { method: "POST", body: payload });
}

export type BlindEvalCandidate = {
  label: string;
  output_preview: string;
  score?: number;
  latency_ms?: number;
  cost_usd?: number;
  revealed_model?: string;
};

export type ManagementEvalRecord = {
  id: string;
  title: string;
  task_prompt: string;
  status: "draft" | "running" | "blind_ready" | "revealed" | string;
  candidates: BlindEvalCandidate[];
  winner_label?: string | null;
  revealed_winner_model?: string | null;
  created_ms?: number;
};

export async function getManagementEvals(): Promise<
  Res<{ ok?: boolean; evals: ManagementEvalRecord[] }>
> {
  const r = await call<{ ok?: boolean; evals?: ManagementEvalRecord[] }>("/api/management/evals");
  if (!r.ok) return r;
  return { ok: true, data: { ok: r.data.ok, evals: Array.isArray(r.data.evals) ? r.data.evals : [] } };
}

export async function createManagementEval(payload: {
  title: string;
  task_prompt: string;
  candidates?: string[];
}): Promise<Res<{ ok?: boolean; eval: ManagementEvalRecord }>> {
  return call("/api/management/evals", { method: "POST", body: payload });
}

export async function runManagementEval(
  id: string
): Promise<Res<{ ok?: boolean; eval: ManagementEvalRecord }>> {
  return call(`/api/management/evals/${encodeURIComponent(id)}/run`, {
    method: "POST",
    body: {},
  });
}

export async function revealManagementEval(
  id: string,
  winnerLabel?: string
): Promise<Res<{ ok?: boolean; eval: ManagementEvalRecord }>> {
  return call(`/api/management/evals/${encodeURIComponent(id)}/reveal`, {
    method: "POST",
    body: winnerLabel ? { winner_label: winnerLabel } : {},
  });
}

// ---------------------------------------------------------------------------
// Connections (the baseline apps) and the shared library
// ---------------------------------------------------------------------------

export type ConnectionTool = { name: string; label: string; write: boolean; needs_approval: boolean };

export type Connection = {
  id: string;
  name: string;
  blurb: string;
  auth: string;
  provider: "google" | "microsoft" | null;
  risk: "low" | "medium" | "high";
  risk_note: string;
  proof: "built" | "not_yet_proven";
  proof_note: string;
  access: "read_only" | "read_write";
  tools: ConnectionTool[];
  status: "connected" | "needs_setup" | "not_available";
  configured: boolean;
  connected: boolean;
  account: string | null;
  scopes: string | null;
  tenant: string | null;
  client_id: string | null;
  has_client_secret: boolean;
  setup: string[];
};

export type ConnectionsPayload = { connections: Connection[]; can_manage: boolean; redirect_uri: string | null };

export function listConnections() {
  return call<ConnectionsPayload>("/api/connections");
}

export function setConnectionAccess(id: string, access: Connection["access"]) {
  return call<{ ok: boolean }>("/api/connections/access", { method: "POST", body: { id, access } });
}

export type CatalogUpdate = { id: string; name: string; kind: "new" | "changed"; changes: string[]; refused: string | null };

export function listCatalogUpdates() {
  return call<{ updates: CatalogUpdate[]; can_roll_back: boolean }>("/api/plugins/registry/updates");
}

export function approveCatalogUpdates() {
  return call<{ applied: number }>("/api/plugins/registry/updates/approve", { method: "POST", body: {} });
}

export function rollBackCatalogUpdates() {
  return call<{ rolled_back: boolean }>("/api/plugins/registry/updates/rollback", { method: "POST", body: {} });
}

export type WatchStatus = "ok" | "warn" | "bad" | "na";
export type BoxWatch = {
  status: WatchStatus;
  checked_ms: number;
  checks: { id: string; title: string; status: WatchStatus; big: string; detail: string }[];
  it_desk: { area: string; status: "covered" | "partly" | "not_covered"; detail: string }[];
};

export async function getBoxWatch(): Promise<Res<BoxWatch>> {
  return call("/api/management/watch");
}

/** An admin says the recovery code is written down; answers with the refreshed box health. */
export async function confirmRecoverySaved(): Promise<Res<BoxWatch>> {
  return call("/api/management/watch/recovery-saved", { method: "POST", body: {} });
}

/** An admin says the AI provider's no-training setting is on; answers with the refreshed box health. */
export async function confirmProviderNoTraining(): Promise<Res<BoxWatch>> {
  return call("/api/management/watch/provider-confirmed", { method: "POST", body: {} });
}

export type DeskInbox = { enabled: boolean; checked_ms: number | null };

export function getDeskInbox() {
  return call<DeskInbox>("/api/desk/inbox");
}

export function setDeskInbox(enabled: boolean) {
  return call<DeskInbox>("/api/desk/inbox", { method: "POST", body: { enabled } });
}

export type ImproveProposal = { id: string; title: string; kind: string; target: string; status: string; why: string; result?: { before?: { holdout?: number }; after?: { holdout?: number }; reason?: string } };
export type ImproveOverview = { proposals: ImproveProposal[]; report: { text: string; waiting: number; paused: boolean; auto_propose: boolean } };
export const setAutoPropose = (on: boolean) => call<{ auto_propose: boolean }>("/api/improve/auto", { method: "POST", body: { on } });

export function getImprove() {
  return call<ImproveOverview>("/api/improve");
}

export function actOnProposal(id: string, action: "approve" | "deny" | "undo") {
  return call<ImproveProposal>(`/api/improve/${encodeURIComponent(id)}/${action}`, { method: "POST", body: { reason: "from the Company page" } });
}

export type LibraryCare = { changes: { ts: number; what: string; id: string; name: string; why: string }[]; resting: { id: string }[]; shared: { id: string }[] };
export const getLibraryCare = () => call<LibraryCare>("/api/improve/library");
export const restoreLibraryItem = (id: string) => call<LibraryCare>("/api/improve/library/restore", { method: "POST", body: { id } });

export const twoStepStatus = () => call<{ enabled: boolean }>("/api/auth/two-step");
export const twoStepBegin = () => call<{ secret: string; otpauth: string }>("/api/auth/two-step/begin", { method: "POST", body: {} });
export const twoStepConfirm = (code: string) => call<{ enabled: boolean }>("/api/auth/two-step/confirm", { method: "POST", body: { code } });
export const twoStepDisable = (code: string) => call<{ enabled: boolean }>("/api/auth/two-step/disable", { method: "POST", body: { code } });
