/**
 * Clean-room countable task cadence bar for Ergon's Today brief.
 * Renders proportional 10px state squares driven strictly by real task/approval counts
 * (zero decorative charts; screen readers get exact figures from the summary strip above).
 */
export function TaskUnitStrip({
  finished,
  waiting,
  stopped,
  files,
}: {
  finished: number;
  waiting: number;
  stopped: number;
  files: number;
}) {
  const total = finished + waiting + stopped;
  if (total === 0) return null;

  const cap = 48;
  const units: Array<{ key: string; cls: string; title: string }> = [];
  const push = (count: number, prefix: string, cls: string, title: string) => {
    for (let i = 0; i < count && units.length < cap; i++) {
      units.push({ key: `${prefix}-${i}`, cls, title });
    }
  };
  push(finished, "fin", "bg-dot-green", "Finished");
  push(waiting, "wait", "bg-dot-amber", "Waiting");
  push(stopped, "stop", "bg-dot-red", "Stopped");
  const overflow = Math.max(0, total - units.length);

  return (
    <div
      data-task-unit-strip
      data-saved-files={files}
      className="mt-1.5 flex flex-wrap items-center gap-1.5 rounded-sm border border-hairline bg-board/55 px-2.5 py-2"
    >
      <div aria-hidden="true" className="flex flex-wrap items-center gap-1">
        {units.map((u) => (
          <span key={u.key} title={u.title} className={`h-2.5 w-2.5 rounded-[2px] ${u.cls}`} />
        ))}
      </div>
      {overflow > 0 && <span className="font-mono text-xs tabular-nums text-ink-2">+{overflow}</span>}
    </div>
  );
}
