import { Brain } from "lucide-react";
import { FocusSheet } from "@/chrome/FocusSheet";
import { BrainView } from "@/views/BrainView";
import { cn } from "@/lib/utils";

/** Sidebar entry for the brain map: what the agent remembers, and what the company knows. */
export function BrainSheet({ collapsed, agentName, closeMenu }: { collapsed?: boolean; agentName: string; closeMenu?: () => void }) {
  return (
    <FocusSheet
      thing="brain"
      closeMenu={closeMenu}
      triggerLabel="Agent brain"
      trigger={
        <span className={cn("flex h-9 w-full items-center gap-2.5 rounded-lg px-2.5 text-sm font-medium text-ink-2 transition-colors duration-(--dur-press) ease-(--ease-house) hover:bg-board hover:text-ink active:bg-track", collapsed && "justify-center px-0")}>
          <Brain className="size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
          {!collapsed && <span>Agent brain</span>}
        </span>
      }
      contentClassName="w-[min(1080px,calc(100vw-32px))]"
      body={(s) => (
        <div className="flex flex-col gap-3">
          <div className="flex items-start justify-between gap-3">
            <s.Title className="text-title font-medium text-ink">Agent brain</s.Title>
            <s.Desc className="sr-only">A map of what your agent remembers and what the company knows. Search it, click anything, change what is wrong.</s.Desc>
            <s.Close />
          </div>
          <BrainView agentName={agentName} />
        </div>
      )}
    />
  );
}
