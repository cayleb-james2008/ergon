// ConfirmMorph: inline confirmation morph using the single @/motion preset table and COSS Button.
import { useState, type ReactNode } from "react";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { Check, CircleAlert, LoaderCircle } from "lucide-react";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import * as preset from "@/motion";

export type ConfirmMorphState = "idle" | "confirming" | "pending" | "done" | "error";

export interface ConfirmMorphProps {
  label: ReactNode;
  icon?: ReactNode;
  prompt?: ReactNode;
  confirmLabel?: string;
  cancelLabel?: string;
  pendingLabel?: string;
  doneLabel?: string;
  errorLabel?: string;
  tone?: "danger" | "neutral";
  onConfirm?: () => void | Promise<unknown>;
  disabled?: boolean;
  className?: string;
  size?: "xs" | "sm" | "default";
}

export function ConfirmMorph({
  label,
  icon,
  prompt,
  confirmLabel = "Confirm",
  cancelLabel = "Cancel",
  pendingLabel = "Working",
  doneLabel = "Completed",
  errorLabel = "Could not finish",
  tone = "danger",
  onConfirm,
  disabled = false,
  className,
  size = "sm",
}: ConfirmMorphProps) {
  const reduced = useReducedMotion();
  const [state, setState] = useState<ConfirmMorphState>("idle");
  const transition = reduced ? preset.instant : preset.glide;

  const handleConfirm = async () => {
    setState("pending");
    try {
      await onConfirm?.();
      setState("done");
      window.setTimeout(() => setState("idle"), 2600);
    } catch {
      setState("error");
      window.setTimeout(() => setState("idle"), 3200);
    }
  };

  return (
    <motion.div
      layout
      transition={transition}
      className={cn("inline-flex items-center gap-1.5", className)}
    >
      <AnimatePresence mode="popLayout" initial={false}>
        {state === "idle" && (
          <motion.div
            key="idle"
            initial={reduced ? false : { opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={reduced ? undefined : { opacity: 0 }}
            transition={reduced ? preset.instant : preset.reveal}
          >
            <Button
              variant={tone === "danger" ? "destructive-outline" : "outline"}
              size={size}
              disabled={disabled}
              onClick={() => setState("confirming")}
            >
              {icon}
              <span>{label}</span>
            </Button>
          </motion.div>
        )}

        {state === "confirming" && (
          <motion.div
            key="confirming"
            initial={reduced ? false : { opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={reduced ? undefined : { opacity: 0 }}
            transition={reduced ? preset.instant : preset.reveal}
            className="inline-flex flex-wrap items-center gap-1.5 rounded-lg border border-hairline bg-board px-2 py-1"
          >
            <span className="px-1 text-xs font-medium text-ink">{prompt ?? `${String(label)}?`}</span>
            <Button variant="ghost" size="xs" onClick={() => setState("idle")}>
              {cancelLabel}
            </Button>
            <Button
              variant={tone === "danger" ? "destructive" : "default"}
              size="xs"
              onClick={() => void handleConfirm()}
            >
              {confirmLabel}
            </Button>
          </motion.div>
        )}

        {state === "pending" && (
          <motion.div
            key="pending"
            initial={reduced ? false : { opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={reduced ? undefined : { opacity: 0 }}
            transition={reduced ? preset.instant : preset.reveal}
            className="inline-flex items-center gap-1.5 rounded-lg border border-hairline bg-board px-2.5 py-1 text-xs font-medium text-ink-2"
          >
            <LoaderCircle className="size-3.5 animate-spin motion-reduce:animate-none" strokeWidth={1.5} aria-hidden="true" />
            <span>{pendingLabel}</span>
          </motion.div>
        )}

        {state === "done" && (
          <motion.div
            key="done"
            initial={reduced ? false : { opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={reduced ? undefined : { opacity: 0 }}
            transition={reduced ? preset.instant : preset.reveal}
            className="inline-flex items-center gap-1.5 rounded-lg bg-pill-active-bg px-2.5 py-1 text-xs font-medium text-pill-active-fg"
          >
            <Check className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
            <span>{doneLabel}</span>
          </motion.div>
        )}

        {state === "error" && (
          <motion.div
            key="error"
            initial={reduced ? false : { opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={reduced ? undefined : { opacity: 0 }}
            transition={reduced ? preset.instant : preset.reveal}
            className="inline-flex items-center gap-1.5 rounded-lg bg-tag-dev-bg px-2.5 py-1 text-xs font-medium text-destructive-foreground"
          >
            <CircleAlert className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
            <span>{errorLabel}</span>
            <Button variant="ghost" size="xs" onClick={() => setState("confirming")}>
              Retry
            </Button>
          </motion.div>
        )}
      </AnimatePresence>
    </motion.div>
  );
}
