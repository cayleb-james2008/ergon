import { Library, MessageSquare, Sun } from "lucide-react";
import { cn } from "@/lib/utils";
import type { AppFace } from "@/state/useErgonState";

export const PLACES = [
  { face: "today", label: "Today", Icon: Sun },
  { face: "chat", label: "Chat", Icon: MessageSquare },
  { face: "library", label: "Library", Icon: Library },
] as const;

/** The three places, as a thumb-reach bar on a phone. */
export function PhoneNav({ face, onNavigate }: { face: AppFace; onNavigate: (next: AppFace) => void }) {
  return (
    <nav aria-label="Places" className="grid shrink-0 grid-cols-3 border-t border-hairline bg-surface sm:hidden">
      {PLACES.map(({ face: id, label, Icon }) => (
        <button
          key={id}
          type="button"
          aria-current={face === id ? "page" : undefined}
          onClick={() => onNavigate(id)}
          className={cn(
            "flex h-14 flex-col items-center justify-center gap-0.5 text-xs focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring",
            face === id ? "font-medium text-ink" : "text-ink-2"
          )}
        >
          <Icon className="size-5" strokeWidth={1.5} aria-hidden="true" />
          {label}
        </button>
      ))}
    </nav>
  );
}
