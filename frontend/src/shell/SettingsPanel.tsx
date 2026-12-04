// Unified Settings dialog ("Model, Workspace & Appearance") triggered from the Left Rail footer
// and strictly mounted OUTSIDE mobile Vaul Drawer.Content (z-50 over z-40):
// 1. Appearance (Light / Dark COSS SegmentedControl — moved out of main rail chrome per owner ruling)
// 2. Workspace Switcher (GET /api/people & POST /api/people/switch) + Field-Book Audit Bundle export
// 3. Live Model Settings (GET/POST /api/config + detected local gateways in native Rust mode;
//    Browser IndexedDB Engine / BYOK OpenAI-compatible in sessionStorage / Connect to Local Ergon in Web mode)
// 4. Version & Update check
import { useEffect, useState } from "react";
import { Coins, Cpu, Download, ExternalLink, FileCheck2, Layers, LifeBuoy, Monitor, Moon, Plus, ShieldAlert, SlidersHorizontal, Sun, Trash2, UserPlus, Users } from "lucide-react";
import { toast } from "sonner";
import { PanelModal, usePanelModalClose } from "@/shell/PanelModal";
import { SegmentedControl, SegmentedControlItem } from "@/components/ui/segmented-control";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Pill } from "@/components/kibo-ui/pill";
import { WorkspaceSwitcherList } from "@/shell/PersonSelect";
import { BackupsSection } from "@/shell/BackupsSection";
import { SecuritySection } from "@/shell/SecuritySection";
import { UsersAuthSection } from "@/shell/UsersAuthSection";
import { UpdateSettingsSection, type useUpdate } from "@/shell/Update";
import {
  call,
  clearPersonalModelConfig,
  downloadDiagnosticBundle,
  fetchHelpConfig,
  fetchPersonalModelConfig,
  isWebStandalone,
  saveHelpConfig,
  savePersonalModelConfig,
  type AuthMePayload,
  type DetectedGateway,
  type HelpConfigPayload,
  type ModelConfigPayload,
  type ModelPricingMap,
  type Person,
  type PersonalModelConfigPayload,
  type Status,
} from "@/lib/api";

const TRIGGER = "focus-ring flex w-full min-h-11 md:min-h-9 items-center justify-between gap-1.5 rounded-sm px-1.5 text-left text-sm text-ink hover:bg-board";

const NATIVE_PROVIDER_PRESETS: ReadonlyArray<{
  id: string;
  label: string;
  url: string;
  model: string;
}> = [
  {
    id: "opencode-go",
    label: "OpenCode Go (DeepSeek v4.1 Flash)",
    url: "https://opencode.ai/zen/go/v1",
    model: "deepseek-v4.1-flash",
  },
  {
    id: "anthropic",
    label: "Anthropic Claude",
    url: "https://api.anthropic.com/v1",
    model: "claude-haiku-5-5",
  },
  {
    id: "openai",
    label: "OpenAI",
    url: "https://api.openai.com/v1",
    model: "gpt-4.1-mini",
  },
  {
    id: "ollama",
    label: "Local Ollama",
    url: "http://127.0.0.1:11434/v1",
    model: "qwen2.5:3b",
  },
];

export type Theme = "system" | "light" | "dark";
export type Surface = "marble" | "glass";

type LnaRequestInit = RequestInit & {
  targetAddressSpace?: "loopback" | "local" | "public";
};

async function queryLnaPermissionSafe(
  permissionName: "local-network" | "loopback-network",
): Promise<PermissionState> {
  if (typeof navigator === "undefined" || !navigator.permissions?.query) {
    return "prompt";
  }
  try {
    const status = await navigator.permissions.query({
      name: permissionName as PermissionName,
    });
    return status.state;
  } catch {
    return "prompt";
  }
}

function SettingsBody({
  theme,
  onTheme,
  surface = "marble",
  onSurface,
  uiMode = "simple",
  onUiMode,
  status,
  auth,
  onSignOut,
  onRefreshAuth,
  people,
  activePerson,
  onRefreshPeople,
  onSwitchPerson,
  onAddPerson,
  onExportAuditBundle,
  onConfigSaved,
  onRestored,
  onOpenHelp,
  onHelpConfigSaved,
  onOpenManagement,
  u,
}: {
  theme: Theme;
  onTheme: (t: Theme) => void;
  surface?: Surface;
  onSurface?: (s: Surface) => void;
  uiMode?: "simple" | "advanced";
  onUiMode?: (m: "simple" | "advanced") => void;
  status: Status | null | "error";
  auth?: AuthMePayload | null;
  onSignOut?: () => Promise<void> | void;
  onRefreshAuth?: () => Promise<void> | void;
  people: Person[];
  activePerson: string;
  onRefreshPeople: () => void;
  onSwitchPerson: (id: string) => Promise<void>;
  onAddPerson: () => void;
  onExportAuditBundle: (format: "json" | "md") => Promise<void>;
  onConfigSaved: () => void;
  onRestored?: () => void;
  onOpenHelp?: () => void;
  onHelpConfigSaved?: (cfg: HelpConfigPayload) => void;
  onOpenManagement?: () => void;
  u: ReturnType<typeof useUpdate>;
}) {
  const { isOpen, setIsOpen } = usePanelModalClose();
  const webMode = isWebStandalone();
  const isAdminOrLegacy = !auth?.auth_required || Boolean(auth?.user?.is_admin);
  const isStrictAdmin =
    auth?.user?.role === "admin" || (auth as { role?: string } | null)?.role === "admin";
  const [cfg, setCfg] = useState<ModelConfigPayload | null>(null);
  const [baseUrl, setBaseUrl] = useState("");
  const [modelId, setModelId] = useState("");
  const [apiKey, setApiKey] = useState("");
  const [engineMode, setEngineMode] = useState<"browser" | "byok">("browser");
  const [localProbe, setLocalProbe] = useState<"idle" | "checking" | "found" | "missing" | "denied">("idle");
  const [saving, setSaving] = useState(false);
  const [switchingId, setSwitchingId] = useState<string | null>(null);
  const [exportingBundle, setExportingBundle] = useState<"json" | "md" | null>(null);
  const [err, setErr] = useState("");
  const [lockedRemote, setLockedRemote] = useState(false);
  const [personalCfg, setPersonalCfg] = useState<PersonalModelConfigPayload | null>(null);
  const [personalBaseUrl, setPersonalBaseUrl] = useState("https://opencode.ai/zen/go/v1");
  const [personalModelId, setPersonalModelId] = useState("deepseek-v4.1-flash");
  const [personalApiKey, setPersonalApiKey] = useState("");
  const [savingPersonal, setSavingPersonal] = useState(false);
  const [personalErr, setPersonalErr] = useState("");
  const [pricingRows, setPricingRows] = useState<{ model: string; input: string; output: string; cached: string }[]>([]);
  const [newPricingModel, setNewPricingModel] = useState("");
  const [savingPricing, setSavingPricing] = useState(false);
  const [pricingErr, setPricingErr] = useState("");
  const [adminName, setAdminName] = useState("");
  const [adminEmail, setAdminEmail] = useState("");
  const [adminPhone, setAdminPhone] = useState("");
  const [adminUrl, setAdminUrl] = useState("");
  const [adminNotes, setAdminNotes] = useState("");
  const [canEditAdmin, setCanEditAdmin] = useState(true);
  const [savingAdmin, setSavingAdmin] = useState(false);
  const [adminErr, setAdminErr] = useState("");
  const [downloadingDiag, setDownloadingDiag] = useState(false);

  useEffect(() => {
    if (!isOpen) return;
    setErr("");
    setPersonalErr("");
    setPricingErr("");
    setAdminErr("");
    setLockedRemote(false);
    onRefreshPeople();
    if (!webMode) {
      void fetchPersonalModelConfig().then((r) => {
        if (!r.ok) return;
        setPersonalCfg(r.data);
        setPersonalBaseUrl(r.data.personal_base_url || "https://opencode.ai/zen/go/v1");
        setPersonalModelId(r.data.personal_model_id || "deepseek-v4.1-flash");
        setPersonalApiKey("");
      });
    }
    fetchHelpConfig().then((r) => {
      if (!r.ok) return;
      setAdminName(r.data.admin_contact.name || "");
      setAdminEmail(r.data.admin_contact.email || "");
      setAdminPhone(r.data.admin_contact.phone || "");
      setAdminUrl(r.data.admin_contact.channel_url || "");
      setAdminNotes(r.data.admin_contact.notes || "");
      setCanEditAdmin(Boolean(r.data.can_edit_admin_contact));
    });
    if (!isAdminOrLegacy) {
      setLockedRemote(true);
      return;
    }
    call<ModelConfigPayload>("/api/config").then((r) => {
      if (!r.ok) {
        if (r.status === 403) setLockedRemote(true);
        else setErr(r.error || "Could not load model settings.");
        return;
      }
      setCfg(r.data);
      setBaseUrl(r.data.model_base_url || "");
      setModelId(r.data.model_id || "");
      setApiKey("");
      if (r.data.engine_mode === "byok") setEngineMode("byok");
      else setEngineMode("browser");
      const mp = r.data.model_pricing ?? {};
      const rows = Object.entries(mp).map(([model, entry]) => ({
        model,
        input: String(entry?.input_per_1m_usd ?? 0),
        output: String(entry?.output_per_1m_usd ?? 0),
        cached: String(entry?.cached_input_per_1m_usd ?? 0),
      }));
      setPricingRows(rows);
    });
  }, [isOpen, isAdminOrLegacy, onRefreshPeople]);

  const applyGateway = (gw: DetectedGateway) => {
    setBaseUrl(gw.base_url);
    setModelId(gw.model_id);
    setApiKey("");
    setErr("");
  };

  const saveModel = async (e: React.FormEvent, clearKey = false) => {
    e.preventDefault();
    setSaving(true);
    setErr("");
    const body = webMode
      ? {
          engine_mode: engineMode,
          model_base_url: baseUrl.trim(),
          model_id: modelId.trim(),
          api_key: apiKey.trim(),
          clear_api_key: clearKey,
        }
      : {
          model_base_url: baseUrl.trim(),
          model_id: modelId.trim(),
          api_key: apiKey.trim() || undefined,
          clear_api_key: clearKey,
        };
    const r = await call<ModelConfigPayload>("/api/config", { method: "POST", body });
    setSaving(false);
    if (!r.ok) {
      setErr(r.error || "Could not save model settings.");
      return;
    }
    setCfg((prev) => ({ ...(prev ?? r.data), ...r.data }));
    setApiKey("");
    toast.success("Model settings saved.");
    onConfigSaved();
  };

  const savePersonalSeat = async (e: React.FormEvent) => {
    e.preventDefault();
    setSavingPersonal(true);
    setPersonalErr("");
    const r = await savePersonalModelConfig({
      model_base_url: personalBaseUrl.trim() || "https://opencode.ai/zen/go/v1",
      model_id: personalModelId.trim() || "deepseek-v4.1-flash",
      ...(personalApiKey.trim() ? { api_key: personalApiKey.trim() } : {}),
    });
    setSavingPersonal(false);
    if (!r.ok) {
      setPersonalErr(r.error || "Could not save personal seat key.");
      return;
    }
    setPersonalCfg(r.data);
    setPersonalApiKey("");
    toast.success("Personal AI seat key saved securely.");
    onConfigSaved();
  };

  const clearPersonalSeat = async () => {
    setSavingPersonal(true);
    setPersonalErr("");
    const r = await clearPersonalModelConfig();
    setSavingPersonal(false);
    if (!r.ok) {
      setPersonalErr(r.error || "Could not reset to company default.");
      return;
    }
    setPersonalCfg(r.data);
    setPersonalApiKey("");
    toast.success("Switched back to company default model.");
    onConfigSaved();
  };

  const personalSeatBlock = !webMode ? (
    <form
      id="settings-personal-model"
      onSubmit={savePersonalSeat}
      className="flex flex-col gap-2.5 border-t border-hairline pt-3"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <p className="text-xs font-medium text-ink">Personal AI seat key (OpenCode Go / BYOK)</p>
          <p className="text-xs text-ink-2">
            Optional per-employee key encrypted in your private vault, suited for $20/mo OpenCode Go seats.
          </p>
        </div>
        <Pill variant="secondary" className="border border-hairline bg-surface px-2 py-0.5 text-xs text-ink">
          {personalCfg?.using_personal ? "Personal key active" : "Using company default"}
        </Pill>
      </div>
      <div className="flex flex-wrap items-center gap-1.5">
        <Button
          id="personal-opencode-preset"
          type="button"
          size="xs"
          variant="outline"
          className="max-md:min-h-11"
          onClick={() => {
            setPersonalBaseUrl("https://opencode.ai/zen/go/v1");
            setPersonalModelId("deepseek-v4.1-flash");
            setPersonalErr("");
          }}
        >
          OpenCode Go (DeepSeek v4.1 Flash)
        </Button>
      </div>
      <div className="grid gap-2 sm:grid-cols-2">
        <div className="flex flex-col gap-1">
          <label htmlFor="personal-base-url" className="text-xs font-medium text-ink">
            Endpoint URL
          </label>
          <Input
            id="personal-base-url"
            value={personalBaseUrl}
            onChange={(e) => setPersonalBaseUrl(e.target.value)}
            placeholder="https://opencode.ai/zen/go/v1"
            autoComplete="off"
          />
        </div>
        <div className="flex flex-col gap-1">
          <label htmlFor="personal-model-id" className="text-xs font-medium text-ink">
            Model ID
          </label>
          <Input
            id="personal-model-id"
            value={personalModelId}
            onChange={(e) => setPersonalModelId(e.target.value)}
            placeholder="deepseek-v4.1-flash"
            autoComplete="off"
          />
        </div>
      </div>
      <div className="flex flex-col gap-1">
        <label htmlFor="personal-api-key" className="text-xs font-medium text-ink">
          Your API key{personalCfg?.has_personal_key ? " · key saved in vault" : ""}
        </label>
        <Input
          id="personal-api-key"
          type="password"
          value={personalApiKey}
          onChange={(e) => setPersonalApiKey(e.target.value)}
          placeholder={
            personalCfg?.has_personal_key
              ? "Leave blank to keep saved personal key"
              : "Paste your OpenCode Go or provider key"
          }
          autoComplete="off"
        />
      </div>
      {personalErr && <p role="alert" className="text-xs text-destructive-foreground">{personalErr}</p>}
      <div className="flex flex-wrap items-center gap-2 pt-0.5">
        <Button id="save-personal-model-btn" type="submit" size="sm" variant="secondary" className="max-md:min-h-11" disabled={savingPersonal}>
          {savingPersonal ? "Saving…" : "Save personal key"}
        </Button>
        {personalCfg?.using_personal && (
          <Button
            id="clear-personal-model-btn"
            type="button"
            size="sm"
            variant="ghost"
            className="max-md:min-h-11"
            disabled={savingPersonal}
            onClick={() => void clearPersonalSeat()}
          >
            Use company default
          </Button>
        )}
      </div>
    </form>
  ) : null;

  const addPricingRow = () => {
    const id = newPricingModel.trim();
    if (!id) {
      setPricingErr("Enter a model ID before adding a pricing row.");
      return;
    }
    if (pricingRows.some((row) => row.model.toLowerCase() === id.toLowerCase())) {
      setPricingErr(`Pricing for "${id}" is already listed.`);
      return;
    }
    setPricingErr("");
    setPricingRows((prev) => [...prev, { model: id, input: "0.50", output: "1.50", cached: "0.25" }]);
    setNewPricingModel("");
  };

  const savePricing = async (e: React.FormEvent) => {
    e.preventDefault();
    setPricingErr("");
    const map: ModelPricingMap = {};
    for (const row of pricingRows) {
      const m = row.model.trim();
      if (!m) continue;
      const inp = Number(row.input);
      const outp = Number(row.output);
      const cached = Number(row.cached || "0");
      if (!Number.isFinite(inp) || inp < 0 || !Number.isFinite(outp) || outp < 0 || !Number.isFinite(cached) || cached < 0) {
        setPricingErr(`Rates for "${m}" must be non-negative numbers.`);
        return;
      }
      map[m] = {
        input_per_1m_usd: inp,
        output_per_1m_usd: outp,
        cached_input_per_1m_usd: cached,
      };
    }
    const payload: Record<string, ModelPricingMap[string] | null> = { ...map };
    for (const prevKey of Object.keys(cfg?.model_pricing ?? {})) {
      if (!(prevKey in payload)) {
        payload[prevKey] = null;
      }
    }
    setSavingPricing(true);
    const r = await call<ModelConfigPayload>("/api/config", {
      method: "POST",
      body: { model_pricing: payload },
    });
    setSavingPricing(false);
    if (!r.ok) {
      setPricingErr(r.error || "Could not save model pricing overrides.");
      return;
    }
    setCfg((prev) => (prev ? { ...prev, ...r.data, model_pricing: r.data.model_pricing ?? map } : r.data));
    toast.success("Model pricing overrides saved.");
    onConfigSaved();
  };

  useEffect(() => {
    if (!isOpen || !webMode) return;
    let cancelled = false;
    queryLnaPermissionSafe("loopback-network").then((state) => {
      if (!cancelled && state === "denied") {
        setLocalProbe("denied");
      }
    });
    return () => {
      cancelled = true;
    };
  }, [isOpen, webMode]);

  const probeLocalErgon = async () => {
    const perm = await queryLnaPermissionSafe("loopback-network");
    if (perm === "denied") {
      setLocalProbe("denied");
      return;
    }
    setLocalProbe("checking");
    for (const port of [8787, 8473]) {
      try {
        const init: LnaRequestInit = {
          mode: "no-cors",
          signal: AbortSignal.timeout(1200),
          targetAddressSpace: "loopback",
        };
        await fetch(`http://127.0.0.1:${port}/api/version`, init);
        setLocalProbe("found");
        window.open(`http://127.0.0.1:${port}/`, "_blank", "noopener");
        toast.success(`Connected: opened your local Ergon desk on 127.0.0.1:${port}.`);
        return;
      } catch {
        // Probe timed out or was blocked; continue to fallback port
      }
    }
    const postPerm = await queryLnaPermissionSafe("loopback-network");
    setLocalProbe(postPerm === "denied" ? "denied" : "missing");
  };

  const saveAdminContact = async (e: React.FormEvent) => {
    e.preventDefault();
    setAdminErr("");
    setSavingAdmin(true);
    const r = await saveHelpConfig({
      admin_contact: {
        name: adminName.trim(),
        email: adminEmail.trim(),
        phone: adminPhone.trim(),
        channel_url: adminUrl.trim(),
        notes: adminNotes.trim(),
      },
    });
    setSavingAdmin(false);
    if (!r.ok) {
      setAdminErr(r.error || "Could not save IT admin contact details.");
      return;
    }
    onHelpConfigSaved?.(r.data);
    toast.success("IT admin contact details saved.");
  };

  const handleDownloadDiagnostics = async () => {
    setDownloadingDiag(true);
    const res = await downloadDiagnosticBundle();
    setDownloadingDiag(false);
    if (!res.ok) {
      toast.error(res.error);
      return;
    }
    toast.success(`Downloaded ${res.filename} (secrets automatically removed).`);
  };

  const gateways = cfg?.detected_gateways ?? [];
  const activeModel = status && status !== "error" ? status.model : cfg?.model_id;

  return (
    <div id="settings-panel" className="flex flex-col gap-5 pt-1">
      {/* 0. Account, RBAC Team Accounts & Optional OIDC */}
      <UsersAuthSection
        auth={auth ?? null}
        onSignOut={onSignOut ?? (() => {})}
        onRefreshAuth={onRefreshAuth ?? (() => {})}
        onUsersChanged={onRefreshPeople}
      />

      {/* 0a. Admin-Only Ergon Management (Support Tickets & Remote Computers) */}
      {isStrictAdmin && onOpenManagement && (
        <section
          id="settings-management-section"
          aria-labelledby="settings-management-h"
          className="flex flex-wrap items-center justify-between gap-2 rounded-card border border-hairline bg-board/40 p-3.5"
        >
          <div className="min-w-0 flex-1">
            <h3 id="settings-management-h" className="text-sm font-medium text-ink">
              Ergon Management
            </h3>
            <p className="text-xs text-ink-2">
              Admin console for employee support tickets, Support Agent triage, and paired remote workstations.
            </p>
          </div>
          <Button
            id="settings-open-management-btn"
            type="button"
            size="sm"
            variant="outline"
            className="min-h-11 shrink-0 gap-1.5 md:min-h-9"
            onClick={() => {
              setIsOpen(false);
              setTimeout(onOpenManagement, 30);
            }}
          >
            <ShieldAlert className="size-3.5" strokeWidth={1.5} aria-hidden />
            <span>Ergon Management</span>
          </Button>
        </section>
      )}

      {/* 0b. Interface Mode (Simple default vs Advanced workbench) */}
      {onUiMode && (
        <section aria-labelledby="settings-interface-h" className="flex flex-col gap-2.5 rounded-card border border-hairline bg-board/40 p-3.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div>
              <h3 id="settings-interface-h" className="text-sm font-medium text-ink">Interface mode</h3>
              <p className="text-xs text-ink-2">
                Simple hides technical menus for everyday tasks; Advanced reveals workflows, connectors, schedules, and Work graph.
              </p>
            </div>
            <SegmentedControl aria-label="Interface mode">
              <SegmentedControlItem
                data-id="simple"
                aria-pressed={uiMode === "simple"}
                data-checked={uiMode === "simple" ? "" : undefined}
                className="min-h-11 gap-1.5 px-3 md:min-h-8"
                onClick={() => onUiMode("simple")}
              >
                Simple
              </SegmentedControlItem>
              <SegmentedControlItem
                data-id="advanced"
                aria-pressed={uiMode === "advanced"}
                data-checked={uiMode === "advanced" ? "" : undefined}
                className="min-h-11 gap-1.5 px-3 md:min-h-8"
                onClick={() => onUiMode("advanced")}
              >
                Advanced
              </SegmentedControlItem>
            </SegmentedControl>
          </div>
        </section>
      )}

      {/* 1. Appearance (System / Light / Dark SegmentedControl) */}
      <section aria-labelledby="settings-appearance-h" className="flex flex-col gap-2.5 rounded-card border border-hairline bg-board/40 p-3.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h3 id="settings-appearance-h" className="text-sm font-medium text-ink">Appearance</h3>
            <p className="text-xs text-ink-2">Follow system appearance or choose Light / Dark for this desk.</p>
          </div>
          <SegmentedControl aria-label="Appearance">
            <SegmentedControlItem
              data-id="system"
              aria-pressed={theme === "system"}
              data-checked={theme === "system" ? "" : undefined}
              className="min-h-11 gap-1.5 px-3 md:min-h-8"
              onClick={() => onTheme("system")}
            >
              <Monitor className="size-3.5" strokeWidth={1.5} aria-hidden />System
            </SegmentedControlItem>
            <SegmentedControlItem
              data-id="light"
              aria-pressed={theme === "light"}
              data-checked={theme === "light" ? "" : undefined}
              className="min-h-11 gap-1.5 px-3 md:min-h-8"
              onClick={() => onTheme("light")}
            >
              <Sun className="size-3.5" strokeWidth={1.5} aria-hidden />Light
            </SegmentedControlItem>
            <SegmentedControlItem
              data-id="dark"
              aria-pressed={theme === "dark"}
              data-checked={theme === "dark" ? "" : undefined}
              className="min-h-11 gap-1.5 px-3 md:min-h-8"
              onClick={() => onTheme("dark")}
            >
              <Moon className="size-3.5" strokeWidth={1.5} aria-hidden />Dark
            </SegmentedControlItem>
          </SegmentedControl>
        </div>

        {onSurface && (
          <>
            <div className="classical-rule my-1" aria-hidden />
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div>
                <h4 className="text-sm font-medium text-ink">Surface style</h4>
                <p className="text-xs text-ink-2">Choose warm marble surfaces or optical Liquid Glass panels and buttons.</p>
              </div>
              <SegmentedControl aria-label="Surface style">
                <SegmentedControlItem
                  data-id="marble"
                  aria-pressed={surface === "marble"}
                  data-checked={surface === "marble" ? "" : undefined}
                  className="min-h-11 gap-1.5 px-3 md:min-h-8"
                  onClick={() => onSurface("marble")}
                >
                  Marble
                </SegmentedControlItem>
                <SegmentedControlItem
                  data-id="glass"
                  aria-pressed={surface === "glass"}
                  data-checked={surface === "glass" ? "" : undefined}
                  className="min-h-11 gap-1.5 px-3 md:min-h-8"
                  onClick={() => onSurface("glass")}
                >
                  <Layers className="size-3.5" strokeWidth={1.5} aria-hidden />Liquid Glass
                </SegmentedControlItem>
              </SegmentedControl>
            </div>
          </>
        )}
      </section>

      {/* 2. Workspace Switcher */}
      <section
        id="settings-workspace-section"
        aria-labelledby="settings-workspace-h"
        className="flex flex-col gap-2.5 rounded-card border border-hairline bg-board/40 p-3.5"
      >
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Users className="size-4 text-icon" strokeWidth={1.5} aria-hidden />
            <h3 id="settings-workspace-h" className="text-sm font-medium text-ink">Workspace switcher</h3>
          </div>
          {isAdminOrLegacy && (
            <Button
              type="button"
              size="xs"
              variant="outline"
              className="max-md:min-h-11"
              onClick={() => {
                setIsOpen(false);
                setTimeout(onAddPerson, 30);
              }}
            >
              <UserPlus className="size-3.5" strokeWidth={1.5} aria-hidden />
              Add workspace
            </Button>
          )}
        </div>
        <WorkspaceSwitcherList
          people={people}
          active={activePerson}
          switchingId={switchingId}
          compact
          onSwitch={async (id) => {
            if (id === activePerson) return;
            setSwitchingId(id);
            await onSwitchPerson(id);
            setSwitchingId(null);
            toast.success("Switched active workspace.");
          }}
        />
      </section>

      {/* 3. Field-Book Audit Bundle */}
      <section
        id="settings-audit-section"
        aria-labelledby="settings-audit-h"
        className="flex flex-col gap-2.5 rounded-card border border-hairline bg-board/40 p-3.5"
      >
        <div className="flex items-center gap-2">
          <FileCheck2 className="size-4 text-icon" strokeWidth={1.5} aria-hidden />
          <h3 id="settings-audit-h" className="text-sm font-medium text-ink">Field-Book Audit Bundle</h3>
        </div>
        <p className="text-xs leading-5 text-ink-2">
          Export a tamper-evident audit package combining the verified SHA-256 receipt chain, every workspace file digest, routine execution history, and offline verification instructions.
        </p>
        <div className="flex flex-wrap items-center gap-2">
          <Button
            id="settings-export-audit-json"
            type="button"
            size="sm"
            variant="outline"
            className="max-md:min-h-11"
            disabled={exportingBundle !== null}
            onClick={async () => {
              setExportingBundle("json");
              await onExportAuditBundle("json");
              setExportingBundle(null);
            }}
          >
            <FileCheck2 className="size-3.5" strokeWidth={1.5} aria-hidden />
            {exportingBundle === "json" ? "Exporting…" : "Export Full Audit Bundle (.json)"}
          </Button>
          <Button
            id="settings-export-audit-md"
            type="button"
            size="sm"
            variant="outline"
            className="max-md:min-h-11"
            disabled={exportingBundle !== null}
            onClick={async () => {
              setExportingBundle("md");
              await onExportAuditBundle("md");
              setExportingBundle(null);
            }}
          >
            <FileCheck2 className="size-3.5" strokeWidth={1.5} aria-hidden />
            {exportingBundle === "md" ? "Exporting…" : "Audit Report (.md)"}
          </Button>
        </div>
      </section>

      {/* Backups & Recovery (native, admin only when auth enabled) */}
      {isAdminOrLegacy && <BackupsSection status={status} onRestored={onRestored} />}

      {/* Security tripwires (native v0.8.0+, admin only when auth enabled) */}
      {isAdminOrLegacy && <SecuritySection status={status} />}

      {/* 4. Model Provider & Runtime */}
      <section aria-labelledby="settings-model-h" className="flex flex-col gap-3 rounded-card border border-hairline bg-board/40 p-3.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Cpu className="size-4 text-icon" strokeWidth={1.5} aria-hidden />
            <h3 id="settings-model-h" className="text-sm font-medium text-ink">Model connection</h3>
          </div>
          {activeModel && (
            <Pill variant="secondary" className="border border-hairline bg-surface px-2 py-0.5 text-xs text-ink">
              <span className="mono">{activeModel}</span>
            </Pill>
          )}
        </div>

        {lockedRemote ? (
          <div className="flex flex-col gap-3">
            <p className="text-sm text-ink-2">
              {isAdminOrLegacy
                ? "Company-wide model settings can only be edited from this machine or after signing in as an admin."
                : "Company-wide defaults are managed by your admin. You can still connect your own personal AI seat key below."}
            </p>
            {personalSeatBlock}
          </div>
        ) : webMode ? (
          <div className="flex flex-col gap-3">
            <p className="text-xs leading-5 text-ink-2">
              Run real workspace tools directly in your browser (IndexedDB), attach your own OpenAI-compatible API key (stored in `sessionStorage` only), or open your local Rust binary.
            </p>
            <SegmentedControl aria-label="Web engine mode">
              <SegmentedControlItem
                data-id="browser"
                aria-pressed={engineMode === "browser"}
                data-checked={engineMode === "browser" ? "" : undefined}
                className="min-h-11 px-3 md:min-h-8"
                onClick={() => setEngineMode("browser")}
              >
                Browser Engine
              </SegmentedControlItem>
              <SegmentedControlItem
                data-id="byok"
                aria-pressed={engineMode === "byok"}
                data-checked={engineMode === "byok" ? "" : undefined}
                className="min-h-11 px-3 md:min-h-8"
                onClick={() => setEngineMode("byok")}
              >
                BYOK LLM
              </SegmentedControlItem>
            </SegmentedControl>
            <p className="text-xs text-ink-3">
              No API keys are bundled with this demo. Default mode runs 100% locally in your browser; any BYOK key stays in tab sessionStorage only.
            </p>

            {engineMode === "byok" ? (
              <form onSubmit={(e) => saveModel(e, false)} className="flex flex-col gap-2.5">
                <div className="flex flex-col gap-1.5">
                  <span className="text-xs font-medium text-ink-2">Public / local presets (bring your own key or run local)</span>
                  <div className="flex flex-wrap gap-1.5">
                    {[
                      { label: "OpenCode Go (DeepSeek v4.1 Flash)", url: "https://opencode.ai/zen/go/v1", model: "deepseek-v4.1-flash" },
                      { label: "OpenRouter Free (CORS)", url: "https://openrouter.ai/api/v1", model: "openrouter/free" },
                      { label: "Local Ollama", url: "http://127.0.0.1:11434/v1", model: "qwen2.5:3b" },
                      { label: "Local DSH Free Forwarder", url: "http://127.0.0.1:8789/v1", model: "deepseek-v4.1-flash-free" },
                    ].map((preset) => (
                      <Button
                        key={preset.label}
                        type="button"
                        size="xs"
                        variant="outline"
                        className="max-md:min-h-11"
                        onClick={() => {
                          setBaseUrl(preset.url);
                          setModelId(preset.model);
                          setApiKey("");
                          setErr("");
                        }}
                      >
                        {preset.label}
                      </Button>
                    ))}
                  </div>
                </div>
                <div className="flex flex-col gap-1">
                  <label htmlFor="cfg-base-url" className="text-xs font-medium text-ink">OpenAI-compatible base URL</label>
                  <Input
                    id="cfg-base-url"
                    value={baseUrl}
                    onChange={(e) => setBaseUrl(e.target.value)}
                    placeholder="https://api.openai.com/v1"
                    autoComplete="off"
                  />
                </div>
                <div className="flex flex-col gap-1">
                  <label htmlFor="cfg-model-id" className="text-xs font-medium text-ink">Model ID</label>
                  <Input
                    id="cfg-model-id"
                    value={modelId}
                    onChange={(e) => setModelId(e.target.value)}
                    placeholder="gpt-4o-mini or deepseek-chat"
                    autoComplete="off"
                  />
                </div>
                <div className="flex flex-col gap-1">
                  <label htmlFor="cfg-api-key" className="text-xs font-medium text-ink">
                    API key (session only{cfg?.has_api_key ? " · key saved in this tab" : ""})
                  </label>
                  <Input
                    id="cfg-api-key"
                    type="password"
                    value={apiKey}
                    onChange={(e) => setApiKey(e.target.value)}
                    placeholder={cfg?.has_api_key ? "Leave blank to keep tab key" : "sk-..."}
                    autoComplete="off"
                  />
                </div>
                {err && <p role="alert" className="text-xs text-destructive-foreground">{err}</p>}
                <div className="flex flex-wrap items-center gap-2 pt-1">
                  <Button type="submit" size="sm" className="max-md:min-h-11" disabled={saving}>
                    {saving ? "Saving…" : "Use BYOK LLM"}
                  </Button>
                  {cfg?.has_api_key && (
                    <Button type="button" size="sm" variant="outline" className="max-md:min-h-11" onClick={(e) => saveModel(e, true)}>
                      Clear key
                    </Button>
                  )}
                </div>
              </form>
            ) : (
              <form onSubmit={(e) => saveModel(e, true)} className="flex flex-col gap-2">
                <p className="text-xs text-ink-2">
                  All 12 deterministic workspace workflows (ledger reconciliation, meeting summaries, contract audits, inbox triage, dataset cleaning, document diffs, table extraction, and memory rules), scheduled routines, file version history, and SHA-256 audit bundles run locally over your IndexedDB workspace.
                </p>
                <div className="flex flex-wrap items-center gap-2">
                  <Button type="submit" size="sm" variant="outline" className="h-auto max-w-full whitespace-normal py-2 text-left max-md:min-h-11" disabled={saving}>
                    Active: Browser Workspace Engine
                  </Button>
                </div>
              </form>
            )}

            <div className="border-t border-hairline pt-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="text-xs font-medium text-ink">Running Ergon locally?</span>
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  className="h-auto max-w-full whitespace-normal py-2 text-left max-md:min-h-11"
                  disabled={localProbe === "checking"}
                  onClick={probeLocalErgon}
                >
                  <ExternalLink className="size-3.5 shrink-0" strokeWidth={1.5} aria-hidden />
                  <span>{localProbe === "checking" ? "Checking :8787…" : "Connect to Local Ergon (127.0.0.1:8787)"}</span>
                </Button>
              </div>
              {localProbe === "denied" && (
                <p role="alert" data-remediation="loopback-network" className="mt-1.5 text-xs text-destructive-foreground">
                  Loopback network access is blocked in your browser. Open your browser&apos;s site settings for this page (click the tune/lock icon in the address bar), set <strong>Loopback network</strong> to <strong>Allow</strong>, then click again.
                </p>
              )}
              {localProbe === "missing" && (
                <p className="mt-1.5 text-xs text-ink-2">
                  No local `ergon` binary responded on `127.0.0.1:8787`. Start `ergon` on your machine, then click again.
                </p>
              )}
            </div>
          </div>
        ) : (
          <div className="flex flex-col gap-3">
          <form onSubmit={(e) => saveModel(e, false)} className="flex flex-col gap-3">
            <div id="settings-model-presets" className="flex flex-col gap-1.5">
              <span className="text-xs font-medium text-ink-2">Provider presets</span>
              <div className="flex flex-wrap gap-1.5">
                {NATIVE_PROVIDER_PRESETS.map((preset) => (
                  <Button
                    key={preset.id}
                    type="button"
                    size="xs"
                    data-model-preset={preset.id}
                    variant={baseUrl === preset.url && modelId === preset.model ? "default" : "outline"}
                    className="max-md:min-h-11"
                    onClick={() => {
                      setBaseUrl(preset.url);
                      setModelId(preset.model);
                      setErr("");
                    }}
                  >
                    {preset.label}
                  </Button>
                ))}
              </div>
            </div>
            {gateways.length > 0 && (
              <div className="flex flex-col gap-1.5">
                <span className="text-xs font-medium text-ink-2">Detected local gateways (no key needed)</span>
                <div className="flex flex-wrap gap-1.5">
                  {gateways.map((gw) => (
                    <Button
                      key={gw.base_url}
                      type="button"
                      size="sm"
                      variant={baseUrl === gw.base_url ? "default" : "outline"}
                      className="max-md:min-h-11 text-xs"
                      onClick={() => applyGateway(gw)}
                    >
                      {gw.label}
                    </Button>
                  ))}
                </div>
              </div>
            )}

            <div className="flex flex-col gap-1">
              <label htmlFor="cfg-base-url" className="text-xs font-medium text-ink">Model base URL</label>
              <Input
                id="cfg-base-url"
                value={baseUrl}
                onChange={(e) => setBaseUrl(e.target.value)}
                placeholder="https://opencode.ai/zen/go/v1"
                autoComplete="off"
              />
            </div>

            <div className="flex flex-col gap-1">
              <label htmlFor="cfg-model-id" className="text-xs font-medium text-ink">Model ID</label>
              <Input
                id="cfg-model-id"
                value={modelId}
                onChange={(e) => setModelId(e.target.value)}
                placeholder="deepseek-v4.1-flash"
                autoComplete="off"
              />
            </div>

            <div className="flex flex-col gap-1">
              <label htmlFor="cfg-api-key" className="text-xs font-medium text-ink">
                API key (optional on localhost{cfg?.has_api_key ? " · key saved" : ""})
              </label>
              <Input
                id="cfg-api-key"
                type="password"
                value={apiKey}
                onChange={(e) => setApiKey(e.target.value)}
                placeholder={cfg?.has_api_key ? "Leave blank to keep saved key" : "Leave blank for local gateway"}
                autoComplete="off"
              />
            </div>

            {err && <p role="alert" className="text-xs text-destructive-foreground">{err}</p>}

            <div className="flex flex-wrap items-center gap-2 pt-0.5">
              <Button type="submit" size="sm" className="max-md:min-h-11" disabled={saving}>
                {saving ? "Saving…" : "Save model settings"}
              </Button>
              {cfg?.has_api_key && (
                <Button type="button" size="sm" variant="outline" className="max-md:min-h-11" disabled={saving} onClick={(e) => saveModel(e, true)}>
                  Clear saved key
                </Button>
              )}
            </div>
          </form>
          {personalSeatBlock}
          </div>
        )}
      </section>

      {/* 5. Model Pricing Overrides */}
      {!lockedRemote && (
        <section
          id="settings-pricing-section"
          aria-labelledby="settings-pricing-h"
          className="flex flex-col gap-3 rounded-card border border-hairline bg-board/40 p-3.5"
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <Coins className="size-4 text-icon" strokeWidth={1.5} aria-hidden />
              <h3 id="settings-pricing-h" className="text-sm font-medium text-ink">Model pricing overrides (USD per 1M tokens)</h3>
            </div>
          </div>
          <p className="text-xs leading-5 text-ink-2">
            Set input, output, and cached token rates per model ID for retainer burn and estimated billable value metering.
          </p>

          <form noValidate onSubmit={savePricing} className="flex flex-col gap-2.5">
            {pricingRows.length === 0 ? (
              <p className="rounded-sm border border-hairline bg-surface px-3 py-2 text-xs text-ink-2">
                No custom pricing overrides yet. Add a model ID below to customize rates.
              </p>
            ) : (
              <div className="flex flex-col gap-2">
                {pricingRows.map((row, idx) => (
                  <div
                    key={row.model}
                    data-pricing-model={row.model}
                    className="flex flex-col gap-2 rounded-sm border border-hairline bg-surface p-2.5"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="mono truncate text-xs font-medium text-ink">{row.model}</span>
                      <Button
                        type="button"
                        size="icon-xs"
                        variant="ghost"
                        aria-label={`Remove pricing for ${row.model}`}
                        className="max-md:min-h-11 max-md:min-w-11"
                        onClick={() => setPricingRows((prev) => prev.filter((_, i) => i !== idx))}
                      >
                        <Trash2 className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden />
                      </Button>
                    </div>
                    <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
                      <div className="flex flex-col gap-1">
                        <label htmlFor={`price-in-${idx}`} className="text-xs text-ink-2">Input / 1M</label>
                        <Input
                          id={`price-in-${idx}`}
                          aria-label={`${row.model} input per 1M USD`}
                          type="number"
                          min="0"
                          step="any"
                          value={row.input}
                          onChange={(e) => {
                            const val = e.target.value;
                            setPricingRows((prev) => prev.map((r, i) => (i === idx ? { ...r, input: val } : r)));
                          }}
                          className="mono max-md:min-h-11"
                        />
                      </div>
                      <div className="flex flex-col gap-1">
                        <label htmlFor={`price-out-${idx}`} className="text-xs text-ink-2">Output / 1M</label>
                        <Input
                          id={`price-out-${idx}`}
                          aria-label={`${row.model} output per 1M USD`}
                          type="number"
                          min="0"
                          step="any"
                          value={row.output}
                          onChange={(e) => {
                            const val = e.target.value;
                            setPricingRows((prev) => prev.map((r, i) => (i === idx ? { ...r, output: val } : r)));
                          }}
                          className="mono max-md:min-h-11"
                        />
                      </div>
                      <div className="flex flex-col gap-1">
                        <label htmlFor={`price-cached-${idx}`} className="text-xs text-ink-2">Cached / 1M</label>
                        <Input
                          id={`price-cached-${idx}`}
                          aria-label={`${row.model} cached per 1M USD`}
                          type="number"
                          min="0"
                          step="any"
                          value={row.cached}
                          onChange={(e) => {
                            const val = e.target.value;
                            setPricingRows((prev) => prev.map((r, i) => (i === idx ? { ...r, cached: val } : r)));
                          }}
                          className="mono max-md:min-h-11"
                        />
                      </div>
                    </div>
                  </div>
                ))}
              </div>
            )}

            <div className="flex flex-wrap items-center gap-2 pt-0.5">
              <Input
                id="settings-new-pricing-model"
                aria-label="New model ID for pricing override"
                value={newPricingModel}
                onChange={(e) => setNewPricingModel(e.target.value)}
                placeholder="Model ID (for example gpt-4o)"
                className="min-w-[180px] flex-1 max-md:min-h-11"
              />
              <Button
                id="settings-add-pricing-btn"
                type="button"
                size="sm"
                variant="outline"
                className="max-md:min-h-11 gap-1"
                onClick={addPricingRow}
              >
                <Plus className="size-3.5" strokeWidth={1.5} aria-hidden />
                Add model
              </Button>
            </div>

            {pricingErr && (
              <p id="settings-pricing-error" role="alert" className="text-xs text-destructive-foreground">
                {pricingErr}
              </p>
            )}

            <div className="flex flex-wrap items-center gap-2 pt-0.5">
              <Button id="settings-save-pricing-btn" type="submit" size="sm" variant="outline" className="max-md:min-h-11" disabled={savingPricing}>
                {savingPricing ? "Saving…" : "Save pricing overrides"}
              </Button>
            </div>
          </form>
        </section>
      )}

      {/* 5b. IT Support Contact & Diagnostics */}
      <section
        id="settings-help-section"
        aria-labelledby="settings-help-h"
        className="flex flex-col gap-3 rounded-card border border-hairline bg-board/40 p-3.5"
      >
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <LifeBuoy className="size-4 text-icon" strokeWidth={1.5} aria-hidden />
            <h3 id="settings-help-h" className="text-sm font-medium text-ink">IT Support Contact &amp; Diagnostics</h3>
          </div>
          {onOpenHelp && (
            <Button
              id="settings-open-help-btn"
              type="button"
              size="xs"
              variant="outline"
              className="max-md:min-h-11"
              onClick={() => {
                setIsOpen(false);
                setTimeout(onOpenHelp, 30);
              }}
            >
              Open Help &amp; Troubleshooting
            </Button>
          )}
        </div>
        <p className="text-xs leading-5 text-ink-2">
          Configure who employees should contact when they need help, or download a redacted IT diagnostic ZIP bundle (logs, crash reports, security events, and system info).
        </p>

        {canEditAdmin ? (
          <form onSubmit={saveAdminContact} className="flex flex-col gap-2.5">
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <div className="flex flex-col gap-1">
                <label htmlFor="admin-contact-name" className="text-xs font-medium text-ink">Admin / Helpdesk name</label>
                <Input
                  id="admin-contact-name"
                  value={adminName}
                  onChange={(e) => setAdminName(e.target.value)}
                  placeholder="IT Support Desk"
                  autoComplete="off"
                />
              </div>
              <div className="flex flex-col gap-1">
                <label htmlFor="admin-contact-email" className="text-xs font-medium text-ink">Support email</label>
                <Input
                  id="admin-contact-email"
                  type="email"
                  value={adminEmail}
                  onChange={(e) => setAdminEmail(e.target.value)}
                  placeholder="it-help@company.example"
                  autoComplete="off"
                />
              </div>
              <div className="flex flex-col gap-1">
                <label htmlFor="admin-contact-phone" className="text-xs font-medium text-ink">Phone (optional)</label>
                <Input
                  id="admin-contact-phone"
                  value={adminPhone}
                  onChange={(e) => setAdminPhone(e.target.value)}
                  placeholder="+1 (555) 010-2000"
                  autoComplete="off"
                />
              </div>
              <div className="flex flex-col gap-1">
                <label htmlFor="admin-contact-url" className="text-xs font-medium text-ink">Slack / Ticket portal URL</label>
                <Input
                  id="admin-contact-url"
                  value={adminUrl}
                  onChange={(e) => setAdminUrl(e.target.value)}
                  placeholder="https://helpdesk.company.example"
                  autoComplete="off"
                />
              </div>
            </div>
            <div className="flex flex-col gap-1">
              <label htmlFor="admin-contact-notes" className="text-xs font-medium text-ink">Support hours / notes (optional)</label>
              <Input
                id="admin-contact-notes"
                value={adminNotes}
                onChange={(e) => setAdminNotes(e.target.value)}
                placeholder="Mon-Fri 8am-6pm; attach the IT Diagnostic Bundle when reporting an error."
                autoComplete="off"
              />
            </div>
            {adminErr && (
              <p id="settings-admin-error" role="alert" className="text-xs text-destructive-foreground">
                {adminErr}
              </p>
            )}
            <div className="flex flex-wrap items-center gap-2 pt-0.5">
              <Button id="settings-save-admin-btn" type="submit" size="sm" variant="outline" className="max-md:min-h-11" disabled={savingAdmin}>
                {savingAdmin ? "Saving…" : "Save IT contact"}
              </Button>
              <Button
                id="settings-download-diagnostics-btn"
                type="button"
                size="sm"
                className="max-md:min-h-11 gap-1.5"
                disabled={downloadingDiag}
                onClick={() => void handleDownloadDiagnostics()}
              >
                <Download className="size-3.5" strokeWidth={1.5} aria-hidden />
                {downloadingDiag ? "Preparing ZIP…" : "Download IT Diagnostic Bundle"}
              </Button>
            </div>
          </form>
        ) : (
          <div className="flex flex-wrap items-center justify-between gap-2">
            <p className="text-xs text-ink-2">
              Admin contact details can only be edited from the host machine.
            </p>
            <Button
              id="settings-download-diagnostics-btn"
              type="button"
              size="sm"
              className="max-md:min-h-11 gap-1.5"
              disabled={downloadingDiag}
              onClick={() => void handleDownloadDiagnostics()}
            >
              <Download className="size-3.5" strokeWidth={1.5} aria-hidden />
              {downloadingDiag ? "Preparing ZIP…" : "Download IT Diagnostic Bundle"}
            </Button>
          </div>
        )}
      </section>

      {/* 6. Version & Updates */}
      <UpdateSettingsSection u={u} />
    </div>
  );
}

export function SettingsPanel({
  theme,
  onTheme,
  surface = "marble",
  onSurface,
  uiMode = "simple",
  onUiMode,
  status,
  auth,
  onSignOut,
  onRefreshAuth,
  people,
  activePerson,
  onRefreshPeople,
  onSwitchPerson,
  onAddPerson,
  onExportAuditBundle,
  onConfigSaved,
  onRestored,
  onOpenHelp,
  onHelpConfigSaved,
  onOpenManagement,
  u,
  open,
  onOpenChange,
  hideTrigger,
}: {
  theme: Theme;
  onTheme: (t: Theme) => void;
  surface?: Surface;
  onSurface?: (s: Surface) => void;
  uiMode?: "simple" | "advanced";
  onUiMode?: (m: "simple" | "advanced") => void;
  status: Status | null | "error";
  auth?: AuthMePayload | null;
  onSignOut?: () => Promise<void> | void;
  onRefreshAuth?: () => Promise<void> | void;
  people: Person[];
  activePerson: string;
  onRefreshPeople: () => void;
  onSwitchPerson: (id: string) => Promise<void>;
  onAddPerson: () => void;
  onExportAuditBundle: (format: "json" | "md") => Promise<void>;
  onConfigSaved: () => void;
  onRestored?: () => void;
  onOpenHelp?: () => void;
  onHelpConfigSaved?: (cfg: HelpConfigPayload) => void;
  onOpenManagement?: () => void;
  u: ReturnType<typeof useUpdate>;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  hideTrigger?: boolean;
}) {
  return (
    <PanelModal
      open={open}
      onOpenChange={onOpenChange}
      title="Settings"
      description="Account & roles, appearance, workspaces, backups, model configuration, security, IT support contact, diagnostics, and audit bundle export."
      className="max-w-xl"
      trigger={
        !hideTrigger ? (
          <button type="button" data-thing="settings-btn" className={TRIGGER} style={{ borderRadius: 7 }}>
            <span className="flex min-w-0 items-center gap-1.5">
              <SlidersHorizontal className="size-3.5 shrink-0 text-icon" strokeWidth={1.5} aria-hidden />
              <span className="leading-tight">Settings</span>
            </span>
          </button>
        ) : undefined
      }
    >
      <SettingsBody
        theme={theme}
        onTheme={onTheme}
        surface={surface}
        onSurface={onSurface}
        uiMode={uiMode}
        onUiMode={onUiMode}
        status={status}
        auth={auth}
        onSignOut={onSignOut}
        onRefreshAuth={onRefreshAuth}
        people={people}
        activePerson={activePerson}
        onRefreshPeople={onRefreshPeople}
        onSwitchPerson={onSwitchPerson}
        onAddPerson={onAddPerson}
        onExportAuditBundle={onExportAuditBundle}
        onConfigSaved={onConfigSaved}
        onRestored={onRestored}
        onOpenHelp={onOpenHelp}
        onHelpConfigSaved={onHelpConfigSaved}
        onOpenManagement={onOpenManagement}
        u={u}
      />
    </PanelModal>
  );
}
