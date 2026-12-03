import type { ReactNode } from "react";
import { ShieldCheck } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { cn } from "@/lib/utils";

export function riskBadgeText(kind?: string, severity?: string): {
  label: string;
  tone: "destructive" | "risky" | "review";
} {
  if (severity === "critical" || kind === "security_delete" || kind === "delete") {
    return { label: "Destructive", tone: "destructive" };
  }
  if (kind === "connector_delivery" || kind === "mcp_tool_call" || kind === "budget_gate") {
    return { label: "Risky", tone: "risky" };
  }
  return { label: "Review", tone: "review" };
}

/**
 * Shared classical glass frame for pending human approvals across Chat and Today.
 */
export function ApprovalGateCard({
  riskLabel = "Review",
  riskTone = "review",
  title,
  headerSlot,
  children,
  className,
}: {
  riskLabel?: string;
  riskTone?: "destructive" | "risky" | "review";
  title?: string;
  headerSlot?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section
      data-approval-gate
      data-glass-panel
      className={cn(
        "classical-card flex flex-col gap-3 rounded-card border border-hairline bg-surface p-4 shadow-card",
        className,
      )}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <Badge
            variant="outline"
            className={cn(
              "shrink-0 text-xs font-medium",
              riskTone === "destructive"
                ? "border-status-stopped-fg/40 bg-status-stopped-bg text-status-stopped-fg"
                : riskTone === "risky"
                  ? "border-dot-amber/40 bg-pill-warn-bg text-pill-warn-fg"
                  : "border-hairline bg-board text-ink-2",
            )}
          >
            {riskLabel}
          </Badge>
          {title && <span className="min-w-0 truncate text-sm font-medium text-ink">{title}</span>}
        </div>
        {headerSlot}
      </div>
      {children}
    </section>
  );
}

/**
 * Calm Renaissance clear state when zero decisions await approval.
 * Preserves the exact copy checked by E2E and human readers.
 */
export function ApprovalClearState() {
  return (
    <div
      data-approval-clear
      className="classical-card flex items-center gap-2.5 rounded-card border border-hairline bg-surface px-4 py-3 text-sm text-ink-2"
    >
      <ShieldCheck className="size-4 shrink-0 text-dot-green" strokeWidth={1.75} aria-hidden />
      <p className="min-w-0">
        Nothing waits on you. Your agent asks here before it deletes anything.
      </p>
    </div>
  );
}
