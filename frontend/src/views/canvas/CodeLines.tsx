import { diffLines } from "@/lib/textdiff";
import { cn } from "@/lib/utils";

/** Anything that is code or data: line numbers, a + or − beside each changed line, removed lines kept in place and struck through. */
export function CodeLines({ text, base }: { text: string; base: string | null }) {
  const parts = base === null ? text.split("\n").map((t) => ({ mark: "same" as const, text: t })) : diffLines(base, text);
  if (parts.at(-1)?.mark === "same" && parts.at(-1)?.text === "") parts.pop(); // the line after the last newline is not a line
  let n = 0;
  return (
    <div className="max-w-full overflow-auto rounded-lg border border-hairline bg-surface py-2 font-mono text-[13px] leading-6 text-ink">
      <ol>
        {parts.map((p, i) => {
          if (p.mark !== "del") n++;
          return (
            <li key={i} data-change={p.mark !== "same" || undefined} className={cn("flex gap-3 px-3 whitespace-pre-wrap break-words", p.mark === "add" && "bg-dot-green/15", p.mark === "del" && "bg-dot-red/10 line-through decoration-dot-red decoration-2")}>
              <span className="w-8 shrink-0 select-none text-right text-xs leading-6 text-ink-2 tabular-nums" aria-hidden="true">{p.mark === "del" ? "" : n}</span>
              <span className="w-3 shrink-0 select-none text-ink-2" aria-hidden="true">{p.mark === "add" ? "+" : p.mark === "del" ? "−" : ""}</span>
              <span className="min-w-0 [overflow-wrap:anywhere]">{p.text || " "}</span>
            </li>
          );
        })}
      </ol>
    </div>
  );
}
