import { lazy, Suspense, useCallback, useEffect, useState } from "react";
import { Toaster } from "sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import { Sidebar } from "@/shell/Sidebar";
import { TopBar } from "@/shell/TopBar";
import { VoiceDrawer } from "@/shell/VoiceDrawer";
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
import { PhoneNav } from "@/shell/PhoneNav";
import { withViewTransition } from "@/lib/viewTransition";

// Loaded on first use so a phone opening Today downloads less.
const LiveAgentView = lazy(() => import("@/views/LiveAgentView").then((m) => ({ default: m.LiveAgentView })));
const ManageApp = lazy(() => import("@/views/ManageApp").then((m) => ({ default: m.ManageApp })));
import {
  useErgonState,
  useThemeSetting,
  useUiModeSetting,
  type AppFace,
} from "@/state/useErgonState";

export function App() {
  const [theme, setTheme] = useThemeSetting();
  const [uiMode, setUiMode] = useUiModeSetting();
  const ergon = useErgonState();

  const [sidebarExpanded, setSidebarExpanded] = useState(() =>
    typeof window !== "undefined" ? window.innerWidth >= 1024 : true
  );
  const [mobileSidebarOpen, setMobileSidebarOpen] = useState(false);
  const [commandOpen, setCommandOpen] = useState(false);
  const [identityOpen, setIdentityOpen] = useState(false);
  const [inspectorOpen, setInspectorOpen] = useState(false);
  const [mgmtSection, setMgmtSection] = useState<ManagementSection>("command");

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

  const resolvedTheme =
    theme === "system"
      ? typeof window !== "undefined" &&
        window.matchMedia?.("(prefers-color-scheme: dark)").matches
        ? "dark"
        : "light"
      : theme;

  const agentName = ergon.identity.name?.trim() || "Companion";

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
    return <AuthGate auth={ergon.auth} onAuthenticated={ergon.reloadAuth} />;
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

  const showSplit =
    uiMode === "advanced" && ergon.splitPane && !isManagementApp;

  const openTicketsCount = ergon.tickets.filter((t) => {
    const s = String(t.status || "open").toLowerCase();
    return s !== "resolved" && s !== "closed" && s !== "fixed";
  }).length;
  const onlineNodesCount = ergon.nodes.filter(
    (n) => n.status === "online" || n.remote_active
  ).length;
  const pendingPromosCount = ergon.promotions.filter((p) => p.status === "pending").length;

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
          onSignedOut={ergon.reloadAuth}
          onOpenCommandMenu={() => setCommandOpen(true)}
          onExitManagement={() => navigateFace("today")}
        >
          <Suspense fallback={null}>
          <ManageApp
            signedInName={ergon.auth?.user?.display_name || ergon.auth?.user?.username || undefined}
            section={mgmtSection}
            onSelectSection={setMgmtSection}
            onSetUpByChat={() => {
              navigateFace("chat");
              void ergon.sendMessage("Help me set up my company.");
            }}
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
            onSignedOut={ergon.reloadAuth}
            onNavigate={navigateFace}
            onSubmitTicket={ergon.fileSupportTicket}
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
                <VoiceDrawer
                  threadId={ergon.threadId}
                  agentName={agentName}
                  onTranscriptSent={() => void ergon.reloadAuth()}
                />
              }
            />

            <main className="flex min-h-0 min-w-0 max-w-full flex-1 overflow-hidden">
              <Suspense fallback={null}>
              {showSplit ? (
                <div className="grid min-h-0 min-w-0 flex-1 xl:grid-cols-2">
                  <div className="flex min-h-0 min-w-0 flex-col border-r border-hairline">
                    <ChatSpine
                      threadId={ergon.threadId}
                      identity={ergon.identity}
                      messages={ergon.messages}
                      draft={ergon.draft}
                      setDraft={ergon.setDraft}
                      attachments={ergon.attachments}
                      onRemoveAttachment={(path) =>
                        ergon.setAttachments((prev) => prev.filter((p) => p !== path))
                      }
                      busy={ergon.busy}
                      runStartedMs={ergon.runStartedMs}
                      thoughts={ergon.thoughts}
                      onSend={(text) => ergon.sendMessage(text)}
                      onCancel={ergon.cancelRun}
                      onUploadFiles={ergon.uploadFiles}
                      onCardAction={ergon.handleCardAction}
                      onOpenLiveView={(swarmId) => {
                        void ergon.loadSwarm(swarmId);
                        navigateFace("live");
                      }}
                    />
                  </div>
                  <div className="hidden min-h-0 min-w-0 flex-col xl:flex">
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
                  </div>
                </div>
              ) : ergon.face === "live" ? (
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
              ) : ergon.face === "library" ? (
                <Library files={ergon.files} />
              ) : ergon.face === "today" ? (
                <Today
                  personName={ergon.auth?.user?.display_name || ergon.auth?.user?.username || "You"}
                  agentName={agentName}
                  busy={ergon.busy}
                  tasks={ergon.tasks}
                  files={ergon.files}
                  onAsk={(text) => {
                    navigateFace("chat");
                    void ergon.sendMessage(text);
                  }}
                  onWatch={(swarmId) => {
                    void ergon.loadSwarm(swarmId);
                    navigateFace("live");
                  }}
                />
              ) : (
                <ChatSpine
                  threadId={ergon.threadId}
                  identity={ergon.identity}
                  messages={ergon.messages}
                  draft={ergon.draft}
                  setDraft={ergon.setDraft}
                  attachments={ergon.attachments}
                  onRemoveAttachment={(path) =>
                    ergon.setAttachments((prev) => prev.filter((p) => p !== path))
                  }
                  busy={ergon.busy}
                  runStartedMs={ergon.runStartedMs}
                  thoughts={ergon.thoughts}
                  onSend={(text) => ergon.sendMessage(text)}
                  onCancel={ergon.cancelRun}
                  onUploadFiles={ergon.uploadFiles}
                  onCardAction={ergon.handleCardAction}
                  onOpenLiveView={(swarmId) => {
                    void ergon.loadSwarm(swarmId);
                    navigateFace("live");
                  }}
                />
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
