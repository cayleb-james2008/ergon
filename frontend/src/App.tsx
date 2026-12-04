// Ergon v0.10.0 — Unified Responsive Claude-Desktop Personal Employee Workbench:
// - Slim Top Bar: Rail toggle, Active Workspace/Company switcher (#person-select), View switcher (Chat / Today / Work graph), Commands (⌘K), Workspace inspector toggle, Agent readiness pill
// - Collapsible Left Rail (desktop pane / mobile Vaul Drawer): New chat, `/` filter, paginated Conversations (#thread-list), Scheduled Routines quick drawer with cadence presets, Workflows / Learned / Suite / Add person / Settings (#67 Light/Dark only in Settings)
// - Central Thread / Today / Work Graph: inline Approvals & File Diffs, 1-click Deliverable Starters, Word/Excel & SHA-256 export
// - Collapsible Right Inspector Drawer: Workspace Files, Version History & Diff, SHA-256 Audit Bundle & Offers
import { Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, LazyMotion, MotionConfig, domAnimation, m, useReducedMotion } from "motion/react";
import { Drawer } from "vaul";
import {
  AlertCircle,
  Blocks,
  BookOpen,
  CalendarClock,
  Check,
  CheckCircle2,
  Clock,
  Command as CommandIcon,
  FolderOpen,
  HelpCircle,
  Layers,
  Loader2,
  LogOut,
  Menu,
  MessageSquare,
  Minus,
  PanelLeft,
  PanelRight,
  PauseCircle,
  Play,
  Plus,
  Search,
  ShieldAlert,
  ShieldCheck,
  SlidersHorizontal,
  UserPlus,
  Webhook,
  Workflow,
  X,
} from "lucide-react";
import { Toaster, toast } from "sonner";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Chat } from "@/chat/Chat";
import { usePaper } from "@/views/usePaper";
import { RailPanelButton } from "@/shell/RailPanelButton";
import type { InspectorTab } from "@/shell/InspectorDrawer";
import { PersonSelect, WorkspaceSwitcherPanel } from "@/shell/PersonSelect";
import { AuthScreen } from "@/shell/AuthScreen";
import type { Surface, Theme } from "@/shell/SettingsPanel";
import { LiquidGlassDefs } from "@/components/LiquidGlassDefs";
import { UpdateStrip, VersionRow, useUpdate } from "@/shell/Update";
import { ErgonLogo } from "@/shell/ErgonLogo";

const PaperFace = lazy(() => import("@/views/Paper"));
const PhoneFace = lazy(() => import("@/views/Phone"));
const GraphFace = lazy(() => import("@/views/Graph").then((mod) => ({ default: mod.GraphFace })));
const AddPersonPanel = lazy(() => import("@/shell/Panels").then((mod) => ({ default: mod.AddPersonPanel })));
const LearnedPanel = lazy(() => import("@/shell/Panels").then((mod) => ({ default: mod.LearnedPanel })));
const SuitePanel = lazy(() => import("@/shell/Panels").then((mod) => ({ default: mod.SuitePanel })));
const EmbeddedAppModal = lazy(() => import("@/shell/Panels").then((mod) => ({ default: mod.EmbeddedAppModal })));
const FileViewerModal = lazy(() => import("@/shell/WorkspaceFiles").then((mod) => ({ default: mod.FileViewerModal })));
const InspectorDrawer = lazy(() => import("@/shell/InspectorDrawer").then((mod) => ({ default: mod.InspectorDrawer })));
const SettingsPanel = lazy(() => import("@/shell/SettingsPanel").then((mod) => ({ default: mod.SettingsPanel })));
const SkillsPanel = lazy(() => import("@/shell/SkillsPanel").then((mod) => ({ default: mod.SkillsPanel })));
const RoutinesPanel = lazy(() => import("@/shell/RoutinesPanel").then((mod) => ({ default: mod.RoutinesPanel })));
const ConnectorsPanel = lazy(() => import("@/shell/ConnectorsPanel").then((mod) => ({ default: mod.ConnectorsPanel })));
const PluginsPanel = lazy(() => import("@/shell/PluginsPanel").then((mod) => ({ default: mod.PluginsPanel })));
const HelpPanel = lazy(() => import("@/shell/HelpPanel").then((mod) => ({ default: mod.HelpPanel })));
const VoiceCallDrawer = lazy(() => import("@/shell/VoiceCallDrawer").then((mod) => ({ default: mod.VoiceCallDrawer })));
const SupportManagementModal = lazy(() => import("@/shell/SupportManagementModal").then((mod) => ({ default: mod.SupportManagementModal })));
const SessionHubModal = lazy(() => import("@/shell/SessionHubModal").then((mod) => ({ default: mod.SessionHubModal })));
const OnboardingModal = lazy(() => import("@/shell/OnboardingCard").then((mod) => ({ default: mod.OnboardingModal })));
const CommandPalette = lazy(() => import("@/shell/CommandPalette").then((mod) => ({ default: mod.CommandPalette })));
import { useErgon } from "@/state";
import {
  call,
  downloadDiagnosticBundle,
  fetchAuthMe,
  fetchHelpConfig,
  hasClientsApi,
  hasV050Api,
  isWebStandalone,
  listPlugins,
  logoutSession,
  saveHelpConfig,
  type AuthMePayload,
  type HelpConfigPayload,
  type Routine,
  type SuiteItem,
} from "@/lib/api";
import { exportAuditBundleDownload } from "@/lib/auditBundle";
import { exportReceiptDownload } from "@/lib/receiptExport";
import { cn } from "@/lib/utils";
import { relTime, threadMs } from "@/lib/words";
import { instant, sheet } from "@/motion";

type Face = "chat" | "paper" | "graph";
export type UiMode = "simple" | "advanced";
const THREADS_PAGE_SIZE = 12;

function readStoredUiMode(): UiMode {
  try {
    const q = new URLSearchParams(window.location.search).get("mode");
    if (q === "advanced") return "advanced";
    if (q === "simple") return "simple";
    const saved = localStorage.getItem("ergon-ui-mode");
    if (saved === "advanced" || saved === "simple") return saved;
  } catch { /* ignore */ }
  return "simple";
}

function useUiMode(): [UiMode, (m: UiMode) => void] {
  const [uiMode, setUiMode] = useState<UiMode>(readStoredUiMode);

  useEffect(() => {
    document.documentElement.dataset.uiMode = uiMode;
  }, [uiMode]);

  useEffect(() => {
    const onStorage = (e: StorageEvent) => {
      if (e.key !== null && e.key !== "ergon-ui-mode") return;
      setUiMode(readStoredUiMode());
    };
    window.addEventListener("storage", onStorage);
    return () => window.removeEventListener("storage", onStorage);
  }, []);

  const set = useCallback((next: UiMode) => {
    setUiMode(next);
    document.documentElement.dataset.uiMode = next;
    try {
      localStorage.setItem("ergon-ui-mode", next);
    } catch { /* ignore */ }
  }, []);

  return [uiMode, set];
}

function readStoredSurface(): Surface {
  try {
    const q = new URLSearchParams(window.location.search).get("surface");
    if (q === "glass" || q === "marble") return q;
    const saved = localStorage.getItem("ergon-surface");
    if (saved === "glass" || saved === "marble") return saved;
  } catch { /* ignore */ }
  return "marble";
}

function useSurface(): [Surface, (s: Surface) => void] {
  const [surface, setSurface] = useState<Surface>(readStoredSurface);

  useEffect(() => {
    document.documentElement.dataset.surface = surface;
  }, [surface]);

  useEffect(() => {
    const onStorage = (e: StorageEvent) => {
      if (e.key !== null && e.key !== "ergon-surface") return;
      setSurface(readStoredSurface());
    };
    window.addEventListener("storage", onStorage);
    return () => window.removeEventListener("storage", onStorage);
  }, []);

  const set = useCallback((next: Surface) => {
    setSurface(next);
    document.documentElement.dataset.surface = next;
    try {
      localStorage.setItem("ergon-surface", next);
    } catch { /* ignore */ }
  }, []);

  return [surface, set];
}

function readStoredTheme(): Theme {
  try {
    const saved = localStorage.getItem("ergon-theme");
    if (saved === "light" || saved === "dark") return saved;
  } catch { /* ignore */ }
  return "system";
}

function getSystemDark(): boolean {
  return typeof window !== "undefined" && Boolean(window.matchMedia?.("(prefers-color-scheme: dark)").matches);
}

function applyDocumentTheme(theme: Theme, osDark: boolean): void {
  const resolved = theme === "system" ? (osDark ? "dark" : "light") : theme;
  document.documentElement.dataset.theme = resolved;
  const meta = document.querySelector<HTMLMetaElement>('meta[name="color-scheme"]');
  if (meta) {
    meta.content = theme === "system" ? "light dark" : theme;
  }
}

function useTheme(): [Theme, (t: Theme) => void] {
  const [theme, setTheme] = useState<Theme>(readStoredTheme);
  const [osDark, setOsDark] = useState<boolean>(getSystemDark);

  useEffect(() => {
    applyDocumentTheme(theme, osDark);
  }, [theme, osDark]);

  useEffect(() => {
    const mq = window.matchMedia?.("(prefers-color-scheme: dark)");
    const onMediaChange = (e: MediaQueryListEvent) => setOsDark(e.matches);
    mq?.addEventListener?.("change", onMediaChange);

    const onStorage = (e: StorageEvent) => {
      if (e.key !== null && e.key !== "ergon-theme") return;
      setTheme(readStoredTheme());
    };
    window.addEventListener("storage", onStorage);

    return () => {
      mq?.removeEventListener?.("change", onMediaChange);
      window.removeEventListener("storage", onStorage);
    };
  }, []);

  const set = useCallback((t: Theme) => {
    setTheme(t);
    try {
      if (t === "system") {
        localStorage.removeItem("ergon-theme");
      } else {
        localStorage.setItem("ergon-theme", t);
      }
    } catch { /* ignore */ }
    applyDocumentTheme(t, getSystemDark());
  }, []);

  return [theme, set];
}

function initialFace(): Face {
  try {
    const q = new URLSearchParams(window.location.search).get("face");
    if (q === "today" || q === "paper") return "paper";
    if (q === "graph") return "graph";
    if (q === "chat") return "chat";
  } catch { /* ignore */ }
  return "chat";
}

function isPhoneRoute(): boolean {
  try {
    const path = window.location.pathname;
    if (path === "/phone" || path === "/phone/") return true;
    const q = new URLSearchParams(window.location.search).get("face");
    return q === "phone";
  } catch {
    return false;
  }
}

function Banner({
  id,
  tone,
  children,
}: {
  id: string;
  tone: "warn" | "info";
  children: React.ReactNode;
}) {
  return (
    <div
      id={id}
      role={tone === "warn" ? "alert" : "status"}
      className={cn(
        "flex flex-wrap items-center justify-between gap-3 border-b border-hairline px-4 py-2 text-sm",
        tone === "warn" ? "bg-pill-warn-bg text-ink" : "bg-surface text-ink-2"
      )}
    >
      {children}
    </div>
  );
}

function NoKeyBanner({ onOpenSettings, onOpenHelp }: { onOpenSettings: () => void; onOpenHelp: () => void }) {
  return (
    <Banner id="no-key-banner" tone="warn">
      <div className="flex min-w-0 flex-1 flex-wrap items-baseline gap-2">
        <span className="font-medium text-ink">Your agent is not connected to a model yet.</span>
        <span className="text-ink-2">
          Connect a local or hosted AI model in Settings (or ask your admin to configure ERGON_MODEL_API_KEY) to run tasks live.
        </span>
      </div>
      <div className="flex shrink-0 items-center gap-1.5">
        <Button size="xs" variant="ghost" className="max-md:min-h-11 shrink-0" onClick={onOpenHelp}>
          Open Help
        </Button>
        <Button size="xs" variant="outline" className="max-md:min-h-11 shrink-0" onClick={onOpenSettings}>
          Open Settings
        </Button>
      </div>
    </Banner>
  );
}

function RecoveredBanner({ files, onDismiss }: { files: string[]; onDismiss: () => void }) {
  return (
    <Banner id="recovered-banner" tone="info">
      <div className="min-w-0 flex-1">
        <span>Saved history recovered for {files.join(", ")}.</span>
      </div>
      <Button size="xs" variant="ghost" className="max-md:min-h-11 shrink-0" onClick={onDismiss}>
        Dismiss
      </Button>
    </Banner>
  );
}

function WorkspaceApp({
  auth,
  theme,
  setTheme,
  surface,
  setSurface,
  uiMode,
  setUiMode,
  onSignOut,
  onRefreshAuth,
}: {
  auth: AuthMePayload | null;
  theme: Theme;
  setTheme: (t: Theme) => void;
  surface: Surface;
  setSurface: (s: Surface) => void;
  uiMode: UiMode;
  setUiMode: (m: UiMode) => void;
  onSignOut: () => Promise<void>;
  onRefreshAuth: () => Promise<void>;
}) {
  const simpleMode = uiMode === "simple";
  const isAdminOrLegacy = !auth?.auth_required || Boolean(auth?.user?.is_admin);
  const isStrictAdmin =
    auth?.user?.role === "admin" || (auth as { role?: string } | null)?.role === "admin";
  const desk = useErgon({
    authRequired: Boolean(auth?.auth_required),
    role: auth?.user?.role,
    isAdmin: Boolean(auth?.user?.is_admin),
  });
  const u = useUpdate();
  const reduceMotion = useReducedMotion();
  const [face, setFace] = useState<Face>(initialFace);
  const [railOpen, setRailOpen] = useState(() =>
    typeof window !== "undefined" ? window.innerWidth >= 1024 : true
  );
  const [inspectorOpen, setInspectorOpen] = useState(false);
  const [inspectorTab, setInspectorTab] = useState<InspectorTab>("files");
  const [selectedHistoryPath, setSelectedHistoryPath] = useState("");
  const [isXl, setIsXl] = useState(() =>
    typeof window !== "undefined" ? window.innerWidth >= 1280 : true
  );
  const [isMd, setIsMd] = useState(() =>
    typeof window !== "undefined" ? window.innerWidth >= 768 : true
  );
  const [mobileOpen, setMobileOpen] = useState(false);

  const [switcherOpen, setSwitcherOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [helpOpen, setHelpOpen] = useState(false);
  const [voiceCallOpen, setVoiceCallOpen] = useState(false);
  const [managementOpen, setManagementOpen] = useState(false);
  const [sessionHubOpen, setSessionHubOpen] = useState(false);
  const [onboardingModalOpen, setOnboardingModalOpen] = useState(false);
  const [helpConfig, setHelpConfig] = useState<HelpConfigPayload | null>(null);
  const [onboardingSaving, setOnboardingSaving] = useState(false);
  const [skillsOpen, setSkillsOpen] = useState(false);
  const [routinesOpen, setRoutinesOpen] = useState(false);
  const [connectorsOpen, setConnectorsOpen] = useState(false);
  const [pluginsOpen, setPluginsOpen] = useState(false);
  const [pluginsCount, setPluginsCount] = useState<number | undefined>(undefined);
  const [pluginsRecCount, setPluginsRecCount] = useState<number>(0);
  const [focusPluginId, setFocusPluginId] = useState<string | null>(null);
  const [liveActivityOpen, setLiveActivityOpen] = useState(false);
  const [learnedOpen, setLearnedOpen] = useState(false);
  const [suiteOpen, setSuiteOpen] = useState(false);
  const [embeddedApp, setEmbeddedApp] = useState<SuiteItem | null>(null);
  const [addPersonOpen, setAddPersonOpen] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [viewerPath, setViewerPath] = useState<string | null>(null);
  const [threadFilter, setThreadFilter] = useState("");
  const [threadPage, setThreadPage] = useState(0);
  const [routinesExpanded, setRoutinesExpanded] = useState(false);
  const [showSearchInSimple, setShowSearchInSimple] = useState(false);

  useEffect(() => {
    if (simpleMode && face === "graph") {
      setFace("chat");
    }
  }, [simpleMode, face]);

  const [graphSeed, setGraphSeed] = useState(0);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const fileUploadRef = useRef<HTMLInputElement>(null);

  const refreshPluginsCount = useCallback(async () => {
    const r = await listPlugins();
    if (r.ok) {
      setPluginsCount(r.data.summary.enabled_count);
      setPluginsRecCount(
        r.data.summary.recommended_count ?? r.data.recommendations?.length ?? 0
      );
    }
  }, []);

  const onPaperChanged = useCallback(() => {
    desk.loadThreads();
    desk.loadRecent();
    desk.refreshCounts();
    desk.loadFiles();
    void refreshPluginsCount();
    setGraphSeed((s) => s + 1);
  }, [desk, refreshPluginsCount]);

  const paper = usePaper(onPaperChanged, desk.status);

  useEffect(() => {
    const mqXl = window.matchMedia?.("(min-width: 1280px)");
    const mqMd = window.matchMedia?.("(min-width: 768px)");
    const sync = () => {
      if (mqXl) setIsXl(mqXl.matches);
      if (mqMd) setIsMd(mqMd.matches);
    };
    sync();
    mqXl?.addEventListener("change", sync);
    mqMd?.addEventListener("change", sync);
    return () => {
      mqXl?.removeEventListener("change", sync);
      mqMd?.removeEventListener("change", sync);
    };
  }, []);

  useEffect(() => {
    desk.setOnRoutineFired(() => {
      paper.load();
      setGraphSeed((s) => s + 1);
    });
    return () => desk.setOnRoutineFired(null);
  }, [desk, paper]);

  const statusObj = desk.status && desk.status !== "error" ? desk.status : null;
  const peopleList = useMemo(() => desk.people?.people ?? [], [desk.people]);
  const activePersonId = desk.people?.active || statusObj?.person?.id || "";
  const activePerson = useMemo(
    () => peopleList.find((p) => p.id === activePersonId) || statusObj?.person,
    [peopleList, activePersonId, statusObj?.person]
  );
  const activeEngagement = useMemo(
    () => desk.engagements.find((e) => e.id === desk.activeEngagementId) || null,
    [desk.engagements, desk.activeEngagementId]
  );
  const activeClient = useMemo(
    () => (activeEngagement ? desk.clients.find((c) => c.id === activeEngagement.client_id) || null : null),
    [desk.clients, activeEngagement]
  );
  const personName = String(activePerson?.name ?? "").trim() || "Personal desk";
  const pendingDecisions = useMemo(
    () => (paper.data?.decisions ?? []).filter((d) => d.status === "pending"),
    [paper.data]
  );
  const pausedPipelineCount = useMemo(() => {
    const decRunIds = new Set(pendingDecisions.map((d) => d.run_id).filter(Boolean));
    const decIds = new Set(pendingDecisions.map((d) => d.id));
    return desk.pipelineRuns.filter(
      (r) =>
        (r.status === "paused_checkpoint" || r.status === "interrupted" || r.status === "failed") &&
        !decRunIds.has(r.run_id) &&
        !(r.pending_checkpoint?.checkpoint_id && decIds.has(r.pending_checkpoint.checkpoint_id))
    ).length;
  }, [desk.pipelineRuns, pendingDecisions]);
  const pendingCount = (paper.data ? pendingDecisions.length : desk.todayCount) + pausedPipelineCount;
  const threadList = useMemo(() => desk.threads ?? [], [desk.threads]);

  const filteredThreads = useMemo(() => {
    const q = threadFilter.trim().toLowerCase();
    const matched = q
      ? threadList.filter((t) => String(t.title ?? "").toLowerCase().includes(q))
      : threadList;
    const mainRows = matched.filter((t) => t.id === "main" || t.kind === "main");
    const subRows = matched.filter((t) => t.id !== "main" && t.kind !== "main");
    return [...mainRows, ...subRows];
  }, [threadList, threadFilter]);

  const totalThreadPages = Math.max(1, Math.ceil(filteredThreads.length / THREADS_PAGE_SIZE));
  const safeThreadPage = Math.min(threadPage, totalThreadPages - 1);
  const visibleThreads = filteredThreads.slice(
    safeThreadPage * THREADS_PAGE_SIZE,
    (safeThreadPage + 1) * THREADS_PAGE_SIZE
  );

  useEffect(() => {
    setThreadPage(0);
  }, [threadFilter, threadList.length]);

  const switchFace = useCallback(
    (next: Face) => {
      setFace(next);
      setMobileOpen(false);
      if (next === "paper") paper.load();
      if (next === "graph") setGraphSeed((s) => s + 1);
    },
    [paper]
  );

  const focusComposer = useCallback(() => {
    setFace("chat");
    setMobileOpen(false);
    setPaletteOpen(false);
    window.setTimeout(() => inputRef.current?.focus(), 80);
  }, []);

  const openFilesInspector = useCallback(() => {
    setInspectorTab("files");
    setInspectorOpen(true);
    setMobileOpen(false);
    desk.loadFiles();
  }, [desk]);

  const openHistoryInspector = useCallback(() => {
    setInspectorTab("history");
    setInspectorOpen(true);
    setMobileOpen(false);
    desk.loadFiles();
  }, [desk]);

  const handleResolveDecision = useCallback(
    async (id: string, action: "approve" | "deny", label: string) => {
      const url = `/api/decisions/${encodeURIComponent(id)}/${action}`;
      const r = await call<{ outcome?: string }>(url, { method: "POST", body: {} });
      if (!r.ok) {
        toast.error(r.error || "Could not update decision.");
        return;
      }
      const rawOutcome = typeof r.data?.outcome === "string" ? r.data.outcome.trim() : "";
      const toastMsg =
        action === "approve"
          ? rawOutcome
            ? (/approved/i.test(rawOutcome) ? rawOutcome : `Approved: ${rawOutcome}`)
            : `Approved action for ${label}.`
          : rawOutcome || `Kept ${label} safe.`;
      toast.success(toastMsg);
      await Promise.all([
        paper.load(),
        desk.threadId ? desk.openThread(desk.threadId) : Promise.resolve(),
      ]);
      onPaperChanged();
    },
    [desk, onPaperChanged, paper]
  );

  const handleExportAuditBundle = useCallback(
    async (format: "json" | "md") => {
      const res = await exportAuditBundleDownload({
        format,
        status: desk.status,
        personName,
        personId: activePerson?.id,
        files: desk.files,
        receipts: paper.data?.brief.finished ?? [],
        routines: desk.routines,
      });
      toast.success(`Exported ${res.filename} (sha256: ${res.sha256.slice(0, 12)}…)`);
    },
    [activePerson?.id, desk.files, desk.routines, desk.status, paper.data, personName]
  );

  const handleExportLatestReceipt = useCallback(
    async (format: "md" | "json") => {
      const latest = paper.data?.brief.finished?.[0];
      if (!latest) {
        toast("No finished receipt to export yet.");
        return;
      }
      const res = await exportReceiptDownload(
        {
          id: latest.id || "latest",
          task: String(latest.task ?? "Completed task"),
          person: personName,
          status: "finished",
          summary: String(latest.summary ?? ""),
          files: Array.isArray(latest.files) ? latest.files.map(String) : [],
        },
        format,
        hasV050Api(desk.status, "receipts_export") && Boolean(latest.id)
      );
      toast.success(`Exported ${res.filename} (sha256: ${res.sha256.slice(0, 12)}…)`);
    },
    [desk.status, paper.data, personName]
  );

  useEffect(() => {
    const onKey = (ev: KeyboardEvent) => {
      if ((ev.metaKey || ev.ctrlKey) && ev.key.toLowerCase() === "k") {
        ev.preventDefault();
        setPaletteOpen((v) => !v);
        return;
      }
      if ((ev.metaKey || ev.ctrlKey) && ev.key.toLowerCase() === "i") {
        ev.preventDefault();
        setInspectorOpen((v) => {
          const next = !v;
          if (next) desk.loadFiles();
          return next;
        });
        return;
      }
      if (ev.key === "Escape") {
        if (!isXl && inspectorOpen && !document.querySelector('[role="dialog"]')) {
          setInspectorOpen(false);
        }
        return;
      }
      const target = ev.target as HTMLElement | null;
      const typing =
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable);
      if (!typing && ev.key === "/") {
        ev.preventDefault();
        if (!railOpen) setRailOpen(true);
        if (window.innerWidth < 768) setMobileOpen(true);
        setShowSearchInSimple(true);
        requestAnimationFrame(() => searchRef.current?.focus());
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [desk, railOpen, isXl, inspectorOpen]);

  const loadHelpConfig = useCallback(async () => {
    const r = await fetchHelpConfig();
    if (r.ok) setHelpConfig(r.data);
  }, []);

  useEffect(() => {
    void loadHelpConfig();
  }, [loadHelpConfig]);

  const handleCompleteOnboarding = useCallback(async () => {
    setOnboardingSaving(true);
    const r = await saveHelpConfig({ onboarding_completed: true });
    setOnboardingSaving(false);
    if (r.ok) {
      setHelpConfig(r.data);
      toast.success("Getting started guide saved. You can replay it anytime from Help.");
    } else {
      // Optimistically dismiss locally even if offline
      setHelpConfig((prev) =>
        prev ? { ...prev, onboarding_completed: true } : prev
      );
    }
  }, []);

  const handleDownloadDiagnostics = useCallback(async () => {
    const res = await downloadDiagnosticBundle();
    if (!res.ok) {
      toast.error(res.error);
      return;
    }
    toast.success(`Downloaded ${res.filename} (secrets automatically removed).`);
  }, []);

  const runAfterPersonChange = useCallback(() => {
    paper.load();
    desk.loadFiles();
    desk.loadRoutines();
    desk.loadClients();
    desk.loadMetering();
    void loadHelpConfig();
    void refreshPluginsCount();
    setGraphSeed((s) => s + 1);
  }, [desk, loadHelpConfig, paper, refreshPluginsCount]);

  useEffect(() => {
    void refreshPluginsCount();
  }, [refreshPluginsCount]);

  useEffect(() => {
    const params = new URLSearchParams(window.location.search);
    const connected = params.get("plugin_connected");
    const oauthErr = params.get("plugin_oauth_error");
    if (!connected && !oauthErr) return;
    if (connected) {
      const label = connected === "google" ? "Google Workspace" : connected === "microsoft" ? "Microsoft 365 & Outlook" : connected;
      toast.success(`Connected ${label} to your agent plugins.`);
      void refreshPluginsCount();
    } else if (oauthErr) {
      toast.error(oauthErr);
    }
    params.delete("plugin_connected");
    params.delete("plugin_oauth_error");
    const qs = params.toString();
    const cleanUrl = `${window.location.pathname}${qs ? `?${qs}` : ""}${window.location.hash}`;
    window.history.replaceState({}, "", cleanUrl);
  }, [refreshPluginsCount]);

  const dateLabel = paper.data?.brief.date || new Date().toLocaleDateString("en-US", {
    weekday: "short",
    month: "short",
    day: "numeric",
  });

  const readinessState =
    desk.status === "error"
      ? "Disconnected"
      : desk.busy
        ? "Busy"
        : statusObj && !statusObj.model_configured
          ? "Setup needed"
          : "Ready";

  const showSearch = !simpleMode || threadList.length > 4 || threadFilter.length > 0 || showSearchInSimple;

  const renderRailContent = () => (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex shrink-0 flex-col gap-2.5 p-3">
        <div className="flex items-center justify-between gap-2">
          <ErgonLogo size="md" />
          <Button
            type="button"
            size="sm"
            variant="outline"
            onClick={() => {
              desk.newThread();
              focusComposer();
            }}
            className="max-md:min-h-11 gap-1.5"
          >
            <Plus className="size-3.5" strokeWidth={1.75} aria-hidden />
            New chat
          </Button>
        </div>

        {showSearch && (
          <div className="relative flex items-center">
            <Search className="pointer-events-none absolute left-2.5 size-3.5 text-icon" strokeWidth={1.5} aria-hidden />
            <Input
              ref={searchRef}
              id="chat-search"
              value={threadFilter}
              onChange={(e) => setThreadFilter(e.target.value)}
              placeholder={simpleMode ? "Find a conversation…" : "Filter conversations (/)"}
              aria-label="Filter conversations"
              className="h-9 border-input bg-surface pl-8 pr-8 text-sm max-md:min-h-11"
            />
            {threadFilter && (
              <button
                type="button"
                aria-label="Clear conversation filter"
                onClick={() => setThreadFilter("")}
                className="focus-ring absolute right-1.5 grid size-7 place-items-center rounded-sm text-icon hover:bg-board hover:text-ink"
              >
                <X className="size-3.5" strokeWidth={1.5} aria-hidden />
              </button>
            )}
          </div>
        )}
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto px-2 pb-2">
        <div className="flex items-center justify-between px-2 py-1">
          <span className="text-xs font-medium text-ink-3">Conversations</span>
          {!simpleMode && threadList.length > 0 && (
            <span className="mono text-xs text-ink-3">{filteredThreads.length}</span>
          )}
        </div>

        {desk.threadsError ? (
          <div role="alert" className="mx-1 rounded-sm border border-hairline bg-board p-2.5 text-xs text-ink-2">
            <p>Could not load your conversations.</p>
            <Button size="xs" variant="ghost" className="mt-1 px-0" onClick={() => desk.loadThreads()}>
              Retry
            </Button>
          </div>
        ) : visibleThreads.length === 0 ? (
          <p className="px-2 py-2 text-xs text-ink-3">
            {threadFilter ? "No matching conversations." : "No past conversations yet."}
          </p>
        ) : (
          <ul id="thread-list" className="flex flex-col gap-0.5">
            {visibleThreads.map((t) => {
              const isMain = t.id === "main" || t.kind === "main";
              const active = desk.threadId === t.id && face === "chat";
              const st = desk.states[t.id];
              const subStatus = t.status || "";
              const ms = threadMs(t.id);
              return (
                <li key={t.id} className="relative" data-thread-kind={isMain ? "main" : "sub_chat"}>
                  {active && (
                    <span
                      aria-hidden
                      className="pointer-events-none absolute inset-0 rounded-sm bg-board"
                    />
                  )}
                  <button
                    type="button"
                    aria-current={active ? "page" : undefined}
                    onClick={() => {
                      desk.openThread(t.id);
                      setFace("chat");
                      setMobileOpen(false);
                    }}
                    className={cn(
                      "thread-btn focus-ring relative z-10 flex min-h-11 w-full flex-col gap-0.5 rounded-sm px-2.5 py-2 text-left md:min-h-9",
                      active ? "text-ink" : "text-ink-2 hover:bg-board/60 hover:text-ink"
                    )}
                  >
                    <span className="flex w-full items-center gap-2">
                      {isMain ? (
                        <ShieldCheck className="size-3.5 shrink-0 text-blue" strokeWidth={1.75} aria-label="Main Teammate" />
                      ) : st === "waiting" || subStatus === "waiting" ? (
                        <Clock className="size-3 shrink-0 text-dot-amber" strokeWidth={1.75} aria-label="Waiting on you" />
                      ) : st === "finished" || subStatus === "done" ? (
                        <Check className="size-3 shrink-0 text-dot-green" strokeWidth={1.75} aria-label="Finished" />
                      ) : subStatus === "active" ? (
                        <MessageSquare className="size-3 shrink-0 text-blue" strokeWidth={1.75} aria-label="Active" />
                      ) : (
                        <Minus className="size-3 shrink-0 text-ink-3/60" strokeWidth={1.5} aria-hidden />
                      )}
                      <span className={cn("min-w-0 flex-1 truncate text-sm", (active || isMain) && "font-medium text-ink")}>
                        {String(t.title ?? (isMain ? "Main Teammate" : "Conversation"))}
                      </span>
                    </span>
                    {isMain ? (
                      <span className="truncate pl-5 text-xs text-ink-2">
                        Remembers everything · manages chats
                      </span>
                    ) : (
                      <span className="mono flex items-center gap-2 pl-4 text-xs text-ink-3">
                        {ms ? <span>{relTime(ms)}</span> : null}
                        {!simpleMode && typeof t.messages === "number" && (
                          <span>{t.messages === 1 ? "1 msg" : `${t.messages} msgs`}</span>
                        )}
                      </span>
                    )}
                  </button>
                </li>
              );
            })}
          </ul>
        )}

        {totalThreadPages > 1 && (
          <div className="mt-1 flex items-center justify-between px-2 py-1 text-xs text-ink-3">
            <Button
              type="button"
              size="xs"
              variant="ghost"
              disabled={safeThreadPage === 0}
              onClick={() => setThreadPage((p) => Math.max(0, p - 1))}
            >
              Prev
            </Button>
            <span className="mono">{safeThreadPage + 1} / {totalThreadPages}</span>
            <Button
              type="button"
              size="xs"
              variant="ghost"
              disabled={safeThreadPage >= totalThreadPages - 1}
              onClick={() => setThreadPage((p) => Math.min(totalThreadPages - 1, p + 1))}
            >
              Next
            </Button>
          </div>
        )}

        {/* Scheduled Routines Quick Drawer (Advanced workbench) */}
        {!simpleMode && (
          <section aria-label="Scheduled routines" className="mt-3 border-t border-hairline pt-2.5">
            <div className="flex items-center justify-between gap-1 px-1 py-1">
              <button
                type="button"
                onClick={() => setRoutinesExpanded((v) => !v)}
                className="focus-ring flex min-h-8 items-center gap-1.5 rounded-sm px-1.5 text-xs font-medium text-ink-2 hover:bg-board/60 hover:text-ink max-md:min-h-11"
              >
                <CalendarClock className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden />
                <span>Scheduled routines</span>
              </button>
              <button
                type="button"
                data-thing="routines-btn"
                onClick={() => {
                  setMobileOpen(false);
                  setRoutinesOpen(true);
                }}
                className="focus-ring min-h-8 rounded-sm px-2 text-xs text-ink-2 hover:bg-board hover:text-ink max-md:min-h-11"
              >
                Manage ({desk.routines.length})
              </button>
            </div>

            {routinesExpanded && (
              <div className="mt-1 flex flex-col gap-1 px-1">
                {desk.routines.length === 0 ? (
                  <p className="px-2 py-1 text-xs text-ink-3">No routines scheduled yet.</p>
                ) : (
                  desk.routines.slice(0, 3).map((rt: Routine) => (
                    <div
                      key={rt.id}
                      className="flex items-center justify-between gap-1.5 rounded-sm px-2 py-1.5 hover:bg-board/60"
                    >
                      <button
                        type="button"
                        onClick={() => {
                          setMobileOpen(false);
                          setRoutinesOpen(true);
                        }}
                        className="focus-ring flex min-w-0 flex-1 flex-col text-left"
                      >
                        <span className="flex items-center gap-1.5 truncate text-xs font-medium text-ink">
                          {rt.enabled !== false ? (
                            <CheckCircle2 className="size-3 shrink-0 text-dot-green" strokeWidth={1.75} aria-hidden />
                          ) : (
                            <PauseCircle className="size-3 shrink-0 text-ink-3" strokeWidth={1.75} aria-hidden />
                          )}
                          <span className="truncate">{rt.name}</span>
                        </span>
                        <span className="mono pl-3 text-xs text-ink-3">{rt.schedule}</span>
                      </button>
                      <Button
                        type="button"
                        size="icon-xs"
                        variant="ghost"
                        aria-label={`Run routine ${rt.name}`}
                        onClick={() => void desk.runRoutineNow(rt)}
                        className="shrink-0 max-md:min-h-11 max-md:min-w-11"
                      >
                        <Play className="size-3 text-icon" strokeWidth={1.75} aria-hidden />
                      </Button>
                    </div>
                  ))
                )}
              </div>
            )}
          </section>
        )}
      </div>

      <div className="flex shrink-0 flex-col gap-0.5 border-t border-hairline p-2">
        {!simpleMode && (
          <RailPanelButton
            id="session-hub-btn"
            label="Agent Hub"
            icon={<Layers className="size-3.5 shrink-0 text-icon" strokeWidth={1.5} aria-hidden />}
            onClick={() => {
              setMobileOpen(false);
              setSessionHubOpen(true);
            }}
          />
        )}
        {!simpleMode && (
          <RailPanelButton
            id="skills-btn"
            label="Workflows"
            icon={<Workflow className="size-3.5 shrink-0 text-icon" strokeWidth={1.5} aria-hidden />}
            count={desk.skills.length}
            onClick={() => {
              setMobileOpen(false);
              setSkillsOpen(true);
            }}
          />
        )}
        {!simpleMode && isAdminOrLegacy && (
          <RailPanelButton
            id="connectors-btn"
            label="Connectors"
            icon={<Webhook className="size-3.5 shrink-0 text-icon" strokeWidth={1.5} aria-hidden />}
            onClick={() => {
              setMobileOpen(false);
              setConnectorsOpen(true);
            }}
          />
        )}
        <RailPanelButton
          id="plugins-btn"
          label="Connected apps"
          icon={<Blocks className="size-3.5 shrink-0 text-icon" strokeWidth={1.5} aria-hidden />}
          count={pluginsCount}
          accentDotCount={pluginsRecCount}
          accentDotLabel={
            pluginsRecCount > 0
              ? `${pluginsRecCount} suggested ${pluginsRecCount === 1 ? "app" : "apps"}`
              : undefined
          }
          onClick={() => {
            setMobileOpen(false);
            setPluginsOpen(true);
          }}
        />
        {!simpleMode && (
          <RailPanelButton
            id="memory-btn"
            label="What my agent has learned"
            icon={<BookOpen className="size-3.5 shrink-0 text-icon" strokeWidth={1.5} aria-hidden />}
            count={desk.learnedCount}
            issueCount={desk.memoryHealth?.issue_count ?? 0}
            onClick={() => {
              setMobileOpen(false);
              setLearnedOpen(true);
            }}
          />
        )}
        <RailPanelButton
          id="suite-btn"
          label={simpleMode ? "My tools" : "My suite"}
          icon={<Blocks className="size-3.5 shrink-0 text-icon" strokeWidth={1.5} aria-hidden />}
          count={simpleMode && desk.suiteCount === 0 ? undefined : desk.suiteCount}
          onClick={() => {
            setMobileOpen(false);
            setSuiteOpen(true);
          }}
        />
        {!simpleMode && isAdminOrLegacy && (
          <RailPanelButton
            id="add-person-btn"
            label="Add a person"
            icon={<UserPlus className="size-3.5 shrink-0 text-icon" strokeWidth={1.5} aria-hidden />}
            onClick={() => {
              setMobileOpen(false);
              setAddPersonOpen(true);
            }}
          />
        )}
        {isStrictAdmin && (
          <RailPanelButton
            id="management-btn"
            label="Ergon Management"
            icon={<ShieldAlert className="size-3.5 shrink-0 text-icon" strokeWidth={1.5} aria-hidden />}
            onClick={() => {
              setMobileOpen(false);
              setManagementOpen(true);
            }}
          />
        )}
        <RailPanelButton
          id="help-btn"
          domId="help-btn"
          label={simpleMode ? "Help" : "Help & support"}
          icon={<HelpCircle className="size-3.5 shrink-0 text-icon" strokeWidth={1.5} aria-hidden />}
          expanded={helpOpen}
          onClick={() => {
            setMobileOpen(false);
            setHelpOpen(true);
          }}
        />
        <RailPanelButton
          id="settings-btn"
          label="Settings"
          icon={<SlidersHorizontal className="size-3.5 shrink-0 text-icon" strokeWidth={1.5} aria-hidden />}
          onClick={() => {
            setMobileOpen(false);
            setSettingsOpen(true);
          }}
        />
        <div className="my-1 border-t border-hairline pt-1">
          <button
            id="ui-mode-toggle"
            data-thing="ui-mode-toggle"
            type="button"
            onClick={() => setUiMode(simpleMode ? "advanced" : "simple")}
            className="focus-ring flex min-h-11 w-full items-center justify-between gap-2 rounded-sm px-2 text-left text-xs text-ink-2 hover:bg-board hover:text-ink md:min-h-8"
          >
            <span>{simpleMode ? "Advanced mode" : "Simple mode"}</span>
            <span className="rounded-chip border border-hairline bg-board/60 px-1.5 py-0.5 text-xs text-ink-2">
              {simpleMode ? "Simple" : "Advanced"}
            </span>
          </button>
        </div>
        {auth?.authenticated && auth.user && (
          <RailPanelButton
            id="sign-out-btn"
            label={`Sign out (@${auth.user.username})`}
            icon={<LogOut className="size-3.5 shrink-0 text-icon" strokeWidth={1.5} aria-hidden />}
            onClick={() => {
              setMobileOpen(false);
              void onSignOut();
            }}
          />
        )}
        {(!simpleMode || u.snap?.available || u.snap?.staged) && (
          <div className="pt-1">
            <VersionRow u={u} />
          </div>
        )}
      </div>
    </div>
  );

  const handleSaveRoutineFromWork = useCallback(
    (
      name: string,
      prompt: string,
      schedule = "daily 09:00",
      playbook?: { steps?: string[]; expected_inputs?: string[]; pack_deliverables?: boolean }
    ) => desk.createRoutine({ name, prompt, schedule, ...playbook }),
    [desk.createRoutine]
  );

  const handleDismissUploaded = useCallback(() => desk.setLastUploaded([]), [desk.setLastUploaded]);
  const handleRemoveUploaded = useCallback(
    (path: string) => desk.setLastUploaded((prev) => prev.filter((p) => p !== path)),
    [desk.setLastUploaded]
  );

  if (isPhoneRoute()) {
    return (
      <LazyMotion features={domAnimation} strict>
        <MotionConfig reducedMotion="user">
          <LiquidGlassDefs active={surface === "glass"} />
          <Toaster
            position="bottom-right"
            theme={theme}
            toastOptions={{
              className: "!bg-surface !text-ink !border !border-hairline !shadow-lift",
            }}
          />
          <Suspense
            fallback={
              <div className="flex min-h-dvh items-center justify-center bg-canvas text-sm text-ink-2">
                Loading phone view…
              </div>
            }
          >
            <PhoneFace
              auth={auth}
              theme={theme}
              setTheme={setTheme}
              status={desk.status}
              people={peopleList}
              activePersonId={activePersonId}
              onSignOut={onSignOut}
            />
          </Suspense>
        </MotionConfig>
      </LazyMotion>
    );
  }

  return (
    <LazyMotion features={domAnimation} strict>
    <MotionConfig reducedMotion="user">
    <LiquidGlassDefs active={surface === "glass"} />
    <div className="flex h-dvh flex-col overflow-hidden bg-canvas text-ink">
      <Toaster
        position="bottom-right"
        theme={theme}
        toastOptions={{
          className: "!bg-surface !text-ink !border !border-hairline !shadow-lift",
        }}
      />
      <div id="announcer" role="status" aria-live="polite" className="sr-only" />

      <input
        ref={fileUploadRef}
        type="file"
        multiple
        className="hidden"
        accept=".csv,.md,.txt,.json,.log,.tsv,.py,.ts,.tsx,.js,.rs,.toml,.yaml,.yml,.html,.docx,.xlsx,.pdf"
        onChange={async (e) => {
          if (e.target.files?.length) await desk.uploadFiles(e.target.files);
          e.target.value = "";
        }}
      />

      {statusObj && !statusObj.model_configured && (
        <NoKeyBanner
          onOpenSettings={() => setSettingsOpen(true)}
          onOpenHelp={() => setHelpOpen(true)}
        />
      )}
      {desk.recovered.length > 0 && (
        <RecoveredBanner files={desk.recovered} onDismiss={() => desk.setRecovered([])} />
      )}
      <UpdateStrip u={u} />

      {/* Slim Desktop-Workbench Top Bar */}
      <header className="safe-t flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-hairline bg-surface px-3 py-1.5 sm:h-12 sm:flex-nowrap sm:px-4 sm:py-0">
        <div className="flex min-w-0 items-center gap-2">
          <Button
            type="button"
            size="icon-sm"
            variant="ghost"
            aria-label="Open menu"
            onClick={() => setMobileOpen(true)}
            className="min-h-11 min-w-11 md:hidden"
          >
            <Menu className="size-4" strokeWidth={1.5} aria-hidden />
          </Button>
          <Button
            type="button"
            size="icon-sm"
            variant="ghost"
            aria-label="Toggle conversations rail"
            aria-expanded={railOpen}
            onClick={() => setRailOpen((v) => !v)}
            className="hidden md:inline-flex"
          >
            <PanelLeft className="size-4 text-icon" strokeWidth={1.5} aria-hidden />
          </Button>

          <PersonSelect
            people={peopleList}
            active={activePersonId}
            activeClient={activeClient}
            activeEngagement={activeEngagement}
            compact={simpleMode}
            disabled={desk.busy}
            expanded={switcherOpen}
            onOpen={() => setSwitcherOpen(true)}
          />
        </div>

        <Tabs
          value={face}
          onValueChange={(v) => switchFace(v as Face)}
          className="order-3 w-full sm:order-none sm:w-auto"
        >
          <TabsList aria-label="Workspace view" className="w-full sm:w-fit">
            <TabsTrigger value="chat" data-id="chat" className="max-md:min-h-11 flex-1 sm:flex-initial">Chat</TabsTrigger>
            <TabsTrigger
              value="paper"
              data-id="paper"
              aria-label={pendingCount > 0 ? `Today's paper, ${pendingCount} waiting` : "Today's paper"}
              className="max-md:min-h-11 flex-1 sm:flex-initial"
            >
              <span>Today</span>
              {pendingCount > 0 && (
                <span className="mono ml-1 rounded-chip bg-status-waiting-bg px-1.5 py-0.5 text-xs font-medium text-status-waiting-fg">
                  {pendingCount}
                </span>
              )}
            </TabsTrigger>
            {!simpleMode && (
              <TabsTrigger value="graph" data-id="graph" className="max-md:min-h-11 flex-1 sm:flex-initial">Work graph</TabsTrigger>
            )}
          </TabsList>
        </Tabs>

        <div className="flex shrink-0 items-center gap-1.5">
          {!simpleMode && (
            <Button
              type="button"
              size="xs"
              variant="ghost"
              aria-label="Open command palette"
              onClick={() => setPaletteOpen(true)}
              className="hidden gap-1.5 sm:inline-flex"
            >
              <CommandIcon className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden />
              <span>Commands</span>
            </Button>
          )}
          <Button
            type="button"
            size="xs"
            variant={inspectorOpen ? "secondary" : "ghost"}
            data-thing="inspector-toggle"
            aria-label="Toggle workspace inspector"
            aria-expanded={inspectorOpen}
            onClick={() => {
              const next = !inspectorOpen;
              setInspectorOpen(next);
              if (next) desk.loadFiles();
            }}
            className="min-h-11 min-w-11 gap-1.5 md:min-h-8 md:min-w-0"
          >
            <FolderOpen className="size-3.5 text-icon sm:hidden" strokeWidth={1.5} aria-hidden />
            <PanelRight className="hidden size-3.5 text-icon sm:block" strokeWidth={1.5} aria-hidden />
            <span className="hidden sm:inline">{simpleMode ? "Files" : "Workspace"}</span>
            <span className="mono rounded-chip bg-track px-1.5 py-0.5 text-xs text-ink-2">
              {desk.files.length}
            </span>
          </Button>
          <div className="relative">
            <button
              id="ready-chip"
              type="button"
              onClick={() => {
                if (readinessState === "Setup needed" || readinessState === "Disconnected") {
                  setSettingsOpen(true);
                } else if (desk.busy || desk.liveTimeline.length > 0) {
                  setLiveActivityOpen((v) => !v);
                }
              }}
              aria-label={`Agent status: ${readinessState}`}
              className="focus-ring hidden items-center gap-1.5 rounded-chip border border-hairline bg-board/50 px-2.5 py-1 text-xs text-ink-2 hover:bg-board lg:inline-flex"
            >
              {readinessState === "Ready" ? (
                <CheckCircle2 className="size-3.5 shrink-0 text-dot-online" strokeWidth={1.75} aria-hidden />
              ) : readinessState === "Busy" ? (
                <Loader2 className="size-3.5 shrink-0 text-blue motion-safe:animate-spin" strokeWidth={1.75} aria-hidden />
              ) : (
                <AlertCircle className="size-3.5 shrink-0 text-dot-amber" strokeWidth={1.75} aria-hidden />
              )}
              <span id="ready-text">
                {(() => {
                  const running =
                    desk.liveTimeline.find((s) => s.status === "running") ??
                    desk.liveTimeline[desk.liveTimeline.length - 1];
                  if (readinessState === "Busy") {
                    if (running?.plugin_name) {
                      if (simpleMode) return running.plugin_name;
                      const tag = running.mode === "cloud" ? "Cloud" : "Local";
                      return `${running.plugin_name} (${tag})`;
                    }
                    return simpleMode ? "Working…" : readinessState;
                  }
                  return readinessState;
                })()}
              </span>
            </button>
            {liveActivityOpen && (desk.busy || desk.liveTimeline.length > 0) && (
              <div
                id="live-activity-popover"
                role="region"
                aria-label="Live agent plugin activity"
                className="absolute right-0 top-full z-40 mt-2 w-80 rounded-card border border-hairline bg-surface p-3 shadow-lg"
              >
                <div className="mb-2 flex items-center justify-between gap-2">
                  <div className="text-xs font-semibold text-ink">
                    {desk.busy ? "Agent working in realtime" : "Latest plugin activity"}
                  </div>
                  <button
                    type="button"
                    aria-label="Close live activity"
                    onClick={() => setLiveActivityOpen(false)}
                    className="rounded-sm p-1 text-ink-3 hover:text-ink"
                  >
                    <X className="size-3.5" strokeWidth={1.5} aria-hidden />
                  </button>
                </div>
                <ul className="flex max-h-60 flex-col gap-1.5 overflow-y-auto">
                  {desk.liveTimeline.slice(-6).map((step, i) => (
                    <li
                      key={`${step.id ?? step.tool}-${i}`}
                      className="flex items-start justify-between gap-2 rounded-sm border border-hairline bg-board/40 px-2 py-1.5 text-xs"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="truncate font-medium text-ink">
                          {step.plugin_name ? `${step.plugin_name} · ${step.label || step.tool}` : step.label || step.tool}
                        </div>
                        <div className="mono text-xs text-ink-3">
                          {step.status === "running"
                            ? "running now"
                            : step.status === "waiting"
                              ? "waiting approval"
                              : step.status}
                          {step.elapsed_ms ? ` · ${(step.elapsed_ms / 1000).toFixed(1)}s` : ""}
                        </div>
                      </div>
                      {step.mode && (
                        <span className="shrink-0 rounded-chip border border-hairline bg-surface px-1.5 py-0.5 text-xs font-medium text-ink-2">
                          {step.mode}
                        </span>
                      )}
                    </li>
                  ))}
                </ul>
              </div>
            )}
          </div>
        </div>
      </header>

      {/* Mobile Left Drawer (<768px only) */}
      {!isMd && (
        <Drawer.Root open={mobileOpen} onOpenChange={setMobileOpen} direction="left">
          <Drawer.Portal>
            <Drawer.Overlay className="fixed inset-0 z-40 bg-ink/40" />
            <Drawer.Content
              aria-label="Ergon navigation drawer"
              className="fixed inset-y-0 left-0 z-40 flex w-[280px] max-w-[85vw] flex-col border-r border-hairline bg-surface text-ink focus:outline-none focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
            >
              <Drawer.Title className="sr-only">Ergon navigation</Drawer.Title>
              {renderRailContent()}
            </Drawer.Content>
          </Drawer.Portal>
        </Drawer.Root>
      )}

      {/* Main 3-Pane Workbench Body */}
      <div className="flex min-h-0 flex-1 overflow-hidden">
        {isMd && railOpen && (
          <aside
            aria-label="Ergon navigation"
            className="flex w-[256px] shrink-0 flex-col border-r border-hairline bg-surface"
          >
            {renderRailContent()}
          </aside>
        )}

        <main className="min-w-0 flex-1 overflow-hidden bg-canvas">
          {face === "chat" && (
            <Chat
              threadId={desk.threadId}
              personName={personName}
              role={String(activePerson?.role ?? "")}
              messages={desk.messages}
              decisions={pendingDecisions}
              busy={desk.busy}
              cancelling={desk.cancelling}
              runStartedMs={desk.runStartedMs}
              liveElapsedMs={desk.liveElapsedMs}
              streamMode={desk.streamMode}
              liveSteps={desk.liveSteps}
              liveTimeline={desk.liveTimeline}
              liveRuns={desk.liveRuns}
              liveStreamError={desk.liveStreamError}
              onRetrySync={desk.reconcileLiveRuns}
              cancellingRunIds={desk.cancellingRunIds}
              draft={desk.draft}
              setDraft={desk.setDraft}
              pendingNote={desk.pendingNote}
              starters={desk.starters}
              fileCount={desk.files.length}
              lastUploaded={desk.lastUploaded}
              onDismissUploaded={handleDismissUploaded}
              onRemoveUploaded={handleRemoveUploaded}
              useServerExport={hasV050Api(desk.status, "receipts_export")}
              onSend={desk.send}
              onRunPrompt={(prompt) => {
                setFace("chat");
                desk.setDraft(prompt);
                requestAnimationFrame(() => inputRef.current?.focus());
              }}
              onCancel={desk.cancelRun}
              onCancelRun={desk.cancelRun}
              onReview={() => switchFace("paper")}
              onResolveDecision={handleResolveDecision}
              onOpenFile={(p) => setViewerPath(p)}
              onOpenFiles={openFilesInspector}
              onExportAuditBundle={handleExportAuditBundle}
              onUploadFiles={desk.uploadFiles}
              onSaveRoutine={handleSaveRoutineFromWork}
              pipelineRuns={desk.pipelineRuns}
              onResumePipeline={desk.resumePipeline}
              onRetryPipeline={desk.retryPipeline}
              onCancelPipeline={desk.cancelPipeline}
              recoverableRuns={desk.recoverableRuns}
              resumingRunId={desk.resumingRunId}
              modelConfigured={desk.status !== null && desk.status !== "error" ? Boolean(desk.status.model_configured) : false}
              onResumeInterruptedRun={(id) => void desk.resumeInterruptedRun(id)}
              onOpenThread={(tid) => void desk.openThread(tid)}
              showOnboarding={Boolean(helpConfig && !helpConfig.onboarding_completed)}
              onboardingSaving={onboardingSaving}
              adminContact={helpConfig?.admin_contact ?? null}
              onCompleteOnboarding={() => void handleCompleteOnboarding()}
              onOpenSkills={() => setSkillsOpen(true)}
              onOpenHelp={() => setHelpOpen(true)}
              onOpenVoiceCall={() => setVoiceCallOpen(true)}
              onOpenOnboardingModal={() => setOnboardingModalOpen(true)}
              uiMode={uiMode}
              inputRef={inputRef}
            />
          )}

          {face === "paper" && (
            <div id="face-today" aria-label="Today's paper" className="h-full overflow-y-auto px-4 py-6 sm:px-8">
              <Suspense fallback={null}>
              <PaperFace
                paper={paper}
                status={desk.status}
                personName={personName}
                dateLabel={dateLabel}
                people={desk.people ? desk.people.people : null}
                teamError={desk.sideError}
                activePerson={activePersonId}
                files={desk.files}
                busy={desk.busy}
                liveTimeline={desk.liveTimeline}
                liveElapsedMs={desk.liveElapsedMs}
                runStartedMs={desk.runStartedMs}
                streamMode={desk.streamMode}
                cancelling={desk.cancelling}
                onCancel={desk.cancelRun}
                onSwitchPerson={async (id) => {
                  await desk.switchPerson(id);
                  runAfterPersonChange();
                }}
                onAsk={focusComposer}
                onOpen={(id) => {
                  desk.openThread(id);
                  setFace("chat");
                }}
                onOpenFile={(p) => setViewerPath(p)}
                onOpenFilesPanel={openFilesInspector}
                onUploadMany={desk.uploadFiles}
                memoryHealth={desk.memoryHealth}
                onHealMemory={async () => {
                  const removed = await desk.healMemory("all");
                  if (removed !== null) paper.load();
                  return removed;
                }}
                onExportAuditBundle={handleExportAuditBundle}
                onSaveRoutine={handleSaveRoutineFromWork}
                starterPlaybooks={desk.starterPlaybooks}
                onLaunchStarter={desk.launchStarterPlaybook}
                onOpenPlaybooks={() => setRoutinesOpen(true)}
                pipelineRuns={desk.pipelineRuns}
                onResumePipeline={desk.resumePipeline}
                onRetryPipeline={desk.retryPipeline}
                onCancelPipeline={desk.cancelPipeline}
                metering={desk.metering}
                liveRunUsage={desk.liveRunUsage}
                clients={desk.clients}
                engagements={desk.engagements}
                activeEngagementId={desk.activeEngagementId}
                onOpenWorkspaceSwitcher={() => setSwitcherOpen(true)}
                timeEntries={desk.timeEntries}
                invoices={desk.invoices}
                onLoadTimeEntries={desk.loadTimeEntries}
                onAddTimeEntry={desk.addTimeEntry}
                onRemoveTimeEntry={desk.removeTimeEntry}
                onLoadInvoices={desk.loadInvoices}
                onGenerateInvoice={desk.createGeneratedInvoice}
                onUpdateInvoiceStatus={desk.setInvoiceStatus}
                onOpenPluginSetup={(pid) => {
                  setFocusPluginId(pid);
                  setPluginsOpen(true);
                }}
              />
              </Suspense>
            </div>
          )}

          {face === "graph" && (
            <div id="face-graph" aria-label="Work graph" className="h-full overflow-y-auto px-4 py-6 sm:px-8">
              <Suspense fallback={null}>
              <GraphFace
                key={graphSeed}
                onOpenFile={(p) => setViewerPath(p)}
              />
              </Suspense>
            </div>
          )}
        </main>

        {/* Inline Right Inspector Drawer on >=1280px; Slide-over Drawer on <1280px */}
        <Suspense fallback={null}>
        <AnimatePresence>
          {isXl && inspectorOpen && (
            <InspectorDrawer
              key="desktop-inspector"
              open={inspectorOpen}
              tab={inspectorTab}
              onTabChange={setInspectorTab}
              onClose={() => setInspectorOpen(false)}
              files={desk.files}
              status={desk.status}
              personName={personName}
              offers={(paper.data?.offers ?? []).filter((o) => o.status === "pending")}
              selectedHistoryPath={selectedHistoryPath}
              onSelectHistoryPath={setSelectedHistoryPath}
              onRefreshFiles={desk.loadFiles}
              onOpenFile={(p) => setViewerPath(p)}
              onUploadFile={desk.uploadFile}
              onUploadMany={desk.uploadFiles}
              onExportAuditBundle={handleExportAuditBundle}
              onOfferAction={async (url, msg) => {
                await paper.act(url, msg);
              }}
              activeClient={activeClient}
              activeEngagement={activeEngagement}
              engagementScopeOnly={desk.engagementScopeOnly}
              onToggleEngagementScope={desk.setEngagementScopeOnly}
              onWorkspacePolicyChanged={() => void desk.loadWorkspacePolicy()}
            />
          )}
          {!isXl && inspectorOpen && (
            <m.div
              key="mobile-inspector"
              initial={reduceMotion ? false : { opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={reduceMotion ? undefined : { opacity: 0 }}
              transition={reduceMotion ? instant : sheet}
              className="fixed inset-0 z-40 flex justify-end bg-ink/40"
              onClick={(e) => {
                if (e.target === e.currentTarget) setInspectorOpen(false);
              }}
            >
              <div className="h-full w-full max-w-sm bg-surface shadow-lift">
                <InspectorDrawer
                  open={inspectorOpen}
                  tab={inspectorTab}
                  onTabChange={setInspectorTab}
                  onClose={() => setInspectorOpen(false)}
                  files={desk.files}
                  status={desk.status}
                  personName={personName}
                  offers={(paper.data?.offers ?? []).filter((o) => o.status === "pending")}
                  selectedHistoryPath={selectedHistoryPath}
                  onSelectHistoryPath={setSelectedHistoryPath}
                  onRefreshFiles={desk.loadFiles}
                  onOpenFile={(p) => setViewerPath(p)}
                  onUploadFile={desk.uploadFile}
                  onUploadMany={desk.uploadFiles}
                  onExportAuditBundle={handleExportAuditBundle}
                  onOfferAction={async (url, msg) => {
                    await paper.act(url, msg);
                  }}
                  activeClient={activeClient}
                  activeEngagement={activeEngagement}
                  engagementScopeOnly={desk.engagementScopeOnly}
                  onToggleEngagementScope={desk.setEngagementScopeOnly}
                  onWorkspacePolicyChanged={() => void desk.loadWorkspacePolicy()}
                />
              </div>
            </m.div>
          )}
        </AnimatePresence>
        </Suspense>
      </div>

      {/* External Modals mounted OUTSIDE Vaul Drawer (z-50 portals) */}
      <Suspense fallback={null}>
      {paletteOpen && (
      <CommandPalette
        open={paletteOpen}
        onOpenChange={setPaletteOpen}
        status={desk.status}
        files={desk.files}
        receipts={paper.data?.brief.finished ?? []}
        threads={threadList}
        skills={desk.skills}
        routines={desk.routines}
        onNewTask={() => {
          desk.newThread();
          focusComposer();
        }}
        onUploadFile={() => fileUploadRef.current?.click()}
        onExportLatestReceipt={(fmt) => void handleExportLatestReceipt(fmt)}
        onExportAuditBundle={(fmt) => void handleExportAuditBundle(fmt)}
        onOpenWorkspaceSwitcher={() => setSwitcherOpen(true)}
        onOpenSettings={() => setSettingsOpen(true)}
        onOpenHelp={() => setHelpOpen(true)}
        onDownloadDiagnostics={() => void handleDownloadDiagnostics()}
        onReplayOnboarding={() => setOnboardingModalOpen(true)}
        onOpenFiles={openFilesInspector}
        onOpenHistory={openHistoryInspector}
        onOpenSkills={() => setSkillsOpen(true)}
        onOpenRoutines={() => setRoutinesOpen(true)}
        onOpenConnectors={() => setConnectorsOpen(true)}
        onOpenFile={(p) => setViewerPath(p)}
        onOpenThread={(id) => {
          desk.openThread(id);
          setFace("chat");
        }}
        onRunSkill={(sk) => {
          setFace("chat");
          desk.setDraft(sk.sample_prompt || `Run ${sk.title}`);
          requestAnimationFrame(() => inputRef.current?.focus());
        }}
        onRunPrompt={(prompt) => {
          setFace("chat");
          desk.setDraft(prompt);
          requestAnimationFrame(() => inputRef.current?.focus());
        }}
        onRunRoutine={(rt) => {
          setFace("chat");
          void desk.runRoutineNow(rt);
        }}
        onSwitchFace={switchFace}
        activeClient={activeClient}
        activeEngagement={activeEngagement}
        engagementScopeOnly={desk.engagementScopeOnly}
        onToggleEngagementScope={desk.setEngagementScopeOnly}
      />
      )}

      <WorkspaceSwitcherPanel
        people={peopleList}
        active={activePersonId}
        open={switcherOpen}
        onOpenChange={setSwitcherOpen}
        onRefresh={desk.loadPeople}
        onSwitch={async (id) => {
          await desk.switchPerson(id);
          runAfterPersonChange();
        }}
        onAddPerson={() => setAddPersonOpen(true)}
        clientsEnabled={hasClientsApi(desk.status)}
        clients={desk.clients}
        engagements={desk.engagements}
        activeEngagementId={desk.activeEngagementId}
        workspacePolicy={desk.workspacePolicy}
        activeEngagementContext={desk.activeEngagementContext}
        onRefreshClients={desk.loadClients}
        onSwitchEngagement={async (id) => {
          await desk.switchActiveEngagement(id);
          runAfterPersonChange();
        }}
        onCreateClient={desk.createNewClient}
        onUpdateClient={desk.saveClientCrm}
        onCreateEngagement={desk.createNewEngagement}
        onUpdateEngagement={desk.saveEngagementSow}
        onUpdateWorkspacePolicy={desk.updateWorkspacePolicyState}
        onLoadEngagementContext={desk.loadEngagementContext}
      />

      {addPersonOpen && (
      <AddPersonPanel
        open={addPersonOpen}
        onOpenChange={setAddPersonOpen}
        hideTrigger
        onAdded={async () => {
          await desk.refreshPerson();
          runAfterPersonChange();
        }}
      />
      )}

      {learnedOpen && (
      <LearnedPanel
        open={learnedOpen}
        onOpenChange={setLearnedOpen}
        hideTrigger
        count={desk.learnedCount}
        onHealed={() => {
          desk.refreshCounts();
          paper.load();
        }}
      />
      )}

      {suiteOpen && (
      <SuitePanel
        open={suiteOpen}
        onOpenChange={setSuiteOpen}
        hideTrigger
        count={desk.suiteCount}
        onOpenApp={(item) => setEmbeddedApp(item)}
        onChanged={() => {
          desk.refreshCounts();
          desk.loadStarters(String(activePerson?.role ?? ""));
          paper.load();
          setGraphSeed((s) => s + 1);
        }}
        onRun={(id, msgs) => {
          setFace("chat");
          desk.showRun(id, msgs);
          desk.refreshCounts();
        }}
      />
      )}

      {embeddedApp && (
      <EmbeddedAppModal
        open={Boolean(embeddedApp)}
        onOpenChange={(v) => {
          if (!v) setEmbeddedApp(null);
        }}
        app={embeddedApp}
        theme={
          theme === "dark"
            ? "dark"
            : theme === "light"
              ? "light"
              : typeof document !== "undefined" && document.documentElement.dataset.theme === "dark"
                ? "dark"
                : "light"
        }
        onRelayed={() => {
          desk.loadThreads();
          if (desk.threadId === "main") void desk.openThread("main");
          paper.load();
        }}
      />
      )}

      {skillsOpen && (
      <SkillsPanel
        skills={desk.skills}
        status={desk.status}
        open={skillsOpen}
        onOpenChange={setSkillsOpen}
        onRefresh={desk.loadSkills}
        onRunInToday={(sk) => {
          setFace("chat");
          desk.setDraft(sk.sample_prompt || `Run ${sk.title}`);
          requestAnimationFrame(() => inputRef.current?.focus());
        }}
      />
      )}

      {routinesOpen && (
      <RoutinesPanel
        routines={desk.routines}
        skills={desk.skills}
        status={desk.status}
        scheduler={desk.scheduler}
        historyRev={desk.routineHistoryRev}
        personName={personName}
        open={routinesOpen}
        onOpenChange={setRoutinesOpen}
        onRefresh={desk.loadRoutines}
        onCreate={desk.createRoutine}
        onToggleEnabled={desk.toggleRoutine}
        onLoadHistory={desk.loadRoutineHistory}
        onDelete={desk.deleteRoutine}
        onImportPlaybook={desk.importPlaybook}
        onPreviewPlaybook={desk.previewPlaybook}
        onCatchupRoutine={desk.catchupRoutine}
        onCatchupAll={desk.catchupAllRoutines}
        starterPlaybooks={desk.starterPlaybooks}
        onLaunchStarter={desk.launchStarterPlaybook}
        workspaceFiles={desk.files}
        pipelineRuns={desk.pipelineRuns}
        loading={desk.routinesLoading}
        loadError={desk.routinesError}
        createError={desk.routineSaveError}
        onResumePipeline={desk.resumePipeline}
        onRetryPipeline={desk.retryPipeline}
        onCancelPipeline={desk.cancelPipeline}
        onOpenFile={(p) => {
          setRoutinesOpen(false);
          setViewerPath(p);
        }}
        onRunNow={async (rt) => {
          if (rt.steps_v2 && rt.steps_v2.length > 0) {
            await desk.runRoutineNow(rt);
            return;
          }
          setFace("chat");
          await desk.runRoutineNow(rt);
        }}
        onOpenThread={(id) => {
          desk.openThread(id);
          setFace("chat");
        }}
      />
      )}

      {connectorsOpen && (
      <ConnectorsPanel
        open={connectorsOpen}
        onOpenChange={setConnectorsOpen}
        routines={desk.routines}
        status={desk.status}
        onChanged={() => {
          onPaperChanged();
          void refreshPluginsCount();
        }}
        onOpenToday={() => switchFace("paper")}
      />
      )}

      {pluginsOpen && (
      <PluginsPanel
        open={pluginsOpen}
        onOpenChange={setPluginsOpen}
        canManageConnectors={isAdminOrLegacy}
        uiMode={uiMode}
        focusPluginId={focusPluginId}
        onFocusHandled={() => setFocusPluginId(null)}
        onOpenConnectors={() => setConnectorsOpen(true)}
        onChanged={(n, recs) => {
          setPluginsCount(n);
          if (typeof recs === "number") setPluginsRecCount(recs);
        }}
      />
      )}

      {settingsOpen && (
      <SettingsPanel
        theme={theme}
        onTheme={setTheme}
        surface={surface}
        onSurface={setSurface}
        uiMode={uiMode}
        onUiMode={setUiMode}
        status={desk.status}
        auth={auth}
        onSignOut={onSignOut}
        onRefreshAuth={onRefreshAuth}
        people={peopleList}
        activePerson={activePersonId}
        onRefreshPeople={desk.loadPeople}
        onSwitchPerson={async (id) => {
          await desk.switchPerson(id);
          runAfterPersonChange();
        }}
        onAddPerson={() => setAddPersonOpen(true)}
        onExportAuditBundle={handleExportAuditBundle}
        onConfigSaved={() => {
          desk.loadStatus();
          desk.loadMetering();
          paper.load();
        }}
        onRestored={() => {
          desk.loadPeople();
          desk.loadStatus();
          runAfterPersonChange();
        }}
        onOpenHelp={() => setHelpOpen(true)}
        onHelpConfigSaved={(cfg) => setHelpConfig(cfg)}
        onOpenManagement={isStrictAdmin ? () => setManagementOpen(true) : undefined}
        u={u}
        open={settingsOpen}
        onOpenChange={setSettingsOpen}
        hideTrigger
      />
      )}

      {helpOpen && (
      <HelpPanel
        open={helpOpen}
        onOpenChange={setHelpOpen}
        helpConfig={helpConfig}
        onRefreshHelpConfig={loadHelpConfig}
        onOpenSettings={() => setSettingsOpen(true)}
        onReplayOnboarding={() => setOnboardingModalOpen(true)}
        onOpenToday={() => switchFace("paper")}
      />
      )}

      {voiceCallOpen && (
      <VoiceCallDrawer
        open={voiceCallOpen}
        onOpenChange={setVoiceCallOpen}
        personName={personName}
        threadId={desk.threadId}
        onThreadUpdated={(tid) => {
          void desk.openThread(tid);
          desk.loadThreads();
        }}
      />
      )}

      {isStrictAdmin && managementOpen && (
      <SupportManagementModal
        open={managementOpen}
        onOpenChange={setManagementOpen}
        people={peopleList}
      />
      )}

      {sessionHubOpen && (
      <SessionHubModal
        open={sessionHubOpen}
        onOpenChange={setSessionHubOpen}
        onOpenThread={(tid) => {
          desk.openThread(tid);
          setFace("chat");
        }}
        onSessionsChanged={() => desk.loadThreads()}
      />
      )}

      {onboardingModalOpen && (
      <OnboardingModal
        open={onboardingModalOpen}
        onOpenChange={setOnboardingModalOpen}
        adminContact={helpConfig?.admin_contact ?? null}
        saving={onboardingSaving}
        onComplete={() => void handleCompleteOnboarding()}
        onOpenFiles={openFilesInspector}
        onOpenSkills={() => setSkillsOpen(true)}
        onOpenHelp={() => setHelpOpen(true)}
      />
      )}

      {viewerPath && (
      <FileViewerModal
        filePath={viewerPath}
        status={desk.status}
        personName={personName}
        onClose={() => setViewerPath(null)}
        onAskAbout={(p) => {
          setViewerPath(null);
          setFace("chat");
          desk.setDraft(`Review ${p} and summarize key findings.`);
          requestAnimationFrame(() => inputRef.current?.focus());
        }}
        onRunWorkflow={(prompt) => {
          setViewerPath(null);
          setFace("chat");
          desk.setDraft(prompt);
          requestAnimationFrame(() => inputRef.current?.focus());
        }}
        onRestored={() => {
          desk.loadFiles();
          paper.load();
        }}
      />
      )}
      </Suspense>
    </div>
    </MotionConfig>
    </LazyMotion>
  );
}

export function App() {
  const [theme, setTheme] = useTheme();
  const [surface, setSurface] = useSurface();
  const [uiMode, setUiMode] = useUiMode();
  const [auth, setAuth] = useState<AuthMePayload | null>(null);
  const [authLoading, setAuthLoading] = useState(!isWebStandalone());

  const refreshAuth = useCallback(async () => {
    if (isWebStandalone()) {
      setAuth(null);
      setAuthLoading(false);
      return;
    }
    const r = await fetchAuthMe();
    if (r.ok && r.data && typeof r.data.auth_required === "boolean") {
      setAuth(r.data);
    } else {
      // Fallback for older backends without /api/auth/me
      setAuth({
        authenticated: false,
        auth_required: false,
        needs_setup: false,
        oidc_enabled: false,
        tls: window.location.protocol === "https:",
        user: null,
      });
    }
    setAuthLoading(false);
  }, []);

  useEffect(() => {
    void refreshAuth();
  }, [refreshAuth]);

  const handleSignOut = useCallback(async () => {
    await logoutSession();
    try {
      sessionStorage.removeItem("ergon-thread");
    } catch { /* ignore */ }
    await refreshAuth();
  }, [refreshAuth]);

  if (authLoading) {
    return (
      <div className="flex min-h-dvh items-center justify-center bg-canvas text-ink">
        <div className="flex items-center gap-2 text-sm text-ink-2">
          <ShieldCheck className="size-4 text-icon" strokeWidth={1.5} aria-hidden />
          <span>Checking session…</span>
        </div>
      </div>
    );
  }

  if (auth?.auth_required && !auth.authenticated) {
    return <AuthScreen auth={auth} onAuthenticated={refreshAuth} />;
  }

  return (
    <WorkspaceApp
      key={auth?.user?.id ?? "local"}
      auth={auth}
      theme={theme}
      setTheme={setTheme}
      surface={surface}
      setSurface={setSurface}
      uiMode={uiMode}
      setUiMode={setUiMode}
      onSignOut={handleSignOut}
      onRefreshAuth={refreshAuth}
    />
  );
}
export default App;
