import { useEffect, useMemo, useState, type FormEvent } from "react";
import { Check, ChevronUp, Folder, Laptop, Share2, Users } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { WorkspaceFile } from "@/lib/api";
import { computerFolders, coworkers, ROLE_WORDS, spaceAct, type ComputerFolders, type SpaceRole } from "@/lib/spaces";
import { cn } from "@/lib/utils";

const CHOICES: ("" | SpaceRole)[] = ["", "view", "comment", "drive"];

/** Share one folder of your workspace: coworkers' agents work in it alongside yours. */
export function SpaceStart({ files, onShared, onCancel }: { files: WorkspaceFile[]; onShared: (id: string) => void; onCancel: () => void }) {
  const [title, setTitle] = useState("");
  const [folder, setFolder] = useState("");
  const [where, setWhere] = useState<"workspace" | "computer">("workspace");
  const [onPc, setOnPc] = useState("");
  const [people, setPeople] = useState<{ id: string; name: string }[]>([]);
  const [picks, setPicks] = useState<Record<string, "" | SpaceRole>>({});
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");

  useEffect(() => {
    void coworkers().then((r) => r.ok && setPeople(r.data.people));
  }, []);
  const folders = useMemo(() => [...new Set(files.map((f) => f.path.split("/")[0]).filter((p) => p && files.some((f) => f.path.startsWith(`${p}/`))))].sort(), [files]);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setProblem("");
    const made = await spaceAct<{ space: string }>({ action: "share", title: title.trim() || undefined, folder: (where === "computer" ? onPc : folder.trim()) || undefined });
    if (!made.ok) {
      setBusy(false);
      setProblem(made.error || "Could not share that folder.");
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
          <fieldset className="flex min-w-0 flex-col gap-1.5">
            <legend className="pb-1.5 text-sm font-medium text-ink">Folder</legend>
            <div role="group" aria-label="Where the folder is" className="flex gap-1.5">
              {([["workspace", "In my workspace", Folder], ["computer", "On my computer", Laptop]] as const).map(([id, label, Icon]) => (
                <Button key={id} type="button" size="sm" variant="outline" aria-pressed={where === id} onClick={() => setWhere(id)} className={cn("gap-2 text-sm font-normal", where === id && "border-ink bg-board font-medium")}>
                  <Icon className="size-4 text-icon" strokeWidth={1.75} aria-hidden="true" />{label}
                </Button>
              ))}
            </div>
            {where === "workspace" ? (
              <>
                <Input value={folder} onChange={(e) => setFolder(e.target.value)} list="space-folders" placeholder="Leave empty to start a new folder" aria-label="Folder in your workspace" />
                <datalist id="space-folders">{folders.map((f) => <option key={f} value={f} />)}</datalist>
              </>
            ) : (
              <ComputerPicker onPick={setOnPc} />
            )}
          </fieldset>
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

        <div className="flex flex-col gap-3">
          {problem && <p role="alert" className="rounded-lg bg-board px-4 py-3 text-sm text-ink">{problem.charAt(0).toUpperCase() + problem.slice(1)}</p>}
          {busy && where === "computer" && <p className="text-sm text-ink-2" aria-live="polite">Copying the folder from your computer. A big folder can take a minute.</p>}
          <div className="flex gap-2">
            <Button type="submit" loading={busy} disabled={where === "computer" && !onPc}>Share</Button>
            <Button type="button" variant="ghost" onClick={onCancel}>Cancel</Button>
          </div>
        </div>
      </form>
    </section>
  );
}

/** The end of a long path is what tells folders apart: keep the last three names. */
const tail = (path: string) => {
  const sep = path.includes("\\") ? "\\" : "/";
  const parts = path.split(sep).filter(Boolean);
  return parts.length > 3 ? `…${sep}${parts.slice(-3).join(sep)}` : path;
};

/** Choose a folder on your own computer: open folders until you are in the one to share, then say so. */
function ComputerPicker({ onPick }: { onPick: (path: string) => void }) {
  const [dir, setDir] = useState<ComputerFolders | null>(null);
  const [home, setHome] = useState("");
  const [picked, setPicked] = useState("");
  const [problem, setProblem] = useState("");
  // Where you start (your home folder) is only the place to look from, and nothing is shared until you say "Use this folder".
  const open = async (path: string) => {
    const r = await computerFolders(path);
    if (!r.ok) return setProblem(r.error || "Could not look at your computer.");
    if (!home) setHome(r.data.path);
    setDir(r.data);
    setProblem("");
  };
  const use = (path: string) => { setPicked(path); onPick(path); };
  useEffect(() => { void open(""); }, []); // eslint-disable-line react-hooks/exhaustive-deps
  if (problem) {
    return (
      <div role="alert" className="flex items-center justify-between gap-3 rounded-lg bg-board px-4 py-3 text-sm text-ink-2">
        <p>{problem.charAt(0).toUpperCase() + problem.slice(1)}</p>
        <Button type="button" size="sm" variant="outline" onClick={() => void open("")}>Look again</Button>
      </div>
    );
  }
  if (!dir) return <p className="text-sm text-ink-2">Looking at your computer…</p>;
  const sep = dir.path.includes("\\") ? "\\" : "/";
  const here = dir.path !== home;
  return (
    <div className="min-w-0 overflow-hidden rounded-lg border border-hairline bg-surface">
      <div className="flex items-center justify-between gap-3 border-b border-hairline px-4 py-2.5">
        <p className="min-w-0 truncate text-sm text-ink" title={dir.path}>{here ? tail(dir.path) : `Folders on ${dir.computer}`}</p>
        <div className="flex shrink-0 items-center gap-1">
          {dir.parent && <Button type="button" size="sm" variant="ghost" onClick={() => void open(dir.parent!)} className="gap-1.5 text-sm font-normal text-ink-2"><ChevronUp className="size-4 text-icon" strokeWidth={1.75} aria-hidden="true" />Up</Button>}
          {!dir.wide && dir.path !== picked && <Button type="button" size="sm" variant="outline" onClick={() => use(dir.path)}>Use this folder</Button>}
        </div>
      </div>
      {dir.dirs.length === 0 ? (
        <p className="px-4 py-3 text-sm text-ink-2">No folders inside.</p>
      ) : (
        <ul className="max-h-[220px] divide-y divide-hairline overflow-y-auto" aria-label="Folders here">
          {dir.dirs.map((d) => (
            <li key={d}>
              <button type="button" onClick={() => void open(`${dir.path.replace(/[\\/]$/, "")}${sep}${d}`)} className="focus-ring flex w-full items-center gap-2.5 px-4 py-2.5 text-left text-ui text-ink hover:bg-board">
                <Folder className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" /><span className="truncate">{d}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
      <p className="flex items-center gap-2 border-t border-hairline px-4 py-2.5 text-sm text-ink-2" aria-live="polite">
        {picked ? <><Check className="size-4 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" /><span className="min-w-0 truncate" title={picked}>Sharing <span className="font-medium text-ink">{tail(picked)}</span> on {dir.computer}</span></> : dir.wide && here ? "That folder holds too much to share. Open a folder inside it." : "Open folders, then choose the one to share."}
      </p>
    </div>
  );
}
