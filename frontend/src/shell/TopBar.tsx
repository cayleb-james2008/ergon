import { type ReactNode } from "react";
import { Columns2, Command as CommandIcon, PanelRight, Search } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Kbd } from "@/components/ui/kbd";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { ErgonLogo } from "@/shell/ErgonLogo";
import { MobileSidebarButton } from "@/shell/Sidebar";
import type { AppFace, UiMode } from "@/state/useErgonState";
import { cn } from "@/lib/utils";

export function TopBar({
  face,
  onFaceChange,
  uiMode,
  showManage,
  splitPane,
  onToggleSplit,
  onOpenMobileSidebar,
  onOpenCommandMenu,
  onOpenInspector,
  callButton,
}: {
  face: AppFace;
  onFaceChange: (next: AppFace) => void;
  uiMode: UiMode;
  showManage: boolean;
  splitPane: boolean;
  onToggleSplit: () => void;
  onOpenMobileSidebar: () => void;
  onOpenCommandMenu: () => void;
  onOpenInspector: () => void;
  /** Call your agent: always the last thing, in the top right corner. */
  callButton?: ReactNode;
}) {
  return (
    <header className="flex h-12 shrink-0 items-center justify-between gap-2 sm:gap-3 border-b border-hairline bg-surface px-2.5 sm:px-4">
      <div className="flex min-w-0 items-center gap-1.5 sm:gap-2">
        <MobileSidebarButton onOpen={onOpenMobileSidebar} />
        <ErgonLogo size="sm" markOnly className="sm:hidden" />

        <span className="truncate text-sm font-medium text-ink">
          {face === "live" ? "Live View" : face === "library" ? "Library" : face === "chat" ? "Chat" : "Today"}
        </span>
        {showManage && (
          <Button variant="ghost" size="sm" onClick={() => onFaceChange("manage")}>Manage</Button>
        )}
      </div>


      <div className="flex shrink-0 items-center gap-1 sm:gap-1.5">

        {uiMode === "advanced" && (
          <>
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    variant={splitPane ? "secondary" : "ghost"}
                    size="sm"
                    onClick={onToggleSplit}
                    className={cn("hidden xl:inline-flex", splitPane && "bg-board text-ink")}
                  >
                    <Columns2 className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
                    <span>Split</span>
                  </Button>
                }
              />
              <TooltipContent>Split Chat and Live View side by side</TooltipContent>
            </Tooltip>

            <Tooltip>
              <TooltipTrigger
                render={
                  <Button variant="ghost" size="sm" onClick={onOpenInspector}>
                    <PanelRight className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
                    <span className="hidden sm:inline">Inspector</span>
                  </Button>
                }
              />
              <TooltipContent>Open diffs, receipts &amp; harness evolution</TooltipContent>
            </Tooltip>

            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    variant="outline"
                    size="sm"
                    aria-label="Open command menu"
                    onClick={onOpenCommandMenu}
                  >
                    <Search className="size-3.5 text-icon sm:hidden" strokeWidth={1.5} aria-hidden="true" />
                    <CommandIcon className="hidden size-3.5 text-icon sm:inline" strokeWidth={1.5} aria-hidden="true" />
                    <Kbd className="hidden sm:inline-flex">⌘K</Kbd>
                  </Button>
                }
              />
              <TooltipContent>Search tasks and commands (Cmd+K)</TooltipContent>
            </Tooltip>
          </>
        )}

        {callButton}
      </div>
    </header>
  );
}
