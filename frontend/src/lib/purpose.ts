import { BarChart3, BookOpen, Bot, Globe, LayoutGrid, Mail, Receipt, Users, Wrench, type LucideIcon } from "lucide-react";

const ICONS: Record<string, LucideIcon> = { app: Globe, skill: BookOpen, tool: Wrench, subagent: Bot };

// What an item is for, read from its words, so the library scans by colour and shape instead of by reading.
const PURPOSES: { re: RegExp; Icon: LucideIcon; tone: string }[] = [
  { re: /mail|inbox|outlook|reply|draft/i, Icon: Mail, tone: "bg-tag-sky-bg text-tag-sky-fg" },
  { re: /estimat|quote|price|pricing|invoice|order|payment|cost/i, Icon: Receipt, tone: "bg-tag-mint-bg text-tag-mint-fg" },
  { re: /board|warehouse|production|schedule|job|line\b|kanban/i, Icon: LayoutGrid, tone: "bg-tag-plan-bg text-tag-plan-fg" },
  { re: /report|data|analytic|dashboard|chart|metric/i, Icon: BarChart3, tone: "bg-tag-research-bg text-tag-research-fg" },
  { re: /web ?site|web ?page|\bsite\b|landing/i, Icon: Globe, tone: "bg-tag-design-bg text-tag-design-fg" },
  { re: /people|onboard|leaver|employee|team|hr\b/i, Icon: Users, tone: "bg-tag-ops-bg text-tag-ops-fg" },
];
const KIND_TONE: Record<string, string> = { app: "bg-tag-neutral-bg text-tag-neutral-fg", skill: "bg-tag-dev-bg text-tag-dev-fg", tool: "bg-tag-ops-bg text-tag-ops-fg", subagent: "bg-tag-design-bg text-tag-design-fg" };
export const purposeOf = (i: { kind: string; name: string; description: string }) =>
  PURPOSES.find((p) => p.re.test(`${i.name} ${i.description}`)) ?? { Icon: ICONS[i.kind] ?? BookOpen, tone: KIND_TONE[i.kind] ?? KIND_TONE.tool! };
