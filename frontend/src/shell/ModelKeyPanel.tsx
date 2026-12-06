import { useEffect, useState } from "react";
import { KeyRound } from "lucide-react";
import { fetchPersonalModelConfig, type PersonalModelConfigPayload } from "@/lib/api";

/** "Your AI model key": shows whether the agent can answer. Keys are assigned by an administrator in the management app. */
export function ModelKeyPanel() {
  const [cfg, setCfg] = useState<PersonalModelConfigPayload | null>(null);

  useEffect(() => {
    void fetchPersonalModelConfig().then((res) => res.ok && setCfg(res.data));
  }, []);

  if (!cfg) return null;

  const status = cfg.using_personal
    ? "Using the key your administrator gave you"
    : cfg.company_configured
      ? "Using the company's key"
      : "No key yet: ask your administrator to assign one";

  return (
    <section
      aria-labelledby="model-key-heading"
      className="flex flex-col gap-2.5 border-t border-hairline pt-4"
      data-testid="model-key-panel"
    >
      <span id="model-key-heading" className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-3">
        <KeyRound className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
        Your AI model key
      </span>
      <div className="flex items-center justify-between gap-2 rounded-lg bg-board p-3 text-sm">
        <span className="text-ink-2">Status</span>
        <span className="font-medium text-ink" role="status">
          {status}
        </span>
      </div>
    </section>
  );
}
