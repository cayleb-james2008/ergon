import { useState } from "react";
import { Copy, Laptop, LogOut, Mic, Moon, Settings, Shield, SlidersHorizontal, Smartphone, Sun } from "lucide-react";
import { toast } from "sonner";
import { AnimatedBackground } from "@/components/ui/animated-background";
import { Button } from "@/components/ui/button";
import { FocusSheet, openThing } from "@/chrome/FocusSheet";
import { ConfirmMorph } from "@/chrome/ConfirmMorph";
import { PhasePill } from "@/parts";
import { logoutSession, type AuthMePayload, type Status } from "@/lib/api";
import type { AgentIdentity } from "@/lib/v050";
import { getVoiceStatus, uninstallVoiceModels, type VoiceStatusPayload } from "@/lib/voiceApi";
import type { ThemeSetting, UiMode } from "@/state/useErgonState";
import { cn } from "@/lib/utils";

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
}) {
  const [voiceStatus, setVoiceStatus] = useState<VoiceStatusPayload | null>(null);

  const loadVoiceStatus = () => {
    void getVoiceStatus().then((res) => {
      if (res.ok) setVoiceStatus(res.data);
    });
  };

  const themeOptions: Array<{ id: ThemeSetting; label: string; Icon: typeof Sun }> = [
    { id: "system", label: "System", Icon: Laptop },
    { id: "light", label: "Light", Icon: Sun },
    { id: "dark", label: "Dark", Icon: Moon },
  ];

  const modeOptions: Array<{ id: UiMode; label: string; desc: string }> = [
    { id: "simple", label: "Simple", desc: "Calm single-agent workspace" },
    { id: "advanced", label: "Advanced", desc: "Swarm board, split view & inspector" },
  ];

  return (
    <FocusSheet
      thing="settings"
      onOpen={loadVoiceStatus}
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
                Appearance, workspace mode, and connected device status.
              </s.Desc>
            </div>
            <s.Close />
          </div>

          <div className="flex flex-col gap-2 border-t border-hairline pt-4">
            <span className="text-xs font-medium text-ink-3">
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
                    variant="ghost"
                    size="sm"
                    onClick={() => setTheme(id)}
                    className={cn(
                      "flex-1 justify-center gap-1.5 border-0 bg-transparent hover:bg-transparent",
                      theme === id ? "text-ink" : "text-ink-2"
                    )}
                  >
                    <Icon className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                    <span>{label}</span>
                  </Button>
                ))}
              </AnimatedBackground>
            </div>
          </div>

          {serverMode !== "manager" && (
            <div className="flex flex-col gap-2 border-t border-hairline pt-4">
              <span className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-3">
                <SlidersHorizontal className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                Experience mode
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
                    >
                      <span className="text-sm font-medium">{opt.label}</span>
                      <span className="text-xs font-normal opacity-80">{opt.desc}</span>
                    </Button>
                  );
                })}
              </div>
            </div>
          )}

          <div className="flex flex-col gap-2.5 border-t border-hairline pt-4">
            <span className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-3">
              <Shield className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
              {serverMode === "manager" ? "Hub & admin session" : "Account & device"}
            </span>
            <div className="flex flex-col gap-2 rounded-lg bg-board p-3 text-sm">
              {serverMode !== "manager" && identity && (
                <div className="flex items-center justify-between gap-2 border-b border-hairline pb-2">
                  <div className="min-w-0">
                    <div className="font-medium text-ink">Companion: {identity.name}</div>
                    <div className="truncate text-xs text-ink-2">{identity.tagline}</div>
                  </div>
                  <Button
                    variant="outline"
                    size="xs"
                    onClick={() => openThing("identity")}
                  >
                    Customize
                  </Button>
                </div>
              )}
              <div className="flex items-center justify-between gap-2">
                <span className="text-ink-2">Signed in</span>
                <span className="font-medium text-ink">
                  {auth?.user?.display_name || auth?.user?.username || status?.person?.name || "Local workspace"}
                </span>
              </div>
              <div className="flex items-center justify-between gap-2">
                <span className="text-ink-2">Role</span>
                <PhasePill phase={serverMode === "manager" ? "Admin Hub" : auth?.user?.role || "Employee"} tone="info" />
              </div>
              <div className="flex items-center justify-between gap-2">
                <span className="text-ink-2">Model</span>
                <span className="font-mono text-xs text-ink">
                  {status?.model || (status?.model_configured ? "Configured" : "Pending setup")}
                </span>
              </div>
              <div className="flex items-center justify-between gap-2">
                <span className="text-ink-2">Engine version</span>
                <span className="font-mono text-xs text-ink-2">{status?.version || "0.50.0"}</span>
              </div>
              {serverMode !== "manager" && (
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
                    {voiceStatus?.installed && (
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
              {status?.network_urls && status.network_urls.length > 0 && (
                <div className="flex flex-col gap-1.5 border-t border-hairline pt-2">
                  <span className="inline-flex items-center gap-1.5 text-xs text-ink-3">
                    <Smartphone className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                    Open on phone / Wi-Fi
                  </span>
                  {status.network_urls.slice(0, 2).map((url) => (
                    <div key={url} className="flex items-center justify-between gap-2">
                      <span className="truncate font-mono text-xs text-ink">{url}</span>
                      <Button
                        variant="outline"
                        size="xs"
                        aria-label={`Copy ${url}`}
                        onClick={() => {
                          if (typeof navigator !== "undefined" && navigator.clipboard) {
                            void navigator.clipboard.writeText(url);
                            toast.success("Copied phone URL");
                          }
                        }}
                      >
                        <Copy className="size-3" strokeWidth={1.5} aria-hidden="true" />
                        Copy
                      </Button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>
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
