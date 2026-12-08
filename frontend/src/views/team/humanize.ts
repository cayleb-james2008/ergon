// Plain-English text for a helper's work, after Fleet's humanize.ts.
import { scrubUserText, type SwarmBoardMessage, type SwarmMember } from "@/lib/v050";

const TOOL_PHRASES: Array<[RegExp, (target: string) => string]> = [
  [/read_file|list_dir|search_files/, (t) => (t ? `Reading ${t}` : "Reading files")],
  [/write_file|patch_file|write_document|make_spreadsheet|export_file/, (t) => (t ? `Writing ${t}` : "Writing a file")],
  [/board/, () => "Checking the warehouse board"],
  [/company_files/, () => "Looking through the company files"],
  [/query_company_db/, () => "Looking through the company records"],
  [/swarm_wait/, () => "Waiting for teammates"],
  [/post_message/, () => "Reporting to the team"],
  [/read_board/, () => "Reading the team's updates"],
  [/fetch_url|research/, () => "Looking something up"],
];

export function describeWork(m: Pick<SwarmMember, "state" | "current_tool" | "current_target" | "last_error">): string {
  // A helper that failed must not read as finished or idle (Fleet's attention rule).
  if (m.last_error && m.state !== "working" && m.state !== "killed")
    return /resource_exhausted|quota|\b429\b|exhausted your capacity|rate.?limit/i.test(m.last_error) ? "Stopped: the AI was too busy or the plan is used up" : "Hit a problem on its last step";
  if (m.state === "stopped" || m.state === "killed" || m.state === "done") return "Finished";
  if (m.state !== "working") return "Standing by";
  const tool = m.current_tool || "";
  const target = scrubUserText(m.current_target || "").split("/").pop() || "";
  for (const [re, phrase] of TOOL_PHRASES) if (re.test(tool)) return phrase(target);
  return tool ? "Working on it" : "Thinking";
}

export function timeAgo(ms?: number): string {
  if (!ms) return "";
  const s = Math.round((Date.now() - ms) / 1000);
  if (s < 45) return "just now";
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  return `${Math.round(s / 86400)} d ago`;
}

/** Board text as a person reads it: no @mentions up front, no status tags, no code. */
export function cleanUpdate(text: string): string {
  return scrubUserText(text || "")
    .replace(/^(?:Re\s+#\d+\s*[:,-]\s*)/i, "")
    .replace(/^@(?:all|[a-z0-9_-]+)\s+/i, "")
    .replace(/^\[(?:done|verified|blocked|status|info)\]\s*/i, "")
    .replace(/```[\s\S]*?```/g, "")
    .replace(/\*\*([^*]+)\*\*/g, "$1")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

/** A result, a question, or a hand-off: what a person wants from the feed. */
export function isKeyUpdate(m: SwarmBoardMessage): boolean {
  return /result|handoff|question/.test(m.kind) || /\[(done|verified|blocked)\]|finished:/i.test(m.text);
}
