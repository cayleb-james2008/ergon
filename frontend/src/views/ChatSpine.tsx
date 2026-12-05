import { useEffect, useMemo, useRef, useState, type ChangeEvent, type FormEvent, type KeyboardEvent } from "react";
import { CalendarClock, Check, ExternalLink, Globe, Paperclip, Pencil, Play, Plus, Send, Share2, Square, Target, Users, X } from "lucide-react";
import { toast } from "sonner";
import { openThing } from "@/chrome/FocusSheet";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  InputGroup,
  InputGroupAddon,
  InputGroupTextarea,
} from "@/components/ui/input-group";
import { ScrollProgress } from "@/components/ui/scroll-progress";
import { Textarea } from "@/components/ui/textarea";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { Pill, PillButton } from "@/components/kibo-ui/pill";
import { WorkingThoughtStrip } from "@/cards/WorkingThoughtStrip";
import {
  FirstAnswers,
  plainDate,
  type FirstCost,
  type FirstDone,
  type FirstNeed,
} from "@/cards/FirstAnswers";
import { UiCardRenderer } from "@/cards/UiCardRenderer";
import { McpAppFrame } from "@/cards/McpAppFrame";
import { ErgonMark } from "@/shell/ErgonLogo";
import { VoiceDrawer } from "@/shell/VoiceDrawer";
import { PhasePill, Tag } from "@/parts";
import { announce } from "@/lib/announce";
import {
  adoptBreakthrough,
  createGoal,
  getEconomicsSummary,
  type EconomicsSummary,
  getGoals,
  getPlaybookRecommendations,
  publishInteractiveArtifact,
  quickScheduleRoutine,
  shareBreakthrough,
  stopGoal,
  tickGoal,
  type GoalLoop,
  type InteractiveArtifactPayload,
  type PlaybookRecommendation,
} from "@/lib/api";
import {
  scrubUserText,
  type AgentIdentity,
  type ChatMessageEntry,
  type SwarmSummary,
  type ThoughtStep,
  type UiCardActionPayload,
} from "@/lib/v050";
import { cn } from "@/lib/utils";

const FALLBACK_STARTERS: PlaybookRecommendation[] = [
  {
    id: "starter-summary-word",
    title: "Summarize notes to Word",
    why_for_you: "Turns workspace notes into a formatted .docx brief.",
    prompt: "Tidy my notes into an executive summary and export as Word",
    kind: "starter",
    category: "documents",
    adoption_count: 0,
    author_name: "",
    score: 1,
  },
  {
    id: "starter-reconcile-excel",
    title: "Reconcile CSV to Excel",
    why_for_you: "Audits line-item totals and exports a verified .xlsx sheet.",
    prompt: "Reconcile workspace expenses into a clean Excel workbook",
    kind: "starter",
    category: "spreadsheets",
    adoption_count: 0,
    author_name: "",
    score: 1,
  },
  {
    id: "starter-audit-clauses",
    title: "Audit contract clauses",
    why_for_you: "Flags risks, missing terms, and action owners with citations.",
    prompt: "Audit my workspace contracts for risks and missing clauses",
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

const OUTCOME_GROUPS: Array<{ id: OutcomeGroupId; label: string }> = [
  { id: "save_time", label: "Save time" },
  { id: "interactive_page", label: "Turn into an interactive page" },
  { id: "try_new", label: "Try something new" },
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

export function ChatSpine({
  threadId,
  identity,
  messages,
  tasks,
  personName,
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
  onVoiceTranscript,
}: {
  threadId: string;
  identity: AgentIdentity;
  messages: ChatMessageEntry[];
  tasks: SwarmSummary[];
  personName: string;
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
  onVoiceTranscript: () => void;
}) {
  const agentName = identity.name?.trim() || "Companion";
  const scrollRef = useRef<HTMLDivElement>(null);
  const targetRef = useRef<HTMLDivElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const initialScrolledRef = useRef(false);
  const [attachHint, setAttachHint] = useState(false);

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
  const [publishingMsgId, setPublishingMsgId] = useState<string | null>(null);
  const [publishedByMsg, setPublishedByMsg] = useState<Record<string, InteractiveArtifactPayload>>({});

  const [economics, setEconomics] = useState<EconomicsSummary | null>(null);
  const [goalPanelOpen, setGoalPanelOpen] = useState(false);
  const [goals, setGoals] = useState<GoalLoop[]>([]);
  const [goalTitle, setGoalTitle] = useState("");
  const [goalObjective, setGoalObjective] = useState("");
  const [goalMetric, setGoalMetric] = useState("Checks passed");
  const [goalTarget, setGoalTarget] = useState("100");
  const [goalMaxCycles, setGoalMaxCycles] = useState("5");
  const [goalMaxBudget, setGoalMaxBudget] = useState("1.50");
  const [savingGoal, setSavingGoal] = useState(false);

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
    void getEconomicsSummary().then((res) => {
      if (active && res.ok) setEconomics(res.data);
    });
    return () => {
      active = false;
    };
  }, [threadId]);

  const handleCreateGoal = async (e: FormEvent) => {
    e.preventDefault();
    if (!goalTitle.trim() || !goalObjective.trim()) return;
    const targetNum = Number.parseFloat(goalTarget);
    const maxCycles = Number.parseInt(goalMaxCycles, 10);
    const maxCost = Number.parseFloat(goalMaxBudget);
    setSavingGoal(true);
    const res = await createGoal({
      title: goalTitle.trim(),
      objective: goalObjective.trim(),
      finish_criteria: [
        {
          metric: goalMetric.trim() || "Checks passed",
          target: Number.isFinite(targetNum) ? targetNum : 100,
          current: 0,
        },
      ],
      max_cycles: Number.isFinite(maxCycles) && maxCycles > 0 ? maxCycles : 5,
      max_cost_usd: Number.isFinite(maxCost) && maxCost > 0 ? maxCost : 1.5,
    });
    setSavingGoal(false);
    if (res.ok) {
      setGoals((prev) => [res.data.goal, ...prev]);
      setGoalTitle("");
      setGoalObjective("");
      toast.success("Goal tracking started.");
    } else {
      toast.error(res.error || "Could not start goal loop.");
    }
  };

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

  const firstNeeds = useMemo<FirstNeed[]>(() => {
    const items: FirstNeed[] = goals
      .filter((g) => g.status === "active" || g.status === "waiting")
      .slice(0, 2)
      .map((g) => ({
        id: g.id,
        title: "Check in on " + scrubUserText(g.title),
        detail: "Your goal is still running. One answer from you moves it forward.",
        action: "Check in",
        source: "live" as const,
        onAction: () => toast.success("Checked in on " + scrubUserText(g.title) + " — the goal is unchanged."),
      }));
    if (items.length === 0) {
      items.push(
        {
          id: "demo-install-list",
          title: "Confirm tomorrow's install list",
          detail: "One crew has a open slot. The agent will not book the customer on its own.",
          action: "Confirm",
          source: "demo",
          onAction: () => toast.success("Marked the install list confirmed here — demo data, nothing was booked."),
        },
        {
          id: "demo-price-sheet",
          title: "Review one quoted price",
          detail: "A quote is waiting on your yes. The agent will not send it without you.",
          action: "Review",
          source: "demo",
          onAction: () => toast.success("Marked the quote reviewed here — demo data, nothing was sent."),
        }
      );
    }
    return items;
  }, [goals]);

  const firstDone = useMemo<FirstDone[]>(() => {
    const real = tasks
      .filter((t) => t.status === "done")
      .sort((a, b) => (b.updated_ms ?? 0) - (a.updated_ms ?? 0))
      .slice(0, 3)
      .map((t) => ({
        id: t.id,
        title: scrubUserText(t.title || t.id),
        date: plainDate(t.updated_ms ?? t.created_ms ?? t.title),
        check: "Passed" as const,
        source: "live" as const,
      }));
    if (real.length > 0) return real;
    return [
      { id: "demo-notes", title: "Notes turned into a clean brief", date: "Jan 15, 2027", check: "Passed" as const, source: "demo" as const },
      { id: "demo-expenses", title: "Expenses matched to receipts", date: "Jan 14, 2027", check: "Passed" as const, source: "demo" as const },
    ];
  }, [tasks]);

  const firstCost = useMemo<FirstCost>(() => {
    const accepted = economics?.accepted_deliverables ?? 0;
    return {
      spentUsd: economics?.total_cost_usd ?? 0,
      runs: (economics as (EconomicsSummary & { total_runs?: number }) | null)?.total_runs ?? 0,
      accepted,
      budgetUsd: economics?.daily_budget_usd ?? 25,
      modeledUsd: accepted * 150,
      source: economics ? "live" : "demo",
    };
  }, [economics]);

  const handleKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      if (e.nativeEvent.isComposing || e.keyCode === 229) {
        return;
      }
      if (!busy && draft.trim()) {
        void onSend();
      }
    }
  };

  const handleFileChange = (e: ChangeEvent<HTMLInputElement>) => {
    setAttachHint(false);
    if (e.target.files && e.target.files.length > 0) {
      void onUploadFiles(e.target.files);
      e.target.value = "";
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
        {messages.length > 3 && (
          <ScrollProgress
            containerRef={scrollRef}
            className="sticky top-0 z-20 h-0.5 bg-blue"
          />
        )}

        <div className="mx-auto flex w-full min-w-0 max-w-[760px] flex-col gap-5">
          {messages.length === 0 && !busy ? (
            <div className="flex w-full min-w-0 flex-col items-start gap-2 pb-2 sm:gap-4 sm:pt-4">
              <FirstAnswers
                needs={firstNeeds}
                done={firstDone}
                cost={firstCost}
                owner={personName}
                donts="send messages, spend money, or change prices without approval"
                agentName={agentName}
                blocked={["Nothing sent outside without your say-so"]}
                onAsk={() => {
                  setDraft("");
                  toast.success("Type what you need — " + agentName + " will handle the steps.");
                  textareaRef.current?.focus();
                }}
              />
              <p className="max-w-lg text-sm text-ink-2">
                {identity.greeting || "Ask in plain words. Approvals and live progress stay in this thread."}
              </p>
              <div className="flex flex-wrap items-center gap-1.5">
                {identity.tagline && (
                  <Pill className="h-6 px-2.5 text-xs text-ink-2">{identity.tagline}</Pill>
                )}
                {identity.traits.slice(0, 3).map((t) => (
                  <Pill key={t} className="h-6 px-2 text-xs text-ink-2">
                    {t}
                  </Pill>
                ))}
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  onClick={() => openThing("identity")}
                  className="h-6 gap-1 px-2 text-xs text-ink-2 hover:text-ink"
                >
                  <Pencil className="size-3" strokeWidth={1.5} aria-hidden="true" />
                  Name or customize
                </Button>
              </div>
              <div className="flex w-full min-w-0 flex-col gap-4">
                {groupedSuggestions.map((group) => (
                  <div key={group.id} className="flex w-full min-w-0 flex-col gap-2">
                    <span className="text-xs font-medium text-ink-3">{group.label}</span>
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
                                <span className="truncate text-sm font-medium text-ink">
                                  {scrubUserText(item.title)}
                                </span>
                                <Play
                                  className="size-3.5 shrink-0 text-icon"
                                  strokeWidth={1.5}
                                  aria-hidden="true"
                                />
                              </div>
                              <span className="line-clamp-2 text-xs font-normal text-ink-2">
                                {scrubUserText(item.why_for_you)}
                              </span>
                            </div>
                            <div className="flex w-full flex-wrap items-center gap-1.5">
                              {isTeamTested && <Tag k="mint">Team-tested</Tag>}
                              {isTeam && (
                                <span className="inline-flex items-center gap-1 text-xs font-normal text-ink-3">
                                  <Users className="size-3" strokeWidth={1.5} aria-hidden="true" />
                                  <span className="font-mono tabular-nums">{item.adoption_count}</span>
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
                const isCompletedAssistant =
                  !isUser &&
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

                const handlePublishInteractiveReply = async () => {
                  setPublishingMsgId(msg.id);
                  const res = await publishInteractiveArtifact({
                    title: summarizeForTitle(prevUserPrompt),
                    summary: summarizeForTitle(msg.content),
                    markdown: msg.content,
                  });
                  setPublishingMsgId(null);
                  if (res.ok) {
                    setPublishedByMsg((prev) => ({ ...prev, [msg.id]: res.data }));
                    toast.success("Published interactive page.");
                  } else {
                    toast.error(res.error || "Could not publish interactive page.");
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
                    className={cn(
                      "flex w-full min-w-0 max-w-full flex-col gap-2.5",
                      isUser ? "items-end" : "items-start"
                    )}
                  >
                    {msg.content && (
                      <div
                        className={cn(
                          "min-w-0 max-w-full text-sm leading-6 whitespace-pre-wrap break-words [overflow-wrap:anywhere]",
                          isUser
                            ? "max-w-[85%] rounded-panel border border-hairline bg-board px-4 py-2.5 text-ink"
                            : "w-full text-ink"
                        )}
                      >
                        {scrubUserText(msg.content)}
                      </div>
                    )}

                    {msg.thoughts && msg.thoughts.length > 0 && (
                      <div className="w-full min-w-0 max-w-full">
                        <WorkingThoughtStrip
                          thoughts={msg.thoughts}
                          busy={false}
                          startedMs={0}
                        />
                      </div>
                    )}

                    {msg.cards && msg.cards.length > 0 && (
                      <div className="flex w-full min-w-0 max-w-full flex-col gap-3">
                        {msg.cards.map((card) => (
                          <UiCardRenderer
                            key={card.id}
                            card={card}
                            onAction={onCardAction}
                            onOpenFile={(path) => openThing(`file:${path}`)}
                            onOpenLiveView={onOpenLiveView}
                          />
                        ))}
                      </div>
                    )}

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
                            loading={publishingMsgId === msg.id}
                            onClick={() => void handlePublishInteractiveReply()}
                            className="h-7 gap-1.5 px-2 text-xs text-ink-2 hover:text-ink"
                          >
                            <Globe className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                            <span>
                              {publishedByMsg[msg.id] ? "Republish page" : "Publish as interactive page"}
                            </span>
                          </Button>
                        </div>

                        {publishedByMsg[msg.id] && (
                          <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-hairline bg-board px-3 py-2 text-xs">
                            <span className="font-medium text-ink">Interactive page ready</span>
                            <div className="flex flex-wrap items-center gap-3">
                              <a
                                href={publishedByMsg[msg.id].live_url}
                                target="_blank"
                                rel="noreferrer"
                                className="inline-flex items-center gap-1 font-medium text-blue hover:underline"
                              >
                                <span>Open page</span>
                                <ExternalLink className="size-3" strokeWidth={1.5} aria-hidden="true" />
                              </a>
                              <a
                                href={publishedByMsg[msg.id].markdown_url}
                                target="_blank"
                                rel="noreferrer"
                                className="inline-flex items-center gap-1 text-xs text-ink-2 hover:text-ink hover:underline"
                              >
                                <span>Markdown copy</span>
                              </a>
                            </div>
                          </div>
                        )}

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
                                Pick a recurring cadence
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
                                  <span className="text-xs font-medium text-ink">{c.label}</span>
                                  <span className="font-mono text-xs font-normal text-ink-2">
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

              {(busy || thoughts.length > 0) && (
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

      {/* Calm Track-Until-Done Goal Card Panel */}
      {goalPanelOpen && (
        <div className="w-full min-w-0 shrink-0 border-t border-hairline bg-board px-3 py-3 sm:px-6">
          <div className="mx-auto flex w-full min-w-0 max-w-[760px] flex-col gap-3 rounded-lg border border-hairline bg-surface p-3.5 shadow-card">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Target className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
                <span className="text-sm font-medium text-ink">Track until done</span>
              </div>
              <Button
                variant="ghost"
                size="icon-xs"
                aria-label="Close goal tracker"
                onClick={() => setGoalPanelOpen(false)}
              >
                <X className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
              </Button>
            </div>

            <form onSubmit={(e) => void handleCreateGoal(e)} className="flex flex-col gap-2">
              <div className="grid min-w-0 gap-2 sm:grid-cols-2">
                <Input
                  value={goalTitle}
                  onChange={(e) => setGoalTitle(e.target.value)}
                  aria-label="Goal title"
                  placeholder="Goal title (e.g. Zero broken invoice formulas)"
                  className="text-sm"
                />
                <Input
                  value={goalObjective}
                  onChange={(e) => setGoalObjective(e.target.value)}
                  aria-label="Goal objective"
                  placeholder="Target outcome (distinct from a recurring schedule)"
                  className="text-sm"
                />
              </div>
              <div className="grid min-w-0 gap-2 sm:grid-cols-4">
                <Input
                  value={goalMetric}
                  onChange={(e) => setGoalMetric(e.target.value)}
                  aria-label="Finish line check"
                  placeholder="Check (e.g. Verified rows)"
                  className="text-sm"
                />
                <Input
                  type="number"
                  step="any"
                  value={goalTarget}
                  onChange={(e) => setGoalTarget(e.target.value)}
                  aria-label="Target value"
                  placeholder="Target"
                  className="font-mono text-sm"
                />
                <Input
                  type="number"
                  min={1}
                  value={goalMaxCycles}
                  onChange={(e) => setGoalMaxCycles(e.target.value)}
                  aria-label="Max cycles"
                  placeholder="Max steps"
                  className="font-mono text-sm"
                />
                <Input
                  type="number"
                  step="0.1"
                  min={0.1}
                  value={goalMaxBudget}
                  onChange={(e) => setGoalMaxBudget(e.target.value)}
                  aria-label="Budget cap USD"
                  placeholder="Budget $"
                  className="font-mono text-sm"
                />
              </div>
              <div className="flex items-center justify-end">
                <Button
                  type="submit"
                  size="xs"
                  loading={savingGoal}
                  disabled={!goalTitle.trim() || !goalObjective.trim()}
                >
                  <Plus className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                  Start goal card
                </Button>
              </div>
            </form>

            {goals.length > 0 && (
              <ul className="flex max-h-48 flex-col gap-2 overflow-y-auto border-t border-hairline pt-2.5">
                {goals.map((g) => (
                  <li
                    key={g.id}
                    className="flex flex-wrap items-center justify-between gap-2 rounded-md bg-board px-3 py-2 text-xs"
                  >
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="font-medium text-ink">{scrubUserText(g.title)}</span>
                        <PhasePill
                          phase={g.status}
                          tone={g.status === "achieved" ? "active" : g.status === "active" ? "info" : "inactive"}
                        />
                      </div>
                      <div className="mt-0.5 flex flex-wrap items-center gap-2 text-ink-2">
                        <span>{scrubUserText(g.objective)}</span>
                        <span>
                          <span className="font-mono tabular-nums">
                            {g.cycles_run}/{g.max_cycles}
                          </span>{" "}
                          steps
                        </span>
                        <span className="font-mono tabular-nums">
                          ${g.cost_usd.toFixed(2)} / ${g.max_cost_usd.toFixed(2)}
                        </span>
                      </div>
                    </div>
                    {g.status === "active" && (
                      <div className="flex shrink-0 items-center gap-1.5">
                        <Button
                          variant="outline"
                          size="xs"
                          onClick={async () => {
                            const r = await tickGoal(g.id);
                            if (r.ok) {
                              setGoals((prev) => prev.map((x) => (x.id === g.id ? r.data.goal : x)));
                              toast.success("Ran goal check.");
                            } else {
                              toast.error(r.error || "Could not advance goal.");
                            }
                          }}
                        >
                          Check step
                        </Button>
                        <Button
                          variant="ghost"
                          size="xs"
                          onClick={async () => {
                            const r = await stopGoal(g.id);
                            if (r.ok) {
                              setGoals((prev) => prev.map((x) => (x.id === g.id ? r.data.goal : x)));
                              toast.success("Stopped goal loop.");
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
          </div>
        </div>
      )}

      {/* Single floating COSS InputGroup composer */}
      <div className="w-full min-w-0 shrink-0 px-3 pt-2 pb-4 sm:px-6 sm:pb-5">
        <div className="mx-auto w-full min-w-0 max-w-[760px]">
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

          <input
            ref={fileInputRef}
            type="file"
            multiple
            className="sr-only"
            aria-label="Upload workspace files"
            onChange={handleFileChange}
          />

          <InputGroup className="box-border w-full min-w-0 max-w-full rounded-panel border border-hairline bg-surface p-1.5 shadow-card">
            <InputGroupTextarea
              ref={textareaRef}
              id="composer-input"
              data-composer-input="1"
              aria-label={`Message ${agentName}`}
              placeholder={`Ask ${agentName} to research, draft, analyze, or coordinate a task…`}
              rows={2}
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              onKeyDown={handleKeyDown}
              className="min-h-[52px] resize-none border-0 bg-transparent px-3 py-2 text-sm text-ink shadow-none focus-visible:ring-0"
            />
            <InputGroupAddon align="block-end" className="flex-wrap justify-between gap-1 px-1.5 pb-1">
              <div className="flex items-center gap-1">
                <Tooltip>
                  <TooltipTrigger
                    render={
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label="Attach files"
                        onClick={() => {
                          setAttachHint(true);
                          announce("Choose files from your device to attach");
                          fileInputRef.current?.click();
                        }}
                      >
                        <Paperclip className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
                      </Button>
                    }
                  />
                  <TooltipContent>Attach files</TooltipContent>
                </Tooltip>

                <VoiceDrawer
                  threadId={threadId}
                  agentName={agentName}
                  onTranscriptSent={() => onVoiceTranscript()}
                />

                <Button
                  variant="ghost"
                  size="xs"
                  aria-label="Track until done"
                  onClick={() => setGoalPanelOpen((v) => !v)}
                  className="h-7 gap-1 px-2 text-xs text-ink-2 hover:text-ink"
                >
                  <Target className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
                  <span className="hidden sm:inline">Track until done</span>
                  {goals.filter((g) => g.status === "active").length > 0 && (
                    <span className="rounded-chip bg-track px-1.5 font-mono text-xs text-ink tabular-nums">
                      {goals.filter((g) => g.status === "active").length}
                    </span>
                  )}
                </Button>
              </div>

              {busy ? (
                <Button variant="outline" size="sm" onClick={() => void onCancel()}>
                  <Square className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                  Stop
                </Button>
              ) : (
                <Button
                  variant="default"
                  size="sm"
                  disabled={!draft.trim()}
                  onClick={() => void onSend()}
                >
                  <Send className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                  Send task
                </Button>
              )}
            </InputGroupAddon>
          </InputGroup>
        </div>
      </div>
    </section>
  );
}
