import { diffSeq, diffWords, pairEdits } from "@/lib/textdiff";
import { cn } from "@/lib/utils";
import { parseTable } from "./kinds";
import { DEL, INS } from "./DocPage";

const letters = (n: number) => { let s = ""; for (let i = n + 1; i > 0; i = Math.floor((i - 1) / 26)) s = String.fromCharCode(65 + ((i - 1) % 26)) + s; return s; };
const NUMBER = /^[-+($€£]*[\d,]+(\.\d+)?%?\)?$/;

type Row = { mark: "same" | "add" | "del" | "edit"; cells: string[]; was?: string[] };

/** A comma separated file as a sheet: column letters, row numbers, and every changed row or cell marked. */
export function SheetGrid({ text, base, path }: { text: string; base: string | null; path: string }) {
  const now = parseTable(text, path);
  const was = base === null ? null : parseTable(base, path);
  const rows: Row[] = was
    ? pairEdits(diffSeq(was.map((r) => JSON.stringify(r)), now.map((r) => JSON.stringify(r)))).map((e): Row =>
        e.mark === "edit" ? { mark: "edit", cells: JSON.parse(e.after), was: JSON.parse(e.before) } : { mark: e.mark, cells: JSON.parse(e.text) })
    : now.map((cells) => ({ mark: "same" as const, cells }));
  const width = Math.max(1, ...rows.map((r) => Math.max(r.cells.length, r.was?.length ?? 0)));
  let n = 0;
  return (
    <div className="max-w-full overflow-auto rounded-lg border border-hairline bg-surface">
      <table className="w-full border-collapse text-left text-sm tabular-nums">
        <thead className="sticky top-0 z-10 bg-board">
          <tr>
            <th className="w-10 border-b border-r border-hairline px-2 py-1" aria-hidden="true" />
            {Array.from({ length: width }, (_, c) => <th key={c} scope="col" className="min-w-24 border-b border-r border-hairline px-3 py-1 text-center text-xs font-normal text-ink-2">{letters(c)}</th>)}
          </tr>
        </thead>
        <tbody>
          {rows.map((r, i) => {
            if (r.mark !== "del") n++;
            return (
              <tr key={i} data-change={r.mark !== "same" || undefined} className={cn(r.mark === "add" && "bg-dot-green/15", r.mark === "del" && "bg-dot-red/10 line-through decoration-dot-red decoration-2")}>
                <th scope="row" className="border-b border-r border-hairline bg-board px-2 py-1.5 text-center text-xs font-normal text-ink-2">{r.mark === "del" ? "−" : n}</th>
                {Array.from({ length: width }, (_, c) => {
                  const [value, old] = [r.cells[c] ?? "", r.was?.[c] ?? ""];
                  const changed = r.mark === "edit" && value !== old;
                  return (
                    <td key={c} className={cn("border-b border-r border-hairline px-3 py-1.5 align-top", NUMBER.test(value.trim()) && "text-right", i === 0 && "font-medium", changed && "bg-dot-green/15")}>
                      {changed ? (old ? diffWords(old, value).map((p, k) => (p.mark === "same" ? <span key={k}>{p.text}</span> : p.mark === "add" ? <ins key={k} className={INS}>{p.text}</ins> : <del key={k} className={DEL}>{p.text}</del>)) : <ins className={INS}>{value}</ins>) : value}
                    </td>
                  );
                })}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
