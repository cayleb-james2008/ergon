import { PLACES } from "@/shell/PhoneNav";
import { useEffect, useState } from "react";
import { Menu, PanelLeftClose, PanelLeftOpen, Sparkles } from "lucide-react";
import { VaulSideDrawer } from "@/chrome/FocusSheet";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { ErgonLogo } from "@/shell/ErgonLogo";
import { DeskSheet } from "@/shell/DeskSheet";
import { HelpSheet } from "@/shell/HelpSheet";
import { SettingsSheet } from "@/shell/SettingsSheet";
import { useMediaQuery } from "@/lib/useMediaQuery";
import { call, type AuthMePayload, type Status, type SupportTicket } from "@/lib/api";
import { type AgentIdentity } from "@/lib/v050";
import type { AppFace, ThemeSetting, UiMode } from "@/state/useErgonState";
import { cn } from "@/lib/utils";

type SidebarProps = {
  expanded: boolean;
  onToggleExpanded: () => void;
  mobileOpen: boolean;
  onMobileOpenChange: (open: boolean) => void;
  face: AppFace;
  identity: AgentIdentity;
  tickets: SupportTicket[];
  theme: ThemeSetting;
  setTheme: (t: ThemeSetting) => void;
  uiMode: UiMode;
  setUiMode: (m: UiMode) => void;
  auth: AuthMePayload | null;
  status: Status | null;
  serverMode: "employee" | "manager";
  onSignedOut: () => Promise<void>;
  onNavigate: (next: AppFace) => void;
  /** Hand the agent a job in chat. */
  onAsk: (text: string) => void;
  onSubmitTicket: (input: {
    summary: string;
    details: string;
    includeDiagnostics: boolean;
    includeScreen: boolean;
  }) => Promise<SupportTicket | null>;
};

/** The person's own skills: one tap hands the agent the job. */
function Skills({ onAsk, close }: { onAsk: (text: string) => void; close?: () => void }) {
  const [skills, setSkills] = useState<{ id: string; name: string }[]>([]);
  useEffect(() => {
    void call<{ installed?: { id: string; kind: string; name: string }[] }>("/api/suite").then((r) => {
      if (r.ok) setSkills((r.data.installed ?? []).filter((i) => i.kind === "skill").slice(0, 8));
    });
  }, []);
  if (skills.length === 0) return null;
  return (
    <section aria-label="Your skills" className="mt-4">
      <h2 className="px-2.5 pb-1 text-sm font-medium text-ink">Your skills</h2>
      <ul>
        {skills.map((k) => (
          <li key={k.id}>
            <Button variant="ghost" size="sm" onClick={() => { close?.(); onAsk(`Use my ${k.name} skill.`); }} className="h-9 w-full justify-start gap-2.5 text-sm font-normal text-ink-2">
              <Sparkles className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
              <span className="truncate">{k.name}</span>
            </Button>
          </li>
        ))}
      </ul>
    </section>
  );
}

function SidebarInner({
  collapsed,
  onToggleCollapse,
  face,
  identity,
  tickets,
  theme,
  setTheme,
  uiMode,
  setUiMode,
  auth,
  status,
  serverMode,
  onSignedOut,
  onNavigate,
  onAsk,
  onSubmitTicket,
  isMobile,
  closeMenu,
}: Omit<SidebarProps, "expanded" | "onToggleExpanded" | "mobileOpen" | "onMobileOpenChange"> & {
  closeMenu?: () => void;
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
        <ul className="flex flex-col gap-1">
          {PLACES.map(({ face: id, label, Icon }) => (
            <li key={id}>
              <Button
                variant="ghost"
                size="sm"
                aria-label={label}
                aria-current={face === id ? "page" : undefined}
                onClick={() => onNavigate(id)}
                className={cn(
                  "h-10 w-full justify-start gap-2.5 text-sm font-normal text-ink-2 sm:h-10",
                  collapsed && "justify-center px-0",
                  face === id && "bg-board font-medium text-ink"
                )}
              >
                <Icon className="size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
                {!collapsed && label}
              </Button>
            </li>
          ))}
        </ul>
        {!collapsed && <Skills onAsk={onAsk} close={closeMenu} />}
      </nav>

      {/* Bottom footer: Need Help + Settings */}
      <div className="shrink-0 border-t border-hairline p-2">
        <div className="flex flex-col gap-1">
          <DeskSheet collapsed={collapsed} isAdmin={auth?.user?.role === "admin"} closeMenu={closeMenu} />
          <HelpSheet
            tickets={tickets}
            onSubmitTicket={onSubmitTicket}
            collapsed={collapsed}
            closeMenu={closeMenu}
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
            closeMenu={closeMenu}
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
        description="Today, Chat, Library, help, and settings."
      >
        <SidebarInner
          collapsed={false}
          isMobile
          closeMenu={() => props.onMobileOpenChange(false)}
          face={props.face}
          identity={props.identity}
          tickets={props.tickets}
          theme={props.theme}
          setTheme={props.setTheme}
          uiMode={props.uiMode}
          setUiMode={props.setUiMode}
          auth={props.auth}
          status={props.status}
          serverMode={props.serverMode}
          onSignedOut={props.onSignedOut}
          onNavigate={(next) => {
            props.onMobileOpenChange(false);
            props.onNavigate(next);
          }}
          onAsk={props.onAsk}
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
        identity={props.identity}
        tickets={props.tickets}
        theme={props.theme}
        setTheme={props.setTheme}
        uiMode={props.uiMode}
        setUiMode={props.setUiMode}
        auth={props.auth}
        status={props.status}
        serverMode={props.serverMode}
        onSignedOut={props.onSignedOut}
        onNavigate={props.onNavigate}
        onAsk={props.onAsk}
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
      <Menu className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
    </Button>
  );
}
