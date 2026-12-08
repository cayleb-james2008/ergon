import { lazy, Suspense, useCallback, useEffect, useState } from "react";
import { Toaster } from "sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import { Sidebar } from "@/shell/Sidebar";
import { TopBar } from "@/shell/TopBar";
import { VoiceCall } from "@/shell/VoiceCall";
import { ManagementShell, type ManagementSection } from "@/shell/ManagementShell";
import { CommandMenu } from "@/shell/CommandMenu";
import { AuthGate } from "@/shell/AuthGate";
import { ErrorBoundary } from "@/chrome/ErrorBoundary";
import { Button } from "@/components/ui/button";
import { IdentitySheet } from "@/shell/IdentitySheet";
import { InspectorSheet } from "@/shell/InspectorSheet";
import { ChatSpine } from "@/views/ChatSpine";
import { Today } from "@/views/Today";
import { Library } from "@/views/Library";
import { WorkPanel } from "@/views/WorkPanel";
import { SpaceStart } from "@/views/SpaceStart";
import { SpaceView } from "@/views/SpaceView";
import { joinFromHash, ROLE_WORDS, spaceAct, type SpaceRole } from "@/lib/spaces";
import { toast } from "sonner";
import { VaulSideDrawer } from "@/chrome/FocusSheet";
import { useMediaQuery } from "@/lib/useMediaQuery";
import { PhoneBanner } from "@/shell/PhoneBanner";
import { PhoneNav } from "@/shell/PhoneNav";
import { withViewTransition } from "@/lib/viewTransition";

// Loaded on first use so a phone opening Today downloads less.
const LiveAgentView = lazy(() => import("@/views/LiveAgentView").then((m) => ({ default: m.LiveAgentView })));
// Warm the Live View chunk once the app is idle so opening Workspace never blanks the page.
const warmLive = () => void import("@/views/LiveAgentView");
if (typeof window !== "undefined") setTimeout(warmLive, 1500);
const ManageApp = lazy(() => import("@/views/ManageApp").then((m) => ({ default: m.ManageApp })));
import {
  useErgonState,
  useThemeSetting,
  useUiModeSetting,
  type AppFace,
} from "@/state/useErgonState";

const PANEL_KEY = "ergon.panel.width";
const PANEL_MIN = 320;
const PANEL_MAX = 720;

export function App() {
  const [theme, setTheme] = useThemeSetting();
  const [uiMode, setUiMode] = useUiModeSetting();
  const ergon = useErgonState();
  const wide = useMediaQuery("(min-width: 1280px)");

  const [sidebarExpanded, setSidebarExpanded] = useState(() =>
    typeof window !== "undefined" ? window.innerWidth >= 1024 : true
  );
  const [mobileSidebarOpen, setMobileSidebarOpen] = useState(false);
  const [commandOpen, setCommandOpen] = useState(false);
  const [panelW, setPanelW] = useState(() => Math.min(PANEL_MAX, Math.max(PANEL_MIN, Number(localStorage.getItem(PANEL_KEY)) || 400)));
  const resizePanel = (w: number) => {
    const next = Math.min(PANEL_MAX, Math.max(PANEL_MIN, Math.round(w)));
    setPanelW(next);
    localStorage.setItem(PANEL_KEY, String(next));
  };
  const dragPanel = (e: React.PointerEvent) => {
    e.preventDefault();
    const move = (m: PointerEvent) => resizePanel(window.innerWidth - m.clientX);
    const up = () => { window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", up); };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };
  const [identityOpen, setIdentityOpen] = useState(false);
  const [inspectorOpen, setInspectorOpen] = useState(false);
  const [mgmtSection, setMgmtSection] = useState<ManagementSection>("command");
  // The shared folder on screen, or "new" while choosing one to share.
  const [spaceId, setSpaceId] = useState<string | null>(null);

  // v0.51.0: the Management console only renders where the server allows it. Asking for /manage on an
  // employee install used to render the console and fire eleven /api/management/* requests that all
  // answered 403; now it says so plainly instead.
  const canManage = ergon.managementCompiled && Boolean(ergon.auth) &&
    (ergon.auth?.auth_required
      ? Boolean(ergon.auth.authenticated && ergon.auth.user?.is_admin)
      : ergon.serverMode === "manager" || Boolean(ergon.auth?.user?.is_admin));
  const wantsManage = ergon.face === "manage";
  const showManage = canManage;
  const isManagementApp = canManage && wantsManage;
  const manageBlocked = !canManage && wantsManage;

  useEffect(() => {
    const onOpenIdentity = () => setIdentityOpen(true);
    window.addEventListener("ergon:open-identity", onOpenIdentity);
    return () => window.removeEventListener("ergon:open-identity", onOpenIdentity);
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setCommandOpen((v) => !v);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const navigateFace = useCallback(
    (next: AppFace) => {
      const targetId =
        next === "today"
          ? "today-view"
          : next === "library"
            ? "library-view"
            : next === "chat"
          ? "chat-spine-view"
          : next === "live"
            ? "live-agent-view"
            : "manage-app-view";
      withViewTransition(() => {
        ergon.setFace(next);
      }, targetId);
    },
    [ergon]
  );

  const openSpace = useCallback((id: string) => {
    setSpaceId(id);
    navigateFace("space");
    window.dispatchEvent(new Event("ergon:spaces-changed"));
  }, [navigateFace]);
  const spaceGone = useCallback(() => {
    setSpaceId(null);
    navigateFace("today");
    window.dispatchEvent(new Event("ergon:spaces-changed"));
  }, [navigateFace]);

  // A link someone sent (#space=<id>&t=<token>) joins that space once, then clears itself from the address.
  const signedIn = !ergon.authLoading && Boolean(ergon.auth) && (!ergon.auth?.auth_required || Boolean(ergon.auth.authenticated));
  useEffect(() => {
    if (!signedIn) return;
    const tryJoin = () => {
      const join = joinFromHash(window.location.hash);
      if (!join) return;
      window.history.replaceState(null, "", window.location.pathname + window.location.search);
      void spaceAct<{ title?: string; you_can?: SpaceRole }>({ action: "join", space: join.space, token: join.token }).then((r) => {
        if (!r.ok) return void toast.error(r.error || "That link did not work.");
        toast.success(`You joined ${r.data.title ?? "the space"}${r.data.you_can ? ` and can ${ROLE_WORDS[r.data.you_can].label.toLowerCase()}` : ""}.`);
        openSpace(join.space);
      });
    };
    tryJoin();
    window.addEventListener("hashchange", tryJoin);
    return () => window.removeEventListener("hashchange", tryJoin);
  }, [signedIn, openSpace]);

  const resolvedTheme =
    theme === "system"
      ? typeof window !== "undefined" &&
        window.matchMedia?.("(prefers-color-scheme: dark)").matches
        ? "dark"
        : "light"
      : theme;

  const agentName = ergon.identity.name?.trim() || "Agent";

  useEffect(() => {
    if (typeof document === "undefined") return;
    document.title = isManagementApp ? "Ergon Control Center" : `${agentName} — Ergon`;
  }, [agentName, isManagementApp]);

  if (ergon.authLoading) {
    return (
      <div className="grid min-h-dvh place-items-center bg-canvas text-sm text-ink-2">
        Starting Ergon…
      </div>
    );
  }

  if (ergon.auth?.auth_required && !ergon.auth.authenticated) {
    return <AuthGate auth={ergon.auth} onAuthenticated={async () => window.location.reload()} />;
  }

  if (manageBlocked) {
    return (
      <div className="grid min-h-dvh place-items-center bg-canvas p-6 text-ink">
        <div className="flex w-full max-w-md flex-col gap-3 rounded-lg border border-hairline bg-surface p-5 shadow-card">
          <h1 className="text-title font-medium text-ink">
            The Management console is not available on this device
          </h1>
          <p className="text-sm text-ink-2">
            This install runs the Employee workspace. Open the Ergon Control Center on a manager
            install, or sign in as an administrator.
          </p>
          <div>
            <Button onClick={() => window.location.assign("/")}>Back to the workspace</Button>
          </div>
        </div>
      </div>
    );
  }

  const openTicketsCount = ergon.tickets.filter((t) => {
    const s = String(t.status || "open").toLowerCase();
    return s !== "resolved" && s !== "closed" && s !== "fixed";
  }).length;
  const onlineNodesCount = ergon.nodes.filter(
    (n) => n.status === "online" || n.remote_active
  ).length;
  const pendingPromosCount = ergon.promotions.filter((p) => p.status === "pending").length;

  const panelOpen = ergon.splitPane && ergon.face === "chat" && !isManagementApp;
  const chatEl = (
    <ChatSpine
      threadId={ergon.threadId}
      identity={ergon.identity}
      messages={ergon.messages}
      draft={ergon.draft}
      setDraft={ergon.setDraft}
      attachments={ergon.attachments}
      onRemoveAttachment={(path) => ergon.setAttachments((prev) => prev.filter((p) => p !== path))}
      busy={ergon.busy}
      runStartedMs={ergon.runStartedMs}
      thoughts={ergon.thoughts}
      onSend={(text) => ergon.sendMessage(text)}
      onCancel={ergon.cancelRun}
      onUploadFiles={ergon.uploadFiles}
      onCardAction={ergon.handleCardAction}
      onGoalFinished={ergon.reloadAuth}
      files={ergon.files}
      onOpenLiveView={(swarmId) => {
        void ergon.loadSwarm(swarmId);
        navigateFace("live");
      }}
    />
  );
  const liveEl = (
    <LiveAgentView
      uiMode={uiMode}
      busy={ergon.busy}
      runStartedMs={ergon.runStartedMs}
      thoughts={ergon.thoughts}
      toolActivities={ergon.toolActivities}
      tasks={ergon.tasks}
      activeSwarm={ergon.activeSwarm}
      onSelectSwarm={ergon.loadSwarm}
      onPostBoardMessage={ergon.handleSwarmMessage}
      onSwitchWorkerModel={ergon.handleSwitchWorkerModel}
      onKillSwarm={ergon.handleKillSwarm}
      onOpenInspector={() => setInspectorOpen(true)}
    />
  );

  return (
    <ErrorBoundary>
    <TooltipProvider>
      {isManagementApp ? (
        <ManagementShell
          section={mgmtSection}
          onSelectSection={setMgmtSection}
          counts={{
            swarms: ergon.managementSwarms.length,
            tickets: openTicketsCount,
            onlineNodes: onlineNodesCount,
            promotions: pendingPromosCount,
          }}
          security={ergon.managementSecurity}
          streamStatus={ergon.streamStatus}
          serverMode={ergon.serverMode}
          theme={theme}
          setTheme={setTheme}
          uiMode={uiMode}
          setUiMode={setUiMode}
          auth={ergon.auth}
          status={ergon.status}
          onSignedOut={async () => window.location.reload()}
          onOpenCommandMenu={() => setCommandOpen(true)}
          onExitManagement={() => navigateFace("today")}
        >
          <Suspense fallback={null}>
          <ManageApp
            signedInName={ergon.auth?.user?.display_name || ergon.auth?.user?.username || undefined}
            section={mgmtSection}
            onSelectSection={setMgmtSection}
            nodes={ergon.nodes}
            tickets={ergon.tickets}
            auditEntries={ergon.auditEntries}
            auditChainVerified={ergon.auditChainVerified}
            promotions={ergon.promotions}
            managementSwarms={ergon.managementSwarms}
            managementSecurity={ergon.managementSecurity}
            activeSwarm={ergon.activeSwarm}
            solverSwarm={ergon.solverSwarm}
            finishedTasks={ergon.tasks.filter((t) => t.status === "done")}
            onLoad={ergon.loadManagementData}
            onDelegateSwarm={ergon.handleDelegateManagementSwarm}
            onSelectSwarm={ergon.loadSwarm}
            onPostSwarmMessage={ergon.handleSwarmMessage}
            onSwitchWorkerModel={ergon.handleSwitchWorkerModel}
            onKillSwarm={ergon.handleKillSwarm}
            onDelegateTicket={ergon.handleDelegateTicket}
            onSelectTicketSwarm={ergon.handleLoadTicketSwarm}
            onNodeAction={ergon.handleNodeAction}
            onDisconnectNode={ergon.handleDisconnectNode}
            onApprovePromotion={ergon.handleApprovePromotion}
            onRejectPromotion={ergon.handleRejectPromotion}
          />
          </Suspense>
        </ManagementShell>
      ) : (
        <div className="flex h-dvh w-full max-w-full overflow-hidden bg-canvas text-ink">
          <Sidebar
            expanded={sidebarExpanded}
            onToggleExpanded={() => setSidebarExpanded((v) => !v)}
            mobileOpen={mobileSidebarOpen}
            onMobileOpenChange={setMobileSidebarOpen}
            face={ergon.face}
            identity={ergon.identity}
            tickets={ergon.tickets}
            theme={theme}
            setTheme={setTheme}
            uiMode={uiMode}
            setUiMode={setUiMode}
            auth={ergon.auth}
            status={ergon.status}
            serverMode={ergon.serverMode}
            onSignedOut={async () => window.location.reload()}
            onNavigate={navigateFace}
            threadId={ergon.threadId}
            onOpenThread={(id) => { navigateFace("chat"); void ergon.openThread(id); }}
            onNewChat={() => {
              navigateFace("chat");
              // An empty chat is already a new one. Either way the cursor goes where the person is about to type.
              const empty = ergon.threadId !== "main" && ergon.messages.length === 0;
              void (empty ? Promise.resolve() : ergon.newChat()).then(() => requestAnimationFrame(() => document.getElementById("composer-input")?.focus()));
            }}
            onAsk={(text) => {
              navigateFace("chat");
              void ergon.sendMessage(text);
            }}
            teams={ergon.tasks.filter((t) => (t.member_count ?? 0) > 0)}
            onOpenTeam={(id) => {
              void ergon.loadSwarm(id);
              navigateFace("live");
            }}
            spaceId={spaceId}
            onOpenSpace={openSpace}
            onNewSpace={() => { setSpaceId("new"); navigateFace("space"); }}
            onSubmitTicket={ergon.fileSupportTicket}
            onSaveIdentity={ergon.saveIdentity}
          />

          <div className="flex min-w-0 max-w-full flex-1 flex-col overflow-hidden">
            <TopBar
              face={ergon.face}
              onFaceChange={navigateFace}
              uiMode={uiMode}
              showManage={showManage}
              splitPane={ergon.splitPane}
              onToggleSplit={() => ergon.setSplitPane((v) => !v)}
              onOpenMobileSidebar={() => setMobileSidebarOpen(true)}
              onOpenCommandMenu={() => setCommandOpen(true)}
              onOpenInspector={() => setInspectorOpen(true)}
              callButton={
                <VoiceCall
                  agentName={agentName}
                  canStart={ergon.face === "chat"}
                  messages={ergon.messages}
                  busy={ergon.busy}
                  onSpeech={(text) => void ergon.sendMessage(text)}
                />
              }
            />

            <PhoneBanner />
            <main className="flex min-h-0 min-w-0 max-w-full flex-1 overflow-hidden">
              <Suspense fallback={null}>
              {ergon.face === "live" ? (
                liveEl
              ) : ergon.face === "space" ? (
                spaceId && spaceId !== "new" ? (
                  <SpaceView spaceId={spaceId} onGone={spaceGone} onShareMore={() => setSpaceId("new")} />
                ) : (
                  <SpaceStart files={ergon.files} onShared={openSpace} onCancel={() => { setSpaceId(null); navigateFace("today"); }} />
                )
              ) : ergon.face === "library" ? (
                <Library files={ergon.files} user={ergon.auth?.user?.id} />
              ) : ergon.face === "today" ? (
                <Today
                  personName={ergon.auth?.user?.display_name || ergon.auth?.user?.username || "You"}
                  agentName={agentName}
                  busy={ergon.busy}
                  tasks={ergon.tasks}
                  files={ergon.files}
                  onWatch={(swarmId) => {
                    void ergon.loadSwarm(swarmId);
                    navigateFace("live");
                  }}
                />
              ) : (
                <>
                  <div className="flex min-h-0 min-w-0 flex-1 flex-col">{chatEl}</div>
                  {panelOpen && wide && (
                    <aside aria-label="Workspace panel" style={{ width: panelW }} className="relative hidden min-h-0 shrink-0 border-l border-hairline xl:flex xl:flex-col">
                      <div role="separator" aria-orientation="vertical" aria-label="Resize workspace panel" aria-valuemin={PANEL_MIN} aria-valuemax={PANEL_MAX} aria-valuenow={panelW} tabIndex={0}
                        onPointerDown={dragPanel}
                        onKeyDown={(e) => { if (e.key === "ArrowLeft") resizePanel(panelW + 24); if (e.key === "ArrowRight") resizePanel(panelW - 24); }}
                        className="absolute inset-y-0 -left-3 z-10 w-6 cursor-col-resize transition-colors hover:bg-hairline focus-visible:bg-hairline focus-visible:outline-none" />
                      <WorkPanel watch={liveEl} files={ergon.files} />
                    </aside>
                  )}
                </>
              )}
              </Suspense>
            </main>
            <PhoneNav face={ergon.face} onNavigate={navigateFace} />
          </div>
        </div>
      )}

      {!isManagementApp && identityOpen && (
        <IdentitySheet
          open={identityOpen}
          onOpenChange={setIdentityOpen}
          identity={ergon.identity}
          onSave={ergon.saveIdentity}
          onReroll={ergon.rerollIdentity}
        />
      )}

      {panelOpen && !wide && (
        <VaulSideDrawer open onOpenChange={() => ergon.setSplitPane(false)} side="right" title="Workspace" description="Watch your agent, browse files, open company apps.">
          <WorkPanel watch={liveEl} files={ergon.files} />
        </VaulSideDrawer>
      )}

      <CommandMenu
        open={commandOpen}
        onOpenChange={setCommandOpen}
        agentName={agentName}
        uiMode={uiMode}
        showManage={showManage}
        inManagement={isManagementApp}
        onSelectManagementSection={setMgmtSection}
        tasks={ergon.tasks}
        files={ergon.files}
        onNavigate={navigateFace}
        onOpenSwarm={(id) => {
          void ergon.loadSwarm(id);
          navigateFace("live");
        }}
        onOpenInspector={() => setInspectorOpen(true)}
      />

      {!isManagementApp && inspectorOpen && (
        <InspectorSheet
          open={inspectorOpen}
          onOpenChange={setInspectorOpen}
          files={ergon.files}
          harnessStatus={ergon.harnessStatus}
          onLoadHarness={ergon.loadHarness}
          onReconcileHarness={ergon.handleReconcileHarness}
        />
      )}

      <Toaster
        theme={resolvedTheme}
        position="bottom-right"
        visibleToasts={1}
        mobileOffset={{ bottom: "calc(env(safe-area-inset-bottom) + 96px)", left: 16, right: 16 }}
        toastOptions={{
          style: {
            background: "var(--surface)",
            color: "var(--ink)",
            border: "1px solid var(--hairline)",
            borderRadius: "var(--radius-lg)",
          },
        }}
      />
    </TooltipProvider>
    </ErrorBoundary>
  );
}

export default App;
