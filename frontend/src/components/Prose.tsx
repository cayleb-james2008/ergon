import type { ReactNode } from "react";

// Chat answers arrive as plain text with light markdown: paragraphs, "- " / "1." lists and **bold**. Anything else shows as written.
const bold = (t: string): ReactNode[] =>
  t.split(/\*\*(.+?)\*\*/g).map((part, i) => (i % 2 ? <strong key={i} className="font-medium">{part}</strong> : part));

export function Prose({ text }: { text: string }) {
  const blocks: ReactNode[] = [];
  let list: { ordered: boolean; items: string[] } | null = null;
  const flush = () => {
    if (!list) return;
    const Tag = list.ordered ? "ol" : "ul";
    blocks.push(
      <Tag key={blocks.length} className={`${list.ordered ? "list-decimal" : "list-disc"} flex flex-col gap-1 pl-5`}>
        {list.items.map((it, i) => <li key={i}>{bold(it)}</li>)}
      </Tag>,
    );
    list = null;
  };
  let para: string[] = [];
  const endPara = () => {
    if (para.length) blocks.push(<p key={blocks.length} className="whitespace-pre-wrap">{bold(para.join("\n"))}</p>);
    para = [];
  };
  for (const line of text.split("\n")) {
    const m = line.match(/^\s*(?:([-*•])|(\d+)[.)])\s+(.*)$/);
    if (m) {
      endPara();
      const ordered = !m[1];
      if (list && list.ordered !== ordered) flush();
      list ??= { ordered, items: [] };
      list.items.push(m[3]);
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
  return <div className="flex flex-col gap-3">{blocks}</div>;
}
