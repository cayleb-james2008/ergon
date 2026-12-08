import { useEffect, useMemo, useRef, useState, type ChangeEvent, type FormEvent, type KeyboardEvent } from "react";
import { CalendarClock, Check, ChevronDown, Clock, FolderOpen, PanelsTopLeft, Paperclip, Play, Send, Share2, Sparkles, Square, Target, Users, X, type LucideIcon } from "lucide-react";
import { toast } from "sonner";
import { FilePreviewTrigger } from "@/shell/FilePreviewSheet";
import type { WorkspaceFile } from "@/lib/api";
import { Prose } from "@/components/Prose";
import { openThing } from "@/chrome/FocusSheet";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Composer } from "@/components/Composer";
import { ScrollProgress } from "@/components/ui/scroll-progress";
import { Textarea } from "@/components/ui/textarea";
import { Pill, PillButton } from "@/components/kibo-ui/pill";
import { InlineAsks } from "@/views/InlineAsks";
import { WorkingThoughtStrip } from "@/cards/WorkingThoughtStrip";
import { UiCardRenderer } from "@/cards/UiCardRenderer";
import { ApprovalGroup, bundle, rowOf } from "@/cards/ApprovalGroup";
import { McpAppFrame } from "@/cards/McpAppFrame";
import { PhasePill, Tag } from "@/parts";
import { announce } from "@/lib/announce";
import {
  adoptBreakthrough,
  call,
  createGoal,
  getGoals,
  getPlaybookRecommendations,
  getRoutines,
  quickScheduleRoutine,
  setRoutineEnabled,
  shareBreakthrough,
  startGoalRun,
  stopGoal,
  tickGoal,
  type GoalLoop,
  type PlaybookRecommendation,
  type Routine,
} from "@/lib/api";
import { RepeatingRow } from "@/views/RepeatingRow";
import {
  hideAgentTags,
  scrubUserText,
  type AgentIdentity,
  type ChatMessageEntry,
  type ThoughtStep,
  type UiCardActionPayload,
} from "@/lib/v050";
import { cn } from "@/lib/utils";

const FALLBACK_STARTERS: PlaybookRecommendation[] = [
  {
    id: "starter-inbox",
    title: "What needs an answer today?",
    why_for_you: "Goes through your mail and lists what is waiting on you.",
    prompt: "What's in my inbox that needs an answer today?",
    kind: "starter",
    category: "mail",
    adoption_count: 0,
    author_name: "",
    score: 1,
  },
  {
    id: "starter-meeting",
    title: "Get ready for my next meeting",
    why_for_you: "Who it is with, where things stand and what to bring up.",
    prompt: "Get me ready for my next meeting: who it is with, where things stand and what I should bring up.",
    kind: "starter",
    category: "calendar",
    adoption_count: 0,
    author_name: "",
    score: 1,
  },
  {
    id: "starter-notes",
    title: "Clean up rough notes",
    why_for_you: "Turns the newest notes on your computer into a tidy Word document.",
    prompt: "Find my newest notes on my computer and turn them into a tidy Word document.",
    kind: "starter",
    category: "review",
    adoption_count: 0,
    author_name: "",
    score: 1,
  },
];

const SCHEDULE_CADENCES: Array<{ id: "daily" | "weekdays" | "weekly"; label: string; hint: string }> = [
  { id: "daily", label: "Every morning", hint: "Daily 8:30 AM" },
  { id: "weekdays", label: "Weekdays", hint: "Mon–Fri 8:30 AM" },
  { id: "weekly", label: "Every Monday", hint: "Weekly 8:30 AM" },
];

type OutcomeGroupId = "save_time" | "interactive_page" | "try_new";

const OUTCOME_GROUPS: Array<{ id: OutcomeGroupId; label: string; icon: LucideIcon }> = [
  { id: "save_time", label: "Save time", icon: Clock },
  { id: "interactive_page", label: "Turn into an interactive page", icon: PanelsTopLeft },
  { id: "try_new", label: "Try something new", icon: Sparkles },
];

function classifyOutcomeGroup(item: PlaybookRecommendation): OutcomeGroupId {
  const pat = (item.build_pattern || "").toLowerCase();
  const cat = (item.category || "").toLowerCase();
  if (pat === "upgrade" || cat.includes("interactive") || cat.includes("page") || cat.includes("brief") || cat.includes("report")) {
    return "interactive_page";
  }
  if (pat === "invent" || cat.includes("review") || cat.includes("research") || cat.includes("new")) {
    return "try_new";
  }
  return "save_time";
}

function summarizeForTitle(text: string): string {
  const first = scrubUserText(text).split(/\r?\n/)[0]?.trim() || "";
  if (first.length <= 56) return first || "Team workflow";
  return `${first.slice(0, 53).trimEnd()}…`;
}

/** The first sentence, by the browser's own splitter, joined past titles like "Dr." that it stops after. */
function firstSentence(text: string): string {
  const parts = [...new Intl.Segmenter("en", { granularity: "sentence" }).segment(text)].map((p) => p.segment);
  let out = parts[0] ?? "";
  for (let i = 1; i < parts.length && /\b(Mr|Mrs|Ms|Dr|St|Jr|Sr|vs)\.\s*$/.test(out); i++) out += parts[i];
  return out.trim();
}

/** A finished change ("Done." then one tick line per step) says how many steps in one line; the ticks are one tap away. */
function stepsHead(text: string): string {
  const lines = text.split("\n");
  const ticks = lines.filter((l) => l.startsWith("✓")).length;
  // What the person still has to do stays in view; only the ticks fold.
  const todo = lines.filter((l) => l.startsWith("Still to do"));
  return ticks >= 2 && /^Done[.,]/.test(lines[0] ?? "") ? [`${lines[0]} ${ticks} steps finished.`, ...todo].join("\n") : "";
}

/** An answer that has a summary card keeps its first sentence up front; the rest is one tap away, never cut. */
function FoldedAnswer({ raw, folded }: { raw: string; folded: boolean }) {
  const [more, setMore] = useState(false);
  // Where the facts came from is a quiet chip, not a closing line of the answer.
  const cut = raw.lastIndexOf("\n\nFrom: ");
  const source = cut >= 0 && !raw.slice(cut + 8).includes("\n") ? raw.slice(cut + 8) : "";
  const text = source ? raw.slice(0, cut) : raw;
  const head = stepsHead(text);
  folded = folded || head !== "";
  // The browser's own sentence splitter knows "84 in." and "1." are not sentence ends.
  const first = folded ? head || firstSentence(text) : "";
  const chip = source ? <p className="mt-1.5"><span className="inline-block rounded-full border border-hairline bg-board px-2.5 py-0.5 text-xs text-ink-2">From: {source}</span></p> : null;
  if (!folded || more || first.length === 0 || (!head && text.length - first.length < 40)) return <><Prose text={text} />{chip}</>;
  // The "check before relying on it" note is never tucked away.
  const note = text.split("\n\n").find((p) => p.startsWith("Not found in any record I read"));
  return (
    <>
      <Prose text={first} />
      {note && <Prose text={note} />}
      <button type="button" onClick={() => setMore(true)} className="focus-ring mt-1 rounded text-sm text-ink-2 underline underline-offset-2 hover:text-ink">More detail</button>
      {chip}
    </>
  );
}

export function ChatSpine({
  threadId,
  identity,
  messages,
  draft,
  setDraft,
  attachments,
  onRemoveAttachment,
  busy,
  runStartedMs,
  thoughts,
  onSend,
  onCancel,
  onUploadFiles,
  onCardAction,
  onOpenLiveView,
  onGoalFinished,
  files = [],
}: {
  files?: WorkspaceFile[];
  threadId: string;
  identity: AgentIdentity;
  messages: ChatMessageEntry[];
  draft: string;
  setDraft: (val: string) => void;
  attachments: string[];
  onRemoveAttachment: (path: string) => void;
  busy: boolean;
  runStartedMs: number;
  thoughts: ThoughtStep[];
  onSend: (textOverride?: string) => Promise<void>;
  onCancel: () => Promise<void>;
  onUploadFiles: (files: FileList | File[]) => Promise<number>;
  onCardAction: (cardId: string, payload: UiCardActionPayload) => Promise<boolean>;
  onOpenLiveView: (swarmId: string) => void;
  /** A background goal ended: its message is waiting in this chat. */
  onGoalFinished?: () => void;
}) {
  const agentName = identity.name?.trim() || "Agent";
  const scrollRef = useRef<HTMLDivElement>(null);
  const targetRef = useRef<HTMLDivElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const initialScrolledRef = useRef(false);
  const [attachHint, setAttachHint] = useState(false);
  const [uploading, setUploading] = useState(false);
  const [companyFiles, setCompanyFiles] = useState<WorkspaceFile[]>([]);
  // Company files can be named in an answer too, so they get cards like the person's own.
  useEffect(() => {
    if (busy) return;
    void call<{ files?: WorkspaceFile[] }>("/api/company/files").then((r) => r.ok && setCompanyFiles(r.data.files ?? []));
  }, [busy, messages.length]);

  const [suggestions, setSuggestions] = useState<PlaybookRecommendation[]>(FALLBACK_STARTERS);
  const [activeAction, setActiveAction] = useState<{
    msgId: string;
    mode: "share" | "schedule";
  } | null>(null);
  const [shareTitle, setShareTitle] = useState("");
  const [shareSummary, setShareSummary] = useState("");
  const [shareSteps, setShareSteps] = useState("");
  const [shareChecked, setShareChecked] = useState(false);
  const [sharing, setSharing] = useState(false);
  const [sharedIds, setSharedIds] = useState<Record<string, boolean>>({});
  const [scheduleName, setScheduleName] = useState("");
  const [scheduling, setScheduling] = useState(false);
  const [scheduledIds, setScheduledIds] = useState<Record<string, string>>({});
  const [savingMsgId, setSavingMsgId] = useState<string | null>(null);
  const [savedMsgs, setSavedMsgs] = useState<Set<string>>(new Set());

  // Goal mode: the composer turns blue and the next send runs as a background goal ("/goal ..." does the same).
  const [goalMode, setGoalMode] = useState(false);
  const [trayOpen, setTrayOpen] = useState<boolean | null>(null);
  const [goals, setGoals] = useState<GoalLoop[]>([]);
  // Repeating work sits in the same list as goals: one place for everything that runs in the background.
  const [routines, setRoutines] = useState<Routine[]>([]);
  const [savingGoal, setSavingGoal] = useState(false);
  // With goals running, the repeating jobs stay one click behind so the goals read as before; with none, they are the list.
  const [routinesPref, setRoutinesPref] = useState<boolean | null>(null);
  const routinesOpen = routinesPref ?? goals.length === 0;
  const setRoutinesOpen = (open: boolean) => setRoutinesPref(open);

  const groupedSuggestions = useMemo(() => {
    return OUTCOME_GROUPS.map((g) => ({
      ...g,
      items: suggestions.filter((s) => classifyOutcomeGroup(s) === g.id),
    })).filter((g) => g.items.length > 0);
  }, [suggestions]);

  useEffect(() => {
    let active = true;
    void getPlaybookRecommendations(6).then((res) => {
      if (!active) return;
      if (res.ok && res.data.recommendations.length > 0) {
        setSuggestions(res.data.recommendations.slice(0, 6));
      } else {
        setSuggestions(FALLBACK_STARTERS);
      }
    });
    void getGoals().then((res) => {
      if (active && res.ok) {
        setGoals(res.data.goals);
      }
    });
    void getRoutines().then((res) => {
      if (active && res.ok) setRoutines(res.data.routines);
    });
    return () => {
      active = false;
    };
  }, [threadId]);

  const toggleRoutine = async (r: Routine) => {
    const res = await setRoutineEnabled(r.id, !r.enabled);
    if (res.ok) {
      setRoutines((prev) => prev.map((x) => (x.id === r.id ? { ...x, ...res.data.routine, company: x.company } : x)));
      toast.success(r.enabled ? `Paused: ${r.name}.` : `Resumed: ${r.name}.`);
    } else toast.error(res.error || "Could not change this.");
  };

  // While a goal runs, its milestones appear here on their own.
  const anyGoalActive = goals.some((g) => g.status === "active");
  useEffect(() => {
    if (!anyGoalActive) return;
    const t = window.setInterval(
      () =>
        void getGoals().then((r) => {
          if (!r.ok) return;
          setGoals((prev) => {
            const ended = r.data.goals.some((g) => g.status !== "active" && prev.find((p) => p.id === g.id)?.status === "active");
            if (ended) onGoalFinished?.();
            return r.data.goals;
          });
        }),
      5000
    );
    return () => window.clearInterval(t);
  }, [anyGoalActive, onGoalFinished]);

  const startGoal = async (text: string) => {
    const objective = text.replace(/^\/goal\s+/i, "").trim();
    if (!objective || uploading) return;
    setSavingGoal(true);
    const res = await createGoal({
      title: Array.from(objective).slice(0, 120).join(""),
      objective,
      finish_criteria: [{ metric: "Completed", target: 1, current: 0 }],
    });
    if (!res.ok) {
      setSavingGoal(false);
      toast.error(res.error || "Could not start this goal.");
      return;
    }
    setGoals((prev) => [res.data.goal, ...prev]);
    setDraft("");
    setGoalMode(false);
    setTrayOpen(true);
    const run = await startGoalRun(res.data.goal.id, objective);
    setSavingGoal(false);
    if (run.ok) {
      void getGoals().then((r) => r.ok && setGoals(r.data.goals));
      toast.success("Your assistant is on it in the background. Keep chatting.");
    } else toast.error(run.error || "Could not start this goal.");
  };
  const asGoal = goalMode || /^\/goal\s+\S/i.test(draft);
  const submit = () => void (asGoal ? startGoal(draft) : onSend());

  // Progressive fallback for browsers without CSS scroll-initial-target
  useEffect(() => {
    if (messages.length === 0) {
      if (scrollRef.current) scrollRef.current.scrollTop = 0;
      return;
    }
    if (initialScrolledRef.current) return;
    initialScrolledRef.current = true;
    const supportsCss =
      typeof CSS !== "undefined" &&
      typeof CSS.supports === "function" &&
      CSS.supports("scroll-initial-target", "nearest");
    if (!supportsCss) {
      targetRef.current?.scrollIntoView({ behavior: "instant", block: "end" });
    }
  }, [messages.length]);

  useEffect(() => {
    if (busy) {
      targetRef.current?.scrollIntoView({ behavior: "smooth", block: "end" });
    }
  }, [busy, thoughts.length]);

  // A new answer or card: show it from the question down, so a long one starts at its first line.
  useEffect(() => {
    const asked = scrollRef.current?.querySelectorAll("[data-asked]");
    asked?.[asked.length - 1]?.scrollIntoView({ behavior: "smooth", block: "start" });
  }, [messages.length, busy]);

  const handleKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      if (e.nativeEvent.isComposing || e.keyCode === 229) {
        return;
      }
      if (asGoal && draft.trim() && !uploading) submit();
      else if (busy && draft.trim()) toast.info("Still working on your last ask. Press Stop to cancel it, or wait for the answer.");
      else if (!busy && !uploading && draft.trim()) submit();
    }
  };

  const handleFileChange = async (e: ChangeEvent<HTMLInputElement>) => {
    setAttachHint(false);
    const files = Array.from(e.currentTarget.files || []);
    e.currentTarget.value = "";
    if (!files.length) return;
    setUploading(true);
    try {
      await onUploadFiles(files);
    } catch {
      toast.error("Could not attach the selected files. Please try again.");
    } finally {
      setUploading(false);
    }
  };

  return (
    <section
      id="chat-spine-view"
      aria-label="Main agent conversation"
      className="relative flex min-h-0 w-full min-w-0 max-w-full flex-1 flex-col overflow-x-hidden bg-canvas"
      data-answers="1"
    >
      <div
        ref={scrollRef}
        className="relative min-h-0 w-full min-w-0 flex-1 overflow-y-auto overflow-x-hidden px-3 pt-5 pb-8 sm:px-6 sm:pt-6"
      >
        <div className="mx-auto flex w-full min-w-0 max-w-[760px] flex-col gap-5">
          {messages.length === 0 && !busy ? (
            <div className="flex w-full min-w-0 flex-col items-start gap-2 pb-2 sm:gap-4 sm:pt-4">
              <h1 className="text-title font-medium text-ink">What can {agentName} do for you?</h1>
              <p className="max-w-lg text-ui text-ink-2">
                {identity.greeting || "Ask in plain words."}
              </p>
              <div className="mt-2 flex w-full min-w-0 flex-col gap-6">
                {groupedSuggestions.map((group) => (
                  <div key={group.id} className="flex w-full min-w-0 flex-col gap-2.5">
                    <h3 className="flex items-center gap-2 text-ui font-medium text-ink">
                      <group.icon className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />
                      {group.label}
                    </h3>
                    <div className="grid w-full min-w-0 gap-2 sm:grid-cols-3">
                      {group.items.map((item) => {
                        const isTeam = item.kind === "breakthrough";
                        const isTeamTested =
                          isTeam ||
                          item.lifecycle_stage === "team_verified" ||
                          item.lifecycle_stage === "production";
                        return (
                          <Button
                            key={item.id}
                            variant="outline"
                            className="h-auto sm:h-auto w-full min-w-0 flex-col items-start justify-between gap-2 p-3 text-left whitespace-normal"
                            onClick={() => {
                              if (isTeam) {
                                void adoptBreakthrough(item.id).then((r) => {
                                  if (r.ok) {
                                    setSuggestions((prev) =>
                                      prev.map((s) =>
                                        s.id === item.id
                                          ? { ...s, adoption_count: r.data.breakthrough.adoption_count }
                                          : s
                                      )
                                    );
                                  }
                                });
                              }
                              announce(`Running suggestion: ${item.title}`);
                              void onSend(item.prompt);
                            }}
                          >
                            <div className="flex w-full min-w-0 flex-col gap-1">
                              <div className="flex w-full min-w-0 items-center justify-between gap-2">
                                <span className="line-clamp-2 min-w-0 text-ui font-medium text-ink">
                                  {scrubUserText(item.title)}
                                </span>
                                <Play
                                  className="size-3.5 shrink-0 text-icon"
                                  strokeWidth={1.5}
                                  aria-hidden="true"
                                />
                              </div>
                              <span className="line-clamp-2 text-sm font-normal text-ink-2">
                                {scrubUserText(item.why_for_you)}
                              </span>
                            </div>
                            <div className="flex w-full flex-wrap items-center gap-1.5">
                              {isTeamTested && <Tag k="mint">Team-tested</Tag>}
                              {isTeam && (
                                <span className="inline-flex items-center gap-1 text-xs font-normal text-ink-2">
                                  <Users className="size-3" strokeWidth={1.5} aria-hidden="true" />
                                  <span className="tabular-nums">{item.adoption_count}</span>
                                  <span>used</span>
                                </span>
                              )}
                            </div>
                          </Button>
                        );
                      })}
                    </div>
                  </div>
                ))}
              </div>
            </div>
          ) : (
            <>
              {messages.map((msg, idx) => {
                const isUser = msg.role === "user";
                // Notes and errors are not answers: no share or schedule buttons.
                const isCompletedAssistant =
                  msg.role === "assistant" &&
                  msg.content.trim().length > 0 &&
                  !(busy && idx === messages.length - 1);
                const prevUserPrompt = (() => {
                  for (let k = idx - 1; k >= 0; k--) {
                    if (messages[k]?.role === "user" && messages[k].content.trim()) {
                      return messages[k].content.trim();
                    }
                  }
                  return msg.content.trim();
                })();
                const isSharing =
                  activeAction?.msgId === msg.id && activeAction.mode === "share";
                const isScheduling =
                  activeAction?.msgId === msg.id && activeAction.mode === "schedule";

                const openShare = () => {
                  if (isSharing) {
                    setActiveAction(null);
                    return;
                  }
                  setShareTitle(summarizeForTitle(prevUserPrompt));
                  setShareSummary(summarizeForTitle(msg.content));
                  setShareSteps(prevUserPrompt);
                  setShareChecked(false);
                  setActiveAction({ msgId: msg.id, mode: "share" });
                };

                const openSchedule = () => {
                  if (isScheduling) {
                    setActiveAction(null);
                    return;
                  }
                  setScheduleName(summarizeForTitle(prevUserPrompt));
                  setActiveAction({ msgId: msg.id, mode: "schedule" });
                };

                const saveReplyToCompanyFiles = async () => {
                  setSavingMsgId(msg.id);
                  const name = summarizeForTitle(prevUserPrompt).replace(/[^\w ()-]+/g, "").trim().slice(0, 80) || "Reply";
                  const res = await call("/api/company/files", { method: "POST", body: { path: `${name}.md`, content: msg.content } });
                  setSavingMsgId(null);
                  if (res.ok) {
                    setSavedMsgs((prev) => new Set(prev).add(msg.id));
                    toast.success("Saved to the company files.");
                  } else {
                    toast.error(res.error || "Could not save it to the company files.");
                  }
                };

                const submitShare = async (e: FormEvent) => {
                  e.preventDefault();
                  if (!shareChecked || !shareTitle.trim() || !shareSummary.trim() || !shareSteps.trim()) return;
                  setSharing(true);
                  const res = await shareBreakthrough({
                    title: shareTitle.trim(),
                    summary: shareSummary.trim(),
                    prompt_template: shareSteps.trim(),
                  });
                  setSharing(false);
                  if (res.ok) {
                    setSharedIds((prev) => ({ ...prev, [msg.id]: true }));
                    setActiveAction(null);
                    toast.success("Shared workflow with your team.");
                    announce("Shared workflow with team");
                  } else {
                    toast.error(res.error || "Could not share this workflow.");
                  }
                };

                const triggerSchedule = async (cadence: "daily" | "weekdays" | "weekly", label: string) => {
                  setScheduling(true);
                  const res = await quickScheduleRoutine({
                    prompt: prevUserPrompt,
                    cadence,
                    name: scheduleName.trim() || summarizeForTitle(prevUserPrompt),
                  });
                  setScheduling(false);
                  if (res.ok) {
                    setScheduledIds((prev) => ({ ...prev, [msg.id]: label }));
                    setActiveAction(null);
                    toast.success(`Scheduled: ${label} at 8:30 AM.`);
                    announce(`Scheduled routine ${label}`);
                  } else {
                    toast.error(res.error || "Could not schedule this task.");
                  }
                };

                return (
                  <article
                    key={msg.id}
                    data-asked={isUser || undefined}
                    className={cn(
                      "flex w-full min-w-0 max-w-full flex-col gap-2.5",
                      isUser ? "items-end" : "items-start"
                    )}
                  >
                    {msg.thoughts && msg.thoughts.length > 0 && (
                      <div className="w-full min-w-0 max-w-full">
                        <WorkingThoughtStrip
                          thoughts={msg.thoughts}
                          busy={false}
                          startedMs={0}
                        />
                      </div>
                    )}

                    {msg.content && (
                      <div
                        className={cn(
                          "min-w-0 max-w-full text-sm leading-6 whitespace-pre-wrap break-words [overflow-wrap:anywhere]",
                          isUser
                            ? "max-w-[85%] rounded-panel border border-hairline bg-board px-4 py-2.5 text-ink"
                            : "w-full text-ink"
                        )}
                      >
                        {isUser ? scrubUserText(msg.content) : <FoldedAnswer raw={hideAgentTags(scrubUserText(msg.content))} folded={Boolean(msg.cards?.some((c) => c.kind === "SummaryCard") && !msg.cards.some((c) => c.kind === "SummaryCard" && c.topic === "email"))} />}
                      </div>
                    )}

                    {msg.cards && msg.cards.length > 0 && (
                      <div className="flex w-full min-w-0 max-w-full flex-col gap-3">
                        {bundle(msg.cards, (c) => (c.kind === "PermissionGateCard" ? c.group : undefined)).map((group) => {
                          const rows = group.flatMap((c) => (c.kind === "PermissionGateCard" ? [rowOf(c)] : []));
                          return rows.length > 1 ? (
                            <ApprovalGroup key={group[0]!.id} rows={rows} />
                          ) : (
                            <UiCardRenderer
                              key={group[0]!.id}
                              card={group[0]!}
                              onAction={onCardAction}
                              onOpenFile={(path) => openThing(`file:${path}`)}
                              onOpenLiveView={onOpenLiveView}
                            />
                          );
                        })}
                      </div>
                    )}

                    {isCompletedAssistant && (() => {
                      // Files the answer names ride along as small cards, so they open in one tap.
                      const text = msg.content.toLowerCase();
                      const named = [...files.map((f) => ({ f, company: false })), ...companyFiles.filter((c) => !files.some((f) => f.name === c.name)).map((f) => ({ f, company: true }))]
                        .filter(({ f }) => f.name && text.includes(f.name.toLowerCase())).slice(0, 4);
                      return named.length > 0 && (
                        <ul className="flex w-full min-w-0 flex-wrap gap-2" aria-label="Files in this answer">
                          {named.map(({ f, company }) => (
                            <li key={`${company}-${f.path}`} className="min-w-0 max-w-full rounded-xl border border-hairline bg-surface p-1">
                              <FilePreviewTrigger file={f} company={company} />
                            </li>
                          ))}
                        </ul>
                      );
                    })()}

                    {msg.mcp_app_url && (
                      <div className="w-full min-w-0 max-w-full">
                        <McpAppFrame url={msg.mcp_app_url} />
                      </div>
                    )}

                    {isCompletedAssistant && (
                      <div className="flex w-full min-w-0 flex-col gap-2">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <Button
                            variant="ghost"
                            size="xs"
                            onClick={openShare}
                            className="h-7 gap-1.5 px-2 text-xs text-ink-2 hover:text-ink"
                          >
                            {sharedIds[msg.id] ? (
                              <Check className="size-3.5 text-dot-green" strokeWidth={1.5} aria-hidden="true" />
                            ) : (
                              <Share2 className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                            )}
                            <span>{sharedIds[msg.id] ? "Shared with team" : "Share with team"}</span>
                          </Button>

                          <Button
                            variant="ghost"
                            size="xs"
                            onClick={openSchedule}
                            className="h-7 gap-1.5 px-2 text-xs text-ink-2 hover:text-ink"
                          >
                            {scheduledIds[msg.id] ? (
                              <Check className="size-3.5 text-dot-green" strokeWidth={1.5} aria-hidden="true" />
                            ) : (
                              <CalendarClock className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                            )}
                            <span>
                              {scheduledIds[msg.id]
                                ? `Scheduled (${scheduledIds[msg.id]})`
                                : "Run on a schedule"}
                            </span>
                          </Button>

                          <Button
                            variant="ghost"
                            size="xs"
                            loading={savingMsgId === msg.id}
                            onClick={() => void saveReplyToCompanyFiles()}
                            className="h-7 gap-1.5 px-2 text-xs text-ink-2 hover:text-ink"
                          >
                            <FolderOpen className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                            <span>{savedMsgs.has(msg.id) ? "Saved to company files" : "Save to company files"}</span>
                          </Button>
                        </div>


                        {isSharing && (
                          <form
                            onSubmit={(e) => void submitShare(e)}
                            className="flex w-full min-w-0 flex-col gap-2.5 rounded-lg border border-hairline bg-surface p-3 shadow-card"
                          >
                            <div className="flex items-center justify-between gap-2">
                              <span className="text-xs font-medium text-ink">
                                Share this workflow with your team
                              </span>
                              <Button
                                variant="ghost"
                                size="icon-xs"
                                aria-label="Close share form"
                                onClick={() => setActiveAction(null)}
                              >
                                <X className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                              </Button>
                            </div>
                            <Input
                              value={shareTitle}
                              onChange={(e) => setShareTitle(e.target.value)}
                              aria-label="Workflow title"
                              placeholder="Short workflow title"
                              className="text-sm"
                            />
                            <Input
                              value={shareSummary}
                              onChange={(e) => setShareSummary(e.target.value)}
                              aria-label="Workflow summary"
                              placeholder="One-line summary of what this solves"
                              className="text-sm"
                            />
                            <Textarea
                              value={shareSteps}
                              onChange={(e) => setShareSteps(e.target.value)}
                              aria-label="Reusable task instructions"
                              placeholder="Reusable instructions for teammates"
                              rows={2}
                              className="text-sm"
                            />
                            <label className="flex min-h-11 items-center gap-2 rounded-md bg-board px-2.5 py-2 text-xs text-ink">
                              <input
                                type="checkbox"
                                checked={shareChecked}
                                onChange={(e) => setShareChecked(e.target.checked)}
                                className="size-4 accent-blue"
                              />
                              <span>Reviewed &amp; ready to put your name on it</span>
                            </label>
                            <div className="flex items-center justify-end gap-2">
                              <Button
                                variant="ghost"
                                size="xs"
                                onClick={() => setActiveAction(null)}
                              >
                                Cancel
                              </Button>
                              <Button
                                type="submit"
                                size="xs"
                                loading={sharing}
                                disabled={!shareChecked || !shareTitle.trim() || !shareSummary.trim() || !shareSteps.trim()}
                              >
                                Share with team
                              </Button>
                            </div>
                          </form>
                        )}

                        {isScheduling && (
                          <div className="flex w-full min-w-0 flex-col gap-2.5 rounded-lg border border-hairline bg-surface p-3 shadow-card">
                            <div className="flex items-center justify-between gap-2">
                              <span className="text-xs font-medium text-ink">
                                How often?
                              </span>
                              <Button
                                variant="ghost"
                                size="icon-xs"
                                aria-label="Close schedule picker"
                                onClick={() => setActiveAction(null)}
                              >
                                <X className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                              </Button>
                            </div>
                            <Input
                              value={scheduleName}
                              onChange={(e) => setScheduleName(e.target.value)}
                              aria-label="Routine name"
                              placeholder="Name for this scheduled task"
                              className="text-sm"
                            />
                            <div className="flex flex-wrap gap-2">
                              {SCHEDULE_CADENCES.map((c) => (
                                <Button
                                  key={c.id}
                                  variant="outline"
                                  size="sm"
                                  disabled={scheduling}
                                  onClick={() => void triggerSchedule(c.id, c.label)}
                                  className="h-auto sm:h-auto flex-col items-start gap-0.5 px-3 py-1.5 text-left"
                                >
                                  <span className="text-sm font-medium text-ink">{c.label}</span>
                                  <span className="text-xs font-normal text-ink-2 tabular-nums">
                                    {c.hint}
                                  </span>
                                </Button>
                              ))}
                            </div>
                          </div>
                        )}
                      </div>
                    )}
                  </article>
                );
              })}

              <InlineAsks threadId={threadId} agentName={identity.name} busy={busy} shown={messages.flatMap((m) => (m.cards ?? []).map((c) => c.id.replace(/^perm-/, "")))} />

              {busy && (
                <div className="w-full min-w-0 max-w-full" data-answers="2">
                  <WorkingThoughtStrip
                    thoughts={thoughts}
                    busy={busy}
                    startedMs={runStartedMs}
                  />
                </div>
              )}
            </>
          )}

          {messages.length > 0 && (
            <div ref={targetRef} tabIndex={-1} className="chat-scroll-target h-px w-full" />
          )}
        </div>
      </div>
      {messages.length > 3 && <ScrollProgress containerRef={scrollRef} className="absolute inset-x-0 top-0 z-20 h-0.5 bg-blue" />}

      {/* One message box for every chat (components/Composer.tsx) */}
      <div className="w-full min-w-0 shrink-0 px-3 pt-2 pb-4 sm:px-6 sm:pb-5">
        <div className="mx-auto w-full min-w-0 max-w-[760px]">
          {(goals.length > 0 || routines.length > 0) && (
            <div className="mb-2 overflow-hidden rounded-card border border-hairline bg-surface shadow-card" data-testid="goal-tray">
              <button
                type="button"
                aria-expanded={trayOpen ?? anyGoalActive}
                onClick={() => setTrayOpen(!(trayOpen ?? anyGoalActive))}
                className="flex w-full items-center gap-2 px-3.5 py-2.5 text-left text-[15px] font-medium text-ink transition-colors hover:bg-board focus-visible:outline-2 focus-visible:outline-ring"
              >
                <Target className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />
                Background work
                <span className="rounded-full bg-board px-2 text-[13px] font-normal tabular-nums text-ink-2">
                  {[
                    goals.length > 0 && `${goals.filter((g) => g.status === "active").length} running · ${goals.filter((g) => g.status !== "active").length} done`,
                    routines.length > 0 && `${routines.filter((r) => r.enabled).length} repeating`,
                  ].filter(Boolean).join(" · ")}
                </span>
                <ChevronDown className={cn("ml-auto size-4 text-icon transition-transform", (trayOpen ?? anyGoalActive) && "rotate-180")} strokeWidth={1.75} aria-hidden="true" />
              </button>
              {(trayOpen ?? anyGoalActive) && goals.length > 0 && (
                <ul className="flex max-h-40 flex-col divide-y sm:max-h-56 divide-hairline overflow-y-auto border-t border-hairline">
            {goals.map((g) => (
              <li
                key={g.id}
                className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-3 text-[15px]"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-medium text-ink">{scrubUserText(g.title)}</span>
                    <PhasePill
                      phase={g.status}
                      tone={g.status === "achieved" ? "active" : g.status === "active" ? "info" : "inactive"}
                    />
                  </div>
                  <p className="mt-0.5 text-[13px] text-ink-2">
                    {scrubUserText(g.history?.at(-1)?.note || (g.status === "active" ? "Getting started…" : g.objective))}
                  </p>
                </div>
                {g.status === "active" && (
                  <div className="flex shrink-0 items-center gap-1.5">
                    {g.thread_id && (
                      <Button variant="outline" size="xs" onClick={() => onOpenLiveView(g.thread_id!)}>Watch</Button>
                    )}
                    {!g.thread_id && g.finish_criteria.length === 1 && g.finish_criteria[0].metric === "Completed" && (
                      <Button variant="outline" size="xs" onClick={async () => {
                        const r = await tickGoal(g.id, { current_values: { Completed: 1 }, cost_usd: 0, note: "Marked done after review." });
                        if (r.ok) {
                          setGoals((prev) => prev.map((x) => (x.id === g.id ? r.data.goal : x)));
                          toast.success("Marked as done.");
                        } else toast.error(r.error || "Could not update this work.");
                      }}>Mark done</Button>
                    )}
                    <Button
                      variant="ghost"
                      size="xs"
                      onClick={async () => {
                        const r = await stopGoal(g.id);
                        if (r.ok) {
                          setGoals((prev) => prev.map((x) => (x.id === g.id ? r.data.goal : x)));
                          toast.success("Goal stopped.");
                        }
                      }}
                    >
                      Stop
                    </Button>
                  </div>
                )}
              </li>
            ))}
                </ul>
              )}
              {(trayOpen ?? anyGoalActive) && routines.length > 0 && (
                <div className="border-t border-hairline">
                  {goals.length > 0 && (
                    <button
                      type="button"
                      aria-expanded={routinesOpen}
                      onClick={() => setRoutinesOpen(!routinesOpen)}
                      className="flex w-full items-center gap-2 px-3.5 py-2 text-left text-[13px] text-ink-2 transition-colors hover:bg-board focus-visible:outline-2 focus-visible:outline-ring"
                    >
                      Repeating work
                      <ChevronDown className={cn("ml-auto size-4 text-icon transition-transform", routinesOpen && "rotate-180")} strokeWidth={1.75} aria-hidden="true" />
                    </button>
                  )}
                  {routinesOpen && (
                    <ul className="flex max-h-56 flex-col divide-y divide-hairline overflow-y-auto border-t border-hairline first:border-t-0">
                      {routines.map((r) => (
                        <RepeatingRow key={r.id} r={r} onToggle={(x) => void toggleRoutine(x)} />
                      ))}
                    </ul>
                  )}
                </div>
              )}
            </div>
          )}
          {attachHint && attachments.length === 0 && (
            <p className="mb-1.5 px-1 text-xs text-ink-2">
              Select one or more files from your device to attach to this task.
            </p>
          )}
          {attachments.length > 0 && (
            <div className="mb-2 flex flex-wrap gap-1.5">
              {attachments.map((p) => (
                <Pill key={p} className="h-6 sm:h-6">
                  <span className="font-mono text-xs">{p}</span>
                  <PillButton
                    aria-label={`Remove ${p}`}
                    onClick={() => onRemoveAttachment(p)}
                  >
                    <X className="size-3" strokeWidth={1.5} aria-hidden="true" />
                  </PillButton>
                </Pill>
              ))}
            </div>
          )}

          <Composer
            className={asGoal ? "border-blue bg-blue/5 ring-2 ring-blue/30" : undefined}
            textareaRef={textareaRef}
            id="composer-input"
            data-composer-input="1"
            aria-label={`Message ${agentName}`}
            placeholder={asGoal ? "Describe the goal. It runs in the background while you keep chatting…" : `Ask ${agentName} for anything…`}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={handleKeyDown}
            lead={
              <div className="flex shrink-0 items-center gap-1">
                <label className="relative inline-flex size-8 max-sm:size-11 cursor-pointer items-center justify-center rounded-lg text-icon hover:bg-board focus-within:outline-2 focus-within:outline-offset-2 focus-within:outline-ring" title="Attach files">
                  <Paperclip className="size-4" strokeWidth={1.5} aria-hidden="true" />
                  <input ref={fileInputRef} type="file" multiple aria-label="Attach files" disabled={uploading}
                    onClick={() => setAttachHint(true)} onChange={(e) => void handleFileChange(e)}
                    className="absolute inset-0 h-full w-full cursor-pointer opacity-0" />
                </label>
                {uploading && <span role="status" className="text-xs text-ink-2">Attaching…</span>}

                <Button
                  variant={asGoal ? "secondary" : "ghost"}
                  size="xs"
                  aria-pressed={asGoal}
                  aria-label="Goal mode"
                  title="Run this as a background goal (or type /goal)"
                  onClick={() => { if (/^\/goal\s/i.test(draft)) setDraft(draft.replace(/^\/goal\s+/i, "")); setGoalMode(!asGoal); }}
                  className={cn("h-7 gap-1 px-2 text-xs hover:text-ink max-sm:size-11 max-sm:px-0", asGoal ? "text-blue" : "text-ink-2")}
                >
                  <Target className={cn("size-3.5", asGoal ? "text-blue" : "text-icon")} strokeWidth={1.5} aria-hidden="true" />
                  <span className="max-sm:sr-only">Goal</span>
                </Button>
              </div>
            }
            action={busy ? (
              <Button variant="outline" size="sm" className="shrink-0" onClick={() => void onCancel()}>
                <Square className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                Stop
              </Button>
            ) : (
              <Button
                variant="default"
                size="sm"
                className="shrink-0"
                loading={savingGoal}
                disabled={!draft.trim() || uploading}
                onClick={submit}
              >
                <Send className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                <span className="max-sm:sr-only">{asGoal ? "Start goal" : "Send task"}</span>
              </Button>
            )}
          />
        </div>
      </div>
    </section>
  );
}
