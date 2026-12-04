// Claude-Desktop central conversation desk:
// - Serene empty start canvas: greeting + elevated floating composer + 1 quiet horizontal row of quick-start chips
// - Inline Approval & File-Diff cards directly inside the thread (Approve / Hold / Revise)
// - Live SSE / poll run status banner (#live-run-timeline) with TextShimmer + BorderTrail (live work only) + cancel
// - Elevated floating composer (#composer-input) with multi-file upload & drag-drop
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  CheckCircle2,
  Clock,
  FileCheck2,
  FileSpreadsheet,
  FileText,
  FolderOpen,
  FolderPlus,
  LifeBuoy,
  Paperclip,
  Phone,
  RotateCcw,
  Send,
  ShieldCheck,
  Workflow,
  X,
} from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { AutonomyControl, useAutonomyLevel } from "@/affect/AutonomyDial";
import {
  buildItems,
  Failure,
  FinishedEntry,
  Reply,
  UserLine,
  WaitingEntry,
} from "@/chat/Entry";
import { LiveRunTimeline } from "@/chat/LiveRunTimeline";
import { PipelineRunStrip } from "@/shell/CheckpointCard";
import { OnboardingCard } from "@/shell/OnboardingCard";
import { ErgonMark } from "@/shell/ErgonLogo";
import { cn } from "@/lib/utils";
import {
  call,
  cancelLiveRun,
  type AdminContactConfig,
  type Decision,
  type LiveRun,
  type LiveRunStatus,
  type LiveRunStep,
  type Msg,
  type PipelineResumePayload,
  type PipelineRun,
  type RecoverableRun,
} from "@/lib/api";
import { detectBatchWorkflow, detectWorkflowForFile, type StarterCard } from "@/lib/words";

export type Recent = { task: string; date: string; files: string[] };
export { LiveRunTimeline };

export function Chat({
  threadId,
  personName,
  role,
  messages,
  decisions,
  busy,
  cancelling,
  runStartedMs,
  liveElapsedMs,
  streamMode,
  liveSteps,
  liveTimeline,
  liveRuns,
  liveStreamError,
  onRetrySync,
  cancellingRunIds,
  draft,
  setDraft,
  pendingNote,
  starters,
  fileCount = 0,
  lastUploaded,
  onDismissUploaded,
  onRemoveUploaded,
  useServerExport,
  onSend,
  onRunPrompt,
  onCancel,
  onCancelRun,
  onReview,
  onResolveDecision,
  onOpenFile,
  onOpenFiles,
  onExportAuditBundle,
  onUploadFiles,
  onSaveRoutine,
  pipelineRuns = [],
  onResumePipeline,
  onRetryPipeline,
  onCancelPipeline,
  recoverableRuns = [],
  resumingRunId = null,
  modelConfigured = false,
  onResumeInterruptedRun,
  onOpenThread,
  showOnboarding = false,
  onboardingSaving = false,
  adminContact = null,
  onCompleteOnboarding,
  onOpenSkills,
  onOpenHelp,
  onOpenVoiceCall,
  onOpenOnboardingModal,
  uiMode = "simple",
  inputRef,
}: {
  threadId: string | null;
  personName: string;
  role: string;
  messages: Msg[];
  decisions: Decision[];
  busy: boolean;
  cancelling: boolean;
  runStartedMs?: number;
  liveElapsedMs: number;
  streamMode: "sse" | "poll" | null;
  liveSteps: string[];
  liveTimeline: LiveRunStep[];
  liveRuns?: LiveRun[];
  liveStreamError?: string;
  onRetrySync?: () => Promise<void> | void;
  cancellingRunIds?: Record<string, boolean>;
  draft: string;
  setDraft: (s: string) => void;
  pendingNote: boolean;
  starters: StarterCard[];
  fileCount?: number;
  lastUploaded?: string[];
  onDismissUploaded?: () => void;
  onRemoveUploaded?: (path: string) => void;
  useServerExport?: boolean;
  onSend: () => void;
  onRunPrompt?: (prompt: string) => void;
  onCancel: () => void;
  onCancelRun?: (runId: string) => Promise<void> | void;
  onReview: () => void;
  onResolveDecision: (id: string, action: "approve" | "deny", label: string) => Promise<void>;
  onOpenFile: (path: string) => void;
  onOpenFiles: () => void;
  onExportAuditBundle: (format: "json" | "md") => Promise<void>;
  onUploadFiles: (files: FileList | File[]) => Promise<number>;
  onSaveRoutine?: (
    name: string,
    prompt: string,
    schedule?: string,
    playbook?: { steps?: string[]; expected_inputs?: string[]; pack_deliverables?: boolean }
  ) => Promise<boolean>;
  pipelineRuns?: PipelineRun[];
  onResumePipeline?: (runId: string, payload: PipelineResumePayload) => Promise<void>;
  onRetryPipeline?: (runId: string) => Promise<void>;
  onCancelPipeline?: (runId: string) => Promise<void>;
  recoverableRuns?: RecoverableRun[];
  resumingRunId?: string | null;
  modelConfigured?: boolean;
  onResumeInterruptedRun?: (runId: string) => void;
  onOpenThread?: (threadId: string) => void;
  showOnboarding?: boolean;
  onboardingSaving?: boolean;
  adminContact?: AdminContactConfig | null;
  onCompleteOnboarding?: () => void;
  onOpenSkills?: () => void;
  onOpenHelp?: () => void;
  onOpenVoiceCall?: () => void;
  onOpenOnboardingModal?: () => void;
  uiMode?: "simple" | "advanced";
  inputRef: React.RefObject<HTMLTextAreaElement | null>;
}) {
  const simpleMode = uiMode === "simple";
  const firstName = String(personName || "").trim().split(/\s+/)[0] || "there";
  const [autonomy, setAutonomy] = useAutonomyLevel();
  const bottomRef = useRef<HTMLDivElement>(null);
  const attachRef = useRef<HTMLInputElement>(null);
  const [dragOver, setDragOver] = useState(false);
  const [polledRuns, setPolledRuns] = useState<LiveRun[]>([]);
  const [localStreamError, setLocalStreamError] = useState("");
  const [localCancellingIds, setLocalCancellingIds] = useState<Record<string, boolean>>({});
  const polledRunsRef = useRef<LiveRun[]>([]);
  useEffect(() => {
    polledRunsRef.current = polledRuns;
  }, [polledRuns]);

  const items = buildItems(messages);
  const cards = starters;
  const visiblePipelineRuns = useMemo(
    () =>
      (pipelineRuns ?? []).filter(
        (r) =>
          (r.status === "running" ||
            r.status === "paused_checkpoint" ||
            r.status === "interrupted" ||
            r.status === "failed") &&
          (!threadId ||
            !r.thread_id ||
            r.thread_id === threadId ||
            r.status === "running" ||
            r.status === "paused_checkpoint")
      ),
    [pipelineRuns, threadId]
  );

  const syncRunsStatus = useCallback(async () => {
    const r = await call<LiveRunStatus>("/api/runs/status");
    if (!r.ok) {
      if (busy || polledRunsRef.current.length > 0 || visiblePipelineRuns.some((p) => p.status === "running")) {
        setLocalStreamError(r.error || "Live updates paused. Could not reconcile run status.");
      }
      return;
    }
    setLocalStreamError("");
    if (Array.isArray(r.data.runs)) {
      setPolledRuns(r.data.runs.filter((run) => run && run.active !== false && !run.cancelled));
    } else if (r.data.active && (r.data.run_id || r.data.thread_id)) {
      setPolledRuns([
        {
          active: true,
          run_id: r.data.run_id || r.data.thread_id || "active",
          thread_id: r.data.thread_id || "",
          task: r.data.task || "Active run",
          started_ms: r.data.started_ms || Date.now(),
          elapsed_ms: r.data.elapsed_ms,
          steps: r.data.steps ?? [],
        },
      ]);
    } else {
      setPolledRuns([]);
    }
  }, [busy, visiblePipelineRuns]);

  useEffect(() => {
    let active = true;
    void syncRunsStatus();
    const timer = window.setInterval(() => {
      if (busy || polledRunsRef.current.length > 0 || visiblePipelineRuns.some((r) => r.status === "running")) {
        void syncRunsStatus();
      }
    }, 1000);
    let es: EventSource | null = null;
    if (typeof EventSource !== "undefined") {
      try {
        es = new EventSource("/api/runs/stream");
        const onRunEvent = (ev: Event, kind: string) => {
          if (!active) return;
          setLocalStreamError("");
          try {
            const parsed = JSON.parse((ev as MessageEvent).data || "{}") as Record<string, unknown>;
            if (Array.isArray(parsed.runs)) {
              setPolledRuns(
                (parsed.runs as LiveRun[]).filter((run) => run && run.active !== false && !run.cancelled)
              );
              return;
            }
            const rid = typeof parsed.run_id === "string" ? parsed.run_id : "";
            if (kind === "run_finished" || kind === "done" || kind === "cancelled") {
              if (rid) setPolledRuns((prev) => prev.filter((x) => x.run_id !== rid));
              return;
            }
            if ((kind === "run_started" || (kind === "status" && parsed.active)) && rid) {
              const incomingRun: LiveRun = {
                active: true,
                run_id: rid,
                thread_id: typeof parsed.thread_id === "string" ? parsed.thread_id : "",
                task: String(parsed.task ?? parsed.routine_name ?? "Active run"),
                started_ms: typeof parsed.started_ms === "number" ? parsed.started_ms : Date.now(),
                elapsed_ms: typeof parsed.elapsed_ms === "number" ? parsed.elapsed_ms : 0,
                steps: Array.isArray(parsed.steps) ? (parsed.steps as (string | LiveRunStep)[]) : [],
                kind: typeof parsed.kind === "string" ? parsed.kind : undefined,
                routine_id: typeof parsed.routine_id === "string" ? parsed.routine_id : null,
                routine_name: typeof parsed.routine_name === "string" ? parsed.routine_name : null,
              };
              setPolledRuns((prev) => {
                const idx = prev.findIndex((x) => x.run_id === rid);
                return idx >= 0 ? prev.map((x, i) => (i === idx ? incomingRun : x)) : [incomingRun, ...prev];
              });
            }
          } catch {
            // ignore
          }
        };
        for (const evName of ["status", "run_started", "run_finished", "done", "cancelled"]) {
          es.addEventListener(evName, (ev) => onRunEvent(ev, evName));
        }
        es.onerror = () => {
          if (es) {
            es.close();
            es = null;
          }
          if (active) void syncRunsStatus();
        };
      } catch {
        // ignore
      }
    }
    return () => {
      active = false;
      window.clearInterval(timer);
      if (es) es.close();
    };
  }, [busy, visiblePipelineRuns.length, syncRunsStatus]);

  const activeLiveRuns = useMemo(() => {
    const map = new Map<string, LiveRun>();
    const addRun = (r: LiveRun) => {
      if (!r || !r.active || r.cancelled) return;
      const key = r.run_id || r.thread_id || "active";
      map.set(key, r);
    };
    for (const r of liveRuns ?? []) addRun(r);
    for (const r of polledRuns) addRun(r);
    if (busy) {
      const existingMatch = Array.from(map.values()).find(
        (r) => !r.routine_id && (!threadId || !r.thread_id || r.thread_id === threadId)
      );
      if (existingMatch) {
        map.set(existingMatch.run_id, {
          ...existingMatch,
          steps: liveTimeline.length > 0 ? liveTimeline : existingMatch.steps,
          elapsed_ms: liveElapsedMs || existingMatch.elapsed_ms,
          started_ms: runStartedMs || existingMatch.started_ms,
        });
      } else {
        map.set("__primary__", {
          active: true,
          run_id: "__primary__",
          thread_id: threadId || "",
          task: simpleMode ? "Your teammate is working right now" : "Agent is working on it",
          started_ms: runStartedMs || Date.now(),
          elapsed_ms: liveElapsedMs,
          steps: liveTimeline,
          kind: "chat",
        });
      }
    }
    return Array.from(map.values());
  }, [liveRuns, polledRuns, busy, threadId, liveTimeline, liveElapsedMs, runStartedMs, simpleMode]);

  const mergedCancellingIds = useMemo(
    () => ({ ...(cancellingRunIds ?? {}), ...localCancellingIds }),
    [cancellingRunIds, localCancellingIds]
  );

  const handleCancelSpecific = async (targetRunId: string) => {
    setLocalCancellingIds((prev) => ({ ...prev, [targetRunId]: true }));
    try {
      const isPrimary =
        targetRunId === "__primary__" ||
        (busy &&
          polledRuns.length <= 1 &&
          (!threadId || polledRuns.some((r) => r.run_id === targetRunId && r.thread_id === threadId && !r.routine_id)));
      if (isPrimary) {
        onCancel();
        setPolledRuns((prev) => prev.filter((r) => r.run_id !== targetRunId && r.thread_id !== targetRunId));
      } else if (onCancelRun) {
        await onCancelRun(targetRunId);
        await syncRunsStatus();
      } else {
        const res = await cancelLiveRun(targetRunId);
        if (!res.ok && res.status !== 404) {
          setLocalStreamError(res.error || "Could not stop the active run. Try again.");
          return;
        }
        setLocalStreamError("");
        setPolledRuns((prev) => prev.filter((r) => r.run_id !== targetRunId && r.thread_id !== targetRunId));
      }
    } finally {
      setLocalCancellingIds((prev) => {
        const next = { ...prev };
        delete next[targetRunId];
        return next;
      });
    }
  };

  const effectiveStreamError = liveStreamError || localStreamError;
  const handleRetrySync = async () => {
    await Promise.all([syncRunsStatus(), Promise.resolve(onRetrySync?.())]);
  };
  const uploadSuggestion = useMemo(() => {
    if (!lastUploaded || lastUploaded.length === 0) return null;
    if (lastUploaded.length >= 2) return detectBatchWorkflow(lastUploaded);
    return detectWorkflowForFile(lastUploaded[0]);
  }, [lastUploaded]);

  useEffect(() => {
    if (items.length > 0 || busy) {
      bottomRef.current?.scrollIntoView({ behavior: "auto" });
    }
  }, [items.length, busy, liveSteps.length]);

  const handleFiles = async (list: FileList | File[] | null) => {
    if (!list || !list.length) return;
    const ok = await onUploadFiles(list);
    if (ok > 0) toast.success(`Uploaded ${ok} ${ok === 1 ? "file" : "files"} to workspace.`);
  };

  const handleLoadStarterPack = async () => {
    const sampleFiles = [
      new File(
        [
          "# Q1 Operations Notes\n\n- Revenue closed 18% above plan across enterprise accounts.\n- Three duplicate contractor invoices flagged in Q1 spend.\n- Vendor agreement renewal notice period requires 60-day review.\n",
        ],
        "quarterly-notes.md",
        { type: "text/markdown" }
      ),
      new File(
        [
          "date,vendor,category,amount,status\n2026-01-12,Northstar Cloud,Infrastructure,1420.00,paid\n2026-01-15,Delta Office,Facilities,380.00,paid\n2026-01-15,Delta Office,Facilities,380.00,duplicate\n2026-02-02,Apex Legal,Advisory,2400.00,pending\n",
        ],
        "q1-expenses.csv",
        { type: "text/csv" }
      ),
      new File(
        [
          "# Master Services Agreement\n\n## Term & Renewal\nAuto-renews annually unless written notice is provided 60 days prior.\n\n## Liability\nLiability is capped at 12 months of fees paid.\n",
        ],
        "vendor-agreement.md",
        { type: "text/markdown" }
      ),
    ];
    const ok = await onUploadFiles(sampleFiles);
    if (ok > 0) toast.success(`Loaded ${ok} starter workspace files.`);
  };

  const handleRevise = (prefix: string) => {
    setDraft(prefix);
    requestAnimationFrame(() => {
      const el = inputRef.current;
      if (el) {
        el.focus();
        el.setSelectionRange(prefix.length, prefix.length);
      }
    });
  };

  const empty = items.length === 0 && !busy;

  const starterIcon = (skill: string) => {
    if (skill === "write_document") return FileText;
    if (skill === "make_spreadsheet") return FileSpreadsheet;
    if (skill === "audit_contract") return ShieldCheck;
    return Workflow;
  };

  const composerNode = (
    <div className="flex w-full flex-col gap-2">
      {!busy && recoverableRuns.length > 0 && (
        <div
          id="interrupted-runs-banner"
          role="status"
          className="flex flex-col gap-2 rounded-card border border-hairline bg-surface px-3.5 py-2.5 text-xs shadow-card"
        >
          {recoverableRuns.slice(0, 3).map((run) => {
            const canResume = Boolean(run.can_resume ?? modelConfigured);
            const isResuming = resumingRunId === run.run_id;
            const stepCount = Array.isArray(run.steps) ? run.steps.length : 0;
            return (
              <div
                key={run.run_id}
                data-recoverable-run-id={run.run_id}
                className="flex flex-wrap items-center justify-between gap-2"
              >
                <div className="flex min-w-0 flex-1 items-start gap-2">
                  <Clock className="mt-0.5 size-3.5 shrink-0 text-dot-amber" strokeWidth={1.75} aria-hidden />
                  <div className="min-w-0 flex-1">
                    <p className="truncate font-medium text-ink">
                      Interrupted task: {run.task || "Unfinished chat run"}
                    </p>
                    <p className="text-ink-2">
                      {stepCount > 0
                        ? `${stepCount} completed ${stepCount === 1 ? "step" : "steps"} saved.`
                        : "Interrupted before the first step finished."}{" "}
                      {canResume
                        ? "Resume to continue from saved thread state."
                        : "Configure a model in Settings to resume."}
                    </p>
                  </div>
                </div>
                <div className="flex shrink-0 items-center gap-1.5">
                  {run.thread_id && run.thread_id !== threadId && onOpenThread && (
                    <Button
                      type="button"
                      size="xs"
                      variant="ghost"
                      className="max-md:min-h-11"
                      onClick={() => onOpenThread(run.thread_id)}
                    >
                      View thread
                    </Button>
                  )}
                  {onResumeInterruptedRun && (
                    <Button
                      id="resume-run-btn"
                      type="button"
                      size="xs"
                      disabled={!canResume || isResuming}
                      className="max-md:min-h-11 gap-1.5"
                      onClick={() => onResumeInterruptedRun(run.run_id)}
                    >
                      <RotateCcw className="size-3" strokeWidth={1.75} aria-hidden />
                      {isResuming ? "Resuming…" : "Resume"}
                    </Button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      )}
      {pendingNote && (
        <p className="text-xs text-ink-2">
          Your previous draft was restored below because the connection interrupted before it reached the server.
        </p>
      )}
      {dragOver && (
        <div className="rounded-sm border border-dashed border-blue bg-blue-soft px-3 py-2 text-xs font-medium text-blue">
          Drop files to upload them straight into {personName}&rsquo;s workspace.
        </div>
      )}
      {uploadSuggestion && !busy && (
        <div
          id="upload-workflow-suggestion"
          role="status"
          className="flex flex-col gap-2 rounded-card border border-hairline bg-surface px-3 py-2 text-xs"
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex min-w-0 items-center gap-2">
              <CheckCircle2 className="size-3.5 shrink-0 text-dot-green" strokeWidth={1.75} aria-hidden />
              <span className="truncate text-ink">
                Ready:{" "}
                <span className="mono font-medium">
                  {lastUploaded && lastUploaded.length > 1
                    ? `${lastUploaded.length} workspace files`
                    : uploadSuggestion.file}
                </span>
              </span>
            </div>
            <div className="flex flex-wrap items-center gap-1.5">
              <Button
                type="button"
                size="xs"
                className="max-md:min-h-11 gap-1.5"
                onClick={() => {
                  onDismissUploaded?.();
                  if (onRunPrompt) {
                    onRunPrompt(uploadSuggestion.prompt);
                  } else {
                    setDraft(uploadSuggestion.prompt);
                    requestAnimationFrame(() => inputRef.current?.focus());
                  }
                }}
              >
                {uploadSuggestion.label}
              </Button>
              <Button
                type="button"
                size="xs"
                variant="outline"
                className="max-md:min-h-11"
                onClick={() => onOpenFile(uploadSuggestion.file)}
              >
                Inspect
              </Button>
              {onDismissUploaded && (
                <Button
                  type="button"
                  size="icon-xs"
                  variant="ghost"
                  aria-label="Dismiss upload suggestion"
                  className="max-md:min-h-11 max-md:min-w-11"
                  onClick={onDismissUploaded}
                >
                  <X className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden />
                </Button>
              )}
            </div>
          </div>
          {lastUploaded && lastUploaded.length > 1 && (
            <div className="flex flex-wrap items-center gap-1.5">
              {lastUploaded.map((fname) => (
                <span
                  key={fname}
                  className="inline-flex max-w-full items-center gap-1 rounded-chip border border-hairline bg-board/60 pl-2 pr-1 py-0.5 text-xs text-ink"
                >
                  <button
                    type="button"
                    onClick={() => onOpenFile(fname)}
                    className="mono max-w-[200px] truncate text-left hover:underline"
                    title={`Inspect ${fname}`}
                  >
                    {fname}
                  </button>
                  {onRemoveUploaded && (
                    <button
                      type="button"
                      aria-label={`Remove ${fname} from queue`}
                      onClick={() => onRemoveUploaded(fname)}
                      className="rounded-full p-0.5 text-ink-3 hover:bg-board hover:text-ink"
                    >
                      <X className="size-3" strokeWidth={1.5} aria-hidden />
                    </button>
                  )}
                </span>
              ))}
            </div>
          )}
        </div>
      )}
      <div
        id="composer-card"
        data-glass-panel
        className={cn(
          "relative z-30 flex flex-col gap-2 border border-hairline bg-board/45 p-2.5 shadow-card motion-safe:transition-[border-color] motion-safe:duration-(--dur-reveal) motion-safe:ease-(--ease-house)",
          simpleMode ? "rounded-2xl bg-surface p-3" : "rounded-dialog"
        )}
      >
        <Textarea
          ref={inputRef}
          id="composer-input"
          rows={empty ? 3 : 2}
          value={draft}
          disabled={busy}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              if (e.nativeEvent.isComposing || e.keyCode === 229) return;
              e.preventDefault();
              if (!busy && draft.trim()) onSend();
            }
          }}
          placeholder={
            simpleMode
              ? "Ask in plain English — fix a spreadsheet, write a note, or check a file…"
              : "Describe a task in plain words: write a report, spreadsheet, or audit…"
          }
          aria-label={simpleMode ? "Ask your teammate for help" : "Describe a task for your agent"}
          className="min-h-14 resize-none rounded-xl border border-input bg-surface px-2 py-1.5 text-ui leading-6 text-ink"
        />
        <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5">
          <div className="flex flex-wrap items-center gap-1.5">
            {!simpleMode && <AutonomyControl value={autonomy} onChange={setAutonomy} />}
            <input
              ref={attachRef}
              type="file"
              multiple
              className="hidden"
              accept=".csv,.md,.txt,.json,.log,.tsv,.py,.ts,.tsx,.js,.rs,.toml,.yaml,.yml,.html,.docx,.xlsx,.pdf"
              onChange={(e) => {
                void handleFiles(e.target.files);
                e.target.value = "";
              }}
            />
            <Button
              type="button"
              size="xs"
              variant="ghost"
              className="max-md:min-h-11 gap-1.5 text-ink-2 hover:text-ink"
              onClick={() => attachRef.current?.click()}
            >
              <Paperclip className="size-3.5" strokeWidth={1.5} aria-hidden />
              Attach files
            </Button>
            {simpleMode && onOpenVoiceCall && (
              <Button
                id={empty ? undefined : "composer-call-teammate-btn"}
                type="button"
                size="sm"
                variant="outline"
                className="min-h-11 gap-1.5 px-3 text-ink"
                onClick={onOpenVoiceCall}
              >
                <Phone className="size-4 text-blue" strokeWidth={1.5} aria-hidden />
                <span>Call teammate</span>
              </Button>
            )}
            {simpleMode && onOpenHelp && (
              <Button
                id={empty ? undefined : "composer-need-help-btn"}
                type="button"
                size="sm"
                variant="outline"
                className="min-h-11 gap-1.5 px-3 text-ink"
                onClick={onOpenHelp}
              >
                <LifeBuoy className="size-4 text-icon" strokeWidth={1.5} aria-hidden />
                <span>Need help</span>
              </Button>
            )}
            {empty && !simpleMode && (
              <span className="hidden text-xs text-ink-3 sm:inline">
                Drop spreadsheets or documents anywhere
              </span>
            )}
          </div>
          <Button
            id="send-btn"
            type="button"
            size="sm"
            disabled={busy || !draft.trim()}
            onClick={onSend}
            className="min-h-11 gap-1.5 px-4 md:min-h-9"
          >
            <Send className="size-3.5" strokeWidth={1.5} aria-hidden />
            {busy ? "Working…" : "Send"}
          </Button>
        </div>
      </div>
    </div>
  );

  return (
    <div
      className="flex h-full min-h-0 flex-col"
      onDragOver={(e) => {
        e.preventDefault();
        setDragOver(true);
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setDragOver(false);
      }}
      onDrop={async (e) => {
        e.preventDefault();
        setDragOver(false);
        if (e.dataTransfer?.files?.length) await handleFiles(e.dataTransfer.files);
      }}
    >
      <div className="thread-scroller min-h-0 flex-1 overflow-y-auto px-4 py-6 sm:px-6">
        <div
          className={cn(
            "mx-auto flex w-full flex-col",
            simpleMode && empty ? "max-w-[680px]" : "max-w-[740px]",
            empty ? "min-h-full justify-center gap-6 py-4" : "gap-5"
          )}
        >
          {empty ? (
            <>
              <div className="flex flex-col items-start gap-2 sm:items-center sm:text-center">
                <span
                  aria-hidden
                  className="grid size-10 place-items-center rounded-card border border-hairline bg-surface text-ink shadow-card"
                >
                  <ErgonMark className="size-5" />
                </span>
                <p className="text-xs font-medium text-ink-2" aria-label={`Working for ${personName}`}>
                  {simpleMode
                    ? `Hi ${firstName} — your teammate is ready`
                    : `Working for ${personName}${role ? ` (${role})` : ""}`}
                </p>
                <h1 className="text-[24px] leading-8 font-medium tracking-[-0.02em] text-ink sm:text-[28px] sm:leading-9">
                  {simpleMode ? "What can I handle for you?" : "What would you like finished today?"}
                </h1>
                {simpleMode && (
                  <p className="max-w-md text-sm leading-5 text-ink-2">
                    Type a quick request below, attach a file, or tap Call teammate to talk out loud.
                  </p>
                )}
              </div>

              {simpleMode && (onOpenVoiceCall || onOpenHelp) && (
                <div className="flex flex-wrap items-center gap-2.5 sm:justify-center">
                  {onOpenVoiceCall && (
                    <Button
                      id="call-teammate-btn"
                      type="button"
                      size="lg"
                      variant="default"
                      className="min-h-11 gap-2 rounded-full px-5 text-sm font-medium shadow-card"
                      onClick={onOpenVoiceCall}
                    >
                      <Phone className="size-4" strokeWidth={1.75} aria-hidden />
                      <span>Call teammate</span>
                    </Button>
                  )}
                  {onOpenHelp && (
                    <Button
                      id="need-help-btn"
                      type="button"
                      size="lg"
                      variant="outline"
                      className="min-h-11 gap-2 rounded-full bg-surface px-5 text-sm font-medium text-ink"
                      onClick={onOpenHelp}
                    >
                      <LifeBuoy className="size-4 text-icon" strokeWidth={1.75} aria-hidden />
                      <span>Need help</span>
                    </Button>
                  )}
                </div>
              )}

              {composerNode}

              {showOnboarding && onCompleteOnboarding && (
                simpleMode ? (
                  <div
                    id="onboarding-tip"
                    role="status"
                    className="flex flex-wrap items-center justify-between gap-2 rounded-card border border-hairline bg-surface/80 px-3.5 py-2 text-xs text-ink-2"
                  >
                    <div className="flex flex-wrap items-center gap-2">
                      <span>New here?</span>
                      {onOpenOnboardingModal && (
                        <Button
                          type="button"
                          size="xs"
                          variant="ghost"
                          className="h-auto px-1.5 py-0.5 font-medium text-ink underline underline-offset-2 max-md:min-h-11"
                          onClick={onOpenOnboardingModal}
                        >
                          Take a 1-minute tour
                        </Button>
                      )}
                    </div>
                    <Button
                      id="onboarding-dismiss-btn"
                      type="button"
                      size="xs"
                      variant="ghost"
                      aria-label="Dismiss quick tour tip"
                      disabled={onboardingSaving}
                      onClick={onCompleteOnboarding}
                      className="max-md:min-h-11 gap-1 text-ink-2 hover:text-ink"
                    >
                      <span>Dismiss</span>
                      <X className="size-3.5" strokeWidth={1.5} aria-hidden />
                    </Button>
                  </div>
                ) : (
                  <OnboardingCard
                    adminContact={adminContact}
                    saving={onboardingSaving}
                    onComplete={onCompleteOnboarding}
                    onOpenFiles={onOpenFiles}
                    onOpenSkills={onOpenSkills}
                    onOpenHelp={onOpenHelp}
                  />
                )
              )}

              {!busy && activeLiveRuns.length > 0 && (
                <LiveRunTimeline
                  uiMode={uiMode}
                  steps={liveTimeline}
                  elapsedMs={liveElapsedMs}
                  startedMs={runStartedMs}
                  streamMode={streamMode}
                  cancelling={cancelling}
                  runs={activeLiveRuns}
                  cancellingRunIds={mergedCancellingIds}
                  streamError={effectiveStreamError}
                  onRetrySync={handleRetrySync}
                  onCancel={onCancel}
                  onCancelRun={handleCancelSpecific}
                />
              )}

              {onResumePipeline && onCancelPipeline && visiblePipelineRuns.length > 0 && (
                <PipelineRunStrip
                  runs={visiblePipelineRuns}
                  onResume={onResumePipeline}
                  onRetry={onRetryPipeline}
                  onCancel={onCancelPipeline}
                  onOpenFile={onOpenFile}
                  showPausedCards
                />
              )}

              <div className="flex flex-col gap-3 sm:items-center">
                <section aria-label="Start a task" className="flex flex-wrap items-center gap-2 sm:justify-center">
                  {cards.map((card, i) => {
                    const Icon = starterIcon(card.skill);
                    return (
                      <button
                        key={card.prompt + i}
                        type="button"
                        data-starter-card
                        title={card.detail}
                        onClick={() => {
                          setDraft(card.prompt);
                          requestAnimationFrame(() => inputRef.current?.focus());
                        }}
                        className="focus-ring inline-flex min-h-11 items-center gap-1.5 rounded-full border border-hairline bg-surface px-3.5 py-1.5 text-xs font-medium text-ink-2 motion-safe:transition-[transform,background-color,border-color,color] motion-safe:duration-(--dur-press) motion-safe:ease-(--ease-house) motion-safe:active:scale-[0.97] hover:border-ink-3/50 hover:bg-board hover:text-ink md:min-h-9"
                      >
                        <Icon className="size-3.5 shrink-0 text-icon" strokeWidth={1.5} aria-hidden />
                        <span>{card.label || card.category}</span>
                      </button>
                    );
                  })}
                </section>
                <div className="flex flex-wrap items-center gap-1.5 sm:justify-center">
                  <Button
                    type="button"
                    size="xs"
                    variant="ghost"
                    className="max-md:min-h-11 gap-1.5 text-ink-2 hover:text-ink"
                    onClick={onOpenFiles}
                  >
                    <FolderOpen className="size-3.5" strokeWidth={1.5} aria-hidden />
                    {simpleMode ? "Open my files" : "Browse workspace files"}
                  </Button>
                  {fileCount === 0 && (
                    <Button
                      id="starter-pack-btn"
                      type="button"
                      size="xs"
                      variant="ghost"
                      className="max-md:min-h-11 gap-1.5 text-ink-2 hover:text-ink"
                      onClick={() => void handleLoadStarterPack()}
                    >
                      <FolderPlus className="size-3.5" strokeWidth={1.5} aria-hidden />
                      {simpleMode ? "Try sample files" : "Load sample workspace"}
                    </Button>
                  )}
                  {!simpleMode && (
                    <Button
                      type="button"
                      size="xs"
                      variant="ghost"
                      className="max-md:min-h-11 gap-1.5 text-ink-2 hover:text-ink"
                      onClick={() => void onExportAuditBundle("md")}
                    >
                      <FileCheck2 className="size-3.5" strokeWidth={1.5} aria-hidden />
                      Export Audit Bundle (.md)
                    </Button>
                  )}
                </div>
              </div>
            </>
          ) : (
            <div id="thread" className="flex flex-col gap-4" aria-live="polite">
              {items.map((item, idx) => {
                if (item.k === "user") return <UserLine key={idx} text={item.text} onRevise={handleRevise} />;
                if (item.k === "finished") {
                  return (
                    <FinishedEntry
                      key={idx}
                      uiMode={uiMode}
                      time=""
                      task={item.task}
                      steps={item.steps}
                      result={item.text}
                      notes={item.notes}
                      receiptId={threadId ?? undefined}
                      personName={personName}
                      useServerExport={useServerExport}
                      onOpenFile={onOpenFile}
                      onRevise={handleRevise}
                      onSaveRoutine={onSaveRoutine}
                    />
                  );
                }
                if (item.k === "waiting") {
                  return (
                    <WaitingEntry
                      key={idx}
                      time=""
                      name={item.name}
                      steps={item.steps}
                      result={item.text}
                      decisions={decisions}
                      onResolveDecision={onResolveDecision}
                      onRevise={handleRevise}
                      onOpenFile={onOpenFile}
                      onReview={onReview}
                    />
                  );
                }
                if (item.k === "error") return <Failure key={idx} raw={item.text} />;
                if (item.k === "step") {
                  return (
                    <div key={idx} className="rounded-sm border border-hairline bg-board/50 px-3 py-2 text-xs text-ink-2">
                      {item.text}
                    </div>
                  );
                }
                return <Reply key={idx} text={item.text} onOpenFile={onOpenFile} />;
              })}
            </div>
          )}

          {(busy || (!empty && activeLiveRuns.length > 0)) && (
            <LiveRunTimeline
              uiMode={uiMode}
              steps={liveTimeline}
              elapsedMs={liveElapsedMs}
              startedMs={runStartedMs}
              streamMode={streamMode}
              cancelling={cancelling}
              runs={activeLiveRuns}
              cancellingRunIds={mergedCancellingIds}
              streamError={effectiveStreamError}
              onRetrySync={handleRetrySync}
              onCancel={onCancel}
              onCancelRun={handleCancelSpecific}
            />
          )}

          {!empty && onResumePipeline && onCancelPipeline && visiblePipelineRuns.length > 0 && (
            <PipelineRunStrip
              runs={visiblePipelineRuns}
              onResume={onResumePipeline}
              onRetry={onRetryPipeline}
              onCancel={onCancelPipeline}
              onOpenFile={onOpenFile}
              showPausedCards
            />
          )}

          <div ref={bottomRef} />
        </div>
      </div>

      {!empty && (
        <div className="safe-b shrink-0 border-t border-hairline bg-canvas px-4 py-3 sm:px-6">
          <div className="mx-auto w-full max-w-[740px]">{composerNode}</div>
        </div>
      )}
    </div>
  );
}
