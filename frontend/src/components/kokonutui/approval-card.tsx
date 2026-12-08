// Adapted from Kokonut UI "AI Tool Approval" (MIT, see THIRD-PARTY-LICENSES/kokonutui-LICENSE.txt):
// the card layout and the press-and-hold confirm for destructive actions, on Ergon tokens.
import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import type { LucideIcon } from "lucide-react";
import { Button } from "@/components/ui/button";

const HOLD_MS = 900;

function HoldButton({ label, onConfirm, disabled }: { label: string; onConfirm: () => void; disabled: boolean }) {
  const [holding, setHolding] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const stop = () => {
    clearTimeout(timer.current);
    setHolding(false);
  };
  const start = () => {
    clearTimeout(timer.current);
    setHolding(true);
    timer.current = setTimeout(() => {
      setHolding(false);
      onConfirm();
    }, HOLD_MS);
  };
  useEffect(() => () => clearTimeout(timer.current), []);
  return (
    <button
      type="button"
      disabled={disabled}
      aria-label={`${label}. Press and hold to confirm`}
      className="relative h-11 flex-1 select-none overflow-hidden rounded-lg border border-red-700/30 bg-surface text-sm font-medium text-red-700 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring disabled:opacity-60 dark:text-red-300"
      onPointerDown={(e) => e.button === 0 && start()}
      onPointerUp={stop}
      onPointerLeave={stop}
      onPointerCancel={stop}
      onBlur={stop}
      onContextMenu={(e) => e.preventDefault()}
      onKeyDown={(e) => {
        if ((e.key === " " || e.key === "Enter") && !e.repeat) {
          e.preventDefault();
          start();
        }
      }}
      onKeyUp={stop}
    >
      {label}
      <span
        aria-hidden="true"
        className="absolute inset-0 flex items-center justify-center bg-red-700 text-white motion-reduce:transition-none"
        style={{
          clipPath: holding ? "inset(0 0 0 0)" : "inset(0 100% 0 0)",
          transition: `clip-path ${holding ? HOLD_MS : 200}ms ${holding ? "linear" : "var(--ease-house)"}`,
        }}
      >
        Keep holding
      </span>
    </button>
  );
}

export function ApprovalCard({
  icon: Icon,
  title,
  detail,
  yes,
  no,
  hold,
  onYes,
  onNo,
  choices,
  onPick,
  children,
}: {
  icon: LucideIcon;
  title: string;
  detail: string;
  yes: string;
  no: string;
  /** Destructive: the yes button needs a press and hold. */
  hold?: boolean;
  onYes: () => Promise<void>;
  onNo: () => Promise<void>;
  /** A question with named answers: one button per answer instead of a single yes. */
  choices?: string[];
  onPick?: (choice: string) => Promise<void>;
  children?: ReactNode;
}) {
  const titleId = useId();
  const [busy, setBusy] = useState(false);
  const run = (fn: () => Promise<void>) => {
    setBusy(true);
    void fn().finally(() => setBusy(false));
  };
  return (
    <section aria-labelledby={titleId} className="rounded-xl border-2 border-[var(--dot-amber)] bg-surface p-4 shadow-card">
      <div className="flex items-start gap-3">
        <span className="grid size-9 shrink-0 place-items-center rounded-lg bg-board">
          <Icon className="size-4.5 text-ink" strokeWidth={1.5} aria-hidden="true" />
        </span>
        <div className="min-w-0 flex-1">
          <h3 id={titleId} className="text-ui font-medium text-ink">{title}</h3>
          <p className="mt-0.5 whitespace-pre-line break-words text-sm text-ink-2 [overflow-wrap:anywhere]">{detail}</p>
        </div>
      </div>
      {children}
      {choices?.length && onPick ? (
        // Named answers read as a list, each on its own line with its words wrapping; walking away is a quiet "Not now".
        <div className="mt-3 flex flex-col gap-2">
          {choices.map((c) => (
            <Button key={c} size="xl" variant="outline" className="h-auto min-h-11 w-full justify-start whitespace-normal py-2.5 text-left text-sm sm:h-auto sm:text-sm" disabled={busy} onClick={() => run(() => onPick(c))}>{c}</Button>
          ))}
          <Button size="sm" variant="ghost" className="self-start text-ink-2" disabled={busy} onClick={() => run(onNo)}>Not now</Button>
        </div>
      ) : (
        <div className="mt-3 flex gap-2">
          {hold ? (
            <HoldButton label={yes} disabled={busy} onConfirm={() => run(onYes)} />
          ) : (
            <Button size="xl" className="h-11 flex-1 text-sm sm:h-11 sm:text-sm" disabled={busy} onClick={() => run(onYes)}>{yes}</Button>
          )}
          <Button size="xl" variant="outline" className="h-11 flex-1 text-sm sm:h-11 sm:text-sm" disabled={busy} onClick={() => run(onNo)}>{no}</Button>
        </div>
      )}
    </section>
  );
}
