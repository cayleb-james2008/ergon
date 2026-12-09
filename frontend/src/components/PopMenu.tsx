import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Check, type LucideIcon } from "lucide-react";
import { cn } from "@/lib/utils";

/** A button that opens a small menu beside it. Closes on a tap elsewhere or Escape; `children` draws the items. */
export function PopMenu({ label, title, trigger, className, side = "down", align = "left", width = "w-64", children }: {
  label: string;
  title?: string;
  trigger: ReactNode;
  className?: string;
  side?: "up" | "down";
  align?: "left" | "right";
  width?: string;
  children: (close: () => void) => ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const [edge, setEdge] = useState(align);
  // Opens toward the side with room: inside the nearest [data-pop-bounds] (a panel that clips), else the window.
  useLayoutEffect(() => {
    if (!open || !menu.current) return void setEdge(align);
    const m = menu.current.getBoundingClientRect();
    const b = box.current?.closest("[data-pop-bounds]")?.getBoundingClientRect() ?? { left: 0, right: window.innerWidth };
    setEdge(m.left < b.left + 8 ? "left" : m.right > b.right - 8 ? "right" : align);
  }, [open, align]);
  useEffect(() => {
    if (!open) return;
    const away = (e: Event) => { if (!box.current?.contains(e.target as Node)) setOpen(false); };
    const esc = (e: KeyboardEvent) => { if (e.key === "Escape") setOpen(false); };
    document.addEventListener("pointerdown", away);
    document.addEventListener("keydown", esc);
    return () => { document.removeEventListener("pointerdown", away); document.removeEventListener("keydown", esc); };
  }, [open]);
  return (
    <div ref={box} className="relative shrink-0">
      <button type="button" aria-haspopup="menu" aria-expanded={open} aria-label={label} title={title} onClick={() => setOpen((v) => !v)} className={cn("focus-ring tactile-control", className)}>{trigger}</button>
      {open && (
        <div ref={menu} role="menu" aria-label={label} className={cn("absolute z-20 flex max-w-[calc(100vw-2rem)] flex-col rounded-xl border border-hairline bg-surface p-1 shadow-lift", width, side === "up" ? "bottom-full mb-2" : "top-full mt-2", edge === "left" ? "left-0" : "right-0")}>
          {children(() => setOpen(false))}
        </div>
      )}
    </div>
  );
}

/** One choice in a PopMenu: a title, a line saying what it does, and a tick when it is the one in force. */
export function PopItem({ icon: Icon, title, hint, checked, onSelect, role = "menuitemradio" }: { icon?: LucideIcon; title: string; hint?: string; checked: boolean; onSelect: () => void; role?: "menuitemradio" | "menuitemcheckbox" | "menuitem" }) {
  return (
    <button type="button" role={role} aria-checked={role === "menuitem" ? undefined : checked} onClick={onSelect} className="focus-ring tactile-control flex items-start gap-2.5 rounded-lg px-2.5 py-2 text-left hover:bg-board">
      {Icon && <Icon className="mt-0.5 size-4 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />}
      <span className="min-w-0 flex-1"><span className="block text-sm font-medium text-ink">{title}</span>{hint && <span className="block text-xs text-ink-2">{hint}</span>}</span>
      {checked && <Check className="mt-0.5 size-4 shrink-0 text-ink" strokeWidth={1.75} aria-hidden="true" />}
    </button>
  );
}
