//! Real OS-Thread `SwarmScheduler`, `swarm_wait` Condvar parking, helper
//! ownership (`added_by`), model switching (`409` if `working`), permanent
//! `kill`, and `execute_swarm_tool` (`swarm`, `post_message`, `read_board`, `swarm_wait`).

use crate::records::now_millis;
use crate::sse::RunEventBus;
use crate::swarm::board::{
    self, BoardMessage, CaptureRef, SwarmMember, SwarmMeta, SwarmPlan,
};
use crate::swarm::channels::{
    self, extract_status_markers, message_wakes_member, normalize_channel_name, parse_mentions,
    validate_worker_name, ChannelInfo, ChannelRegistry,
};
use crate::swarm::monitor::{self, MonitorState, DEFAULT_MONITOR_INTERVAL};
use crate::swarm::workspace::{self, WorkspaceMode};
use crate::tools::truncate;
use crate::llm::ModelCallUsage;
use crate::{call_model_with_usage, Config, Store, ToolCtx};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct WorkerTurnCtx {
    pub handle: Arc<SwarmHandle>,
    pub worker_name: String,
    pub member: SwarmMember,
    pub waking_messages: Vec<BoardMessage>,
    pub cfg: Config,
    pub events: Option<RunEventBus>,
}

pub type WorkerTurnExecutor =
    Arc<dyn Fn(WorkerTurnCtx) -> Result<(), String> + Send + Sync + 'static>;

pub struct SwarmRuntimeState {
    pub meta: SwarmMeta,
    pub board: Vec<BoardMessage>,
    pub members: BTreeMap<String, SwarmMember>,
    pub channels: ChannelRegistry,
    pub plan: SwarmPlan,
    pub active_threads: HashSet<String>,
    /// Helpers in a turn and not waiting on the board: when each last did something.
    progress: HashMap<String, u64>,
    /// Counts the turns left behind, so a silent one that answers late does nothing.
    turns: HashMap<String, u64>,
    /// Completed worker turns per member, for the per-member turn ceiling (audit F1/F2).
    turn_counts: HashMap<String, u64>,
    /// The card in front of the person for each helper gone quiet.
    stuck_cards: HashMap<String, String>,
    watching: bool,
    pub shutdown: bool,
    pub worker_executor: Option<WorkerTurnExecutor>,
    pub monitor: MonitorState,
}

pub struct SwarmHandle {
    pub swarm_dir: PathBuf,
    pub swarm_id: String,
    pub person_id: String,
    pub base_cfg: Config,
    pub root_data_dir: PathBuf,
    pub events: Option<RunEventBus>,
    pub tool_ctx: Option<ToolCtx>,
    /// A run that had seen idea test results gave these helpers work.
    idea_results: std::sync::atomic::AtomicBool,
    inner: (Mutex<SwarmRuntimeState>, Condvar),
}

static REGISTRY: OnceLock<Mutex<HashMap<PathBuf, Arc<SwarmHandle>>>> = OnceLock::new();

fn registry_key(swarm_dir: &Path) -> PathBuf {
    swarm_dir
        .canonicalize()
        .unwrap_or_else(|_| swarm_dir.to_path_buf())
}

pub fn get_registered_swarm(swarm_dir: &Path) -> Option<Arc<SwarmHandle>> {
    let reg = REGISTRY.get_or_init(|| Mutex::new(HashMap::new()));
    let guard = reg.lock().unwrap_or_else(|p| p.into_inner());
    let key = registry_key(swarm_dir);
    guard.get(&key).cloned().or_else(|| guard.get(swarm_dir).cloned())
}

#[allow(clippy::too_many_arguments)]
pub fn open_or_create_swarm(
    swarm_dir: &Path,
    swarm_id: &str,
    title: &str,
    person_id: &str,
    ticket_id: Option<&str>,
    base_cfg: &Config,
    root_data_dir: &Path,
    events: Option<RunEventBus>,
    tool_ctx: Option<ToolCtx>,
) -> Result<Arc<SwarmHandle>, String> {
    std::fs::create_dir_all(swarm_dir)
        .map_err(|e| format!("create swarm dir {}: {e}", swarm_dir.display()))?;
    let reg = REGISTRY.get_or_init(|| Mutex::new(HashMap::new()));
    let mut reg_guard = reg.lock().unwrap_or_else(|p| p.into_inner());
    let key = registry_key(swarm_dir);
    if let Some(existing) = reg_guard.get(&key) {
        return Ok(Arc::clone(existing));
    }

    let io_lock = board::swarm_io_lock(swarm_dir);
    let _g = io_lock.lock().unwrap_or_else(|p| p.into_inner());

    let board = board::load_board_unlocked(swarm_dir);
    let max_seq = board.iter().map(|m| m.seq).max().unwrap_or(0);
    let mut members = board::load_members_unlocked(swarm_dir);
    // Any worker left `working` or `waiting` from a prior process becomes `stopped` on cold load.
    let mut members_changed = false;
    for (name, m) in members.iter_mut() {
        if name != "coordinator" && matches!(m.state.as_str(), "working" | "waiting") {
            m.state = "stopped".to_string();
            members_changed = true;
        }
    }
    if !members.contains_key("coordinator") {
        members.insert(
            "coordinator".to_string(),
            SwarmMember {
                role: "coordinator".to_string(),
                added_by: "system".to_string(),
                model: base_cfg.model_id.clone(),
                state: "waiting".to_string(),
                wake_mode: "mentions".to_string(),
                wait_since: 0,
                last_read_seq: max_seq,
                last_post_seq: 0,
                last_post_ms: 0,
                channels: Vec::new(),
                workspace_mode: "inherit".to_string(),
                workspace_path: base_cfg.workspace_dir.to_string_lossy().into_owned(),
                capability_scope: Value::Null,
                thread_id: "main".to_string(),
                forked_from: None,
                last_error: None,
            },
        );
        members_changed = true;
    }
    if members_changed || !board::members_path(swarm_dir).exists() {
        board::save_members_unlocked(swarm_dir, &members)?;
    }

    let mut channels = channels::load_channels(swarm_dir);
    channels.ensure_main();
    if !channels::channels_path(swarm_dir).exists() {
        channels::save_channels(swarm_dir, &channels)?;
    }

    let plan = board::load_plan_unlocked(swarm_dir);
    if !board::plan_path(swarm_dir).exists() {
        board::save_plan_unlocked(swarm_dir, &plan)?;
    }

    let now = now_millis();
    let mut meta = board::load_meta_unlocked(swarm_dir).unwrap_or_else(|| SwarmMeta {
        swarm_id: swarm_id.to_string(),
        title: if title.trim().is_empty() {
            swarm_id.to_string()
        } else {
            truncate(title.trim(), 120)
        },
        person_id: person_id.to_string(),
        ticket_id: ticket_id.map(str::to_string),
        status: "active".to_string(),
        head_seq: max_seq,
        created_ms: now,
        updated_ms: now,
    });
    if !title.trim().is_empty() && meta.title != title.trim() {
        meta.title = truncate(title.trim(), 120);
        meta.updated_ms = now;
    }
    meta.head_seq = meta.head_seq.max(max_seq);
    board::save_meta_unlocked(swarm_dir, &meta)?;
    if !board::board_path(swarm_dir).exists() {
        board::save_board_unlocked(swarm_dir, &board)?;
    }

    let handle = Arc::new(SwarmHandle {
        swarm_dir: swarm_dir.to_path_buf(),
        swarm_id: swarm_id.to_string(),
        person_id: person_id.to_string(),
        base_cfg: base_cfg.clone(),
        root_data_dir: root_data_dir.to_path_buf(),
        events,
        tool_ctx,
        idea_results: Default::default(),
        inner: (
            Mutex::new(SwarmRuntimeState {
                meta,
                board,
                members,
                channels,
                plan,
                active_threads: HashSet::new(),
                progress: HashMap::new(),
                turns: HashMap::new(),
                turn_counts: HashMap::new(),
                stuck_cards: HashMap::new(),
                watching: false,
                shutdown: false,
                worker_executor: None,
                monitor: MonitorState::default(),
            }),
            Condvar::new(),
        ),
    });
    reg_guard.insert(key, Arc::clone(&handle));
    Ok(handle)
}

/// Audit F1/F2: a member parks after this many completed turns, however often the board
/// wakes it, until someone mentions it again.
const MAX_WORKER_TURNS: u64 = 25;

/// Fleet's limit: a helper in a turn this long with no model reply or tool result is stuck.
const STUCK_MS: u64 = 10 * 60 * 1000;

fn stuck_after_ms() -> u64 {
    std::env::var("ERGON_STUCK_SECS").ok().and_then(|s| s.parse::<u64>().ok()).map_or(STUCK_MS, |s| s.max(1) * 1000)
}

/// (name, quiet since) of each helper that is in a turn and has gone quiet.
fn stuck_helpers(st: &SwarmRuntimeState) -> Vec<(String, u64)> {
    let (now, limit) = (now_millis(), stuck_after_ms());
    st.progress.iter().filter(|(_, since)| now.saturating_sub(**since) > limit).map(|(n, since)| (n.clone(), *since)).collect()
}

fn brief_of(board: &[BoardMessage], name: &str) -> String {
    let lead = format!("@{name} ");
    board.iter().find_map(|m| m.text.strip_prefix(&lead).filter(|_| m.kind == "brief")).unwrap_or("").to_string()
}

/// What a person should look at, as Fleet lists it: a failed step wins over being stuck.
pub fn attention(st: &SwarmRuntimeState) -> Vec<Value> {
    let stuck: HashMap<String, u64> = stuck_helpers(st).into_iter().collect();
    st.members
        .iter()
        .filter(|(name, m)| name.as_str() != "coordinator" && m.state != "killed" && !matches!(m.role.as_str(), "monitor" | "narrator"))
        .filter_map(|(name, m)| match (&m.last_error, stuck.get(name)) {
            (Some(e), _) => {
                let low = e.to_lowercase();
                let kind = if ["quota", "429", "exhausted", "rate limit", "rate-limit", "ratelimit"].iter().any(|w| low.contains(w)) { "quota" } else { "error" };
                Some(json!({"id": format!("sys-{name}-{kind}"), "kind": kind, "member": name, "text": format!("{name}: last step failed ({kind})"), "detail": e}))
            }
            (None, Some(since)) => Some(json!({"id": format!("sys-{name}-stuck"), "kind": "stuck", "member": name, "text": format!("{name}: no progress and not waiting on the board"), "since": since})),
            _ => None,
        })
        .collect()
}

/// The person's answer on a stuck card.
pub fn settle_stuck(person_cfg: &Config, root_data_dir: &Path, person_id: &str, card: &Value, again: bool) -> String {
    let field = |k: &str| card[k].as_str().unwrap_or("").to_string();
    let done = open_or_create_swarm(Path::new(&field("swarm_dir")), &field("swarm_id"), "", person_id, None, person_cfg, root_data_dir, None, None).and_then(|h| {
        if again {
            h.start_again(&field("member"))
        } else {
            h.leave_turn(&field("member"), "stopped").map(drop)
        }
    });
    match done {
        Ok(()) if again => "Started again.".to_string(),
        Ok(()) => "Stopped. What it had done so far is kept.".to_string(),
        Err(why) => format!("Nothing was changed: {why}"),
    }
}

#[derive(Clone, Debug)]
pub struct WaitOutcome {
    pub timed_out: bool,
    pub head: u64,
    pub messages: Vec<BoardMessage>,
}

impl SwarmHandle {
    pub fn lock_state(&self) -> MutexGuard<'_, SwarmRuntimeState> {
        self.inner.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn notify_all(&self) {
        self.inner.1.notify_all();
    }

    pub fn set_worker_executor(&self, executor: WorkerTurnExecutor) {
        let mut st = self.lock_state();
        st.worker_executor = Some(executor);
        self.inner.1.notify_all();
    }

    pub fn start_monitor(self: &Arc<Self>, interval: Option<Duration>) {
        monitor::start_monitor_thread(self, interval.unwrap_or(DEFAULT_MONITOR_INTERVAL));
    }

    pub fn wait_until_head_advances_or_shutdown(&self, last_head: u64) {
        let (lock, cvar) = &self.inner;
        let mut guard = lock.lock().unwrap_or_else(|p| p.into_inner());
        while !guard.shutdown && guard.meta.status != "killed" && guard.meta.head_seq <= last_head
        {
            guard = cvar.wait(guard).unwrap_or_else(|p| p.into_inner());
        }
    }

    pub fn wait_interval_or_shutdown(&self, dur: Duration) -> bool {
        let (lock, cvar) = &self.inner;
        let deadline = Instant::now() + dur;
        let mut guard = lock.lock().unwrap_or_else(|p| p.into_inner());
        loop {
            if guard.shutdown || guard.meta.status == "killed" {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let (next, res) = cvar
                .wait_timeout(guard, deadline - now)
                .unwrap_or_else(|p| p.into_inner());
            guard = next;
            if res.timed_out() {
                return guard.shutdown || guard.meta.status == "killed";
            }
        }
    }

    fn emit_event(&self, event: &str, thread_id: &str, payload: Value) {
        if let Some(ref bus) = self.events {
            bus.publish(event, &self.person_id, &self.swarm_id, thread_id, payload);
        }
    }

    fn emit_member_state(&self, name: &str, m: &SwarmMember) {
        self.emit_event(
            "swarm_member_state",
            &m.thread_id,
            json!({
                "swarm_id": self.swarm_id,
                "name": name,
                "role": m.role,
                "state": m.state,
                "model": m.model,
                "channels": m.channels,
                "workspace_mode": m.workspace_mode,
                "last_post_seq": m.last_post_seq,
            }),
        );
    }

    pub fn set_title(&self, title: &str) -> Result<SwarmMeta, String> {
        let clean = truncate(title.trim(), 120);
        if clean.is_empty() {
            return Err("title cannot be empty".to_string());
        }
        let mut st = self.lock_state();
        st.meta.title = clean;
        st.meta.updated_ms = now_millis();
        board::save_meta_unlocked(&self.swarm_dir, &st.meta)?;
        Ok(st.meta.clone())
    }

    pub fn status_json(&self) -> Value {
        let st = self.lock_state();
        let mut members_map = serde_json::Map::new();
        for (name, m) in &st.members {
            members_map.insert(name.clone(), m.to_json());
        }
        let channels_list: Vec<Value> = st
            .channels
            .channels
            .values()
            .map(|c| {
                let sub_count = st
                    .members
                    .values()
                    .filter(|m| m.state != "killed" && m.channels.iter().any(|mc| mc == &c.name))
                    .count();
                let mut cj = c.to_json();
                cj["subscriber_count"] = json!(if c.name == "main" {
                    st.members.values().filter(|m| m.state != "killed").count()
                } else {
                    sub_count
                });
                cj
            })
            .collect();
        json!({
            "ok": true,
            "attention": attention(&st),
            "swarm_id": self.swarm_id,
            "title": st.meta.title,
            "status": st.meta.status,
            "head": st.meta.head_seq,
            "open_board": format!("/api/swarms/{}", self.swarm_id),
            "members": Value::Object(members_map),
            "channels": channels_list,
            "plan": st.plan.to_json(),
        })
    }

    pub fn post_message(
        self: &Arc<Self>,
        agent: &str,
        channel: Option<&str>,
        kind: &str,
        text: &str,
    ) -> Result<BoardMessage, String> {
        let clean_text = text.trim();
        if clean_text.is_empty() {
            return Err("post_message requires non-empty text".to_string());
        }
        let clean_kind = match kind.trim() {
            "brief" => "brief",
            "control" => "control",
            _ => "post",
        };
        let parsed_mentions = parse_mentions(clean_text);
        if parsed_mentions.channels.contains("main") {
            return Err("@#main is refused; use @all to address everyone".to_string());
        }

        let mut to_revive: Vec<(String, SwarmMember, BoardMessage)> = Vec::new();
        let msg: BoardMessage;
        let captures: Vec<CaptureRef>;
        let sender_thread_id: String;

        {
            let mut st = self.lock_state();
            if st.shutdown || st.meta.status == "killed" {
                return Err("swarm is killed".to_string());
            }

            let target_channel = match channel.map(str::trim).filter(|s| !s.is_empty()) {
                Some(c) => normalize_channel_name(c)?,
                None => st
                    .members
                    .get(agent)
                    .and_then(|m| m.channels.first().cloned())
                    .unwrap_or_else(|| "main".to_string()),
            };

            let ch_info = st
                .channels
                .channels
                .get(&target_channel)
                .ok_or_else(|| format!("unknown channel '#{target_channel}'"))?;
            if ch_info.archived {
                return Err(format!("channel '#{target_channel}' is archived"));
            }

            let next_seq = st.meta.head_seq.saturating_add(1);
            let ts = now_millis();

            captures = board::parse_and_ingest_captures(
                &self.swarm_dir,
                &self.swarm_id,
                agent,
                clean_text,
                next_seq,
            )?;

            msg = BoardMessage {
                seq: next_seq,
                ts_ms: ts,
                agent: agent.to_string(),
                channel: target_channel.clone(),
                kind: clean_kind.to_string(),
                text: clean_text.to_string(),
                captures: captures.clone(),
            };

            st.board.push(msg.clone());
            st.meta.head_seq = next_seq;
            st.meta.updated_ms = ts;

            // Check if coordinator posted [done]
            if agent == "coordinator"
                && extract_status_markers(clean_kind, clean_text).is_done
            {
                st.meta.status = "done".to_string();
            }

            sender_thread_id = st
                .members
                .get(agent)
                .map(|m| m.thread_id.clone())
                .unwrap_or_else(|| "main".to_string());

            if let Some(sender_m) = st.members.get_mut(agent) {
                sender_m.last_post_seq = next_seq;
                sender_m.last_post_ms = ts;
                sender_m.last_read_seq = sender_m.last_read_seq.max(next_seq);
            }

            // Auto-revive `stopped` workers woken by this message (plus monitor if resumed).
            let channels_snap = st.channels.clone();
            let wake_names: Vec<String> = st
                .members
                .iter()
                .filter(|(name, m)| {
                    *name != "coordinator"
                        && m.state == "stopped"
                        && message_wakes_member(
                            agent,
                            &target_channel,
                            clean_text,
                            name,
                            &m.role,
                            &m.channels,
                            &m.wake_mode,
                            &channels_snap,
                        )
                })
                .map(|(n, _)| n.clone())
                .collect();

            for w_name in wake_names {
                if let Some(m) = st.members.get_mut(&w_name) {
                    m.state = "waiting".to_string();
                    to_revive.push((w_name, m.clone(), msg.clone()));
                }
            }

            // Also ensure any live `waiting` worker that doesn't yet have a running thread
            // (for example after reload from disk) gets spawned if woken.
            let waiting_no_thread: Vec<String> = st
                .members
                .iter()
                .filter(|(name, m)| {
                    *name != "coordinator"
                        && m.state == "waiting"
                        && !st.active_threads.contains(*name)
                        && message_wakes_member(
                            agent,
                            &target_channel,
                            clean_text,
                            name,
                            &m.role,
                            &m.channels,
                            &m.wake_mode,
                            &channels_snap,
                        )
                })
                .map(|(n, _)| n.clone())
                .collect();

            for w_name in waiting_no_thread {
                if let Some(m) = st.members.get(&w_name) {
                    if !to_revive.iter().any(|(n, _, _)| n == &w_name) {
                        to_revive.push((w_name, m.clone(), msg.clone()));
                    }
                }
            }

            board::save_board_unlocked(&self.swarm_dir, &st.board)?;
            board::save_members_unlocked(&self.swarm_dir, &st.members)?;
            board::save_meta_unlocked(&self.swarm_dir, &st.meta)?;

            self.inner.1.notify_all();
        }

        // Emit SSE events outside the lock.
        self.emit_event(
            "swarm_board_msg",
            &sender_thread_id,
            msg.to_sse_json(&self.swarm_id),
        );
        for cap in &captures {
            self.emit_event(
                "swarm_capture",
                &sender_thread_id,
                json!({
                    "swarm_id": self.swarm_id,
                    "worker": cap.worker,
                    "url": cap.url,
                    "caption": cap.caption,
                    "ts_ms": cap.ts_ms,
                }),
            );
        }
        for (name, m, trig) in to_revive {
            self.emit_member_state(&name, &m);
            self.spawn_worker_thread_if_needed(&name, Some(trig));
        }

        Ok(msg)
    }

    pub fn read_board(
        &self,
        caller: &str,
        since: Option<u64>,
        limit: usize,
        seqs: Option<&[u64]>,
        channel: Option<&str>,
    ) -> Result<Value, String> {
        let mut st = self.lock_state();
        let cap = limit.clamp(1, 200);

        let (caller_role, caller_channels) = st
            .members
            .get(caller)
            .map(|m| (m.role.clone(), m.channels.clone()))
            .unwrap_or_else(|| ("coordinator".to_string(), Vec::new()));
        let sees_all_channels = matches!(caller_role.as_str(), "coordinator" | "monitor" | "narrator");

        let channel_filter = match channel.map(str::trim).filter(|s| !s.is_empty()) {
            Some("*") => Some("*".to_string()),
            Some(c) => Some(normalize_channel_name(c)?),
            None => None,
        };

        let visible = |m: &BoardMessage| -> bool {
            match channel_filter.as_deref() {
                Some("*") => true,
                Some(ch) => m.channel == ch,
                None => {
                    sees_all_channels
                        || m.channel == "main"
                        || caller_channels.iter().any(|c| c == &m.channel)
                        || message_wakes_member(
                            &m.agent,
                            &m.channel,
                            &m.text,
                            caller,
                            &caller_role,
                            &caller_channels,
                            "mentions",
                            &st.channels,
                        )
                }
            }
        };

        let mut msgs: Vec<BoardMessage> = if let Some(wanted) = seqs {
            let set: HashSet<u64> = wanted.iter().copied().collect();
            st.board
                .iter()
                .filter(|m| set.contains(&m.seq))
                .cloned()
                .collect()
        } else if let Some(after) = since {
            let mut filtered: Vec<BoardMessage> = st
                .board
                .iter()
                .filter(|m| m.seq > after && visible(m))
                .cloned()
                .collect();
            if filtered.len() > cap {
                filtered.truncate(cap);
            }
            filtered
        } else {
            let mut filtered: Vec<BoardMessage> =
                st.board.iter().filter(|m| visible(m)).cloned().collect();
            if filtered.len() > cap {
                let start = filtered.len() - cap;
                filtered = filtered.split_off(start);
            }
            filtered
        };

        let max_seen = msgs.iter().map(|m| m.seq).max().unwrap_or(0);
        if max_seen > 0 {
            if let Some(m) = st.members.get_mut(caller) {
                if max_seen > m.last_read_seq {
                    m.last_read_seq = max_seen;
                    let _ = board::save_members_unlocked(&self.swarm_dir, &st.members);
                }
            }
        }

        let head = st.meta.head_seq;
        let out: Vec<Value> = msgs.drain(..).map(|m| m.to_json()).collect();
        Ok(json!({
            "ok": true,
            "head": head,
            "messages": out,
        }))
    }

    pub fn swarm_wait(
        &self,
        caller: &str,
        since: u64,
        mentions_only: bool,
        timeout: Option<Duration>,
    ) -> Result<WaitOutcome, String> {
        let wake_mode_str = if mentions_only { "mentions" } else { "any" };
        let (lock, cvar) = &self.inner;
        let deadline = timeout.map(|d| Instant::now() + d);
        let mut emit_wait_event: Option<SwarmMember> = None;

        let mut guard = lock.lock().unwrap_or_else(|p| p.into_inner());
        if guard.shutdown || guard.meta.status == "killed" {
            return Err("swarm is killed".to_string());
        }

        {
            let member = guard
                .members
                .get_mut(caller)
                .ok_or_else(|| format!("unknown swarm member '{caller}'"))?;
            if member.state == "killed" {
                return Err(format!("worker '{caller}' is killed"));
            }
            member.wake_mode = wake_mode_str.to_string();
            member.wait_since = since;
            if caller != "coordinator" && member.state != "waiting" {
                member.state = "waiting".to_string();
                emit_wait_event = Some(member.clone());
            }
            let _ = board::save_members_unlocked(&self.swarm_dir, &guard.members);
        }
        if let Some(ref m) = emit_wait_event {
            drop(guard);
            self.emit_member_state(caller, m);
            guard = lock.lock().unwrap_or_else(|p| p.into_inner());
        }

        loop {
            if guard.shutdown || guard.meta.status == "killed" {
                return Err("swarm is killed".to_string());
            }
            let (role, channels_list) = match guard.members.get(caller) {
                Some(m) => {
                    if m.state == "killed" {
                        return Err(format!("worker '{caller}' is killed"));
                    }
                    (m.role.clone(), m.channels.clone())
                }
                None => return Err(format!("unknown swarm member '{caller}'")),
            };

            let matched: Vec<BoardMessage> = guard
                .board
                .iter()
                .filter(|m| {
                    m.seq > since
                        && message_wakes_member(
                            &m.agent,
                            &m.channel,
                            &m.text,
                            caller,
                            &role,
                            &channels_list,
                            wake_mode_str,
                            &guard.channels,
                        )
                })
                .cloned()
                .collect();

            if !matched.is_empty() {
                let max_seq = matched.iter().map(|m| m.seq).max().unwrap_or(since);
                if let Some(m) = guard.members.get_mut(caller) {
                    m.last_read_seq = m.last_read_seq.max(max_seq);
                    let _ = board::save_members_unlocked(&self.swarm_dir, &guard.members);
                }
                return Ok(WaitOutcome {
                    timed_out: false,
                    head: guard.meta.head_seq,
                    messages: matched,
                });
            }

            if let Some(dl) = deadline {
                let now = Instant::now();
                if now >= dl {
                    return Ok(WaitOutcome {
                        timed_out: true,
                        head: guard.meta.head_seq,
                        messages: Vec::new(),
                    });
                }
                let (next_g, wait_res) = cvar
                    .wait_timeout(guard, dl - now)
                    .unwrap_or_else(|p| p.into_inner());
                guard = next_g;
                if wait_res.timed_out() {
                    // Re-check once after timeout in case notify raced with deadline.
                    let (role2, ch2) = guard
                        .members
                        .get(caller)
                        .map(|m| (m.role.clone(), m.channels.clone()))
                        .unwrap_or_else(|| ("worker".to_string(), Vec::new()));
                    let late: Vec<BoardMessage> = guard
                        .board
                        .iter()
                        .filter(|m| {
                            m.seq > since
                                && message_wakes_member(
                                    &m.agent,
                                    &m.channel,
                                    &m.text,
                                    caller,
                                    &role2,
                                    &ch2,
                                    wake_mode_str,
                                    &guard.channels,
                                )
                        })
                        .cloned()
                        .collect();
                    if !late.is_empty() {
                        let max_seq = late.iter().map(|m| m.seq).max().unwrap_or(since);
                        if let Some(m) = guard.members.get_mut(caller) {
                            m.last_read_seq = m.last_read_seq.max(max_seq);
                            let _ = board::save_members_unlocked(&self.swarm_dir, &guard.members);
                        }
                        return Ok(WaitOutcome {
                            timed_out: false,
                            head: guard.meta.head_seq,
                            messages: late,
                        });
                    }
                    return Ok(WaitOutcome {
                        timed_out: true,
                        head: guard.meta.head_seq,
                        messages: Vec::new(),
                    });
                }
            } else {
                guard = cvar.wait(guard).unwrap_or_else(|p| p.into_inner());
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_workers(
        self: &Arc<Self>,
        caller: &str,
        raw_name: &str,
        brief: &str,
        fork: Option<&str>,
        workspace_mode_raw: Option<&str>,
        channels_opt: Option<&[String]>,
        n: Option<usize>,
        tasks: Option<&[String]>,
        model_opt: Option<&str>,
        capability_scope: Option<Value>,
        remote_node_id: Option<&str>,
        role_opt: Option<&str>,
    ) -> Result<Value, String> {
        let base_name = validate_worker_name(raw_name)?;
        let clean_brief = brief.trim();
        if clean_brief.is_empty() {
            return Err("add requires a non-empty brief".to_string());
        }
        // Separate copies only exist for code in git; everyone else's helpers work in the person's own files.
        let ws_mode = match WorkspaceMode::parse(workspace_mode_raw)? {
            _ if super::workspace::git_repo_root(&self.base_cfg.workspace_dir).is_none() => WorkspaceMode::Inherit,
            m => m,
        };

        // Determine slice targets: tasks -> <name>-1..k, n>1 -> <name>-1..n, else single <name>.
        let targets: Vec<(String, String)> = if let Some(task_list) = tasks.filter(|t| !t.is_empty())
        {
            // Same fan-out cap as `n` below: a task list cannot mint more than 32 helpers.
            let capped = task_list.len().min(32);
            let mut out = Vec::with_capacity(capped);
            for (idx, slice) in task_list.iter().take(capped).enumerate() {
                let w_name = format!("{base_name}-{}", idx + 1);
                validate_worker_name(&w_name)?;
                let combined = format!("{clean_brief}\n\nAssigned slice: {}", slice.trim());
                out.push((w_name, combined));
            }
            out
        } else if let Some(count) = n.filter(|&c| c > 1) {
            let capped = count.min(32);
            let mut out = Vec::with_capacity(capped);
            for idx in 1..=capped {
                let w_name = format!("{base_name}-{idx}");
                validate_worker_name(&w_name)?;
                out.push((w_name, clean_brief.to_string()));
            }
            out
        } else {
            vec![(base_name, clean_brief.to_string())]
        };

        let mut created: Vec<(String, SwarmMember, BoardMessage)> = Vec::new();
        {
            let mut st = self.lock_state();
            if st.shutdown || st.meta.status == "killed" {
                return Err("swarm is killed".to_string());
            }

            for (w_name, _) in &targets {
                if st.members.contains_key(w_name) {
                    return Err(format!(
                        "worker '{w_name}' already exists (killed worker names cannot be reused)"
                    ));
                }
            }

            let resolved_channels: Vec<String> = if let Some(chs) = channels_opt {
                let mut list = Vec::new();
                for c in chs {
                    let norm = normalize_channel_name(c)?;
                    if norm == "main" {
                        continue;
                    }
                    let info = st
                        .channels
                        .channels
                        .get(&norm)
                        .ok_or_else(|| format!("unknown channel '#{norm}'"))?;
                    if info.archived {
                        return Err(format!("channel '#{norm}' is archived"));
                    }
                    if !list.contains(&norm) {
                        list.push(norm);
                    }
                }
                list
            } else if caller != "coordinator" {
                st.members
                    .get(caller)
                    .map(|m| m.channels.clone())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };

            let caller_model = st
                .members
                .get(caller)
                .map(|m| m.model.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| self.base_cfg.model_id.clone());
            let resolved_model = model_opt
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or(caller_model);

            let fork_source_thread: Option<(String, String)> = if let Some(fk) = fork
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if fk == "coordinator" {
                    Some(("coordinator".to_string(), "main".to_string()))
                } else {
                    let src_m = st
                        .members
                        .get(fk)
                        .ok_or_else(|| format!("fork source '{fk}' not found"))?;
                    Some((fk.to_string(), src_m.thread_id.clone()))
                }
            } else {
                None
            };

            let brief_channel = resolved_channels
                .first()
                .cloned()
                .unwrap_or_else(|| "main".to_string());

            for (w_name, w_brief) in &targets {
                let prov = workspace::provision_workspace(
                    &self.base_cfg.workspace_dir,
                    &self.swarm_dir,
                    &self.swarm_id,
                    w_name,
                    ws_mode,
                    remote_node_id,
                )?;

                let thread_id = format!("swarm-{}-{}", self.swarm_id, w_name);
                if let Some((_, ref src_tid)) = fork_source_thread {
                    let threads_path = self.base_cfg.data_dir.join("threads.json");
                    let mut store = Store::load(&threads_path);
                    let src_msgs = store
                        .threads
                        .iter()
                        .find(|t| t.id == *src_tid)
                        .map(|t| t.messages.clone())
                        .unwrap_or_default();
                    let _ = store.ensure_thread_preserving_id(&thread_id, "");
                    if let Some(t) = store.threads.iter_mut().find(|t| t.id == thread_id) {
                        t.messages = src_msgs;
                        t.title = format!("Swarm {}: {}", self.swarm_id, w_name);
                        t.scope = truncate(w_brief, 160);
                    }
                    store.save();
                }

                let next_seq = st.meta.head_seq.saturating_add(1);
                let ts = now_millis();
                let brief_msg = BoardMessage {
                    seq: next_seq,
                    ts_ms: ts,
                    agent: caller.to_string(),
                    channel: brief_channel.clone(),
                    kind: "brief".to_string(),
                    text: format!("@{w_name} {w_brief}"),
                    captures: Vec::new(),
                };
                st.board.push(brief_msg.clone());
                st.meta.head_seq = next_seq;
                st.meta.updated_ms = ts;

                let role = role_opt
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        if w_name == "verifier" || w_name.starts_with("verifier-") {
                            "verifier"
                        } else if w_name == "monitor" || w_name.starts_with("monitor-") {
                            "monitor"
                        } else {
                            "worker"
                        }
                    })
                    .to_string();

                let initial_state =
                    if st.worker_executor.is_some() || has_live_model(&self.base_cfg) {
                        "working"
                    } else {
                        "waiting"
                    };
                let member = SwarmMember {
                    role,
                    added_by: caller.to_string(),
                    model: resolved_model.clone(),
                    state: initial_state.to_string(),
                    wake_mode: "mentions".to_string(),
                    // Cursor is set past the startup brief so it does not double-trigger from the board.
                    wait_since: next_seq,
                    last_read_seq: next_seq,
                    last_post_seq: 0,
                    last_post_ms: 0,
                    channels: resolved_channels.clone(),
                    workspace_mode: prov.mode.as_str().to_string(),
                    workspace_path: prov.path.to_string_lossy().into_owned(),
                    capability_scope: capability_scope.clone().unwrap_or(Value::Null),
                    thread_id,
                    forked_from: fork_source_thread.as_ref().map(|(s, _)| s.clone()),
                    last_error: None,
                };
                st.members.insert(w_name.clone(), member.clone());
                created.push((w_name.clone(), member, brief_msg));
            }

            board::save_board_unlocked(&self.swarm_dir, &st.board)?;
            board::save_members_unlocked(&self.swarm_dir, &st.members)?;
            board::save_meta_unlocked(&self.swarm_dir, &st.meta)?;
            self.inner.1.notify_all();
        }

        let mut added_names = Vec::with_capacity(created.len());
        for (name, m, brief_msg) in created {
            self.emit_event(
                "swarm_board_msg",
                &m.thread_id,
                brief_msg.to_sse_json(&self.swarm_id),
            );
            self.emit_member_state(&name, &m);
            self.spawn_worker_thread_if_needed(&name, Some(brief_msg));
            added_names.push(name);
        }

        Ok(json!({
            "ok": true,
            "swarm_id": self.swarm_id,
            "added": added_names,
            "open_board": format!("/api/swarms/{}", self.swarm_id),
        }))
    }

    pub fn spawn_worker_thread_if_needed(
        self: &Arc<Self>,
        worker_name: &str,
        initial_trigger: Option<BoardMessage>,
    ) {
        {
            let mut st = self.lock_state();
            if st.shutdown || st.meta.status == "killed" {
                return;
            }
            let Some(m) = st.members.get(worker_name) else {
                return;
            };
            if m.state == "killed" {
                return;
            }
            if st.active_threads.contains(worker_name) {
                self.inner.1.notify_all();
                return;
            }
            st.active_threads.insert(worker_name.to_string());
        }

        let handle = Arc::clone(self);
        let name = worker_name.to_string();
        let _ = std::thread::Builder::new()
            .name(format!("swarm-{}-{name}", handle.swarm_id))
            .spawn(move || {
                let mut pending_msgs: Vec<BoardMessage> = initial_trigger.into_iter().collect();
                loop {
                    let (executor_opt, member_snap, should_run_llm) = {
                        let st = handle.lock_state();
                        if st.shutdown || st.meta.status == "killed" {
                            break;
                        }
                        let Some(m) = st.members.get(&name).cloned() else {
                            break;
                        };
                        if m.state == "killed" {
                            break;
                        }
                        let has_llm = has_live_model(&handle.base_cfg);
                        (st.worker_executor.clone(), m, has_llm)
                    };

                    // An explicit mention from the coordinator is a fresh start: reset the turn
                    // counter, so the ceiling binds worker-to-worker chatter, not restarts.
                    if pending_msgs.iter().any(|m| m.agent == "coordinator") {
                        handle.lock_state().turn_counts.insert(name.clone(), 0);
                    }
                    // Spend ceiling (audit F1/F2): a member at its turn cap, or whose person hit
                    // the AI allowance, parks instead of starting another turn. Queued messages
                    // are dropped by the park cursor; a fresh mention wakes it afresh.
                    let park_why = if !pending_msgs.is_empty() && (executor_opt.is_some() || should_run_llm) {
                        handle.turn_park_reason(&name)
                    } else {
                        None
                    };
                    if let Some(why) = park_why {
                        handle.park_member(&name, &why);
                        let _ = handle.post_message(&name, None, "post", &format!("@coordinator {name} parked: {why}"));
                        pending_msgs.clear();
                    } else if !pending_msgs.is_empty() && (executor_opt.is_some() || should_run_llm) {
                        let working_snap = {
                            let mut st = handle.lock_state();
                            let snap = if let Some(m) = st.members.get_mut(&name) {
                                if m.state == "killed" {
                                    break;
                                }
                                m.state = "working".to_string();
                                m.last_error = None;
                                Some(m.clone())
                            } else {
                                None
                            };
                            if snap.is_some() {
                                st.progress.insert(name.clone(), now_millis());
                                let _ =
                                    board::save_members_unlocked(&handle.swarm_dir, &st.members);
                            }
                            snap
                        };
                        handle.watch_for_stuck();
                        let turn = handle.lock_state().turns.get(&name).copied().unwrap_or(0);
                        if let Some(ref ws) = working_snap {
                            handle.emit_member_state(&name, ws);
                        }

                        crate::growth_engine::worker_saw(handle.idea_results.load(std::sync::atomic::Ordering::SeqCst));
                        let mut turn_cfg = handle.base_cfg.clone();
                        if !member_snap.workspace_path.is_empty() {
                            turn_cfg.workspace_dir = PathBuf::from(&member_snap.workspace_path);
                        }
                        if !member_snap.model.is_empty() {
                            turn_cfg.model_id = member_snap.model.clone();
                        }

                        let turn_outcome = if let Some(exec) = executor_opt {
                            exec(WorkerTurnCtx {
                                handle: Arc::clone(&handle),
                                worker_name: name.clone(),
                                member: member_snap.clone(),
                                waking_messages: pending_msgs.clone(),
                                cfg: turn_cfg,
                                events: handle.events.clone(),
                            })
                            .map(|()| (ModelCallUsage::default(), 0))
                        } else {
                            run_ergon_worker_turn(
                                &handle,
                                &name,
                                &member_snap,
                                &pending_msgs,
                                &turn_cfg,
                                turn,
                            )
                        };
                        let turn_res: Result<(), String> = turn_outcome.as_ref().map(|_| ()).map_err(|e| e.clone());
                        // Left behind while it was silent: another thread is this helper now.
                        if handle.lock_state().turns.get(&name).copied().unwrap_or(0) != turn {
                            return;
                        }
                        handle.touch(&name);
                        handle.lock_state().progress.remove(&name);

                        if let Err(ref e) = turn_res {
                            let _ = handle.post_message(&name, None, "post", &format!("@coordinator {name} stopped with an error: {}", truncate(e, 300)));
                        }
                        let max_handled = pending_msgs
                            .iter()
                            .map(|m| m.seq)
                            .max()
                            .unwrap_or(member_snap.wait_since);

                        let after_snap = {
                            let mut st = handle.lock_state();
                            let snap = if let Some(m) = st.members.get_mut(&name) {
                                if m.state != "killed" {
                                    m.state = "waiting".to_string();
                                    m.wait_since = m.wait_since.max(max_handled);
                                    m.last_read_seq = m.last_read_seq.max(max_handled);
                                    m.last_error = turn_res.as_ref().err().map(|e| truncate(e, 400));
                                    Some(m.clone())
                                } else {
                                    None
                                }
                            } else {
                                None
                            };
                            if snap.is_some() {
                                let _ = board::save_members_unlocked(
                                    &handle.swarm_dir,
                                    &st.members,
                                );
                            }
                            snap
                        };
                        if let Some(ref asn) = after_snap {
                            handle.emit_member_state(&name, asn);
                        }
                        // Spend ceiling (audit F1/F2): count completed turns and park at the cap.
                        let done_turns = {
                            let mut st = handle.lock_state();
                            let c = st.turn_counts.entry(name.clone()).or_default();
                            *c += 1;
                            *c
                        };
                        if done_turns >= MAX_WORKER_TURNS {
                            handle.park_member(&name, &format!("turn limit reached ({done_turns} turns); parked until mentioned again"));
                            let _ = handle.post_message(&name, None, "post", &format!("@coordinator {name} parked after {done_turns} turns (turn limit). Mention it to start it again."));
                        }
                    }

                    pending_msgs.clear();

                    // Park on Condvar at zero CPU / zero token burn until a matching board message arrives or killed.
                    let (lock, cvar) = &handle.inner;
                    let mut guard = lock.lock().unwrap_or_else(|p| p.into_inner());
                    loop {
                        if guard.shutdown || guard.meta.status == "killed" {
                            guard.active_threads.remove(&name);
                            return;
                        }
                        let Some(m) = guard.members.get(&name).cloned() else {
                            guard.active_threads.remove(&name);
                            return;
                        };
                        if m.state == "killed" {
                            guard.active_threads.remove(&name);
                            return;
                        }
                        let can_execute =
                            guard.worker_executor.is_some() || has_live_model(&handle.base_cfg);
                        if can_execute {
                            let matched: Vec<BoardMessage> = guard
                                .board
                                .iter()
                                .filter(|msg| {
                                    msg.seq > m.wait_since
                                        && message_wakes_member(
                                            &msg.agent,
                                            &msg.channel,
                                            &msg.text,
                                            &name,
                                            &m.role,
                                            &m.channels,
                                            &m.wake_mode,
                                            &guard.channels,
                                        )
                                })
                                .cloned()
                                .collect();
                            if !matched.is_empty() {
                                pending_msgs = matched;
                                break;
                            }
                        }
                        guard = cvar.wait(guard).unwrap_or_else(|p| p.into_inner());
                    }
                }

                let mut st = handle.lock_state();
                st.active_threads.remove(&name);
            });
    }

    /// The helper did something: its clock starts again, and a card saying it was stuck is set aside.
    fn touch(self: &Arc<Self>, name: &str) {
        let card = {
            let mut st = self.lock_state();
            let Some(at) = st.progress.get_mut(name) else { return };
            *at = now_millis();
            st.stuck_cards.remove(name)
        };
        if let Some(id) = card {
            crate::records::expire_decision(&self.base_cfg.data_dir, &id, "It started moving again.");
        }
        self.watch_for_stuck();
    }

    /// Looks in while helpers are in a turn; each one gone quiet gets one card for its person.
    fn watch_for_stuck(self: &Arc<Self>) {
        if std::mem::replace(&mut self.lock_state().watching, true) {
            return;
        }
        let handle = Arc::clone(self);
        let every = Duration::from_millis((stuck_after_ms() / 4).min(60_000));
        let _ = std::thread::Builder::new().name(format!("swarm-watch-{}", self.swarm_id)).spawn(move || loop {
            let ended = handle.wait_interval_or_shutdown(every);
            let quiet: Vec<String> = {
                let mut st = handle.lock_state();
                if ended || st.progress.is_empty() {
                    st.watching = false;
                    return;
                }
                stuck_helpers(&st).into_iter().map(|(name, _)| name).filter(|n| !st.stuck_cards.contains_key(n)).collect()
            };
            for name in quiet {
                handle.say_stuck(&name);
            }
        });
    }

    fn say_stuck(self: &Arc<Self>, name: &str) {
        let quiet = match stuck_after_ms().div_ceil(60_000) {
            1 => "a minute".to_string(),
            m => format!("{m} minutes"),
        };
        let (brief, thread) = {
            let st = self.lock_state();
            (brief_of(&st.board, name), st.members.get("coordinator").map(|m| m.thread_id.clone()).unwrap_or_default())
        };
        let id = crate::records::add_decision_with(
            &self.base_cfg.data_dir,
            "helper_stuck",
            &format!("The helper \"{name}\" has made no progress for {quiet}. Whichever you choose, what it has done so far is kept. It was asked to: {}", truncate(&brief, 300)),
            None,
            &thread,
            json!({"title": "A helper has stopped moving", "yes": "Start it again", "no": "Stop it", "swarm_id": self.swarm_id, "swarm_dir": self.swarm_dir.to_string_lossy(), "member": name}),
        );
        self.lock_state().stuck_cards.insert(name.to_string(), id);
        let _ = self.post_message("monitor", Some("main"), "control", &format!("@coordinator [stall] {name} has made no progress for {quiet}; your person was asked whether to start it again."));
    }

    /// Parks a member the way `leave_turn(.., "stopped")` does (stopped, mentions-only wake,
    /// cursor at the board head so queued chatter does not rewake it), but keeps this thread the
    /// owner: used by the worker thread itself for the turn ceiling and the allowance gate.
    fn park_member(self: &Arc<Self>, name: &str, why: &str) {
        let member = {
            let mut st = self.lock_state();
            let head = st.meta.head_seq;
            let Some(m) = st.members.get_mut(name) else { return };
            if m.state == "killed" {
                return;
            }
            m.state = "stopped".to_string();
            m.wake_mode = "mentions".to_string();
            m.wait_since = head;
            m.last_error = Some(truncate(why, 400));
            let m = m.clone();
            let _ = board::save_members_unlocked(&self.swarm_dir, &st.members);
            m
        };
        self.emit_member_state(name, &member);
    }

    /// Why this member must not start another turn, if so: the per-member turn ceiling, or the
    /// person's AI allowance already reached (an approved budget gate lets work continue,
    /// exactly as in the main agent loop).
    fn turn_park_reason(&self, name: &str) -> Option<String> {
        let done = self.lock_state().turn_counts.get(name).copied().unwrap_or(0);
        if done >= MAX_WORKER_TURNS {
            return Some(format!("turn limit reached ({done} turns); parked until mentioned again"));
        }
        let policy = crate::model_router::load_routing_policy(&self.root_data_dir);
        let window = crate::allowance::tightest(&policy, &crate::records::load_usage_ledger(&self.base_cfg.data_dir), crate::records::now_millis())?;
        if !window.reached() || crate::records::consume_approved_budget_gate(&self.base_cfg.data_dir, "allowance").is_some() {
            return None;
        }
        Some(format!("{} reached (${:.2} used of ${:.2}); parked until approved", window.label, window.spent_usd, window.limit_usd))
    }

    /// Leaves a silent turn behind, so a late reply does nothing, and returns the helper's task. Its files
    /// are untouched: unlike a kill, a stopped helper can be messaged back to work.
    fn leave_turn(self: &Arc<Self>, name: &str, state: &str) -> Result<String, String> {
        let (member, brief) = {
            let mut st = self.lock_state();
            let head = st.meta.head_seq;
            let m = st.members.get_mut(name).filter(|m| m.state != "killed").ok_or("that helper has already been stopped")?;
            m.state = state.to_string();
            m.wait_since = head;
            m.last_error = None;
            // Passing chatter must not bring back a helper its person stopped.
            if state == "stopped" {
                m.wake_mode = "mentions".to_string();
            }
            let member = m.clone();
            *st.turns.entry(name.to_string()).or_default() += 1;
            st.active_threads.remove(name);
            st.progress.remove(name);
            st.stuck_cards.remove(name);
            board::save_members_unlocked(&self.swarm_dir, &st.members)?;
            (member, brief_of(&st.board, name))
        };
        self.emit_member_state(name, &member);
        Ok(brief)
    }

    fn start_again(self: &Arc<Self>, name: &str) -> Result<(), String> {
        let brief = self.leave_turn(name, "waiting")?;
        self.post_message("coordinator", Some("main"), "post", &format!("@{name} Your last step appears stuck. Check what happened and continue. Your task: {brief}")).map(drop)
    }

    pub fn switch_model(
        self: &Arc<Self>,
        caller: &str,
        target_opt: Option<&str>,
        new_model_opt: Option<&str>,
    ) -> Result<SwarmMember, (u16, String)> {
        let target = target_opt
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(caller);

        let updated: SwarmMember;
        {
            let mut st = self.lock_state();
            if st.shutdown || st.meta.status == "killed" {
                return Err((409, "swarm is killed".to_string()));
            }
            let caller_model = st
                .members
                .get(caller)
                .map(|m| m.model.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| self.base_cfg.model_id.clone());

            let member = st
                .members
                .get(target)
                .ok_or_else(|| (404, format!("worker '{target}' not found")))?;

            if caller != "coordinator" && caller != target && member.added_by != caller {
                return Err((
                    403,
                    format!("worker '{caller}' cannot switch model of '{target}'"),
                ));
            }
            if member.state == "working" {
                return Err((
                    409,
                    format!(
                        "cannot switch model for '{target}' while state is 'working'; wait until it is 'waiting'"
                    ),
                ));
            }
            if member.state == "killed" {
                return Err((
                    409,
                    format!("cannot switch model for permanently killed worker '{target}'"),
                ));
            }

            let next_model = new_model_opt
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or(caller_model);

            let m_mut = st.members.get_mut(target).unwrap();
            m_mut.model = next_model;
            m_mut.last_error = None;
            if m_mut.state == "stopped" {
                m_mut.state = "waiting".to_string();
            }
            updated = m_mut.clone();
            board::save_members_unlocked(&self.swarm_dir, &st.members)
                .map_err(|e| (500, e))?;
            self.inner.1.notify_all();
        }
        self.emit_member_state(target, &updated);
        Ok(updated)
    }

    pub fn kill_worker(
        self: &Arc<Self>,
        caller: &str,
        target_name: &str,
    ) -> Result<Value, (u16, String)> {
        let target = target_name.trim();
        if target.is_empty() || target == "coordinator" || target == "all" {
            return Err((400, format!("cannot kill '{target}' via worker kill")));
        }

        let mut killed_members: Vec<(String, SwarmMember)> = Vec::new();
        {
            let mut st = self.lock_state();
            let matching_names: Vec<String> = if st.members.contains_key(target) {
                vec![target.to_string()]
            } else {
                // Sharded group kill: `<target>-1..k`
                let prefix = format!("{target}-");
                let group: Vec<String> = st
                    .members
                    .keys()
                    .filter(|k| {
                        k.strip_prefix(&prefix)
                            .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                    })
                    .cloned()
                    .collect();
                if group.is_empty() {
                    return Err((404, format!("worker '{target}' not found")));
                }
                group
            };

            for name in &matching_names {
                let m = st.members.get(name).unwrap();
                if caller != "coordinator" && m.added_by != caller {
                    return Err((
                        403,
                        format!("worker '{caller}' may only kill helpers it added (not '{name}')"),
                    ));
                }
            }

            for name in matching_names {
                if let Some(m) = st.members.get_mut(&name) {
                    if m.state != "killed" {
                        m.state = "killed".to_string();
                        killed_members.push((name.clone(), m.clone()));
                        st.progress.remove(&name);
                        st.stuck_cards.remove(&name);
                    }
                }
            }
            board::save_members_unlocked(&self.swarm_dir, &st.members)
                .map_err(|e| (500, e))?;
            self.inner.1.notify_all();
        }

        let mut killed_names = Vec::with_capacity(killed_members.len());
        for (name, m) in killed_members {
            let ws_mode = WorkspaceMode::parse(Some(&m.workspace_mode)).unwrap_or(WorkspaceMode::Inherit);
            workspace::cleanup_workspace(
                &self.swarm_dir,
                &self.base_cfg.workspace_dir,
                &name,
                ws_mode,
                Path::new(&m.workspace_path),
            );
            self.emit_member_state(&name, &m);
            killed_names.push(name);
        }

        Ok(json!({
            "ok": true,
            "swarm_id": self.swarm_id,
            "killed": killed_names,
        }))
    }

    pub fn kill_swarm(self: &Arc<Self>) -> Result<SwarmMeta, String> {
        let mut to_clean: Vec<(String, SwarmMember)> = Vec::new();
        let meta_out: SwarmMeta;
        {
            let mut st = self.lock_state();
            st.shutdown = true;
            st.meta.status = "killed".to_string();
            st.meta.updated_ms = now_millis();
            for (name, m) in st.members.iter_mut() {
                if name != "coordinator" && m.state != "killed" {
                    m.state = "killed".to_string();
                    to_clean.push((name.clone(), m.clone()));
                }
            }
            board::save_members_unlocked(&self.swarm_dir, &st.members)?;
            board::save_meta_unlocked(&self.swarm_dir, &st.meta)?;
            meta_out = st.meta.clone();
            self.inner.1.notify_all();
        }

        for (name, m) in to_clean {
            let ws_mode =
                WorkspaceMode::parse(Some(&m.workspace_mode)).unwrap_or(WorkspaceMode::Inherit);
            workspace::cleanup_workspace(
                &self.swarm_dir,
                &self.base_cfg.workspace_dir,
                &name,
                ws_mode,
                Path::new(&m.workspace_path),
            );
            self.emit_member_state(&name, &m);
        }
        Ok(meta_out)
    }

    pub fn channel_op(
        self: &Arc<Self>,
        caller: &str,
        op: &str,
        channel_raw: Option<&str>,
        topic: Option<&str>,
        target_member_opt: Option<&str>,
    ) -> Result<Value, (u16, String)> {
        match op.trim() {
            "list" => {
                let st = self.lock_state();
                let items: Vec<Value> = st
                    .channels
                    .channels
                    .values()
                    .map(|c| {
                        let subs: Vec<String> = st
                            .members
                            .iter()
                            .filter(|(_, m)| {
                                m.state != "killed" && m.channels.iter().any(|mc| mc == &c.name)
                            })
                            .map(|(n, _)| n.clone())
                            .collect();
                        let mut cj = c.to_json();
                        cj["subscriber_count"] = json!(if c.name == "main" {
                            st.members.values().filter(|m| m.state != "killed").count()
                        } else {
                            subs.len()
                        });
                        cj["subscribers"] = json!(subs);
                        cj
                    })
                    .collect();
                Ok(json!({ "ok": true, "channels": items }))
            }
            "create" => {
                let raw = channel_raw.ok_or_else(|| (400, "channel name is required".to_string()))?;
                let name = normalize_channel_name(raw).map_err(|e| (400, e))?;
                if name == "main" {
                    return Err((400, "channel 'main' already exists".to_string()));
                }
                let mut st = self.lock_state();
                if st.channels.channels.contains_key(&name) {
                    return Err((409, format!("channel '#{name}' already exists")));
                }
                let info = ChannelInfo {
                    name: name.clone(),
                    topic: truncate(topic.unwrap_or("").trim(), 160),
                    created_by: caller.to_string(),
                    created_ms: now_millis(),
                    archived: false,
                };
                st.channels.channels.insert(name, info.clone());
                channels::save_channels(&self.swarm_dir, &st.channels)
                    .map_err(|e| (500, e))?;
                Ok(json!({ "ok": true, "channel": info.to_json() }))
            }
            "archive" => {
                let raw = channel_raw.ok_or_else(|| (400, "channel name is required".to_string()))?;
                let name = normalize_channel_name(raw).map_err(|e| (400, e))?;
                if name == "main" {
                    return Err((400, "channel 'main' cannot be archived".to_string()));
                }
                let mut st = self.lock_state();
                let info = st
                    .channels
                    .channels
                    .get_mut(&name)
                    .ok_or_else(|| (404, format!("channel '#{name}' not found")))?;
                info.archived = true;
                let cloned = info.clone();
                channels::save_channels(&self.swarm_dir, &st.channels)
                    .map_err(|e| (500, e))?;
                Ok(json!({ "ok": true, "channel": cloned.to_json() }))
            }
            "subscribe" | "unsubscribe" => {
                let raw = channel_raw.ok_or_else(|| (400, "channel name is required".to_string()))?;
                let ch_name = normalize_channel_name(raw).map_err(|e| (400, e))?;
                if ch_name == "main" {
                    return Err((400, "everyone is already always in 'main'".to_string()));
                }
                let target = target_member_opt
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(caller);
                let updated: SwarmMember;
                {
                    let mut st = self.lock_state();
                    if op == "subscribe" {
                        let ch = st
                            .channels
                            .channels
                            .get(&ch_name)
                            .ok_or_else(|| (404, format!("channel '#{ch_name}' not found")))?;
                        if ch.archived {
                            return Err((409, format!("channel '#{ch_name}' is archived")));
                        }
                    }
                    let m = st
                        .members
                        .get(target)
                        .ok_or_else(|| (404, format!("member '{target}' not found")))?;
                    if caller != "coordinator" && caller != target && m.added_by != caller {
                        return Err((
                            403,
                            format!("worker '{caller}' cannot modify channels for '{target}'"),
                        ));
                    }
                    let m_mut = st.members.get_mut(target).unwrap();
                    if op == "subscribe" {
                        if !m_mut.channels.iter().any(|c| c == &ch_name) {
                            m_mut.channels.push(ch_name);
                        }
                    } else {
                        m_mut.channels.retain(|c| c != &ch_name);
                    }
                    updated = m_mut.clone();
                    board::save_members_unlocked(&self.swarm_dir, &st.members)
                        .map_err(|e| (500, e))?;
                }
                self.emit_member_state(target, &updated);
                Ok(json!({ "ok": true, "member": target, "channels": updated.channels }))
            }
            other => Err((400, format!("unknown channel op '{other}'"))),
        }
    }
}

fn has_live_model(cfg: &Config) -> bool {
    cfg.model_configured()
}

/// Every tool a worker may use. A worker thread runs outside the run's safety
/// monitor, so this is a hard limit and not only the list in its instructions.
const WORKER_TOOLS: [&str; 12] = [
    "board",
    "company_files",
    "query_company_db",
    "post_message",
    "read_board",
    "swarm_wait",
    "swarm",
    "read_file",
    "write_file",
    "patch_file",
    "list_dir",
    "search_files",
];

fn tool_allowed_for_scope(scope: &Value, tool: &str) -> bool {
    if scope.is_null() {
        return true;
    }
    if scope["read_only"].as_bool() == Some(true)
        && matches!(
            tool,
            "write_file" | "patch_file" | "move_file" | "delete_file" | "export_file"
        )
    {
        return false;
    }
    if let Some(arr) = scope.as_array().or_else(|| scope["allowed_tools"].as_array()) {
        let always_coord = matches!(tool, "post_message" | "read_board" | "swarm_wait" | "swarm");
        if always_coord {
            return true;
        }
        return arr.iter().any(|v| v.as_str() == Some(tool));
    }
    true
}

/// Records one worker turn's model usage in the person's usage ledger (`source = "swarm"`),
/// priced the same way the main agent loop prices a call (audit F1/F2). A turn that errors
/// mid-loop returns Err from the inner fn and is not recorded.
fn record_swarm_usage(handle: &SwarmHandle, member: &SwarmMember, usage: &ModelCallUsage, calls: u64) {
    if calls == 0 {
        return;
    }
    let pricing = crate::records::load_effective_model_pricing(&handle.root_data_dir);
    let price = crate::records::resolve_model_price(&pricing, &usage.model_id);
    let cost_usd = crate::records::compute_call_cost_usd(&price, usage.prompt_tokens, usage.completion_tokens, usage.cached_tokens);
    crate::records::append_usage_ledger(
        &handle.base_cfg.data_dir,
        &crate::records::UsageLedgerEntry {
            ts_ms: crate::records::now_millis(),
            run_id: handle.swarm_id.clone(),
            thread_id: member.thread_id.clone(),
            person_id: handle.person_id.clone(),
            engagement_id: None,
            client_id: None,
            source: "swarm".to_string(),
            finished: false,
            answered: false,
            usage: crate::records::RunUsage {
                model_id: if usage.model_id.trim().is_empty() { member.model.clone() } else { usage.model_id.clone() },
                calls,
                prompt_tokens: usage.prompt_tokens,
                completion_tokens: usage.completion_tokens,
                total_tokens: usage.total_tokens,
                cached_tokens: usage.cached_tokens,
                latency_ms: usage.latency_ms,
                cost_usd,
                ..Default::default()
            },
        },
    );
}

fn run_ergon_worker_turn(
    handle: &Arc<SwarmHandle>,
    worker_name: &str,
    member: &SwarmMember,
    waking_messages: &[BoardMessage],
    cfg: &Config,
    turn: u64,
) -> Result<(ModelCallUsage, u64), String> {
    let out = run_ergon_worker_turn_inner(handle, worker_name, member, waking_messages, cfg, turn);
    if let Ok((usage, calls)) = &out {
        record_swarm_usage(handle, member, usage, *calls);
    }
    out
}

fn run_ergon_worker_turn_inner(
    handle: &Arc<SwarmHandle>,
    worker_name: &str,
    member: &SwarmMember,
    waking_messages: &[BoardMessage],
    cfg: &Config,
    turn: u64,
) -> Result<(ModelCallUsage, u64), String> {
    let desk_enabled = crate::desk::is_enabled(&handle.root_data_dir, &[]);
    let worker_tools: Vec<&str> = WORKER_TOOLS
        .iter()
        .copied()
        .filter(|t| desk_enabled || *t != "board")
        .collect();
    let mut prompt = format!(
        "You are swarm worker `{worker_name}` (role: `{}`).\n\
         Workspace: `{}` (mode: `{}`).\n\
         Channels: {:?} (plus `main`).\n\
         Tools available: `{}`.\n\
         PROTOCOL: Reply with ONE JSON object: {{\"tool\":\"<name>\",\"args\":{{...}}}} or {{\"done\":true,\"summary\":\"...\"}}.",
        member.role,
        member.workspace_path,
        member.workspace_mode,
        member.channels,
        worker_tools.join("`, `"),
    );
    if desk_enabled {
        prompt.push_str(
            "\nboard {\"action\":\"get|find\"} reads the warehouse board; company_files {\"action\":\"list|read|write\"} and query_company_db {\"table\":\"...\"} read company data. You never send, change records or publish: report what you found or wrote to the board with post_message and the coordinator acts on it.",
        );
    } else {
        prompt.push_str(
            "\ncompany_files {\"action\":\"list|read|write\"} and query_company_db {\"table\":\"...\"} read company data. You never send, change records or publish: report what you found or wrote to the board with post_message and the coordinator acts on it.",
        );
    }
    if !member.capability_scope.is_null() {
        prompt.push_str(&format!("\nCapability scope: {}", member.capability_scope));
    }

    let wake_text = waking_messages
        .iter()
        .map(|m| format!("#{} [{}] {}: {}", m.seq, m.channel, m.agent, m.text))
        .collect::<Vec<_>>()
        .join("\n");

    let mut messages = vec![
        json!({ "role": "system", "content": prompt }),
        json!({ "role": "user", "content": wake_text }),
    ];

    let ctx = handle.tool_ctx.clone().unwrap_or_else(|| ToolCtx {
        library: Arc::new(Mutex::new(crate::library::Library::load(
            &handle.root_data_dir,
        ))),
        root_data_dir: handle.root_data_dir.clone(),
        person_id: handle.person_id.clone(),
    });

    let over = || {
        let st = handle.lock_state();
        st.shutdown || st.meta.status == "killed" || st.members.get(worker_name).is_some_and(|m| m.state == "killed") || st.turns.get(worker_name).copied().unwrap_or(0) != turn
    };
    let mut total_usage = ModelCallUsage::default();
    let mut calls: u64 = 0;
    for _step in 0..16 {
        if over() {
            return Ok((total_usage, calls));
        }

        let (parsed, usage) = call_model_with_usage(cfg, &member.thread_id, &messages)?;
        calls += 1;
        if !usage.model_id.trim().is_empty() {
            total_usage.model_id = usage.model_id.clone();
        }
        total_usage.prompt_tokens = total_usage.prompt_tokens.saturating_add(usage.prompt_tokens);
        total_usage.completion_tokens = total_usage.completion_tokens.saturating_add(usage.completion_tokens);
        total_usage.total_tokens = total_usage.total_tokens.saturating_add(usage.total_tokens);
        total_usage.cached_tokens = total_usage.cached_tokens.saturating_add(usage.cached_tokens);
        total_usage.latency_ms = total_usage.latency_ms.saturating_add(usage.latency_ms);
        // Stopped or started again while the model was silent: the late answer is not acted on.
        if over() {
            return Ok((total_usage, calls));
        }
        handle.touch(worker_name);
        let reply_text = parsed.to_string();
        if parsed["done"].as_bool() == Some(true) {
            // The coordinator is woken by this: a worker that finishes always reports.
            let summary = parsed["summary"].as_str().unwrap_or("finished").trim().to_string();
            let _ = handle.post_message(worker_name, None, "post", &format!("@coordinator {worker_name} finished: {}", truncate(&summary, 1500)));
            return Ok((total_usage, calls));
        }
        let tool = parsed["tool"]
            .as_str()
            .ok_or("worker reply missing 'tool' or 'done'")?
            .to_string();
        let mut args = parsed["args"].clone();
        if !args.is_object() {
            args = json!({});
        }
        crate::tools::strip_server_keys(&mut args);
        if let Some(obj) = args.as_object_mut() {
            obj.insert("_agent".to_string(), json!(worker_name));
            obj.insert("_swarm_id".to_string(), json!(handle.swarm_id));
            obj.insert(
                "_swarm_dir".to_string(),
                json!(handle.swarm_dir.to_string_lossy().into_owned()),
            );
            obj.insert("_thread".to_string(), json!(member.thread_id));
        }

        let target = args["path"]
            .as_str()
            .or_else(|| args["name"].as_str())
            .or_else(|| args["channel"].as_str())
            .unwrap_or("")
            .to_string();
        handle.emit_event(
            "agent_tool_activity",
            &member.thread_id,
            json!({
                "swarm_id": handle.swarm_id,
                "thread_id": member.thread_id,
                "agent": worker_name,
                "tool": tool,
                "target": target,
                "state": "running",
                "ts_ms": now_millis(),
                "model": member.model,
            }),
        );

        let tool_res = if !WORKER_TOOLS.contains(&tool.as_str()) {
            Err(format!("tool '{tool}' is not one a worker may use"))
        } else if tool == "board" && !desk_enabled {
            Err("board is only available when the Office desk app (desk-suite) is installed for this company".to_string())
        } else if tool == "board" && !matches!(args["action"].as_str().unwrap_or("get"), "get" | "find") {
            Err("workers only read the board: tell the coordinator what to change".to_string())
        } else if !tool_allowed_for_scope(&member.capability_scope, &tool) {
            Err(format!(
                "tool '{tool}' denied by capability_scope for worker '{worker_name}'"
            ))
        } else if let Some(swarm_res) =
            execute_swarm_tool_with_events(cfg, &ctx, &tool, &args, handle.events.as_ref())
        {
            swarm_res
        } else {
            crate::execute_tool_full(cfg, &ctx, &tool, &args)
        };

        let (state_str, result_str) = match tool_res {
            Ok(s) => ("done", s),
            Err(e) => ("error", format!("error: {e}")),
        };
        handle.emit_event(
            "agent_tool_activity",
            &member.thread_id,
            json!({
                "swarm_id": handle.swarm_id,
                "thread_id": member.thread_id,
                "agent": worker_name,
                "tool": tool,
                "target": target,
                "state": state_str,
                "ts_ms": now_millis(),
                "model": member.model,
            }),
        );
        // After the event: a post the step made has already woken whoever waits for it.
        handle.touch(worker_name);

        messages.push(json!({ "role": "assistant", "content": reply_text }));
        messages.push(json!({
            "role": "user",
            "content": format!("Tool result for {tool}:\n{result_str}"),
        }));
    }
    let _ = handle.post_message(worker_name, None, "post", &format!("@coordinator {worker_name} ran out of steps before it said it was done; check what it wrote."));
    Ok((total_usage, calls))
}

pub fn resolve_swarm_dir_for_tool(
    cfg: &Config,
    ctx: &ToolCtx,
    args: &Value,
) -> Result<(PathBuf, String, Option<String>), String> {
    if let Some(explicit_dir) = args["_swarm_dir"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let p = PathBuf::from(explicit_dir);
        let sid = args["swarm_id"]
            .as_str()
            .or_else(|| args["_swarm_id"].as_str())
            .unwrap_or("default")
            .to_string();
        let tid = args["ticket_id"].as_str().map(str::to_string);
        return Ok((p, sid, tid));
    }
    if let Some(ticket_id) = args["ticket_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !crate::auth::manages_company(&ctx.root_data_dir, &ctx.person_id) {
            return Err("support ticket boards are for an administrator".to_string());
        }
        let dir = board::ticket_swarm_dir(&ctx.root_data_dir, ticket_id)?;
        return Ok((dir, format!("ticket-{ticket_id}"), Some(ticket_id.to_string())));
    }
    let swarm_id = args["swarm_id"]
        .as_str()
        .or_else(|| args["_swarm_id"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("default");
    let clean_id = board::validate_safe_id(swarm_id, "swarm_id")?;
    let dir = board::person_swarm_dir(&cfg.data_dir, &clean_id)?;
    Ok((dir, clean_id, None))
}

fn known_models_json(cfg: &Config, root_data_dir: &Path) -> Value {
    let pricing = crate::records::load_effective_model_pricing(root_data_dir);
    let mut models = Vec::new();
    let mut seen = HashSet::new();
    if !cfg.model_id.trim().is_empty() {
        seen.insert(cfg.model_id.clone());
        models.push(json!({
            "id": cfg.model_id,
            "name": cfg.model_id,
            "active": true,
            "quota_remaining": 1.0,
            "quota_resets": Value::Null,
            "quota_note": "configured model",
        }));
    }
    for id in pricing.keys() {
        if seen.insert(id.clone()) {
            models.push(json!({
                "id": id,
                "name": id,
                "active": false,
                "quota_remaining": 1.0,
                "quota_resets": Value::Null,
                "quota_note": "available",
            }));
        }
    }
    json!({
        "ok": true,
        "current_model": cfg.model_id,
        "models": models,
    })
}

/// Public tool entrypoint for the 4 native swarm tools:
/// `swarm`, `post_message`, `read_board`, `swarm_wait`.
/// Returns `None` if `name` is not a swarm tool.
pub fn execute_swarm_tool(
    cfg: &Config,
    ctx: &ToolCtx,
    name: &str,
    args: &Value,
) -> Option<Result<String, String>> {
    execute_swarm_tool_with_events(cfg, ctx, name, args, None)
}

pub fn execute_swarm_tool_with_events(
    cfg: &Config,
    ctx: &ToolCtx,
    name: &str,
    args: &Value,
    events: Option<&RunEventBus>,
) -> Option<Result<String, String>> {
    if !matches!(name, "swarm" | "post_message" | "read_board" | "swarm_wait") {
        return None;
    }
    Some(execute_swarm_tool_inner(cfg, ctx, name, args, events))
}

fn execute_swarm_tool_inner(
    cfg: &Config,
    ctx: &ToolCtx,
    name: &str,
    args: &Value,
    events: Option<&RunEventBus>,
) -> Result<String, String> {
    let (swarm_dir, swarm_id, ticket_id) = resolve_swarm_dir_for_tool(cfg, ctx, args)?;
    let caller = args["_agent"]
        .as_str()
        .or_else(|| args["agent"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("coordinator");
    let handle = open_or_create_swarm(
        &swarm_dir,
        &swarm_id,
        args["title"].as_str().unwrap_or(""),
        &ctx.person_id,
        ticket_id.as_deref(),
        cfg,
        &ctx.root_data_dir,
        events.cloned(),
        Some(ctx.clone()),
    )?;
    if crate::growth_engine::saw_results() {
        handle.idea_results.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    match name {
        "swarm" => {
            let action = args["action"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("swarm tool requires args.action")?;
            match action {
                "title" => {
                    if caller != "coordinator" {
                        return Err("only the coordinator may rename the swarm title".to_string());
                    }
                    let title = args["title"]
                        .as_str()
                        .ok_or("swarm{action:\"title\"} requires args.title")?;
                    let meta = handle.set_title(title)?;
                    Ok(json!({ "ok": true, "swarm": meta.to_json() }).to_string())
                }
                "status" => Ok(handle.status_json().to_string()),
                "models" => Ok(known_models_json(cfg, &ctx.root_data_dir).to_string()),
                "add" => {
                    let w_name = args["name"]
                        .as_str()
                        .ok_or("swarm{action:\"add\"} requires args.name")?;
                    let brief = args["brief"]
                        .as_str()
                        .ok_or("swarm{action:\"add\"} requires args.brief")?;
                    // A helper from the shared library: its instructions lead the brief.
                    let profiled;
                    let brief = match args["profile"].as_str().map(str::trim).filter(|p| !p.is_empty()) {
                        Some(pid) => {
                            let item = ctx.library.lock().unwrap().get(pid).filter(|i| i.kind == "subagent");
                            let item = item.ok_or_else(|| format!("no helper '{pid}' in the shared library; leave profile out to write a custom brief"))?;
                            profiled = format!("{}\n\n{brief}", item.instructions);
                            profiled.as_str()
                        }
                        None => brief,
                    };
                    let channels_vec: Option<Vec<String>> =
                        args["channels"].as_array().map(|arr| {
                            arr.iter()
                                .filter_map(|x| x.as_str().map(str::to_string))
                                .collect()
                        });
                    let tasks_vec: Option<Vec<String>> = args["tasks"].as_array().map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(str::to_string))
                            .collect()
                    });
                    let n = args["n"].as_u64().map(|v| v as usize);
                    let cap_scope = args.get("capability_scope").cloned();
                    let out = handle.add_workers(
                        caller,
                        w_name,
                        brief,
                        args["fork"].as_str(),
                        args["workspace"].as_str(),
                        channels_vec.as_deref(),
                        n,
                        tasks_vec.as_deref(),
                        args["model"].as_str(),
                        cap_scope,
                        args["remote_node_id"].as_str(),
                        args["role"].as_str(),
                    )?;
                    Ok(out.to_string())
                }
                "model" => {
                    let m = handle
                        .switch_model(caller, args["name"].as_str(), args["model"].as_str())
                        .map_err(|(code, msg)| format!("HTTP {code}: {msg}"))?;
                    Ok(json!({ "ok": true, "member": m.to_json() }).to_string())
                }
                "kill" => {
                    let target = args["name"]
                        .as_str()
                        .ok_or("swarm{action:\"kill\"} requires args.name")?;
                    let out = handle
                        .kill_worker(caller, target)
                        .map_err(|(code, msg)| format!("HTTP {code}: {msg}"))?;
                    Ok(out.to_string())
                }
                "channel" => {
                    let op = args["op"]
                        .as_str()
                        .ok_or("swarm{action:\"channel\"} requires args.op")?;
                    let out = handle
                        .channel_op(
                            caller,
                            op,
                            args["channel"].as_str(),
                            args["topic"].as_str(),
                            args["name"].as_str(),
                        )
                        .map_err(|(code, msg)| format!("HTTP {code}: {msg}"))?;
                    Ok(out.to_string())
                }
                other => Err(format!("unknown swarm action '{other}'")),
            }
        }
        "post_message" => {
            let text = args["text"]
                .as_str()
                .ok_or("post_message requires args.text")?;
            let channel = args["channel"].as_str();
            let kind = args["kind"].as_str().unwrap_or("post");
            let msg = handle.post_message(caller, channel, kind, text)?;
            Ok(json!({ "ok": true, "message": msg.to_json() }).to_string())
        }
        "read_board" => {
            if args["status"].as_bool() == Some(true) {
                return Ok(handle.status_json().to_string());
            }
            let since = args["since"].as_u64();
            let limit = args["limit"].as_u64().unwrap_or(20) as usize;
            let seqs_vec: Option<Vec<u64>> = args["seqs"].as_array().map(|arr| {
                arr.iter().filter_map(|x| x.as_u64()).collect()
            });
            let out = handle.read_board(
                caller,
                since,
                limit,
                seqs_vec.as_deref(),
                args["channel"].as_str(),
            )?;
            Ok(out.to_string())
        }
        "swarm_wait" => {
            let since = args["since"].as_u64().unwrap_or(0);
            let mentions_only = args["mentions_only"].as_bool().unwrap_or(true);
            // Never wait forever: a coordinator that hears nothing checks the board and decides.
            let timeout = Duration::from_millis(args["timeout_ms"].as_u64().unwrap_or(90_000).min(600_000));
            let timeout = Some(timeout);
            // Waiting on the board is not being stuck.
            let in_turn = handle.lock_state().progress.remove(caller).is_some();
            let outcome = handle.swarm_wait(caller, since, mentions_only, timeout);
            if in_turn {
                handle.lock_state().progress.insert(caller.to_string(), now_millis());
                handle.watch_for_stuck();
            }
            let outcome = outcome?;
            let msgs: Vec<Value> = outcome.messages.iter().map(BoardMessage::to_json).collect();
            Ok(json!({
                "ok": true,
                "timed_out": outcome.timed_out,
                "head": outcome.head,
                "messages": msgs,
            })
            .to_string())
        }
        _ => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn cfg_at(root: &Path) -> Config {
        Config {
            data_dir: root.join("person"),
            workspace_dir: root.join("ws"),
            memory_path: root.join("person/memory.md"),
            model_base_url: "http://127.0.0.1:9/v1".to_string(),
            model_id: "none".to_string(),
            api_key: None,
        }
    }

    fn handle_at(root: &Path, cfg: &Config) -> Arc<SwarmHandle> {
        std::fs::create_dir_all(root).unwrap();
        open_or_create_swarm(&root.join("swarm"), "sw-test", "Test", "person-1", None, cfg, root, None, None).unwrap()
    }

    fn scratch(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("ergon-swarm-audit-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    #[test]
    fn a_task_list_fans_out_to_at_most_32_workers() {
        let root = scratch("cap");
        let cfg = cfg_at(&root);
        let handle = handle_at(&root, &cfg);
        let tasks: Vec<String> = (0..40).map(|i| format!("slice {i}")).collect();
        let out = handle.add_workers("coordinator", "bulk", "Do the thing", None, None, None, None, Some(&tasks), None, None, None, None).unwrap();
        assert_eq!(out["added"].as_array().unwrap().len(), 32, "{out}");
        assert_eq!(handle.lock_state().members.len(), 33, "32 workers plus the coordinator");
        handle.kill_swarm().unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_worker_that_keeps_waking_another_parks_at_the_turn_ceiling() {
        let root = scratch("ceiling");
        let cfg = cfg_at(&root);
        let handle = handle_at(&root, &cfg);
        let a_turns = Arc::new(AtomicUsize::new(0));
        let b_turns = Arc::new(AtomicUsize::new(0));
        let (a2, b2) = (a_turns.clone(), b_turns.clone());
        handle.set_worker_executor(Arc::new(move |ctx: WorkerTurnCtx| {
            if ctx.worker_name == "aa" {
                a2.fetch_add(1, Ordering::SeqCst);
            } else {
                b2.fetch_add(1, Ordering::SeqCst);
            }
            let other = if ctx.worker_name == "aa" { "bb" } else { "aa" };
            let _ = ctx.handle.post_message(&ctx.worker_name, None, "post", &format!("@{other} again"));
            Ok(())
        }));
        handle.add_workers("coordinator", "aa", "Ping", None, None, None, None, None, None, None, None, None).unwrap();
        handle.add_workers("coordinator", "bb", "Pong", None, None, None, None, None, None, None, None, None).unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if a_turns.load(Ordering::SeqCst) >= 25 && b_turns.load(Ordering::SeqCst) >= 25 {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // Parked means parked: no further turns once the board quiets.
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(a_turns.load(Ordering::SeqCst), 25, "aa must park at the turn ceiling");
        assert_eq!(b_turns.load(Ordering::SeqCst), 25, "bb must park at the turn ceiling");
        let st = handle.lock_state();
        assert_eq!(st.members["aa"].state, "stopped");
        assert_eq!(st.members["bb"].state, "stopped");
        drop(st);
        handle.kill_swarm().unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_worker_turn_records_its_model_usage_in_the_persons_ledger() {
        use std::io::{BufRead, BufReader, Read, Write};
        let root = scratch("ledger");
        // Stand-in model: answers done with a small usage block, for every call.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut r = BufReader::new(stream.try_clone().unwrap());
                let mut len = 0usize;
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0u8; len];
                let _ = r.read_exact(&mut body);
                let payload = r#"{"id":"m1","choices":[{"message":{"role":"assistant","content":"{\"done\":true,\"summary\":\"ok\"}"}}],"usage":{"prompt_tokens":11,"completion_tokens":7,"total_tokens":18,"prompt_tokens_details":{"cached_tokens":3}}}"#;
                let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", payload.len(), payload);
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        let mut cfg = cfg_at(&root);
        cfg.model_base_url = format!("http://{addr}/v1");
        cfg.model_id = "stub-model".to_string();
        let handle = handle_at(&root, &cfg);
        handle.add_workers("coordinator", "ledg", "Do it", None, None, None, None, None, None, None, None, None).unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut found = Vec::new();
        while Instant::now() < deadline {
            found = crate::records::load_usage_ledger(&cfg.data_dir);
            if found.iter().any(|e| e.source == "swarm") {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let entry = found.iter().find(|e| e.source == "swarm").expect("worker turn must record a swarm ledger entry");
        assert_eq!(entry.person_id, "person-1");
        assert_eq!(entry.usage.calls, 1);
        assert_eq!(entry.usage.prompt_tokens, 11);
        assert_eq!(entry.usage.completion_tokens, 7);
        handle.kill_swarm().unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_coordinator_mention_resets_the_turn_ceiling() {
        // Sentinel round-1 regression: a member parked at the ceiling must be revivable by an
        // explicit coordinator mention (the park message promises exactly that), while a
        // worker-to-worker mention must NOT reset the counter (that would unbind the ping-pong).
        let root = scratch("resume");
        let cfg = cfg_at(&root);
        let handle = handle_at(&root, &cfg);
        let a_turns = Arc::new(AtomicUsize::new(0));
        let b_turns = Arc::new(AtomicUsize::new(0));
        let (a2, b2) = (a_turns.clone(), b_turns.clone());
        handle.set_worker_executor(Arc::new(move |ctx: WorkerTurnCtx| {
            if ctx.worker_name == "aa" {
                a2.fetch_add(1, Ordering::SeqCst);
            } else {
                b2.fetch_add(1, Ordering::SeqCst);
            }
            let other = if ctx.worker_name == "aa" { "bb" } else { "aa" };
            let _ = ctx.handle.post_message(&ctx.worker_name, None, "post", &format!("@{other} again"));
            Ok(())
        }));
        handle.add_workers("coordinator", "aa", "Ping", None, None, None, None, None, None, None, None, None).unwrap();
        handle.add_workers("coordinator", "bb", "Pong", None, None, None, None, None, None, None, None, None).unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if a_turns.load(Ordering::SeqCst) >= 25 && b_turns.load(Ordering::SeqCst) >= 25 {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(a_turns.load(Ordering::SeqCst), 25, "aa parked at the ceiling");
        assert_eq!(b_turns.load(Ordering::SeqCst), 25, "bb parked at the ceiling");
        // Explicit coordinator restart revives aa for exactly one fresh stretch; aa's worker
        // mention to bb must not revive bb.
        handle.post_message("coordinator", Some("main"), "post", "@aa resume").unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if a_turns.load(Ordering::SeqCst) > 25 {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(a_turns.load(Ordering::SeqCst), 26, "coordinator mention restarted aa exactly once");
        assert_eq!(b_turns.load(Ordering::SeqCst), 25, "worker mention must not reset bb");
        handle.kill_swarm().unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }
}

