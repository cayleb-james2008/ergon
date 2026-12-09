import { PLACES } from "@/shell/PhoneNav";
import { useEffect, useState } from "react";
import { BookOpen, CheckCircle2, ChevronDown, ChevronRight, FolderOpen, Globe, LoaderCircle, Menu, MessageSquare, Plus, Share2, Users, PanelLeftClose, PanelLeftOpen, Pin as PinIcon, Wrench } from "lucide-react";
import { VaulSideDrawer } from "@/chrome/FocusSheet";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { AgentMenu } from "@/shell/AgentMenu";
import { AgentIcon } from "@/components/AgentIcon";
import { ErgonLogo } from "@/shell/ErgonLogo";
import { FilePreviewTrigger } from "@/shell/FilePreviewSheet";
import { usePins, requestOpenApp } from "@/lib/pins";
import { BrainSheet } from "@/shell/BrainSheet";
import { HelpSheet } from "@/shell/HelpSheet";
import { SettingsSheet } from "@/shell/SettingsSheet";
import { useMediaQuery } from "@/lib/useMediaQuery";
import { listSpaces, onSpaceChanged, said, type SpaceRow } from "@/lib/spaces";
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
  /** The chat on screen, opening another one, and starting a new one. */
  threadId: string;
  onOpenThread: (id: string) => void;
  onNewChat: () => void;
  onSaveIdentity: (patch: { name?: string; icon?: string; tone?: string; personality?: string }) => Promise<unknown>;
  onSubmitTicket: (input: {
    summary: string;
    details: string;
    includeDiagnostics: boolean;
    includeScreen: boolean;
  }) => Promise<SupportTicket | null>;
};

/** A section title that folds its list away; the choice is remembered on this computer. */
function useFolded(key: string) {
  const k = `ergon:folded:${key}`;
  const [folded, setFolded] = useState(() => window.localStorage.getItem(k) === "1");
  const toggle = () => setFolded((f) => { window.localStorage.setItem(k, f ? "0" : "1"); return !f; });
  return [folded, toggle] as const;
}
function FoldTitle({ icon: Icon, title, folded, onToggle }: { icon: typeof Globe; title: string; folded: boolean; onToggle: () => void }) {
  return (
    <h2 className="pb-1">
      <button type="button" aria-expanded={!folded} onClick={onToggle} className="focus-ring tactile-control flex h-8 w-full items-center gap-2 rounded-lg px-2.5 text-left text-sm font-medium text-ink hover:bg-board">
        <Icon className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
        <span className="flex-1">{title}</span>
        {folded ? <ChevronRight className="size-4 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" /> : <ChevronDown className="size-4 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />}
      </button>
    </h2>
  );
}

/** What the person pinned: one click opens it. */
function Pinned({ user, onAsk, onNavigate, close, collapsed }: { user?: string; onAsk: (text: string) => void; onNavigate: (next: AppFace) => void; close?: () => void; collapsed?: boolean }) {
  const { pins } = usePins(user);
  const [folded, toggle] = useFolded("pinned");
  if (pins.length === 0) return null;
  const row = "h-9 w-full justify-start gap-2.5 text-sm font-normal text-ink-2";
  return (
    <section aria-label="Pinned" className="mt-4">
      {!collapsed && <FoldTitle icon={PinIcon} title="Pinned" folded={folded} onToggle={toggle} />}
      <ul hidden={folded && !collapsed}>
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

/** The person's chats under the Chat button: fold it away, open one, or start a new one. */
function Chats({ activeId, onOpen, onNew, folded }: { activeId: string; onOpen: (id: string) => void; onNew: () => void; folded: boolean }) {
  const [rows, setRows] = useState<{ id: string; title: string; blank: boolean }[]>([]);
  useEffect(() => {
    let stop = false;
    const load = async () => {
      if (document.hidden) return;
      const r = await call<{ threads?: { id: string; title: string; kind: string; parent_session_id?: string | null }[] }>("/api/threads");
      if (!stop && r.ok) setRows((r.data.threads ?? []).filter((t) => t.kind === "main" || t.kind === "sub_chat").slice(0, 12).map((t) => ({ id: t.id, title: t.id === "main" ? "Main chat" : scrubUserText(t.title) || "New chat", blank: t.id !== "main" && !scrubUserText(t.title) })));
    };
    void load();
    const timer = window.setInterval(() => void load(), 8000);
    return () => { stop = true; window.clearInterval(timer); };
  }, [activeId]);
  return (
    <div className="mb-1 ml-3 border-l border-hairline pl-1" hidden={folded}>
      <ul>
        {rows.filter((c) => !(c.blank && c.id === activeId)).map((c) => (
          <li key={c.id}>
            <Button variant="ghost" size="sm" aria-current={activeId === c.id ? "true" : undefined} onClick={() => onOpen(c.id)} className={cn("h-8 w-full justify-start gap-2 text-sm font-normal text-ink-2", activeId === c.id && "bg-board font-medium text-ink")}>
              <MessageSquare className="size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
              <span className="min-w-0 truncate">{c.title}</span>
            </Button>
          </li>
        ))}
        <li>
          <Button variant="ghost" size="sm" onClick={onNew} className="h-8 w-full justify-start gap-2 text-sm font-normal text-ink-2">
            <Plus className="size-4 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />New chat
          </Button>
        </li>
      </ul>
    </div>
  );
}

/** Teams of helpers at work or recently done: one click opens the team's live view. */
function Teams({ teams, onOpenTeam, close }: { teams: SwarmSummary[]; onOpenTeam: (id: string) => void; close?: () => void }) {
  if (teams.length === 0) return null;
  return (
    <section aria-label="Your teams" className="mt-4">
      <h2 className="flex items-center gap-2 px-2.5 pb-1 text-sm font-medium text-ink"><Users className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />Teams</h2>
      <ul>
        {teams.slice(0, 6).map((t) => {
          const total = t.member_count ?? 0;
          const busy = t.working_count ?? 0;
          return (
            <li key={t.id}>
              <Button variant="ghost" size="sm" onClick={() => { close?.(); onOpenTeam(t.id); }} className="h-auto min-h-9 w-full justify-start gap-2.5 py-1.5 text-left text-sm font-normal text-ink-2">
                {busy > 0 ? (
                  <LoaderCircle className="size-3.5 shrink-0 animate-spin text-blue motion-reduce:animate-none" strokeWidth={1.75} aria-hidden="true" />
                ) : (
                  <CheckCircle2 className="size-3.5 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
                )}
                <span className="min-w-0">
                  <span className="block truncate text-ink">{scrubUserText(t.title) || "Team"}</span>
                  <span className="block text-[13px] tabular-nums text-ink-2">{busy > 0 ? `${busy} of ${total} working` : `${total} helpers, done`}</span>
                </span>
              </Button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

function useSpaces() {
  const [rows, setRows] = useState<SpaceRow[]>([]);
  useEffect(() => {
    let stop = false;
    let timer = 0;
    const load = async () => {
      if (!document.hidden) {
        const r = await listSpaces();
        if (!stop && r.ok) setRows(r.data.spaces);
      }
      if (!stop) timer = window.setTimeout(() => void load(), 60000);
    };
    void load();
    const again = () => void load();
    window.addEventListener("ergon:spaces-changed", again);
    // The server says at once when a space changes; the slow timer only covers a dropped stream.
    const hear = onSpaceChanged(null, again);
    return () => { stop = true; window.clearTimeout(timer); window.removeEventListener("ergon:spaces-changed", again); hear(); };
  }, []);
  return rows;
}

/** With the sidebar folded one icon still reaches Spaces: the one open, else the newest, else the page to share a folder. */
function SpacesRail({ activeId, onOpen, onNew, close }: { activeId: string | null; onOpen: (id: string) => void; onNew: () => void; close?: () => void }) {
  const rows = useSpaces();
  const busy = rows.some((s) => s.working.length > 0);
  return (
    <section aria-label="Spaces" className="mt-4">
      <Button variant="ghost" size="sm" aria-label="Spaces" title={busy ? "Spaces — agent working" : "Spaces"} aria-current={activeId ? "page" : undefined} onClick={() => { close?.(); const go = rows.find((s) => s.id === activeId) ?? rows[0]; if (go) onOpen(go.id); else onNew(); }}
        className={cn("relative h-10 w-full justify-center px-0 text-sm font-normal text-ink-2 sm:h-10", activeId && "bg-board text-ink")}>
        <Share2 className={cn("size-4 shrink-0", busy ? "text-blue" : "text-icon")} strokeWidth={1.5} aria-hidden="true" />
        {busy && <LoaderCircle className="absolute right-2 top-2 size-3 shrink-0 animate-spin text-blue motion-reduce:animate-none" strokeWidth={1.75} aria-hidden="true" />}
      </Button>
    </section>
  );
}

/** Folders shared with you or by you: one tap opens the space; a dot shows an agent is working in it. */
function Spaces({ activeId, onOpen, onNew, close }: { activeId: string | null; onOpen: (id: string) => void; onNew: () => void; close?: () => void }) {
  const rows = useSpaces();
  const [folded, toggle] = useFolded("spaces");
  return (
    <section aria-label="Spaces" className="mt-4">
      <FoldTitle icon={Share2} title="Spaces" folded={folded} onToggle={toggle} />
      <ul hidden={folded}>
        {rows.slice(0, 8).map((s) => (
          <li key={s.id}>
            <Button variant="ghost" size="sm" aria-current={activeId === s.id ? "page" : undefined} onClick={() => { close?.(); onOpen(s.id); }}
              className={cn("h-auto min-h-10 w-full justify-start gap-2.5 py-1.5 text-left text-sm font-normal text-ink-2 sm:h-auto", activeId === s.id && "bg-board font-medium text-ink")}>
              {s.working.length > 0 ? (
                <LoaderCircle className="size-3.5 shrink-0 animate-spin text-blue motion-reduce:animate-none" strokeWidth={1.75} aria-hidden="true" />
              ) : s.here.length > 0 ? (
                <Users className="size-3.5 shrink-0 text-dot-green" strokeWidth={1.75} aria-hidden="true" />
              ) : (
                <FolderOpen className="size-3.5 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
              )}
              <span className="min-w-0">
                <span className="block truncate text-ink">{s.title}</span>
                <span className="block truncate text-[13px] text-ink-2">{s.working.length > 0 ? (s.working[0] === "You" ? "Your agent is working" : `${s.working[0]}'s agent is working`) : s.computer && !s.computer.online ? `${s.computer.name} is off` : s.here.length > 0 ? (s.here.every((n) => n === "You") ? "Just you here" : `${s.here.map(said).join(", ")} here`) : `Shared by ${said(s.host_name)}`}</span>
              </span>
            </Button>
          </li>
        ))}
      </ul>
      {!folded && (
        <Button variant="ghost" size="sm" onClick={() => { close?.(); onNew(); }} className="h-9 w-full justify-start gap-2.5 text-sm font-normal text-ink-2">
          <Plus className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />Share a folder
        </Button>
      )}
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
              <BookOpen className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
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
  threadId,
  onOpenThread,
  onNewChat,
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
  const [chatsFolded, toggleChats] = useFolded("chats");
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
            <li key={id} className="relative">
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
              {id === "chat" && !collapsed && (
                <>
                  <button type="button" aria-label={chatsFolded ? "Show your chats" : "Hide your chats"} aria-expanded={!chatsFolded} onClick={toggleChats} className="focus-ring tactile-control absolute right-1 top-1.5 flex size-7 items-center justify-center rounded-md text-icon hover:bg-track">
                    {chatsFolded ? <ChevronRight className="size-4" strokeWidth={1.75} aria-hidden="true" /> : <ChevronDown className="size-4" strokeWidth={1.75} aria-hidden="true" />}
                  </button>
                  <Chats activeId={threadId} onOpen={onOpenThread} onNew={onNewChat} folded={chatsFolded} />
                </>
              )}
            </li>
          ))}
        </ul>
        <Pinned user={auth?.user?.id} onAsk={onAsk} onNavigate={onNavigate} close={closeMenu} collapsed={collapsed} />
        {collapsed ? <SpacesRail activeId={face === "space" ? spaceId : null} onOpen={onOpenSpace} onNew={onNewSpace} close={closeMenu} /> : <Spaces activeId={face === "space" ? spaceId : null} onOpen={onOpenSpace} onNew={onNewSpace} close={closeMenu} />}
        {!collapsed && <Teams teams={teams} onOpenTeam={onOpenTeam} close={closeMenu} />}
        {!collapsed && <Skills onAsk={onAsk} close={closeMenu} />}
      </nav>

      {/* Bottom footer: Need Help + Settings */}
      <div className="shrink-0 border-t border-hairline p-2">
        <div className="flex flex-col gap-1">
          <BrainSheet collapsed={collapsed} agentName={identity.name?.trim() || "Companion"} closeMenu={closeMenu} />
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
          teams={props.teams}
          onOpenTeam={props.onOpenTeam}
          spaceId={props.spaceId}
          onOpenSpace={props.onOpenSpace}
          onNewSpace={props.onNewSpace}
          threadId={props.threadId}
          onOpenThread={(id) => { props.onMobileOpenChange(false); props.onOpenThread(id); }}
          onNewChat={() => { props.onMobileOpenChange(false); props.onNewChat(); }}
          onSubmitTicket={props.onSubmitTicket}
          onSaveIdentity={props.onSaveIdentity}
        />
      </VaulSideDrawer>
    );
  }

  return (
    <aside
      aria-label="Workspace sidebar"
      className={cn("relative hidden shrink-0 border-r border-hairline bg-surface sm:block", props.expanded ? "w-[236px]" : "w-[56px]")}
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
        threadId={props.threadId}
        onOpenThread={props.onOpenThread}
        onNewChat={props.onNewChat}
        onSubmitTicket={props.onSubmitTicket}
        onSaveIdentity={props.onSaveIdentity}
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
