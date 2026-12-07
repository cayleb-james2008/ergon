// Ported from Fleet's rank model and tuned for Ergon: plain roles, no ranks, no crown.
import { Compass, Eye, ListChecks, Search, Wrench, type LucideIcon } from "lucide-react";

export type HelperRole = "lead" | "checker" | "planner" | "scout" | "helper";

export const ROLE_ORDER: HelperRole[] = ["lead", "checker", "planner", "scout", "helper"];

export const ROLE_META: Record<HelperRole, { label: string; icon: LucideIcon }> = {
  lead: { label: "Lead", icon: Compass },
  checker: { label: "Checker", icon: Eye },
  planner: { label: "Planner", icon: ListChecks },
  scout: { label: "Researcher", icon: Search },
  helper: { label: "Helper", icon: Wrench },
};

export function inferRole(name: string, role?: string): HelperRole {
  const text = `${role || ""} ${name || ""}`.toLowerCase();
  if (/coordinator|lead|director|chief/.test(text)) return "lead";
  if (/verif|audit|check|review|grader|tester/.test(text)) return "checker";
  if (/plan|strateg|analyst/.test(text)) return "planner";
  if (/scout|monitor|narrator|research|explor|watch/.test(text)) return "scout";
  return "helper";
}

const HUES = [222, 200, 172, 142, 38, 6, 262, 330, 215, 88];

/** The same name always gets the same calm tint. */
export function hueFor(name: string): number {
  let h = 0;
  for (const ch of String(name || "helper")) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return HUES[h % HUES.length];
}
