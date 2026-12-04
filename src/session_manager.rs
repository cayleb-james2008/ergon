//! Managed Sub-Chats & Internal Swarm/Fleet Board (`<person_data_dir>/session_board.json`).
//!
//! Coordinates the employee's persistent `main` teammate session with spawned
//! `sub_chat` sessions while keeping full tool & memory access across every chat.

use crate::records::now_millis;
use crate::tools::{atomic_write_bytes_with_mode, truncate};
use crate::{Config, Store};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MAX_BOARD_MESSAGES: usize = 300;
static BOARD_LOCK: Mutex<()> = Mutex::new(());

pub fn board_path(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("session_board.json")
}

pub fn valid_rank(rank: &str) -> bool {
    matches!(
        rank.trim().to_ascii_lowercase().as_str(),
        "commander" | "knight" | "scout" | "sentinel" | "tactician"
    )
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
            rank: v["rank"].as_str().map(str::to_string),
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

fn load_board_unlocked(person_data_dir: &Path) -> SessionBoard {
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

fn save_board_unlocked(person_data_dir: &Path, board: &SessionBoard) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(&board.to_json())
        .map_err(|e| format!("serialize session_board: {e}"))?;
    atomic_write_bytes_with_mode(&board_path(person_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("save session_board: {e}"))
}

pub fn load_board(person_data_dir: &Path) -> SessionBoard {
    let _g = BOARD_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    load_board_unlocked(person_data_dir)
}

pub fn read_board_since(
    person_data_dir: &Path,
    since: u64,
    limit: usize,
) -> (u64, Vec<SessionBoardMessage>) {
    let _g = BOARD_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let board = load_board_unlocked(person_data_dir);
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
    rank: Option<&str>,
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
    let clean_rank = rank
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map(|r| {
            let low = r.to_ascii_lowercase();
            if valid_rank(&low) {
                low
            } else {
                "knight".to_string()
            }
        });
    let clean_tag = {
        let t = tag.trim().trim_matches(['[', ']']);
        if t.is_empty() {
            "update".to_string()
        } else {
            truncate(t, 32)
        }
    };

    let _g = BOARD_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut board = load_board_unlocked(person_data_dir);
    board.head += 1;
    let msg = SessionBoardMessage {
        seq: board.head,
        from_session: truncate(clean_from, 64),
        to_session: truncate(clean_to, 64),
        rank: clean_rank,
        tag: clean_tag,
        text: truncate(clean_text, 2000),
        ts_ms: now_millis(),
    };
    board.messages.push(msg.clone());
    if board.messages.len() > MAX_BOARD_MESSAGES {
        let drop_n = board.messages.len() - MAX_BOARD_MESSAGES;
        board.messages.drain(..drop_n);
    }
    save_board_unlocked(person_data_dir, &board)?;
    Ok(msg)
}

pub fn spawn_sub_session(cfg: &Config, args: &Value) -> Result<Value, String> {
    let title = args["title"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Focused Sub-Chat");
    let scope = args["scope"].as_str().map(str::trim).unwrap_or("");
    let task = args["task"].as_str().map(str::trim).unwrap_or("");
    let rank = args["rank"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|r| {
            let low = r.to_ascii_lowercase();
            if valid_rank(&low) {
                low
            } else {
                "knight".to_string()
            }
        })
        .or_else(|| Some("knight".to_string()));

    let threads_path = cfg.data_dir.join("threads.json");
    let mut store = Store::load(&threads_path);
    let (id, session_val) = store.create_sub_session(title, scope, rank.as_deref(), task);
    if !task.is_empty() {
        let _ = post_board_message(
            &cfg.data_dir,
            "main",
            &id,
            rank.as_deref(),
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
    let rank = session["rank"].as_str().map(str::to_string);
    let board_msg = post_board_message(
        &cfg.data_dir,
        from_session,
        target_id,
        rank.as_deref(),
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
            let rk = t.rank.as_deref().unwrap_or("knight");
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
                t.id, t.status, rk, scope, t.title, sum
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

    let mut out = String::from(
        "\n\n         MAIN SESSION COORDINATION (you are the persistent `main` teammate session):",
    );
    if subs.is_empty() {
        out.push_str("\n         - Active sub-chats: (none yet — use spawn_sub_session when parallel focused work helps)");
    } else {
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
    rank: Option<&str>,
) -> String {
    let rk = rank.unwrap_or("knight");
    let scope_note = if scope.trim().is_empty() {
        String::new()
    } else {
        format!(" Focus scope: {}.", scope.trim())
    };
    format!(
        "\n\n         MANAGED SUB-CHAT IDENTITY:\n         You are a managed sub-chat (`{session_id}`) under the main agent session (`{parent_id}`, rank: `{rk}`).{scope_note} You keep full access to all tools and shared memory. Report `[done]`, `[verified]`, or `[blocked]` back to `main` via `post_session_board`."
    )
}
