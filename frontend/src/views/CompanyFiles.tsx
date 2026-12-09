import { useCallback, useEffect, useRef, useState } from "react";
import * as Popover from "@radix-ui/react-popover";
import { Bot, Calculator, ChartColumn, Check, ChevronRight, Database, FilePlus2, Folder, FolderInput, FolderOpen, IdCard, Image, Inbox, Lock, Mail, Receipt, Scale, ShoppingCart, Tag, Trash2, Truck, Undo2, Users, type LucideIcon } from "lucide-react";
import { toast } from "sonner";
import { PinButton } from "@/components/PinButton";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Empty, SectionTitle } from "@/parts";
import { FilePreviewTrigger } from "@/shell/FilePreviewSheet";
import { call, fileUploadBody, MAX_UPLOAD_BYTES } from "@/lib/api";

type CompanyFile = { path: string; name: string; size: number; mtime_ms: number; ext: string; author?: string; mine?: boolean; roles?: string[]; category?: string | null; sorting?: boolean };
type Removed = { path: string; name: string; removed_ms: number; size?: number };
type Table = { source: string; rows: number; category?: string | null; sorting?: boolean; imported_ms?: number };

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
/** Rows a group shows before "Show all". */
const SHOWN = 12;
/** Where something waits for the few seconds before Ergon has filed it. */
const NEW = "Just added";

const size = (n: number) => (n < 1024 ? `${n} B` : n < 1048576 ? `${Math.round(n / 1024)} KB` : `${(n / 1048576).toFixed(1)} MB`);

/** The company's shared drive: files every person and every agent can reach, hosted on the box. */
export function CompanyFiles({ user, query, onCount }: { user?: string; query?: string; onCount?: (n: number) => void }) {
  const [files, setFiles] = useState<CompanyFile[] | null>(null);
  const [tables, setTables] = useState<Table[]>([]);
  const [categories, setCategories] = useState<string[]>([]);
  const [removed, setRemoved] = useState<Removed[]>([]);
  const [own, setQ] = useState("");
  const tries = useRef(0);
  const keep = useRef<{ attr: string; value: string } | null>(null);
  const latest = useRef(0);
  const [wide, setWide] = useState<string[]>([]);
  const q = query ?? own;
  const pick = useRef<HTMLInputElement>(null);

  const load = useCallback(async () => {
    const mine = ++latest.current;
    const r = await call<{ files?: CompanyFile[]; tables?: Table[]; categories?: string[]; removed?: Removed[] }>(`/api/company/files?q=${encodeURIComponent(q.trim())}`);
    if (!r.ok || mine !== latest.current) return; // an older answer arriving late must not undo a newer search
    setFiles(r.data.files ?? []);
    setTables(r.data.tables ?? []);
    setCategories(r.data.categories ?? []);
    setRemoved(r.data.removed ?? []);
  }, [q]);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    if (files) onCount?.(files.length + tables.length);
  }, [files, tables, onCount]);

  // A moved or removed row leaves its place, so the keyboard would lose it: put it on the same file's move button, or on the
  // next row's remove button, or on "Recently removed" when nothing is left.
  useEffect(() => {
    const k = keep.current;
    if (!k) return;
    keep.current = null;
    const at = [...document.querySelectorAll<HTMLElement>(`[${k.attr}]`)].find((b) => b.getAttribute(k.attr) === k.value) ?? document.querySelector<HTMLElement>('[data-testid="company-files-removed"] > summary');
    at?.focus();
  }, [files, tables]);

  // Ergon files new arrivals within seconds (a busy AI can take minutes): look again, soon at first and then more slowly,
  // until nothing waits and nothing is still only a first guess by name.
  const waiting = (files ?? []).some((f) => !f.category || f.sorting) || tables.some((t) => !t.category || t.sorting);
  useEffect(() => {
    if (!waiting || tries.current > 80) return;
    const t = setTimeout(() => void load(), tries.current++ < 20 ? 3000 : 15000);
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
    keep.current = { attr: "data-move", value: label };
    await load();
  };

  // A put-back file returns with its saver, who can see it and its category; Ergon only re-files what had none.
  const putBack = async (name: string, path: string, removed_ms: number) => {
    tries.current = 0;
    const r = await call<{ name?: string }>("/api/company/files/restore", { method: "POST", body: { path, removed_ms } });
    if (r.ok) toast.success(r.data.name && r.data.name !== name ? `${name} is back as ${r.data.name}.` : `${name} is back.`);
    else toast.error(r.error || `Could not put ${name} back.`);
    await load();
  };

  // No question first: a removed file is kept for 30 days, so the toast carries the one-click undo.
  const remove = async (f: CompanyFile, byKeyboard: boolean) => {
    const r = await call<{ removed?: Removed }>(`/api/company/files?path=${encodeURIComponent(f.path)}`, { method: "DELETE" });
    const gone = r.ok ? r.data.removed : undefined;
    if (r.ok) toast.success(`${f.name} was removed.`, { duration: 10000, action: gone ? { label: "Undo", onClick: () => void putBack(f.name, f.path, gone.removed_ms) } : undefined });
    else toast.error(r.error || "Could not remove that.");
    if (byKeyboard) {
      // The keyboard moves to the row that slides up into this one's place (or the one above when it was last).
      const shown = groups.flatMap((g) => g.files.slice(0, wide.includes(g.name) ? undefined : SHOWN));
      const at = shown.findIndex((x) => x.path === f.path);
      keep.current = { attr: "data-remove", value: (shown[at + 1] ?? shown[at - 1])?.path ?? "" };
    }
    await load();
  };

  const known = new Set(categories);
  const into = (c?: string | null) => (c && known.has(c) ? c : NEW);
  const groups = [...categories, NEW]
    .map((name) => ({ name, files: (files ?? []).filter((f) => into(f.category) === name), tables: tables.filter((t) => into(t.category) === name) }))
    .filter((g) => g.files.length + g.tables.length > 0);
  const total = (files?.length ?? 0) + tables.length;

  // Inside the Library, a search with no file hit says so once, there; no empty heading here.
  if (query !== undefined && q && files && total === 0) return null;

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
            <details key={g.name} open className="group" data-testid="company-files-group">
              <summary className="flex cursor-pointer list-none items-center gap-1 rounded-lg [&::-webkit-details-marker]:hidden">
                <ChevronRight className="size-4 shrink-0 text-icon transition-transform duration-(--dur-press) ease-(--ease-house) group-open:rotate-90 motion-reduce:transition-none" strokeWidth={1.75} aria-hidden="true" />
                <SectionTitle icon={g.name === NEW ? Inbox : (ICONS[g.name] ?? Folder)} title={g.name} count={g.files.length + g.tables.length} as="h3" />
              </summary>
              <ul className="mt-2.5 divide-y divide-hairline rounded-xl border border-hairline bg-surface">
                {g.files.slice(0, wide.includes(g.name) ? undefined : SHOWN).map((f) => (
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
                                  {f.mine ? `You and ${f.roles.join(", ")}` : `${f.roles.join(", ")} only`}
                                </span>
                              )}
                            </span>
                            <span className="whitespace-normal break-words text-sm tabular-nums text-ink-2 sm:truncate">
                              {f.path.includes("/") ? `${f.path.slice(0, f.path.lastIndexOf("/"))} · ` : ""}
                              {size(f.size)} · {new Date(f.mtime_ms).toLocaleDateString()}
                            </span>
                          </span>
                        }
                      />
                    </div>
                    <PinButton user={user} pin={{ kind: "file", id: f.path, name: f.name, path: f.path, ext: f.ext }} />
                    <MoveTo label={f.name} now={f.category} categories={categories} onPick={(c) => void move({ path: f.path }, f.name, c)} />
                    <Button variant="ghost" size="sm" aria-label={`Remove ${f.name}`} onClick={(e) => void remove(f, e.detail === 0)} data-remove={f.path}>
                      <Trash2 className="size-4 text-icon" strokeWidth={1.75} aria-hidden="true" />
                    </Button>
                  </li>
                ))}
                {g.tables.slice(0, wide.includes(g.name) ? undefined : Math.max(0, SHOWN - g.files.length)).map((t) => (
                  <li key={`table:${t.source}`} className="flex items-center gap-2 pr-2">
                    <span className="flex min-h-14 min-w-0 flex-1 flex-col justify-center px-4 py-2">
                      <span className="flex items-center gap-2 text-ui font-medium text-ink">
                        <Database className="size-4 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
                        <span className="min-w-0 whitespace-normal break-words sm:truncate">{t.source}</span>
                      </span>
                      <span className="whitespace-normal break-words text-sm tabular-nums text-ink-2 sm:truncate">
                        Table in the company database · {t.rows.toLocaleString()} {t.rows === 1 ? "row" : "rows"}
                        {t.imported_ms ? ` · ${new Date(t.imported_ms).toLocaleDateString()}` : ""}
                      </span>
                    </span>
                    <MoveTo label={t.source} now={t.category} categories={categories} onPick={(c) => void move({ table: t.source }, t.source, c)} />
                  </li>
                ))}
              </ul>
              {g.files.length + g.tables.length > SHOWN && !wide.includes(g.name) && (
                <Button variant="ghost" size="sm" className="mt-1 text-ink-2" onClick={() => setWide([...wide, g.name])}>
                  Show all {g.files.length + g.tables.length}
                </Button>
              )}
            </details>
          ))}
        </div>
      )}
      {removed.length > 0 && !q && (
        <details className="group mt-2" data-testid="company-files-removed" onToggle={(e) => e.currentTarget.open && e.currentTarget.scrollIntoView({ block: "nearest", behavior: "smooth" })}>
          <summary className="flex cursor-pointer list-none items-center gap-1 rounded-lg [&::-webkit-details-marker]:hidden">
            <ChevronRight className="size-4 shrink-0 text-icon transition-transform duration-(--dur-press) ease-(--ease-house) group-open:rotate-90 motion-reduce:transition-none" strokeWidth={1.75} aria-hidden="true" />
            <SectionTitle icon={Undo2} title="Recently removed" count={removed.length} as="h3" />
          </summary>
          <ul className="mt-2.5 divide-y divide-hairline rounded-xl border border-hairline bg-surface">
            {removed.map((f) => (
              <li key={`${f.path}:${f.removed_ms}`} className="flex items-center gap-2 py-2 pl-4 pr-2">
                <span className="flex min-w-0 flex-1 flex-col">
                  <span className="whitespace-normal break-words text-ui font-medium text-ink sm:truncate">{f.name}</span>
                  <span className="text-sm tabular-nums text-ink-2">Removed {new Date(f.removed_ms).toLocaleDateString()} · kept for 30 days</span>
                </span>
                <Button variant="outline" size="sm" aria-label={`Put back ${f.name}`} onClick={() => void putBack(f.name, f.path, f.removed_ms)}>
                  <Undo2 className="size-4" strokeWidth={1.75} aria-hidden="true" />
                  Put back
                </Button>
              </li>
            ))}
          </ul>
        </details>
      )}
    </section>
  );
}

/** Move to another category: a quiet icon that opens a short list. "Let Ergon decide" hands it back to Ergon. */
function MoveTo({ label, now, categories, onPick }: { label: string; now?: string | null; categories: string[]; onPick: (category: string) => void }) {
  const [open, setOpen] = useState(false);
  const pick = (c: string) => {
    setOpen(false);
    onPick(c);
  };
  const row = "tactile-control flex min-h-9 w-full items-center gap-2 rounded-lg px-2.5 text-left text-ui text-ink hover:bg-board focus-visible:bg-board focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring";
  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Popover.Trigger asChild>
        <Button variant="ghost" size="sm" aria-label={`Move ${label} to another category`} title="Move to another category" data-move={label}>
          <FolderInput className="size-4 text-icon" strokeWidth={1.75} aria-hidden="true" />
        </Button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content side="left" align="center" sideOffset={6} collisionPadding={8} className="z-50 max-h-[var(--radix-popover-content-available-height)] w-64 overflow-y-auto rounded-xl border border-hairline bg-surface p-1 shadow-lift"
          onKeyDown={(e) => {
            if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
            const items = [...e.currentTarget.querySelectorAll<HTMLButtonElement>("button")];
            const at = items.indexOf(document.activeElement as HTMLButtonElement);
            items[(at + (e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length]?.focus();
            e.preventDefault();
          }}>
          <p className="px-2.5 py-1 text-sm text-ink-2">Move to</p>
          {categories.map((c) => {
            const Icon = ICONS[c] ?? Folder;
            return (
              <button key={c} type="button" className={row} onClick={() => pick(c)}>
                <Icon className="size-4 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
                <span className="min-w-0 flex-1 truncate">{c}</span>
                {c === now && <Check className="size-4 shrink-0 text-icon" strokeWidth={1.75} aria-label="Current category" />}
              </button>
            );
          })}
          <button type="button" className={`${row} mt-1 border-t border-hairline`} onClick={() => pick("auto")}>
            <Bot className="size-4 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
            Let Ergon decide
          </button>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
