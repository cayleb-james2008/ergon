import { useEffect, useRef, useState, type FormEvent } from "react";
import { LifeBuoy, Send } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { Pill, PillIndicator } from "@/components/kibo-ui/pill";
import { FocusSheet } from "@/chrome/FocusSheet";
import { Count, PhasePill } from "@/parts";
import { attachUserInvalidAriaSync } from "@/lib/formValidation";
import type { SupportTicket } from "@/lib/api";
import { cn } from "@/lib/utils";

export function HelpSheet({
  tickets,
  onSubmitTicket,
  collapsed,
}: {
  tickets: SupportTicket[];
  onSubmitTicket: (input: {
    summary: string;
    details: string;
    includeDiagnostics: boolean;
    includeScreen: boolean;
  }) => Promise<SupportTicket | null>;
  collapsed?: boolean;
}) {
  const formRef = useRef<HTMLFormElement>(null);
  const [summary, setSummary] = useState("");
  const [details, setDetails] = useState("");
  const [includeDiagnostics, setIncludeDiagnostics] = useState(true);
  const [includeScreen, setIncludeScreen] = useState(false);
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => attachUserInvalidAriaSync(formRef.current), []);

  const openCount = tickets.filter((t) => t.status !== "resolved" && t.status !== "closed").length;

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (formRef.current && !formRef.current.checkValidity()) {
      formRef.current.reportValidity();
      return;
    }
    setSubmitting(true);
    const created = await onSubmitTicket({
      summary: summary.trim(),
      details: details.trim(),
      includeDiagnostics,
      includeScreen,
    });
    setSubmitting(false);
    if (created) {
      setSummary("");
      setDetails("");
    }
  };

  return (
    <FocusSheet
      thing="help"
      triggerLabel="Need help"
      trigger={
        <span
          className={cn(
            "flex h-9 w-full items-center justify-between gap-2 rounded-lg px-2.5 text-sm font-medium text-ink-2 transition-colors duration-(--dur-press) ease-(--ease-house) hover:bg-board hover:text-ink active:bg-track",
            collapsed && "justify-center px-0"
          )}
        >
          <span className="flex items-center gap-2.5">
            <LifeBuoy className="size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
            {!collapsed && <span>Need help</span>}
          </span>
          {!collapsed && openCount > 0 && <Count n={openCount} />}
        </span>
      }
      body={(s) => (
        <div className="flex flex-col gap-5">
          <div className="flex items-start justify-between gap-3">
            <div>
              <s.Title className="text-title font-medium text-ink">IT &amp; Agent Help</s.Title>
              <s.Desc className="mt-0.5 text-sm text-ink-2">
                File an IT support ticket. An autonomous solver or IT manager can assist directly.
              </s.Desc>
            </div>
            <s.Close />
          </div>

          <form ref={formRef} onSubmit={(e) => void handleSubmit(e)} noValidate className="flex flex-col gap-3">
            <div className="field-group flex flex-col gap-1">
              <label htmlFor="help-summary" className="text-xs font-medium text-ink">
                What do you need help with?
              </label>
              <Input
                id="help-summary"
                required
                minLength={4}
                data-error="help-summary-error"
                value={summary}
                onChange={(e) => setSummary(e.target.value)}
                placeholder="Example: VPN disconnects when opening finance drive"
              />
              <span id="help-summary-error" className="field-error">
                Describe the issue in at least 4 characters.
              </span>
            </div>

            <div className="field-group flex flex-col gap-1">
              <label htmlFor="help-details" className="text-xs font-medium text-ink">
                Details (optional)
              </label>
              <Textarea
                id="help-details"
                value={details}
                onChange={(e) => setDetails(e.target.value)}
                placeholder="Any error message, app name, or steps that triggered it"
                rows={3}
              />
            </div>

            <div className="flex flex-wrap gap-2">
              <Button
                variant={includeDiagnostics ? "default" : "outline"}
                size="xs"
                onClick={() => setIncludeDiagnostics((v) => !v)}
              >
                {includeDiagnostics ? "Diagnostics attached" : "Attach diagnostics"}
              </Button>
              <Button
                variant={includeScreen ? "default" : "outline"}
                size="xs"
                onClick={() => setIncludeScreen((v) => !v)}
              >
                {includeScreen ? "Allow remote screen view" : "Share screen on request"}
              </Button>
            </div>

            <div className="pt-1">
              <Button type="submit" size="sm" loading={submitting}>
                <Send className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                Send IT ticket
              </Button>
            </div>
          </form>

          {tickets.length > 0 && (
            <div className="flex flex-col gap-2.5 border-t border-hairline pt-4">
              <span className="text-xs font-medium text-ink-3">
                Recent tickets
              </span>
              <ul className="flex flex-col gap-2">
                {tickets.slice(0, 6).map((t) => (
                  <li
                    key={t.id}
                    className="flex items-center justify-between gap-3 rounded-lg bg-board px-3 py-2"
                  >
                    <div className="min-w-0">
                      <p className="truncate text-sm font-medium text-ink">
                        {t.title || t.summary || t.id}
                      </p>
                      {t.resolution && (
                        <p className="truncate text-xs text-ink-2">{t.resolution}</p>
                      )}
                    </div>
                    <div className="flex shrink-0 items-center gap-2">
                      <Pill className="h-6 sm:h-6">
                        <PillIndicator
                          variant={t.status === "resolved" ? "success" : "info"}
                          pulse={t.status === "in_progress" || t.status === "being_fixed"}
                        />
                        <span>{t.status.replace("_", " ")}</span>
                      </Pill>
                      <PhasePill
                        phase={t.status === "resolved" ? "Done" : "Open"}
                        tone={t.status === "resolved" ? "active" : "info"}
                      />
                    </div>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      )}
    />
  );
}
