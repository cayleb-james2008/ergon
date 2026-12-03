import { useCallback, useEffect, useId, useRef, useState } from "react";
import { Check, ChevronDown, Lock, ShieldAlert, ShieldCheck, Zap } from "lucide-react";
import { AnimatePresence, m, useReducedMotion } from "motion/react";
import { Badge } from "@/components/ui/badge";
import useClickOutside from "@/hooks/useClickOutside";
import { cn } from "@/lib/utils";
import { instant, reveal } from "@/motion";

export type AutonomyLevel = "always_ask" | "if_risky" | "full_auto";

export const AUTONOMY_META: Record<
  AutonomyLevel,
  {
    id: AutonomyLevel;
    label: string;
    shortLabel: string;
    summary: string;
  }
> = {
  always_ask: {
    id: "always_ask",
    label: "Always ask",
    shortLabel: "Ask",
    summary: "Pauses for approval before external deliveries, MCP calls, or workflow publishes.",
  },
  if_risky: {
    id: "if_risky",
    label: "If risky",
    shortLabel: "If risky",
    summary: "Reads and drafts autonomously; stops at delivery, budget, and delete gates.",
  },
  full_auto: {
    id: "full_auto",
    label: "Full auto",
    shortLabel: "Auto",
    summary: "Runs routine steps and connectors freely while keeping file deletes & budget caps locked.",
  },
};

const LEVELS: readonly AutonomyLevel[] = ["always_ask", "if_risky", "full_auto"];

type CapabilityRow = {
  id: string;
  label: string;
  risk: "safe" | "risky" | "destructive";
  locked?: boolean;
};

const CAPABILITIES: readonly CapabilityRow[] = [
  { id: "read-workspace", label: "Read workspace & memory", risk: "safe" },
  { id: "draft-deliverables", label: "Draft docs, sheets & briefs", risk: "safe" },
  { id: "outbound-delivery", label: "Outbound webhook / email delivery", risk: "risky" },
  { id: "mcp-tools", label: "External MCP tool calls", risk: "risky" },
  { id: "publish-workflow", label: "Publish reusable workflow", risk: "risky" },
  { id: "delete-files", label: "Delete workspace files", risk: "destructive", locked: true },
  { id: "budget-cap", label: "Exceed retainer budget cap", risk: "destructive", locked: true },
];

const STORAGE_KEY = "ergon-autonomy";

function readStoredAutonomy(): AutonomyLevel {
  try {
    const v = localStorage.getItem(STORAGE_KEY);
    if (v === "always_ask" || v === "if_risky" || v === "full_auto") return v;
  } catch { /* ignore */ }
  return "if_risky";
}

export function useAutonomyLevel(): [AutonomyLevel, (next: AutonomyLevel) => void] {
  const [level, setLevelState] = useState<AutonomyLevel>(readStoredAutonomy);

  const setLevel = useCallback((next: AutonomyLevel) => {
    setLevelState(next);
    try {
      localStorage.setItem(STORAGE_KEY, next);
    } catch { /* ignore */ }
  }, []);

  return [level, setLevel];
}

function LevelIcon({ level, className }: { level: AutonomyLevel; className?: string }) {
  if (level === "full_auto") return <Zap className={className} strokeWidth={1.75} aria-hidden />;
  if (level === "if_risky") return <ShieldAlert className={className} strokeWidth={1.75} aria-hidden />;
  return <ShieldCheck className={className} strokeWidth={1.75} aria-hidden />;
}

export function AutonomyTriggerButton({
  value,
  open,
  controlsId,
  onClick,
}: {
  value: AutonomyLevel;
  open?: boolean;
  controlsId?: string;
  onClick?: () => void;
}) {
  const meta = AUTONOMY_META[value];
  return (
    <button
      type="button"
      data-autonomy-trigger
      data-autonomy-level={value}
      aria-expanded={open}
      aria-controls={controlsId}
      aria-haspopup="dialog"
      aria-label={`Agent autonomy: ${meta.label}`}
      onClick={onClick}
      className={cn(
        "focus-ring inline-flex min-h-8 min-w-8 shrink-0 cursor-pointer items-center gap-1.5 rounded-full border border-hairline bg-surface px-2.5 py-1 text-xs font-medium text-ink-2 motion-safe:transition-[background-color,border-color,color,transform] motion-safe:duration-(--dur-press) motion-safe:ease-(--ease-house) hover:bg-board hover:text-ink active:scale-[0.98] max-md:min-h-11 max-md:px-3",
        value === "full_auto" && "border-blue/40 text-ink",
      )}
    >
      <LevelIcon
        level={value}
        className={cn(
          "size-3.5 shrink-0",
          value === "full_auto"
            ? "text-dot-amber"
            : value === "if_risky"
              ? "text-blue"
              : "text-dot-green",
        )}
      />
      <span>{meta.label}</span>
      <ChevronDown
        className={cn(
          "size-3.5 shrink-0 text-icon motion-safe:transition-transform motion-safe:duration-(--dur-swap) motion-safe:ease-(--ease-house)",
          open && "rotate-180",
        )}
        strokeWidth={1.75}
        aria-hidden
      />
    </button>
  );
}

export function AutonomyDial({
  value,
  onChange,
}: {
  value: AutonomyLevel;
  onChange: (next: AutonomyLevel) => void;
}) {
  const reduced = useReducedMotion();
  const meta = AUTONOMY_META[value];

  return (
    <div className="flex flex-col gap-2 text-ink">
      <div className="flex items-start justify-between gap-2">
        <div>
          <h3 className="text-sm font-medium text-ink">Agent Autonomy</h3>
          <p className="text-xs leading-snug text-ink-2">{meta.summary}</p>
        </div>
        <Badge variant="outline" className="shrink-0 text-xs font-medium text-ink-2">
          {meta.shortLabel}
        </Badge>
      </div>

      {/* Classical 3-tier dial */}
      <div
        role="radiogroup"
        aria-label="Autonomy level"
        className="grid grid-cols-3 gap-1 rounded-chip border border-hairline bg-board p-1"
      >
        {LEVELS.map((lvl) => {
          const active = value === lvl;
          return (
            <button
              key={lvl}
              type="button"
              role="radio"
              aria-checked={active}
              data-autonomy-option={lvl}
              onClick={() => onChange(lvl)}
              className={cn(
                "focus-ring relative flex min-h-8 min-w-8 cursor-pointer items-center justify-center gap-1 rounded-sm border px-2 py-1 text-xs font-medium transition-[background-color,color,border-color] duration-(--dur-press) ease-(--ease-house) max-md:min-h-11",
                active
                  ? "border-hairline bg-surface text-ink shadow-card"
                  : "border-transparent text-ink-2 hover:text-ink",
              )}
            >
              <LevelIcon level={lvl} className="size-3.5 shrink-0" />
              <span className="truncate">{AUTONOMY_META[lvl].label}</span>
            </button>
          );
        })}
      </div>

      <div className="classical-rule" aria-hidden />

      {/* Live capability consequence matrix */}
      <div className="flex flex-col gap-1" aria-label="Capability consequences">
        {CAPABILITIES.map((cap) => {
          const autoRuns =
            !cap.locked &&
            (value === "full_auto" || (value === "if_risky" && cap.risk === "safe"));
          return (
            <div
              key={cap.id}
              className="flex items-center justify-between gap-2 rounded-sm border border-hairline/70 bg-board/55 px-2.5 py-1 text-xs"
            >
              <div className="flex min-w-0 items-center gap-1.5">
                {cap.locked ? (
                  <Lock className="size-3.5 shrink-0 text-status-stopped-fg" strokeWidth={1.75} aria-hidden />
                ) : autoRuns ? (
                  <Check className="size-3.5 shrink-0 text-dot-green" strokeWidth={2} aria-hidden />
                ) : (
                  <ShieldAlert className="size-3.5 shrink-0 text-dot-amber" strokeWidth={1.75} aria-hidden />
                )}
                <span className="truncate text-ink">{cap.label}</span>
                {cap.risk === "risky" && (
                  <Badge variant="outline" className="shrink-0 border-dot-amber/40 text-xs text-ink-2">
                    Risky
                  </Badge>
                )}
                {cap.risk === "destructive" && (
                  <Badge variant="outline" className="shrink-0 border-status-stopped-fg/35 text-xs text-status-stopped-fg">
                    Destructive
                  </Badge>
                )}
              </div>
              <m.span
                key={`${cap.id}-${cap.locked ? "locked" : autoRuns ? "auto" : "ask"}`}
                initial={reduced ? false : { opacity: 0.4, y: 2 }}
                animate={{ opacity: 1, y: 0 }}
                transition={reduced ? instant : reveal}
                className={cn(
                  "shrink-0 text-xs font-medium",
                  cap.locked
                    ? "text-status-stopped-fg"
                    : autoRuns
                      ? "text-pill-active-fg"
                      : "text-ink-2",
                )}
              >
                {cap.locked ? "Always asks" : autoRuns ? "Runs on its own" : "Asks you first"}
              </m.span>
            </div>
          );
        })}
      </div>
    </div>
  );
}

/**
 * Self-contained accessible popover button + panel for the Composer footer.
 */
export function AutonomyControl({
  value,
  onChange,
}: {
  value: AutonomyLevel;
  onChange: (next: AutonomyLevel) => void;
}) {
  const [open, setOpen] = useState(false);
  const [openBelow, setOpenBelow] = useState(false);
  const reduced = useReducedMotion();
  const wrapRef = useRef<HTMLDivElement>(null);
  const dialogId = useId();

  useClickOutside(wrapRef as React.RefObject<HTMLElement>, () => {
    if (open) setOpen(false);
  });

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setOpen(false);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open]);

  const handleToggle = () => {
    if (!open) {
      const rect = wrapRef.current?.getBoundingClientRect();
      const spaceAbove = rect?.top ?? 600;
      const spaceBelow = rect ? window.innerHeight - rect.bottom : 300;
      setOpenBelow(spaceBelow >= 340 ? spaceAbove < 540 : spaceBelow > spaceAbove);
    }
    setOpen((v) => !v);
  };

  return (
    <div ref={wrapRef} className="relative inline-flex">
      <AutonomyTriggerButton
        value={value}
        open={open}
        controlsId={open ? dialogId : undefined}
        onClick={handleToggle}
      />
      <AnimatePresence>
        {open && (
          <m.div
            id={dialogId}
            role="dialog"
            aria-label="Agent autonomy controls"
            data-glass-panel
            data-autonomy-dialog
            initial={reduced ? { opacity: 1 } : { opacity: 0, y: openBelow ? -6 : 6, scale: 0.98 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={reduced ? { opacity: 0 } : { opacity: 0, y: openBelow ? -4 : 4, scale: 0.98 }}
            transition={reduced ? instant : reveal}
            className={cn(
              "absolute left-0 z-40 w-80 max-w-[92dvw] sm:w-[360px] max-h-[min(420px,calc(100dvh-2rem))] overflow-y-auto rounded-card border border-hairline bg-surface p-3 shadow-lift",
              openBelow ? "top-full mt-2" : "bottom-full mb-2",
            )}
          >
            <AutonomyDial value={value} onChange={onChange} />
          </m.div>
        )}
      </AnimatePresence>
    </div>
  );
}
