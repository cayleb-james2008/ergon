/** A company-memory line written for agents, not people: the screens show the imported data itself instead. */
export const agentOnly = (content: string) => content.startsWith("[import:");

/** Plain text for a small card: no markdown marks, and a pipe table reads "a · b" per row instead of raw bars. */
export function flatTables(text: string): string {
  return text
    .split("\n")
    .filter((l) => !/^\s*\|[\s:|-]+\|\s*$/.test(l))
    .map((l) => (/^\s*\|.*\|\s*$/.test(l) ? l.trim().slice(1, -1).split("|").map((c) => c.trim()).join(" · ") : l))
    .join("\n")
    .replace(/^\s*(?:#{1,6}|>|[-*•])\s+/gm, "")
    .replace(/\*\*(.+?)\*\*/g, "$1")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/`/g, "");
}
