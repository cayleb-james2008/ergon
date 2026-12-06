// Small shared parts of the screen. Each one is a thin skin of tokens over a library part.
import type { ReactNode } from "react";
import { ChevronRight, ListChecks, type LucideIcon } from "lucide-react";
import { Pill, PillIndicator } from "@/components/kibo-ui/pill";
import { SlidingNumber } from "@/components/ui/sliding-number";
import { TextMorph } from "@/components/ui/text-morph";
import { Avatar, AvatarFallback } from "@/components/ui/avatar";
import { Badge } from "@/components/ui/badge";
import { AvatarStack } from "@/components/kibo-ui/avatar-stack";
import { EmptyState } from "@/components/arc/empty-state/empty-state";
import "@/components/arc/tokens.css";
import { cn } from "@/lib/utils";

export type TagKey = "plan" | "ops" | "design" | "research" | "mint" | "dev" | "neutral" | "sky";
export type Tone = "rose" | "violet" | "sky" | "grey";
export type Person = { initials: string; name: string; tone: Tone };
export const TONES: Tone[] = ["sky", "violet", "rose", "grey"];
export const initialsOf = (name: string) => name.split(/\s+/).filter(Boolean).slice(0, 2).map((w) => w[0]!.toUpperCase()).join("") || "?";

// Full class strings, so Tailwind can see them.
const TAG: Record<TagKey, string> = {
  plan: "bg-tag-plan-bg text-tag-plan-fg",
  ops: "bg-tag-ops-bg text-tag-ops-fg",
  design: "bg-tag-design-bg text-tag-design-fg",
  research: "bg-tag-research-bg text-tag-research-fg",
  mint: "bg-tag-mint-bg text-tag-mint-fg",
  dev: "bg-tag-dev-bg text-tag-dev-fg",
  neutral: "bg-tag-neutral-bg text-tag-neutral-fg",
  sky: "bg-tag-sky-bg text-tag-sky-fg",
};

const TONE: Record<Tone, string> = {
  rose: "bg-av-rose-bg text-av-rose-fg",
  violet: "bg-av-violet-bg text-av-violet-fg",
  sky: "bg-av-sky-bg text-av-sky-fg",
  grey: "bg-av-grey-bg text-av-grey-fg",
};

/** Tint-on-tint tag pill: 22px high, 12px/500, no border. */
export function Tag({ k, children }: { k: TagKey; children: ReactNode }) {
  return (
    <Badge className={cn("h-[22px] rounded-full px-2.5 text-xs sm:h-[22px] sm:text-xs", TAG[k])}>{children}</Badge>
  );
}

/** Grey rounded-square count chip whose number rolls when it changes. */
export function Count({ n, className }: { n: number; className?: string }) {
  return (
    <Badge
      className={cn("h-5 min-w-5 rounded-chip bg-track px-1 text-xs text-ink-2 tabular-nums sm:h-5 sm:min-w-5 sm:text-xs", className)}
    >
      <SlidingNumber value={n} />
    </Badge>
  );
}

/** A section heading people can find at a glance: an icon, the name in ink, an optional count and one action on the right. */
export function SectionTitle({ icon: Icon, title, count, action, as: H = "h2" }: { icon: LucideIcon; title: string; count?: number; action?: ReactNode; as?: "h2" | "h3" }) {
  return (
    <div className="flex min-h-8 items-center gap-2">
      <Icon className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
      <H className="min-w-0 truncate text-base font-medium text-ink">{title}</H>
      {count ? <Count n={count} className="bg-blue-soft text-blue" /> : null}
      {action && <div className="ml-auto shrink-0">{action}</div>}
    </div>
  );
}

/** Nothing to show here yet: Arc's empty state, with an icon that names the place and one line on what will appear. */
export function Empty({ icon: Icon, title, description, action }: { icon: LucideIcon; title: string; description: string; action?: ReactNode }) {
  return (
    <div className="arc-scope rounded-xl border border-dashed border-hairline">
      <EmptyState icon={<Icon size={22} strokeWidth={1.75} />} title={title} description={description} action={action} />
    </div>
  );
}

type Stage = { label: string; value: number; context: string; tone: "info" | "warning" | "success" };

/** Where the work stands right now, left to right as it moves, from live counts. Hidden while nothing has moved yet. */
export function WorkFlow({ stages }: { stages: Stage[] }) {
  if (stages.every((st) => st.value === 0)) return null;
  return (
    <ol aria-label="How work moves" className="hidden min-w-0 flex-wrap items-center gap-1.5 sm:flex">
      {stages.map((st, i) => (
        <li key={st.label} className="flex items-center gap-1.5">
          {i > 0 && <ChevronRight className="size-4 shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />}
          <Pill variant="outline" className="h-8 bg-surface text-sm text-ink-2 sm:h-8 sm:text-sm" title={st.context}>
            <PillIndicator variant={st.tone} pulse={st.tone === "info" && st.value > 0} />
            <span className="font-medium text-ink tabular-nums">{st.value}</span>
            {st.label}
          </Pill>
        </li>
      ))}
    </ol>
  );
}

export function Dot({ className }: { className?: string }) {
  // unslop-anything-ignore status-dot
  return <span aria-hidden className={cn("inline-block size-2 shrink-0 rounded-full", className)} />;
}

export function PersonAvatar({ p, size = 24 }: { p: Person; size?: number }) {
  return (
    <Avatar style={{ ["--avatar-size" as string]: `${size}px` }} title={p.name}>
      <AvatarFallback className={cn("text-xs font-medium", TONE[p.tone])}>{p.initials}</AvatarFallback>
    </Avatar>
  );
}

/** Avatar stack (Kibo UI) or the dashed "add" circle when nobody is on it yet. */
export function People({ people, size = 28 }: { people: Person[]; size?: number }) {
  if (!people.length)
    return (
      <span
        className="inline-flex size-6 items-center justify-center rounded-full border border-dashed border-disabled text-ink-3"
        title="No one yet"
      >
        <span className="text-xs leading-none">+</span>
      </span>
    );
  return (
    <AvatarStack size={size}>
      {people.map((p) => (
        <PersonAvatar key={p.name} p={p} size={size} />
      ))}
    </AvatarStack>
  );
}

export type PhaseTone = "inactive" | "info" | "warn" | "active";
const PHASE_TONE: Record<PhaseTone, string> = {
  inactive: "bg-pill-inactive-bg text-pill-inactive-fg",
  info: "bg-tag-ops-bg text-tag-ops-fg",
  warn: "bg-pill-warn-bg text-pill-warn-fg",
  active: "bg-pill-active-bg text-pill-active-fg",
};

/** Status label: the letters morph into the next label (Motion Primitives Text Morph). */
export function PhasePill({ phase, tone }: { phase: string; tone: PhaseTone }) {
  return (
    <Badge className={cn("h-[22px] rounded-full px-2.5 text-xs transition-colors sm:h-[22px] sm:text-xs", PHASE_TONE[tone])}>
      <TextMorph as="span">{phase}</TextMorph>
    </Badge>
  );
}

/** Subtask chip: checklist glyph and "2/4" where the 2 rolls. */
export function ProgressChip({ done, size }: { done: number; size: number }) {
  return (
    <span className="inline-flex h-7 w-fit items-center gap-1.5 rounded-chip border border-hairline px-2 font-mono text-xs font-medium text-ink-2">
      <ListChecks className="size-4 text-icon" strokeWidth={1.5} />
      <span className="inline-flex items-center">
        <SlidingNumber value={done} />
        <span>/{size}</span>
      </span>
    </span>
  );
}
