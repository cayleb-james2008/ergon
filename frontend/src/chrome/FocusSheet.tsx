// FocusSheet & Vaul Drawers: MorphingDialog from 640px up, Vaul gesture drawer below 640px.
// Supports an optional sticky footer in both desktop sheet and mobile drawer.
import { useEffect, useState, type ReactNode } from "react";
import { Drawer } from "vaul";
import { useReducedMotion } from "motion/react";
import { X } from "lucide-react";
import {
  MorphingDialog,
  MorphingDialogClose,
  MorphingDialogContainer,
  MorphingDialogContent,
  MorphingDialogDescription,
  MorphingDialogSubtitle,
  MorphingDialogTitle,
  MorphingDialogTrigger,
} from "@/components/ui/morphing-dialog";
import { Button } from "@/components/ui/button";
import { useMediaQuery } from "@/lib/useMediaQuery";
import * as preset from "@/motion";
import { cn } from "@/lib/utils";

export type Slots = {
  Title: (p: { children: ReactNode; className?: string }) => ReactNode;
  Sub: (p: { children: ReactNode; className?: string }) => ReactNode;
  Desc: (p: { children: ReactNode; className?: string }) => ReactNode;
  Close: () => ReactNode;
  CloseAction: (p: { children: ReactNode; onClick: () => void }) => ReactNode;
};

const closeBtnCls = "shrink-0 text-icon hover:text-ink";

const dialogSlots: Slots = {
  Title: MorphingDialogTitle,
  Sub: MorphingDialogSubtitle,
  Desc: ({ children, className }) => (
    <MorphingDialogDescription className={className}>{children}</MorphingDialogDescription>
  ),
  Close: () => (
    <MorphingDialogClose className={`static grid size-8 place-items-center rounded-lg text-icon transition-colors duration-(--dur-press) ease-(--ease-house) hover:bg-board hover:text-ink ${closeBtnCls}`}>
      <X className="size-4" strokeWidth={1.5} aria-hidden="true" />
    </MorphingDialogClose>
  ),
  CloseAction: ({ children, onClick }) => (
    <MorphingDialogClose ariaLabel={typeof children === "string" ? children : undefined} onClick={onClick} className="static rounded-lg border border-input bg-popover px-3 py-1.5 text-sm font-medium text-ink hover:bg-board focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring">
      {children}
    </MorphingDialogClose>
  ),
};

const drawerSlots: Slots = {
  Title: ({ children, className }) => <Drawer.Title className={className}>{children}</Drawer.Title>,
  Sub: ({ children, className }) => <div className={className}>{children}</div>,
  Desc: ({ children, className }) => <Drawer.Description className={className}>{children}</Drawer.Description>,
  Close: () => (
    <Drawer.Close asChild>
      <Button variant="ghost" size="icon-sm" aria-label="Close" className={closeBtnCls}>
        <X className="size-4" strokeWidth={1.5} aria-hidden="true" />
      </Button>
    </Drawer.Close>
  ),
  CloseAction: ({ children, onClick }) => (
    <Drawer.Close asChild><Button variant="outline" size="sm" onClick={onClick}>{children}</Button></Drawer.Close>
  ),
};

function SheetMountCallback({ onOpen }: { onOpen?: () => void }) {
  useEffect(() => {
    onOpen?.();
    // run once when the dialog content mounts on open
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  return null;
}

const SNAPS = [0.65, 1];

export function FocusSheet({
  thing,
  triggerLabel,
  trigger,
  body,
  footer,
  onOpen,
  closeMenu,
  describedBy,
  blocked,
  radius = 10,
  triggerClassName = "block w-full rounded-lg text-left transition-[transform,background-color] duration-(--dur-press) ease-(--ease-house) hover:bg-board active:scale-[0.97] active:bg-track focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring motion-reduce:transition-none motion-reduce:active:scale-100",
  contentClassName,
}: {
  thing: string;
  /** Accessible name for the trigger, needed when the trigger renders icon-only (collapsed sidebar). */
  triggerLabel?: string;
  trigger: ReactNode;
  body: (s: Slots) => ReactNode;
  footer?: (s: Slots) => ReactNode;
  onOpen?: () => void;
  /** Opened from the phone menu: open full height over it, and close the menu too when done. */
  closeMenu?: () => void;
  describedBy?: string;
  blocked?: boolean;
  radius?: number;
  triggerClassName?: string;
  contentClassName?: string;
}) {
  const phone = useMediaQuery("(max-width: 639px)");
  const reduced = useReducedMotion();
  const [snap, setSnap] = useState<number | string | null>(SNAPS[0]);

  if (phone) {
    return (
      <Drawer.Root
        snapPoints={SNAPS}
        activeSnapPoint={snap}
        setActiveSnapPoint={setSnap}
        onOpenChange={(o) => {
          if (o) {
            setSnap(closeMenu ? 1 : SNAPS[0]);
            onOpen?.();
          } else closeMenu?.();
        }}
      >
        <Drawer.Trigger asChild onClick={(e) => blocked && e.preventDefault()}>
          <Button
            variant="ghost"
            data-thing={thing}
            aria-label={triggerLabel}
            aria-describedby={describedBy}
            className={cn("h-auto sm:h-auto p-0 font-normal", triggerClassName)}
          >
            {trigger}
          </Button>
        </Drawer.Trigger>
        <Drawer.Portal>
          <Drawer.Overlay className="fixed inset-0 z-50 bg-ink/40" />
          <Drawer.Content className="fixed inset-x-0 bottom-0 z-50 flex h-full max-h-[96svh] flex-col rounded-t-panel border-t border-hairline bg-surface text-ink focus-visible:outline-2 focus-visible:outline-ring">
            <Drawer.Handle className="mt-3 !h-1.5 !w-10 !bg-track" />
            {/* Typing into a field opens the sheet all the way, so the rest of the form and its button stay in reach. */}
            <div
              className="min-h-0 flex-1 overflow-y-auto px-5 py-4"
              onFocusCapture={(e) => e.target.matches("input, textarea, select") && setSnap(SNAPS[SNAPS.length - 1])}
            >
              {body(drawerSlots)}
            </div>
            {footer && (
              <div className="shrink-0 border-t border-hairline bg-surface px-5 py-3">
                {footer(drawerSlots)}
              </div>
            )}
          </Drawer.Content>
        </Drawer.Portal>
      </Drawer.Root>
    );
  }

  return (
    <MorphingDialog transition={reduced ? preset.instant : preset.open}>
      <MorphingDialogTrigger
        thing={thing}
        ariaLabel={triggerLabel}
        className={triggerClassName}
        style={{ borderRadius: radius }}
        describedBy={describedBy}
        blocked={blocked}
      >
        {trigger}
      </MorphingDialogTrigger>
      <MorphingDialogContainer>
        <MorphingDialogContent
          style={{ borderRadius: 20 }}
          className={cn(
            "flex max-h-[86dvh] w-[min(640px,calc(100vw-32px))] flex-col border border-hairline bg-surface text-ink shadow-lift",
            contentClassName
          )}
        >
          {onOpen && <SheetMountCallback onOpen={onOpen} />}
          <div className="min-h-0 flex-1 overflow-y-auto p-5">{body(dialogSlots)}</div>
          {footer && (
            <div className="shrink-0 border-t border-hairline bg-surface px-5 py-3">
              {footer(dialogSlots)}
            </div>
          )}
        </MorphingDialogContent>
      </MorphingDialogContainer>
    </MorphingDialog>
  );
}

/** Vaul side drawer (left mobile sidebar or right Workspace Inspector). */
export function VaulSideDrawer({
  open,
  onOpenChange,
  side,
  title,
  description,
  children,
  className,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  side: "left" | "right";
  title?: string;
  description?: string;
  children: ReactNode;
  className?: string;
}) {
  return (
    <Drawer.Root open={open} onOpenChange={onOpenChange} direction={side}>
      <Drawer.Portal>
        <Drawer.Overlay className="fixed inset-0 z-50 bg-ink/40" />
        <Drawer.Content
          className={cn(
            "fixed inset-y-0 z-50 flex flex-col overflow-x-hidden bg-surface text-ink shadow-lift focus-visible:outline-2 focus-visible:outline-ring",
            side === "left"
              ? "left-0 h-[100svh] w-[264px] border-r border-hairline"
              : "right-0 h-full w-full max-w-[540px] border-l border-hairline",
            className
          )}
        >
          {title && <Drawer.Title className="sr-only">{title}</Drawer.Title>}
          {description && <Drawer.Description className="sr-only">{description}</Drawer.Description>}
          {children}
        </Drawer.Content>
      </Drawer.Portal>
    </Drawer.Root>
  );
}

/** Vaul bottom drawer with explicit trigger button (used for Voice assistant). */
export function VaulBottomDrawer({
  open,
  onOpenChange,
  trigger,
  children,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  trigger?: ReactNode;
  children: ReactNode;
}) {
  return (
    <Drawer.Root open={open} onOpenChange={onOpenChange}>
      {trigger && <Drawer.Trigger asChild>{trigger}</Drawer.Trigger>}
      <Drawer.Portal>
        <Drawer.Overlay className="fixed inset-0 z-50 bg-ink/40" />
        <Drawer.Content className="fixed inset-x-0 bottom-0 z-50 mx-auto flex max-h-[92dvh] max-w-xl flex-col overflow-y-auto rounded-t-panel border-t border-hairline bg-surface p-5 text-ink shadow-lift focus-visible:outline-2 focus-visible:outline-ring">
          <Drawer.Handle className="mb-3 !h-1.5 !w-10 !bg-track" />
          {children}
        </Drawer.Content>
      </Drawer.Portal>
    </Drawer.Root>
  );
}

export { Drawer };

/** Opens a FocusSheet or controlled companion sheet by its identifier. */
export function openThing(id: string) {
  if (id === "identity" && typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent("ergon:open-identity"));
    return;
  }
  const el = document.querySelector<HTMLElement>(`[data-thing="${CSS.escape(id)}"]`);
  el?.click();
}
