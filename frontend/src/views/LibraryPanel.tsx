import { useCallback, useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { SegmentedControl, SegmentedControlItem } from "@/components/ui/segmented-control";
import { Illo } from "@/components/illos/Illo";
import { installSuiteItem, listLibrary, type LibraryEntry } from "@/lib/api";

const KIND = { skill: "Skill", subagent: "Helper", app: "One-tap task", tool: "Tool" } as const;
const ORIGIN = {
  baseline: { label: "Baseline", variant: "secondary" },
  improved: { label: "Improved", variant: "info" },
  learned: { label: "Learned", variant: "success" },
} as const;
type Filter = "all" | LibraryEntry["origin"];

/** The company library: what every agent starts with, and what agents have added or improved since. */
export function LibraryPanel() {
  const [items, setItems] = useState<LibraryEntry[] | null>(null);
  const [filter, setFilter] = useState<Filter>("all");
  const [open, setOpen] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const load = useCallback(async () => {
    const res = await listLibrary();
    if (res.ok) setItems(res.data.items);
    else toast.error(res.error || "Could not load the library.");
  }, []);
  useEffect(() => {
    void load();
  }, [load]);

  const count = useMemo(() => {
    const c = { baseline: 0, improved: 0, learned: 0 };
    for (const i of items ?? []) c[i.origin] += 1;
    return c;
  }, [items]);
  // Ergon's own built-in skills go last; what agents learned and the office baseline come first.
  const shown = (items ?? [])
    .filter((i) => filter === "all" || i.origin === filter)
    .sort((a, b) => Number(a.builtin) - Number(b.builtin) || Number(b.origin === "learned") - Number(a.origin === "learned"));

  const add = async (i: LibraryEntry) => {
    setBusy(i.id);
    const res = await installSuiteItem(i.id);
    setBusy(null);
    if (res.ok) toast.success(`${i.name} is in your suite now.`);
    else toast.error(res.error || "Could not add it.");
  };

  return (
    <section className="flex min-w-0 flex-col gap-3" data-testid="library-panel">
      <div>
        <h2 className="text-ui font-medium text-ink">Library</h2>
        <p className="text-xs text-ink-3">
          Skills, helpers and one-tap tasks every agent shares. Baseline ones ship with Ergon. When an agent makes one better or learns a new one, it shows up here marked Improved or Learned.
        </p>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <SegmentedControl size="sm" aria-label="Show">
          {(["all", "baseline", "improved", "learned"] as const).map((f) => (
            <SegmentedControlItem key={f} data-pressed={filter === f ? "" : undefined} aria-pressed={filter === f} onClick={() => setFilter(f)}>
              {f === "all" ? `All ${items?.length ?? 0}` : `${ORIGIN[f].label} ${count[f]}`}
            </SegmentedControlItem>
          ))}
        </SegmentedControl>
      </div>
      {!items ? (
        <p className="text-sm text-ink-3">Loading…</p>
      ) : shown.length === 0 ? (
        <Illo name="team">{filter === "learned" ? "Nothing learned yet. Agents add to this as they work." : "Nothing here."}</Illo>
      ) : (
        <ul className="grid min-w-0 gap-2 lg:grid-cols-2">
          {shown.map((i) => (
            <li key={i.id} className="flex min-w-0 flex-col gap-2 rounded-lg border border-hairline bg-surface p-3 shadow-card" data-testid={`library-${i.id}`}>
              <div className="flex flex-wrap items-start justify-between gap-2">
                <div className="min-w-0">
                  <h3 className="text-sm font-medium text-ink">{i.name}</h3>
                  <p className="text-xs text-ink-3">
                    {KIND[i.kind]} · version {i.version} · {i.author === "ergon" ? "from Ergon" : `by ${i.author}`}
                  </p>
                </div>
                <div className="flex shrink-0 gap-1.5">
                  {i.proof && <Badge variant={i.proof === "built" ? "success" : "warning"}>{i.proof === "built" ? "Built" : "Not yet proven"}</Badge>}
                  <Badge variant={ORIGIN[i.origin].variant}>{ORIGIN[i.origin].label}</Badge>
                </div>
              </div>
              <p className="text-sm text-ink-2">{i.description}</p>
              <div className="flex flex-wrap gap-1.5">
                {!i.builtin && (
                  <Button size="xs" variant="outline" loading={busy === i.id} onClick={() => void add(i)}>
                    Add to my suite
                  </Button>
                )}
                <Button size="xs" variant="outline" onClick={() => setOpen(open === i.id ? null : i.id)}>
                  {open === i.id ? "Hide details" : "See what it does"}
                </Button>
              </div>
              {open === i.id && (
                <pre className="max-h-48 overflow-auto whitespace-pre-wrap rounded-md bg-board p-2 text-xs text-ink-2">
                  {i.instructions || i.template || (i.params.length ? `Takes: ${i.params.join(", ")}` : i.description)}
                </pre>
              )}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
