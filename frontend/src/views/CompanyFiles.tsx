import { useCallback, useEffect, useRef, useState } from "react";
import { Calculator, ChartColumn, ChevronRight, Database, FilePlus2, Folder, FolderInput, FolderOpen, IdCard, Image, Inbox, Lock, Mail, Receipt, Scale, ShoppingCart, Tag, Trash2, Truck, Users, type LucideIcon } from "lucide-react";
import { toast } from "sonner";
import { PinButton } from "@/components/PinButton";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Empty, SectionTitle } from "@/parts";
import { FilePreviewTrigger } from "@/shell/FilePreviewSheet";
import { call, fileUploadBody, MAX_UPLOAD_BYTES } from "@/lib/api";

type CompanyFile = { path: string; name: string; size: number; mtime_ms: number; ext: string; author?: string; roles?: string[]; category?: string | null };
type Table = { source: string; rows: number; category?: string | null; imported_ms?: number };

/** Each category's picture; Ergon sends the names, so a new category just falls back to a folder. */
const ICONS: Record<string, LucideIcon> = {
  "Customers & contacts": Users,
  "Quotes & estimates": Calculator,
  "Orders & purchasing": ShoppingCart,
  "Invoices & payments": Receipt,
  "Contracts & legal": Scale,
  "Products & prices": Tag,
  "Inventory & shipping": Truck,
  "People & HR": IdCard,
  "Emails & messages": Mail,
  "Reports & notes": ChartColumn,
  "Drawings & photos": Image,
};
/** Where something waits for the few seconds before Ergon has filed it. */
const NEW = "Just added";

const size = (n: number) => (n < 1024 ? `${n} B` : n < 1048576 ? `${Math.round(n / 1024)} KB` : `${(n / 1048576).toFixed(1)} MB`);

/** The company's shared drive: files every person and every agent can reach, hosted on the box. */
export function CompanyFiles({ user, query }: { user?: string; query?: string }) {
  const [files, setFiles] = useState<CompanyFile[] | null>(null);
  const [tables, setTables] = useState<Table[]>([]);
  const [categories, setCategories] = useState<string[]>([]);
  const [own, setQ] = useState("");
  const tries = useRef(0);
  const q = query ?? own;
  const pick = useRef<HTMLInputElement>(null);

  const load = useCallback(async () => {
    const r = await call<{ files?: CompanyFile[]; tables?: Table[]; categories?: string[] }>(`/api/company/files?q=${encodeURIComponent(q.trim())}`);
    if (!r.ok) return;
    setFiles(r.data.files ?? []);
    setTables(r.data.tables ?? []);
    setCategories(r.data.categories ?? []);
  }, [q]);

  useEffect(() => {
    void load();
  }, [load]);

  // Ergon files new arrivals within seconds: look again until nothing waits (for about two minutes).
  const waiting = (files ?? []).some((f) => !f.category) || tables.some((t) => !t.category);
  useEffect(() => {
    if (!waiting || tries.current++ > 40) return;
    const t = setTimeout(() => void load(), 3000);
    return () => clearTimeout(t);
  }, [waiting, files, tables, load]);

  const add = async (list: FileList | null) => {
    tries.current = 0;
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

  const move = async (to: { path?: string; table?: string }, label: string, pick: string) => {
    tries.current = 0;
    const r = await call("/api/company/files/category", { method: "POST", body: { ...to, category: pick === "auto" ? "" : pick } });
    if (r.ok) toast.success(pick === "auto" ? `${label} will be sorted again.` : `${label} is now under ${pick}.`);
    else toast.error(r.error || `Could not move ${label}.`);
    await load();
  };

  const remove = async (f: CompanyFile) => {
    const r = await call(`/api/company/files?path=${encodeURIComponent(f.path)}`, { method: "DELETE" });
    if (r.ok) toast.success(`${f.name} was removed.`);
    else toast.error(r.error || "Could not remove that.");
    await load();
  };

  const known = new Set(categories);
  const into = (c?: string | null) => (c && known.has(c) ? c : NEW);
  const groups = [...categories, NEW]
    .map((name) => ({ name, files: (files ?? []).filter((f) => into(f.category) === name), tables: tables.filter((t) => into(t.category) === name) }))
    .filter((g) => g.files.length + g.tables.length > 0);
  const total = (files?.length ?? 0) + tables.length;

  return (
    <section aria-label="Company files" className="flex flex-col gap-2.5">
      <SectionTitle
        icon={FolderOpen}
        title="Company files"
        count={total}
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
      {query === undefined && (total > 6 || q) ? (
        <Input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Find a file" aria-label="Find a company file" />
      ) : null}
      {files && files.length + tables.length === 0 ? (
        <Empty icon={FolderOpen} title={q ? "No file matches" : "No company files yet"} description="Price lists, templates and finished work that you or your agents save for everyone show up here, sorted by what they are." />
      ) : (
        <div className="flex flex-col gap-4" data-testid="company-files">
          {groups.map((g) => (
            <details key={g.name} open={total <= 24 || !!q} className="group" data-testid="company-files-group">
              <summary className="flex cursor-pointer list-none items-center gap-1 rounded-lg [&::-webkit-details-marker]:hidden">
                <ChevronRight className="size-4 shrink-0 text-icon transition-transform group-open:rotate-90 motion-reduce:transition-none" strokeWidth={1.75} aria-hidden="true" />
                <SectionTitle icon={g.name === NEW ? Inbox : (ICONS[g.name] ?? Folder)} title={g.name} count={g.files.length + g.tables.length} as="h3" />
              </summary>
              <ul className="mt-2.5 divide-y divide-hairline rounded-xl border border-hairline bg-surface">
                {g.files.map((f) => (
                  <li key={f.path} className="flex items-center gap-2 pr-2">
                    <div className="min-w-0 flex-1">
                      <FilePreviewTrigger
                        company
                        file={f}
                        row={
                          <span className="flex min-h-14 w-full flex-col justify-center rounded-lg px-4 py-2 text-left hover:bg-board">
                            <span className="flex items-center gap-2 text-ui font-medium text-ink">
                              <span className="min-w-0 whitespace-normal break-words sm:truncate">{f.name}</span>
                              {f.roles && f.roles.length > 0 && (
                                <span className="inline-flex shrink-0 items-center gap-1 text-sm font-normal text-ink-2">
                                  <Lock className="size-3.5" strokeWidth={1.75} aria-hidden="true" />
                                  {f.roles.join(", ")} only
                                </span>
                              )}
                            </span>
                            <span className="whitespace-normal break-words text-sm text-ink-2 sm:truncate">
                              {f.path.includes("/") ? `${f.path.slice(0, f.path.lastIndexOf("/"))} · ` : ""}
                              {size(f.size)} · {new Date(f.mtime_ms).toLocaleDateString()}
                            </span>
                          </span>
                        }
                      />
                    </div>
                    <PinButton user={user} pin={{ kind: "file", id: f.path, name: f.name, path: f.path, ext: f.ext }} />
                    <MoveTo label={f.name} now={f.category} categories={categories} onPick={(c) => void move({ path: f.path }, f.name, c)} />
                    <Button variant="ghost" size="sm" aria-label={`Remove ${f.name}`} onClick={() => void remove(f)}>
                      <Trash2 className="size-4 text-icon" strokeWidth={1.75} aria-hidden="true" />
                    </Button>
                  </li>
                ))}
                {g.tables.map((t) => (
                  <li key={`table:${t.source}`} className="flex items-center gap-2 pr-2">
                    <span className="flex min-h-14 min-w-0 flex-1 flex-col justify-center px-4 py-2">
                      <span className="flex items-center gap-2 text-ui font-medium text-ink">
                        <Database className="size-4 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
                        <span className="min-w-0 whitespace-normal break-words sm:truncate">{t.source}</span>
                      </span>
                      <span className="whitespace-normal break-words text-sm text-ink-2 sm:truncate">
                        Table in the company database · {t.rows.toLocaleString()} {t.rows === 1 ? "row" : "rows"}
                        {t.imported_ms ? ` · ${new Date(t.imported_ms).toLocaleDateString()}` : ""}
                      </span>
                    </span>
                    <MoveTo label={t.source} now={t.category} categories={categories} onPick={(c) => void move({ table: t.source }, t.source, c)} />
                  </li>
                ))}
              </ul>
            </details>
          ))}
        </div>
      )}
    </section>
  );
}

/** Move to another category: a quiet icon that opens the device's own list, so it works the same with a mouse or a thumb. "Let Ergon decide" hands it back. */
function MoveTo({ label, now, categories, onPick }: { label: string; now?: string | null; categories: string[]; onPick: (category: string) => void }) {
  return (
    <span className="relative inline-flex h-8 items-center rounded-lg px-2.5 text-icon focus-within:outline-2 focus-within:outline-offset-2 focus-within:outline-ring hover:bg-board sm:h-7">
      <FolderInput className="size-4" strokeWidth={1.75} aria-hidden="true" />
      <select aria-label={`Move ${label} to another category`} value={now ?? ""} onChange={(e) => onPick(e.target.value)} className="absolute inset-0 size-full cursor-pointer opacity-0 pointer-coarse:-inset-x-1 pointer-coarse:-inset-y-2 pointer-coarse:w-11 pointer-coarse:h-12">
        {!now && <option value="" disabled>Choose a category</option>}
        {categories.map((c) => (
          <option key={c} value={c}>{c}</option>
        ))}
        <option value="auto">Let Ergon decide</option>
      </select>
    </span>
  );
}
