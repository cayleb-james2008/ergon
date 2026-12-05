import { useCallback, useEffect, useState } from "react";
import { DatabaseBackup, Download } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { call } from "@/lib/api";

type BackupEntry = { name: string; size_bytes: number; created_at_utc?: string; modified_ms?: number };
type BackupsPayload = {
  config: { enabled: boolean; interval_hours: number; retention_count: number; effective_local_dir?: string };
  state: { last_run_ms?: number | null; last_backup_name?: string | null; last_error?: string | null };
  backups: BackupEntry[];
};

const mb = (n: number) => `${(n / 1_048_576).toFixed(n > 10_485_760 ? 0 : 1)} MB`;

/** Admin only: one switch for daily backups, a "Back up now" button, and the newest copies to download. */
export function BackupsPanel() {
  const [data, setData] = useState<BackupsPayload | null>(null);
  const [busy, setBusy] = useState(false);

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
        <p className="text-xs text-ink-3">
          Backups stay on the server's own disk until you download them. Keep a copy somewhere else too.
        </p>
      </div>
    </section>
  );
}
