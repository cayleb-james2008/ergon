//! Compatibility shim bridging legacy `/api/sessions/*` and `session_board`
//! calls cleanly to `crate::swarm`, using clean role names without RPG ranks.

use crate::records::now_millis;
use crate::swarm::board::{self, BoardMessage};
use crate::tools::{atomic_write_bytes_with_mode, truncate};
use crate::{Config, Store};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const MAX_BOARD_MESSAGES: usize = 300;
const LEGACY_SWARM_ID: &str = "legacy-sessions";

pub fn board_path(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("session_board.json")
}

fn legacy_swarm_dir(person_data_dir: &Path) -> PathBuf {
    board::person_swarms_dir(person_data_dir).join(LEGACY_SWARM_ID)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionBoardMessage {
    pub seq: u64,
    pub from_session: String,
    pub to_session: String,
    pub rank: Option<String>,
    pub tag: String,
    pub text: String,
    pub ts_ms: u64,
}

impl SessionBoardMessage {
    pub fn to_json(&self) -> Value {
        json!({
            "seq": self.seq,
            "from_session": self.from_session,
            "to_session": self.to_session,
            "rank": self.rank,
            "tag": self.tag,
            "text": self.text,
            "ts_ms": self.ts_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let seq = v["seq"].as_u64()?;
        let text = v["text"].as_str().unwrap_or("").to_string();
        Some(Self {
            seq,
            from_session: v["from_session"].as_str().unwrap_or("main").to_string(),
            to_session: v["to_session"].as_str().unwrap_or("main").to_string(),
            rank: v["rank"]
                .as_str()
                .or_else(|| v["role"].as_str())
                .map(str::to_string),
            tag: v["tag"].as_str().unwrap_or("update").to_string(),
            text,
            ts_ms: v["ts_ms"].as_u64().unwrap_or(0),
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct SessionBoard {
    pub head: u64,
    pub messages: Vec<SessionBoardMessage>,
}

impl SessionBoard {
    pub fn to_json(&self) -> Value {
        json!({
            "head": self.head,
            "messages": self.messages.iter().map(SessionBoardMessage::to_json).collect::<Vec<_>>(),
        })
    }
}

fn encode_swarm_text(to_session: &str, role: Option<&str>, tag: &str, text: &str) -> String {
    let role_part = role.unwrap_or("worker");
    format!("@{to_session} [{tag}] ({role_part}) {text}")
}

fn decode_swarm_msg(m: &BoardMessage) -> SessionBoardMessage {
    // Expected format: "@<to> [<tag>] (<role>) <body...>"
    let mut to_session = "main".to_string();
    let mut tag = if m.kind == "brief" {
        "brief".to_string()
    } else {
        "update".to_string()
    };
    let mut role: Option<String> = None;
    let mut body = m.text.as_str();

    if let Some(after_at) = body.strip_prefix('@') {
        if let Some((to_tok, rest1)) = after_at.split_once(' ') {
            to_session = to_tok.to_string();
            let rest1 = rest1.trim_start();
            if let Some(after_lbr) = rest1.strip_prefix('[') {
                if let Some((tag_tok, rest2)) = after_lbr.split_once(']') {
                    tag = tag_tok.to_string();
                    let rest2 = rest2.trim_start();
                    if let Some(after_lp) = rest2.strip_prefix('(') {
                        if let Some((role_tok, rest3)) = after_lp.split_once(')') {
                            if !role_tok.is_empty() {
                                role = Some(role_tok.to_string());
                            }
                            body = rest3.trim_start();
                        } else {
                            body = rest2;
                        }
                    } else {
                        body = rest2;
                    }
                } else {
                    body = rest1;
                }
            } else {
                body = rest1;
            }
        }
    }

    SessionBoardMessage {
        seq: m.seq,
        from_session: m.agent.clone(),
        to_session,
        rank: role,
        tag,
        text: body.to_string(),
        ts_ms: m.ts_ms,
    }
}

fn load_legacy_file_unlocked(person_data_dir: &Path) -> SessionBoard {
    let path = board_path(person_data_dir);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return SessionBoard::default();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return SessionBoard::default();
    };
    let messages: Vec<SessionBoardMessage> = v["messages"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(SessionBoardMessage::from_json)
                .collect()
        })
        .unwrap_or_default();
    let max_seq = messages.iter().map(|m| m.seq).max().unwrap_or(0);
    let head = v["head"].as_u64().unwrap_or(max_seq).max(max_seq);
    SessionBoard { head, messages }
}

fn save_legacy_file_unlocked(person_data_dir: &Path, board: &SessionBoard) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(&board.to_json())
        .map_err(|e| format!("serialize session_board: {e}"))?;
    atomic_write_bytes_with_mode(&board_path(person_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("save session_board: {e}"))
}

pub fn load_board(person_data_dir: &Path) -> SessionBoard {
    lock_file!(board_path(person_data_dir));
    let sw_dir = legacy_swarm_dir(person_data_dir);
    let sw_msgs = board::load_board(&sw_dir);
    if !sw_msgs.is_empty() {
        let msgs: Vec<SessionBoardMessage> = sw_msgs.iter().map(decode_swarm_msg).collect();
        let head = msgs.iter().map(|m| m.seq).max().unwrap_or(0);
        return SessionBoard { head, messages: msgs };
    }
    load_legacy_file_unlocked(person_data_dir)
}

pub fn read_board_since(
    person_data_dir: &Path,
    since: u64,
    limit: usize,
) -> (u64, Vec<SessionBoardMessage>) {
    let board = load_board(person_data_dir);
    let cap = limit.clamp(1, 200);
    let mut msgs: Vec<SessionBoardMessage> = board
        .messages
        .into_iter()
        .filter(|m| m.seq > since)
        .collect();
    if msgs.len() > cap {
        let start = msgs.len() - cap;
        msgs = msgs.split_off(start);
    }
    (board.head, msgs)
}

pub fn post_board_message(
    person_data_dir: &Path,
    from_session: &str,
    to_session: &str,
    role_or_rank: Option<&str>,
    tag: &str,
    text: &str,
) -> Result<SessionBoardMessage, String> {
    let clean_text = text.trim();
    if clean_text.is_empty() {
        return Err("session board message text is required".to_string());
    }
    let clean_from = if from_session.trim().is_empty() {
        "main"
    } else {
        from_session.trim()
    };
    let clean_to = if to_session.trim().is_empty() {
        "main"
    } else {
        to_session.trim()
    };
    let clean_role = role_or_rank
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map(|r| truncate(&r.to_ascii_lowercase(), 32));
    let clean_tag = {
        let t = tag.trim().trim_matches(['[', ']']);
        if t.is_empty() {
            "update".to_string()
        } else {
            truncate(t, 32)
        }
    };

    lock_file!(board_path(person_data_dir));
    let sw_dir = legacy_swarm_dir(person_data_dir);
    let io_lock = board::swarm_io_lock(&sw_dir);
    let _io = io_lock.lock().unwrap_or_else(|p| p.into_inner());

    let mut sw_msgs = board::load_board_unlocked(&sw_dir);
    let mut legacy = load_legacy_file_unlocked(person_data_dir);
    let next_seq = sw_msgs
        .iter()
        .map(|m| m.seq)
        .max()
        .unwrap_or(0)
        .max(legacy.head)
        .saturating_add(1);
    let ts = now_millis();

    let kind = if clean_tag == "brief" { "brief" } else { "post" };
    let sw_msg = BoardMessage {
        seq: next_seq,
        ts_ms: ts,
        agent: truncate(clean_from, 64),
        channel: "main".to_string(),
        kind: kind.to_string(),
        text: encode_swarm_text(
            &truncate(clean_to, 64),
            clean_role.as_deref(),
            &clean_tag,
            &truncate(clean_text, 2000),
        ),
        captures: Vec::new(),
    };
    sw_msgs.push(sw_msg);
    if sw_msgs.len() > MAX_BOARD_MESSAGES {
        let drop_n = sw_msgs.len() - MAX_BOARD_MESSAGES;
        sw_msgs.drain(..drop_n);
    }
    board::save_board_unlocked(&sw_dir, &sw_msgs)?;

    let compat_msg = SessionBoardMessage {
        seq: next_seq,
        from_session: truncate(clean_from, 64),
        to_session: truncate(clean_to, 64),
        rank: clean_role,
        tag: clean_tag,
        text: truncate(clean_text, 2000),
        ts_ms: ts,
    };
    legacy.head = next_seq;
    legacy.messages.push(compat_msg.clone());
    if legacy.messages.len() > MAX_BOARD_MESSAGES {
        let drop_n = legacy.messages.len() - MAX_BOARD_MESSAGES;
        legacy.messages.drain(..drop_n);
    }
    save_legacy_file_unlocked(person_data_dir, &legacy)?;
    Ok(compat_msg)
}

pub fn spawn_sub_session(cfg: &Config, args: &Value) -> Result<Value, String> {
    let title = args["title"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Focused Sub-Chat");
    let scope = args["scope"].as_str().map(str::trim).unwrap_or("");
    let task = args["task"].as_str().map(str::trim).unwrap_or("");
    let role = args["role"]
        .as_str()
        .or_else(|| args["rank"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|r| truncate(&r.to_ascii_lowercase(), 32))
        .unwrap_or_else(|| "worker".to_string());

    let threads_path = cfg.data_dir.join("threads.json");
    let mut store = Store::load(&threads_path);
    let (id, session_val) = store.create_sub_session(title, scope, Some(role.as_str()), task);
    if !task.is_empty() {
        let _ = post_board_message(
            &cfg.data_dir,
            "main",
            &id,
            Some(role.as_str()),
            "brief",
            &format!("Assigned sub-chat '{title}': {}", truncate(task, 300)),
        );
    }
    Ok(json!({
        "ok": true,
        "id": id,
        "session": session_val,
    }))
}

pub fn list_sub_sessions(cfg: &Config) -> Value {
    let threads_path = cfg.data_dir.join("threads.json");
    let mut store = Store::load(&threads_path);
    store.ensure_main_session();
    let main_session = store
        .threads
        .iter()
        .find(|t| t.id == "main")
        .map(crate::thread_summary_json)
        .unwrap_or_else(|| json!({ "id": "main", "kind": "main", "title": "Main Teammate" }));
    let sub_sessions: Vec<Value> = store
        .threads
        .iter()
        .filter(|t| t.id != "main")
        .map(crate::thread_summary_json)
        .collect();
    json!({
        "ok": true,
        "main_session": main_session,
        "count": sub_sessions.len(),
        "sub_sessions": sub_sessions,
    })
}

pub fn send_to_sub_session(cfg: &Config, args: &Value) -> Result<Value, String> {
    let target_id = args["session_id"]
        .as_str()
        .or_else(|| args["thread_id"].as_str())
        .or_else(|| args["id"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("send_to_sub_session needs args.session_id")?;
    let message = args["message"]
        .as_str()
        .or_else(|| args["text"].as_str())
        .or_else(|| args["task"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("send_to_sub_session needs args.message")?;
    let from_session = args["from_session"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("main");

    let threads_path = cfg.data_dir.join("threads.json");
    let mut store = Store::load(&threads_path);
    if store.thread_json(target_id).is_none() {
        return Err(format!("sub-session '{target_id}' not found"));
    }
    store.set_thread_status(target_id, "active");
    store.push(target_id, "user", message);
    let session = store
        .threads
        .iter()
        .find(|t| t.id == target_id)
        .map(crate::thread_summary_json)
        .unwrap_or(Value::Null);
    let role = session["rank"].as_str().map(str::to_string);
    let board_msg = post_board_message(
        &cfg.data_dir,
        from_session,
        target_id,
        role.as_deref(),
        "directive",
        message,
    )?;
    Ok(json!({
        "ok": true,
        "session_id": target_id,
        "session": session,
        "board_message": board_msg.to_json(),
    }))
}

pub fn render_main_coordination_prompt(person_data_dir: &Path) -> String {
    let threads_path = person_data_dir.join("threads.json");
    let store = Store::load(&threads_path);
    let subs: Vec<String> = store
        .threads
        .iter()
        .filter(|t| t.id != "main")
        .rev()
        .take(10)
        .map(|t| {
            let role = t.rank.as_deref().unwrap_or("worker");
            let sum = if t.summary.trim().is_empty() {
                format!("{} msgs", t.messages.len())
            } else {
                truncate(&t.summary, 140)
            };
            let scope = if t.scope.trim().is_empty() {
                String::new()
            } else {
                format!(" scope={}", truncate(&t.scope, 60))
            };
            format!(
                "         - {} [{} | {}]{}: {} ({})",
                t.id, t.status, role, scope, t.title, sum
            )
        })
        .collect();
    let (_, recent_board) = read_board_since(person_data_dir, 0, 8);
    let board_lines: Vec<String> = recent_board
        .iter()
        .map(|m| {
            format!(
                "         - #{} [{}] {} -> {}: {}",
                m.seq,
                m.tag,
                m.from_session,
                m.to_session,
                truncate(&m.text, 160)
            )
        })
        .collect();

    // New parallel work goes to delegate and swarm; this block is only for sub-chats that already exist.
    if subs.is_empty() && board_lines.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "\n\n         MAIN SESSION COORDINATION (you are the persistent `main` teammate session). Reach a sub-chat with send_to_sub_session {\"session_id\": \"...\", \"message\": \"...\"}; read_session_board shows their reports.",
    );
    if !subs.is_empty() {
        out.push_str("\n         Active/recent sub-chats:\n");
        out.push_str(&subs.join("\n"));
    }
    if !board_lines.is_empty() {
        out.push_str("\n         Recent internal session board updates:\n");
        out.push_str(&board_lines.join("\n"));
    }
    out
}

pub fn render_sub_chat_prompt(
    session_id: &str,
    parent_id: &str,
    scope: &str,
    role: Option<&str>,
) -> String {
    let r = role.unwrap_or("worker");
    let scope_note = if scope.trim().is_empty() {
        String::new()
    } else {
        format!(" Focus scope: {}.", scope.trim())
    };
    format!(
        "\n\n         MANAGED SUB-CHAT IDENTITY:\n         You are a managed sub-chat (`{session_id}`) under the main agent session (`{parent_id}`, role: `{r}`).{scope_note} You keep full access to all tools and shared memory. Report `[done]`, `[verified]`, or `[blocked]` back to `main` via `post_session_board` {{\"to_session\": \"main\", \"tag\": \"done\", \"text\": \"...\"}}."
    )
}
