import { useEffect, useRef, useState, type FormEvent } from "react";
import { KeyRound } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { PhasePill } from "@/parts";
import { attachUserInvalidAriaSync } from "@/lib/formValidation";
import { scrubUserText, type SetupWizardCardData, type UiCardActionPayload } from "@/lib/v050";

export function SetupWizardCard({
  card,
  onAction,
}: {
  card: SetupWizardCardData;
  onAction: (cardId: string, payload: UiCardActionPayload) => Promise<boolean>;
}) {
  const formRef = useRef<HTMLFormElement>(null);
  const [values, setValues] = useState<Record<string, string>>({});
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => attachUserInvalidAriaSync(formRef.current), []);

  const connected = card.status === "connected";
  const dismissed = card.status === "dismissed";

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (formRef.current && !formRef.current.checkValidity()) {
      formRef.current.reportValidity();
      return;
    }
    setSubmitting(true);
    await onAction(card.id, { action: "submit", values });
    setSubmitting(false);
  };

  return (
    <section
      aria-label={`Connect ${scrubUserText(card.app_name)}`}
      className="box-border w-full min-w-0 max-w-full overflow-hidden rounded-lg border border-hairline bg-surface p-4 shadow-card"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="flex items-center gap-2 text-ui font-medium text-ink">
          <KeyRound className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />
          Connect {scrubUserText(card.app_name)}
        </h3>
        <PhasePill
          phase={connected ? card.connected_label || "Connected" : dismissed ? "Skipped" : "Not signed in"}
          tone={connected ? "active" : dismissed ? "inactive" : "info"}
        />
      </div>

      <p className="mt-1 text-sm text-ink-2">
        {card.auth_kind === "api_key"
          ? connected
            ? "Saved. Your agent is carrying on with what you asked."
            : "Paste it once and your agent can finish this. It never goes in the chat."
          : connected
            ? `${scrubUserText(card.app_name)} is connected. Ask again and your agent can use it.`
            : "Sign in once with your work account and your agent can finish this."}
      </p>

      {!connected && !dismissed && (
        <form ref={formRef} onSubmit={(e) => void handleSubmit(e)} noValidate className="mt-3 flex flex-col gap-3">
          {card.fields.map((f) => {
            const fieldId = `${card.id}-${f.name}`;
            const errId = `${fieldId}-error`;
            return (
              <div key={f.name} className="field-group flex flex-col gap-1">
                <label htmlFor={fieldId} className="text-xs font-medium text-ink">
                  {scrubUserText(f.label)}
                  {f.required ? " *" : ""}
                </label>
                <Input
                  id={fieldId}
                  name={f.name}
                  type={f.kind === "secret" ? "password" : f.kind === "url" ? "url" : "text"}
                  required={f.required}
                  placeholder={f.placeholder || ""}
                  data-error={errId}
                  value={values[f.name] ?? ""}
                  onChange={(e) => setValues((prev) => ({ ...prev, [f.name]: e.target.value }))}
                />
                <span id={errId} className="field-error">
                  Enter a valid {scrubUserText(f.label).toLowerCase()}.
                </span>
              </div>
            );
          })}

          <div className="flex flex-wrap items-center gap-2 border-t border-hairline pt-3">
            {card.oauth_start_url && (card.fields.length === 0 || card.status === "connecting") && (
              <Button size="sm" onClick={() => window.location.assign(card.oauth_start_url!)}>
                Sign in
              </Button>
            )}
            {card.fields.length > 0 && (
              <Button type="submit" size="sm" loading={submitting}>
                Save {scrubUserText(card.app_name)} credentials
              </Button>
            )}
            <Button
              variant="ghost"
              size="sm"
              disabled={submitting}
              onClick={async () => {
                setSubmitting(true);
                await onAction(card.id, { action: "dismiss" });
                setSubmitting(false);
              }}
            >
              Skip for now
            </Button>
          </div>
        </form>
      )}
    </section>
  );
}
