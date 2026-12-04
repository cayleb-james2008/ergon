import { useEffect, useState } from "react";
import { Columns2, Command as CommandIcon, Info, PanelRight, Search } from "lucide-react";
import { motion, useReducedMotion } from "motion/react";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Button } from "@/components/ui/button";
import { Kbd } from "@/components/ui/kbd";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import DynamicIsland, {
  DynamicContainer,
  DynamicIslandProvider,
  SIZE_PRESETS,
  useDynamicIslandSize,
} from "@/components/ui/dynamic-island";
import { ErgonLogo } from "@/shell/ErgonLogo";
import { MobileSidebarButton } from "@/shell/Sidebar";
import { openThing } from "@/chrome/FocusSheet";
import { NativePopover } from "@/chrome/NativePrimitives";
import { Dot } from "@/parts";
import * as preset from "@/motion";
import type { AppFace, UiMode } from "@/state/useErgonState";
import { cn } from "@/lib/utils";

function StatusIslandCapsule({
  busy,
  activeTaskLabel,
  streamStatus,
  onOpenCommandMenu,
}: {
  busy: boolean;
  activeTaskLabel: string;
  streamStatus: "connected" | "reconnecting" | "offline";
  onOpenCommandMenu: () => void;
}) {
  const { dispatch } = useDynamicIslandSize();
  const [hovering, setHovering] = useState(false);

  useEffect(() => {
    dispatch({
      type: "SET_SIZE",
      newSize: busy || hovering ? SIZE_PRESETS.COMPACT_LONG : SIZE_PRESETS.COMPACT,
    });
  }, [busy, hovering, dispatch]);

  return (
    <div
      className="hidden md:flex items-center [&_#island]:h-8! [&_#island]:rounded-full!"
      onMouseEnter={() => setHovering(true)}
      onMouseLeave={() => setHovering(false)}
    >
      <DynamicIsland id="island">
        <DynamicContainer className="flex h-full w-full items-center px-3">
          <Button
            variant="ghost"
            size="xs"
            onClick={onOpenCommandMenu}
            className="h-7 w-full justify-between gap-2 border-0 bg-transparent px-1 text-ink-button-fg hover:bg-transparent"
          >
            <span className="flex min-w-0 items-center gap-2">
              <Dot className={busy ? "bg-blue" : streamStatus === "connected" ? "bg-dot-green" : "bg-dot-amber"} />
              <span className="truncate text-xs font-medium">{activeTaskLabel}</span>
            </span>
            <Kbd className="bg-ink-button-fg/15 text-ink-button-fg">⌘K</Kbd>
          </Button>
        </DynamicContainer>
      </DynamicIsland>
    </div>
  );
}

export function TopBar({
  face,
  onFaceChange,
  uiMode,
  showManage,
  splitPane,
  onToggleSplit,
  busy,
  activeTaskLabel,
  streamStatus,
  onOpenMobileSidebar,
  onOpenCommandMenu,
  onOpenInspector,
}: {
  face: AppFace;
  onFaceChange: (next: AppFace) => void;
  uiMode: UiMode;
  showManage: boolean;
  splitPane: boolean;
  onToggleSplit: () => void;
  busy: boolean;
  activeTaskLabel: string;
  streamStatus: "connected" | "reconnecting" | "offline";
  onOpenMobileSidebar: () => void;
  onOpenCommandMenu: () => void;
  onOpenInspector: () => void;
}) {
  const reduced = useReducedMotion();
  const tabTransition = reduced ? preset.instant : preset.glide;

  const navTabs: Array<{ id: AppFace; label: string }> = [
    { id: "chat", label: "Chat" },
    { id: "live", label: "Live View" },
    ...(showManage ? [{ id: "manage" as const, label: "Manage" }] : []),
  ];

  return (
    <header className="flex h-12 shrink-0 items-center justify-between gap-2 sm:gap-3 border-b border-hairline bg-surface px-2.5 sm:px-4">
      <div className="flex min-w-0 items-center gap-1.5 sm:gap-2">
        <MobileSidebarButton onOpen={onOpenMobileSidebar} />
        <ErgonLogo size="sm" markOnly className="sm:hidden" />

        <Tabs
          value={face}
          onValueChange={(val) => {
            if (val === "chat" || val === "live" || val === "manage") {
              onFaceChange(val);
            }
          }}
        >
          <TabsList variant="underline" size="sm" className="gap-0.5 sm:gap-1">
            {navTabs.map((t) => {
              const active = face === t.id;
              return (
                <TabsTrigger
                  key={t.id}
                  value={t.id}
                  data-answers-via={t.id === "live" ? "2" : t.id === "manage" ? "3" : undefined}
                  className="relative px-2 sm:px-2.5"
                >
                  <span className="relative z-10 inline-flex items-center gap-1.5">
                    <span>{t.label}</span>
                    {t.id === "live" && busy && <Dot className="bg-blue" />}
                  </span>
                  {active && (
                    <motion.span
                      layoutId="topbar-tab-glide"
                      transition={tabTransition}
                      aria-hidden="true"
                      className="absolute inset-x-1 -bottom-1 h-0.5 rounded-full bg-blue"
                    />
                  )}
                </TabsTrigger>
              );
            })}
          </TabsList>
        </Tabs>
      </div>

      <DynamicIslandProvider initialSize={SIZE_PRESETS.COMPACT}>
        <StatusIslandCapsule
          busy={busy}
          activeTaskLabel={activeTaskLabel}
          streamStatus={streamStatus}
          onOpenCommandMenu={onOpenCommandMenu}
        />
      </DynamicIslandProvider>

      <div className="flex shrink-0 items-center gap-1 sm:gap-1.5">
        <NativePopover
          triggerLabel="Status"
          triggerIcon={<Info className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />}
          triggerProps={!showManage ? { "data-answers-via": "3" } : undefined}
        >
          <div className="flex flex-col gap-2" data-answers={!showManage ? "3" : undefined}>
            <div className="flex items-center justify-between">
              <span className="text-xs font-medium text-ink">Stream connection</span>
              <span className="font-mono text-xs text-ink-2">{streamStatus}</span>
            </div>
            <div className="flex items-center justify-between">
              <span className="text-xs font-medium text-ink">Command menu</span>
              <Kbd>⌘K</Kbd>
            </div>
            <div className="border-t border-hairline pt-2">
              <p className="text-xs text-ink-2">
                Employee node, IT support tickets, and library updates are managed with IT help.
              </p>
              <Button
                variant="outline"
                size="xs"
                className="mt-2 w-full justify-center"
                onClick={() => openThing("help")}
              >
                Open IT &amp; Agent Help
              </Button>
            </div>
          </div>
        </NativePopover>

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
      </div>
    </header>
  );
}
