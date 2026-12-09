import { useEffect, useMemo, useState } from "react";
import { CheckCircle2, Circle, Loader2, Monitor, PanelRight, Target } from "lucide-react";
import { Button } from "@/components/ui/button";
import { ProgressCircle } from "@/components/ProgressCircle/ProgressCircle";
import { WorkingThoughtStrip } from "@/cards/WorkingThoughtStrip";
import { ConfirmMorph } from "@/chrome/ConfirmMorph";
import { Empty, SectionTitle } from "@/parts";
import {
  scrubUserText,
  type AgentToolActivity,
  type SwarmDetailPayload,
  type SwarmSummary,
  type ThoughtStep,
} from "@/lib/v050";
import { fetchDesktopLive } from "@/lib/api";
import type { UiMode } from "@/state/useErgonState";
import { TeamView } from "@/views/team/TeamView";
import { CheckChips, NeedsYourCall, openQuestions, VisualProgress } from "@/views/team/ProgressParts";

// Live View is Ergon's Fleet: the goal, what the agent planned for it (if anything), and the team working on it.
export function LiveAgentView({
  busy,
  runStartedMs,
  thoughts,
  tasks,
  activeSwarm,
  onSelectSwarm,
  onPostBoardMessage,
  onKillSwarm,
  onOpenInspector,
}: {
  uiMode: UiMode;
  busy: boolean;
  runStartedMs: number;
  thoughts: ThoughtStep[];
  toolActivities: AgentToolActivity[];
  tasks: SwarmSummary[];
  activeSwarm: SwarmDetailPayload | null;
  onSelectSwarm: (swarmId: string) => Promise<void>;
  onPostBoardMessage: (swarmId: string, text: string, channel?: string) => Promise<void>;
  onSwitchWorkerModel: (swarmId: string, workerName: string, model: string) => Promise<void>;
  onKillSwarm: (swarmId: string) => Promise<void>;
  onOpenInspector: () => void;
}) {
  const [appFrame, setAppFrame] = useState("");

  useEffect(() => {
    const look = () => void fetchDesktopLive().then((r) => r.ok && setAppFrame(r.data?.image_base64 ?? ""));
    look();
    const timer = window.setInterval(look, 2000);
    return () => window.clearInterval(timer);
  }, []);

  const swarm = activeSwarm?.swarm;
  const plan = activeSwarm?.plan;
  const members = activeSwarm?.members ?? [];
  const board = activeSwarm?.board ?? [];
  const captures = activeSwarm?.captures ?? [];

  // Steps exist only when the agent planned some for this task; there are no preset ones.
  const steps = plan?.tasks ?? [];
  const done = steps.filter((t) => t.status === "done").length;
  const pct = steps.length > 0 ? Math.round((done / steps.length) * 100) : null;
  const working = useMemo(() => members.filter((m) => m.state === "working").length, [members]);

  return (
    <section id="live-agent-view" aria-label="Live task overview" className="min-h-0 w-full min-w-0 max-w-full flex-1 overflow-y-auto overflow-x-hidden bg-canvas px-3 py-5 sm:px-4 sm:py-6" data-answers="2">
      <div className="mx-auto flex w-full min-w-0 max-w-[820px] flex-col gap-8">
        <header className="flex min-w-0 flex-wrap items-start justify-between gap-4">
          <div className="min-w-0 flex-1">
            <h1 className="break-words text-title font-medium text-ink [overflow-wrap:anywhere]">
              {scrubUserText(plan?.goal.title || swarm?.title || "Current work")}
            </h1>
            <p className="mt-1 max-w-[65ch] break-words text-[15px] text-ink-2 [overflow-wrap:anywhere]">
              {scrubUserText(plan?.goal.line || (members.length ? `${working} of ${members.length} helpers working` : "Your assistant's work shows here as it happens."))}
            </p>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            {pct !== null && (
              <ProgressCircle value={pct} radius={22} strokeWidth={4} showAnimation={false}>
                <span className="text-xs font-medium tabular-nums">{pct}%</span>
              </ProgressCircle>
            )}
            <Button variant="outline" size="sm" onClick={onOpenInspector}>
              <PanelRight className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
              Inspector
            </Button>
            {swarm && <ConfirmMorph label="Stop" prompt="Stop the team?" confirmLabel="Stop" onConfirm={() => onKillSwarm(swarm.id)} />}
          </div>
        </header>

        {tasks.length > 1 && (
          <div className="flex min-w-0 flex-wrap items-center gap-1.5">
            {tasks.slice(0, 6).map((t) => (
              <Button key={t.id} variant={t.id === swarm?.id ? "default" : "outline"} size="xs" className="max-w-full truncate" onClick={() => void onSelectSwarm(t.id)}>
                <span className="truncate">{scrubUserText(t.title) || "Task"}</span>
              </Button>
            ))}
          </div>
        )}

        <WorkingThoughtStrip thoughts={thoughts} busy={busy} startedMs={runStartedMs} />

        {steps.length > 0 && (
          <section className="flex flex-col gap-2.5">
            <SectionTitle icon={Target} title="Steps" count={steps.length} />
            <ul className="divide-y divide-hairline overflow-hidden rounded-card border border-hairline bg-surface shadow-card">
              {steps.map((t) => (
                <li key={t.id} className="flex items-center gap-3 px-4 py-3.5">
                  {t.status === "done" ? <CheckCircle2 className="size-[18px] shrink-0 text-dot-green" strokeWidth={1.75} aria-hidden="true" /> : t.status === "in_progress" ? <Loader2 className="size-[18px] shrink-0 animate-spin text-blue motion-reduce:animate-none" strokeWidth={1.75} aria-hidden="true" /> : <Circle className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />}
                  <span className="min-w-0 flex-1 truncate text-base text-ink">{scrubUserText(t.title)}</span>
                  {t.owner && <span className="shrink-0 text-[13px] text-ink-2">{t.owner}</span>}
                </li>
              ))}
            </ul>
          </section>
        )}

        {appFrame && (
          <section className="flex flex-col gap-2.5">
            <SectionTitle icon={Monitor} title="On your computer" />
            <img src={`data:image/png;base64,${appFrame}`} alt="The app your agent is working in" className="max-h-80 w-full rounded-card border border-hairline bg-surface object-contain shadow-card" />
          </section>
        )}

        {swarm && <NeedsYourCall items={openQuestions(board)} members={members} onAnswer={(agent, text) => onPostBoardMessage(swarm.id, `@${agent} ${text}`)} />}

        {swarm && <CheckChips members={members} board={board} />}

        <VisualProgress captures={captures} />

        {swarm ? (
          <TeamView swarmId={swarm.id} members={members} board={board} onPost={(id, text) => onPostBoardMessage(id, text)} />
        ) : (
          <Empty icon={Target} title="Nothing running" description="When your assistant works on a goal with helpers, the team and its updates show here." />
        )}
      </div>
    </section>
  );
}
