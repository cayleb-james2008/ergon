import { useCallback, useEffect, useRef, useState } from "react";
import { FilePlus2, FolderOpen, Lock, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { PinButton } from "@/components/PinButton";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Empty, SectionTitle } from "@/parts";
import { FilePreviewTrigger } from "@/shell/FilePreviewSheet";
import { call, fileUploadBody, MAX_UPLOAD_BYTES } from "@/lib/api";

type CompanyFile = { path: string; name: string; size: number; mtime_ms: number; ext: string; author?: string; roles?: string[] };

const size = (n: number) => (n < 1024 ? `${n} B` : n < 1048576 ? `${Math.round(n / 1024)} KB` : `${(n / 1048576).toFixed(1)} MB`);

/** The company's shared drive: files every person and every agent can reach, hosted on the box. */
export function CompanyFiles({ user, query }: { user?: string; query?: string }) {
  const [files, setFiles] = useState<CompanyFile[] | null>(null);
  const [own, setQ] = useState("");
  const q = query ?? own;
  const pick = useRef<HTMLInputElement>(null);

  const load = useCallback(async () => {
    const r = await call<{ files?: CompanyFile[] }>(`/api/company/files?q=${encodeURIComponent(q.trim())}`);
    if (r.ok) setFiles(r.data.files ?? []);
  }, [q]);

  useEffect(() => {
    void load();
  }, [load]);

  const add = async (list: FileList | null) => {
    for (const file of Array.from(list ?? [])) {
      if (file.size > MAX_UPLOAD_BYTES) {
        toast.error(`${file.name} is larger than 25 MB.`);
        continue;
      }
      const r = await call("/api/company/files", { method: "POST", body: { path: file.name, ...(await fileUploadBody(file)) } });
      if (r.ok) toast.success(`${file.name} is in the company files.`);
      else toast.error(r.error || `Could not save ${file.name}.`);
    }
    if (pick.current) pick.current.value = "";
    await load();
  };

  const remove = async (f: CompanyFile) => {
    const r = await call(`/api/company/files?path=${encodeURIComponent(f.path)}`, { method: "DELETE" });
    if (r.ok) toast.success(`${f.name} was removed.`);
    else toast.error(r.error || "Could not remove that.");
    await load();
  };

  return (
    <section aria-label="Company files" className="flex flex-col gap-2.5">
      <SectionTitle
        icon={FolderOpen}
        title="Company files"
        count={files?.length}
        action={
          <>
            <input ref={pick} type="file" multiple hidden onChange={(e) => void add(e.target.files)} data-testid="company-files-input" />
            <Button variant="outline" size="sm" onClick={() => pick.current?.click()}>
              <FilePlus2 className="size-4" strokeWidth={1.75} aria-hidden="true" />
              Add files
            </Button>
          </>
        }
      />
      {query === undefined && ((files?.length ?? 0) > 6 || q) ? (
        <Input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Find a file" aria-label="Find a company file" />
      ) : null}
      {files && files.length === 0 ? (
        <Empty icon={FolderOpen} title={q ? "No file matches" : "No company files yet"} description="Price lists, templates and finished work that you or your agents save for everyone show up here." />
      ) : (
        <ul className="divide-y divide-hairline rounded-xl border border-hairline bg-surface" data-testid="company-files">
          {(files ?? []).map((f) => (
            <li key={f.path} className="flex items-center gap-2 pr-2">
              <div className="min-w-0 flex-1">
                <FilePreviewTrigger
                  company
                  file={f}
                  row={
                    <span className="flex min-h-14 w-full flex-col justify-center rounded-lg px-4 py-2 text-left hover:bg-board">
                      <span className="flex items-center gap-2 text-ui font-medium text-ink">
                        <span className="min-w-0 truncate">{f.name}</span>
                        {f.roles && f.roles.length > 0 && (
                          <span className="inline-flex shrink-0 items-center gap-1 text-sm font-normal text-ink-2">
                            <Lock className="size-3.5" strokeWidth={1.75} aria-hidden="true" />
                            {f.roles.join(", ")} only
                          </span>
                        )}
                      </span>
                      <span className="truncate text-sm text-ink-2">
                        {f.path.includes("/") ? `${f.path.slice(0, f.path.lastIndexOf("/"))} · ` : ""}
                        {size(f.size)} · {new Date(f.mtime_ms).toLocaleDateString()}
                      </span>
                    </span>
                  }
                />
              </div>
              <PinButton user={user} pin={{ kind: "file", id: f.path, name: f.name, path: f.path, ext: f.ext }} />
              <Button variant="ghost" size="sm" aria-label={`Remove ${f.name}`} onClick={() => void remove(f)}>
                <Trash2 className="size-4 text-icon" strokeWidth={1.75} aria-hidden="true" />
              </Button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
