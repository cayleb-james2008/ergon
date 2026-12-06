import { Activity, FolderOpen, MessageSquare, PanelLeftClose, PanelLeftOpen, Pencil } from "lucide-react";
import { VaulSideDrawer, openThing } from "@/chrome/FocusSheet";
import { Button } from "@/components/ui/button";
import { Pill, PillIndicator } from "@/components/kibo-ui/pill";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { ErgonLogo } from "@/shell/ErgonLogo";
import { FilePreviewTrigger } from "@/shell/FilePreviewSheet";
import { DeskSheet } from "@/shell/DeskSheet";
import { HelpSheet } from "@/shell/HelpSheet";
import { SettingsSheet } from "@/shell/SettingsSheet";
import { Dot } from "@/parts";
import { useMediaQuery } from "@/lib/useMediaQuery";
import type { AuthMePayload, Status, SupportTicket, WorkspaceFile } from "@/lib/api";
import { scrubUserText, type AgentIdentity, type SwarmSummary } from "@/lib/v050";
import type { AppFace, ThemeSetting, UiMode } from "@/state/useErgonState";
import { cn } from "@/lib/utils";

type SidebarProps = {
  expanded: boolean;
  onToggleExpanded: () => void;
  mobileOpen: boolean;
  onMobileOpenChange: (open: boolean) => void;
  face: AppFace;
  busy: boolean;
  identity: AgentIdentity;
  tasks: SwarmSummary[];
  files: WorkspaceFile[];
  tickets: SupportTicket[];
  theme: ThemeSetting;
  setTheme: (t: ThemeSetting) => void;
  uiMode: UiMode;
  setUiMode: (m: UiMode) => void;
  auth: AuthMePayload | null;
  status: Status | null;
  serverMode: "employee" | "manager";
  onSignedOut: () => Promise<void>;
  onSelectMainThread: () => void;
  onSelectTask: (swarmId: string) => void;
  onSubmitTicket: (input: {
    summary: string;
    details: string;
    includeDiagnostics: boolean;
    includeScreen: boolean;
  }) => Promise<SupportTicket | null>;
};

function SidebarInner({
  collapsed,
  onToggleCollapse,
  face,
  busy,
  identity,
  tasks,
  files,
  tickets,
  theme,
  setTheme,
  uiMode,
  setUiMode,
  auth,
  status,
  serverMode,
  onSignedOut,
  onSelectMainThread,
  onSelectTask,
  onSubmitTicket,
  isMobile,
}: Omit<SidebarProps, "expanded" | "onToggleExpanded" | "mobileOpen" | "onMobileOpenChange"> & {
  collapsed: boolean;
  onToggleCollapse?: () => void;
  isMobile?: boolean;
}) {
  return (
    <div className="flex h-full min-h-0 flex-col bg-surface text-ink">
      <div className={cn("flex h-12 shrink-0 items-center border-b border-hairline px-3", collapsed ? "justify-center" : "justify-between")}>
        {!collapsed && <ErgonLogo size="sm" />}
        {!isMobile && onToggleCollapse && (
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-label={collapsed ? "Expand sidebar" : "Collapse sidebar"}
                  onClick={onToggleCollapse}
                >
                  {collapsed ? (
                    <PanelLeftOpen className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
                  ) : (
                    <PanelLeftClose className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
                  )}
                </Button>
              }
            />
            <TooltipContent>{collapsed ? "Expand sidebar" : "Collapse sidebar"}</TooltipContent>
          </Tooltip>
        )}
      </div>

      <nav aria-label="Primary workspace navigation" className="min-h-0 flex-1 overflow-y-auto px-2 py-3">
        {/* 1. Pinned companion main thread */}
        <div className="flex items-center gap-1">
          <Button
            variant={face === "chat" ? "secondary" : "ghost"}
            size="sm"
            title={`${identity.name} — ${identity.tagline}`}
            aria-label={identity.tagline ? `${identity.name} — ${identity.tagline}` : identity.name}
            aria-current={face === "chat" ? "page" : undefined}
            onClick={onSelectMainThread}
            className={cn(
              "h-auto sm:h-auto min-w-0 flex-1 justify-start gap-2.5 py-2",
              collapsed && "justify-center px-0",
              face === "chat" && "bg-board text-ink"
            )}
          >
            <MessageSquare className="size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
            {!collapsed && (
              <span className="flex min-w-0 flex-1 items-center justify-between gap-2">
                <span className="flex min-w-0 flex-col text-left">
                  <span className="truncate text-sm font-medium leading-tight">{identity.name}</span>
                  <span className="truncate text-xs font-normal text-ink-2">{identity.tagline}</span>
                </span>
                <Dot className={busy ? "bg-blue" : "bg-dot-green"} />
              </span>
            )}
          </Button>
          {!collapsed && (
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    aria-label={`Customize ${identity.name}`}
                    onClick={() => openThing("identity")}
                    className="shrink-0 text-ink-3 hover:text-ink"
                  >
                    <Pencil className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>Name or customize {identity.name}</TooltipContent>
            </Tooltip>
          )}
        </div>

        {/* 2. Tasks (active & recent swarms) */}
        <div className="mt-5 flex flex-col gap-1.5">
          {!collapsed && (
            <div className="flex items-center justify-between px-2">
              <span className="text-xs font-medium text-ink-3">
                Tasks
              </span>
              <span className="font-mono text-xs text-ink-3 tabular-nums">{tasks.length}</span>
            </div>
          )}

          {tasks.length === 0 ? (
            !collapsed && (
              <p className="px-2 py-1 text-xs text-ink-3">
                Active tasks appear here.
              </p>
            )
          ) : (
            <ul className="flex flex-col gap-1">
              {tasks.slice(0, 8).map((t) => {
                const live = t.status === "running";
                return (
                  <li key={t.id}>
                    <Button
                      variant="ghost"
                      size="sm"
                      aria-label={scrubUserText(t.title) || t.id}
                      onClick={() => onSelectTask(t.id)}
                      className={cn(
                        "h-auto sm:h-auto w-full justify-between gap-2 px-2 py-1.5 font-normal text-ink-2 hover:bg-board hover:text-ink",
                        collapsed && "justify-center px-0"
                      )}
                    >
                      <span className="flex min-w-0 items-center gap-2">
                        <Activity className="size-3.5 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
                        {!collapsed && (
                          <span className="truncate text-sm">{scrubUserText(t.title) || t.id}</span>
                        )}
                      </span>
                      {!collapsed && (
                        <Pill className="h-5 shrink-0 px-1.5 sm:h-5">
                          <PillIndicator
                            variant={live ? "info" : t.status === "done" ? "success" : "warning"}
                            pulse={live}
                          />
                          <span className="text-xs">{t.status}</span>
                        </Pill>
                      )}
                    </Button>
                  </li>
                );
              })}
            </ul>
          )}
        </div>

        {/* 3. Files (recent deliverables opening in FocusSheet) */}
        <div className="mt-5 flex flex-col gap-1.5">
          {!collapsed && (
            <div className="flex items-center justify-between px-2">
              <span className="text-xs font-medium text-ink-3">
                Files
              </span>
              <span className="font-mono text-xs text-ink-3 tabular-nums">{files.length}</span>
            </div>
          )}

          {files.length === 0 ? (
            !collapsed && (
              <p className="px-2 py-1 text-xs text-ink-3">
                No deliverables yet.
              </p>
            )
          ) : (
            <ul className="flex flex-col gap-0.5">
              {files.slice(0, 8).map((f) => (
                <li key={f.path}>
                  <FilePreviewTrigger file={f} collapsed={collapsed} />
                </li>
              ))}
            </ul>
          )}
        </div>
      </nav>

      {/* Bottom footer: Need Help + Settings */}
      <div className="shrink-0 border-t border-hairline p-2">
        <div className="flex flex-col gap-1">
          <DeskSheet collapsed={collapsed} isAdmin={auth?.user?.role === "admin"} />
          <HelpSheet
            tickets={tickets}
            onSubmitTicket={onSubmitTicket}
            collapsed={collapsed}
          />
          <SettingsSheet
            theme={theme}
            setTheme={setTheme}
            uiMode={uiMode}
            setUiMode={setUiMode}
            identity={identity}
            auth={auth}
            status={status}
            serverMode={serverMode}
            onSignedOut={onSignedOut}
            collapsed={collapsed}
          />
        </div>
      </div>
    </div>
  );
}

export function Sidebar(props: SidebarProps) {
  const isPhone = useMediaQuery("(max-width: 639px)");

  if (isPhone) {
    return (
      <VaulSideDrawer
        open={props.mobileOpen}
        onOpenChange={props.onMobileOpenChange}
        side="left"
        title="Workspace navigation"
        description="Navigate between main chat, active tasks, files, help, and settings."
      >
        <SidebarInner
          collapsed={false}
          isMobile
          face={props.face}
          busy={props.busy}
          identity={props.identity}
          tasks={props.tasks}
          files={props.files}
          tickets={props.tickets}
          theme={props.theme}
          setTheme={props.setTheme}
          uiMode={props.uiMode}
          setUiMode={props.setUiMode}
          auth={props.auth}
          status={props.status}
          serverMode={props.serverMode}
          onSignedOut={props.onSignedOut}
          onSelectMainThread={() => {
            props.onMobileOpenChange(false);
            props.onSelectMainThread();
          }}
          onSelectTask={(id) => {
            props.onMobileOpenChange(false);
            props.onSelectTask(id);
          }}
          onSubmitTicket={props.onSubmitTicket}
        />
      </VaulSideDrawer>
    );
  }

  return (
    <aside
      aria-label="Workspace sidebar"
      className={cn(
        "hidden shrink-0 border-r border-hairline bg-surface sm:block",
        props.expanded ? "w-[236px]" : "w-[56px]"
      )}
    >
      <SidebarInner
        collapsed={!props.expanded}
        onToggleCollapse={props.onToggleExpanded}
        face={props.face}
        busy={props.busy}
        identity={props.identity}
        tasks={props.tasks}
        files={props.files}
        tickets={props.tickets}
        theme={props.theme}
        setTheme={props.setTheme}
        uiMode={props.uiMode}
        setUiMode={props.setUiMode}
        auth={props.auth}
        status={props.status}
        serverMode={props.serverMode}
        onSignedOut={props.onSignedOut}
        onSelectMainThread={props.onSelectMainThread}
        onSelectTask={props.onSelectTask}
        onSubmitTicket={props.onSubmitTicket}
      />
    </aside>
  );
}

export function MobileSidebarButton({ onOpen }: { onOpen: () => void }) {
  return (
    <Button
      variant="ghost"
      size="icon-sm"
      aria-label="Open navigation menu"
      onClick={onOpen}
      className="sm:hidden"
    >
      <FolderOpen className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
    </Button>
  );
}
