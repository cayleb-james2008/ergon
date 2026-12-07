import { useEffect, useMemo, useState, type FormEvent } from "react";
import { Share2, Users } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { WorkspaceFile } from "@/lib/api";
import { coworkers, ROLE_WORDS, spaceAct, type SpaceRole } from "@/lib/spaces";

const CHOICES: ("" | SpaceRole)[] = ["", "view", "comment", "drive"];

/** Share one folder of your workspace: coworkers' agents work in it alongside yours. */
export function SpaceStart({ files, onShared, onCancel }: { files: WorkspaceFile[]; onShared: (id: string) => void; onCancel: () => void }) {
  const [title, setTitle] = useState("");
  const [folder, setFolder] = useState("");
  const [people, setPeople] = useState<{ id: string; name: string }[]>([]);
  const [picks, setPicks] = useState<Record<string, "" | SpaceRole>>({});
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    void coworkers().then((r) => r.ok && setPeople(r.data.people));
  }, []);
  const folders = useMemo(() => [...new Set(files.map((f) => f.path.split("/")[0]).filter((p) => p && files.some((f) => f.path.startsWith(`${p}/`))))].sort(), [files]);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    const made = await spaceAct<{ space: string }>({ action: "share", title: title.trim() || undefined, folder: folder.trim() || undefined });
    if (!made.ok) {
      setBusy(false);
      toast.error(made.error || "Could not share that folder.");
      return;
    }
    const space = made.data.space;
    for (const role of ["drive", "comment", "view"] as const) {
      const who = people.filter((p) => picks[p.id] === role).map((p) => p.id);
      if (who.length) await spaceAct({ action: "invite", space, who, role });
    }
    setBusy(false);
    onShared(space);
  };

  return (
    <section aria-label="Share a folder" className="min-h-0 flex-1 overflow-y-auto bg-canvas px-3 py-6 sm:px-6">
      <form onSubmit={(e) => void submit(e)} className="mx-auto flex w-full max-w-[720px] flex-col gap-8">
        <header>
          <h1 className="flex items-center gap-2.5 text-title font-medium text-ink">
            <Share2 className="size-[22px] text-icon" strokeWidth={1.75} aria-hidden="true" />
            Share a folder
          </h1>
          <p className="mt-1 text-sm text-ink-2">Coworkers' agents work in it alongside yours. Every change shows who made it, and you can put any of it back.</p>
        </header>

        <div className="flex flex-col gap-4">
          <label className="flex flex-col gap-1.5 text-sm font-medium text-ink">
            Name
            <Input value={title} onChange={(e) => setTitle(e.target.value)} placeholder="Quote 1042" maxLength={80} />
          </label>
          <label className="flex flex-col gap-1.5 text-sm font-medium text-ink">
            Folder
            <Input value={folder} onChange={(e) => setFolder(e.target.value)} list="space-folders" placeholder="Leave empty to start a new folder" />
            <datalist id="space-folders">{folders.map((f) => <option key={f} value={f} />)}</datalist>
          </label>
        </div>

        <div>
          <h2 className="flex items-center gap-2 pb-2.5 text-ui font-medium text-ink">
            <Users className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />
            Who can join
          </h2>
          {people.length === 0 ? (
            <p className="text-sm text-ink-2">Nobody else is on this Ergon yet. You can still share, then add people or a link later.</p>
          ) : (
            <ul className="divide-y divide-hairline rounded-lg border border-hairline bg-surface">
              {people.map((p) => (
                <li key={p.id} className="flex items-center justify-between gap-3 px-4 py-3.5">
                  <span className="min-w-0 truncate text-ui font-medium text-ink">{p.name}</span>
                  <select aria-label={`What ${p.name} can do`} value={picks[p.id] ?? ""} onChange={(e) => setPicks({ ...picks, [p.id]: e.target.value as "" | SpaceRole })}
                    className="focus-ring h-9 rounded-md border border-hairline bg-surface px-2 text-sm text-ink">
                    {CHOICES.map((c) => <option key={c} value={c}>{c ? ROLE_WORDS[c].label : "Not shared"}</option>)}
                  </select>
                </li>
              ))}
            </ul>
          )}
          <p className="mt-2 text-xs text-ink-2">Look: read and watch. Suggest: their agent proposes and you accept. Edit: their agent changes the files.</p>
        </div>

        <div className="flex gap-2">
          <Button type="submit" loading={busy}>Share</Button>
          <Button type="button" variant="ghost" onClick={onCancel}>Cancel</Button>
        </div>
      </form>
    </section>
  );
}
