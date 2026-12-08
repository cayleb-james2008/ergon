import { Fragment, type ReactNode } from "react";
import { inline, Prose } from "@/components/Prose";
import { diffLines, diffWords, pairEdits, type Edit, type Part } from "@/lib/textdiff";
import { cn } from "@/lib/utils";

export const INS = "bg-dot-green/15 underline decoration-dot-green decoration-2 underline-offset-2";
export const DEL = "mr-1 bg-dot-red/10 line-through decoration-dot-red decoration-2";

/** Words with their edits marked inside them: what was added is underlined, what went is struck through. */
export function Marked({ parts }: { parts: Part[] }) {
  return (
    <>
      {parts.map((p, i) =>
        p.mark === "same" ? <Fragment key={i}>{inline(p.text)}</Fragment> : p.mark === "add" ? <ins key={i} className={INS}>{p.text}</ins> : <del key={i} className={DEL}>{p.text}</del>,
      )}
    </>
  );
}

type Shape = { kind: "heading"; level: number; body: string } | { kind: "item"; body: string } | { kind: "row"; cells: string[] } | { kind: "rule" } | { kind: "p"; body: string };
const shapeOf = (line: string): Shape => {
  const h = line.match(/^(#{1,6})\s+(.+?)(?:\s+#+)?\s*$/);
  if (h) return { kind: "heading", level: h[1].length, body: h[2] };
  const li = line.match(/^\s*(?:[-*]|\d+[.)])\s+(.*)$/);
  if (li) return { kind: "item", body: li[1] };
  if (/^\s*\|.*\|\s*$/.test(line)) {
    const cells = line.trim().slice(1, -1).split("|").map((c) => c.trim());
    return cells.every((c) => /^:?-{2,}:?$/.test(c)) ? { kind: "rule" } : { kind: "row", cells };
  }
  return { kind: "p", body: line };
};

/** A changed line is compared as plain words: a bold mark would be split by the edit and show as stray asterisks. */
const plain = (s: string) => s.replace(/\*\*(.+?)\*\*/g, "$1").replace(/(^|[^*])\*([^*\s][^*]*)\*/g, "$1$2");

/** One line as it reads in the page: `parts` carry the edits, or null when it is untouched/added/removed whole. */
type Line = { shape: Shape; mark: "same" | "add" | "del" | "edit"; parts?: Part[]; cells?: Part[][] };
function lineOf(e: Edit): Line[] {
  if (e.mark !== "edit") return [{ shape: shapeOf(e.text), mark: e.mark }];
  const [b, a] = [shapeOf(e.before), shapeOf(e.after)];
  if (b.kind === "row" && a.kind === "row") {
    const n = Math.max(b.cells.length, a.cells.length);
    return [{ shape: a, mark: "edit", cells: Array.from({ length: n }, (_, i) => diffWords(plain(b.cells[i] ?? ""), plain(a.cells[i] ?? ""))) }];
  }
  if (b.kind === a.kind && "body" in b && "body" in a) return [{ shape: a, mark: "edit", parts: diffWords(plain(b.body), plain(a.body)) }];
  return [{ shape: b, mark: "del" }, { shape: a, mark: "add" }];
}

const BAR = { same: "", add: "bg-dot-green/15", del: "bg-dot-red/10 line-through decoration-dot-red decoration-2", edit: "" } as const;
/** A changed line gets a bar in the margin, and is where the page scrolls to. */
const GUTTER = "-ml-3.5 border-l-2 border-dot-green pl-3";
const touched = (l: Line) => (l.mark !== "same" ? { "data-change": "" } : {});
const text = (s: Shape) => ("body" in s ? s.body : "");
const body = (l: Line): ReactNode => (l.parts ? <Marked parts={l.parts} /> : inline(text(l.shape)));
const headingClass = (level: number) => (level <= 2 ? "pt-1 text-[18px] font-medium leading-7 text-ink" : "pt-0.5 text-ui font-medium text-ink");

/** A paragraph, list or table with something changed in it, drawn with the changes inside. */
function Changed({ lines }: { lines: Line[] }) {
  const out: ReactNode[] = [];
  for (let i = 0; i < lines.length; ) {
    const l = lines[i];
    if (l.shape.kind === "row" || l.shape.kind === "rule") {
      const run = [];
      while (i < lines.length && (lines[i].shape.kind === "row" || lines[i].shape.kind === "rule")) run.push(lines[i++]);
      const head = run[0].shape.kind === "row" && run[1]?.shape.kind === "rule" ? run[0] : null;
      const rows = run.filter((r) => r.shape.kind === "row" && r !== head);
      const cell = (r: Line, c: number) => (r.cells ? <Marked parts={r.cells[c]} /> : inline((r.shape as { cells: string[] }).cells[c] ?? ""));
      const width = Math.max(...run.map((r) => (r.shape.kind === "row" ? (r.cells ? r.cells.length : r.shape.cells.length) : 0)));
      out.push(
        <div key={out.length} className="max-w-full overflow-x-auto rounded-lg border border-hairline">
          <table className="w-full border-collapse text-left text-sm">
            {head && <thead className="bg-board"><tr>{Array.from({ length: width }, (_, c) => <th key={c} className="px-3 py-1.5 font-medium">{cell(head, c)}</th>)}</tr></thead>}
            <tbody>{rows.map((r, n) => <tr key={n} {...touched(r)} className={cn("border-t border-hairline", BAR[r.mark])}>{Array.from({ length: width }, (_, c) => <td key={c} className="px-3 py-1.5 align-top">{cell(r, c)}</td>)}</tr>)}</tbody>
          </table>
        </div>,
      );
    } else if (l.shape.kind === "item") {
      const run = [];
      while (i < lines.length && lines[i].shape.kind === "item") run.push(lines[i++]);
      out.push(<ul key={out.length} className="flex list-disc flex-col gap-1 pl-5">{run.map((r, n) => <li key={n} {...touched(r)} className={BAR[r.mark]}>{body(r)}</li>)}</ul>);
    } else {
      i++;
      out.push(
        l.shape.kind === "heading"
          ? <p key={out.length} role="heading" aria-level={Math.min(6, l.shape.level + 2)} {...touched(l)} className={cn(headingClass(l.shape.level), l.mark !== "same" && GUTTER, BAR[l.mark])}>{body(l)}</p>
          : <p key={out.length} {...touched(l)} className={cn("whitespace-pre-wrap", l.mark !== "same" && GUTTER, BAR[l.mark])}>{body(l)}</p>,
      );
    }
  }
  return <>{out}</>;
}

/** The document as a page. With `base` (how it was before) every edit is marked in place, Google Docs style. */
export function DocPage({ text: now, base }: { text: string; base: string | null }) {
  const edits = pairEdits(base === null ? now.split("\n").map((t) => ({ mark: "same" as const, text: t })) : diffLines(base, now));
  // Paragraphs, lists and tables are the blocks between blank lines.
  const blocks: Edit[][] = [[]];
  for (const e of edits) {
    const blank = e.mark === "edit" ? !e.after.trim() : !e.text.trim();
    if (blank) { if (blocks[blocks.length - 1].length) blocks.push([]); } else blocks[blocks.length - 1].push(e);
  }
  return (
    <article className="mx-auto flex w-full max-w-[760px] flex-col gap-4 text-[15px] leading-6 text-ink">
      {blocks.filter((b) => b.length).map((b, n) => {
        return b.some((e) => e.mark !== "same") ? (
          <div key={n} className="flex flex-col gap-1.5"><Changed lines={b.flatMap(lineOf)} /></div>
        ) : (
          <Prose key={n} text={b.map((e) => (e.mark === "edit" ? e.after : e.text)).join("\n")} headings />
        );
      })}
    </article>
  );
}
