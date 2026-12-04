// Native HTML [popover] + Invoker Commands and native <dialog> helpers (modern-web-guidance).
import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

/**
 * Declarative native [popover] controlled via Invoker Commands (`commandfor` + `command="toggle-popover"`),
 * with progressive fallback for browsers without native Invoker Commands support.
 */
export function NativePopover({
  triggerLabel,
  triggerIcon,
  triggerProps,
  children,
  className,
}: {
  triggerLabel: string;
  triggerIcon?: ReactNode;
  triggerProps?: Record<string, string | undefined>;
  children: ReactNode;
  className?: string;
}) {
  const popoverId = useId();
  const popoverRef = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);

  const supportsInvoker =
    typeof HTMLButtonElement !== "undefined" && "commandForElement" in HTMLButtonElement.prototype;

  useEffect(() => {
    const el = popoverRef.current;
    if (!el) return;
    const onToggle = (ev: Event) => {
      const tev = ev as Event & { newState?: string };
      setOpen(tev.newState === "open" || el.matches(":popover-open"));
    };
    el.addEventListener("toggle", onToggle);
    return () => el.removeEventListener("toggle", onToggle);
  }, []);

  const handleFallbackClick = () => {
    if (supportsInvoker) return;
    const el = popoverRef.current as (HTMLDivElement & { togglePopover?: () => void }) | null;
    if (el && typeof el.togglePopover === "function") {
      el.togglePopover();
    } else if (el) {
      el.hidden = !el.hidden;
      setOpen(!el.hidden);
    }
  };

  return (
    <div className="relative inline-block">
      <Button
        variant="ghost"
        size="sm"
        aria-label={triggerLabel}
        onClick={handleFallbackClick}
        {...triggerProps}
        {...({ commandfor: popoverId, command: "toggle-popover" } as Record<string, string>)}
      >
        {triggerIcon}
        <span className="hidden sm:inline">{triggerLabel}</span>
      </Button>
      <div
        ref={popoverRef}
        id={popoverId}
        data-popover-open={open ? "true" : "false"}
        {...({ popover: "auto" } as Record<string, string>)}
        className={cn(
          "fixed inset-auto top-13 right-3 m-0 w-72 border border-hairline bg-surface p-3 text-sm text-ink shadow-lift",
          className
        )}
      >
        {open ? children : null}
      </div>
    </div>
  );
}

/**
 * Native modal <dialog> helper using showModal() / close() with Escape and backdrop dismissal.
 */
export function NativeDialog({
  open,
  onClose,
  title,
  description,
  children,
  footer,
}: {
  open: boolean;
  onClose: () => void;
  title: string;
  description?: string;
  children: ReactNode;
  footer?: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (open && !dialog.open) {
      try {
        dialog.showModal();
      } catch {
        dialog.setAttribute("open", "");
      }
    } else if (!open && dialog.open) {
      dialog.close();
    }
  }, [open]);

  return (
    <dialog
      ref={ref}
      aria-labelledby={titleId}
      onClose={onClose}
      onClick={(e) => {
        if (e.target === ref.current) onClose();
      }}
      className="ergon-native-dialog"
    >
      <div className="flex items-start justify-between gap-3 border-b border-hairline px-5 py-4">
        <div className="min-w-0">
          <h2 id={titleId} className="text-ui font-medium text-ink">
            {title}
          </h2>
          {description && <p className="mt-0.5 text-xs text-ink-2">{description}</p>}
        </div>
        <Button variant="ghost" size="icon-sm" aria-label="Close dialog" onClick={onClose}>
          <X className="size-4" strokeWidth={1.5} aria-hidden="true" />
        </Button>
      </div>
      <div className="max-h-[65dvh] overflow-y-auto px-5 py-4">{children}</div>
      {footer && (
        <div className="flex items-center justify-end gap-2 border-t border-hairline px-5 py-3">
          {footer}
        </div>
      )}
    </dialog>
  );
}
