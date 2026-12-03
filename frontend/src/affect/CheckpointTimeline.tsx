import { AlertTriangle, Check, Circle, GitBranch, RotateCcw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import { cn } from "@/lib/utils";
import { savedFile, toolLabel } from "@/lib/words";

export type TimelineNode = {
  id: string;
  label: string;
  toolName?: string;
  raw: string;
  filePath?: string;
  status: "done" | "active" | "failed" | "pending";
};

function parseStepString(raw: string, idx: number): TimelineNode {
  const safe = String(raw ?? "");
  const nl = safe.indexOf("\n");
  const head = nl < 0 ? safe : safe.slice(0, nl);
  const body = nl < 0 ? "" : safe.slice(nl + 1);
  const m = /^Tool: (\S+)(?: \(via ([^)]+)\))?$/.exec(head);
  const toolName = m ? m[1] : "";
  const label = (m && toolLabel(m[1], m[2], body)) || head;
  const filePath = toolName ? savedFile(toolName, body) : "";
  const lower = safe.toLowerCase();
  const status: TimelineNode["status"] =
    lower.includes("error:") || lower.includes("failed")
      ? "failed"
      : "done";
  return {
    id: `cp-${idx}`,
    label,
    toolName: toolName || undefined,
    raw: safe,
    filePath: filePath || undefined,
    status,
  };
}

/**
 * affectUI-inspired Checkpoints & Rewind timeline for Ergon finished & active tool runs.
 * Preserves full step text while adding a classical vertical stem, file shortcuts, and Rewind.
 */
export function CheckpointTimeline({
  steps,
  onOpenFile,
  onRevise,
}: {
  steps: string[];
  onOpenFile?: (path: string) => void;
  onRevise?: (prompt: string) => void;
}) {
  const nodes = steps.map(parseStepString);
  if (nodes.length === 0) return null;

  return (
    <ol
      data-checkpoint-timeline
      className="flex flex-col gap-0 rounded-card border border-hairline bg-surface px-3.5 py-2.5"
    >
      {nodes.map((node, idx) => {
        const isLast = idx === nodes.length - 1;
        return (
          <li key={node.id} className="group relative flex gap-2.5 pb-2.5 last:pb-0">
            <div className="flex flex-col items-center pt-0.5" aria-hidden>
              <span className="grid size-5 shrink-0 place-items-center rounded-full border border-hairline bg-board">
                {node.status === "active" ? (
                  <Spinner className="size-3 text-blue" />
                ) : node.status === "failed" ? (
                  <AlertTriangle className="size-3 text-status-stopped-fg" strokeWidth={1.75} />
                ) : node.status === "pending" ? (
                  <Circle className="size-3 text-ink-2" strokeWidth={1.5} />
                ) : (
                  <Check className="size-3 text-dot-green" strokeWidth={2} />
                )}
              </span>
              {!isLast && <span className="mt-1 min-h-3 w-px flex-1 bg-hairline" />}
            </div>

            <div className="min-w-0 flex-1 flex-col gap-1.5">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex min-w-0 flex-wrap items-center gap-1.5">
                  <span className="text-sm font-medium text-ink">{node.label}</span>
                  {node.toolName && (
                    <span className="mono rounded-chip bg-track px-2 py-0.5 text-xs text-ink-2">
                      {node.toolName}
                    </span>
                  )}
                  {node.status === "failed" && (
                    <span className="inline-flex items-center gap-1 rounded-chip bg-status-stopped-bg px-1.5 py-0.5 text-xs text-status-stopped-fg">
                      <GitBranch className="size-3" strokeWidth={1.75} aria-hidden />Retry
                    </span>
                  )}
                </div>

                <div className="flex flex-wrap items-center gap-1.5">
                  {node.filePath && onOpenFile && (
                    <Button
                      type="button"
                      size="xs"
                      variant="outline"
                      aria-label={`Inspect ${node.filePath}`}
                      className="min-h-7 min-w-7 rounded-chip bg-surface text-xs text-ink max-md:min-h-11"
                      onClick={() => onOpenFile(node.filePath!)}
                    >
                      <span className="mono max-w-[180px] truncate">{node.filePath}</span>
                    </Button>
                  )}
                  {onRevise && (
                    <Button
                      type="button"
                      size="xs"
                      variant="ghost"
                      aria-label={`Revise from step ${idx + 1}: ${node.label}`}
                      className={cn(
                        "min-h-7 min-w-7 gap-1 text-xs text-ink-2 hover:text-ink max-md:min-h-11",
                        "opacity-100 sm:opacity-0 sm:group-hover:opacity-100 sm:group-focus-within:opacity-100 transition-opacity duration-(--dur-press)",
                      )}
                      onClick={() =>
                        onRevise(
                          `Revise starting from step ${idx + 1} (${node.label}${node.filePath ? ` on ${node.filePath}` : ""}): `,
                        )
                      }
                    >
                      <RotateCcw className="size-3" strokeWidth={1.5} aria-hidden />
                      <span>Rewind</span>
                    </Button>
                  )}
                </div>
              </div>

              <pre className="mt-1 whitespace-pre-wrap break-words rounded-sm bg-board px-2.5 py-1.5 font-mono text-xs text-ink-2">
                {node.raw}
              </pre>
            </div>
          </li>
        );
      })}
    </ol>
  );
}
