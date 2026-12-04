// Persistent Employee Help, Plain-Language Troubleshooting, Contact Your Admin card,
// and One-Click IT Diagnostic Bundle download modal.
import { useCallback, useEffect, useState } from "react";
import {
  AlertCircle,
  BookOpen,
  CheckCircle2,
  Download,
  ExternalLink,
  HelpCircle,
  LifeBuoy,
  Mail,
  MessageSquarePlus,
  PenLine,
  Phone,
  RefreshCw,
  Send,
  ShieldAlert,
  SlidersHorizontal,
} from "lucide-react";
import { toast } from "sonner";
import { PanelModal } from "@/shell/PanelModal";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import {
  createSupportTicket,
  downloadDiagnosticBundle,
  fetchDiagnosticsSummary,
  fetchSupportTickets,
  type DiagnosticsSummary,
  type HelpConfigPayload,
  type SupportTicket,
} from "@/lib/api";
import { cn } from "@/lib/utils";
import { relTime } from "@/lib/words";

function formatTicketStatus(raw: string): { label: string; cls: string } {
  const s = String(raw || "open").toLowerCase();
  if (s === "fixed" || s === "resolved" || s === "closed") {
    return { label: "Fixed", cls: "bg-status-running-bg text-status-running-fg" };
  }
  if (s === "being_fixed" || s === "in_progress" || s === "investigating" || s === "assigned") {
    return { label: "Being Fixed", cls: "bg-status-waiting-bg text-status-waiting-fg" };
  }
  return { label: "Open", cls: "bg-board text-ink" };
}

function formatUptime(secs: number): string {
  if (secs < 60) return `${secs}s`;
  if (secs < 3600) return `${Math.floor(secs / 60)}m ${secs % 60}s`;
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  return `${h}h ${m}m`;
}

type GuideItem = {
  id: string;
  question: string;
  answer: string;
  steps: string[];
};

const TROUBLESHOOTING_GUIDES: GuideItem[] = [
  {
    id: "model-disconnected",
    question: "Why does Ergon say \"Setup needed\" or \"not connected to a model\"?",
    answer:
      "Live chat needs an AI model connection configured by you or your IT administrator. Built-in workflows and file tools still work offline.",
    steps: [
      "Open Settings to pick a detected local model or verify the hosted model connection.",
      "If your company manages the model key on a shared server, reach out to your admin below.",
      "Attach a diagnostic bundle so IT can see whether the connection timed out or lacked credentials.",
    ],
  },
  {
    id: "blocked-file-or-site",
    question: "Why was a file or website blocked?",
    answer:
      "Ergon protects your computer and company data by keeping file edits inside your workspace and blocking untrusted web addresses.",
    steps: [
      "To work on a file from your computer, drag it onto Ergon or use Attach files so a copy is placed in your workspace.",
      "If a legitimate vendor or internal website was blocked, ask your IT admin to add that domain to the allowed hosts list in Settings -> Security.",
    ],
  },
  {
    id: "approval-waiting",
    question: "Why is a task paused and waiting for approval?",
    answer:
      "Ergon always asks a human before deleting workspace files, sending outbound emails or webhooks, or running external connector actions.",
    steps: [
      "Open the Today tab (or scroll to the card in your active chat) to inspect what the agent wants to do.",
      "Choose Approve to continue or Hold to cancel safely without making the change.",
    ],
  },
  {
    id: "interrupted-run",
    question: "What if a task fails, stalls, or stops unexpectedly?",
    answer:
      "Ergon automatically retries temporary outages and restores unsent drafts. Any unexpected crash is recorded safely for IT.",
    steps: [
      "Wait a moment and retry the request — transient model errors recover automatically.",
      "If the issue repeats, click Download IT Diagnostic Bundle below and send the ZIP file to your admin.",
    ],
  },
];

export function HelpPanel({
  open,
  onOpenChange,
  helpConfig,
  onRefreshHelpConfig,
  onOpenSettings,
  onReplayOnboarding,
  onOpenToday,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  helpConfig: HelpConfigPayload | null;
  onRefreshHelpConfig: () => Promise<void>;
  onOpenSettings: () => void;
  onReplayOnboarding: () => void;
  onOpenToday: () => void;
}) {
  const [summary, setSummary] = useState<DiagnosticsSummary | null>(null);
  const [downloading, setDownloading] = useState(false);
  const [lastDownload, setLastDownload] = useState<{ filename: string; sha256: string; bytes: number } | null>(null);
  const [downloadErr, setDownloadErr] = useState("");
  const [ticketSummary, setTicketSummary] = useState("");
  const [ticketDetails, setTicketDetails] = useState("");
  const [includeScreenHealth, setIncludeScreenHealth] = useState(true);
  const [submittingTicket, setSubmittingTicket] = useState(false);
  const [ticketErr, setTicketErr] = useState("");
  const [tickets, setTickets] = useState<SupportTicket[]>([]);
  const [loadingTickets, setLoadingTickets] = useState(false);

  const loadTickets = useCallback(async () => {
    setLoadingTickets(true);
    const r = await fetchSupportTickets();
    setLoadingTickets(false);
    if (r.ok) setTickets(r.data.tickets);
  }, []);

  useEffect(() => {
    if (!open) return;
    setDownloadErr("");
    setTicketErr("");
    void onRefreshHelpConfig();
    void loadTickets();
    fetchDiagnosticsSummary().then((r) => {
      if (r.ok) setSummary(r.data);
    });
  }, [open, onRefreshHelpConfig, loadTickets]);

  const handleDraftTicketDetails = () => {
    const base = ticketSummary.trim() || "Something is stuck and I need a hand.";
    const healthLine = summary
      ? `App v${summary.app_version} (${summary.os}), running ${formatUptime(summary.uptime_secs)}, ${summary.model_configured ? "AI connection ready" : "AI connection needs setup"}.`
      : "Automatic workspace health check attached.";
    setTicketSummary(base);
    setTicketDetails((prev) =>
      prev.trim()
        ? prev
        : `What happened: ${base}\n\nWhat was checked: ${healthLine}`
    );
    toast.success("Teammate drafted the details for you.");
  };

  const handleSubmitTicket = async (e: React.FormEvent) => {
    e.preventDefault();
    const clean = ticketSummary.trim();
    if (!clean) {
      setTicketErr("Tell us briefly what's stuck before sending.");
      return;
    }
    setTicketErr("");
    setSubmittingTicket(true);
    const res = await createSupportTicket({
      summary: clean,
      details: ticketDetails.trim() || undefined,
      include_diagnostics: includeScreenHealth,
      include_screen: includeScreenHealth,
    });
    setSubmittingTicket(false);
    if (!res.ok) {
      setTicketErr(res.error || "Could not send your help ticket right now.");
      return;
    }
    setTicketSummary("");
    setTicketDetails("");
    toast.success("Help ticket sent! Your support team can see it now.");
    if (res.data?.ticket) {
      setTickets((prev) => [res.data.ticket, ...prev.filter((t) => t.id !== res.data.ticket.id)]);
    } else {
      void loadTickets();
    }
  };

  const handleDownloadDiagnostics = async () => {
    setDownloading(true);
    setDownloadErr("");
    const res = await downloadDiagnosticBundle();
    setDownloading(false);
    if (!res.ok) {
      setDownloadErr(res.error);
      toast.error(res.error);
      return;
    }
    setLastDownload({ filename: res.filename, sha256: res.sha256, bytes: res.bytes });
    toast.success(`Downloaded ${res.filename} (secrets automatically removed).`);
    fetchDiagnosticsSummary().then((r) => {
      if (r.ok) setSummary(r.data);
    });
  };

  const contact = helpConfig?.admin_contact;
  const canEdit = Boolean(helpConfig?.can_edit_admin_contact);

  return (
    <PanelModal
      open={open}
      onOpenChange={onOpenChange}
      title="Help & IT Support"
      description="Plain-language troubleshooting, your IT administrator contact, and one-click diagnostic logs."
      panelId="help-panel"
      className="max-w-2xl"
    >
      <div className="flex flex-col gap-4 pt-1">
        {/* 0. Send a Help Ticket (1-click support) */}
        <section
          id="help-ticket-section"
          aria-labelledby="help-ticket-h"
          className="flex flex-col gap-3 rounded-card border border-hairline bg-board/40 p-3.5"
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <MessageSquarePlus className="size-4 text-blue" strokeWidth={1.5} aria-hidden />
              <h3 id="help-ticket-h" className="text-sm font-medium text-ink">
                Send a Help Ticket
              </h3>
            </div>
            <Button
              id="help-ticket-draft-btn"
              type="button"
              size="xs"
              variant="outline"
              className="min-h-9 gap-1.5 max-md:min-h-11"
              onClick={handleDraftTicketDetails}
            >
              <PenLine className="size-3.5 text-blue" strokeWidth={1.5} aria-hidden />
              <span>Let my teammate write the details</span>
            </Button>
          </div>

          <form id="help-ticket-form" onSubmit={(e) => void handleSubmitTicket(e)} className="flex flex-col gap-2.5">
            <div className="flex flex-col gap-1">
              <label htmlFor="help-ticket-summary" className="text-xs font-medium text-ink">
                What&rsquo;s stuck?
              </label>
              <Textarea
                id="help-ticket-summary"
                rows={2}
                value={ticketSummary}
                onChange={(e) => {
                  setTicketSummary(e.target.value);
                  if (ticketErr) setTicketErr("");
                }}
                placeholder="Example: My spreadsheet won't open, or my printer stopped working…"
                className="bg-surface text-sm text-ink"
              />
            </div>

            {ticketDetails && (
              <div className="flex flex-col gap-1">
                <label htmlFor="help-ticket-details" className="text-xs font-medium text-ink-2">
                  Extra details for support
                </label>
                <Textarea
                  id="help-ticket-details"
                  rows={3}
                  value={ticketDetails}
                  onChange={(e) => setTicketDetails(e.target.value)}
                  className="bg-surface text-xs text-ink"
                />
              </div>
            )}

            <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5">
              <label
                htmlFor="help-ticket-include-diag"
                className="flex min-h-11 cursor-pointer items-center gap-2 text-xs text-ink"
              >
                <input
                  id="help-ticket-include-diag"
                  type="checkbox"
                  checked={includeScreenHealth}
                  onChange={(e) => setIncludeScreenHealth(e.target.checked)}
                  className="size-4 accent-blue"
                />
                <span>Include my screen &amp; health check</span>
              </label>

              <Button
                id="help-ticket-submit-btn"
                type="submit"
                size="sm"
                disabled={submittingTicket}
                className="min-h-11 gap-1.5 px-4"
              >
                <Send className="size-3.5" strokeWidth={1.5} aria-hidden />
                <span>{submittingTicket ? "Sending…" : "Send Help Ticket"}</span>
              </Button>
            </div>

            {ticketErr && (
              <p role="alert" className="text-xs text-destructive-foreground">
                {ticketErr}
              </p>
            )}
          </form>

          {/* Live Ticket Status List */}
          <div id="help-tickets-list" className="flex flex-col gap-2 border-t border-hairline pt-2.5">
            <div className="flex items-center justify-between gap-2">
              <span className="text-xs font-medium text-ink-2">
                Your help requests ({tickets.length})
              </span>
              <Button
                type="button"
                size="xs"
                variant="ghost"
                disabled={loadingTickets}
                className="max-md:min-h-11 gap-1 text-ink-2"
                onClick={() => void loadTickets()}
              >
                <RefreshCw className={cn("size-3", loadingTickets && "motion-safe:animate-spin")} strokeWidth={1.5} aria-hidden />
                <span>Refresh</span>
              </Button>
            </div>
            {tickets.length === 0 ? (
              <p className="text-xs text-ink-2">No help tickets sent yet.</p>
            ) : (
              <ul className="flex flex-col gap-2">
                {tickets.slice(0, 6).map((t) => {
                  const badge = formatTicketStatus(t.status);
                  const resolutionNote = t.resolution_note || t.resolution || t.agent_summary;
                  return (
                    <li
                      key={t.id}
                      data-support-ticket={t.id}
                      className="flex flex-col gap-1 rounded-sm border border-hairline bg-surface p-2.5 text-xs"
                    >
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <span className="min-w-0 flex-1 font-medium text-ink [overflow-wrap:anywhere]">
                          {t.title || t.summary || "Support request"}
                        </span>
                        <span className={cn("shrink-0 rounded-chip px-2 py-0.5 text-xs font-medium", badge.cls)}>
                          {badge.label}
                        </span>
                      </div>
                      {t.created_ms ? (
                        <span className="mono text-xs text-ink-3">{relTime(t.created_ms)}</span>
                      ) : null}
                      {resolutionNote && (
                        <p className="mt-1 rounded-sm border border-hairline bg-board/50 px-2.5 py-1.5 text-xs leading-5 text-ink">
                          <span className="font-medium">Update: </span>
                          {resolutionNote}
                        </p>
                      )}
                    </li>
                  );
                })}
              </ul>
            )}
          </div>
        </section>

        {/* 1. Contact your admin */}
        <section
          id="help-admin-contact-card"
          aria-labelledby="help-admin-contact-h"
          className="flex flex-col gap-2.5 rounded-card border border-hairline bg-board/40 p-3.5"
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <LifeBuoy className="size-4 text-icon" strokeWidth={1.5} aria-hidden />
              <h3 id="help-admin-contact-h" className="text-sm font-medium text-ink">
                Contact your admin
              </h3>
            </div>
            {canEdit && (
              <Button
                id="help-edit-contact-btn"
                type="button"
                size="xs"
                variant="outline"
                className="max-md:min-h-11 gap-1.5"
                onClick={() => {
                  onOpenChange(false);
                  setTimeout(onOpenSettings, 30);
                }}
              >
                <SlidersHorizontal className="size-3.5" strokeWidth={1.5} aria-hidden />
                {contact?.configured ? "Edit in Settings" : "Set up in Settings"}
              </Button>
            )}
          </div>

          {contact?.configured ? (
            <div className="flex flex-col gap-2 text-sm text-ink">
              {contact.name && <p className="font-medium text-ink">{contact.name}</p>}
              <div className="flex flex-wrap items-center gap-x-4 gap-y-2 text-xs text-ink-2">
                {contact.email && (
                  <a
                    href={`mailto:${contact.email}`}
                    className="focus-ring inline-flex min-h-8 items-center gap-1.5 rounded-sm text-blue hover:underline"
                  >
                    <Mail className="size-3.5 shrink-0" strokeWidth={1.5} aria-hidden />
                    <span>{contact.email}</span>
                  </a>
                )}
                {contact.phone && (
                  <a
                    href={`tel:${contact.phone}`}
                    className="focus-ring inline-flex min-h-8 items-center gap-1.5 rounded-sm text-blue hover:underline"
                  >
                    <Phone className="size-3.5 shrink-0" strokeWidth={1.5} aria-hidden />
                    <span className="mono">{contact.phone}</span>
                  </a>
                )}
                {contact.channel_url && (
                  <a
                    href={contact.channel_url}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="focus-ring inline-flex min-h-8 items-center gap-1.5 rounded-sm text-blue hover:underline"
                  >
                    <ExternalLink className="size-3.5 shrink-0" strokeWidth={1.5} aria-hidden />
                    <span>Open support channel / ticket portal</span>
                  </a>
                )}
              </div>
              {contact.notes && (
                <p className="rounded-sm border border-hairline bg-surface px-3 py-2 text-xs leading-5 text-ink-2">
                  {contact.notes}
                </p>
              )}
            </div>
          ) : (
            <div className="flex items-start gap-2.5 rounded-sm border border-hairline bg-surface p-3 text-xs leading-5 text-ink-2">
              <AlertCircle className="mt-0.5 size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden />
              <div className="min-w-0 flex-1">
                <p className="font-medium text-ink">Admin contact details have not been added yet.</p>
                <p className="mt-0.5">
                  Ask your IT administrator to add a support name, email, phone number, or helpdesk link under{" "}
                  <span className="font-medium text-ink">Settings -&gt; IT Support Contact</span> (or set{" "}
                  <span className="mono">ERGON_ADMIN_CONTACT_*</span> when deploying).
                </p>
              </div>
            </div>
          )}
        </section>

        {/* 2. One-click IT Diagnostic Bundle */}
        <section
          id="help-diagnostics-section"
          aria-labelledby="help-diagnostics-h"
          className="flex flex-col gap-2.5 rounded-card border border-hairline bg-board/40 p-3.5"
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <ShieldAlert className="size-4 text-icon" strokeWidth={1.5} aria-hidden />
              <h3 id="help-diagnostics-h" className="text-sm font-medium text-ink">
                IT Diagnostic Bundle
              </h3>
            </div>
            {summary && (
              <span className="mono text-xs text-ink-2">
                v{summary.app_version} ({summary.os}/{summary.arch})
              </span>
            )}
          </div>

          <p className="text-xs leading-5 text-ink-2">
            Download one ZIP package to share with IT when reporting an issue. It bundles recent rotating logs,
            crash reports, security event status, and connector status, with all API keys, passwords, bearer
            tokens, and secrets automatically redacted.
          </p>

          {summary && (
            <div className="flex flex-wrap items-center gap-2 text-xs text-ink-2">
              <span className="mono rounded-chip border border-hairline bg-surface px-2 py-0.5">
                Uptime: {formatUptime(summary.uptime_secs)}
              </span>
              <span className="mono rounded-chip border border-hairline bg-surface px-2 py-0.5">
                Log files: {summary.log_files}
              </span>
              <span className="mono rounded-chip border border-hairline bg-surface px-2 py-0.5">
                Crash reports: {summary.crash_reports}
              </span>
              <span className="mono rounded-chip border border-hairline bg-surface px-2 py-0.5">
                Workspaces: {summary.workspace_count}
              </span>
            </div>
          )}

          <div className="flex flex-wrap items-center gap-2 pt-0.5">
            <Button
              id="help-download-diagnostics-btn"
              type="button"
              size="sm"
              disabled={downloading}
              className="max-md:min-h-11 gap-1.5"
              onClick={() => void handleDownloadDiagnostics()}
            >
              <Download className="size-3.5" strokeWidth={1.5} aria-hidden />
              {downloading ? "Preparing diagnostic ZIP…" : "Download IT Diagnostic Bundle (.zip)"}
            </Button>
          </div>

          {downloadErr && (
            <p role="alert" className="text-xs text-destructive-foreground">
              {downloadErr}
            </p>
          )}
          {lastDownload && (
            <div
              id="help-diagnostics-downloaded"
              role="status"
              className="flex flex-wrap items-center gap-2 rounded-sm border border-hairline bg-surface px-3 py-2 text-xs text-ink-2"
            >
              <CheckCircle2 className="size-3.5 shrink-0 text-dot-green" strokeWidth={1.5} aria-hidden />
              <span className="min-w-0 flex-1 break-words">
                Saved <span className="mono font-medium text-ink">{lastDownload.filename}</span> (
                <span className="mono">{Math.max(1, Math.round(lastDownload.bytes / 1024))} KB</span>
                {lastDownload.sha256 ? (
                  <>
                    , sha256 <span className="mono">{lastDownload.sha256.slice(0, 12)}</span>
                  </>
                ) : null}
                ) — all secrets redacted.
              </span>
            </div>
          )}
        </section>

        {/* 3. Plain-language troubleshooting */}
        <section
          id="help-troubleshooting-section"
          aria-labelledby="help-troubleshooting-h"
          className="flex flex-col gap-2 rounded-card border border-hairline bg-board/40 p-3.5"
        >
          <div className="flex items-center gap-2">
            <HelpCircle className="size-4 text-icon" strokeWidth={1.5} aria-hidden />
            <h3 id="help-troubleshooting-h" className="text-sm font-medium text-ink">
              Common questions & troubleshooting
            </h3>
          </div>
          <div className="flex flex-col gap-1.5">
            {TROUBLESHOOTING_GUIDES.map((item, idx) => (
              <details
                key={item.id}
                open={idx === 0}
                className="rounded-sm border border-hairline bg-surface px-3 py-2"
              >
                <summary className="focus-ring cursor-pointer list-none text-sm font-medium text-ink">
                  {item.question}
                </summary>
                <p className="mt-1.5 text-xs leading-5 text-ink-2">{item.answer}</p>
                <ul className="mt-1.5 flex list-disc flex-col gap-1 pl-5 text-xs leading-5 text-ink-2">
                  {item.steps.map((s) => (
                    <li key={s}>{s}</li>
                  ))}
                </ul>
                {item.id === "approval-waiting" && (
                  <div className="mt-2">
                    <Button
                      type="button"
                      size="xs"
                      variant="outline"
                      className="max-md:min-h-11"
                      onClick={() => {
                        onOpenChange(false);
                        onOpenToday();
                      }}
                    >
                      Open Today&rsquo;s approvals
                    </Button>
                  </div>
                )}
              </details>
            ))}
          </div>
        </section>

        {/* 4. Replay onboarding */}
        <section
          aria-label="Getting started guide"
          className="flex flex-wrap items-center justify-between gap-2 rounded-card border border-hairline bg-board/40 px-3.5 py-2.5"
        >
          <div className="flex items-center gap-2 text-xs text-ink-2">
            <BookOpen className="size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden />
            <span>Want a refresher on workspaces, approvals, and support?</span>
          </div>
          <Button
            id="help-replay-onboarding-btn"
            type="button"
            size="xs"
            variant="outline"
            className="max-md:min-h-11 shrink-0"
            onClick={() => {
              onOpenChange(false);
              setTimeout(onReplayOnboarding, 30);
            }}
          >
            Replay 3-step getting started guide
          </Button>
        </section>
      </div>
    </PanelModal>
  );
}
