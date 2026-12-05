import { useCallback, useEffect, useState, type FormEvent } from "react";
import { KeyRound } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  clearPersonalModelConfig,
  fetchPersonalModelConfig,
  savePersonalModelConfig,
  type PersonalModelConfigPayload,
} from "@/lib/api";

/**
 * "Your AI model key": each person can use their own seat key instead of the company default.
 * The key is sent once, stored encrypted on the server, and never shown again.
 */
export function ModelKeyPanel() {
  const [cfg, setCfg] = useState<PersonalModelConfigPayload | null>(null);
  const [baseUrl, setBaseUrl] = useState("");
  const [modelId, setModelId] = useState("");
  const [apiKey, setApiKey] = useState("");
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    const res = await fetchPersonalModelConfig();
    if (!res.ok) return;
    setCfg(res.data);
    setBaseUrl(res.data.personal_base_url || res.data.company_base_url || "");
    setModelId(res.data.personal_model_id || res.data.company_model_id || "");
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!apiKey.trim()) return;
    setBusy(true);
    const res = await savePersonalModelConfig({
      model_base_url: baseUrl.trim(),
      model_id: modelId.trim(),
      api_key: apiKey.trim(),
    });
    setBusy(false);
    if (res.ok) {
      setCfg(res.data);
      setApiKey("");
      toast.success("Your key is saved. Send your agent a short message to check that it answers.");
    } else {
      toast.error(res.error || "Could not save the key.");
    }
  };

  const useCompany = async () => {
    setBusy(true);
    const res = await clearPersonalModelConfig();
    setBusy(false);
    if (res.ok) {
      setCfg(res.data);
      setApiKey("");
      toast.success("Back to the company's model.");
      void load();
    } else {
      toast.error(res.error || "Could not switch back.");
    }
  };

  if (!cfg) return null;

  const status = cfg.using_personal
    ? "Using your own key"
    : cfg.company_configured
      ? "Using the company's key"
      : "No key set yet: your agent cannot answer";

  return (
    <section
      aria-labelledby="model-key-heading"
      className="flex flex-col gap-2.5 border-t border-hairline pt-4"
      data-testid="model-key-panel"
    >
      <span
        id="model-key-heading"
        className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-3"
      >
        <KeyRound className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
        Your AI model key
      </span>
      <form onSubmit={(e) => void save(e)} className="flex flex-col gap-2 rounded-lg bg-board p-3 text-sm">
        <div className="flex items-center justify-between gap-2">
          <span className="text-ink-2">Status</span>
          <span className="font-medium text-ink" role="status">
            {status}
          </span>
        </div>
        <label htmlFor="model-key-url" className="text-xs font-medium text-ink">
          Model service address
        </label>
        <Input
          id="model-key-url"
          value={baseUrl}
          onChange={(e) => setBaseUrl(e.target.value)}
          spellCheck={false}
          autoComplete="off"
          placeholder="https://…"
        />
        <label htmlFor="model-key-id" className="text-xs font-medium text-ink">
          Model name
        </label>
        <Input
          id="model-key-id"
          value={modelId}
          onChange={(e) => setModelId(e.target.value)}
          spellCheck={false}
          autoComplete="off"
        />
        <label htmlFor="model-key-secret" className="text-xs font-medium text-ink">
          {cfg.has_personal_key ? "Replace your key" : "Your key"}
        </label>
        <Input
          id="model-key-secret"
          type="password"
          value={apiKey}
          onChange={(e) => setApiKey(e.target.value)}
          autoComplete="off"
          spellCheck={false}
          placeholder={cfg.has_personal_key ? "A key is saved; paste a new one to replace it" : "Paste the key you were given"}
        />
        <div className="flex flex-wrap items-center justify-between gap-2">
          <p className="text-xs text-ink-3">Stored encrypted on the server. It is never shown again.</p>
          <div className="flex items-center gap-1.5">
            {cfg.has_personal_key && (
              <Button type="button" variant="outline" size="xs" onClick={() => void useCompany()} disabled={busy}>
                Use the company's key
              </Button>
            )}
            <Button type="submit" size="sm" loading={busy} disabled={!apiKey.trim()}>
              Save my key
            </Button>
          </div>
        </div>
      </form>
    </section>
  );
}
