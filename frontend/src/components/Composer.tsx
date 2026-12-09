import type { ReactNode, Ref, TextareaHTMLAttributes } from "react";
import { cn } from "@/lib/utils";

/**
 * The message box of every chat: one line tall while it is empty, taller as the person types, with its controls on the same row.
 * `lead` sits before the text, `action` after it. Everything else is a plain textarea.
 */
export function Composer({ lead, action, className, textareaRef, ...textarea }: {
  lead?: ReactNode;
  action?: ReactNode;
  className?: string;
  textareaRef?: Ref<HTMLTextAreaElement>;
} & Omit<TextareaHTMLAttributes<HTMLTextAreaElement>, "className" | "rows">) {
  return (
    <div
      data-slot="composer-control"
      className={cn("box-border flex w-full min-w-0 max-w-full items-end gap-1 rounded-panel border border-hairline bg-surface p-1.5 shadow-card transition-[border-color,box-shadow] duration-(--dur-press) ease-(--ease-house) has-[textarea:focus-visible]:border-ring has-[textarea:focus-visible]:ring-[3px] has-[textarea:focus-visible]:ring-ring/24", className)}
    >
      {lead}
      {/* shortcut: grows by CSS (field-sizing), which every browser Ergon ships in has; elsewhere it stays one line and scrolls. */}
      <textarea ref={textareaRef} rows={1} {...textarea} className="field-sizing-content max-h-52 min-h-8 min-w-0 flex-1 resize-none self-center bg-transparent px-2 py-1.5 text-sm text-ink outline-none placeholder:text-ink-2 focus-visible:caret-blue forced-colors:focus-visible:outline-2" />
      {action}
    </div>
  );
}
