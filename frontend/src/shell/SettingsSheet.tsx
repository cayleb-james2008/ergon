import { useState, type FormEvent } from "react";
import { useSkyline } from "@/lib/skyline";
import {
  Activity,
  BookOpen,
  Bot,
  ChevronDown,
  ChevronRight,
  ClipboardCheck,
  Laptop,
  LogOut,
  Mic,
  Palette,
  Moon,
  Plus,
  RefreshCw,
  Scale,
  Settings,
  Shield,
  SlidersHorizontal,
  Sun,
  X,
} from "lucide-react";
import { toast } from "sonner";
import { AnimatedBackground } from "@/components/ui/animated-background";
import { Button } from "@/components/ui/button";
import {
  Expandable,
  ExpandableContent,
  ExpandableTrigger,
} from "@/components/ui/expandable";
import { Input } from "@/components/ui/input";
import { SlidingNumber } from "@/components/ui/sliding-number";
import { FocusSheet, openThing } from "@/chrome/FocusSheet";
import { ConfirmMorph } from "@/chrome/ConfirmMorph";
import { PhasePill, Tag } from "@/parts";
import { PhoneCode } from "@/shell/PhoneCode";
import { BackupsPanel } from "@/shell/BackupsPanel";
import { EmailPanel } from "@/shell/EmailPanel";
import { ImportPanel } from "@/shell/ImportPanel";
import { TrustPanel } from "@/shell/TrustPanel";
import { ConnectionsPanel } from "@/views/ConnectionsPanel";
import { ModelKeyPanel } from "@/shell/ModelKeyPanel";
import { PasswordPanel } from "@/shell/PasswordPanel";
import { TwoStepPanel } from "@/shell/TwoStepPanel";
import {
  convertDelegationItem,
  createDecisionPrecedent,
  forgetContextItem,
  getContextDigest,
  getContextFiles,
  getDecisionPrecedents,
  getDelegationAudit,
  getSelfHealStatus,
  getTeamAgents,
  logoutSession,
  pinContextNote,
  saveDelegationAudit,
  synthesizeContext,
  type AuthMePayload,
  type ContextDigestSummary,
  type ContextFilesPayload,
  type ContextPinnedEntry,
  type DecisionPrecedent,
  type DelegationAuditItem,
  type SelfHealStatusPayload,
  type Status,
  type TeamAgentRecord,
} from "@/lib/api";
import { scrubUserText, type AgentIdentity } from "@/lib/v050";
import { getVoiceStatus, uninstallVoiceModels, type VoiceStatusPayload } from "@/lib/voiceApi";
import { VoicePicker } from "@/shell/VoicePicker";
import type { ThemeSetting, UiMode } from "@/state/useErgonState";
import * as preset from "@/motion";
import { cn } from "@/lib/utils";
import { isLocal, roleLabel } from "@/lib/words";

const CONTEXT_SECTIONS = [
  { id: "taste", label: "Work preferences" },
  { id: "projects", label: "Active projects" },
  { id: "people", label: "People & collaborators" },
  { id: "apps", label: "Connected tools" },
];

function formatPinnedEntry(entry: ContextPinnedEntry): { label: string; key: string; section?: string } {
  if (typeof entry === "string") {
    return { label: scrubUserText(entry), key: entry };
  }
  const note = String(entry.note || entry.text || "").trim();
  const section = entry.section ? String(entry.section) : undefined;
  return {
    label: scrubUserText(note),
    key: note,
    section,
  };
}

function formatUpdatedTime(tsMs?: number): string {
  if (!tsMs || !Number.isFinite(tsMs)) return "Updated today";
  try {
    return new Date(tsMs).toLocaleString([], {
      month: "short",
      day: "numeric",
      hour: "numeric",
      minute: "2-digit",
    });
  } catch {
    return "Updated today";
  }
}

export function SettingsSheet({
  theme,
  setTheme,
  uiMode,
  setUiMode,
  identity,
  auth,
  status,
  serverMode,
  onSignedOut,
  collapsed,
  closeMenu,
}: {
  theme: ThemeSetting;
  setTheme: (t: ThemeSetting) => void;
  uiMode: UiMode;
  setUiMode: (m: UiMode) => void;
  identity?: AgentIdentity;
  auth: AuthMePayload | null;
  status: Status | null;
  serverMode: "employee" | "manager";
  onSignedOut: () => Promise<void>;
  collapsed?: boolean;
  closeMenu?: () => void;
}) {
  const [voiceStatus, setVoiceStatus] = useState<VoiceStatusPayload | null>(null);
  const [contextDigest, setContextDigest] = useState<ContextDigestSummary | null>(null);
  const [contextFiles, setContextFiles] = useState<ContextFilesPayload | null>(null);
  const [layersExpanded, setLayersExpanded] = useState(false);
  const [moreOpen, setMoreOpen] = useState(false);
  const [refreshingContext, setRefreshingContext] = useState(false);
  const [skyline, setSkyline] = useSkyline();
  const [pinSection, setPinSection] = useState("taste");
  const [pinNote, setPinNote] = useState("");
  const [savingPin, setSavingPin] = useState(false);
  const [selfHeal, setSelfHeal] = useState<SelfHealStatusPayload | null>(null);

  const [delegationItems, setDelegationItems] = useState<DelegationAuditItem[]>([]);
  const [auditTitle, setAuditTitle] = useState("");
  const [auditFreq, setAuditFreq] = useState(2);
  const [auditTeach, setAuditTeach] = useState(2);
  const [auditVerify, setAuditVerify] = useState(2);
  const [auditReverse, setAuditReverse] = useState(2);
  const [auditTaste, setAuditTaste] = useState(1);
  const [savingAudit, setSavingAudit] = useState(false);

  const [teamAgents, setTeamAgents] = useState<TeamAgentRecord[]>([]);
  const [precedents, setPrecedents] = useState<DecisionPrecedent[]>([]);
  const [decisionTitle, setDecisionTitle] = useState("");
  const [decisionRationale, setDecisionRationale] = useState("");
  const [savingDecision, setSavingDecision] = useState(false);
  const isManagerConsole = serverMode === "manager" && Boolean(auth?.user?.is_admin);
  // On the company's server the address this page came from is the one that works everywhere.
  const phoneUrls = isLocal() ? (status?.network_urls ?? []).slice(0, 2) : [window.location.origin];

  const loadSettingsPanels = () => {
    setMoreOpen(false);
    void getVoiceStatus().then((res) => {
      if (res.ok) setVoiceStatus(res.data);
    });
    if (!isManagerConsole) {
      void getContextDigest().then((res) => {
        if (res.ok) setContextDigest(res.data.digest);
      });
      void getContextFiles().then((res) => {
        if (res.ok) setContextFiles(res.data);
      });
      void getSelfHealStatus().then((res) => {
        if (res.ok) setSelfHeal(res.data);
      });
      void getDelegationAudit().then((res) => {
        if (res.ok) setDelegationItems(res.data.items);
      });
      void getTeamAgents().then((res) => {
        if (res.ok) setTeamAgents(res.data.agents);
      });
      void getDecisionPrecedents().then((res) => {
        if (res.ok) setPrecedents(res.data.precedents);
      });
    }
  };

  const handleRefreshContext = async () => {
    setRefreshingContext(true);
    const res = await synthesizeContext();
    if (res.ok) {
      setContextDigest(res.data.digest);
      const filesRes = await getContextFiles();
      if (filesRes.ok) setContextFiles(filesRes.data);
      toast.success("Refreshed what your assistant knows.");
    } else {
      toast.error(res.error || "Could not refresh assistant summary.");
    }
    setRefreshingContext(false);
  };

  const handlePinPreference = async (e: FormEvent) => {
    e.preventDefault();
    const note = pinNote.trim();
    if (!note) return;
    setSavingPin(true);
    const res = await pinContextNote(pinSection, note);
    setSavingPin(false);
    if (res.ok) {
      setPinNote("");
      if (res.data.digest) setContextDigest(res.data.digest);
      const filesRes = await getContextFiles();
      if (filesRes.ok) setContextFiles(filesRes.data);
      toast.success("Saved preference for future sessions.");
    } else {
      toast.error(res.error || "Could not save that preference.");
    }
  };

  const handleForgetItem = async (item: string) => {
    const clean = item.trim();
    if (!clean) return;
    const res = await forgetContextItem(clean);
    if (res.ok) {
      if (res.data.digest) setContextDigest(res.data.digest);
      const filesRes = await getContextFiles();
      if (filesRes.ok) setContextFiles(filesRes.data);
      toast.success("Removed from assistant memory.");
    } else {
      toast.error(res.error || "Could not remove that item.");
    }
  };

  const themeOptions: Array<{ id: ThemeSetting; label: string; Icon: typeof Sun }> = [
    { id: "system", label: "System", Icon: Laptop },
    { id: "light", label: "Light", Icon: Sun },
    { id: "dark", label: "Dark", Icon: Moon },
  ];

  const modeOptions: Array<{ id: UiMode; label: string; desc: string }> = [
    { id: "simple", label: "Simple", desc: "Chat with your assistant" },
    { id: "advanced", label: "More tools", desc: "Add the work board and extra views" },
  ];

  return (
    <FocusSheet
      thing="settings"
      closeMenu={closeMenu}
      triggerLabel="Settings"
      onOpen={loadSettingsPanels}
      trigger={
        <span
          className={cn(
            "flex h-9 w-full items-center gap-2.5 rounded-lg px-2.5 text-sm font-medium text-ink-2 transition-colors duration-(--dur-press) ease-(--ease-house) hover:bg-board hover:text-ink active:bg-track",
            collapsed && "justify-center px-0"
          )}
        >
          <Settings className="size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
          {!collapsed && <span>Settings</span>}
        </span>
      }
      body={(s) => (
        <div className="flex flex-col gap-5">
          <div className="flex items-start justify-between gap-3">
            <div>
              <s.Title className="text-title font-medium text-ink">Settings</s.Title>
              <s.Desc className="mt-0.5 text-sm text-ink-2">
                Make your workspace feel right for you.
              </s.Desc>
            </div>
            <s.Close />
          </div>

          {!isManagerConsole && identity && (
            <div className="flex items-center justify-between gap-3 rounded-panel bg-board p-4">
              <div className="min-w-0">
                <p className="text-sm font-medium text-ink">Your assistant: {identity.name}</p>
                <p className="mt-1 text-sm text-ink-2">Change their name, style, and how they work with you.</p>
              </div>
              <s.CloseAction onClick={() => openThing("identity")}>Customize</s.CloseAction>
            </div>
          )}

          <div className="flex flex-col gap-2 border-t border-hairline pt-4">
            <span className="inline-flex items-center gap-1.5 text-base font-medium text-ink">
              <Palette className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />
              Theme
            </span>
            <div className="inline-flex w-full rounded-lg bg-track p-1">
              <AnimatedBackground
                defaultValue={theme}
                onValueChange={(val) => {
                  if (val === "system" || val === "light" || val === "dark") {
                    setTheme(val);
                  }
                }}
                className="rounded-md bg-raised shadow-raised"
              >
                {themeOptions.map(({ id, label, Icon }) => (
                  <Button
                    key={id}
                    data-id={id}
                    aria-pressed={theme === id}
                    variant="ghost"
                    size="sm"
                    onClick={() => setTheme(id)}
                    className={cn(
                      "flex-1 justify-center gap-1.5 border-0 bg-transparent hover:bg-transparent",
                      theme === id ? "text-ink" : "text-ink-2"
                    )}
                  >
                    {/* One row: AnimatedBackground wraps the content in a block. */}
                    <span className="inline-flex items-center gap-1.5">
                      <Icon className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                      <span>{label}</span>
                    </span>
                  </Button>
                ))}
              </AnimatedBackground>
            </div>
          </div>

          <label className="flex min-h-11 cursor-pointer items-center justify-between gap-3 border-t border-hairline pt-4 text-sm text-ink">
            <span className="flex flex-col">
              <span className="font-medium">Skyline on Today</span>
              <span className="text-xs text-ink-2">A small animated city above your greeting.</span>
            </span>
            <input type="checkbox" data-testid="skyline-toggle" className="size-5 accent-[var(--ink)]" checked={skyline} onChange={(e) => setSkyline(e.target.checked)} />
          </label>

          {!isManagerConsole && (
            <div className="flex flex-col gap-2 border-t border-hairline pt-4">
              <span className="inline-flex items-center gap-1.5 text-base font-medium text-ink">
                <SlidersHorizontal className="size-[18px] text-icon" strokeWidth={1.5} aria-hidden="true" />
                Workspace
              </span>
              <div className="grid gap-2 sm:grid-cols-2">
                {modeOptions.map((opt) => {
                  const active = uiMode === opt.id;
                  return (
                    <Button
                      key={opt.id}
                      variant={active ? "default" : "outline"}
                      className="h-auto sm:h-auto flex-col items-start gap-0.5 px-3 py-2.5 text-left"
                      onClick={() => setUiMode(opt.id)}
                      aria-pressed={active}
                    >
                      <span className="text-sm font-medium">{opt.label}</span>
                      <span className="text-xs font-normal opacity-80">{opt.desc}</span>
                    </Button>
                  );
                })}
              </div>
            </div>
          )}

          {phoneUrls.length > 0 && <PhoneCode urls={phoneUrls} signedIn={Boolean(auth?.user)} />}

          <details className="group flex flex-col gap-2.5 border-t border-hairline pt-4" data-testid="account-details">
            <summary className="flex min-h-11 cursor-pointer list-none items-center gap-1.5 text-base font-medium text-ink [&::-webkit-details-marker]:hidden">
              <Shield className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />
              <span>{isManagerConsole ? "Your account" : "Account & device"}</span>
              <span className="min-w-0 flex-1 truncate font-normal text-ink-2">
                {[auth?.user?.display_name || auth?.user?.username || status?.person?.name, isManagerConsole ? "AI & IT Lead" : roleLabel(auth?.user?.role || "member"), status?.version].filter(Boolean).join(" · ")}
              </span>
              <ChevronDown className="size-4 shrink-0 text-icon transition-transform group-open:rotate-180" strokeWidth={1.75} aria-hidden="true" />
            </summary>
            <div className="mt-2.5 flex flex-col gap-2 rounded-lg bg-board p-3 text-sm">
              <div className="flex items-center justify-between gap-2">
                <span className="text-ink-2">Signed in</span>
                <span className="font-medium text-ink">
                  {auth?.user?.display_name || auth?.user?.username || status?.person?.name || "Local workspace"}
                </span>
              </div>
              <div className="flex items-center justify-between gap-2">
                <span className="text-ink-2">Role</span>
                <PhasePill phase={isManagerConsole ? "AI & IT Lead" : roleLabel(auth?.user?.role || "member")} tone="info" />
              </div>
              <div className="flex items-center justify-between gap-2">
                <span className="text-ink-2">Model</span>
                <span className="font-mono text-xs text-ink">
                  {status?.model || (status?.model_configured ? "Configured" : "Pending setup")}
                </span>
              </div>
              <div className="flex items-center justify-between gap-2">
                <span className="text-ink-2">Engine version</span>
                <span className="font-mono text-xs text-ink-2">{status?.version || "—"}</span>
              </div>
              {!isManagerConsole && (
                <div className="flex items-center justify-between gap-2">
                  <span className="inline-flex items-center gap-1.5 text-ink-2">
                    <Mic className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                    Local voice chat
                  </span>
                  <div className="flex items-center gap-2">
                    <PhasePill
                      phase={voiceStatus?.installed ? voiceStatus.profile : "Not installed"}
                      tone={voiceStatus?.installed ? "active" : "inactive"}
                    />
                    {voiceStatus?.installed && voiceStatus.can_manage !== false && (
                      <ConfirmMorph
                        label="Remove"
                        prompt="Remove local voice models?"
                        confirmLabel="Remove"
                        size="xs"
                        onConfirm={async () => {
                          const r = await uninstallVoiceModels();
                          if (r.ok) setVoiceStatus(r.data);
                        }}
                      />
                    )}
                  </div>
                </div>
              )}
              {!isManagerConsole && voiceStatus?.installed && voiceStatus.can_manage !== false && (
                <div className="flex items-center justify-between gap-2">
                  <span className="text-ink-2">Voice</span>
                  <VoicePicker status={voiceStatus} onChange={setVoiceStatus} />
                </div>
              )}
            </div>
          </details>

          <EmailPanel admin={!auth?.user || auth.user.role === "admin"} />
          <Expandable
            expanded={moreOpen}
            onToggle={() => setMoreOpen((v) => !v)}
            expandDirection="vertical"
            expandBehavior="push"
            transitionDuration={preset.dur.swap}
            easeType={preset.ease}
            className="border-t border-hairline pt-4"
            data-testid="advanced-settings"
          >
            <ExpandableTrigger className="flex w-full items-center justify-between gap-2 rounded-lg px-1 py-2 text-left text-sm font-medium text-ink transition-colors duration-(--dur-press) ease-(--ease-house) hover:bg-track/50 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring">
              <span>
                More settings <span className="ml-1 text-xs font-normal text-ink-2">Account, connections, and workspace tools</span>
              </span>
              {moreOpen ? (
                <ChevronDown className="size-3.5 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
              ) : (
                <ChevronRight className="size-3.5 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
              )}
            </ExpandableTrigger>
            <ExpandableContent preset="fade" keepMounted inert={!moreOpen} className="-mx-1">
            <div className="flex flex-col gap-5 px-1 pt-2 pb-1">
          <ConnectionsPanel />
          <TrustPanel />
          {auth?.user && <ModelKeyPanel />}
          {auth?.user && (auth.user as { has_password?: boolean }).has_password !== false && <PasswordPanel />}
          {auth?.user && <TwoStepPanel />}
          {auth?.user?.role === "admin" && <BackupsPanel />}
          {auth?.user?.role === "admin" && <ImportPanel />}

          {!isManagerConsole && (
            <>
              <div className="flex flex-col gap-2.5 border-t border-hairline pt-4">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="inline-flex items-center gap-1.5 text-base font-medium text-ink">
                    <BookOpen className="size-[18px] text-icon" strokeWidth={1.5} aria-hidden="true" />
                    What your assistant knows
                  </span>
                  <Button
                    variant="outline"
                    size="xs"
                    loading={refreshingContext}
                    onClick={() => void handleRefreshContext()}
                  >
                    <RefreshCw className="size-3" strokeWidth={1.5} aria-hidden="true" />
                    Refresh now
                  </Button>
                </div>

                <div className="flex flex-col gap-2.5 rounded-lg bg-board p-3 text-sm">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-xs text-ink-2">
                      Daily summary (read-only during chats)
                    </span>
                    <span className="font-mono text-xs text-ink-2">
                      {formatUpdatedTime(
                        contextFiles?.synthesized_at_ms || contextDigest?.synthesized_at_ms
                      )}
                    </span>
                  </div>

                  {contextDigest?.summary_markdown ? (
                    <p className="whitespace-pre-wrap break-words text-sm leading-5 text-ink [overflow-wrap:anywhere]">
                      {scrubUserText(contextDigest.summary_markdown)}
                    </p>
                  ) : (
                    <p className="text-sm text-ink-2">
                      No daily summary built yet. Click &ldquo;Refresh now&rdquo; to compile your active projects and preferences.
                    </p>
                  )}

                  {contextDigest &&
                    (contextDigest.active_projects.length > 0 ||
                      contextDigest.connected_apps.length > 0) && (
                      <div className="flex flex-wrap gap-1.5">
                        {contextDigest.active_projects.slice(0, 4).map((proj) => (
                          <span
                            key={`proj-${proj}`}
                            className="inline-flex items-center gap-1 rounded-full bg-surface px-2 py-0.5 text-xs text-ink-2"
                          >
                            <span>{scrubUserText(proj)}</span>
                            <Button
                              variant="ghost"
                              size="icon-xs"
                              aria-label={`Forget ${proj}`}
                              onClick={() => void handleForgetItem(proj)}
                              className="size-4 p-0 text-ink-3 hover:text-ink"
                            >
                              <X className="size-3" strokeWidth={1.5} aria-hidden="true" />
                            </Button>
                          </span>
                        ))}
                        {contextDigest.connected_apps.slice(0, 4).map((app) => (
                          <span
                            key={`app-${app}`}
                            className="inline-flex items-center gap-1 rounded-full bg-surface px-2 py-0.5 text-xs text-ink-2"
                          >
                            <span>{scrubUserText(app)}</span>
                          </span>
                        ))}
                      </div>
                    )}

                  <form
                    onSubmit={(e) => void handlePinPreference(e)}
                    className="flex flex-col gap-2 border-t border-hairline pt-2.5"
                  >
                    <span className="text-xs font-medium text-ink">
                      Remember this preference
                    </span>
                    <div className="flex flex-wrap items-center gap-2">
                      <select
                        aria-label="Preference category"
                        value={pinSection}
                        onChange={(e) => setPinSection(e.target.value)}
                        className="h-8 rounded-md border border-hairline bg-surface px-2 text-xs text-ink focus-visible:outline-2 focus-visible:outline-ring"
                      >
                        {CONTEXT_SECTIONS.map((sec) => (
                          <option key={sec.id} value={sec.id}>
                            {sec.label}
                          </option>
                        ))}
                      </select>
                      <Input
                        value={pinNote}
                        onChange={(e) => setPinNote(e.target.value)}
                        aria-label="Preference to remember"
                        placeholder="e.g. Always include an executive summary first"
                        className="min-w-0 flex-1 text-sm"
                      />
                      <Button
                        type="submit"
                        size="xs"
                        loading={savingPin}
                        disabled={!pinNote.trim()}
                      >
                        <Plus className="size-3" strokeWidth={1.5} aria-hidden="true" />
                        Save
                      </Button>
                    </div>
                  </form>

                  {contextFiles && contextFiles.pinned.length > 0 && (
                    <div className="flex flex-col gap-1.5 border-t border-hairline pt-2">
                      <span className="text-xs text-ink-3">Saved preferences</span>
                      <ul className="flex flex-col gap-1">
                        {contextFiles.pinned.map((entry, idx) => {
                          const p = formatPinnedEntry(entry);
                          if (!p.key) return null;
                          return (
                            <li
                              key={`${p.key}-${idx}`}
                              className="flex items-center justify-between gap-2 rounded-md bg-surface px-2.5 py-1.5 text-xs"
                            >
                              <span className="min-w-0 break-words text-ink [overflow-wrap:anywhere]">
                                {p.section && (
                                  <span className="mr-1.5 font-mono text-ink-3">
                                    [{p.section}]
                                  </span>
                                )}
                                {p.label}
                              </span>
                              <Button
                                variant="ghost"
                                size="xs"
                                onClick={() => void handleForgetItem(p.key)}
                                className="shrink-0 text-xs text-ink-2 hover:text-ink"
                              >
                                Forget
                              </Button>
                            </li>
                          );
                        })}
                      </ul>
                    </div>
                  )}

                  {contextFiles && contextFiles.files.length > 0 && (
                    <Expandable
                      expanded={layersExpanded}
                      onToggle={() => setLayersExpanded((v) => !v)}
                      expandDirection="vertical"
                      expandBehavior="push"
                      transitionDuration={preset.dur.swap}
                      easeType={preset.ease}
                      className="rounded-md border border-hairline bg-surface"
                    >
                      <ExpandableTrigger className="flex w-full items-center justify-between gap-2 px-2.5 py-2 text-left text-xs font-medium text-ink transition-colors duration-(--dur-press) ease-(--ease-house) hover:bg-track/50 active:scale-[0.99] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring">
                        <span>Preview read-only summary layers ({contextFiles.files.length})</span>
                        {layersExpanded ? (
                          <ChevronDown className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
                        ) : (
                          <ChevronRight className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
                        )}
                      </ExpandableTrigger>
                      <ExpandableContent preset="fade">
                        <div className="flex flex-col gap-2 border-t border-hairline p-2.5">
                          {contextFiles.files.map((layer) => (
                            <div
                              key={layer.name}
                              className="flex flex-col gap-1 rounded-md bg-board p-2"
                            >
                              <div className="flex items-center justify-between gap-2">
                                <span className="text-xs font-medium text-ink">
                                  {scrubUserText(layer.title || layer.name)}
                                </span>
                                <span className="font-mono text-xs text-ink-3">
                                  {formatUpdatedTime(layer.updated_ms)}
                                </span>
                              </div>
                              <pre className="max-h-28 overflow-y-auto whitespace-pre-wrap break-words font-sans text-xs leading-5 text-ink-2 [overflow-wrap:anywhere]">
                                {scrubUserText(layer.markdown) || "Empty"}
                              </pre>
                            </div>
                          ))}
                        </div>
                      </ExpandableContent>
                    </Expandable>
                  )}
                </div>
              </div>

              <div className="flex flex-col gap-2.5 border-t border-hairline pt-4">
                <div className="flex items-center justify-between gap-2">
                  <span className="inline-flex items-center gap-1.5 text-base font-medium text-ink">
                    <Activity className="size-[18px] text-icon" strokeWidth={1.5} aria-hidden="true" />
                    App connection health
                  </span>
                  <PhasePill
                    phase={
                      selfHeal
                        ? selfHeal.healthy
                          ? "All connected"
                          : "Needs attention"
                        : "Checking"
                    }
                    tone={!selfHeal ? "info" : selfHeal.healthy ? "active" : "warn"}
                  />
                </div>
                <div className="flex flex-col gap-2 rounded-lg bg-board p-3 text-sm">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-xs text-ink-2">Auto-recovered in last 24h</span>
                    <span className="font-mono text-xs font-medium text-ink tabular-nums">
                      <SlidingNumber value={selfHeal?.auto_recovered_24h ?? 0} />
                    </span>
                  </div>
                  {selfHeal && selfHeal.needs_attention.length > 0 ? (
                    <ul className="flex flex-col gap-1.5 border-t border-hairline pt-2">
                      {selfHeal.needs_attention.map((ev, idx) => (
                        <li
                          key={ev.id || `${ev.integration || "app"}-${idx}`}
                          className="flex flex-col gap-0.5 rounded-md bg-surface p-2 text-xs"
                        >
                          <div className="flex items-center justify-between gap-2">
                            <span className="font-medium text-ink">
                              {scrubUserText(ev.integration || "Connected app")}
                            </span>
                            <PhasePill phase="Needs check" tone="warn" />
                          </div>
                          {ev.plain_english && (
                            <span className="text-ink-2">{scrubUserText(ev.plain_english)}</span>
                          )}
                          {ev.recommended_action && (
                            <span className="text-ink">
                              Next step: {scrubUserText(ev.recommended_action)}
                            </span>
                          )}
                        </li>
                      ))}
                    </ul>
                  ) : (
                    <p className="text-sm text-ink-2">
                      {selfHeal && selfHeal.events.length > 0
                        ? scrubUserText(
                            selfHeal.events[0]?.plain_english ||
                              "Recent temporary blips were resolved automatically."
                          )
                        : "All connected tools are responding normally."}
                    </p>
                  )}
                </div>
              </div>

              {/* Task Delegation Check */}
              <div className="flex flex-col gap-2.5 border-t border-hairline pt-4">
                <span className="inline-flex items-center gap-1.5 text-base font-medium text-ink">
                  <ClipboardCheck className="size-[18px] text-icon" strokeWidth={1.5} aria-hidden="true" />
                  Task Delegation Check
                </span>
                <form
                  onSubmit={async (e) => {
                    e.preventDefault();
                    if (!auditTitle.trim()) return;
                    setSavingAudit(true);
                    const res = await saveDelegationAudit({
                      title: auditTitle.trim(),
                      value_frequency: auditFreq,
                      teachability: auditTeach,
                      verifiability: auditVerify,
                      reversibility: auditReverse,
                      low_personal_taste: auditTaste,
                    });
                    setSavingAudit(false);
                    if (res.ok) {
                      setDelegationItems((prev) => [res.data.item, ...prev]);
                      setAuditTitle("");
                      toast.success("Checked task readiness.");
                    } else {
                      toast.error(res.error || "Could not save task check.");
                    }
                  }}
                  className="flex flex-col gap-2 rounded-lg bg-board p-3 text-xs"
                >
                  <Input
                    value={auditTitle}
                    onChange={(e) => setAuditTitle(e.target.value)}
                    aria-label="Task to check for delegation"
                    placeholder="Describe a recurring task (e.g. Weekly invoice summary)"
                    className="text-sm"
                  />
                  <div className="grid gap-1.5 sm:grid-cols-2">
                    {[
                      { label: "How often it repeats", value: auditFreq, set: setAuditFreq },
                      { label: "Easy to explain", value: auditTeach, set: setAuditTeach },
                      { label: "Easy to check output", value: auditVerify, set: setAuditVerify },
                      { label: "Safe to undo", value: auditReverse, set: setAuditReverse },
                      { label: "Needs little personal voice", value: auditTaste, set: setAuditTaste },
                    ].map((dim) => (
                      <label key={dim.label} className="flex items-center justify-between gap-2 rounded-md bg-surface px-2.5 py-1.5 text-xs text-ink-2">
                        <span>{dim.label}</span>
                        <select
                          aria-label={dim.label}
                          value={dim.value}
                          onChange={(e) => dim.set(Number(e.target.value))}
                          className="rounded border border-hairline bg-board px-1.5 py-0.5 font-mono text-xs text-ink"
                        >
                          <option value={0}>0 (Low)</option>
                          <option value={1}>1 (Med)</option>
                          <option value={2}>2 (High)</option>
                        </select>
                      </label>
                    ))}
                  </div>
                  <div className="flex items-center justify-between gap-2 pt-1">
                    <span className="text-ink-2">
                      Score:{" "}
                      <span className="font-mono font-medium text-ink tabular-nums">
                        {auditFreq + auditTeach + auditVerify + auditReverse + auditTaste}/10
                      </span>{" "}
                      ({auditFreq + auditTeach + auditVerify + auditReverse + auditTaste >= 8
                        ? "Run automatically"
                        : auditFreq + auditTeach + auditVerify + auditReverse + auditTaste >= 4
                          ? "Work together"
                          : "Keep human"})
                    </span>
                    <Button type="submit" size="xs" loading={savingAudit} disabled={!auditTitle.trim()}>
                      Check task
                    </Button>
                  </div>

                  {delegationItems.length > 0 && (
                    <ul className="flex flex-col gap-1.5 border-t border-hairline pt-2">
                      {delegationItems.slice(0, 4).map((it) => {
                        const tierLabel =
                          it.tier === "auto_delegate"
                            ? "Run automatically"
                            : it.tier === "collaborative"
                              ? "Work together"
                              : "Keep human";
                        return (
                          <li
                            key={it.id}
                            className="flex flex-wrap items-center justify-between gap-2 rounded-md bg-surface px-2.5 py-1.5"
                          >
                            <div className="min-w-0 flex-1">
                              <div className="truncate font-medium text-ink">{scrubUserText(it.title)}</div>
                              <div className="flex items-center gap-1.5 text-ink-2">
                                <span className="font-mono tabular-nums">{it.total_score}/10</span>
                                <Tag k={it.tier === "auto_delegate" ? "mint" : "neutral"}>{tierLabel}</Tag>
                              </div>
                            </div>
                            {!it.converted && it.tier !== "human_led" && (
                              <Button
                                variant="outline"
                                size="xs"
                                onClick={async () => {
                                  const r = await convertDelegationItem(it.id, { cadence: "weekdays" });
                                  if (r.ok) {
                                    setDelegationItems((prev) =>
                                      prev.map((x) => (x.id === it.id ? { ...x, converted: true } : x))
                                    );
                                    toast.success("Turned into a weekday routine.");
                                  } else {
                                    toast.error(r.error || "Could not convert task.");
                                  }
                                }}
                              >
                                Turn into routine
                              </Button>
                            )}
                          </li>
                        );
                      })}
                    </ul>
                  )}
                </form>
              </div>

              {/* Team Assistants */}
              <div className="flex flex-col gap-2.5 border-t border-hairline pt-4">
                <span className="inline-flex items-center gap-1.5 text-base font-medium text-ink">
                  <Bot className="size-[18px] text-icon" strokeWidth={1.5} aria-hidden="true" />
                  Team Assistants
                </span>
                <div className="flex flex-col gap-2 rounded-lg bg-board p-3 text-xs">
                  {teamAgents.length === 0 ? (
                    <p className="text-ink-2">No shared team assistants configured yet.</p>
                  ) : (
                    <ul className="flex flex-col gap-2">
                      {teamAgents.map((ag) => (
                        <li
                          key={ag.id}
                          className="flex flex-col gap-1 rounded-md bg-surface p-2.5"
                        >
                          <div className="flex flex-wrap items-center justify-between gap-2">
                            <span className="font-medium text-ink">{scrubUserText(ag.name)}</span>
                            <Tag k="ops">
                              {ag.sharing_tier === "shared_agent"
                                ? "Shared assistant"
                                : ag.sharing_tier === "shared_knowledge"
                                  ? "Shared knowledge"
                                  : "Private"}
                            </Tag>
                          </div>
                          <div className="text-ink-2">
                            Owner: <span className="font-medium text-ink">{ag.human_owner_name || ag.human_owner_id}</span>
                          </div>
                          {ag.donts_policy.length > 0 && (
                            <div className="text-ink-2">
                              Hard boundaries: {ag.donts_policy.map(scrubUserText).join("; ")}
                            </div>
                          )}
                        </li>
                      ))}
                    </ul>
                  )}
                </div>
              </div>

              {/* Saved Team Decisions */}
              <div className="flex flex-col gap-2.5 border-t border-hairline pt-4">
                <span className="inline-flex items-center gap-1.5 text-base font-medium text-ink">
                  <Scale className="size-[18px] text-icon" strokeWidth={1.5} aria-hidden="true" />
                  Saved Team Decisions
                </span>
                <div className="flex flex-col gap-2 rounded-lg bg-board p-3 text-xs">
                  <form
                    onSubmit={async (e) => {
                      e.preventDefault();
                      if (!decisionTitle.trim() || !decisionRationale.trim()) return;
                      setSavingDecision(true);
                      const res = await createDecisionPrecedent({
                        title: decisionTitle.trim(),
                        rationale: decisionRationale.trim(),
                      });
                      setSavingDecision(false);
                      if (res.ok) {
                        setPrecedents((prev) => [res.data.precedent, ...prev]);
                        setDecisionTitle("");
                        setDecisionRationale("");
                        toast.success("Saved team decision.");
                      } else {
                        toast.error(res.error || "Could not save team decision.");
                      }
                    }}
                    className="flex flex-col gap-1.5"
                  >
                    <Input
                      value={decisionTitle}
                      onChange={(e) => setDecisionTitle(e.target.value)}
                      aria-label="Decision title"
                      placeholder="Decision (e.g. Always cite source rows on invoices)"
                      className="text-sm"
                    />
                    <div className="flex gap-2">
                      <Input
                        value={decisionRationale}
                        onChange={(e) => setDecisionRationale(e.target.value)}
                        aria-label="Decision rationale"
                        placeholder="Why we decided this"
                        className="min-w-0 flex-1 text-sm"
                      />
                      <Button
                        type="submit"
                        size="xs"
                        loading={savingDecision}
                        disabled={!decisionTitle.trim() || !decisionRationale.trim()}
                      >
                        Save
                      </Button>
                    </div>
                  </form>

                  {precedents.length === 0 ? (
                    <p className="text-ink-2">No saved team decisions yet.</p>
                  ) : (
                    <ul className="flex flex-col gap-1.5 border-t border-hairline pt-2">
                      {precedents.slice(0, 5).map((pr) => (
                        <li key={pr.id} className="rounded-md bg-surface px-2.5 py-1.5">
                          <div className="font-medium text-ink">{scrubUserText(pr.title)}</div>
                          <div className="text-ink-2">{scrubUserText(pr.rationale)}</div>
                        </li>
                      ))}
                    </ul>
                  )}
                </div>
              </div>
            </>
          )}
            </div>
            </ExpandableContent>
          </Expandable>
        </div>
      )}
      footer={(s) => (
        <div className="flex items-center justify-between gap-2">
          {auth?.auth_required && auth?.authenticated ? (
            <ConfirmMorph
              label="Sign out"
              icon={<LogOut className="size-3.5" strokeWidth={1.5} aria-hidden="true" />}
              prompt="End this session?"
              confirmLabel="Sign out"
              onConfirm={async () => {
                await logoutSession();
                await onSignedOut();
              }}
            />
          ) : (
            <span className="text-xs text-ink-3">Local session active</span>
          )}
          <s.Close />
        </div>
      )}
    />
  );
}
