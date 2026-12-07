import { useMemo, useState } from "react";
import { Activity, Camera, Monitor, PanelRight, Send, Terminal, Users } from "lucide-react";
import { BorderTrail } from "@/components/ui/border-trail";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Pill, PillIndicator } from "@/components/kibo-ui/pill";
import { Tracker, type TrackerBlockProps } from "@/components/Tracker/Tracker";
import { ProgressCircle } from "@/components/ProgressCircle/ProgressCircle";
import { WorkingThoughtStrip } from "@/cards/WorkingThoughtStrip";
import { ConfirmMorph } from "@/chrome/ConfirmMorph";
import { Count, People, PhasePill, Tag, type Person } from "@/parts";
import {
  scrubUserText,
  type AgentToolActivity,
  type SwarmDetailPayload,
  type SwarmSummary,
  type ThoughtStep,
} from "@/lib/v050";
import type { UiMode } from "@/state/useErgonState";

const WORKER_MODELS = ["default", "claude-sonnet-4-5", "gpt-5.2", "gemini-3-flash"];
const fmtChannel = (ch: unknown) => String(ch ?? "general").replace(/^#+/, "");

export function LiveAgentView({
  uiMode,
  busy,
  runStartedMs,
  thoughts,
  toolActivities,
  tasks,
  activeSwarm,
  onSelectSwarm,
  onPostBoardMessage,
  onSwitchWorkerModel,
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
  const [boardDraft, setBoardDraft] = useState("");
  const [channelFilter, setChannelFilter] = useState("all");

  const swarm = activeSwarm?.swarm;
  const plan = activeSwarm?.plan;
  const members = activeSwarm?.members ?? [];
  const board = activeSwarm?.board ?? [];
  const captures = activeSwarm?.captures ?? [];

  const isRunning = busy || swarm?.status === "running";

  const doneCount = (plan?.tasks ?? []).filter((t) => t.status === "done").length;
  const totalTasks = plan?.tasks?.length ?? 0;
  // Progress is only a number once there is a plan to measure it against.
  const pct = totalTasks > 0 ? Math.round((doneCount / totalTasks) * 100) : null;

  const trackerBlocks: TrackerBlockProps[] = useMemo(() => {
    if (!plan?.tasks?.length) {
      return [
        { tooltip: "Planning", color: isRunning ? "bg-blue" : "bg-track" },
        { tooltip: "Executing", color: "bg-track" },
        { tooltip: "Verifying", color: "bg-track" },
      ];
    }
    return plan.tasks.map((t) => ({
      tooltip: `${scrubUserText(t.title)} (${t.status})`,
      color:
        t.status === "done"
          ? "bg-dot-green"
          : t.status === "in_progress"
            ? "bg-blue"
            : t.status === "failed"
              ? "bg-unread"
              : "bg-track",
    }));
  }, [isRunning, plan?.tasks]);

  const people: Person[] = members.map((m, idx) => {
    const tones: Person["tone"][] = ["sky", "violet", "rose", "grey"];
    const name = scrubUserText(m.name) || `worker-${idx + 1}`;
    return {
      name,
      initials: name.slice(0, 2).toUpperCase(),
      tone: tones[idx % tones.length],
    };
  });

  const latestCapture = captures[captures.length - 1];
  const channels = useMemo(() => {
    const set = new Set<string>(["all"]);
    for (const m of board) {
      if (m.channel) set.add(m.channel);
    }
    return Array.from(set);
  }, [board]);

  const filteredBoard = useMemo(
    () => (channelFilter === "all" ? board : board.filter((m) => m.channel === channelFilter)),
    [board, channelFilter]
  );

  // Simple Mode Live View
  if (uiMode === "simple") {
    return (
      <section
        id="live-agent-view"
        aria-label="Live task overview"
        className="min-h-0 w-full min-w-0 max-w-full flex-1 overflow-y-auto overflow-x-hidden bg-canvas px-3 py-5 sm:px-4 sm:py-6"
        data-answers="2"
      >
        <div className="mx-auto flex w-full min-w-0 max-w-[820px] flex-col gap-5">
          <div className="flex min-w-0 flex-wrap items-start justify-between gap-4 rounded-panel border border-hairline bg-surface p-5 shadow-card">
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-2">
                <Tag k="ops">{isRunning ? "In progress" : "Ready"}</Tag>
                {swarm && <span className="font-mono text-xs text-ink-3">{swarm.id}</span>}
              </div>
              <h1 className="mt-2 break-words text-title font-medium text-ink [overflow-wrap:anywhere]">
                {scrubUserText(plan?.goal.title || swarm?.title || (isRunning ? "Working on it" : "Nothing running"))}
              </h1>
              <p className="mt-1 break-words text-sm text-ink-2 [overflow-wrap:anywhere]">
                {scrubUserText(
                  plan?.goal.line ||
                    (isRunning ? "Working on your request." : "Ask for something in the chat and the steps show up here.")
                )}
              </p>
            </div>
            <div className="flex items-center gap-3">
              {pct !== null && (
                <ProgressCircle value={pct} radius={26} strokeWidth={5} showAnimation={false}>
                  <span className="font-mono text-xs font-medium text-ink tabular-nums">{pct}%</span>
                </ProgressCircle>
              )}
            </div>
          </div>

          <WorkingThoughtStrip thoughts={thoughts} busy={busy} startedMs={runStartedMs} />

          {(totalTasks > 0 || latestCapture) && <div className="grid min-w-0 gap-4 md:grid-cols-2">
            <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card">
              <div className="flex items-center justify-between">
                <span className="text-xs font-medium text-ink-3">
                  Milestones
                </span>
                <People people={people} size={24} />
              </div>
              <Tracker data={trackerBlocks} />
              <ul className="flex flex-col gap-2 pt-1">
                {(plan?.tasks ?? []).length === 0 ? (
                  <li className="text-sm text-ink-2">No active task steps yet.</li>
                ) : (
                  (plan?.tasks ?? []).map((t) => (
                    <li key={t.id} className="flex items-center justify-between gap-2 text-sm">
                      <span className="truncate text-ink">{scrubUserText(t.title)}</span>
                      <PhasePill
                        phase={String(t.status || "pending").replace("_", " ")}
                        tone={t.status === "done" ? "active" : t.status === "in_progress" ? "info" : "inactive"}
                      />
                    </li>
                  ))
                )}
              </ul>
            </div>

            <div className="relative flex min-w-0 flex-col gap-3 overflow-clip rounded-lg border border-hairline bg-surface p-4 shadow-card">
              {isRunning && <BorderTrail size={48} className="bg-blue" />}
              <div className="flex items-center justify-between">
                <span className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-3">
                  <Monitor className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
                  <span>Workspace preview</span>
                </span>
                {latestCapture && (
                  <span className="font-mono text-xs text-ink-3">{latestCapture.worker}</span>
                )}
              </div>

              {latestCapture ? (
                <div className="flex flex-col gap-2">
                  <img
                    src={latestCapture.url}
                    alt={scrubUserText(latestCapture.caption || "Live workspace capture")}
                    className="h-44 w-full rounded-md border border-hairline object-cover"
                  />
                  <p className="text-xs text-ink-2">{scrubUserText(latestCapture.caption)}</p>
                </div>
              ) : (
                <div className="flex h-44 flex-col items-center justify-center gap-1.5 rounded-md bg-board p-4 text-center">
                  <Activity className="size-5 text-icon" strokeWidth={1.5} aria-hidden="true" />
                  <p className="text-sm font-medium text-ink">
                    {toolActivities[0]
                      ? `${scrubUserText(toolActivities[0].tool)} ${scrubUserText(toolActivities[0].target)}`
                      : "Waiting for next task step"}
                  </p>
                  <p className="text-xs text-ink-3">
                    Screen previews and tool steps stream here while your agent works.
                  </p>
                </div>
              )}
            </div>
          </div>}
        </div>
      </section>
    );
  }

  // Advanced Mode: Antigravity Swarm Command Pane
  return (
    <section
      id="live-agent-view"
      aria-label="Swarm command pane"
      className="min-h-0 w-full min-w-0 max-w-full flex-1 overflow-y-auto overflow-x-hidden bg-canvas px-3 py-4 sm:px-4 sm:py-5"
      data-answers="2"
    >
      <div className="mx-auto flex w-full min-w-0 max-w-[1280px] flex-col gap-4">
        {/* Header bar */}
        <div className="flex min-w-0 flex-wrap items-center justify-between gap-3 rounded-lg border border-hairline bg-surface px-4 py-3 shadow-card">
          <div className="flex min-w-0 flex-wrap items-center gap-3">
            <Users className="size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
            <div className="min-w-0">
              <h1 className="break-words text-ui font-medium text-ink [overflow-wrap:anywhere]">
                {scrubUserText(plan?.goal.title || swarm?.title || "Swarm Command Pane")}
              </h1>
              <p className="break-words text-xs text-ink-2 [overflow-wrap:anywhere]">
                {scrubUserText(plan?.goal.line || "Select or start a swarm to inspect workers, board messages, and live tools.")}
              </p>
            </div>
          </div>

          <div className="flex min-w-0 flex-wrap items-center gap-2">
            {tasks.length > 0 && (
              <div className="flex min-w-0 flex-wrap items-center gap-1">
                {tasks.slice(0, 4).map((t) => (
                  <Button
                    key={t.id}
                    variant={t.id === swarm?.id ? "default" : "outline"}
                    size="xs"
                    className="max-w-full truncate"
                    onClick={() => void onSelectSwarm(t.id)}
                  >
                    <span className="truncate">{scrubUserText(t.title) || t.id}</span>
                  </Button>
                ))}
              </div>
            )}
            <Button variant="outline" size="sm" onClick={onOpenInspector}>
              <PanelRight className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
              Inspector
            </Button>
            {swarm && (
              <ConfirmMorph
                label="Stop swarm"
                prompt="End active workers?"
                confirmLabel="Stop"
                onConfirm={() => onKillSwarm(swarm.id)}
              />
            )}
          </div>
        </div>

        {/* Top summary strip */}
        <div className="grid min-w-0 gap-4 lg:grid-cols-3">
          <div className="flex min-w-0 flex-col gap-3 rounded-lg border border-hairline bg-surface p-4 shadow-card lg:col-span-2">
            <div className="flex items-center justify-between">
              <span className="text-xs font-medium text-ink-3">
                Plan threads &amp; tasks
              </span>
              <span className="text-xs text-ink-3 tabular-nums">
                v{plan?.version ?? 1} · {doneCount}/{totalTasks} done
              </span>
            </div>
            <Tracker data={trackerBlocks} />
            <div className="grid min-w-0 gap-2 sm:grid-cols-2">
              {(plan?.tasks ?? []).map((t) => (
                <div
                  key={t.id}
                  className="flex min-w-0 items-center justify-between gap-2 rounded-md bg-board px-3 py-2"
                >
                  <div className="min-w-0">
                    <p className="truncate text-sm font-medium text-ink">{scrubUserText(t.title)}</p>
                    {t.owner && (
                      <p className="font-mono text-xs text-ink-3">@{t.owner}</p>
                    )}
                  </div>
                  <PhasePill
                    phase={t.status}
                    tone={t.status === "done" ? "active" : t.status === "in_progress" ? "info" : "inactive"}
                  />
                </div>
              ))}
            </div>
          </div>

          <div className="relative flex min-w-0 flex-col gap-2.5 overflow-clip rounded-lg border border-hairline bg-surface p-4 shadow-card">
            {isRunning && <BorderTrail size={48} className="bg-blue" />}
            <div className="flex items-center justify-between">
              <span className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-3">
                <Camera className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
                <span>Screenshots &amp; progress</span>
              </span>
              {pct !== null && (
                <ProgressCircle value={pct} radius={18} strokeWidth={4} showAnimation={false}>
                  <span className="font-mono text-xs tabular-nums">{pct}%</span>
                </ProgressCircle>
              )}
            </div>
            {latestCapture ? (
              <div className="flex flex-col gap-1.5">
                <img
                  src={latestCapture.url}
                  alt={scrubUserText(latestCapture.caption)}
                  className="h-32 w-full rounded-md border border-hairline object-cover"
                />
                <span className="break-words text-xs text-ink-2 [overflow-wrap:anywhere]">{scrubUserText(latestCapture.caption)}</span>
              </div>
            ) : (
              <p className="rounded-md bg-board px-3 py-5 text-center text-xs text-ink-3">
                Worker screenshots will appear here as captures arrive.
              </p>
            )}
          </div>
        </div>

        {/* Worker Roster + Live Board + Tool Activity */}
        <div className="grid min-w-0 gap-4 lg:grid-cols-3">
          {/* Worker Roster */}
          <div className="flex min-w-0 flex-col gap-2.5 rounded-lg border border-hairline bg-surface p-4 shadow-card">
            <div className="flex items-center justify-between">
              <span className="text-xs font-medium text-ink-3">
                Workers
              </span>
              <Count n={members.length} />
            </div>

            {members.length === 0 ? (
              <p className="rounded-md bg-board p-3 text-xs text-ink-2">
                No workers spawned yet.
              </p>
            ) : (
              <ul className="flex flex-col gap-2">
                {members.map((m) => (
                  <li
                    key={m.name}
                    className="flex min-w-0 flex-col gap-2 rounded-md border border-hairline bg-board p-3"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="min-w-0 truncate font-mono text-xs font-medium text-ink">@{m.name}</span>
                      <PhasePill
                        phase={m.state}
                        tone={m.state === "working" ? "info" : m.state === "done" ? "active" : "warn"}
                      />
                    </div>
                    <div className="flex flex-wrap items-center gap-1.5">
                      <Pill className="h-5 sm:h-5">
                        <PillIndicator variant={m.state === "working" ? "info" : "success"} pulse={m.state === "working"} />
                        <span className="font-mono text-xs">{m.workspace_mode}</span>
                      </Pill>
                      <span className="font-mono text-xs text-ink-3">{m.model}</span>
                    </div>
                    {m.current_tool && (
                      <p className="truncate font-mono text-xs text-ink-2">
                        {scrubUserText(m.current_tool)} → {scrubUserText(m.current_target || "")}
                      </p>
                    )}
                    {swarm && (
                      <div className="flex items-center justify-between gap-2 pt-1">
                        <label htmlFor={`model-${m.name}`} className="sr-only">
                          Switch model for {m.name}
                        </label>
                        <select
                          id={`model-${m.name}`}
                          value={m.model}
                          onChange={(e) => void onSwitchWorkerModel(swarm.id, m.name, e.target.value)}
                          className="h-7 min-w-0 flex-1 rounded-md border border-input bg-surface px-2 font-mono text-xs text-ink"
                        >
                          {[m.model, ...WORKER_MODELS.filter((wm) => wm !== m.model)].map((opt) => (
                            <option key={opt} value={opt}>
                              {opt}
                            </option>
                          ))}
                        </select>
                        <Button
                          variant="ghost"
                          size="xs"
                          onClick={() => setBoardDraft((prev) => `@${m.name} ${prev}`)}
                        >
                          Nudge
                        </Button>
                      </div>
                    )}
                  </li>
                ))}
              </ul>
            )}

            {/* Live tool stream */}
            <div className="mt-2 border-t border-hairline pt-3">
              <div className="flex items-center gap-1.5 text-xs font-medium text-ink-3">
                <Terminal className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                <span>Live tool activity</span>
              </div>
              <ul className="mt-2 flex max-h-44 flex-col gap-1.5 overflow-y-auto">
                {toolActivities.length === 0 ? (
                  <li className="text-xs text-ink-3">No tool events yet.</li>
                ) : (
                  toolActivities.slice(0, 12).map((act, idx) => (
                    <li key={`${act.ts_ms}-${idx}`} className="flex items-center justify-between gap-2 text-xs">
                      <span className="min-w-0 truncate font-mono text-ink">
                        {act.agent}: {scrubUserText(act.tool)} {scrubUserText(act.target)}
                      </span>
                      <span className="shrink-0 font-mono text-xs text-ink-3">{act.state}</span>
                    </li>
                  ))
                )}
              </ul>
            </div>
          </div>

          {/* Live Swarm Board (#seq / @mention) */}
          <div className="flex min-w-0 flex-col rounded-lg border border-hairline bg-surface p-4 shadow-card lg:col-span-2">
            <div className="flex flex-wrap items-center justify-between gap-2 pb-3">
              <span className="text-xs font-medium text-ink-3">
                Swarm board
              </span>
              <div className="flex flex-wrap items-center gap-1">
                {channels.map((ch) => (
                  <Button
                    key={ch}
                    variant={channelFilter === ch ? "default" : "ghost"}
                    size="xs"
                    onClick={() => setChannelFilter(ch)}
                  >
                    #{fmtChannel(ch)}
                  </Button>
                ))}
              </div>
            </div>

            <div className="min-h-[260px] min-w-0 flex-1 overflow-y-auto rounded-md border border-hairline bg-board p-3">
              {filteredBoard.length === 0 ? (
                <p className="py-10 text-center text-sm text-ink-3">
                  No messages posted to #{fmtChannel(channelFilter)} yet.
                </p>
              ) : (
                <ul className="flex min-w-0 flex-col gap-2.5">
                  {filteredBoard.map((msg) => (
                    <li
                      key={msg.seq}
                      className="min-w-0 rounded-md border border-hairline bg-surface px-3 py-2 text-sm"
                    >
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div className="flex min-w-0 items-center gap-2">
                          <span className="font-mono text-xs font-medium text-ink">
                            #{msg.seq} @{msg.agent}
                          </span>
                          <Tag k="neutral">#{fmtChannel(msg.channel)}</Tag>
                        </div>
                        <span className="font-mono text-xs text-ink-3">{msg.kind}</span>
                      </div>
                      <p className="mt-1 break-words text-sm text-ink-2 whitespace-pre-wrap [overflow-wrap:anywhere]">
                        {scrubUserText(msg.text)}
                      </p>
                    </li>
                  ))}
                </ul>
              )}
            </div>

            {swarm && (
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  if (!boardDraft.trim()) return;
                  const txt = boardDraft.trim();
                  setBoardDraft("");
                  void onPostBoardMessage(swarm.id, txt, channelFilter === "all" ? "general" : channelFilter);
                }}
                className="mt-3 flex min-w-0 items-center gap-2"
              >
                <Input
                  value={boardDraft}
                  onChange={(e) => setBoardDraft(e.target.value)}
                  aria-label="Post message to swarm board"
                  placeholder="Post @worker or @all update to swarm board…"
                  className="min-w-0 flex-1"
                />
                <Button type="submit" size="sm" disabled={!boardDraft.trim()}>
                  <Send className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                  Post
                </Button>
              </form>
            )}
          </div>
        </div>
      </div>
    </section>
  );
}
