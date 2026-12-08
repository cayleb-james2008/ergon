// Unified v0.50 Ergon client state:
// - Single SSE EventSource (/api/runs/stream, shared by all tabs) + /api/session/bootstrap
// - Graceful fallback to /api/status + /api/threads/main + /api/files when talking to pre-v0.50 servers
// - Persistent 1-agent thread, live streaming ThoughtSteps, 7 A2UI cards, Swarms, Files, Tickets, Nodes, Harness, Management
import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import {
  call,
  cancelLiveRun,
  createSupportTicket,
  fetchAuthMe,
  fetchManagementTickets,
  fetchSupportTickets,
  fileUploadBody,
  MAX_UPLOAD_BYTES,
  type AuthMePayload,
  type Status,
  type SupportTicket,
  type WorkspaceFile,
} from "@/lib/api";
import {
  approvePromotion,
  delegateManagementSwarm,
  delegateTicketSolver,
  disconnectManagementNode,
  fetchHarnessStatus,
  fetchManagementAudit,
  fetchManagementNodes,
  fetchManagementSecurity,
  fetchManagementSwarms,
  fetchPromotions,
  fetchSessionBootstrap,
  fetchSwarmDelta,
  fetchSwarmDetail,
  fetchSwarms,
  fetchTicketSolverSwarm,
  killSwarm,
  postChatMessage,
  postSwarmMessage,
  postUiCardAction,
  reconcileHarness,
  rejectPromotion,
  rerollAgentIdentity,
  runManagementNodeAction,
  savedChatMessages,
  scrubUserText,
  switchSwarmWorkerModel,
  updateAgentIdentity,
  DEFAULT_IDENTITY,
  normalizeIdentity,
  type AgentIdentity,
  type AgentToolActivity,
  type ChatMessageEntry,
  type HarnessStatusPayload,
  type ManagementAuditEntry,
  type ManagementNode,
  type ManagementSecurityPayload,
  type ManagementSwarmSummary,
  type PromotionItem,
  type SwarmBoardMessage,
  type SwarmCapture,
  type SwarmDetailPayload,
  type SwarmMember,
  type SwarmPlan,
  type SwarmSummary,
  type ThoughtStep,
  type UiCard,
  type UiCardActionPayload,
} from "@/lib/v050";
import { answerAfterCutOff, mayHaveRun } from "@/lib/cutOff";
import { visibleStreamText } from "../lib/streamText";
import { openSharedStream } from "../lib/sharedStream";
import { announce } from "@/lib/announce";
import { thinkingLine } from "@/lib/thinking";

// Helper re-export removed; use switchSwarmWorkerModel directly.

export type ThemeSetting = "system" | "light" | "dark";
export type UiMode = "simple" | "advanced";
export type AppFace = "today" | "chat" | "library" | "live" | "manage" | "space";

function readStoredTheme(): ThemeSetting {
  try {
    const saved = localStorage.getItem("ergon-theme");
    if (saved === "light" || saved === "dark") return saved;
  } catch {
    // ignore storage failures
  }
  return "system";
}

function getSystemDark(): boolean {
  return typeof window !== "undefined" && Boolean(window.matchMedia?.("(prefers-color-scheme: dark)").matches);
}

function applyThemeToDom(theme: ThemeSetting, osDark: boolean): void {
  const resolved = theme === "system" ? (osDark ? "dark" : "light") : theme;
  document.documentElement.dataset.theme = resolved;
  const meta = document.querySelector<HTMLMetaElement>('meta[name="color-scheme"]');
  if (meta) {
    meta.content = theme === "system" ? "light dark" : theme;
  }
}

export function useThemeSetting(): [ThemeSetting, (next: ThemeSetting) => void] {
  const [theme, setTheme] = useState<ThemeSetting>(readStoredTheme);
  const [osDark, setOsDark] = useState<boolean>(getSystemDark);

  useEffect(() => {
    applyThemeToDom(theme, osDark);
  }, [theme, osDark]);

  useEffect(() => {
    const mq = window.matchMedia?.("(prefers-color-scheme: dark)");
    const onMq = (e: MediaQueryListEvent) => setOsDark(e.matches);
    mq?.addEventListener?.("change", onMq);
    const onStorage = (e: StorageEvent) => {
      if (e.key === null || e.key === "ergon-theme") setTheme(readStoredTheme());
    };
    window.addEventListener("storage", onStorage);
    return () => {
      mq?.removeEventListener?.("change", onMq);
      window.removeEventListener("storage", onStorage);
    };
  }, []);

  const update = useCallback((next: ThemeSetting) => {
    setTheme(next);
    try {
      if (next === "system") localStorage.removeItem("ergon-theme");
      else localStorage.setItem("ergon-theme", next);
    } catch {
      // ignore
    }
    applyThemeToDom(next, getSystemDark());
  }, []);

  return [theme, update];
}

function readStoredUiMode(): UiMode {
  try {
    const q = new URLSearchParams(window.location.search).get("mode");
    if (q === "advanced") return "advanced";
    if (q === "simple") return "simple";
    const saved = localStorage.getItem("ergon-ui-mode");
    if (saved === "advanced" || saved === "simple") return saved;
  } catch {
    // ignore
  }
  return "simple";
}

export function useUiModeSetting(): [UiMode, (m: UiMode) => void] {
  const [mode, setMode] = useState<UiMode>(readStoredUiMode);

  useEffect(() => {
    document.documentElement.dataset.uiMode = mode;
  }, [mode]);

  const update = useCallback((next: UiMode) => {
    setMode(next);
    document.documentElement.dataset.uiMode = next;
    try {
      localStorage.setItem("ergon-ui-mode", next);
    } catch {
      // ignore
    }
  }, []);

  return [mode, update];
}

export function initialFaceFromLocation(serverMode?: "employee" | "manager"): AppFace {
  try {
    const p = window.location.pathname;
    if (p.startsWith("/manage")) return "manage";
    const q = new URLSearchParams(window.location.search).get("face");
    if (q === "live") return "live";
    if (q === "manage") return "manage";
    if (q === "chat") return "chat";
    if (q === "library") return "library";
  } catch {
    // ignore
  }
  if (serverMode === "manager") return "manage";
  return "today";
}

export function useErgonState() {
  const [auth, setAuth] = useState<AuthMePayload | null>(null);
  const [authLoading, setAuthLoading] = useState(true);
  const [status, setStatus] = useState<Status | null>(null);
  const [serverMode, setServerMode] = useState<"employee" | "manager">("employee");
  const [managementCompiled, setManagementCompiled] = useState<boolean>(false);
  const [identity, setIdentity] = useState<AgentIdentity>(DEFAULT_IDENTITY);
  const [face, setFace] = useState<AppFace>(() => initialFaceFromLocation());
  const [splitPane, setSplitPane] = useState(false); // shortcut: closed until a person opens it; open by default once the demo build is out

  // Main persistent thread state
  const [threadId, setThreadId] = useState("main");
  const threadIdRef = useRef(threadId);
  threadIdRef.current = threadId;
  const [messages, setMessages] = useState<ChatMessageEntry[]>([]);
  const [draft, setDraft] = useState("");
  const [attachments, setAttachments] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [activeRunId, setActiveRunId] = useState<string | null>(null);
  const finishedRuns = useRef(new Set<string>());
  const [runStartedMs, setRunStartedMs] = useState<number>(0);

  // Live streaming thoughts & tool activity
  const [thoughts, setThoughts] = useState<ThoughtStep[]>([]);
  const [toolActivities, setToolActivities] = useState<AgentToolActivity[]>([]);

  // Sidebar tasks (swarms) & files
  const [tasks, setTasks] = useState<SwarmSummary[]>([]);
  const [files, setFiles] = useState<WorkspaceFile[]>([]);
  const [selectedSwarmId, setSelectedSwarmId] = useState<string | null>(null);
  const [activeSwarm, setActiveSwarm] = useState<SwarmDetailPayload | null>(null);

  // Support tickets, nodes, harness, management
  const [tickets, setTickets] = useState<SupportTicket[]>([]);
  const [nodes, setNodes] = useState<ManagementNode[]>([]);
  const [harnessStatus, setHarnessStatus] = useState<HarnessStatusPayload | null>(null);
  const [promotions, setPromotions] = useState<PromotionItem[]>([]);
  const [auditEntries, setAuditEntries] = useState<ManagementAuditEntry[]>([]);
  const [auditChainVerified, setAuditChainVerified] = useState<boolean>(true);
  const [managementSwarms, setManagementSwarms] = useState<ManagementSwarmSummary[]>([]);
  const [managementSecurity, setManagementSecurity] = useState<ManagementSecurityPayload | null>(null);
  const [solverSwarm, setSolverSwarm] = useState<SwarmDetailPayload | null>(null);

  const [streamStatus, setStreamStatus] = useState<"connected" | "reconnecting" | "offline">("offline");
  const lastBoardSeqRef = useRef<number>(0);

  const upsertCardInMessages = useCallback((card: UiCard, messageId?: string) => {
    setMessages((prev) => {
      let updated = false;
      const next = prev.map((m) => {
        const cards = m.cards ?? [];
        const idx = cards.findIndex((c) => c.id === card.id);
        if (idx >= 0) {
          updated = true;
          const copy = [...cards];
          copy[idx] = card;
          return { ...m, cards: copy };
        }
        if (messageId && m.id === messageId) {
          updated = true;
          return { ...m, cards: [...cards, card] };
        }
        return m;
      });
      if (updated) return next;
      // Attach to latest assistant message or create one
      const last = next[next.length - 1];
      if (last && last.role === "assistant") {
        return [...next.slice(0, -1), { ...last, cards: [...(last.cards ?? []), card] }];
      }
      return [
        ...next,
        {
          id: messageId || `msg-card-${card.id}`,
          role: "assistant",
          content: "",
          ts_ms: Date.now(),
          cards: [card],
        },
      ];
    });
  }, []);

  // Back from Microsoft's or Google's sign-in page.
  const [signedBack, setSignedBack] = useState(false);
  const [booted, setBooted] = useState(false);
  useEffect(() => {
    const url = new URL(window.location.href);
    const connected = url.searchParams.get("plugin_connected");
    const error = url.searchParams.get("plugin_oauth_error");
    if (!connected && !error) return;
    if (connected && url.searchParams.get("face") === "chat") setSignedBack(true);
    if (connected) toast.success(`${connected === "google" ? "Google" : "Microsoft"} is connected. Your agent can use your mail and calendar now.`);
    else toast.error("The sign-in did not finish. Please try again.", { description: scrubUserText(error ?? "") });
    url.searchParams.delete("plugin_connected");
    url.searchParams.delete("plugin_oauth_error");
    window.history.replaceState(null, "", url);
  }, []);

  const landedRef = useRef(false);
  const loadBootstrap = useCallback(async () => {
    const authRes = await fetchAuthMe();
    if (authRes.ok) {
      setAuth(authRes.data);
      if (authRes.data.auth_required && !authRes.data.authenticated) {
        setAuthLoading(false);
        return;
      }
    }
    setAuthLoading(false);

    const [stRes, bootRes] = await Promise.all([
      call<Status>("/api/status"),
      fetchSessionBootstrap(),
    ]);
    if (stRes.ok) {
      setStatus(stRes.data);
      if (typeof stRes.data.management_compiled === "boolean") {
        setManagementCompiled(stRes.data.management_compiled);
      }
    }

    if (bootRes.ok) {
      const b = bootRes.data;
      const compiled = b.management_compiled !== false;
      setManagementCompiled(compiled);
      setServerMode(compiled && b.mode === "manager" ? "manager" : "employee");
      if (b.identity) {
        setIdentity(normalizeIdentity(b.identity));
      }
      const managerAllowed = authRes.ok && (!authRes.data.auth_required || Boolean(authRes.data.user?.is_admin));
      if (compiled && managerAllowed && (window.location.pathname.startsWith("/manage") || b.mode === "manager")) {
        // Only on the first load: later reloads must not pull an admin off their own desk.
        if (!landedRef.current) setFace((cur) => (cur === "today" && b.mode === "manager" ? "manage" : cur));
      } else if (!compiled || (!managerAllowed && !window.location.pathname.startsWith("/manage"))) {
        setFace((cur) => (cur === "manage" ? "today" : cur));
      }
      landedRef.current = true;
      setBooted(true);
      if (b.main_thread && threadIdRef.current === "main") {
        setThreadId(b.main_thread.id || "main");
        if (Array.isArray(b.main_thread.messages)) {
          // Keep each message's id when the saved copy lands, so the streamed answer settles in place instead of remounting.
          setMessages((prev) => savedChatMessages(b.main_thread!.messages).map((m, i) => (prev[i]?.role === m.role ? { ...m, id: prev[i]!.id } : m)));
        }
      }
      if (Array.isArray(b.tasks)) setTasks(b.tasks);
      if (Array.isArray(b.files)) setFiles(b.files);
      if (b.active_swarm) {
        setActiveSwarm(b.active_swarm);
        setSelectedSwarmId(b.active_swarm.swarm.id);
        const lastSeq = b.active_swarm.board.at(-1)?.seq ?? 0;
        lastBoardSeqRef.current = lastSeq;
      }
      if (Array.isArray(b.tickets)) setTickets(b.tickets);
      if (Array.isArray(b.nodes)) setNodes(b.nodes);
      return;
    }

    // Fallback when running against pre-v0.50 server endpoints
    const [filesRes, swarmsRes, ticketsRes] = await Promise.all([
      call<{ files?: WorkspaceFile[] }>("/api/files"),
      fetchSwarms(),
      fetchSupportTickets(),
    ]);
    if (filesRes.ok) setFiles(filesRes.data.files ?? []);
    if (swarmsRes.ok) setTasks(swarmsRes.data.swarms ?? []);
    if (ticketsRes.ok) setTickets(ticketsRes.data.tickets ?? []);

    const threadRes = await call<{ messages?: ChatMessageEntry[] }>("/api/threads/main");
    if (threadRes.ok && Array.isArray(threadRes.data.messages)) {
      setMessages(savedChatMessages(threadRes.data.messages));
    }
  }, []);

  useEffect(() => {
    void loadBootstrap();
  }, [loadBootstrap]);

  const loadSwarm = useCallback(async (id: string) => {
    // The sidebar lists conversation threads ("tasks") as well as swarms, so the
    // id we are handed is often a plain thread id. Resolve it against the real
    // swarm list first: asking /api/swarms/<thread id> directly is a guaranteed
    // 404 (and the 3 s delta poll would repeat it for as long as the view is open).
    const listed = await fetchSwarms();
    const known = listed.ok
      ? listed.data.swarms.find((sw) => sw.id === id || sw.thread_id === id)
      : undefined;
    if (!known) {
      setSelectedSwarmId(null);
      setActiveSwarm(null);
      lastBoardSeqRef.current = 0;
      return;
    }
    setSelectedSwarmId(known.id);
    const res = await fetchSwarmDetail(known.id);
    if (res.ok) {
      setActiveSwarm(res.data);
      lastBoardSeqRef.current = res.data.board.at(-1)?.seq ?? 0;
    }
  }, []);

  const loadHarness = useCallback(async () => {
    const res = await fetchHarnessStatus();
    if (res.ok) setHarnessStatus(res.data);
  }, []);

  const loadManagementData = useCallback(async () => {
    const [nodesRes, ticketsRes, auditRes, promoRes, swarmsRes, secRes] = await Promise.all([
      fetchManagementNodes(),
      fetchManagementTickets(),
      fetchManagementAudit(),
      fetchPromotions(),
      fetchManagementSwarms(),
      fetchManagementSecurity(),
    ]);
    if (nodesRes.ok) setNodes(nodesRes.data.nodes);
    if (ticketsRes.ok) setTickets(ticketsRes.data.tickets);
    if (auditRes.ok) {
      setAuditEntries(auditRes.data.entries);
      if (typeof auditRes.data.audit_chain_verified === "boolean") {
        setAuditChainVerified(auditRes.data.audit_chain_verified);
      }
    }
    if (promoRes.ok) setPromotions(promoRes.data.promotions);
    if (swarmsRes.ok) setManagementSwarms(swarmsRes.data.swarms);
    if (secRes.ok) setManagementSecurity(secRes.data);
  }, []);

  // Unified SSE stream (/api/runs/stream), gated behind a clean JSON /api/health check
  useEffect(() => {
    if (auth?.auth_required && !auth.authenticated) return;
    if (typeof EventSource === "undefined") return;

    let cancelled = false;
    let close = () => {};

    const onOpen = () => setStreamStatus("connected");
    const onError = () => setStreamStatus("reconnecting");

    const parseData = (ev: MessageEvent): Record<string, unknown> | null => {
      try {
        return JSON.parse(String(ev.data || "{}")) as Record<string, unknown>;
      } catch {
        return null;
      }
    };

    // Goals run in threads of their own: only this chat's runs drive its spinner and text.
    const elsewhere = (d: Record<string, unknown>) =>
      typeof d.thread_id === "string" && d.thread_id !== "" && d.thread_id !== threadIdRef.current;

    const handleRunStarted = (ev: MessageEvent) => {
      const d = parseData(ev);
      if (!d || elsewhere(d)) return;
      setBusy(true);
      setActiveRunId(String(d.run_id || ""));
      setRunStartedMs(typeof d.ts_ms === "number" ? d.ts_ms : Date.now());
    };

    const handleThoughtDelta = (ev: MessageEvent) => {
      const d = parseData(ev);
      if (!d || elsewhere(d)) return;
      const step: ThoughtStep = {
        run_id: typeof d.run_id === "string" ? d.run_id : undefined,
        thread_id: typeof d.thread_id === "string" ? d.thread_id : undefined,
        swarm_id: typeof d.swarm_id === "string" ? d.swarm_id : undefined,
        agent: String(d.agent || "ergon"),
        id: String(d.id || `t-${Date.now()}`),
        stage: scrubUserText(String(d.stage || "Working")),
        text: scrubUserText(String(d.text || "")),
        elapsed_ms: Number(d.elapsed_ms ?? 0),
        done: Boolean(d.done),
        ts_ms: Number(d.ts_ms ?? Date.now()),
      };
      setThoughts((prev) => {
        const idx = prev.findIndex((t) => t.id === step.id);
        // A line that starts again (waiting for the AI a second time) is the newest thing happening.
        if (idx >= 0 && !(prev[idx].done && !step.done)) {
          const next = [...prev];
          next[idx] = step;
          return next;
        }
        return [...prev.filter((t) => t.id !== step.id).slice(-24), step];
      });
    };

    // Raw model text per run, reset on each step; only its readable part is shown.
    const rawStreams = new Map<string, { step: number; raw: string }>();
    // Runs that have looked something up: only then does streamed answer text show as it is written.
    const grounded = new Set<string>();
    const handleStepDone = (ev: MessageEvent) => {
      const d = parseData(ev);
      if (d && !elsewhere(d) && typeof d.run_id === "string") grounded.add(d.run_id);
    };

    const handleTokenDelta = (ev: MessageEvent) => {
      const d = parseData(ev);
      if (!d || elsewhere(d)) return;
      const runId = String(d.run_id || "stream");
      // Server streams carry step_index and are raw protocol text; the browser demo streams plain words.
      const step = typeof d.step_index === "number" ? d.step_index : null;
      let delta = String(d.delta || "");
      let replace = false;
      if (step !== null) {
        const prior = rawStreams.get(runId);
        const raw = (prior?.step === step ? prior.raw : "") + delta;
        rawStreams.set(runId, { step, raw });
        delta = visibleStreamText(raw);
        replace = true;
      }
      delta = scrubUserText(delta);
      if (!delta) return;
      // A first reply, before any lookup ran, is the kind the server turns down (made up, nothing behind it): it shows once the check passes, never as a draft.
      if (!grounded.has(runId)) return;
      setMessages((prev) => {
        const idx = prev.findIndex((m) => m.id === `run-${runId}`);
        if (idx >= 0) {
          const next = [...prev];
          next[idx] = { ...next[idx], content: replace ? delta : next[idx].content + delta };
          return next;
        }
        return [
          ...prev,
          { id: `run-${runId}`, role: "assistant", content: delta, ts_ms: Date.now() },
        ];
      });
    };

    // The server turned the streamed reply down (made up, or no tool behind it): it must not stay on screen as an answer.
    const handleDraftDiscarded = (ev: MessageEvent) => {
      const d = parseData(ev);
      if (!d || elsewhere(d)) return;
      const runId = String(d.run_id || "stream");
      rawStreams.delete(runId);
      setMessages((prev) => prev.filter((m) => m.id !== `run-${runId}`));
    };

    // What a reasoning model is considering, as it goes: its latest sentence with the "The user asks…" framing dropped.
    const thinking = new Map<string, string>();
    const handleReasoningDelta = (ev: MessageEvent) => {
      const d = parseData(ev);
      if (!d || typeof d.delta !== "string") return;
      const id = `thinking-${String(d.run_id || "stream")}-${Number(d.step_index ?? 0)}`;
      const text = ((thinking.get(id) ?? "") + d.delta).slice(-800);
      thinking.set(id, text);
      const line = scrubUserText(thinkingLine(text));
      const step: ThoughtStep = { id, agent: "ergon", stage: "Thinking", text: line ? `Thinking: ${line}` : "Thinking…", elapsed_ms: 0, done: false, ts_ms: Date.now() };
      setThoughts((prev) => {
        const i = prev.findIndex((t) => t.id === id);
        if (i >= 0) { if (prev[i].text === step.text) return prev; const next = [...prev]; next[i] = step; return next; }
        return [...prev.slice(-24), step];
      });
    };

    const handleAgentToolActivity = (ev: MessageEvent) => {
      const d = parseData(ev);
      if (!d) return;
      const act: AgentToolActivity = {
        swarm_id: typeof d.swarm_id === "string" ? d.swarm_id : undefined,
        thread_id: typeof d.thread_id === "string" ? d.thread_id : undefined,
        agent: String(d.agent || "ergon"),
        tool: scrubUserText(String(d.tool || "tool")),
        target: scrubUserText(String(d.target || "")),
        state: (d.state as AgentToolActivity["state"]) || "running",
        ts_ms: Number(d.ts_ms ?? Date.now()),
        model: String(d.model || ""),
      };
      setToolActivities((prev) => [act, ...prev].slice(0, 40));
    };

    const handleFileWritten = (ev: MessageEvent) => {
      const d = parseData(ev);
      if (!d) return;
      const filePath = String(d.path || "");
      if (!filePath) return;
      setFiles((prev) => {
        if (prev.some((f) => f.path === filePath)) return prev;
        const name = filePath.split("/").pop() || filePath;
        const ext = name.includes(".") ? name.split(".").pop() || "" : "";
        return [{ path: filePath, name, size: 0, mtime_ms: Date.now(), ext }, ...prev];
      });
    };

    const handleUiCard = (ev: MessageEvent) => {
      const d = parseData(ev);
      if (!d || !d.card || typeof d.card !== "object") return;
      upsertCardInMessages(d.card as UiCard, typeof d.message_id === "string" ? d.message_id : undefined);
    };

    // The bootstrap carries the main chat only: a side chat reads its own saved answer, or it never shows.
    const rereadChat = () => {
      void loadBootstrap();
      const id = threadIdRef.current;
      if (id !== "main") {
        void call<{ messages?: ChatMessageEntry[] }>(`/api/threads/${encodeURIComponent(id)}`).then((t) => {
          if (t.ok && threadIdRef.current === id) setMessages((prev) => savedChatMessages(t.data.messages ?? []).map((m, i) => (prev[i]?.role === m.role ? { ...m, id: prev[i]!.id } : m)));
        });
      }
    };

    // Answered somewhere else (Today, a phone): update the card if this chat holds it, then read the chat again.
    const handleUiCardSettled = (ev: MessageEvent) => {
      const card = parseData(ev)?.card as UiCard | undefined;
      if (card) setMessages((prev) => prev.map((m) => (m.cards?.some((c) => c.id === card.id) ? { ...m, cards: m.cards.map((c) => (c.id === card.id ? card : c)) } : m)));
      // Answered here or on another device: the chat also holds what happened ("Sent to ...") and the summary's new state.
      if (card?.kind === "PermissionGateCard" && card.status !== "pending") rereadChat();
    };

    const handleSwarmBoardMsg = (ev: MessageEvent) => {
      const d = parseData(ev) as SwarmBoardMessage | null;
      if (!d) return;
      const msg: SwarmBoardMessage = {
        ...d,
        text: scrubUserText(String(d.text || "")),
      };
      setActiveSwarm((prev) => {
        if (!prev) return prev;
        if (prev.board.some((b) => b.seq === msg.seq)) return prev;
        return { ...prev, board: [...prev.board, msg] };
      });
      lastBoardSeqRef.current = Math.max(lastBoardSeqRef.current, msg.seq || 0);
    };

    const handleSwarmMemberState = (ev: MessageEvent) => {
      const d = parseData(ev) as (SwarmMember & { swarm_id?: string }) | null;
      if (!d || !d.name) return;
      setActiveSwarm((prev) => {
        if (!prev) return prev;
        const idx = prev.members.findIndex((m) => m.name === d.name);
        const members = [...prev.members];
        if (idx >= 0) members[idx] = { ...members[idx], ...d };
        else members.push(d);
        return { ...prev, members };
      });
    };

    const handleSwarmPlanUpdated = (ev: MessageEvent) => {
      const d = parseData(ev) as (SwarmPlan & { swarm_id?: string }) | null;
      if (!d) return;
      setActiveSwarm((prev) => (prev ? { ...prev, plan: d } : prev));
    };

    const handleSwarmCapture = (ev: MessageEvent) => {
      const d = parseData(ev) as SwarmCapture | null;
      if (!d || !d.url) return;
      setActiveSwarm((prev) => (prev ? { ...prev, captures: [...prev.captures, d] } : prev));
    };

    const handleTicketUpdated = (ev: MessageEvent) => {
      const d = parseData(ev);
      if (!d || !d.ticket_id) return;
      setTickets((prev) =>
        prev.map((t) =>
          t.id === d.ticket_id
            ? {
                ...t,
                status: String(d.status || t.status),
                resolution: typeof d.resolution === "string" ? d.resolution : t.resolution,
              }
            : t
        )
      );
    };

    const handleNodeStatus = (ev: MessageEvent) => {
      const d = parseData(ev) as ManagementNode | null;
      if (!d || !d.node_id) return;
      setNodes((prev) => {
        const idx = prev.findIndex((n) => n.node_id === d.node_id);
        if (idx >= 0) {
          const next = [...prev];
          next[idx] = { ...next[idx], ...d };
          return next;
        }
        return [d, ...prev];
      });
    };

    const handleHarnessUpdated = (ev: MessageEvent) => {
      const d = parseData(ev);
      if (!d) return;
      const msg = scrubUserText(String(d.summary || "Harness skill updated"));
      toast.success(msg);
      void loadHarness();
    };

    const handleSpaceChanged = (ev: MessageEvent) => {
      const d = parseData(ev);
      if (d?.space) window.dispatchEvent(new CustomEvent("ergon:space-changed", { detail: { space: String(d.space) } }));
    };

    const handleIdentityUpdated = (ev: MessageEvent) => {
      const d = parseData(ev);
      if (!d || !d.identity) return;
      const next = normalizeIdentity(d.identity);
      setIdentity(next);
      announce(`Agent updated to ${next.name}`);
    };

    const handleRunFinished = (ev: MessageEvent) => {
      const d = parseData(ev);
      if (typeof d?.run_id === "string") finishedRuns.current.add(d.run_id);
      if (d && elsewhere(d)) return;
      setBusy(false);
      setActiveRunId(null);
      setThoughts((prev) => prev.map((t) => ({ ...t, done: true })));
      if (d?.summary) {
        announce(`Task finished: ${scrubUserText(String(d.summary))}`);
      }
      // A run that failed (model out of quota, key rejected, service down) used to
      // end silently: the spinner stopped and the employee saw an empty reply.
      // Say what happened, in the words the server already made plain.
      const failure = d?.status === "error" && typeof d.error === "string" ? d.error.trim() : "";
      if (failure) {
        const text = scrubUserText(failure);
        setMessages((prev) => [
          ...prev,
          { id: `run-error-${Date.now()}`, role: "assistant", content: text, ts_ms: Date.now() },
        ]);
        toast.error(text.length > 220 ? `${text.slice(0, 217)}…` : text);
        announce(`Task could not finish: ${text}`);
      }
      rereadChat();
    };

    const connect = async () => {
      try {
        const health = await fetch("/api/health", { headers: { accept: "application/json" } });
        const ct = health.headers.get("content-type") || "";
        if (!health.ok || !ct.includes("application/json")) return;
        const parsed = await health.json().catch(() => null);
        if (!parsed || typeof parsed !== "object") return;
      } catch {
        return;
      }
      if (cancelled) return;

      close = openSharedStream("/api/runs/stream", auth?.user?.id ?? "local", {
        onOpen,
        onError,
        events: {
          run_started: handleRunStarted,
          thought_delta: handleThoughtDelta,
          token_delta: handleTokenDelta,
          draft_discarded: handleDraftDiscarded,
          step_done: handleStepDone,
          reasoning_delta: handleReasoningDelta,
          agent_tool_activity: handleAgentToolActivity,
          file_written: handleFileWritten,
          ui_card_upsert: handleUiCard,
          ui_card_resolve: handleUiCardSettled,
          swarm_board_msg: handleSwarmBoardMsg,
          swarm_member_state: handleSwarmMemberState,
          swarm_plan_updated: handleSwarmPlanUpdated,
          swarm_capture: handleSwarmCapture,
          ticket_updated: handleTicketUpdated,
          node_status: handleNodeStatus,
          harness_updated: handleHarnessUpdated,
          identity_updated: handleIdentityUpdated,
          space_changed: handleSpaceChanged,
          run_finished: handleRunFinished,
        },
      });
    };

    void connect();

    return () => {
      cancelled = true;
      close();
    };
  }, [auth?.auth_required, auth?.authenticated, auth?.user?.id, loadBootstrap, loadHarness, upsertCardInMessages]);

  // Delta poll fallback while viewing Live View on an active swarm
  useEffect(() => {
    if (face !== "live" && !splitPane) return;
    if (!selectedSwarmId) return;
    const timer = window.setInterval(async () => {
      const r = await fetchSwarmDelta(selectedSwarmId, lastBoardSeqRef.current);
      if (!r.ok) return;
      lastBoardSeqRef.current = Math.max(lastBoardSeqRef.current, r.data.head || 0);
      setActiveSwarm((prev) => {
        if (!prev) return prev;
        const existingSeqs = new Set(prev.board.map((b) => b.seq));
        const newMsgs = (r.data.messages || []).filter((m) => !existingSeqs.has(m.seq));
        return {
          ...prev,
          members: r.data.members?.length ? r.data.members : prev.members,
          plan: r.data.plan ?? prev.plan,
          captures: r.data.captures?.length ? r.data.captures : prev.captures,
          board: newMsgs.length ? [...prev.board, ...newMsgs] : prev.board,
        };
      });
    }, 3000);
    return () => window.clearInterval(timer);
  }, [face, selectedSwarmId, splitPane]);

  const sendMessage = useCallback(
    async (textOverride?: string) => {
      const text = (textOverride ?? draft).trim();
      if (!text) return;
      if (!textOverride) setDraft("");
      const userMsg: ChatMessageEntry = {
        id: `user-${Date.now()}`,
        role: "user",
        content: text,
        ts_ms: Date.now(),
      };
      setMessages((prev) => [...prev, userMsg]);
      setBusy(true);
      setRunStartedMs(Date.now());
      setThoughts([
        {
          id: `thought-start-${Date.now()}`,
          agent: "ergon",
          stage: "Planning",
          text: "Reading your request...",
          elapsed_ms: 0,
          done: false,
          ts_ms: Date.now(),
        },
      ]);

      const sentAttachments = [...attachments];
      setAttachments([]);

      let res = await postChatMessage({
        thread_id: threadId,
        message: text,
        attachments: sentAttachments.length ? sentAttachments : undefined,
        utc_offset_minutes: -new Date().getTimezoneOffset(),
      });

      // Fallback to legacy /api/chat payload if v0.50 returns 404 or expects message directly
      if (!res.ok && res.status === 404) {
        res = await call("/api/chat", {
          method: "POST",
          body: { thread_id: threadId, message: text },
        });
      }

      // Before "send that again", look in the chat: the server may have this ask, working or already answered in its own words.
      if (!res.ok && mayHaveRun(res)) {
        if (res.status !== 500) setThoughts((prev) => prev.map((t) => ({ ...t, text: "The connection dropped. Checking on it..." })));
        const chat = await answerAfterCutOff(
          async () => {
            const r = await call<{ messages?: ChatMessageEntry[] }>(`/api/threads/${encodeURIComponent(threadId)}`);
            return r.ok ? (r.data.messages ?? []) : null;
          },
          text,
          messages.filter((m) => m.role === "user" && m.content === text).length,
        );
        if (chat) {
          if (threadIdRef.current !== threadId) return; // the person moved to another chat meanwhile
          setMessages(savedChatMessages(chat));
          setBusy(false);
          setThoughts((prev) => prev.map((t) => ({ ...t, done: true })));
          // Nothing typed is lost: where Ergon's own words ask for a resend, the ask goes back in the box.
          if (/send your request again/i.test(chat[chat.length - 1]?.content ?? "")) {
            if (!textOverride) setDraft((cur) => cur || text);
            setAttachments((cur) => (cur.length ? cur : sentAttachments));
          }
          return;
        }
      }

      if (!res.ok) {
        setBusy(false);
        setThoughts((prev) => prev.map((t) => ({ ...t, done: true })));
        const noKey = /no model key/i.test(res.error || "");
        // Nothing typed is lost: it goes back in the box, ready to send again.
        setMessages((prev) => prev.filter((m) => m.id !== userMsg.id));
        if (!textOverride) setDraft((cur) => cur || text);
        setAttachments((cur) => (cur.length ? cur : sentAttachments));
        toast.error(
          noKey
            ? "I can't reach my AI yet. Ask whoever set up Ergon to add the AI key, then send this again."
            : "I couldn't reach my AI just now. Check your connection and send that again.",
        );
        return;
      }

      if (res.data.run_id) setActiveRunId(res.data.run_id);
      if (res.data.reply) {
        setBusy(false);
        setThoughts((prev) => prev.map((t) => ({ ...t, done: true })));
        setMessages((prev) => [
          ...prev,
          {
            id: `reply-${Date.now()}`,
            role: "assistant",
            content: scrubUserText(res.data.reply || ""),
            ts_ms: Date.now(),
            cards: res.data.cards,
          },
        ]);
        announce("Agent reply ready");
      }
    },
    [attachments, draft, messages, threadId]
  );

  // Signed in from a chat card: pick the task back up, no need to ask again.
  useEffect(() => {
    if (!signedBack || !booted) return;
    setSignedBack(false);
    void sendMessage("I'm signed in now. Please carry on with what I asked.");
  }, [signedBack, booted, sendMessage]);

  const cancelRun = useCallback(async () => {
    if (!activeRunId) {
      setBusy(false);
      return;
    }
    const r = await cancelLiveRun(activeRunId);
    if (r.ok) {
      setBusy(false);
      setActiveRunId(null);
      setThoughts((prev) => prev.map((t) => ({ ...t, done: true })));
      toast.success("Stopped the running task.");
    } else {
      toast.error(r.error || "Could not stop the active run.");
    }
  }, [activeRunId]);

  const uploadFiles = useCallback(async (fileList: FileList | File[]) => {
    const arr = Array.from(fileList);
    let uploaded = 0;
    for (const file of arr) {
      if (file.size > MAX_UPLOAD_BYTES) {
        toast.error(`${file.name} is larger than 25 MB.`);
        continue;
      }
      const body = await fileUploadBody(file);
      const r = await call<{ ok?: boolean; path?: string }>("/api/files/upload", {
        method: "POST",
        body: { path: file.name, ...body },
      });
      if (r.ok) {
        const path = r.data.path || file.name;
        setAttachments((prev) => (prev.includes(path) ? prev : [...prev, path]));
        if (/\.(mp4|webm|mov|mkv|m4v)$/i.test(path)) {
          setDraft((d) => d.trim() ? d : "Watch this recording and learn how I do this, so you can do it for me next time.");
        }
        uploaded += 1;
      } else {
        toast.error(r.error || `Failed to upload ${file.name}.`);
      }
    }
    if (uploaded > 0) {
      toast.success(`Attached ${uploaded} ${uploaded === 1 ? "file" : "files"} to workspace.`);
      const fRes = await call<{ files?: WorkspaceFile[] }>("/api/files");
      if (fRes.ok) setFiles(fRes.data.files ?? []);
    }
    return uploaded;
  }, []);

  const handleCardAction = useCallback(
    async (cardId: string, payload: UiCardActionPayload) => {
      const r = await postUiCardAction(cardId, payload);
      if (r.ok) {
        if (r.data.card) {
          upsertCardInMessages(r.data.card);
        } else {
          // Optimistically mark card status if backend returns status string only
          setMessages((prev) =>
            prev.map((m) => ({
              ...m,
              cards: m.cards?.map((c) => {
                if (c.id !== cardId) return c;
                if (c.kind === "PermissionGateCard") {
                  return {
                    ...c,
                    status:
                      payload.action === "approve"
                        ? "approved"
                        : payload.action === "deny"
                          ? "denied"
                          : "revised",
                  };
                }
                if (c.kind === "QuickChoiceCard" && payload.choice_id) {
                  return { ...c, selected_id: payload.choice_id };
                }
                if (c.kind === "SetupWizardCard") {
                  return {
                    ...c,
                    status: payload.action === "dismiss" ? "dismissed" : "connected",
                  };
                }
                return c;
              }),
            }))
          );
        }
        const failed = r.data.card?.kind === "PermissionGateCard" && r.data.card.status === "failed";
        const label = failed
          ? "It did not go through."
          : payload.action === "approve"
            ? "Action approved."
            : payload.action === "deny"
              ? "Okay, nothing done."
              : payload.action === "choose"
                ? payload.choice_id === "undo"
                  ? "File put back."
                  : "Selection saved."
                : payload.action === "submit"
                  ? "Saved."
                  : "Updated card.";
        (failed ? toast.error : toast.success)(label);
        announce(label);
        // A key typed into a sign-in card: the agent picks the task back up, no need to ask again.
        if (payload.action === "submit" && r.data.card?.kind === "SetupWizardCard" && r.data.card.status === "connected") setSignedBack(true);
        // The server rewrites the "not deleted yet" note once settled; reload to show it.
        if (payload.action === "approve" || payload.action === "deny" || payload.action === "revise") {
          void loadBootstrap();
          // The bootstrap carries the main chat only: a side chat is read again so what happened shows there too.
          const id = threadIdRef.current;
          if (id !== "main") {
            void call<{ messages?: ChatMessageEntry[] }>(`/api/threads/${encodeURIComponent(id)}`).then((t) => {
              if (t.ok && threadIdRef.current === id) setMessages(savedChatMessages(t.data.messages ?? []));
            });
          }
        }
        return true;
      }
      toast.error(r.error || "Could not submit card action.");
      return false;
    },
    [upsertCardInMessages, loadBootstrap]
  );

  const fileSupportTicket = useCallback(
    async (input: { summary: string; details: string; includeDiagnostics: boolean; includeScreen: boolean }) => {
      const r = await createSupportTicket({
        title: input.summary,
        summary: input.summary,
        details: input.details,
        description: input.details,
        include_diagnostics: input.includeDiagnostics,
        include_screen: input.includeScreen,
      });
      if (!r.ok) {
        toast.error(r.error || "Could not submit IT support ticket.");
        return null;
      }
      setTickets((prev) => [r.data.ticket, ...prev]);
      toast.success("Sent to your administrator. You can follow it under Need help.");
      announce("Help request sent");
      return r.data.ticket;
    },
    []
  );

  const handleDelegateTicket = useCallback(async (ticketId: string) => {
    const r = await delegateTicketSolver(ticketId);
    if (!r.ok) {
      toast.error(r.error || "Could not start Ticket Solver swarm.");
      return;
    }
    toast.success("Delegated ticket to autonomous Ticket Solver swarm.");
    announce("Ticket Solver swarm started");
    const sRes = await fetchTicketSolverSwarm(ticketId);
    if (sRes.ok) setSolverSwarm(sRes.data);
    await loadManagementData();
  }, [loadManagementData]);

  const handleDelegateManagementSwarm = useCallback(
    async (input: {
      title?: string;
      objective: string;
      scope?: string;
      target_node_id?: string;
      model?: string;
    }) => {
      const r = await delegateManagementSwarm(input);
      if (!r.ok) {
        toast.error(r.error || "Could not delegate operational swarm.");
        return null;
      }
      const swId = r.data.swarm_id || r.data.swarm?.id || "";
      toast.success("Delegated operational swarm to specialists.");
      announce("Delegated operational swarm");
      if (swId) {
        setSelectedSwarmId(swId);
        await loadSwarm(swId);
      }
      await loadManagementData();
      return swId || null;
    },
    [loadManagementData, loadSwarm]
  );

  const handleLoadTicketSwarm = useCallback(async (ticketId: string) => {
    const sRes = await fetchTicketSolverSwarm(ticketId);
    if (sRes.ok) setSolverSwarm(sRes.data);
  }, []);

  const handleSwarmMessage = useCallback(
    async (swarmId: string, text: string, channel = "general") => {
      const r = await postSwarmMessage(swarmId, { agent: "coordinator", channel, kind: "update", text });
      if (r.ok && r.data.message) {
        const msg = r.data.message;
        setActiveSwarm((prev) => (prev ? { ...prev, board: [...prev.board, msg] } : prev));
        toast.success("Message posted to swarm board.");
      } else if (!r.ok) {
        toast.error(r.error || "Could not post message to swarm board.");
      }
    },
    []
  );

  const handleSwitchWorkerModel = useCallback(
    async (swarmId: string, workerName: string, model: string) => {
      const r = await switchSwarmWorkerModel(swarmId, workerName, model);
      if (r.ok) {
        toast.success(`Switched ${workerName} to ${model}.`);
        await loadSwarm(swarmId);
      } else {
        toast.error(r.error || `Could not switch model for ${workerName}.`);
      }
    },
    [loadSwarm]
  );

  const handleKillSwarm = useCallback(
    async (swarmId: string) => {
      const r = await killSwarm(swarmId);
      if (r.ok) {
        toast.success("Stopped swarm workers cleanly.");
        await loadBootstrap();
      } else {
        toast.error(r.error || "Could not stop swarm.");
      }
    },
    [loadBootstrap]
  );

  const handleReconcileHarness = useCallback(async () => {
    const r = await reconcileHarness();
    if (r.ok) {
      toast.success(
        `Harness updated: ${r.data.applied} applied, ${r.data.queued_promotions} queued for review.`
      );
      await loadHarness();
    } else {
      toast.error(r.error || "Could not reconcile harness updates.");
    }
  }, [loadHarness]);

  const handleNodeAction = useCallback(
    async (nodeId: string, action: string, command?: string) => {
      const r = await runManagementNodeAction(nodeId, { action, command });
      if (r.ok) {
        toast.success(`Ran ${action} on ${nodeId}.`);
        return r.data;
      }
      toast.error(r.error || `Remote action ${action} failed.`);
      return null;
    },
    []
  );

  const handleDisconnectNode = useCallback(
    async (nodeId: string) => {
      const r = await disconnectManagementNode(nodeId);
      if (r.ok) {
        toast.success(`Disconnected remote session on ${nodeId}.`);
        await loadManagementData();
      } else {
        toast.error(r.error || "Could not disconnect node.");
      }
    },
    [loadManagementData]
  );

  const handleApprovePromotion = useCallback(
    async (id: string) => {
      const r = await approvePromotion(id);
      if (r.ok) {
        toast.success("Approved promotion into company library.");
        await loadManagementData();
      } else {
        toast.error(r.error || "Could not approve promotion.");
      }
    },
    [loadManagementData]
  );

  const handleRejectPromotion = useCallback(
    async (id: string) => {
      const r = await rejectPromotion(id);
      if (r.ok) {
        toast.success("Rejected proposed library promotion.");
        await loadManagementData();
      } else {
        toast.error(r.error || "Could not reject promotion.");
      }
    },
    [loadManagementData]
  );

  const saveIdentity = useCallback(
    async (patch: {
      name?: string;
      icon?: string;
      tagline?: string;
      personality?: string;
      traits?: string[];
      tone?: string;
      greeting?: string;
    }): Promise<AgentIdentity | null> => {
      const r = await updateAgentIdentity(patch);
      if (r.ok) {
        const next = normalizeIdentity(r.data.identity);
        setIdentity(next);
        toast.success(`Saved ${next.name}.`);
        announce(`Saved agent ${next.name}`);
        return next;
      }
      toast.error(r.error || "Could not update agent settings.");
      return null;
    },
    []
  );

  const rerollIdentity = useCallback(async (): Promise<AgentIdentity | null> => {
    const r = await rerollAgentIdentity();
    if (r.ok) {
      const next = normalizeIdentity(r.data.identity);
      setIdentity(next);
      toast.success(`Switched to a new starting personality.`);
      announce(`Switched to a new starting personality`);
      return next;
    }
    toast.error(r.error || "Could not switch starter personality.");
    return null;
  }, []);

  /** Open one of the person's chats (the sidebar's Chat list), or start a new one. */
  const openThread = useCallback(async (id: string) => {
    const r = await call<{ messages?: ChatMessageEntry[] }>(`/api/threads/${encodeURIComponent(id)}`);
    if (!r.ok) { toast.error("That chat did not open. Please try again."); return; }
    threadIdRef.current = id;
    setThreadId(id);
    setMessages(savedChatMessages(r.data.messages ?? []));
    // The spinner and Stop belong to one chat: show this chat's own run, if it has one, and never the last one's.
    setBusy(false);
    setActiveRunId(null);
    setThoughts([]);
    const s = await call<{ runs?: { thread_id?: string; run_id: string; started_ms: number }[] }>("/api/runs/status");
    const live = s.ok ? s.data.runs?.find((x) => x.thread_id === id && !finishedRuns.current.has(x.run_id)) : undefined;
    if (live && threadIdRef.current === id) {
      setBusy(true);
      setActiveRunId(live.run_id);
      setRunStartedMs(live.started_ms);
    }
  }, []);
  const newChat = useCallback(async () => {
    const r = await call<{ id?: string }>("/api/threads", { method: "POST", body: {} });
    if (r.ok && r.data.id) await openThread(r.data.id);
    else toast.error("Could not start a new chat. Please try again.");
  }, [openThread]);

  return {
    openThread,
    newChat,
    auth,
    authLoading,
    reloadAuth: loadBootstrap,
    status,
    serverMode,
    managementCompiled,
    identity,
    saveIdentity,
    rerollIdentity,
    face,
    setFace,
    splitPane,
    setSplitPane,
    threadId,
    messages,
    draft,
    setDraft,
    attachments,
    setAttachments,
    busy,
    runStartedMs,
    thoughts,
    toolActivities,
    tasks,
    files,
    selectedSwarmId,
    activeSwarm,
    loadSwarm,
    tickets,
    nodes,
    harnessStatus,
    loadHarness,
    handleReconcileHarness,
    promotions,
    auditEntries,
    auditChainVerified,
    managementSwarms,
    managementSecurity,
    solverSwarm,
    streamStatus,
    sendMessage,
    cancelRun,
    uploadFiles,
    handleCardAction,
    fileSupportTicket,
    loadManagementData,
    handleDelegateTicket,
    handleDelegateManagementSwarm,
    handleLoadTicketSwarm,
    handleSwarmMessage,
    handleSwitchWorkerModel,
    handleKillSwarm,
    handleNodeAction,
    handleDisconnectNode,
    handleApprovePromotion,
    handleRejectPromotion,
  };
}
