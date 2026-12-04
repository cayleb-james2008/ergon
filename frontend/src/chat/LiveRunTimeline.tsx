import { useEffect, useMemo, useRef, useState } from "react";
import { AlertTriangle, Check, Clock, Eye, GitBranch, Loader2, Monitor, RefreshCw, Square, XCircle } from "lucide-react";
import { Button } from "@/components/ui/button";
import { BorderTrail } from "@/components/ui/border-trail";
import { TextShimmer } from "@/components/ui/text-shimmer";
import { HandoffRelay } from "@/affect/HandoffRelay";
import type { LiveRun, LiveRunStep, PipelineChildItemState } from "@/lib/api";
import { friendlyModeLabel, liveStepNarration, savedFile, toolLabel } from "@/lib/words";

type LiveDesktopPreview = {
  action?: string;
  window_title?: string;
  summary?: string;
  image_base64?: string;
  screenshot_url?: string;
  mime_type?: string;
  ts_ms?: number;
};

const MAX_TOKEN_PREVIEW_CHARS = 1000;
const MAX_CHILD_ITEMS_PER_STEP = 50;

function fmtElapsed(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return "0.0s";
  if (ms < 1000) return `${ms}ms`;
  return `${(ms / 1000).toFixed(1)}s`;
}

function toStepObj(raw: string | LiveRunStep, idx: number): LiveRunStep {
  if (raw && typeof raw === "object") {
    const tool = String(raw.tool ?? "").trim();
    const rawStr = String(raw.raw ?? (tool ? `Tool: ${tool}` : raw.label ?? ""));
    return {
      ...raw,
      id: raw.id || `step-${idx}`,
      tool,
      label: raw.label || (tool ? toolLabel(tool, undefined, rawStr) || tool : rawStr),
      status: raw.status || "done",
      raw: rawStr,
    };
  }
  const safe = String(raw ?? "");
  return {
    id: `step-${idx}`,
    tool: "",
    label: safe,
    status: "done",
    raw: safe,
  };
}

function LiveElapsedClock({ startedMs, serverElapsedMs }: { startedMs?: number; serverElapsedMs: number }) {
  const [tickMs, setTickMs] = useState(serverElapsedMs);
  useEffect(() => {
    if (!startedMs) {
      setTickMs(serverElapsedMs);
      return;
    }
    const update = () => setTickMs(Math.max(serverElapsedMs, Date.now() - startedMs));
    update();
    const timer = window.setInterval(update, 250);
    return () => window.clearInterval(timer);
  }, [startedMs, serverElapsedMs]);
  return <>{fmtElapsed(tickMs)}</>;
}

export function LiveRunTimeline({
  steps,
  elapsedMs,
  startedMs,
  streamMode,
  cancelling,
  onCancel,
  runId,
  runs,
  cancellingRunIds,
  onCancelRun,
  streamError,
  onRetrySync,
  uiMode = "simple",
}: {
  steps: LiveRunStep[];
  elapsedMs: number;
  startedMs?: number;
  streamMode: "sse" | "poll" | null;
  cancelling: boolean;
  onCancel: (runId?: string) => Promise<void> | void;
  runId?: string | null;
  runs?: LiveRun[];
  cancellingRunIds?: Record<string, boolean>;
  onCancelRun?: (runId: string) => void | Promise<void>;
  streamError?: string;
  onRetrySync?: () => void | Promise<void>;
  uiMode?: "simple" | "advanced";
}) {
  const simpleMode = uiMode === "simple";
  const [tokenPreviewByRun, setTokenPreviewByRun] = useState<Record<string, string>>({});
  const [desktopPreviewByRun, setDesktopPreviewByRun] = useState<Record<string, LiveDesktopPreview>>({});
  const [childItemsByKey, setChildItemsByKey] = useState<Record<string, PipelineChildItemState[]>>({});
  const [retryingSync, setRetryingSync] = useState(false);
  const cancelLockRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    setTokenPreviewByRun({});
    setDesktopPreviewByRun({});
    setChildItemsByKey({});
    cancelLockRef.current.clear();
  }, [startedMs]);

  useEffect(() => {
    if (!cancelling) {
      cancelLockRef.current.clear();
    }
  }, [cancelling]);

  useEffect(() => {
    if (streamMode !== "sse" || typeof EventSource === "undefined") return;
    let closed = false;
    let es: EventSource | null = null;
    try {
      es = new EventSource("/api/runs/stream");
      es.addEventListener("token_delta", (ev) => {
        if (closed) return;
        try {
          const parsed = JSON.parse((ev as MessageEvent).data) as {
            run_id?: unknown;
            delta?: unknown;
            text?: unknown;
            content?: unknown;
          };
          const piece =
            typeof parsed.delta === "string"
              ? parsed.delta
              : typeof parsed.text === "string"
                ? parsed.text
                : typeof parsed.content === "string"
                  ? parsed.content
                  : "";
          if (!piece) return;
          const tailPiece =
            piece.length > MAX_TOKEN_PREVIEW_CHARS
              ? piece.slice(-MAX_TOKEN_PREVIEW_CHARS)
              : piece;
          const key = typeof parsed.run_id === "string" && parsed.run_id ? parsed.run_id : "__default__";
          setTokenPreviewByRun((prev) => {
            const combined = (prev[key] ?? "") + tailPiece;
            return {
              ...prev,
              [key]:
                combined.length > MAX_TOKEN_PREVIEW_CHARS
                  ? combined.slice(-MAX_TOKEN_PREVIEW_CHARS)
                  : combined,
            };
          });
        } catch {
          // Ignore malformed delta frames
        }
      });
      const handleChildUpdate = (ev: Event) => {
        if (closed) return;
        try {
          const parsed = JSON.parse((ev as MessageEvent).data) as {
            run_id?: string;
            step_id?: string;
            child_items?: PipelineChildItemState[];
          };
          if (parsed.step_id && Array.isArray(parsed.child_items)) {
            const bounded = parsed.child_items.slice(0, MAX_CHILD_ITEMS_PER_STEP);
            const runPrefix = parsed.run_id ? `${parsed.run_id}:` : "";
            setChildItemsByKey((prev) => ({
              ...prev,
              [`${runPrefix}${parsed.step_id}`]: bounded,
              [parsed.step_id!]: bounded,
            }));
          }
        } catch {
          // Ignore malformed frames
        }
      };
      es.addEventListener("pipeline_step_started", handleChildUpdate);
      es.addEventListener("pipeline_step_done", handleChildUpdate);
      es.addEventListener("desktop_action", (ev) => {
        if (closed) return;
        try {
          const parsed = JSON.parse((ev as MessageEvent).data) as {
            run_id?: unknown;
            action?: unknown;
            window_title?: unknown;
            active_window?: unknown;
            summary?: unknown;
            detail?: unknown;
            image_base64?: unknown;
            screenshot_url?: unknown;
            mime_type?: unknown;
          };
          const key = typeof parsed.run_id === "string" && parsed.run_id ? parsed.run_id : "__default__";
          const nextPreview: LiveDesktopPreview = {
            action: typeof parsed.action === "string" ? parsed.action : undefined,
            window_title:
              typeof parsed.window_title === "string"
                ? parsed.window_title
                : typeof parsed.active_window === "string"
                  ? parsed.active_window
                  : undefined,
            summary:
              typeof parsed.summary === "string"
                ? parsed.summary
                : typeof parsed.detail === "string"
                  ? parsed.detail
                  : undefined,
            image_base64: typeof parsed.image_base64 === "string" ? parsed.image_base64 : undefined,
            screenshot_url: typeof parsed.screenshot_url === "string" ? parsed.screenshot_url : undefined,
            mime_type: typeof parsed.mime_type === "string" ? parsed.mime_type : undefined,
            ts_ms: Date.now(),
          };
          setDesktopPreviewByRun((prev) => ({
            ...prev,
            [key]: { ...prev[key], ...nextPreview },
          }));
        } catch {
          // Ignore malformed desktop_action frames
        }
      });
      es.onerror = () => {
        if (es) {
          es.close();
          es = null;
        }
      };
    } catch {
      // Ignore if EventSource cannot open
    }
    return () => {
      closed = true;
      if (es) es.close();
    };
  }, [streamMode, startedMs]);

  const normalizedRuns = useMemo(() => {
    if (Array.isArray(runs) && runs.length > 0) {
      return runs.map((r) => ({
        ...r,
        steps: (r.steps ?? []).map((s, idx) => toStepObj(s, idx)),
      }));
    }
    return [
      {
        active: true,
        run_id: runId || "__default__",
        thread_id: "",
        task: "Agent is working on it",
        started_ms: startedMs ?? 0,
        elapsed_ms: elapsedMs,
        steps,
      },
    ];
  }, [runs, runId, startedMs, elapsedMs, steps]);

  const triggerCancel = (targetRunId: string) => {
    if (cancelLockRef.current.has(targetRunId)) return;
    const isRunCancelling = Boolean(cancellingRunIds?.[targetRunId]) || (normalizedRuns.length === 1 && cancelling);
    if (isRunCancelling) return;
    cancelLockRef.current.add(targetRunId);
    const p =
      onCancelRun && targetRunId !== "__default__"
        ? onCancelRun(targetRunId)
        : onCancel(targetRunId === "__default__" ? undefined : targetRunId);
    void Promise.resolve(p).finally(() => {
      cancelLockRef.current.delete(targetRunId);
    });
  };

  const handleRetrySync = async () => {
    if (!onRetrySync || retryingSync) return;
    setRetryingSync(true);
    try {
      await onRetrySync();
    } finally {
      setRetryingSync(false);
    }
  };

  return (
    <div
      id="live-run-timeline"
      role="status"
      aria-live="polite"
      data-glass-panel
      className="classical-card relative flex min-w-0 flex-col gap-3 overflow-hidden rounded-card border border-hairline bg-surface p-4 shadow-card"
    >
      <BorderTrail size={56} className="opacity-70" />
      <HandoffRelay
        steps={normalizedRuns.flatMap((r) => r.steps as LiveRunStep[])}
        allDone={normalizedRuns.every((r) => !r.active)}
      />
      {streamError && (
        <div
          role="alert"
          data-live-stream-error="true"
          className="flex flex-wrap items-center justify-between gap-2 rounded-sm border border-hairline bg-status-stopped-bg px-3 py-2 text-xs text-status-stopped-fg"
        >
          <span className="flex min-w-0 items-center gap-1.5 [overflow-wrap:anywhere]">
            <AlertTriangle className="size-3.5 shrink-0" strokeWidth={1.5} aria-hidden />
            <span>{streamError}</span>
          </span>
          {onRetrySync && (
            <Button
              type="button"
              size="xs"
              variant="outline"
              data-action="retry-live-sync"
              disabled={retryingSync}
              className="max-md:min-h-11 gap-1 bg-surface text-ink"
              onClick={() => void handleRetrySync()}
            >
              <RefreshCw className={retryingSync ? "size-3 motion-safe:animate-spin" : "size-3"} strokeWidth={1.5} aria-hidden />
              {retryingSync ? "Syncing…" : "Retry sync"}
            </Button>
          )}
        </div>
      )}
      {normalizedRuns.map((run, runIdx) => {
        const runSteps = run.steps as LiveRunStep[];
        const runningBranches = runSteps.filter((st) => st.status === "running").length;
        const activeStep = runSteps.find((st) => st.status === "running");
        const doneStepsCount = runSteps.filter((st) => st.status === "done").length;
        const progressPct =
          runSteps.length === 0
            ? 14
            : Math.min(96, Math.max(18, Math.round(((doneStepsCount + (runningBranches > 0 ? 0.5 : 0)) / Math.max(runSteps.length, 1)) * 100)));
        const isRunCancelling =
          Boolean(cancellingRunIds?.[run.run_id]) || (runIdx === 0 && cancelling && normalizedRuns.length === 1);
        const tokenPreview =
          tokenPreviewByRun[run.run_id] ||
          (normalizedRuns.length === 1
            ? tokenPreviewByRun.__default__ || Object.values(tokenPreviewByRun)[0] || ""
            : "");
        const desktopPreview =
          desktopPreviewByRun[run.run_id] ||
          (normalizedRuns.length === 1
            ? desktopPreviewByRun.__default__ || Object.values(desktopPreviewByRun)[0]
            : undefined);
        const latestStep = activeStep || runSteps[runSteps.length - 1];
        const latestSavedFile = latestStep ? savedFile(latestStep.tool, latestStep.raw) : "";
        const baseTitle =
          run.routine_name ||
          (run.task && run.task !== "Active run" ? run.task : simpleMode ? "Your teammate is working right now" : "Agent is working on it");
        const displayTitle = simpleMode
          ? activeStep
            ? liveStepNarration(activeStep.tool, activeStep.raw, activeStep.plugin_name, "running")
            : runSteps.length > 0 && doneStepsCount === runSteps.length
              ? "Putting your answer together…"
              : run.task && run.task !== "Active run" && run.task !== "Agent is working on it"
                ? run.task
                : "Your teammate is working right now"
          : baseTitle;
        const previewCaption =
          desktopPreview?.summary ||
          (desktopPreview?.window_title ? `Screen: ${desktopPreview.window_title}` : "") ||
          (latestSavedFile ? `Working on file: ${latestSavedFile}` : "") ||
          (latestStep
            ? liveStepNarration(latestStep.tool, latestStep.label || latestStep.raw, latestStep.plugin_name, latestStep.status)
            : "Getting everything ready for you…");
        const previewImgSrc = desktopPreview?.image_base64
          ? desktopPreview.image_base64.startsWith("data:")
            ? desktopPreview.image_base64
            : `data:${desktopPreview.mime_type || "image/png"};base64,${desktopPreview.image_base64}`
          : desktopPreview?.screenshot_url || "";
        const sourceBadge =
          run.kind === "routine" || run.routine_id
            ? "Scheduled"
            : run.kind === "pipeline"
              ? "Pipeline"
              : normalizedRuns.length > 1
                ? "Chat"
                : null;

        return (
          <div
            key={run.run_id || `run-${runIdx}`}
            data-live-run={run.run_id}
            className={runIdx > 0 ? "flex min-w-0 flex-col gap-2.5 border-t border-hairline pt-3" : "flex min-w-0 flex-col gap-2.5"}
          >
            {simpleMode && runIdx === 0 && (
              <div className="flex items-center justify-between gap-2 text-xs font-medium text-ink-2">
                <span>Your teammate is working right now</span>
              </div>
            )}
            <div aria-hidden className="h-0.5 w-full overflow-hidden rounded-full bg-track">
              <div
                className="h-full w-full origin-left rounded-full bg-blue motion-safe:transition-transform motion-safe:duration-300"
                style={{ transform: `scaleX(${(progressPct / 100).toFixed(3)})` }}
              />
            </div>
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex min-w-0 flex-wrap items-center gap-2">
                <Loader2 className="size-3.5 shrink-0 text-blue motion-safe:animate-spin" strokeWidth={1.75} aria-hidden />
                {runIdx === 0 && normalizedRuns.length === 1 ? (
                  <TextShimmer as="span" className="min-w-0 max-w-full text-sm font-medium [overflow-wrap:anywhere]">
                    {displayTitle}
                  </TextShimmer>
                ) : (
                  <span className="truncate text-sm font-medium text-ink [overflow-wrap:anywhere]">
                    {displayTitle}
                  </span>
                )}
                {sourceBadge && (
                  <span className="rounded-chip border border-hairline bg-board/60 px-2 py-0.5 text-xs text-ink-2">
                    {sourceBadge}
                  </span>
                )}
                {runIdx === 0 && streamMode && (
                  <span className="rounded-chip bg-track px-2 py-0.5 text-xs text-ink-2">
                    {simpleMode
                      ? streamMode === "sse"
                        ? "Live"
                        : "Syncing"
                      : streamMode.toUpperCase()}
                  </span>
                )}
                {runningBranches > 1 && (
                  <span
                    data-live-parallel-branches={runningBranches}
                    className="inline-flex items-center gap-1 rounded-chip border border-hairline bg-board/60 px-2 py-0.5 text-xs text-ink-2"
                  >
                    <GitBranch className="size-3 text-icon" strokeWidth={1.5} aria-hidden />
                    {runningBranches} parallel
                  </span>
                )}
              </div>
              <div className="flex shrink-0 items-center gap-2">
                <span className="mono flex items-center gap-1 text-xs text-ink-2">
                  <Clock className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden />
                  <LiveElapsedClock startedMs={run.started_ms || startedMs} serverElapsedMs={run.elapsed_ms ?? elapsedMs} />
                </span>
                <Button
                  id={runIdx === 0 ? "cancel-run-btn" : undefined}
                  type="button"
                  size="xs"
                  variant="outline"
                  data-action="cancel-live-run"
                  data-run-id={run.run_id}
                  aria-label={`Stop ${displayTitle}`}
                  disabled={isRunCancelling}
                  onClick={() => triggerCancel(run.run_id)}
                  className="max-md:min-h-11 gap-1.5"
                >
                  <Square className="size-3" strokeWidth={1.75} aria-hidden />
                  {isRunCancelling ? "Stopping…" : "Stop"}
                </Button>
              </div>
            </div>

            {runSteps.length > 0 && (
              <ul className="flex flex-col gap-1.5 border-t border-hairline pt-2.5 text-sm">
                {runSteps.map((st, idx) => {
                  const childItems =
                    st.child_items ??
                    (st.step_id ? childItemsByKey[`${run.run_id}:${st.step_id}`] ?? childItemsByKey[st.step_id] : undefined) ??
                    (st.id ? childItemsByKey[`${run.run_id}:${st.id}`] ?? childItemsByKey[st.id] : undefined);
                  const childTotal = childItems?.length ?? 0;
                  const childDone = childItems?.filter((c) => c.status === "ok").length ?? 0;
                  const stepText = simpleMode
                    ? liveStepNarration(st.tool, st.label || st.raw, st.plugin_name, st.status)
                    : st.label || toolLabel(st.tool, undefined, st.raw) || st.raw;
                  const appBadge = st.plugin_name || (simpleMode ? friendlyModeLabel(st.mode) : "");
                  return (
                    <li key={(st.id || "step") + idx} className="flex min-w-0 items-center justify-between gap-2">
                      <span className="flex min-w-0 items-center gap-2 text-ink">
                        {st.status === "error" ? (
                          <XCircle className="size-3.5 shrink-0 text-dot-red" strokeWidth={1.75} aria-hidden />
                        ) : st.status === "done" ? (
                          <Check className="size-3.5 shrink-0 text-dot-green" strokeWidth={1.75} aria-hidden />
                        ) : (
                          <Loader2 className="size-3.5 shrink-0 text-blue motion-safe:animate-spin" strokeWidth={1.75} aria-hidden />
                        )}
                        <span className="truncate">{stepText}</span>
                        {simpleMode && appBadge && (
                          <span className="shrink-0 rounded-chip border border-hairline bg-board/60 px-2 py-0.5 text-xs text-ink-2">
                            {appBadge}
                          </span>
                        )}
                        {childTotal > 0 && (
                          <span className="mono shrink-0 rounded-chip border border-hairline bg-board/60 px-1.5 py-0.5 text-xs text-ink-2">
                            {childDone}/{childTotal}
                          </span>
                        )}
                      </span>
                      {typeof st.elapsed_ms === "number" && st.elapsed_ms > 0 && (
                        <span className="mono shrink-0 text-xs text-ink-3">{fmtElapsed(st.elapsed_ms)}</span>
                      )}
                    </li>
                  );
                })}
              </ul>
            )}

            {(simpleMode || Boolean(desktopPreview)) && (
              <div
                data-live-work-preview="true"
                className="flex flex-col gap-2 rounded-sm border border-hairline bg-board/50 px-3 py-2.5"
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="inline-flex items-center gap-1.5 text-xs font-medium text-ink">
                    {desktopPreview ? (
                      <Monitor className="size-3.5 text-blue" strokeWidth={1.5} aria-hidden />
                    ) : (
                      <Eye className="size-3.5 text-blue" strokeWidth={1.5} aria-hidden />
                    )}
                    <span>Live Work Preview</span>
                  </span>
                  {desktopPreview?.action && (
                    <span className="rounded-chip border border-hairline bg-surface px-2 py-0.5 text-xs text-ink-2">
                      {desktopPreview.action.replace(/_/g, " ")}
                    </span>
                  )}
                </div>
                <p className="min-w-0 text-xs leading-5 text-ink-2 [overflow-wrap:anywhere]">
                  {previewCaption}
                </p>
                {previewImgSrc && (
                  <div className="overflow-hidden rounded-sm border border-hairline bg-surface">
                    <img
                      src={previewImgSrc}
                      alt={desktopPreview?.window_title ? `Live preview of ${desktopPreview.window_title}` : "Live teammate screen preview"}
                      className="max-h-48 w-full object-contain"
                    />
                  </div>
                )}
              </div>
            )}

            {tokenPreview && (
              <div
                id={runIdx === 0 ? "live-token-delta-preview" : undefined}
                data-live-token-delta="true"
                className={
                  simpleMode
                    ? "max-h-40 overflow-y-auto border-t border-hairline pt-2.5 text-sm leading-6 text-ink whitespace-pre-wrap break-words"
                    : "max-h-32 overflow-y-auto border-t border-hairline pt-2.5 text-xs leading-5 text-ink-2 whitespace-pre-wrap break-words"
                }
              >
                {tokenPreview}
              </div>
            )}
          </div>
        );
      })}
    </div>
  );
}
