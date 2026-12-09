import type { ReactNode } from "react";

// Chat answers arrive as plain text with light markdown: paragraphs, "- " / "1." lists, **bold** and `file names`. Anything else shows as written.
// `file names` in backticks show as a quiet file-name chip, never with the marks.
const code = (t: string): ReactNode[] =>
  t.split(/`([^`\n]+)`/g).map((part, i) => (i % 2 ? <code key={i} className="rounded bg-board px-1 font-mono text-[0.9em]">{part}</code> : part));
const bold = (t: string): ReactNode[] =>
  t.split(/\*\*(.+?)\*\*/g).map((part, i) => (i % 2 ? <strong key={i} className="font-medium">{code(part)}</strong> : code(part)));

/** `**bold**` and `file names` inside one line. */
export const inline = bold;

/** `headings`: lines starting with # are headings (a document being read); in chat they stay as written. */
export function Prose({ text, headings = false }: { text: string; headings?: boolean }) {
  const blocks: ReactNode[] = [];
  let list: { ordered: boolean; start: number; items: string[] } | null = null;
  const flush = () => {
    if (!list) return;
    const Tag = list.ordered ? "ol" : "ul";
    blocks.push(
      <Tag key={blocks.length} {...(list.ordered ? { start: list.start } : {})} className={`${list.ordered ? "list-decimal" : "list-disc"} flex max-w-[65ch] flex-col gap-1 pl-5`}>
        {list.items.map((it, i) => <li key={i}>{bold(it)}</li>)}
      </Tag>,
    );
    list = null;
  };
  let table: string[][] = [];
  const endTable = () => {
    if (!table.length) return;
    const [head, ...body] = table;
    blocks.push(
      <div key={blocks.length} className="max-w-full overflow-x-auto rounded-lg border border-hairline">
        <table className="w-full border-collapse text-left text-sm">
          <thead className="bg-board"><tr>{head.map((c, i) => <th key={i} className="px-3 py-1.5 font-medium">{bold(c)}</th>)}</tr></thead>
          <tbody>{body.map((r, i) => <tr key={i} className="border-t border-hairline">{r.map((c, j) => <td key={j} className="px-3 py-1.5 align-top">{bold(c)}</td>)}</tr>)}</tbody>
        </table>
      </div>,
    );
    table = [];
  };
  let para: string[] = [];
  const endPara = () => {
    // The "From: ..." line Ergon adds at the end of an answer: where its facts came from.
    const source = para.length === 1 && para[0].startsWith("From: ");
    if (para.length) blocks.push(<p key={blocks.length} className={source ? "text-xs text-ink-2" : "max-w-[65ch] whitespace-pre-wrap"}>{bold(para.join("\n"))}</p>);
    para = [];
  };
  for (const line of text.split("\n")) {
    const head = headings ? line.match(/^(#{1,6})\s+(.+?)(?:\s+#+)?\s*$/) : null;
    if (head) {
      flush();
      endPara();
      endTable();
      blocks.push(<p key={blocks.length} role="heading" aria-level={Math.min(6, head[1].length + 2)} className={head[1].length <= 2 ? "pt-1 text-[18px] font-medium leading-7 text-ink" : "pt-0.5 text-ui font-medium text-ink"}>{bold(head[2])}</p>);
      continue;
    }
    if (/^\s*\|.*\|\s*$/.test(line)) {
      flush();
      endPara();
      const cells = line.trim().slice(1, -1).split("|").map((c) => c.trim());
      if (!cells.every((c) => /^:?-{2,}:?$/.test(c))) table.push(cells);
      continue;
    }
    endTable();
    const m = line.match(/^\s*(?:([-*•])|(\d+)[.)])\s+(.*)$/);
    if (m) {
      endPara();
      const ordered = !m[1];
      if (list && list.ordered !== ordered) flush();
      list ??= { ordered, start: Number(m[2]) || 1, items: [] }; // a blank line between items starts a new list: keep the number the writer gave
      list.items.push(ordered ? m[3].replace(/^\d+[.)]\s+/, "") : m[3]); // a model that numbers its own item ("1. 1. Foo") would show the number twice
    } else if (!line.trim()) {
      flush();
      endPara();
    } else {
      flush();
      para.push(line);
    }
  }
  flush();
  endPara();
  endTable();
  return <div className="flex flex-col gap-3">{blocks}</div>;
}
