import { lazy, Suspense, useCallback, useEffect, useState } from "react";
import { Toaster } from "sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import { Sidebar } from "@/shell/Sidebar";
import { TopBar } from "@/shell/TopBar";
import { CommandMenu } from "@/shell/CommandMenu";
import { AuthGate } from "@/shell/AuthGate";
import { ChatSpine } from "@/views/ChatSpine";
import { withViewTransition } from "@/lib/viewTransition";
import {
  useErgonState,
  useThemeSetting,
  useUiModeSetting,
  type AppFace,
} from "@/state/useErgonState";

const LiveAgentView = lazy(() =>
  import("@/views/LiveAgentView").then((m) => ({ default: m.LiveAgentView }))
);
const ManageApp = lazy(() =>
  import("@/views/ManageApp").then((m) => ({ default: m.ManageApp }))
);
const InspectorSheet = lazy(() =>
  import("@/shell/InspectorSheet").then((m) => ({ default: m.InspectorSheet }))
);

function ViewFallback() {
  return (
    <div className="flex flex-1 items-center justify-center bg-canvas p-8 text-sm text-ink-2">
      Loading workspace view...
    </div>
  );
}

export function App() {
  const [theme, setTheme] = useThemeSetting();
  const [uiMode, setUiMode] = useUiModeSetting();
  const ergon = useErgonState();

  const [sidebarExpanded, setSidebarExpanded] = useState(() =>
    typeof window !== "undefined" ? window.innerWidth >= 1024 : true
  );
  const [mobileSidebarOpen, setMobileSidebarOpen] = useState(false);
  const [commandOpen, setCommandOpen] = useState(false);
  const [inspectorOpen, setInspectorOpen] = useState(false);

  const showManage =
    ergon.serverMode === "manager" ||
    Boolean(ergon.auth?.user?.is_admin) ||
    (typeof window !== "undefined" && window.location.pathname.startsWith("/manage"));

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
        next === "chat"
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

  if (ergon.authLoading) {
    return (
      <div className="grid min-h-dvh place-items-center bg-canvas text-sm text-ink-2">
        Starting Ergon...
      </div>
    );
  }

  if (ergon.auth?.auth_required && !ergon.auth.authenticated) {
    return <AuthGate auth={ergon.auth} onAuthenticated={ergon.reloadAuth} />;
  }

  const activeTaskLabel = ergon.busy
    ? ergon.thoughts[ergon.thoughts.length - 1]?.stage || "Working on task"
    : ergon.activeSwarm?.swarm.title ||
      (ergon.tasks.find((t) => t.status === "running")?.title ?? "Ergon ready");

  const showSplit =
    uiMode === "advanced" && ergon.splitPane && ergon.face !== "manage";

  return (
    <TooltipProvider>
      <div className="flex h-dvh w-full overflow-hidden bg-canvas text-ink">
        <Sidebar
          expanded={sidebarExpanded}
          onToggleExpanded={() => setSidebarExpanded((v) => !v)}
          mobileOpen={mobileSidebarOpen}
          onMobileOpenChange={setMobileSidebarOpen}
          face={ergon.face}
          busy={ergon.busy}
          tasks={ergon.tasks}
          files={ergon.files}
          tickets={ergon.tickets}
          theme={theme}
          setTheme={setTheme}
          uiMode={uiMode}
          setUiMode={setUiMode}
          auth={ergon.auth}
          status={ergon.status}
          serverMode={ergon.serverMode}
          onSignedOut={ergon.reloadAuth}
          onSelectMainThread={() => navigateFace("chat")}
          onSelectTask={(swarmId) => {
            void ergon.loadSwarm(swarmId);
            navigateFace("live");
          }}
          onSubmitTicket={ergon.fileSupportTicket}
        />

        <div className="flex min-w-0 flex-1 flex-col">
          <TopBar
            face={ergon.face}
            onFaceChange={navigateFace}
            uiMode={uiMode}
            showManage={showManage}
            splitPane={ergon.splitPane}
            onToggleSplit={() => ergon.setSplitPane((v) => !v)}
            busy={ergon.busy}
            activeTaskLabel={activeTaskLabel}
            streamStatus={ergon.streamStatus}
            onOpenMobileSidebar={() => setMobileSidebarOpen(true)}
            onOpenCommandMenu={() => setCommandOpen(true)}
            onOpenInspector={() => setInspectorOpen(true)}
          />

          <main className="flex min-h-0 flex-1 overflow-hidden">
            {ergon.face === "manage" ? (
              <Suspense fallback={<ViewFallback />}>
                <ManageApp
                  nodes={ergon.nodes}
                  tickets={ergon.tickets}
                  auditEntries={ergon.auditEntries}
                  promotions={ergon.promotions}
                  solverSwarm={ergon.solverSwarm}
                  onLoad={ergon.loadManagementData}
                  onDelegateTicket={ergon.handleDelegateTicket}
                  onSelectTicketSwarm={ergon.handleLoadTicketSwarm}
                  onNodeAction={ergon.handleNodeAction}
                  onDisconnectNode={ergon.handleDisconnectNode}
                  onApprovePromotion={ergon.handleApprovePromotion}
                  onRejectPromotion={ergon.handleRejectPromotion}
                />
              </Suspense>
            ) : showSplit ? (
              <div className="grid min-h-0 flex-1 xl:grid-cols-2">
                <div className="flex min-h-0 flex-col border-r border-hairline">
                  <ChatSpine
                    threadId={ergon.threadId}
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
                    onSend={() => ergon.sendMessage()}
                    onCancel={ergon.cancelRun}
                    onUploadFiles={ergon.uploadFiles}
                    onCardAction={ergon.handleCardAction}
                    onOpenLiveView={(swarmId) => {
                      void ergon.loadSwarm(swarmId);
                      navigateFace("live");
                    }}
                    onVoiceTranscript={() => void ergon.reloadAuth()}
                  />
                </div>
                <div className="hidden min-h-0 flex-col xl:flex">
                  <Suspense fallback={<ViewFallback />}>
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
                  </Suspense>
                </div>
              </div>
            ) : ergon.face === "live" ? (
              <Suspense fallback={<ViewFallback />}>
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
              </Suspense>
            ) : (
              <ChatSpine
                threadId={ergon.threadId}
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
                onSend={() => ergon.sendMessage()}
                onCancel={ergon.cancelRun}
                onUploadFiles={ergon.uploadFiles}
                onCardAction={ergon.handleCardAction}
                onOpenLiveView={(swarmId) => {
                  void ergon.loadSwarm(swarmId);
                  navigateFace("live");
                }}
                onVoiceTranscript={() => void ergon.reloadAuth()}
              />
            )}
          </main>
        </div>
      </div>

      <CommandMenu
        open={commandOpen}
        onOpenChange={setCommandOpen}
        uiMode={uiMode}
        showManage={showManage}
        tasks={ergon.tasks}
        files={ergon.files}
        onNavigate={navigateFace}
        onOpenSwarm={(id) => {
          void ergon.loadSwarm(id);
          navigateFace("live");
        }}
        onOpenInspector={() => setInspectorOpen(true)}
      />

      {inspectorOpen && (
        <Suspense fallback={null}>
          <InspectorSheet
            open={inspectorOpen}
            onOpenChange={setInspectorOpen}
            files={ergon.files}
            harnessStatus={ergon.harnessStatus}
            onLoadHarness={ergon.loadHarness}
            onReconcileHarness={ergon.handleReconcileHarness}
          />
        </Suspense>
      )}

      <Toaster
        theme={resolvedTheme}
        position="bottom-right"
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
  );
}

export default App;
