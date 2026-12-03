// Recurring Routines MorphingDialog (v0.7.0, always mounted OUTSIDE Vaul Drawer):
// - Scheduler status pill (active tick cadence / paused / on-demand) + active/paused counts
// - Pause / Resume toggle (PATCH /api/routines/:id)
// - Live Next run countdown badge ticked every 15s
// - Expandable Run History (GET /api/routines/:id/history) with linked SHA-256 receipts & threads
// - Create new recurring routine (POST /api/routines) with scheduler cadence presets
// - Run Now (POST /api/routines/:id/run) & Delete routine (DELETE /api/routines/:id)
import { useCallback, useEffect, useRef, useState } from "react";
import {
  Activity,
  CalendarClock,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clock,
  Download,
  Eye,
  FileDown,
  History,
  Pause,
  PauseCircle,
  Play,
  Plus,
  ShieldCheck,
  Trash2,
  Upload,
  XCircle,
} from "lucide-react";
import { toast } from "sonner";
import { PanelModal, usePanelModalClose } from "@/shell/PanelModal";
import { IllosNoAssistants } from "@/components/illos/no-assistants";
import { PipelineBuilder, makeDefaultStep, validatePipelineSteps } from "@/shell/PipelineBuilder";
import { PipelineRunStrip } from "@/shell/CheckpointCard";
import { StarterPlaybooksBar } from "@/shell/StarterPlaybooksBar";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { Badge } from "@/components/ui/badge";
import { Pill } from "@/components/kibo-ui/pill";
import {
  estimateNextRunMs,
  formatCountdown,
  hasV050Api,
  hasV070Api,
  isDeterministicRoutine,
  resolveTzOffsetMins,
  validateRoutineSchedule,
  validateRoutineTimezone,
  type PipelineResumePayload,
  type PipelineRun,
  type PipelineStepSpec,
  type PlaybookPreviewResult,
  type Routine,
  type RoutineRunRecord,
  type SchedulerStatus,
  type StarterLaunchResult,
  type StarterPlaybook,
  type Status,
  type WorkspaceFile,
} from "@/lib/api";
import { exportPlaybookDownload, exportReceiptDownload, MAX_PLAYBOOK_PACK_BYTES } from "@/lib/receiptExport";
import type { SkillMeta } from "@/lib/skillsCatalog";
import { cn } from "@/lib/utils";
import { relTime } from "@/lib/words";

const SCHEDULES = [
  "every 15m",
  "hourly",
  "daily 09:00",
  "weekly mon",
  "every 30m",
];

const CRON_PRESETS = [
  { expr: "0 9 * * 1-5", label: "Weekdays 09:00" },
  { expr: "*/15 * * * *", label: "Every 15m cron" },
  { expr: "0 8 1 * *", label: "Monthly 1st" },
];

const COMMON_TIMEZONES = [
  "UTC",
  "America/New_York",
  "America/Chicago",
  "America/Denver",
  "America/Los_Angeles",
  "Europe/London",
  "Europe/Berlin",
  "Asia/Tokyo",
  "Asia/Singapore",
  "Australia/Sydney",
];

function defaultLocalTz(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  } catch {
    return "UTC";
  }
}

function formatUtcOffset(offsetMins?: number | null): string {
  if (typeof offsetMins !== "number" || !Number.isFinite(offsetMins)) return "";
  if (offsetMins === 0) return "UTC";
  const sign = offsetMins < 0 ? "-" : "+";
  const abs = Math.abs(Math.round(offsetMins));
  const hh = String(Math.floor(abs / 60)).padStart(2, "0");
  const mm = String(abs % 60).padStart(2, "0");
  return `UTC${sign}${hh}:${mm}`;
}

function fmtDuration(startMs: number, endMs?: number | null): string {
  if (!endMs || endMs < startMs) return "";
  const ms = endMs - startMs;
  if (ms < 1000) return `${ms}ms`;
  return `${(ms / 1000).toFixed(1)}s`;
}

function RoutinesBody({
  routines,
  skills,
  status,
  scheduler,
  historyRev,
  personName,
  presetSchedule,
  presetNonce,
  onRefresh,
  onCreate,
  onToggleEnabled,
  onLoadHistory,
  onDelete,
  onRunNow,
  onOpenThread,
  onImportPlaybook,
  onPreviewPlaybook,
  onCatchupRoutine,
  onCatchupAll,
  starterPlaybooks = [],
  onLaunchStarter,
  workspaceFiles = [],
  pipelineRuns = [],
  onResumePipeline,
  onRetryPipeline,
  onCancelPipeline,
  onOpenFile,
  loading = false,
  loadError = "",
  createError = "",
}: {
  routines: Routine[];
  skills: SkillMeta[];
  status: Status | null | "error";
  scheduler: SchedulerStatus | null;
  historyRev: number;
  personName: string;
  presetSchedule?: string | null;
  presetNonce?: number;
  onRefresh: () => void;
  onCreate: (input: {
    name: string;
    schedule: string;
    prompt: string;
    tz?: string;
    tz_offset_mins?: number | null;
    skill_id?: string;
    steps?: string[];
    steps_v2?: PipelineStepSpec[];
    expected_inputs?: string[];
    pack_deliverables?: boolean;
  }) => Promise<boolean>;
  onToggleEnabled: (id: string, enabled: boolean) => Promise<boolean>;
  onLoadHistory: (id: string) => Promise<RoutineRunRecord[]>;
  onDelete: (id: string) => Promise<void>;
  onRunNow: (routine: Routine) => Promise<void>;
  onOpenThread?: (threadId: string) => void;
  onImportPlaybook?: (rawText: string) => Promise<{ ok: boolean; sha256?: string; error?: string }>;
  onPreviewPlaybook?: (routine: Routine) => Promise<PlaybookPreviewResult | null>;
  onCatchupRoutine?: (routine: Routine) => Promise<boolean>;
  onCatchupAll?: () => Promise<boolean>;
  starterPlaybooks?: StarterPlaybook[];
  onLaunchStarter?: (starterId: string, runNow?: boolean) => Promise<StarterLaunchResult | null>;
  workspaceFiles?: WorkspaceFile[];
  pipelineRuns?: PipelineRun[];
  onResumePipeline?: (runId: string, payload: PipelineResumePayload) => Promise<void>;
  onRetryPipeline?: (runId: string) => Promise<void>;
  onCancelPipeline?: (runId: string) => Promise<void>;
  onOpenFile?: (path: string) => void;
  loading?: boolean;
  loadError?: string;
  createError?: string;
}) {
  const { isOpen, setIsOpen } = usePanelModalClose();
  const importInputRef = useRef<HTMLInputElement | null>(null);
  const [importing, setImporting] = useState(false);
  const [catchingId, setCatchingId] = useState<string | null>(null);
  const [catchingAll, setCatchingAll] = useState(false);
  const [previewById, setPreviewById] = useState<Record<string, PlaybookPreviewResult>>({});
  const [previewErrById, setPreviewErrById] = useState<Record<string, string>>({});
  const [previewOpenId, setPreviewOpenId] = useState<string | null>(null);
  const [previewLoadingId, setPreviewLoadingId] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [name, setName] = useState("");
  const [schedule, setSchedule] = useState(SCHEDULES[2]);
  const [tz, setTz] = useState(() => defaultLocalTz());
  const [skillId, setSkillId] = useState("");
  const [prompt, setPrompt] = useState("");
  const [extraSteps, setExtraSteps] = useState<string[]>([]);
  const [stepsV2, setStepsV2] = useState<PipelineStepSpec[]>([]);
  const [builderOpen, setBuilderOpen] = useState(false);
  const [packDeliverables, setPackDeliverables] = useState(false);
  const [saving, setSaving] = useState(false);
  const [runningId, setRunningId] = useState<string | null>(null);
  const [togglingId, setTogglingId] = useState<string | null>(null);
  const [expandedHistory, setExpandedHistory] = useState<Record<string, boolean>>({});
  const [historyByRoutine, setHistoryByRoutine] = useState<Record<string, RoutineRunRecord[]>>({});
  const [historyLoading, setHistoryLoading] = useState<Record<string, boolean>>({});
  const [historyErrByRoutine, setHistoryErrByRoutine] = useState<Record<string, string>>({});
  const [nowMs, setNowMs] = useState(() => Date.now());
  const [err, setErr] = useState("");

  useEffect(() => {
    if (presetNonce && presetSchedule) {
      setSchedule(presetSchedule);
      setAdding(true);
    }
  }, [presetSchedule, presetNonce]);

  useEffect(() => {
    if (!isOpen) return;
    onRefresh();
    setNowMs(Date.now());
    const timer = window.setInterval(() => setNowMs(Date.now()), 15_000);
    return () => window.clearInterval(timer);
  }, [isOpen, onRefresh]);

  const refreshExpandedHistory = useCallback(
    async (id: string) => {
      setHistoryLoading((prev) => ({ ...prev, [id]: true }));
      setHistoryErrByRoutine((prev) => ({ ...prev, [id]: "" }));
      try {
        const runs = await onLoadHistory(id);
        setHistoryByRoutine((prev) => ({ ...prev, [id]: runs }));
      } catch (e) {
        setHistoryErrByRoutine((prev) => ({
          ...prev,
          [id]: e instanceof Error && e.message ? e.message : "Could not load run history.",
        }));
      } finally {
        setHistoryLoading((prev) => ({ ...prev, [id]: false }));
      }
    },
    [onLoadHistory]
  );

  // Refresh any open routine history drawers when a background routine fires.
  useEffect(() => {
    if (!isOpen) return;
    for (const [id, open] of Object.entries(expandedHistory)) {
      if (open) void refreshExpandedHistory(id);
    }
  }, [historyRev, isOpen]); // eslint-disable-line react-hooks/exhaustive-deps

  const toggleHistory = (rt: Routine) => {
    const next = !expandedHistory[rt.id];
    setExpandedHistory((prev) => ({ ...prev, [rt.id]: next }));
    if (next) void refreshExpandedHistory(rt.id);
  };

  const handleSkillPick = (id: string) => {
    setSkillId(id);
    const found = skills.find((s) => s.id === id);
    if (found && !prompt.trim()) {
      setPrompt(found.sample_prompt);
      if (!name.trim()) setName(`${found.title} routine`);
    }
  };

  const applyPlaybookPreset = (preset: "close" | "contract" | "pipeline_checkpoint") => {
    setAdding(true);
    setErr("");
    if (preset === "pipeline_checkpoint") {
      setName("Expense Clean + Human Review");
      setSchedule("manual");
      setSkillId("clean_dataset");
      setPrompt("Clean workspace CSV, pause for human review, then export deliverables.");
      setExtraSteps([]);
      setBuilderOpen(true);
      setStepsV2([
        {
          id: "clean",
          label: "Clean expense CSV",
          kind: "skill",
          skill_id: "clean_dataset",
          args: { input_file: "{{inputs.file}}" },
          when: "always",
        },
        {
          id: "review",
          label: "Review cleaned file",
          kind: "checkpoint",
          checkpoint: {
            prompt: "Review anomalies and cleaned rows before generating final brief.",
            input_mode: "choice",
            choices: ["Proceed as-is", "Exclude flagged rows", "Abort"],
            inspect_files: ["{{steps.clean.files[0]}}"],
          },
          when: "always",
        },
        {
          id: "brief",
          label: "Draft executive brief",
          kind: "skill",
          skill_id: "draft_brief",
          args: {
            input_file: "{{steps.clean.files[0]}}",
            note: "{{steps.review.human_answer}}",
          },
          when: "on_previous_ok",
        },
      ]);
      setPackDeliverables(true);
      return;
    }
    setBuilderOpen(false);
    setStepsV2([]);
    if (preset === "close") {
      setName("Month-End Close Playbook");
      setSchedule("weekly mon");
      setSkillId("reconcile_ledger");
      setPrompt("Clean and normalize workspace expense sheets with clean_dataset");
      setExtraSteps([
        "Reconcile expenses and flag duplicates with reconcile_ledger",
        "Draft an executive financial brief and export Word (.docx)",
      ]);
      setPackDeliverables(true);
    } else {
      setName("Vendor Contract Audit Playbook");
      setSchedule("daily 09:00");
      setSkillId("audit_contract");
      setPrompt("Audit workspace contract documents with audit_contract for risks and missing clauses");
      setExtraSteps([
        "Summarize contract findings and action owners into a Word (.docx) review memo",
      ]);
      setPackDeliverables(true);
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const typedSteps = stepsV2.filter((s) => s.id.trim() || s.label.trim());
    const derivedPrompt =
      prompt.trim() ||
      (typedSteps.length > 0
        ? typedSteps.map((s) => s.label || s.prompt || s.checkpoint?.prompt || s.skill_id || s.kind).join(" -> ")
        : "");
    if (!name.trim() || !derivedPrompt) {
      setErr("Enter both a routine name and the task prompt or pipeline steps your agent should run.");
      return;
    }
    const cleanSchedule = schedule.trim() || SCHEDULES[2];
    const schedCheck = validateRoutineSchedule(cleanSchedule);
    if (!schedCheck.valid) {
      setErr(schedCheck.error || "Invalid schedule or 5-field cron expression.");
      return;
    }
    const tzCheck = validateRoutineTimezone(tz);
    if (!tzCheck.valid) {
      setErr(tzCheck.error || "Select a valid timezone.");
      return;
    }
    if (typedSteps.length > 0) {
      const check = validatePipelineSteps(typedSteps);
      if (!check.valid) {
        const firstStepErr = Object.entries(check.errorsByStep)
          .sort((a, b) => Number(a[0]) - Number(b[0]))
          .map(([idx, msgs]) => `Step ${Number(idx) + 1}: ${msgs[0]}`)[0];
        setErr(firstStepErr || check.globalErrors[0] || "Fix invalid pipeline step fields before saving.");
        return;
      }
    }
    const cleanChain =
      typedSteps.length > 0
        ? typedSteps.map((s) => s.label || s.prompt || s.checkpoint?.prompt || s.skill_id || s.kind)
        : [derivedPrompt, ...extraSteps.map((s) => s.trim()).filter(Boolean)];
    setSaving(true);
    setErr("");
    const tzOffsetMins = resolveTzOffsetMins(tz);
    const ok = await onCreate({
      name: name.trim(),
      schedule: cleanSchedule,
      prompt: derivedPrompt,
      tz,
      tz_offset_mins: tzOffsetMins,
      skill_id: skillId || (typedSteps[0]?.kind === "skill" ? typedSteps[0].skill_id : undefined),
      steps: cleanChain.length > 1 ? cleanChain : undefined,
      steps_v2: typedSteps.length > 0 ? typedSteps : undefined,
      pack_deliverables: packDeliverables || undefined,
    });
    setSaving(false);
    if (!ok) {
      setErr(createError || "Could not save routine. Check the fields and try again.");
      return;
    }
    setName("");
    setPrompt("");
    setExtraSteps([]);
    setStepsV2([]);
    setBuilderOpen(false);
    setPackDeliverables(false);
    setSkillId("");
    setSchedule(SCHEDULES[2]);
    setAdding(false);
  };

  const handleExportRunReceipt = async (rt: Routine, run: RoutineRunRecord) => {
    const useServer = hasV050Api(status, "receipts_export") && Boolean(run.receipt_id);
    const res = await exportReceiptDownload(
      {
        id: run.receipt_id || run.run_id,
        task: `Routine: ${rt.name}`,
        person: personName || "Active employee",
        status: run.status || "finished",
        summary: run.summary || `Scheduled execution of "${rt.name}" (${rt.schedule}).`,
        ts: run.finished_ms || run.started_ms,
        files: [],
      },
      "md",
      useServer
    );
    toast.success(`Exported ${res.filename} (sha256: ${res.sha256.slice(0, 12)}…)`);
  };

  const handleExportPlaybook = async (rt: Routine) => {
    const useServer = hasV050Api(status, "routines");
    const res = await exportPlaybookDownload(rt, useServer);
    toast.success(`Exported ${res.filename} (sha256: ${res.sha256.slice(0, 12)}…)`);
  };

  const handleImportFile = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file || !onImportPlaybook) return;
    if (file.size > MAX_PLAYBOOK_PACK_BYTES) {
      toast.error(`Playbook pack exceeds the 256 KB limit (${file.size} bytes).`);
      return;
    }
    setImporting(true);
    try {
      const rawText = await file.text();
      await onImportPlaybook(rawText);
    } finally {
      setImporting(false);
    }
  };

  const loadPreviewForRoutine = async (rt: Routine) => {
    if (!onPreviewPlaybook) return;
    setPreviewLoadingId(rt.id);
    setPreviewErrById((prev) => ({ ...prev, [rt.id]: "" }));
    try {
      const res = await onPreviewPlaybook(rt);
      if (res) {
        setPreviewById((prev) => ({ ...prev, [rt.id]: res }));
      } else {
        setPreviewErrById((prev) => ({
          ...prev,
          [rt.id]: "Could not generate playbook preview. Try again.",
        }));
      }
    } catch (e) {
      setPreviewErrById((prev) => ({
        ...prev,
        [rt.id]: e instanceof Error && e.message ? e.message : "Could not generate playbook preview. Try again.",
      }));
    } finally {
      setPreviewLoadingId(null);
    }
  };

  const handleTogglePreview = async (rt: Routine) => {
    if (previewOpenId === rt.id) {
      setPreviewOpenId(null);
      return;
    }
    setPreviewOpenId(rt.id);
    await loadPreviewForRoutine(rt);
  };

  const activeCount = routines.filter((r) => r.enabled).length;
  const pausedCount = routines.length - activeCount;
  const hasV070 = hasV070Api(status);
  const statusSchedDisabled =
    status && status !== "error" && (status.scheduler_enabled === false || status.capabilities?.scheduler === false);
  const schedulerPausedByEnv = Boolean(scheduler?.disabled_by_env) || scheduler?.enabled === false || Boolean(statusSchedDisabled);
  const schedulerActive = hasV070 && !schedulerPausedByEnv && scheduler?.running !== false;
  const tickSecs = scheduler?.tick_secs ?? 15;
  const missedTotal = routines.reduce((acc, r) => acc + (r.missed_windows ?? 0), 0) || (scheduler?.missed_windows_total ?? 0);

  return (
    <div id="routines-panel" className="flex flex-col gap-4 pt-1">
      <div className="flex flex-wrap items-center justify-between gap-2 rounded-card border border-hairline bg-board/40 px-3 py-2.5">
        <div className="flex flex-wrap items-center gap-2">
          <Pill
            id="scheduler-status-pill"
            variant="secondary"
            className={cn(
              "px-2.5 py-0.5 text-xs font-medium",
              schedulerActive
                ? "bg-pill-active-bg text-pill-active-fg"
                : schedulerPausedByEnv
                  ? "bg-pill-warn-bg text-pill-warn-fg"
                  : "bg-track text-ink-2"
            )}
          >
            {schedulerActive ? (
              <Activity className="size-3.5 shrink-0" strokeWidth={1.75} aria-hidden />
            ) : schedulerPausedByEnv ? (
              <PauseCircle className="size-3.5 shrink-0" strokeWidth={1.75} aria-hidden />
            ) : (
              <Clock className="size-3.5 shrink-0" strokeWidth={1.75} aria-hidden />
            )}
            <span>
              {schedulerActive
                ? `Scheduler active (${tickSecs}s tick)`
                : schedulerPausedByEnv
                  ? "Scheduler paused"
                  : "On-demand routines"}
            </span>
          </Pill>
          <span className="mono text-xs text-ink-2">
            {activeCount} active{pausedCount > 0 ? `, ${pausedCount} paused` : ""}
          </span>
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          {missedTotal > 0 && onCatchupAll && (
            <Button
              id="scheduler-catchup-all-btn"
              type="button"
              size="sm"
              variant="outline"
              className="max-md:min-h-11"
              disabled={catchingAll}
              onClick={async () => {
                setCatchingAll(true);
                try {
                  await onCatchupAll();
                } finally {
                  setCatchingAll(false);
                }
              }}
            >
              <Play className="size-3.5" strokeWidth={1.5} aria-hidden />
              {catchingAll ? "Catching up…" : `Catch up (${missedTotal})`}
            </Button>
          )}
          {onImportPlaybook && (
            <>
              <input
                ref={importInputRef}
                id="playbook-import-input"
                type="file"
                aria-label="Import playbook pack JSON"
                accept=".json,.ergon-playbook.json,application/json"
                className="sr-only"
                onChange={handleImportFile}
              />
              <Button
                id="playbook-import-btn"
                type="button"
                size="sm"
                variant="outline"
                className="max-md:min-h-11"
                disabled={importing}
                onClick={() => importInputRef.current?.click()}
              >
                <Upload className="size-3.5" strokeWidth={1.5} aria-hidden />
                {importing ? "Importing…" : "Import playbook"}
              </Button>
            </>
          )}
          <Button
            type="button"
            size="sm"
            variant={adding ? "outline" : "default"}
            className="max-md:min-h-11"
            onClick={() => {
              setAdding((v) => !v);
              setErr("");
            }}
          >
            <Plus className="size-3.5" strokeWidth={1.5} aria-hidden />
            {adding ? "Cancel" : "New routine"}
          </Button>
        </div>
      </div>

      {loadError && (
        <div
          id="routines-load-error"
          role="alert"
          className="flex flex-wrap items-center justify-between gap-2 rounded-sm border border-hairline bg-status-stopped-bg px-3 py-2 text-xs text-status-stopped-fg"
        >
          <span className="min-w-0 [overflow-wrap:anywhere]">{loadError}</span>
          <Button
            type="button"
            size="xs"
            variant="outline"
            data-action="retry-routines-load"
            className="max-md:min-h-11 bg-surface text-ink"
            onClick={onRefresh}
          >
            Retry
          </Button>
        </div>
      )}

      {adding && (
        <form
          id="routine-create-form"
          onSubmit={handleSubmit}
          className="flex min-w-0 flex-col gap-3 rounded-card border border-hairline bg-board/50 p-3.5"
        >
          <div className="flex min-w-0 flex-col gap-1">
            <label htmlFor="routine-name" className="text-xs font-medium text-ink">
              Routine name
            </label>
            <Input
              id="routine-name"
              value={name}
              onChange={(e) => {
                setName(e.target.value);
                if (err) setErr("");
              }}
              placeholder="e.g. Morning expense reconciliation"
              autoComplete="off"
              maxLength={96}
              className="w-full min-w-0"
            />
          </div>

          <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-3">
            <div className="flex min-w-0 flex-col gap-1">
              <label htmlFor="routine-schedule" className="text-xs font-medium text-ink">
                Cadence or 5-field cron
              </label>
              <Input
                id="routine-schedule"
                value={schedule}
                onChange={(e) => {
                  setSchedule(e.target.value);
                  if (err) setErr("");
                }}
                placeholder="daily 09:00 or 0 9 * * 1-5"
                autoComplete="off"
                className="w-full min-w-0"
              />
            </div>

            <div className="flex min-w-0 flex-col gap-1">
              <label htmlFor="routine-timezone" className="text-xs font-medium text-ink">
                Timezone
              </label>
              <select
                id="routine-timezone"
                value={tz}
                onChange={(e) => {
                  setTz(e.target.value);
                  if (err) setErr("");
                }}
                className="focus-ring h-9 min-h-11 w-full min-w-0 rounded-sm border border-input bg-surface px-2.5 text-sm text-ink focus:outline-none focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring md:min-h-9"
              >
                {!COMMON_TIMEZONES.includes(tz) && (
                  <option value={tz}>{tz}</option>
                )}
                {COMMON_TIMEZONES.map((zone) => (
                  <option key={zone} value={zone}>
                    {zone}
                  </option>
                ))}
              </select>
            </div>

            <div className="flex min-w-0 flex-col gap-1">
              <label htmlFor="routine-skill" className="text-xs font-medium text-ink">
                Built-in workflow (optional)
              </label>
              <select
                id="routine-skill"
                value={skillId}
                onChange={(e) => handleSkillPick(e.target.value)}
                className="focus-ring h-9 min-h-11 w-full min-w-0 rounded-sm border border-input bg-surface px-2.5 text-sm text-ink focus:outline-none focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring md:min-h-9"
              >
                <option value="">Auto-select from prompt</option>
                {skills.map((sk) => (
                  <option key={sk.id} value={sk.id}>
                    {sk.title} ({sk.filename})
                  </option>
                ))}
              </select>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-1.5">
            {SCHEDULES.map((preset) => (
              <Button
                key={preset}
                type="button"
                size="xs"
                variant={schedule === preset ? "default" : "outline"}
                className="max-md:min-h-11 text-xs"
                onClick={() => setSchedule(preset)}
              >
                {preset}
              </Button>
            ))}
            {CRON_PRESETS.map((cp) => (
              <Button
                key={cp.expr}
                type="button"
                size="xs"
                variant={schedule === cp.expr ? "default" : "outline"}
                data-cron-preset={cp.expr}
                className="max-md:min-h-11 text-xs"
                onClick={() => setSchedule(cp.expr)}
              >
                {cp.label}
              </Button>
            ))}
          </div>

          {(() => {
            const trimmed = schedule.trim();
            if (!trimmed) return null;
            const schedCheck = validateRoutineSchedule(trimmed);
            if (!schedCheck.valid) {
              return (
                <p data-cron-validation="invalid" className="text-xs text-status-stopped-fg [overflow-wrap:anywhere]">
                  {schedCheck.error}
                </p>
              );
            }
            const tzCheck = validateRoutineTimezone(tz);
            if (!tzCheck.valid) {
              return (
                <p data-cron-validation="invalid" className="text-xs text-status-stopped-fg [overflow-wrap:anywhere]">
                  {tzCheck.error}
                </p>
              );
            }
            const previewMs = estimateNextRunMs(trimmed, nowMs, null, resolveTzOffsetMins(tz), tz);
            if (!previewMs) return null;
            return (
              <p data-cron-validation="valid" className="mono text-xs text-ink-2 [overflow-wrap:anywhere]">
                Next match ({tz}): {formatCountdown(previewMs, nowMs)}
              </p>
            );
          })()}

          <div className="flex flex-col gap-1.5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-xs font-medium text-ink-2">Playbook templates</span>
              <div className="flex flex-wrap gap-1.5">
                <Button
                  type="button"
                  size="xs"
                  variant="outline"
                  onClick={() => applyPlaybookPreset("close")}
                >
                  Month-End Close (3 steps)
                </Button>
                <Button
                  type="button"
                  size="xs"
                  variant="outline"
                  onClick={() => applyPlaybookPreset("contract")}
                >
                  Contract Audit + Pack (2 steps)
                </Button>
                <Button
                  type="button"
                  size="xs"
                  variant="outline"
                  onClick={() => applyPlaybookPreset("pipeline_checkpoint")}
                >
                  Pipeline + Checkpoint (3 steps)
                </Button>
              </div>
            </div>

            <div className="flex flex-wrap items-center justify-between gap-2 rounded-sm border border-hairline bg-surface px-2.5 py-2">
              <div className="flex flex-col">
                <span className="text-xs font-medium text-ink">Typed pipeline composer</span>
                <span className="text-xs text-ink-2">
                  Chain deterministic skills, AI agent steps, human checkpoints, and deliverable exports.
                </span>
              </div>
              <Button
                type="button"
                size="xs"
                variant={builderOpen ? "default" : "outline"}
                data-toggle-pipeline-builder
                className="max-md:min-h-11"
                onClick={() => {
                  const next = !builderOpen;
                  setBuilderOpen(next);
                  if (next && stepsV2.length === 0) {
                    setStepsV2([makeDefaultStep("skill", 0)]);
                  }
                }}
              >
                {builderOpen ? `Hide builder (${stepsV2.length})` : `Build typed pipeline (${stepsV2.length})`}
              </Button>
            </div>

            {builderOpen && (
              <PipelineBuilder
                steps={stepsV2}
                onChange={(next) => {
                  setStepsV2(next);
                  if (err) setErr("");
                }}
                skills={skills}
                workspaceFiles={workspaceFiles}
                routines={routines}
              />
            )}

            <label htmlFor="routine-prompt" className="text-xs font-medium text-ink">
              {extraSteps.length > 0 ? "Step 1 prompt" : "Task prompt"}
            </label>
            <Textarea
              id="routine-prompt"
              rows={3}
              value={prompt}
              onChange={(e) => {
                setPrompt(e.target.value);
                if (err) setErr("");
              }}
              placeholder="Describe what your agent should finish each time this routine runs…"
              className="w-full min-w-0"
            />
            {extraSteps.map((stepVal, sIdx) => (
              <div key={sIdx} className="flex items-start gap-2 pt-1">
                <span className="mono mt-2 shrink-0 text-xs text-ink-2">Step {sIdx + 2}</span>
                <Input
                  value={stepVal}
                  aria-label={`Playbook step ${sIdx + 2}`}
                  placeholder="Next chained step prompt…"
                  onChange={(e) =>
                    setExtraSteps((prev) => prev.map((v, i) => (i === sIdx ? e.target.value : v)))
                  }
                />
                <Button
                  type="button"
                  size="xs"
                  variant="ghost"
                  aria-label={`Remove step ${sIdx + 2}`}
                  onClick={() => setExtraSteps((prev) => prev.filter((_, i) => i !== sIdx))}
                >
                  Remove
                </Button>
              </div>
            ))}
            <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
              {extraSteps.length < 5 && (
                <Button
                  type="button"
                  size="xs"
                  variant="outline"
                  onClick={() => setExtraSteps((prev) => [...prev, ""])}
                >
                  <Plus className="size-3" strokeWidth={1.5} aria-hidden />
                  Chain step
                </Button>
              )}
              <label className="inline-flex cursor-pointer items-center gap-1.5 text-xs text-ink-2">
                <input
                  type="checkbox"
                  checked={packDeliverables}
                  onChange={(e) => setPackDeliverables(e.target.checked)}
                />
                Auto-bundle Deliverable Pack (.md)
              </label>
            </div>
          </div>

          {err && (
            <p role="alert" className="rounded-sm border border-hairline bg-status-stopped-bg px-2.5 py-1.5 text-xs text-status-stopped-fg [overflow-wrap:anywhere]">
              {err}
            </p>
          )}

          <div className="sticky bottom-0 z-10 -mx-3.5 -mb-3.5 mt-1 flex flex-wrap items-center justify-end gap-2 rounded-b-sm border-t border-hairline bg-surface px-3.5 py-2.5">
            <Button
              type="button"
              size="sm"
              variant="ghost"
              className="max-md:min-h-11"
              onClick={() => {
                setAdding(false);
                setErr("");
              }}
            >
              Close form
            </Button>
            <Button type="submit" size="sm" className="max-md:min-h-11" disabled={saving}>
              {saving ? "Saving…" : "Save routine"}
            </Button>
          </div>
        </form>
      )}

      {onResumePipeline && onCancelPipeline && onOpenFile && pipelineRuns.length > 0 && (
        <PipelineRunStrip
          runs={pipelineRuns}
          onResume={onResumePipeline}
          onRetry={onRetryPipeline}
          onCancel={onCancelPipeline}
          onOpenFile={onOpenFile}
          showPausedCards
        />
      )}

      {onLaunchStarter && starterPlaybooks.length > 0 && (
        <StarterPlaybooksBar starters={starterPlaybooks} onLaunch={onLaunchStarter} />
      )}

      {loading && routines.length === 0 ? (
        <div className="rounded-card border border-hairline bg-board/40 p-4 text-sm text-ink-2">
          Loading recurring routines…
        </div>
      ) : routines.length === 0 ? (
        <div className="rounded-card border border-hairline bg-board/40 p-4 text-sm text-ink-2">
          No recurring routines yet. Create one above for scheduled expense audits, meeting digests, or contract checks.
        </div>
      ) : (
        <ul className="flex flex-col gap-2.5">
          {routines.map((rt) => {
            const nextMs = rt.enabled
              ? (rt.next_run_ms ??
                estimateNextRunMs(rt.schedule, rt.last_run_ts || nowMs, rt.interval_secs, rt.tz_offset_mins, rt.tz))
              : null;
            const nextLabel = rt.enabled ? `Next run ${formatCountdown(nextMs, nowMs)}` : "Paused";
            const tzLabel = rt.tz || formatUtcOffset(rt.tz_offset_mins);
            const deterministic = isDeterministicRoutine(rt);
            const histOpen = Boolean(expandedHistory[rt.id]);
            const runs = historyByRoutine[rt.id] ?? rt.recent_runs ?? [];
            const loadingRuns = Boolean(historyLoading[rt.id]);
            const historyErr = historyErrByRoutine[rt.id] ?? "";
            const previewOpen = previewOpenId === rt.id;
            const previewData = previewById[rt.id];
            const previewErr = previewErrById[rt.id] ?? "";
            const loadingPreview = previewLoadingId === rt.id;

            return (
              <li
                key={rt.id}
                data-routine-id={rt.id}
                data-routine-enabled={rt.enabled ? "true" : "false"}
                className="flex min-w-0 flex-col gap-2.5 rounded-card border border-hairline bg-surface p-3.5"
              >
                <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
                  <div className="flex min-w-0 flex-wrap items-center gap-2">
                    <CalendarClock className="size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden />
                    <span className="min-w-0 max-w-full truncate text-sm font-medium text-ink">{rt.name}</span>
                    <Pill
                      variant="secondary"
                      className={cn(
                        "px-2 py-0.5 text-xs font-medium",
                        rt.enabled ? "bg-pill-active-bg text-pill-active-fg" : "bg-track text-ink-2"
                      )}
                    >
                      {rt.enabled ? "Active" : "Paused"}
                    </Pill>
                    {rt.skill_id && (
                      <Badge variant="outline" size="sm" className="mono h-auto max-w-full whitespace-normal break-all text-left text-xs">
                        {rt.skill_id}
                      </Badge>
                    )}
                    {deterministic && (
                      <Badge
                        variant="outline"
                        size="sm"
                        data-routine-deterministic={rt.id}
                        className="text-xs text-ink-2"
                      >
                        Offline deterministic
                      </Badge>
                    )}
                    {rt.steps_v2 && rt.steps_v2.length > 0 ? (
                      <Badge variant="outline" size="sm" className="mono text-xs">
                        Pipeline ({rt.steps_v2.length} steps)
                      </Badge>
                    ) : rt.steps && rt.steps.length > 1 && (
                      <Badge variant="outline" size="sm" className="mono text-xs">
                        Playbook ({rt.steps.length} steps)
                      </Badge>
                    )}
                    {rt.last_run_verified && (
                      <Pill
                        variant="secondary"
                        data-routine-sha-badge={rt.id}
                        title={
                          rt.last_run_receipt_sha256
                            ? `Receipt sha256:${rt.last_run_receipt_sha256.slice(0, 12)}`
                            : "Last run receipt verification status"
                        }
                        className={cn(
                          "px-2 py-0.5 text-xs font-medium",
                          rt.last_run_verified === "verified"
                            ? "bg-pill-active-bg text-pill-active-fg"
                            : "bg-pill-warn-bg text-pill-warn-fg"
                        )}
                      >
                        <ShieldCheck className="size-3" strokeWidth={1.5} aria-hidden />
                        <span>{rt.last_run_verified === "verified" ? "Verified" : "Drift"}</span>
                      </Pill>
                    )}
                    {(rt.missed_windows ?? 0) > 0 && (
                      <Badge
                        variant="outline"
                        size="sm"
                        data-routine-missed={rt.id}
                        className="mono bg-pill-warn-bg text-xs text-pill-warn-fg"
                      >
                        {rt.missed_windows} missed
                      </Badge>
                    )}
                  </div>
                  <div className="flex min-w-0 max-w-full flex-wrap items-center gap-1.5">
                    <Pill variant="secondary" className="h-auto max-w-full whitespace-normal break-all border border-hairline bg-board px-2 py-0.5 text-left text-xs text-ink-2">
                      <span className="mono">{rt.schedule}</span>
                    </Pill>
                    {tzLabel && (
                      <Badge
                        variant="outline"
                        size="sm"
                        data-routine-tz={rt.id}
                        className="mono h-auto max-w-full whitespace-normal break-all text-left text-xs text-ink-2"
                      >
                        {tzLabel}
                      </Badge>
                    )}
                    <Badge
                      variant="outline"
                      size="sm"
                      data-next-run={rt.id}
                      className="mono h-auto max-w-full whitespace-normal break-all gap-1 text-left text-xs text-ink-2"
                    >
                      <Clock className="size-3 shrink-0 text-icon" strokeWidth={1.5} aria-hidden />
                      {nextLabel}
                    </Badge>
                  </div>
                </div>

                {rt.steps_v2 && rt.steps_v2.length > 0 ? (
                  <ol className="flex min-w-0 flex-col gap-1 text-xs leading-5 text-ink-2">
                    {rt.steps_v2.map((st, sIdx) => (
                      <li key={`${st.id}-${sIdx}`} className="flex min-w-0 flex-wrap items-center gap-1.5">
                        <span className="mono shrink-0 text-ink-3">{sIdx + 1}.</span>
                        <Badge variant="outline" size="sm" className="mono text-xs text-ink-2">
                          {st.kind}
                        </Badge>
                        <span className="min-w-0 text-ink [overflow-wrap:anywhere]">{st.label || st.skill_id || st.prompt || st.checkpoint?.prompt || st.id}</span>
                      </li>
                    ))}
                  </ol>
                ) : rt.steps && rt.steps.length > 1 ? (
                  <ol className="flex min-w-0 flex-col gap-1 text-xs leading-5 text-ink-2">
                    {rt.steps.map((stText, sIdx) => (
                      <li key={sIdx} className="flex min-w-0 gap-1.5">
                        <span className="mono shrink-0 text-ink-3">{sIdx + 1}.</span>
                        <span className="min-w-0 [overflow-wrap:anywhere]">{stText}</span>
                      </li>
                    ))}
                  </ol>
                ) : (
                  <p className="text-sm leading-5 text-ink-2 [overflow-wrap:anywhere]">{rt.prompt}</p>
                )}

                <div className="flex flex-wrap items-center justify-between gap-2 border-t border-hairline pt-2.5">
                  <div className="mono flex flex-wrap items-center gap-2 text-xs text-ink-2">
                    <span className="whitespace-nowrap">
                      {rt.run_count ?? 0} {(rt.run_count ?? 0) === 1 ? "run" : "runs"}
                    </span>
                    {rt.last_run_ts ? (
                      <span>Last {relTime(rt.last_run_ts)}</span>
                    ) : (
                      <span>Not run yet</span>
                    )}
                  </div>

                  <div className="flex flex-wrap items-center gap-1.5">
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      data-action="toggle-routine"
                      aria-pressed={rt.enabled}
                      aria-label={rt.enabled ? `Pause routine ${rt.name}` : `Resume routine ${rt.name}`}
                      className="max-md:min-h-11"
                      disabled={togglingId === rt.id}
                      onClick={async () => {
                        setTogglingId(rt.id);
                        await onToggleEnabled(rt.id, !rt.enabled);
                        setTogglingId(null);
                      }}
                    >
                      {rt.enabled ? (
                        <>
                          <Pause className="size-3.5" strokeWidth={1.5} aria-hidden />
                          Pause
                        </>
                      ) : (
                        <>
                          <Play className="size-3.5" strokeWidth={1.5} aria-hidden />
                          Resume
                        </>
                      )}
                    </Button>
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      data-action="routine-history"
                      aria-expanded={histOpen}
                      className="max-md:min-h-11"
                      onClick={() => toggleHistory(rt)}
                    >
                      {histOpen ? (
                        <ChevronDown className="size-3.5" strokeWidth={1.5} aria-hidden />
                      ) : (
                        <ChevronRight className="size-3.5" strokeWidth={1.5} aria-hidden />
                      )}
                      <History className="size-3.5" strokeWidth={1.5} aria-hidden />
                      Run history
                    </Button>
                    <Button
                      type="button"
                      size="sm"
                      className="max-md:min-h-11"
                      disabled={runningId === rt.id}
                      onClick={async () => {
                        setRunningId(rt.id);
                        setIsOpen(false);
                        await onRunNow(rt);
                        setRunningId(null);
                      }}
                    >
                      <Play className="size-3.5" strokeWidth={1.5} aria-hidden />
                      {runningId === rt.id ? "Running…" : "Run now"}
                    </Button>
                    {(rt.missed_windows ?? 0) > 0 && onCatchupRoutine && (
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        data-action="catchup-routine"
                        aria-label={`Catch up ${rt.name}`}
                        className="max-md:min-h-11"
                        disabled={catchingId === rt.id}
                        onClick={async () => {
                          setCatchingId(rt.id);
                          try {
                            await onCatchupRoutine(rt);
                          } finally {
                            setCatchingId(null);
                          }
                        }}
                      >
                        <Play className="size-3.5" strokeWidth={1.5} aria-hidden />
                        {catchingId === rt.id ? "Catching up…" : "Catch up"}
                      </Button>
                    )}
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      data-action="export-playbook"
                      aria-label={`Export playbook ${rt.name}`}
                      className="max-md:min-h-11"
                      onClick={() => handleExportPlaybook(rt)}
                    >
                      <Download className="size-3.5" strokeWidth={1.5} aria-hidden />
                      Export
                    </Button>
                    {onPreviewPlaybook && (
                      <Button
                        type="button"
                        size="sm"
                        variant={previewOpen ? "default" : "outline"}
                        data-action="preview-playbook"
                        aria-expanded={previewOpen}
                        aria-label={`Preview playbook ${rt.name}`}
                        className="max-md:min-h-11"
                        onClick={() => handleTogglePreview(rt)}
                      >
                        <Eye className="size-3.5" strokeWidth={1.5} aria-hidden />
                        {previewOpen ? "Hide preview" : "Preview"}
                      </Button>
                    )}
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      className="max-md:min-h-11"
                      aria-label={`Delete routine ${rt.name}`}
                      onClick={() => onDelete(rt.id)}
                    >
                      <Trash2 className="size-3.5" strokeWidth={1.5} aria-hidden />
                      Delete
                    </Button>
                  </div>
                </div>

                {previewOpen && (
                  <div
                    id="playbook-preview-drawer"
                    data-playbook-preview={rt.id}
                    className="flex flex-col gap-2.5 rounded-sm border border-hairline bg-board/40 p-3"
                  >
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="text-xs font-medium text-ink">Dry-run preview</span>
                        <Badge variant="outline" size="sm" className="mono text-xs text-ink-2">
                          Zero side effects
                        </Badge>
                      </div>
                      <Pill
                        id="playbook-rollback-badge"
                        variant="secondary"
                        className="bg-pill-active-bg px-2.5 py-0.5 text-xs font-medium text-pill-active-fg"
                      >
                        <ShieldCheck className="size-3.5" strokeWidth={1.5} aria-hidden />
                        <span>{previewData?.rollback.badge ?? "Reversible via .history/"}</span>
                      </Pill>
                    </div>

                    {loadingPreview && !previewData ? (
                      <p className="text-xs text-ink-2">Inspecting playbook steps and workspace files…</p>
                    ) : previewErr ? (
                      <div
                        role="alert"
                        data-preview-error={rt.id}
                        className="flex flex-wrap items-center justify-between gap-2 rounded-sm border border-hairline bg-status-stopped-bg px-2.5 py-2 text-xs text-status-stopped-fg"
                      >
                        <span className="min-w-0 [overflow-wrap:anywhere]">{previewErr}</span>
                        <Button
                          type="button"
                          size="xs"
                          variant="outline"
                          className="max-md:min-h-11 bg-surface text-ink"
                          onClick={() => void loadPreviewForRoutine(rt)}
                        >
                          Retry
                        </Button>
                      </div>
                    ) : previewData ? (
                      <>
                        <div className="flex flex-col gap-1.5">
                          <span className="text-xs font-medium text-ink-2">
                            Ordered steps ({previewData.step_count})
                          </span>
                          <ol className="flex flex-col gap-1.5 rounded-sm border border-hairline bg-surface p-2.5 text-xs">
                            {previewData.steps.map((st) => (
                              <li key={st.step} className="flex flex-col gap-1">
                                <div className="flex flex-wrap items-center justify-between gap-1.5">
                                  <span className="font-medium text-ink">
                                    <span className="mono mr-1.5 text-ink-3">{st.step}.</span>
                                    {st.prompt}
                                  </span>
                                  <div className="flex flex-wrap items-center gap-1">
                                    {st.skill_id && (
                                      <Badge variant="outline" size="sm" className="mono text-xs">
                                        {st.skill_id}
                                      </Badge>
                                    )}
                                    <Badge variant="outline" size="sm" className="mono text-xs text-ink-2">
                                      {st.mode === "read_and_write" ? "read + write" : "read-only"}
                                    </Badge>
                                  </div>
                                </div>
                                {st.predicted_outputs.length > 0 && (
                                  <div className="mono pl-4 text-xs text-ink-2">
                                    Output: {st.predicted_outputs.join(" · ")}
                                  </div>
                                )}
                              </li>
                            ))}
                          </ol>
                        </div>

                        <div className="flex flex-col gap-1.5">
                          <span className="text-xs font-medium text-ink-2">
                            Expected file impact paths ({previewData.file_impacts.length})
                          </span>
                          {previewData.file_impacts.length === 0 ? (
                            <p className="text-xs text-ink-2">
                              No specific workspace file paths detected yet; runs against active workspace context.
                            </p>
                          ) : (
                            <ul className="divide-y divide-hairline rounded-sm border border-hairline bg-surface text-xs">
                              {previewData.file_impacts.map((imp) => (
                                <li
                                  key={imp.path}
                                  className="flex flex-wrap items-center justify-between gap-2 px-2.5 py-1.5"
                                >
                                  <span className="mono min-w-0 max-w-full truncate font-medium text-ink">{imp.path}</span>
                                  <div className="flex flex-wrap items-center gap-1.5">
                                    <Badge variant="outline" size="sm" className="mono text-xs text-ink-2">
                                      {imp.role.replace(/_/g, " ")}
                                    </Badge>
                                    <Badge variant="outline" size="sm" className="mono text-xs text-ink-2">
                                      {imp.exists_in_workspace ? "in workspace" : "created on run"}
                                    </Badge>
                                    <Badge variant="outline" size="sm" className="mono text-xs text-ink-2">
                                      {imp.history_revisions} .history/ snaps
                                    </Badge>
                                  </div>
                                </li>
                              ))}
                            </ul>
                          )}
                        </div>

                        <p className="text-xs leading-5 text-ink-2">{previewData.rollback.note}</p>

                        <div className="flex flex-wrap items-center justify-end gap-2">
                          <Button
                            type="button"
                            size="xs"
                            variant="outline"
                            onClick={() => setPreviewOpenId(null)}
                          >
                            Close preview
                          </Button>
                          <Button
                            type="button"
                            size="xs"
                            disabled={runningId === rt.id}
                            onClick={async () => {
                              setRunningId(rt.id);
                              setIsOpen(false);
                              await onRunNow(rt);
                              setRunningId(null);
                            }}
                          >
                            <Play className="size-3" strokeWidth={1.5} aria-hidden />
                            Run now
                          </Button>
                        </div>
                      </>
                    ) : null}
                  </div>
                )}

                {histOpen && (
                  <div
                    data-routine-history={rt.id}
                    className="flex flex-col gap-2 rounded-sm border border-hairline bg-board/40 p-3"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-xs font-medium text-ink">Execution history</span>
                      <span className="mono text-xs text-ink-2">{runs.length} recorded</span>
                    </div>
                    {loadingRuns ? (
                      <p className="text-xs text-ink-2">Loading run history…</p>
                    ) : historyErr ? (
                      <div
                        role="alert"
                        data-history-error={rt.id}
                        className="flex flex-wrap items-center justify-between gap-2 rounded-sm border border-hairline bg-status-stopped-bg px-2.5 py-2 text-xs text-status-stopped-fg"
                      >
                        <span className="min-w-0 [overflow-wrap:anywhere]">{historyErr}</span>
                        <Button
                          type="button"
                          size="xs"
                          variant="outline"
                          data-action="retry-routine-history"
                          className="max-md:min-h-11 bg-surface text-ink"
                          onClick={() => void refreshExpandedHistory(rt.id)}
                        >
                          Retry
                        </Button>
                      </div>
                    ) : runs.length === 0 ? (
                      <div className="flex flex-col items-center rounded-sm border border-hairline bg-surface px-3 py-3 text-center">
                        <IllosNoAssistants className="mx-auto mb-2 w-40 max-w-full" />
                        <p className="text-xs text-ink-2">
                          No runs recorded yet. Click Run now or wait for the next scheduled tick.
                        </p>
                      </div>
                    ) : (
                      <ul className="divide-y divide-hairline rounded-sm border border-hairline bg-surface">
                        {runs.slice(0, 10).map((run) => {
                          const okRun = run.status === "finished" || run.status === "ok" || run.status === "completed";
                          const errRun = run.status === "error" || run.status === "failed";
                          const durStr = fmtDuration(run.started_ms, run.finished_ms);
                          return (
                            <li
                              key={run.run_id}
                              data-run-id={run.run_id}
                              className="flex flex-wrap items-center justify-between gap-2 px-2.5 py-2 text-xs"
                            >
                              <div className="min-w-0 flex-1">
                                <div className="flex flex-wrap items-center gap-1.5">
                                  {okRun ? (
                                    <CheckCircle2 className="size-3.5 shrink-0 text-dot-green" strokeWidth={1.75} aria-hidden />
                                  ) : errRun ? (
                                    <XCircle className="size-3.5 shrink-0 text-dot-red" strokeWidth={1.75} aria-hidden />
                                  ) : (
                                    <Clock className="size-3.5 shrink-0 text-dot-amber" strokeWidth={1.75} aria-hidden />
                                  )}
                                  <span className="font-medium capitalize text-ink">{run.status}</span>
                                  <span className="mono text-ink-2">{relTime(run.started_ms)}</span>
                                  {durStr && <span className="mono text-ink-3">· {durStr}</span>}
                                  {run.receipt_id && (
                                    <Badge variant="outline" size="sm" className="mono text-xs">
                                      {run.receipt_id.slice(0, 14)}
                                    </Badge>
                                  )}
                                </div>
                                {run.summary && (
                                  <p className="mt-0.5 truncate text-ink-2">{run.summary}</p>
                                )}
                              </div>
                              <div className="flex shrink-0 items-center gap-1">
                                {(run.receipt_id || okRun) && (
                                  <Button
                                    type="button"
                                    size="xs"
                                    variant="ghost"
                                    className="max-md:min-h-11 gap-1 text-xs"
                                    aria-label={`Export receipt for run ${run.run_id}`}
                                    onClick={() => handleExportRunReceipt(rt, run)}
                                  >
                                    <FileDown className="size-3" strokeWidth={1.5} aria-hidden />
                                    Receipt
                                  </Button>
                                )}
                                {run.thread_id && onOpenThread && (
                                  <Button
                                    type="button"
                                    size="xs"
                                    variant="ghost"
                                    className="max-md:min-h-11 gap-1 text-xs"
                                    onClick={() => {
                                      setIsOpen(false);
                                      onOpenThread(run.thread_id!);
                                    }}
                                  >
                                    Chat
                                  </Button>
                                )}
                              </div>
                            </li>
                          );
                        })}
                      </ul>
                    )}
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

export function RoutinesPanel({
  routines,
  skills,
  status,
  scheduler,
  historyRev,
  personName,
  presetSchedule,
  presetNonce,
  open,
  onOpenChange,
  onRefresh,
  onCreate,
  onToggleEnabled,
  onLoadHistory,
  onDelete,
  onRunNow,
  onOpenThread,
  onImportPlaybook,
  onPreviewPlaybook,
  onCatchupRoutine,
  onCatchupAll,
  starterPlaybooks = [],
  onLaunchStarter,
  workspaceFiles = [],
  pipelineRuns = [],
  onResumePipeline,
  onRetryPipeline,
  onCancelPipeline,
  onOpenFile,
  loading,
  loadError,
  createError,
}: {
  routines: Routine[];
  skills: SkillMeta[];
  status: Status | null | "error";
  scheduler: SchedulerStatus | null;
  historyRev: number;
  personName: string;
  presetSchedule?: string | null;
  presetNonce?: number;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onRefresh: () => void;
  onCreate: (input: {
    name: string;
    schedule: string;
    prompt: string;
    tz?: string;
    tz_offset_mins?: number | null;
    skill_id?: string;
    steps?: string[];
    steps_v2?: PipelineStepSpec[];
    expected_inputs?: string[];
    pack_deliverables?: boolean;
  }) => Promise<boolean>;
  onToggleEnabled: (id: string, enabled: boolean) => Promise<boolean>;
  onLoadHistory: (id: string) => Promise<RoutineRunRecord[]>;
  onDelete: (id: string) => Promise<void>;
  onRunNow: (routine: Routine) => Promise<void>;
  onOpenThread?: (threadId: string) => void;
  onImportPlaybook?: (rawText: string) => Promise<{ ok: boolean; sha256?: string; error?: string }>;
  onPreviewPlaybook?: (routine: Routine) => Promise<PlaybookPreviewResult | null>;
  onCatchupRoutine?: (routine: Routine) => Promise<boolean>;
  onCatchupAll?: () => Promise<boolean>;
  starterPlaybooks?: StarterPlaybook[];
  onLaunchStarter?: (starterId: string, runNow?: boolean) => Promise<StarterLaunchResult | null>;
  workspaceFiles?: WorkspaceFile[];
  pipelineRuns?: PipelineRun[];
  onResumePipeline?: (runId: string, payload: PipelineResumePayload) => Promise<void>;
  onRetryPipeline?: (runId: string) => Promise<void>;
  onCancelPipeline?: (runId: string) => Promise<void>;
  onOpenFile?: (path: string) => void;
  loading?: boolean;
  loadError?: string;
  createError?: string;
}) {
  return (
    <PanelModal
      open={open}
      onOpenChange={onOpenChange}
      title="Recurring routines"
      description="Schedule plain-English routines to run automatically or on demand."
      className="max-w-2xl"
    >
      <RoutinesBody
        routines={routines}
        skills={skills}
        status={status}
        scheduler={scheduler}
        historyRev={historyRev}
        personName={personName}
        presetSchedule={presetSchedule}
        presetNonce={presetNonce}
        onRefresh={onRefresh}
        onCreate={onCreate}
        onToggleEnabled={onToggleEnabled}
        onLoadHistory={onLoadHistory}
        onDelete={onDelete}
        onRunNow={onRunNow}
        onOpenThread={onOpenThread}
        onImportPlaybook={onImportPlaybook}
        onPreviewPlaybook={onPreviewPlaybook}
        onCatchupRoutine={onCatchupRoutine}
        onCatchupAll={onCatchupAll}
        starterPlaybooks={starterPlaybooks}
        onLaunchStarter={onLaunchStarter}
        workspaceFiles={workspaceFiles}
        pipelineRuns={pipelineRuns}
        onResumePipeline={onResumePipeline}
        onRetryPipeline={onRetryPipeline}
        onCancelPipeline={onCancelPipeline}
        onOpenFile={onOpenFile}
        loading={loading}
        loadError={loadError}
        createError={createError}
      />
    </PanelModal>
  );
}
