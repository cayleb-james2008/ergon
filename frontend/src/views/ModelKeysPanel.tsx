import { useCallback, useEffect, useState, type FormEvent } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  assignEmployeeModelKey,
  checkEmployeeModelKey,
  listEmployeeModelKeys,
  revokeEmployeeModelKey,
  type EmployeeModelKey,
} from "@/lib/api";

/** Every employee's AI model key, in one place. Keys go in here and are never shown back, only their last four characters. */
export function ModelKeysPanel() {
  const [rows, setRows] = useState<EmployeeModelKey[]>([]);
  const [companyKey, setCompanyKey] = useState(false);
  const [loading, setLoading] = useState(true);
  const [editing, setEditing] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState<string | null>(null);

  const load = useCallback(async () => {
    const res = await listEmployeeModelKeys();
    if (res.ok) {
      setRows(res.data.keys);
      setCompanyKey(res.data.company_key);
    } else toast.error(res.error || "Could not load the keys.");
    setLoading(false);
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const replace = (row: EmployeeModelKey) => setRows((rs) => rs.map((r) => (r.user_id === row.user_id ? row : r)));

  const run = async (id: string, act: () => ReturnType<typeof checkEmployeeModelKey>, done: string) => {
    setBusy(id);
    const res = await act();
    setBusy(null);
    if (!res.ok) return toast.error(res.error || "That did not work.");
    replace(res.data);
    toast.success(done);
  };

  const save = async (e: FormEvent, row: EmployeeModelKey) => {
    e.preventDefault();
    if (!draft.trim()) return;
    await run(row.user_id, () => assignEmployeeModelKey({ user_id: row.user_id, api_key: draft.trim() }), "Key saved and tested.");
    setDraft("");
    setEditing(null);
  };

  return (
    <section className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card" data-testid="model-keys-panel">
      <div>
        <h2 className="text-ui font-medium text-ink">Employee AI keys</h2>
        <p className="text-xs text-ink-3">
          Only an administrator can assign these. Keys are stored encrypted and never shown again.
          {companyKey && " A company-wide key is also set and covers anyone without their own."}
        </p>
      </div>
      {loading ? (
        <p className="text-sm text-ink-3">Loading…</p>
      ) : (
        <ul className="flex flex-col gap-2">
          {rows.map((r) => (
            <li key={r.user_id} className="flex flex-col gap-2 rounded-md bg-board px-3 py-2 text-sm">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="font-medium text-ink">
                  {r.display_name} <span className="text-xs font-normal text-ink-3">@{r.username}</span>
                </span>
                <span className="text-xs text-ink-2" role="status">
                  {!r.has_key
                    ? "No key"
                    : `Key ${r.key_hint} · ${r.check == null ? "not tested" : r.check.ok ? "works" : `not working${r.check.error ? `: ${r.check.error}` : ""}`}`}
                </span>
              </div>
              {editing === r.user_id ? (
                <form onSubmit={(e) => void save(e, r)} className="flex flex-wrap items-center gap-2">
                  <Input
                    type="password"
                    value={draft}
                    onChange={(e) => setDraft(e.target.value)}
                    autoComplete="off"
                    spellCheck={false}
                    placeholder="Paste the employee's key"
                    aria-label={`Key for ${r.display_name}`}
                    className="min-w-0 flex-1"
                  />
                  <Button type="submit" size="sm" loading={busy === r.user_id} disabled={!draft.trim()}>
                    Save &amp; test
                  </Button>
                  <Button type="button" size="sm" variant="outline" onClick={() => { setEditing(null); setDraft(""); }}>
                    Cancel
                  </Button>
                </form>
              ) : (
                <div className="flex flex-wrap items-center gap-1.5">
                  <Button size="xs" variant="outline" onClick={() => { setEditing(r.user_id); setDraft(""); }}>
                    {r.has_key ? "Replace key" : "Add key"}
                  </Button>
                  {r.has_key && (
                    <>
                      <Button size="xs" variant="outline" disabled={busy === r.user_id} onClick={() => void run(r.user_id, () => checkEmployeeModelKey(r.user_id), "Checked.")}>
                        Test
                      </Button>
                      <Button size="xs" variant="outline" disabled={busy === r.user_id} onClick={() => void run(r.user_id, () => revokeEmployeeModelKey(r.user_id), "Key removed.")}>
                        Remove
                      </Button>
                    </>
                  )}
                </div>
              )}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
