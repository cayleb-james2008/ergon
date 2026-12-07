import { PLACES } from "@/shell/PhoneNav";
import { useEffect, useState } from "react";
import { Globe, Menu, Plus, Share2, Users, PanelLeftClose, PanelLeftOpen, Pin as PinIcon, Sparkles, Wrench } from "lucide-react";
import { VaulSideDrawer } from "@/chrome/FocusSheet";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { AgentMenu } from "@/shell/AgentMenu";
import { AgentIcon } from "@/components/AgentIcon";
import { ErgonLogo } from "@/shell/ErgonLogo";
import { FilePreviewTrigger } from "@/shell/FilePreviewSheet";
import { usePins, requestOpenApp } from "@/lib/pins";
import { BrainSheet } from "@/shell/BrainSheet";
import { DeskSheet } from "@/shell/DeskSheet";
import { HelpSheet } from "@/shell/HelpSheet";
import { SettingsSheet } from "@/shell/SettingsSheet";
import { useMediaQuery } from "@/lib/useMediaQuery";
import { listSpaces, type SpaceRow } from "@/lib/spaces";
import { call, type AuthMePayload, type Status, type SupportTicket } from "@/lib/api";
import { scrubUserText, type AgentIdentity, type SwarmSummary } from "@/lib/v050";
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
  /** Teams of helpers the agent has started, newest first. */
  teams: SwarmSummary[];
  onOpenTeam: (swarmId: string) => void;
  /** The space on screen, if any; opening one, or sharing a new folder. */
  spaceId: string | null;
  onOpenSpace: (id: string) => void;
  onNewSpace: () => void;
  onSaveIdentity: (patch: { name?: string; icon?: string; tone?: string; personality?: string }) => Promise<unknown>;
  onSubmitTicket: (input: {
    summary: string;
    details: string;
    includeDiagnostics: boolean;
    includeScreen: boolean;
  }) => Promise<SupportTicket | null>;
};

/** What the person pinned: one click opens it. */
function Pinned({ user, onAsk, onNavigate, close, collapsed }: { user?: string; onAsk: (text: string) => void; onNavigate: (next: AppFace) => void; close?: () => void; collapsed?: boolean }) {
  const { pins } = usePins(user);
  if (pins.length === 0) return null;
  const row = "h-9 w-full justify-start gap-2.5 text-sm font-normal text-ink-2";
  return (
    <section aria-label="Pinned" className="mt-4">
      {!collapsed && <h2 className="flex items-center gap-2 px-2.5 pb-1 text-sm font-medium text-ink"><PinIcon className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />Pinned</h2>}
      <ul>
        {pins.map((p) => (
          <li key={`${p.kind}-${p.id}`}>
            {p.kind === "file" && p.path ? (
              <FilePreviewTrigger company collapsed={collapsed} file={{ path: p.path, name: p.name, size: 0, mtime_ms: 0, ext: p.ext ?? "" }} />
            ) : (
              <Button variant="ghost" size="sm" aria-label={p.name} className={cn(row, collapsed && "justify-center px-0")} onClick={() => {
                close?.();
                if (p.kind === "app") { onNavigate("library"); requestOpenApp(p); } else onAsk(`Use ${p.name}.`);
              }}>
                {p.kind === "app" ? <Globe className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" /> : <Wrench className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />}
                {!collapsed && <span className="min-w-0 truncate">{p.name}</span>}
              </Button>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}

/** Teams of helpers at work or recently done: one click opens the team's live view. */
function Teams({ teams, onOpenTeam, close }: { teams: SwarmSummary[]; onOpenTeam: (id: string) => void; close?: () => void }) {
  if (teams.length === 0) return null;
  return (
    <section aria-label="Your teams" className="mt-4">
      <h2 className="flex items-center gap-2 px-2.5 pb-1 text-sm font-medium text-ink"><Users className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />Teams</h2>
      <ul>
        {teams.slice(0, 6).map((t) => {
          const total = t.member_count ?? 0;
          const busy = t.working_count ?? 0;
          return (
            <li key={t.id}>
              <Button variant="ghost" size="sm" onClick={() => { close?.(); onOpenTeam(t.id); }} className="h-auto min-h-9 w-full justify-start gap-2.5 py-1.5 text-left text-sm font-normal text-ink-2">
                <span className={cn("size-2 shrink-0 rounded-full", busy > 0 ? "bg-blue" : "bg-track")} aria-hidden="true" />
                <span className="min-w-0">
                  <span className="block truncate text-ink">{scrubUserText(t.title) || "Team"}</span>
                  <span className="block text-[13px] text-ink-2">{busy > 0 ? `${busy} of ${total} working` : `${total} helpers, done`}</span>
                </span>
              </Button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

/** Folders shared with you or by you: one tap opens the space; a dot shows an agent is working in it. */
function Spaces({ activeId, onOpen, onNew, close }: { activeId: string | null; onOpen: (id: string) => void; onNew: () => void; close?: () => void }) {
  const [rows, setRows] = useState<SpaceRow[]>([]);
  useEffect(() => {
    let stop = false;
    let timer = 0;
    const load = async () => {
      if (!document.hidden) {
        const r = await listSpaces();
        if (!stop && r.ok) setRows(r.data.spaces);
      }
      if (!stop) timer = window.setTimeout(() => void load(), 8000);
    };
    void load();
    const again = () => void load();
    window.addEventListener("ergon:spaces-changed", again);
    return () => { stop = true; window.clearTimeout(timer); window.removeEventListener("ergon:spaces-changed", again); };
  }, []);
  return (
    <section aria-label="Spaces" className="mt-4">
      <h2 className="flex items-center gap-2 px-2.5 pb-1 text-sm font-medium text-ink"><Share2 className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />Spaces</h2>
      <ul>
        {rows.slice(0, 8).map((s) => (
          <li key={s.id}>
            <Button variant="ghost" size="sm" aria-current={activeId === s.id ? "page" : undefined} onClick={() => { close?.(); onOpen(s.id); }}
              className={cn("h-auto min-h-10 w-full justify-start gap-2.5 py-1.5 text-left text-sm font-normal text-ink-2 sm:h-auto", activeId === s.id && "bg-board font-medium text-ink")}>
              <span className={cn("size-2 shrink-0 rounded-full", s.working.length > 0 ? "bg-blue" : s.here.length > 0 ? "bg-dot-green" : "bg-track")} aria-hidden="true" />
              <span className="min-w-0">
                <span className="block truncate text-ink">{s.title}</span>
                <span className="block truncate text-[13px] text-ink-2">{s.working.length > 0 ? `${s.working[0]}'s agent is working` : s.here.length > 0 ? `${s.here.join(", ")} here` : `Shared by ${s.host_name}`}</span>
              </span>
            </Button>
          </li>
        ))}
      </ul>
      <Button variant="ghost" size="sm" onClick={() => { close?.(); onNew(); }} className="h-9 w-full justify-start gap-2.5 text-sm font-normal text-ink-2">
        <Plus className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />Share a folder
      </Button>
    </section>
  );
}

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
  teams,
  onOpenTeam,
  spaceId,
  onOpenSpace,
  onNewSpace,
  onSubmitTicket,
  onSaveIdentity,
  isMobile,
  closeMenu,
}: Omit<SidebarProps, "expanded" | "onToggleExpanded" | "mobileOpen" | "onMobileOpenChange"> & {
  closeMenu?: () => void;
  collapsed: boolean;
  onToggleCollapse?: () => void;
  isMobile?: boolean;
}) {
  const [menuAt, setMenuAt] = useState<{ x: number; y: number } | null>(null);
  return (
    <div className="flex h-full min-h-0 flex-col bg-surface text-ink">
      {menuAt && <AgentMenu at={menuAt} identity={identity} onSave={onSaveIdentity} onClose={() => setMenuAt(null)} />}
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
                onContextMenu={id === "chat" ? (e) => { e.preventDefault(); setMenuAt({ x: e.clientX, y: e.clientY }); } : undefined}
                className={cn(
                  "h-10 w-full justify-start gap-2.5 text-sm font-normal text-ink-2 sm:h-10",
                  collapsed && "justify-center px-0",
                  face === id && "bg-board font-medium text-ink"
                )}
              >
                {id === "chat" ? <AgentIcon name={identity.icon} className="size-4 shrink-0 text-icon" /> : <Icon className="size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />}
                {!collapsed && label}
              </Button>
            </li>
          ))}
        </ul>
        <Pinned user={auth?.user?.id} onAsk={onAsk} onNavigate={onNavigate} close={closeMenu} collapsed={collapsed} />
        {!collapsed && <Spaces activeId={face === "space" ? spaceId : null} onOpen={onOpenSpace} onNew={onNewSpace} close={closeMenu} />}
        {!collapsed && <Teams teams={teams} onOpenTeam={onOpenTeam} close={closeMenu} />}
        {!collapsed && <Skills onAsk={onAsk} close={closeMenu} />}
      </nav>

      {/* Bottom footer: Need Help + Settings */}
      <div className="shrink-0 border-t border-hairline p-2">
        <div className="flex flex-col gap-1">
          <BrainSheet collapsed={collapsed} agentName={identity.name?.trim() || "Companion"} closeMenu={closeMenu} />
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

const WIDTH_KEY = "ergon.sidebar.width";
const MIN_W = 200;
const MAX_W = 420;

export function Sidebar(props: SidebarProps) {
  const isPhone = useMediaQuery("(max-width: 639px)");
  const [width, setWidth] = useState(() => Math.min(MAX_W, Math.max(MIN_W, Number(localStorage.getItem(WIDTH_KEY)) || 236)));
  const resize = (w: number) => {
    const next = Math.min(MAX_W, Math.max(MIN_W, Math.round(w)));
    setWidth(next);
    localStorage.setItem(WIDTH_KEY, String(next));
  };
  const drag = (e: React.PointerEvent) => {
    e.preventDefault();
    const move = (m: PointerEvent) => resize(m.clientX);
    const up = () => { window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", up); };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };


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
          teams={props.teams}
          onOpenTeam={props.onOpenTeam}
          spaceId={props.spaceId}
          onOpenSpace={props.onOpenSpace}
          onNewSpace={props.onNewSpace}
          onSubmitTicket={props.onSubmitTicket}
          onSaveIdentity={props.onSaveIdentity}
        />
      </VaulSideDrawer>
    );
  }

  return (
    <aside
      aria-label="Workspace sidebar"
      style={props.expanded ? { width } : undefined}
      className={cn("relative hidden shrink-0 border-r border-hairline bg-surface sm:block", !props.expanded && "w-[56px]")}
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
        teams={props.teams}
        onOpenTeam={props.onOpenTeam}
        spaceId={props.spaceId}
        onOpenSpace={props.onOpenSpace}
        onNewSpace={props.onNewSpace}
        onSubmitTicket={props.onSubmitTicket}
        onSaveIdentity={props.onSaveIdentity}
      />
      {props.expanded && (
        <div role="separator" aria-orientation="vertical" aria-label="Resize sidebar" aria-valuemin={MIN_W} aria-valuemax={MAX_W} aria-valuenow={width} tabIndex={0}
          onPointerDown={drag}
          onKeyDown={(e) => { if (e.key === "ArrowLeft") resize(width - 16); if (e.key === "ArrowRight") resize(width + 16); }}
          className="absolute inset-y-0 -right-3 z-10 w-6 cursor-col-resize transition-colors hover:bg-hairline focus-visible:bg-hairline focus-visible:outline-none" />
      )}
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
