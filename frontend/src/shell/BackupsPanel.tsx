import { useCallback, useEffect, useState } from "react";
import { DatabaseBackup, Download, RotateCcw } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { call } from "@/lib/api";

type BackupEntry = { name: string; size_bytes: number; created_at_utc?: string; modified_ms?: number };
/** A restore waiting for the admin's yes: the checklist Ergon will follow, exactly (the same one the agent files). */
type Pending = { decision_id: string; summary: string; steps: { id: string; text: string; later: boolean }[] };
type BackupsPayload = {
  config: { enabled: boolean; interval_hours: number; retention_count: number; effective_local_dir?: string };
  state: { last_run_ms?: number | null; last_backup_name?: string | null; last_error?: string | null };
  backups: BackupEntry[];
};

const mb = (n: number) => `${(n / 1_048_576).toFixed(n > 10_485_760 ? 0 : 1)} MB`;

/** Admin only: one switch for daily backups, a "Back up now" button, and the newest copies to download or put back. */
export function BackupsPanel() {
  const [data, setData] = useState<BackupsPayload | null>(null);
  const [busy, setBusy] = useState(false);
  const [pending, setPending] = useState<Pending | null>(null);

  const load = useCallback(async () => {
    const res = await call<BackupsPayload>("/api/backups");
    if (res.ok) setData(res.data);
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const backUpNow = async () => {
    setBusy(true);
    const res = await call<BackupsPayload & { ok?: boolean }>("/api/backups/run", { method: "POST", body: {} });
    setBusy(false);
    if (res.ok) {
      toast.success("Backup created. Download a copy and keep it off the server.");
      await load();
    } else {
      toast.error(res.error || "The backup did not finish.");
    }
  };

  // The same request "restore last night's backup" files in chat: nothing changes until the yes on this checklist.
  const restore = async (name: string) => {
    setBusy(true);
    const res = await call<Pending>("/api/management/it/changes", { method: "POST", body: { kind: "restore_backup", backup: name } });
    setBusy(false);
    if (res.ok) setPending(res.data);
    else toast.error(res.error || "Could not prepare that.");
  };

  const settle = async (yes: boolean) => {
    if (!pending) return;
    setBusy(true);
    const res = await call<{ outcome?: string }>(`/api/decisions/${encodeURIComponent(pending.decision_id)}/${yes ? "approve" : "deny"}`, { method: "POST" });
    setBusy(false);
    setPending(null);
    const outcome = res.ok ? res.data.outcome || "" : res.error || "";
    if (yes && res.ok && outcome.startsWith("Done")) toast.success("Restored. Everything is back as it was in that backup.");
    else if (yes) toast.error(outcome || "The restore did not go through.");
    await load();
  };

  const setDaily = async (enabled: boolean) => {
    setBusy(true);
    const res = await call("/api/backups/config", {
      method: "POST",
      body: { enabled, interval_hours: 24, retention_count: 14 },
    });
    setBusy(false);
    if (res.ok) {
      toast.success(enabled ? "Daily backups are on (the newest 14 are kept)." : "Daily backups are off.");
      await load();
    } else {
      toast.error(res.error || "Could not change the backup setting.");
    }
  };

  if (!data) return null;
  const last = data.state.last_run_ms ? new Date(data.state.last_run_ms).toLocaleString() : "never";

  return (
    <section
      aria-labelledby="backups-heading"
      className="flex flex-col gap-2.5 border-t border-hairline pt-4"
      data-testid="backups-panel"
    >
      <span id="backups-heading" className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-3">
        <DatabaseBackup className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
        Backups
      </span>
      <div className="flex flex-col gap-2 rounded-lg bg-board p-3 text-sm">
        <div className="flex items-center justify-between gap-2">
          <span className="text-ink-2">Daily backups</span>
          <span className="font-medium text-ink" role="status">
            {data.config.enabled ? "On" : "Off"}
          </span>
        </div>
        <div className="flex items-center justify-between gap-2">
          <span className="text-ink-2">Last backup</span>
          <span className="font-medium text-ink">{last}</span>
        </div>
        {data.state.last_error && (
          <p role="alert" className="rounded-md bg-tag-dev-bg px-3 py-2 text-xs font-medium text-destructive-foreground">
            The last backup failed: {data.state.last_error}
          </p>
        )}
        <div className="flex flex-wrap items-center gap-1.5">
          <Button size="sm" onClick={() => void backUpNow()} loading={busy}>
            Back up now
          </Button>
          <Button variant="outline" size="sm" onClick={() => void setDaily(!data.config.enabled)} disabled={busy}>
            {data.config.enabled ? "Turn daily backups off" : "Turn daily backups on"}
          </Button>
        </div>
        {data.backups.length > 0 && (
          <ul className="flex flex-col divide-y divide-hairline border-t border-hairline pt-1">
            {data.backups.slice(0, 5).map((b) => (
              <li key={b.name} className="flex items-center justify-between gap-2 py-1.5">
                <span className="min-w-0 truncate font-mono text-xs text-ink">{b.name}</span>
                <span className="flex items-center gap-2 text-xs text-ink-2">
                  {mb(b.size_bytes)}
                  <button
                    type="button"
                    className="inline-flex min-h-6 items-center gap-1 px-1 text-ink underline-offset-2 hover:underline disabled:opacity-50"
                    onClick={() => void restore(b.name)}
                    disabled={busy || !!pending}
                    aria-label={`Restore ${b.name}`}
                  >
                    <RotateCcw className="size-3" strokeWidth={1.5} aria-hidden="true" />
                    Restore
                  </button>
                  <a
                    className="inline-flex min-h-6 items-center gap-1 px-1 text-ink underline-offset-2 hover:underline"
                    href={`/api/backups/download?name=${encodeURIComponent(b.name)}`}
                    download
                    aria-label={`Download ${b.name}`}
                  >
                    <Download className="size-3" strokeWidth={1.5} aria-hidden="true" />
                    Download
                  </a>
                </span>
              </li>
            ))}
          </ul>
        )}
        {pending && (
          <div className="flex flex-col gap-2 rounded-lg border border-hairline bg-surface p-3" data-testid="backups-restore">
            <span className="text-sm font-medium text-ink">{pending.summary}</span>
            <p className="text-xs text-ink-2">{pending.steps.find((x) => x.id === "restore")?.text}</p>
            <details className="text-xs text-ink-2">
              <summary className="cursor-pointer text-ink">What else happens</summary>
              <ul className="mt-1 flex flex-col gap-0.5">
                {pending.steps.filter((x) => x.id !== "restore").map((x) => (
                  <li key={x.id}>{x.later ? "Left as it is: " : "✓ "}{x.text}</li>
                ))}
              </ul>
            </details>
            <div className="flex flex-wrap gap-2">
              <Button size="sm" loading={busy} onClick={() => void settle(true)}>Yes, restore it</Button>
              <Button size="sm" variant="outline" disabled={busy} onClick={() => void settle(false)}>Not now</Button>
            </div>
          </div>
        )}
        <p className="text-xs text-ink-3">
          Backups stay on the server's own disk until you download them. Keep a copy somewhere else too.
        </p>
      </div>
    </section>
  );
}
