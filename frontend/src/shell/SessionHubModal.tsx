import { useCallback, useEffect, useState } from "react";
import {
  BookOpen,
  Brain,
  Check,
  Clock,
  Layers,
  MessageSquare,
  Plus,
  RefreshCw,
  Send,
  ShieldCheck,
  TrendingDown,
} from "lucide-react";
import { toast } from "sonner";
import { PanelModal } from "@/shell/PanelModal";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import {
  createCompanyLesson,
  createSubSession,
  fetchCompanyLessons,
  fetchEconomyStats,
  fetchHindsightMemory,
  fetchSessionsOverview,
  postSessionBoard,
  reflectHindsightMemory,
  retainHindsightMemory,
  type CompanyLesson,
  type EconomyStatsPayload,
  type HindsightCounts,
  type HindsightKind,
  type HindsightMemoryItem,
  type ManagedSession,
  type SessionBoardMessage,
  type SessionRank,
} from "@/lib/api";
import { cn } from "@/lib/utils";
import { relTime } from "@/lib/words";

type HubTab = "sessions" | "memory" | "lessons";

const RANK_OPTIONS: { value: SessionRank; label: string }[] = [
  { value: "knight", label: "Knight (Builder)" },
  { value: "scout", label: "Scout (Researcher)" },
  { value: "sentinel", label: "Sentinel (Reviewer)" },
  { value: "tactician", label: "Tactician (Planner)" },
];

const KIND_LABELS: Record<string, string> = {
  world: "World",
  experience: "Experience",
  opinion: "Opinion",
  mental_model: "Mental Model",
};

function formatCount(n: number): string {
  if (!Number.isFinite(n)) return "0";
  return n.toLocaleString();
}

export function SessionHubModal({
  open,
  onOpenChange,
  onOpenThread,
  onSessionsChanged,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onOpenThread: (threadId: string) => void;
  onSessionsChanged?: () => void;
}) {
  const [tab, setTab] = useState<HubTab>("sessions");

  // Tab 1: Sub-Chats & Board
  const [mainSession, setMainSession] = useState<ManagedSession | null>(null);
  const [subSessions, setSubSessions] = useState<ManagedSession[]>([]);
  const [boardMessages, setBoardMessages] = useState<SessionBoardMessage[]>([]);
  const [loadingSessions, setLoadingSessions] = useState(false);
  const [sessionsErr, setSessionsErr] = useState("");
  const [subTitle, setSubTitle] = useState("");
  const [subScope, setSubScope] = useState("");
  const [subRank, setSubRank] = useState<SessionRank>("knight");
  const [subTask, setSubTask] = useState("");
  const [creatingSub, setCreatingSub] = useState(false);
  const [boardTarget, setBoardTarget] = useState("main");
  const [boardTag, setBoardTag] = useState("[handoff]");
  const [boardText, setBoardText] = useState("");
  const [postingBoard, setPostingBoard] = useState(false);

  // Tab 2: Hindsight Memory
  const [memoryItems, setMemoryItems] = useState<HindsightMemoryItem[]>([]);
  const [memoryCounts, setMemoryCounts] = useState<HindsightCounts>({
    world: 0,
    experience: 0,
    opinion: 0,
    mental_model: 0,
  });
  const [memoryQuery, setMemoryQuery] = useState("");
  const [memoryKindFilter, setMemoryKindFilter] = useState<string>("");
  const [loadingMemory, setLoadingMemory] = useState(false);
  const [memoryErr, setMemoryErr] = useState("");
  const [reflecting, setReflecting] = useState(false);
  const [newMemKind, setNewMemKind] = useState<HindsightKind>("world");
  const [newMemContent, setNewMemContent] = useState("");
  const [newMemEntities, setNewMemEntities] = useState("");
  const [newMemConfidence, setNewMemConfidence] = useState("0.85");
  const [retainingMem, setRetainingMem] = useState(false);

  // Tab 3: Shared Lessons & Savings
  const [lessons, setLessons] = useState<CompanyLesson[]>([]);
  const [economy, setEconomy] = useState<EconomyStatsPayload | null>(null);
  const [loadingLessons, setLoadingLessons] = useState(false);
  const [lessonsErr, setLessonsErr] = useState("");
  const [lessonDomain, setLessonDomain] = useState("general");
  const [lessonCue, setLessonCue] = useState("");
  const [lessonBody, setLessonBody] = useState("");
  const [savingLesson, setSavingLesson] = useState(false);

  const loadSessions = useCallback(async () => {
    setLoadingSessions(true);
    setSessionsErr("");
    const r = await fetchSessionsOverview();
    setLoadingSessions(false);
    if (!r.ok) {
      setSessionsErr(r.error || "Could not load sessions overview.");
      return;
    }
    setMainSession(r.data.main_session);
    setSubSessions(r.data.sub_sessions);
    setBoardMessages(r.data.board_messages);
  }, []);

  const loadMemory = useCallback(async () => {
    setLoadingMemory(true);
    setMemoryErr("");
    const r = await fetchHindsightMemory({
      query: memoryQuery,
      kind: memoryKindFilter,
      top: 30,
    });
    setLoadingMemory(false);
    if (!r.ok) {
      setMemoryErr(r.error || "Could not load Hindsight memory.");
      return;
    }
    setMemoryItems(r.data.items);
    setMemoryCounts(r.data.counts);
  }, [memoryQuery, memoryKindFilter]);

  const loadLessonsAndEconomy = useCallback(async () => {
    setLoadingLessons(true);
    setLessonsErr("");
    const [lRes, eRes] = await Promise.all([
      fetchCompanyLessons({ top: 30 }),
      fetchEconomyStats(),
    ]);
    setLoadingLessons(false);
    if (!lRes.ok) {
      setLessonsErr(lRes.error || "Could not load company lessons.");
    } else {
      setLessons(lRes.data.lessons);
    }
    if (eRes.ok) {
      setEconomy(eRes.data);
    }
  }, []);

  useEffect(() => {
    if (!open) return;
    void loadSessions();
    void loadMemory();
    void loadLessonsAndEconomy();
  }, [open, loadSessions, loadMemory, loadLessonsAndEconomy]);

  const handleCreateSub = async (e: React.FormEvent) => {
    e.preventDefault();
    if (creatingSub) return;
    setCreatingSub(true);
    const r = await createSubSession({
      title: subTitle.trim() || undefined,
      scope: subScope.trim() || undefined,
      rank: subRank,
      task: subTask.trim() || undefined,
    });
    setCreatingSub(false);
    if (!r.ok) {
      toast.error(r.error || "Could not create sub-chat.");
      return;
    }
    setSubTitle("");
    setSubScope("");
    setSubTask("");
    toast.success("Created new sub-chat.");
    onSessionsChanged?.();
    await loadSessions();
  };

  const handlePostBoard = async (e: React.FormEvent) => {
    e.preventDefault();
    const clean = boardText.trim();
    if (!clean || postingBoard) return;
    setPostingBoard(true);
    const r = await postSessionBoard({
      from_session: "main",
      to_session: boardTarget,
      tag: boardTag,
      text: clean,
    });
    setPostingBoard(false);
    if (!r.ok) {
      toast.error(r.error || "Could not post board message.");
      return;
    }
    setBoardText("");
    toast.success("Posted message to session board.");
    await loadSessions();
  };

  const handleReflect = async () => {
    if (reflecting) return;
    setReflecting(true);
    const r = await reflectHindsightMemory({
      query: memoryQuery.trim() || undefined,
    });
    setReflecting(false);
    if (!r.ok) {
      toast.error(r.error || "Could not consolidate memories.");
      return;
    }
    toast.success("Consolidated Hindsight memories into a mental model.");
    await loadMemory();
  };

  const handleRetainMemory = async (e: React.FormEvent) => {
    e.preventDefault();
    const clean = newMemContent.trim();
    if (!clean || retainingMem) return;
    const entities = newMemEntities
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    const conf = Number(newMemConfidence);
    setRetainingMem(true);
    const r = await retainHindsightMemory({
      kind: newMemKind,
      content: clean,
      entities: entities.length > 0 ? entities : undefined,
      confidence: newMemKind === "opinion" && Number.isFinite(conf) ? Math.min(1, Math.max(0, conf)) : undefined,
    });
    setRetainingMem(false);
    if (!r.ok) {
      toast.error(r.error || "Could not save memory item.");
      return;
    }
    setNewMemContent("");
    setNewMemEntities("");
    toast.success("Saved to Hindsight memory.");
    await loadMemory();
  };

  const handleCreateLesson = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!lessonCue.trim() || !lessonBody.trim() || savingLesson) return;
    setSavingLesson(true);
    const r = await createCompanyLesson({
      domain: lessonDomain.trim() || "general",
      cue: lessonCue.trim(),
      lesson: lessonBody.trim(),
    });
    setSavingLesson(false);
    if (!r.ok) {
      toast.error(r.error || "Could not save lesson.");
      return;
    }
    setLessonCue("");
    setLessonBody("");
    toast.success("Saved company-wide lesson.");
    await loadLessonsAndEconomy();
  };

  return (
    <PanelModal
      open={open}
      onOpenChange={onOpenChange}
      title="Agent Hub"
      description="Coordinate your Main Teammate, managed sub-chats, Hindsight memory bank, shared lessons, and token savings."
      panelId="session-hub-modal"
      className="max-w-3xl"
    >
      <Tabs value={tab} onValueChange={(v) => setTab(v as HubTab)} className="flex flex-col gap-3">
        <TabsList aria-label="Agent Hub sections" className="w-full flex-wrap sm:w-fit">
          <TabsTrigger value="sessions" data-id="hub-sessions" className="max-md:min-h-11 gap-1.5">
            <Layers className="size-3.5" strokeWidth={1.5} aria-hidden />
            <span>Sub-Chats &amp; Board</span>
          </TabsTrigger>
          <TabsTrigger value="memory" data-id="hub-memory" className="max-md:min-h-11 gap-1.5">
            <Brain className="size-3.5" strokeWidth={1.5} aria-hidden />
            <span>Hindsight Memory</span>
          </TabsTrigger>
          <TabsTrigger value="lessons" data-id="hub-lessons" className="max-md:min-h-11 gap-1.5">
            <BookOpen className="size-3.5" strokeWidth={1.5} aria-hidden />
            <span>Shared Lessons &amp; Savings</span>
          </TabsTrigger>
        </TabsList>

        {/* TAB 1: SUB-CHATS & BOARD */}
        <TabsContent value="sessions" className="flex flex-col gap-3.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <p className="text-xs text-ink-2">
              Your Main Teammate coordinates focused sub-chats and tracks handoffs on the internal board.
            </p>
            <Button
              type="button"
              size="xs"
              variant="outline"
              disabled={loadingSessions}
              className="max-md:min-h-11 gap-1.5"
              onClick={() => void loadSessions()}
            >
              <RefreshCw className={cn("size-3.5", loadingSessions && "motion-safe:animate-spin")} strokeWidth={1.5} aria-hidden />
              <span>Refresh</span>
            </Button>
          </div>

          {sessionsErr && (
            <p role="alert" className="rounded-sm border border-hairline bg-status-stopped-bg px-3 py-2 text-xs text-status-stopped-fg">
              {sessionsErr}
            </p>
          )}

          {/* Main Session Card */}
          <div
            id="hub-main-session"
            className="flex flex-wrap items-center justify-between gap-2 rounded-card border border-hairline bg-board/50 p-3.5"
          >
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-center gap-2">
                <ShieldCheck className="size-4 text-blue" strokeWidth={1.75} aria-hidden />
                <span className="text-sm font-medium text-ink">
                  {mainSession?.title || "Main Teammate"}
                </span>
                <span className="rounded-chip border border-hairline bg-surface px-2 py-0.5 text-xs font-medium text-ink">
                  commander
                </span>
              </div>
              <p className="mt-0.5 text-xs text-ink-2">
                {mainSession?.summary || "Remembers everything · coordinates all sub-chats"}
              </p>
            </div>
            <Button
              type="button"
              size="sm"
              variant="outline"
              className="min-h-11 shrink-0 md:min-h-9"
              onClick={() => {
                onOpenThread(mainSession?.id || "main");
                onOpenChange(false);
              }}
            >
              Open
            </Button>
          </div>

          {/* New Sub-Chat Form */}
          <form
            id="hub-new-sub-form"
            onSubmit={(e) => void handleCreateSub(e)}
            className="flex flex-col gap-2.5 rounded-card border border-hairline bg-board/40 p-3.5"
          >
            <h3 className="text-sm font-medium text-ink">Start a Sub-Chat</h3>
            <div className="grid gap-2 sm:grid-cols-3">
              <div className="flex flex-col gap-1">
                <label htmlFor="hub-sub-title" className="text-xs font-medium text-ink-2">
                  Title
                </label>
                <Input
                  id="hub-sub-title"
                  value={subTitle}
                  onChange={(e) => setSubTitle(e.target.value)}
                  placeholder="Q4 Vendor Review"
                  className="min-h-11 bg-surface text-xs md:min-h-9"
                />
              </div>
              <div className="flex flex-col gap-1">
                <label htmlFor="hub-sub-scope" className="text-xs font-medium text-ink-2">
                  Scope
                </label>
                <Input
                  id="hub-sub-scope"
                  value={subScope}
                  onChange={(e) => setSubScope(e.target.value)}
                  placeholder="contracts/"
                  className="min-h-11 bg-surface text-xs md:min-h-9"
                />
              </div>
              <div className="flex flex-col gap-1">
                <label htmlFor="hub-sub-rank" className="text-xs font-medium text-ink-2">
                  Fleet rank
                </label>
                <select
                  id="hub-sub-rank"
                  value={subRank}
                  onChange={(e) => setSubRank(e.target.value as SessionRank)}
                  className="min-h-11 rounded-sm border border-hairline bg-surface px-2.5 text-xs text-ink md:min-h-9"
                >
                  {RANK_OPTIONS.map((opt) => (
                    <option key={opt.value} value={opt.value}>
                      {opt.label}
                    </option>
                  ))}
                </select>
              </div>
            </div>
            <div className="flex flex-wrap items-end gap-2">
              <div className="flex min-w-0 flex-1 flex-col gap-1">
                <label htmlFor="hub-sub-task" className="text-xs font-medium text-ink-2">
                  Assignment (optional)
                </label>
                <Input
                  id="hub-sub-task"
                  value={subTask}
                  onChange={(e) => setSubTask(e.target.value)}
                  placeholder="Audit renewal terms and post [done] back to main…"
                  className="min-h-11 bg-surface text-xs md:min-h-9"
                />
              </div>
              <Button
                id="hub-create-sub-btn"
                type="submit"
                size="sm"
                disabled={creatingSub}
                className="min-h-11 shrink-0 gap-1.5 md:min-h-9"
              >
                <Plus className="size-3.5" strokeWidth={1.5} aria-hidden />
                <span>{creatingSub ? "Creating…" : "New Sub-Chat"}</span>
              </Button>
            </div>
          </form>

          {/* Sub-Chats List */}
          <div className="flex flex-col gap-2">
            <h3 className="text-xs font-medium text-ink-2">
              Managed Sub-Chats ({subSessions.length})
            </h3>
            {subSessions.length === 0 ? (
              <p className="rounded-card border border-hairline bg-board/40 p-3 text-xs text-ink-2">
                No sub-chats yet. Start one above to split focused work while keeping shared memory.
              </p>
            ) : (
              <div className="flex flex-col gap-2">
                {subSessions.map((s) => (
                  <div
                    key={s.id}
                    data-hub-sub={s.id}
                    className="flex flex-wrap items-center justify-between gap-2 rounded-card border border-hairline bg-surface p-3"
                  >
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-1.5">
                        {s.status === "done" ? (
                          <Check className="size-3.5 text-dot-green" strokeWidth={1.75} aria-hidden />
                        ) : s.status === "waiting" ? (
                          <Clock className="size-3.5 text-dot-amber" strokeWidth={1.75} aria-hidden />
                        ) : (
                          <MessageSquare className="size-3.5 text-blue" strokeWidth={1.5} aria-hidden />
                        )}
                        <span className="text-sm font-medium text-ink [overflow-wrap:anywhere]">
                          {s.title || s.id}
                        </span>
                        {s.rank && (
                          <span className="rounded-chip border border-hairline bg-board px-2 py-0.5 text-xs text-ink-2">
                            {s.rank}
                          </span>
                        )}
                        {s.status && (
                          <span className="rounded-chip bg-track px-2 py-0.5 text-xs text-ink-2">
                            {s.status}
                          </span>
                        )}
                      </div>
                      {(s.summary || s.scope) && (
                        <p className="mt-1 text-xs text-ink-2 [overflow-wrap:anywhere]">
                          {s.scope ? `Scope: ${s.scope}` : ""}
                          {s.scope && s.summary ? " · " : ""}
                          {s.summary || ""}
                        </p>
                      )}
                    </div>
                    <Button
                      type="button"
                      size="xs"
                      variant="outline"
                      className="max-md:min-h-11 shrink-0"
                      onClick={() => {
                        onOpenThread(s.id);
                        onOpenChange(false);
                      }}
                    >
                      Open
                    </Button>
                  </div>
                ))}
              </div>
            )}
          </div>

          {/* Internal Session Board */}
          <section className="flex flex-col gap-2.5 rounded-card border border-hairline bg-board/40 p-3.5">
            <h3 className="text-sm font-medium text-ink">
              Session Board ({boardMessages.length})
            </h3>
            {boardMessages.length === 0 ? (
              <p className="text-xs text-ink-2">No internal handoff messages yet.</p>
            ) : (
              <ul className="flex max-h-48 flex-col gap-1.5 overflow-y-auto">
                {boardMessages.slice(-20).map((m) => (
                  <li
                    key={m.seq}
                    className="rounded-sm border border-hairline bg-surface px-3 py-2 text-xs"
                  >
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span className="mono font-medium text-ink">
                        #{m.seq} {m.from_session || "session"} → {m.to_session || "main"}
                      </span>
                      <div className="flex items-center gap-1.5">
                        {m.tag && (
                          <span className="rounded-chip bg-board px-1.5 py-0.5 text-xs text-ink-2">
                            {m.tag}
                          </span>
                        )}
                        {m.ts_ms ? (
                          <span className="mono text-xs text-ink-2">{relTime(m.ts_ms)}</span>
                        ) : null}
                      </div>
                    </div>
                    <p className="mt-1 text-xs leading-5 text-ink-2 [overflow-wrap:anywhere]">
                      {m.text}
                    </p>
                  </li>
                ))}
              </ul>
            )}

            <form onSubmit={(e) => void handlePostBoard(e)} className="flex flex-wrap items-end gap-2 border-t border-hairline pt-2.5">
              <div className="flex flex-col gap-1">
                <label htmlFor="hub-board-target" className="text-xs font-medium text-ink-2">
                  To
                </label>
                <select
                  id="hub-board-target"
                  value={boardTarget}
                  onChange={(e) => setBoardTarget(e.target.value)}
                  className="min-h-11 rounded-sm border border-hairline bg-surface px-2.5 text-xs text-ink md:min-h-9"
                >
                  <option value="main">main</option>
                  {subSessions.map((s) => (
                    <option key={s.id} value={s.id}>
                      {s.title || s.id}
                    </option>
                  ))}
                </select>
              </div>
              <div className="flex flex-col gap-1">
                <label htmlFor="hub-board-tag" className="text-xs font-medium text-ink-2">
                  Tag
                </label>
                <select
                  id="hub-board-tag"
                  value={boardTag}
                  onChange={(e) => setBoardTag(e.target.value)}
                  className="min-h-11 rounded-sm border border-hairline bg-surface px-2.5 text-xs text-ink md:min-h-9"
                >
                  <option value="[handoff]">[handoff]</option>
                  <option value="[done]">[done]</option>
                  <option value="[verified]">[verified]</option>
                  <option value="[blocked]">[blocked]</option>
                </select>
              </div>
              <div className="flex min-w-0 flex-1 flex-col gap-1">
                <label htmlFor="hub-board-text" className="text-xs font-medium text-ink-2">
                  Message
                </label>
                <Input
                  id="hub-board-text"
                  value={boardText}
                  onChange={(e) => setBoardText(e.target.value)}
                  placeholder="Post a coordination note or handoff…"
                  className="min-h-11 bg-surface text-xs md:min-h-9"
                />
              </div>
              <Button
                type="submit"
                size="sm"
                disabled={postingBoard || !boardText.trim()}
                className="min-h-11 shrink-0 gap-1.5 md:min-h-9"
              >
                <Send className="size-3.5" strokeWidth={1.5} aria-hidden />
                <span>Post</span>
              </Button>
            </form>
          </section>
        </TabsContent>

        {/* TAB 2: HINDSIGHT MEMORY */}
        <TabsContent value="memory" className="flex flex-col gap-3.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-1.5 text-xs">
              <span className="rounded-chip border border-hairline bg-board px-2 py-0.5 text-ink">
                World: <strong className="mono">{memoryCounts.world}</strong>
              </span>
              <span className="rounded-chip border border-hairline bg-board px-2 py-0.5 text-ink">
                Experience: <strong className="mono">{memoryCounts.experience}</strong>
              </span>
              <span className="rounded-chip border border-hairline bg-board px-2 py-0.5 text-ink">
                Opinions: <strong className="mono">{memoryCounts.opinion}</strong>
              </span>
              <span className="rounded-chip border border-hairline bg-board px-2 py-0.5 text-ink">
                Mental Models: <strong className="mono">{memoryCounts.mental_model}</strong>
              </span>
            </div>
            <Button
              id="hub-hindsight-reflect-btn"
              type="button"
              size="sm"
              disabled={reflecting}
              className="min-h-11 gap-1.5 md:min-h-9"
              onClick={() => void handleReflect()}
            >
              <Brain className="size-3.5" strokeWidth={1.5} aria-hidden />
              <span>{reflecting ? "Consolidating…" : "Reflect & Consolidate"}</span>
            </Button>
          </div>

          <div className="flex flex-wrap items-end gap-2">
            <div className="flex min-w-0 flex-1 flex-col gap-1">
              <label htmlFor="hub-memory-query" className="text-xs font-medium text-ink-2">
                Search memory
              </label>
              <Input
                id="hub-memory-query"
                value={memoryQuery}
                onChange={(e) => setMemoryQuery(e.target.value)}
                placeholder="Search facts, lessons, or entities…"
                className="min-h-11 bg-surface text-xs md:min-h-9"
              />
            </div>
            <div className="flex flex-col gap-1">
              <label htmlFor="hub-memory-kind-filter" className="text-xs font-medium text-ink-2">
                Network
              </label>
              <select
                id="hub-memory-kind-filter"
                value={memoryKindFilter}
                onChange={(e) => setMemoryKindFilter(e.target.value)}
                className="min-h-11 rounded-sm border border-hairline bg-surface px-2.5 text-xs text-ink md:min-h-9"
              >
                <option value="">All networks</option>
                <option value="world">World</option>
                <option value="experience">Experience</option>
                <option value="opinion">Opinions</option>
                <option value="mental_model">Mental Models</option>
              </select>
            </div>
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={loadingMemory}
              className="min-h-11 gap-1.5 md:min-h-9"
              onClick={() => void loadMemory()}
            >
              <RefreshCw className={cn("size-3.5", loadingMemory && "motion-safe:animate-spin")} strokeWidth={1.5} aria-hidden />
              <span>Search</span>
            </Button>
          </div>

          {memoryErr && (
            <p role="alert" className="rounded-sm border border-hairline bg-status-stopped-bg px-3 py-2 text-xs text-status-stopped-fg">
              {memoryErr}
            </p>
          )}

          {/* Add Memory Form */}
          <form
            id="hub-add-memory-form"
            onSubmit={(e) => void handleRetainMemory(e)}
            className="flex flex-col gap-2 rounded-card border border-hairline bg-board/40 p-3.5"
          >
            <h3 className="text-sm font-medium text-ink">Add Memory</h3>
            <div className="grid gap-2 sm:grid-cols-3">
              <div className="flex flex-col gap-1">
                <label htmlFor="hub-new-mem-kind" className="text-xs font-medium text-ink-2">
                  Type
                </label>
                <select
                  id="hub-new-mem-kind"
                  value={newMemKind}
                  onChange={(e) => setNewMemKind(e.target.value as HindsightKind)}
                  className="min-h-11 rounded-sm border border-hairline bg-surface px-2.5 text-xs text-ink md:min-h-9"
                >
                  <option value="world">World fact</option>
                  <option value="experience">Experience</option>
                  <option value="opinion">Opinion</option>
                  <option value="mental_model">Mental Model</option>
                </select>
              </div>
              <div className="flex flex-col gap-1">
                <label htmlFor="hub-new-mem-entities" className="text-xs font-medium text-ink-2">
                  Entities (comma-separated)
                </label>
                <Input
                  id="hub-new-mem-entities"
                  value={newMemEntities}
                  onChange={(e) => setNewMemEntities(e.target.value)}
                  placeholder="Acme Corp, Q4 Budget"
                  className="min-h-11 bg-surface text-xs md:min-h-9"
                />
              </div>
              {newMemKind === "opinion" && (
                <div className="flex flex-col gap-1">
                  <label htmlFor="hub-new-mem-conf" className="text-xs font-medium text-ink-2">
                    Confidence (0.0 – 1.0)
                  </label>
                  <Input
                    id="hub-new-mem-conf"
                    value={newMemConfidence}
                    onChange={(e) => setNewMemConfidence(e.target.value)}
                    placeholder="0.85"
                    className="min-h-11 bg-surface text-xs md:min-h-9"
                  />
                </div>
              )}
            </div>
            <div className="flex flex-wrap items-end gap-2">
              <div className="flex min-w-0 flex-1 flex-col gap-1">
                <label htmlFor="hub-new-mem-content" className="text-xs font-medium text-ink-2">
                  Memory note
                </label>
                <Input
                  id="hub-new-mem-content"
                  value={newMemContent}
                  onChange={(e) => setNewMemContent(e.target.value)}
                  placeholder="Remember a convention, fact, or preference…"
                  className="min-h-11 bg-surface text-xs md:min-h-9"
                />
              </div>
              <Button
                type="submit"
                size="sm"
                variant="outline"
                disabled={retainingMem || !newMemContent.trim()}
                className="min-h-11 shrink-0 gap-1.5 md:min-h-9"
              >
                <Plus className="size-3.5" strokeWidth={1.5} aria-hidden />
                <span>{retainingMem ? "Saving…" : "Save Memory"}</span>
              </Button>
            </div>
          </form>

          {/* Memory Items */}
          {memoryItems.length === 0 ? (
            <p className="rounded-card border border-hairline bg-board/40 p-3 text-xs text-ink-2">
              No Hindsight memories recorded yet.
            </p>
          ) : (
            <ul className="flex max-h-72 flex-col gap-2 overflow-y-auto">
              {memoryItems.map((item) => {
                const confPct =
                  typeof item.confidence === "number"
                    ? Math.round(Math.min(1, Math.max(0, item.confidence)) * 100)
                    : null;
                return (
                  <li
                    key={item.id}
                    className="flex flex-col gap-1.5 rounded-card border border-hairline bg-surface p-3 text-xs"
                  >
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span className="rounded-chip border border-hairline bg-board px-2 py-0.5 text-xs font-medium text-ink">
                        {KIND_LABELS[item.kind] || item.kind}
                      </span>
                      {confPct !== null && (
                        <span className="mono flex items-center gap-2 text-xs text-ink-2">
                          <progress value={confPct} max={100} className="h-2 w-20 accent-blue" />
                          <span>{confPct}% confidence</span>
                        </span>
                      )}
                    </div>
                    <p className="text-sm leading-5 text-ink [overflow-wrap:anywhere]">
                      {item.content}
                    </p>
                    {Array.isArray(item.entities) && item.entities.length > 0 && (
                      <div className="flex flex-wrap gap-1.5">
                        {item.entities.map((ent, idx) => (
                          <span
                            key={`${item.id}-ent-${idx}`}
                            className="rounded-chip bg-track px-2 py-0.5 text-xs text-ink-2"
                          >
                            {ent}
                          </span>
                        ))}
                      </div>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
        </TabsContent>

        {/* TAB 3: SHARED LESSONS & SAVINGS */}
        <TabsContent value="lessons" className="flex flex-col gap-3.5">
          {/* Token & Cost Savings */}
          <section
            id="hub-economy-stats"
            className="flex flex-col gap-2.5 rounded-card border border-hairline bg-board/50 p-3.5"
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <TrendingDown className="size-4 text-blue" strokeWidth={1.5} aria-hidden />
                <h3 className="text-sm font-medium text-ink">Token &amp; Cost Savings</h3>
              </div>
              {economy?.advisor_model_id && (
                <span className="mono rounded-chip border border-hairline bg-surface px-2 py-0.5 text-xs text-ink-2">
                  Advisor: {economy.advisor_model_id}
                </span>
              )}
            </div>
            <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
              <div className="rounded-sm border border-hairline bg-surface p-2.5">
                <p className="text-xs text-ink-2">Est. tokens saved</p>
                <p className="mono mt-0.5 text-base font-medium text-ink">
                  {formatCount(economy?.est_tokens_saved ?? 0)}
                </p>
              </div>
              <div className="rounded-sm border border-hairline bg-surface p-2.5">
                <p className="text-xs text-ink-2">Chars saved</p>
                <p className="mono mt-0.5 text-base font-medium text-ink">
                  {formatCount(economy?.chars_saved ?? 0)}
                </p>
              </div>
              <div className="rounded-sm border border-hairline bg-surface p-2.5">
                <p className="text-xs text-ink-2">Read cache hits</p>
                <p className="mono mt-0.5 text-base font-medium text-ink">
                  {formatCount(economy?.cache_hits ?? 0)}
                </p>
              </div>
              <div className="rounded-sm border border-hairline bg-surface p-2.5">
                <p className="text-xs text-ink-2">Micro-skills</p>
                <p className="mono mt-0.5 text-base font-medium text-ink">
                  {Array.isArray(economy?.active_micro_skills)
                    ? economy.active_micro_skills.length
                    : formatCount(Number(economy?.active_micro_skills ?? 0))}
                </p>
              </div>
            </div>
          </section>

          {/* Company-Wide Lessons */}
          <form
            id="hub-add-lesson-form"
            onSubmit={(e) => void handleCreateLesson(e)}
            className="flex flex-col gap-2 rounded-card border border-hairline bg-board/40 p-3.5"
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h3 className="text-sm font-medium text-ink">Share a Company Lesson</h3>
              <Button
                type="button"
                size="xs"
                variant="outline"
                disabled={loadingLessons}
                className="max-md:min-h-11 gap-1.5"
                onClick={() => void loadLessonsAndEconomy()}
              >
                <RefreshCw className={cn("size-3.5", loadingLessons && "motion-safe:animate-spin")} strokeWidth={1.5} aria-hidden />
                <span>Refresh</span>
              </Button>
            </div>
            <div className="grid gap-2 sm:grid-cols-2">
              <div className="flex flex-col gap-1">
                <label htmlFor="hub-lesson-domain" className="text-xs font-medium text-ink-2">
                  Domain
                </label>
                <Input
                  id="hub-lesson-domain"
                  value={lessonDomain}
                  onChange={(e) => setLessonDomain(e.target.value)}
                  placeholder="finance, operations, general…"
                  className="min-h-11 bg-surface text-xs md:min-h-9"
                />
              </div>
              <div className="flex flex-col gap-1">
                <label htmlFor="hub-lesson-cue" className="text-xs font-medium text-ink-2">
                  When this happens (cue)
                </label>
                <Input
                  id="hub-lesson-cue"
                  value={lessonCue}
                  onChange={(e) => setLessonCue(e.target.value)}
                  placeholder="Exporting monthly spreadsheets…"
                  className="min-h-11 bg-surface text-xs md:min-h-9"
                />
              </div>
            </div>
            <div className="flex flex-col gap-1">
              <label htmlFor="hub-lesson-body" className="text-xs font-medium text-ink-2">
                Lesson learned
              </label>
              <Textarea
                id="hub-lesson-body"
                rows={2}
                value={lessonBody}
                onChange={(e) => setLessonBody(e.target.value)}
                placeholder="Always verify column totals before emailing the team."
                className="bg-surface text-xs text-ink"
              />
            </div>
            <div className="flex justify-end">
              <Button
                type="submit"
                size="sm"
                disabled={savingLesson || !lessonCue.trim() || !lessonBody.trim()}
                className="min-h-11 gap-1.5 md:min-h-9"
              >
                <Plus className="size-3.5" strokeWidth={1.5} aria-hidden />
                <span>{savingLesson ? "Saving…" : "Save Lesson"}</span>
              </Button>
            </div>
          </form>

          {lessonsErr && (
            <p role="alert" className="rounded-sm border border-hairline bg-status-stopped-bg px-3 py-2 text-xs text-status-stopped-fg">
              {lessonsErr}
            </p>
          )}

          {lessons.length === 0 ? (
            <p className="rounded-card border border-hairline bg-board/40 p-3 text-xs text-ink-2">
              No shared company lessons recorded yet.
            </p>
          ) : (
            <ul className="flex max-h-60 flex-col gap-2 overflow-y-auto">
              {lessons.map((l) => (
                <li
                  key={l.id}
                  className="flex flex-col gap-1 rounded-card border border-hairline bg-surface p-3 text-xs"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="rounded-chip border border-hairline bg-board px-2 py-0.5 text-xs font-medium text-ink">
                      {l.domain || "general"}
                    </span>
                    {l.created_ms ? (
                      <span className="mono text-xs text-ink-2">{relTime(l.created_ms)}</span>
                    ) : null}
                  </div>
                  <p className="font-medium text-ink [overflow-wrap:anywhere]">{l.cue}</p>
                  <p className="text-ink-2 [overflow-wrap:anywhere]">{l.lesson}</p>
                </li>
              ))}
            </ul>
          )}
        </TabsContent>
      </Tabs>
    </PanelModal>
  );
}
