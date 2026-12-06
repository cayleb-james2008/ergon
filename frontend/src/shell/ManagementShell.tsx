import { useState, type ReactNode } from "react";
import {
  Command as CommandIcon,
  Copy,
  Download,
  GitBranch,
  Gauge,
  Inbox,
  Laptop,
  LayoutDashboard,
  KeyRound,
  Library,
  Lock,
  Mail,
  Menu,
  MessageSquare,
  PanelLeftClose,
  PanelLeftOpen,
  Plug,
  Plus,
  Search,
  ShieldCheck,
  Smartphone,
  TrendingUp,
} from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Kbd } from "@/components/ui/kbd";
import { FocusSheet, VaulSideDrawer } from "@/chrome/FocusSheet";
import { ErgonLogo } from "@/shell/ErgonLogo";
import { SettingsSheet } from "@/shell/SettingsSheet";
import { Count, Dot, PhasePill } from "@/parts";
import {
  mintInstallerBundle,
  listAuthUsers,
  type AuthMePayload,
  type AuthUserRecord,
  type InstallerBundlePayload,
  type Status,
} from "@/lib/api";
import type { ManagementSecurityPayload } from "@/lib/v050";
import type { ThemeSetting, UiMode } from "@/state/useErgonState";
import { cn } from "@/lib/utils";

export type ManagementSection =
  | "command"
  | "delegations"
  | "tickets"
  | "fleet"
  | "growth"
  | "readiness"
  | "desk"
  | "keys"
  | "connections"
  | "library"
  | "governance";

const NAV_ITEMS: Array<{
  id: ManagementSection;
  label: string;
  desc: string;
  Icon: typeof LayoutDashboard;
}> = [
  {
    id: "command",
    label: "Command Center",
    desc: "Delegate swarms & monitor company operations",
    Icon: LayoutDashboard,
  },
  {
    id: "delegations",
    label: "Agent Delegations",
    desc: "Supervise multi-agent swarms & steer workers",
    Icon: GitBranch,
  },
  {
    id: "tickets",
    label: "IT Triage",
    desc: "Escalated tickets & automated solver swarms",
    Icon: Inbox,
  },
  {
    id: "fleet",
    label: "Fleet & Nodes",
    desc: "Enrolled employee PCs & encrypted remote screen",
    Icon: Laptop,
  },
  {
    id: "growth",
    label: "Growth & Pulse",
    desc: "Economic leverage priorities, experiment loops & team pulse",
    Icon: TrendingUp,
  },
  {
    id: "readiness",
    label: "Readiness & Evals",
    desc: "6-dimension maturity scorecard, champions & blind model benchmarks",
    Icon: Gauge,
  },
  {
    id: "desk",
    label: "Office desk",
    desc: "Company mail routing and customer estimates",
    Icon: Mail,
  },
  {
    id: "keys",
    label: "AI Keys",
    desc: "Assign, test and replace each employee's model key",
    Icon: KeyRound,
  },
  {
    id: "connections",
    label: "Connections",
    desc: "Connect Microsoft 365, Google and other apps, and choose read-only or read and write",
    Icon: Plug,
  },
  {
    id: "library",
    label: "Library",
    desc: "Skills, helpers and tasks every agent shares: baseline, improved and learned",
    Icon: Library,
  },
  {
    id: "governance",
    label: "Governance & Audit",
    desc: "Hub key pinning, promotions & hash-chained ledger",
    Icon: ShieldCheck,
  },
];

export function EnrollEmployeeSheet({
  hubFingerprint,
  triggerLabel = "Enroll PC",
  triggerVariant = "outline",
}: {
  hubFingerprint?: string | null;
  triggerLabel?: string;
  triggerVariant?: "outline" | "default";
}) {
  const [bundle, setBundle] = useState<InstallerBundlePayload | null>(null);
  const [minting, setMinting] = useState(false);
  const [users, setUsers] = useState<AuthUserRecord[]>([]);
  const [owner, setOwner] = useState("");
  const [accountsError, setAccountsError] = useState("");
  const [loadingAccounts, setLoadingAccounts] = useState(true);

  const loadUsers = async () => {
    setLoadingAccounts(true);
    const res = await listAuthUsers();
    if (res.ok) { setUsers(res.data.users.filter((u) => !u.disabled)); setAccountsError(""); }
    else setAccountsError(res.error || "Could not load accounts.");
    setLoadingAccounts(false);
  };

  const mint = async () => {
    if (!owner) return;
    setMinting(true);
    const res = await mintInstallerBundle("workstation", undefined, owner === "__local__" ? undefined : owner);
    setMinting(false);
    if (res.ok) setBundle(res.data);
    else toast.error(res.error);
  };

  const copyText = (text: string, label: string) => {
    if (typeof navigator !== "undefined" && navigator.clipboard) {
      void navigator.clipboard.writeText(text);
      toast.success(`Copied ${label}`);
    }
  };

  const activeFingerprint = bundle?.hub_fingerprint || hubFingerprint || "Pending initialization";

  return (
    <FocusSheet
      thing="installer"
      onOpen={() => {
        setOwner("");
        setBundle(null);
        void loadUsers();
      }}
      trigger={
        <span
          className={cn(
            "inline-flex h-8 items-center gap-1.5 rounded-md px-2.5 text-xs font-medium transition-colors duration-(--dur-press) ease-(--ease-house)",
            triggerVariant === "default"
              ? "bg-ink text-canvas hover:opacity-90"
              : "border border-hairline bg-surface text-ink hover:bg-board"
          )}
        >
          <Plus className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
          <span>{triggerLabel}</span>
        </span>
      }
      body={(s) => (
        <div className="flex min-w-0 flex-col gap-4">
          <div className="flex items-start justify-between gap-3">
            <div className="min-w-0">
              <s.Title className="text-title font-medium text-ink">
                Enroll an employee workstation
              </s.Title>
              <s.Desc className="mt-0.5 text-sm text-ink-2">
                Single-use enrollment token for Employee Edition only. Management binaries are never distributed over LAN links.
              </s.Desc>
            </div>
            <s.Close />
          </div>

          <label className="flex flex-col gap-2 text-sm">
            Employee account
            <select disabled={minting || loadingAccounts || !!accountsError} value={owner} onChange={(e) => { setOwner(e.target.value); setBundle(null); }} className="rounded-md border border-hairline bg-surface px-3 py-2">
              <option value="">{loadingAccounts ? "Loading accounts…" : "Choose an account"}</option>
              {users.length === 0 && !accountsError && <option value="__local__">This local administrator</option>}
              {users.map((u) => <option key={u.id} value={u.person_id}>{u.display_name} ({u.username})</option>)}
            </select>
          </label>
          {accountsError && <p role="alert" className="text-sm">{accountsError}</p>}

          <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-hairline bg-board px-3 py-2">
            <div className="flex min-w-0 items-center gap-2">
              <Lock className="size-3.5 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
              <div className="min-w-0">
                <div className="text-xs font-medium text-ink">Pinned Hub Ed25519 Fingerprint</div>
                <div className="truncate font-mono text-xs text-ink-2">{activeFingerprint}</div>
              </div>
            </div>
            <Button variant="outline" size="xs" loading={minting} disabled={!owner} onClick={() => void mint()}>
              {bundle ? "Mint fresh token" : "Create pairing code"}
            </Button>
          </div>

          {bundle && (
            <div className="flex min-w-0 flex-col gap-3">
              {bundle.pairing_code && (
                <div className="flex flex-col gap-2 border-t border-hairline pt-3" data-testid="pairing-code">
                  <span className="text-sm font-medium text-ink">Pairing code: paste this into Ergon-Setup.exe</span>
                  <div className="flex min-w-0 items-center gap-2">
                    <Input
                      readOnly
                      aria-label="Pairing code"
                      value={bundle.pairing_code}
                      className="min-w-0 flex-1 font-mono text-xs"
                    />
                    <Button
                      variant="outline"
                      size="xs"
                      aria-label="Copy pairing code"
                      onClick={() => copyText(bundle.pairing_code ?? "", "pairing code")}
                    >
                      <Copy className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                    </Button>
                  </div>
                  <p className="text-xs text-ink-2">
                    On the employee's PC: run Ergon-Setup.exe, paste this one line, press Install. The code works once,
                    for one PC.
                  </p>
                </div>
              )}

              <div className="flex flex-col gap-2 border-t border-hairline pt-3">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="text-sm font-medium text-ink">Windows Employee Setup (.exe / .ps1)</span>
                  <div className="flex items-center gap-1.5">
                    {bundle.windows_setup_exe_ready && bundle.installers.windows_employee_exe_url && (
                      <a
                        href={bundle.installers.windows_employee_exe_url}
                        download="Ergon-Setup.exe"
                        className="inline-flex h-7 items-center gap-1.5 rounded-md bg-ink px-2.5 text-xs font-medium text-canvas hover:opacity-90"
                      >
                        <Download className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                        Download Ergon-Setup.exe
                      </a>
                    )}
                    <a
                      href={bundle.installers.windows_employee_url}
                      download="Ergon-Install-employee.ps1"
                      className="inline-flex h-7 items-center gap-1.5 rounded-md border border-hairline bg-board px-2.5 text-xs font-medium text-ink hover:bg-track"
                    >
                      <Download className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                      .ps1
                    </a>
                  </div>
                </div>
                <div className="flex min-w-0 items-center gap-2">
                  <Input
                    readOnly
                    aria-label="Employee Windows PowerShell command"
                    value={bundle.installers.windows_employee_cmd}
                    className="min-w-0 flex-1 font-mono text-xs"
                  />
                  <Button
                    variant="outline"
                    size="xs"
                    aria-label="Copy employee PowerShell command"
                    onClick={() =>
                      copyText(bundle.installers.windows_employee_cmd, "Employee PowerShell command")
                    }
                  >
                    <Copy className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                  </Button>
                </div>
              </div>

              <div className="flex flex-col gap-2 border-t border-hairline pt-3">
                <span className="text-sm font-medium text-ink">macOS / Linux Workstation</span>
                <div className="flex min-w-0 items-center gap-2">
                  <Input
                    readOnly
                    aria-label="Employee Unix command"
                    value={bundle.installers.unix_employee_cmd}
                    className="min-w-0 flex-1 font-mono text-xs"
                  />
                  <Button
                    variant="outline"
                    size="xs"
                    aria-label="Copy employee Unix command"
                    onClick={() =>
                      copyText(bundle.installers.unix_employee_cmd, "Employee Unix command")
                    }
                  >
                    <Copy className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                  </Button>
                </div>
              </div>

              {bundle.phone_urls.length > 0 && (
                <div className="flex flex-col gap-1.5 border-t border-hairline pt-3">
                  <span className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-2">
                    <Smartphone className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                    Employee mobile web companion (same Wi-Fi)
                  </span>
                  {bundle.phone_urls.map((u) => (
                    <div key={u} className="flex min-w-0 items-center gap-2">
                      <Input
                        readOnly
                        aria-label={`Network URL ${u}`}
                        value={u}
                        className="min-w-0 flex-1 font-mono text-xs"
                      />
                      <Button
                        variant="outline"
                        size="xs"
                        aria-label={`Copy ${u}`}
                        onClick={() => copyText(u, "phone URL")}
                      >
                        <Copy className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                      </Button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}
        </div>
      )}
    />
  );
}

export function ManagementShell({
  section,
  onSelectSection,
  counts,
  security,
  streamStatus,
  serverMode,
  theme,
  setTheme,
  uiMode,
  setUiMode,
  auth,
  status,
  onSignedOut,
  onOpenCommandMenu,
  onExitManagement,
  children,
}: {
  section: ManagementSection;
  onSelectSection: (s: ManagementSection) => void;
  counts: {
    swarms: number;
    tickets: number;
    onlineNodes: number;
    promotions: number;
  };
  security: ManagementSecurityPayload | null;
  streamStatus: "connected" | "reconnecting" | "offline";
  serverMode: "employee" | "manager";
  theme: ThemeSetting;
  setTheme: (t: ThemeSetting) => void;
  uiMode: UiMode;
  setUiMode: (m: UiMode) => void;
  auth: AuthMePayload | null;
  status: Status | null;
  onSignedOut: () => Promise<void>;
  onOpenCommandMenu: () => void;
  onExitManagement?: () => void;
  children: ReactNode;
}) {
  const [expanded, setExpanded] = useState(true);
  const [mobileOpen, setMobileOpen] = useState(false);

  const badgeCount = (id: ManagementSection): number | null => {
    if (id === "delegations") return counts.swarms;
    if (id === "tickets") return counts.tickets;
    if (id === "fleet") return counts.onlineNodes;
    if (id === "governance") return counts.promotions;
    return null;
  };

  const activeMeta = NAV_ITEMS.find((n) => n.id === section) ?? NAV_ITEMS[0];

  const renderRailBody = (collapsed: boolean, onCloseMobile?: () => void) => (
    <div className="flex h-full flex-col justify-between gap-3 bg-surface p-2.5">
      <div className="flex flex-col gap-3">
        <div
          className={cn(
            "flex items-center justify-between gap-2 px-1 py-1",
            collapsed && "justify-center px-0"
          )}
        >
          <ErgonLogo size="sm" markOnly={collapsed} />

          {!onCloseMobile && (
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label={collapsed ? "Expand operations sidebar" : "Collapse operations sidebar"}
              onClick={() => setExpanded((v) => !v)}
              className="hidden lg:inline-flex text-icon hover:text-ink"
            >
              {collapsed ? (
                <PanelLeftOpen className="size-4" strokeWidth={1.5} aria-hidden="true" />
              ) : (
                <PanelLeftClose className="size-4" strokeWidth={1.5} aria-hidden="true" />
              )}
            </Button>
          )}
        </div>

        <nav aria-label="Management operations" className="flex flex-col gap-1">
          {NAV_ITEMS.map(({ id, label, Icon }) => {
            const active = section === id;
            const n = badgeCount(id);
            return (
              <Button
                key={id}
                variant={active ? "secondary" : "ghost"}
                size="sm"
                aria-current={active ? "page" : undefined}
                onClick={() => {
                  onSelectSection(id);
                  onCloseMobile?.();
                }}
                className={cn(
                  "h-9 w-full justify-between px-2.5 text-sm font-medium transition-colors duration-(--dur-press) ease-(--ease-house)",
                  collapsed && "justify-center px-0",
                  active ? "bg-board text-ink" : "text-ink-2 hover:bg-board hover:text-ink"
                )}
              >
                <span className="flex min-w-0 items-center gap-2.5">
                  <Icon className="size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
                  {!collapsed && <span className="truncate">{label}</span>}
                </span>
                {!collapsed && n !== null && n > 0 && <Count n={n} />}
              </Button>
            );
          })}
        </nav>
      </div>

      <div className="flex flex-col gap-1.5 border-t border-hairline pt-2.5">
        {!collapsed && (
          <div className="flex items-center justify-between gap-2 rounded-lg bg-board px-2.5 py-2">
            <div className="flex min-w-0 items-center gap-1.5">
              <Lock className="size-3.5 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
              <span className="truncate font-mono text-xs text-ink-2">
                {security?.hub_fingerprint || "Ed25519 Hub"}
              </span>
            </div>
            <PhasePill
              phase={security?.mgmt_ip_boundary === "allowlist" ? "CIDR" : "Local"}
              tone="active"
            />
          </div>
        )}

        <SettingsSheet
          theme={theme}
          setTheme={setTheme}
          uiMode={uiMode}
          setUiMode={setUiMode}
          auth={auth}
          status={status}
          serverMode="manager"
          onSignedOut={onSignedOut}
          collapsed={collapsed}
        />

        {serverMode !== "manager" && onExitManagement && (
          <Button
            variant="ghost"
            size="sm"
            onClick={onExitManagement}
            className={cn(
              "h-9 w-full justify-start gap-2.5 px-2.5 text-sm font-medium text-ink-2 hover:bg-board hover:text-ink",
              collapsed && "justify-center px-0"
            )}
          >
            <MessageSquare className="size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
            {!collapsed && <span>Employee Workspace</span>}
          </Button>
        )}
      </div>
    </div>
  );

  return (
    <div className="flex h-dvh w-full max-w-full overflow-hidden bg-canvas text-ink">
      <aside
        aria-label="Management navigation rail"
        className={cn(
          "hidden shrink-0 border-r border-hairline bg-surface lg:flex lg:flex-col",
          expanded ? "w-60" : "w-16"
        )}
      >
        {renderRailBody(!expanded)}
      </aside>

      <VaulSideDrawer
        open={mobileOpen}
        onOpenChange={setMobileOpen}
        side="left"
        title="Operations navigation"
        description="Switch between Command Center, Agent Delegations, Tickets, Fleet, and Governance."
      >
        {renderRailBody(false, () => setMobileOpen(false))}
      </VaulSideDrawer>

      <div className="flex min-w-0 max-w-full flex-1 flex-col overflow-hidden">
        <header className="flex h-12 shrink-0 items-center justify-between gap-2 border-b border-hairline bg-surface px-3 sm:px-5">
          <div className="flex min-w-0 items-center gap-2.5">
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label="Open navigation menu"
              onClick={() => setMobileOpen(true)}
              className="lg:hidden text-icon"
            >
              <Menu className="size-4" strokeWidth={1.5} aria-hidden="true" />
            </Button>
            <h1 className="truncate text-sm font-semibold text-ink">{activeMeta.label}</h1>
            <span className="hidden truncate text-xs text-ink-2 md:inline">{activeMeta.desc}</span>
          </div>

          <div className="flex min-w-0 items-center gap-2">
            <span className="hidden sm:inline-flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-full bg-board px-2.5 py-1 text-xs font-medium text-ink-2">
              <Dot className={streamStatus === "connected" ? "bg-dot-green" : "bg-dot-amber"} />
              <span>{streamStatus === "connected" ? "Hub live" : streamStatus}</span>
            </span>

            <div className="hidden sm:block">
              <EnrollEmployeeSheet hubFingerprint={security?.hub_fingerprint} />
            </div>

            <Button
              variant="outline"
              size="xs"
              aria-label="Open command menu"
              onClick={onOpenCommandMenu}
              className="gap-1.5"
            >
              <Search className="size-3.5 text-icon sm:hidden" strokeWidth={1.5} aria-hidden="true" />
              <CommandIcon className="hidden size-3.5 text-icon sm:inline" strokeWidth={1.5} aria-hidden="true" />
              <Kbd className="hidden sm:inline-flex">⌘K</Kbd>
            </Button>
          </div>
        </header>

        <main className="flex min-h-0 min-w-0 max-w-full flex-1 overflow-hidden">
          {children}
        </main>
      </div>
    </div>
  );
}
