//! Deterministic 3-minute Stall Monitor & Built-in Cold Verifier.
//!
//! Zero LLM calls: inspects `board.jsonl` + `members.json` deterministically.
//! - Never alerts while any worker is `working` or after coordinator posts `[done]`.
//! - Re-pings unanswered `@mentions` once directly; escalates to `@coordinator [stall] #seq` on repeat.
//! - Escalates unaddressed results / coordinator unread posts to `@coordinator [stall] #seq`.
//! - Auto-sleeps (goes dormant on Condvar) after 5 idle ticks with no change.

use crate::records::now_millis;
use crate::swarm::board::BoardMessage;
use crate::swarm::channels::{extract_status_markers, message_wakes_member};
use crate::swarm::scheduler::SwarmHandle;
use crate::swarm::workspace;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::time::Duration;

pub const DEFAULT_MONITOR_INTERVAL: Duration = Duration::from_secs(180);
pub const IDLE_TICKS_BEFORE_DORMANT: u32 = 5;
pub const MAX_REPEATED_ALERTS: u32 = 3;
pub const TICKS_BETWEEN_REPEAT_ALERTS: u64 = 3;

#[derive(Clone, Debug, Default)]
pub struct MonitorState {
    pub tick_count: u64,
    pub idle_ticks: u32,
    pub dormant: bool,
    pub last_head_seq: u64,
    pub last_fingerprint: String,
    /// `(worker_name, mention_seq)` pairs that have already been re-pinged once.
    pub repinged_mentions: HashSet<(String, u64)>,
    pub last_alert_key: Option<String>,
    pub last_alert_tick: u64,
    pub alert_repeat_count: u32,
    pub thread_running: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MonitorAction {
    None,
    WentDormant { reason: String },
    Posted { seq: u64, text: String },
}

fn is_meta_role(name: &str, role: &str) -> bool {
    role == "monitor"
        || role == "narrator"
        || name == "monitor"
        || name.starts_with("monitor-")
        || name == "narrator"
        || name.starts_with("narrator-")
}

/// Evaluate one deterministic monitor tick on `handle`.
/// Guaranteed zero LLM calls.
pub fn evaluate_tick(handle: &Arc<SwarmHandle>) -> MonitorAction {
    let post_to_send: Option<(String, String)> = {
        let mut st = handle.lock_state();
        if st.shutdown || st.meta.status == "killed" {
            st.monitor.dormant = true;
            return MonitorAction::WentDormant {
                reason: "swarm killed".to_string(),
            };
        }

        st.monitor.tick_count += 1;
        let tick = st.monitor.tick_count;

        // 1. Check if coordinator posted [done] (ignoring briefs and code spans).
        let coordinator_done = st.board.iter().any(|m| {
            m.agent == "coordinator" && extract_status_markers(&m.kind, &m.text).is_done
        });
        if coordinator_done || st.meta.status == "done" {
            st.monitor.dormant = true;
            return MonitorAction::WentDormant {
                reason: "coordinator posted [done]".to_string(),
            };
        }

        // 2. Check live non-meta workers.
        let live_workers: Vec<(String, crate::swarm::board::SwarmMember)> = st
            .members
            .iter()
            .filter(|(name, m)| m.state != "killed" && !is_meta_role(name, &m.role))
            .map(|(n, m)| (n.clone(), m.clone()))
            .collect();
        if live_workers.is_empty() {
            st.monitor.dormant = true;
            return MonitorAction::WentDormant {
                reason: "no live workers remaining".to_string(),
            };
        }

        // 3. If any worker is currently `working`, it is NOT a stall.
        if live_workers.iter().any(|(_, m)| m.state == "working") {
            st.monitor.idle_ticks = 0;
            st.monitor.last_head_seq = st.meta.head_seq;
            st.monitor.last_fingerprint = fingerprint(&st.members);
            st.monitor.last_alert_key = None;
            st.monitor.alert_repeat_count = 0;
            return MonitorAction::None;
        }

        // 4. All live workers are `waiting` or `stopped`. Check idle progression.
        let fp = fingerprint(&st.members);
        if st.meta.head_seq == st.monitor.last_head_seq && fp == st.monitor.last_fingerprint {
            st.monitor.idle_ticks = st.monitor.idle_ticks.saturating_add(1);
        } else {
            st.monitor.idle_ticks = 0;
            st.monitor.last_head_seq = st.meta.head_seq;
            st.monitor.last_fingerprint = fp;
        }

        if st.monitor.idle_ticks >= IDLE_TICKS_BEFORE_DORMANT {
            st.monitor.dormant = true;
            return MonitorAction::WentDormant {
                reason: format!("{} idle ticks with no board or state movement", st.monitor.idle_ticks),
            };
        }

        // 5. Inspect unanswered @mentions first (waiting/stopped worker named after its last_post_seq).
        let mut candidate_alert: Option<(String, String)> = None;
        for (w_name, w_mem) in &live_workers {
            let latest_mention_seq = st
                .board
                .iter()
                .filter(|m| {
                    m.seq > w_mem.last_post_seq
                        && m.agent != *w_name
                        && m.agent != "monitor"
                        && message_wakes_member(
                            &m.agent,
                            &m.channel,
                            &m.text,
                            w_name,
                            &w_mem.role,
                            &w_mem.channels,
                            "mentions",
                            &st.channels,
                        )
                })
                .map(|m| m.seq)
                .max();

            if let Some(m_seq) = latest_mention_seq {
                let reping_key = (w_name.clone(), m_seq);
                if !st.monitor.repinged_mentions.contains(&reping_key) {
                    st.monitor.repinged_mentions.insert(reping_key);
                    let alert_key = format!("reping:{w_name}:{m_seq}");
                    let msg = format!("@{w_name} [stall] #{m_seq} is for you.");
                    candidate_alert = Some((alert_key, msg));
                } else {
                    let alert_key = format!("escalate:{w_name}:{m_seq}");
                    let msg = format!(
                        "@coordinator [stall] #{m_seq} for @{w_name} remains unanswered after re-ping (switch model or reassign)."
                    );
                    // Avoid pinging the worker again during escalation: write worker name without @
                    let clean_msg = format!(
                        "@coordinator [stall] #{m_seq} for {w_name} remains unanswered after re-ping (switch model or reassign)."
                    );
                    let _ = msg;
                    candidate_alert = Some((alert_key, clean_msg));
                }
                break;
            }
        }

        // 6. Check unaddressed worker posts / posts after coordinator's last_read_seq.
        if candidate_alert.is_none() {
            let coord_read = st
                .members
                .get("coordinator")
                .map(|m| m.last_read_seq)
                .unwrap_or(0);
            let unread_unaddressed: Vec<&BoardMessage> = st
                .board
                .iter()
                .filter(|m| {
                    m.seq > coord_read
                        && m.kind == "post"
                        && m.agent != "coordinator"
                        && !is_meta_role(&m.agent, "")
                        && !message_wakes_member(
                            &m.agent,
                            &m.channel,
                            &m.text,
                            "coordinator",
                            "coordinator",
                            &[],
                            "mentions",
                            &st.channels,
                        )
                })
                .collect();

            if !unread_unaddressed.is_empty() {
                let seqs: Vec<String> = unread_unaddressed
                    .iter()
                    .map(|m| format!("#{}", m.seq))
                    .collect();
                let last_seq = unread_unaddressed.last().map(|m| m.seq).unwrap_or(0);
                let alert_key = format!("unaddressed:{last_seq}");
                let msg = format!(
                    "@coordinator [stall] {} went unaddressed while all workers are waiting.",
                    seqs.join(", ")
                );
                candidate_alert = Some((alert_key, msg));
            }
        }

        // 7. Everyone waiting with no active work handed out (and board has activity).
        if candidate_alert.is_none() && st.meta.head_seq > 0 {
            let head = st.meta.head_seq;
            let alert_key = format!("all-waiting:{head}");
            let names: Vec<String> = live_workers.iter().map(|(n, _)| n.clone()).collect();
            let msg = format!(
                "@coordinator [stall] all workers waiting ({}) at #{head}.",
                names.join(", ")
            );
            candidate_alert = Some((alert_key, msg));
        }

        if let Some((key, text)) = candidate_alert {
            let same_stall = st.monitor.last_alert_key.as_deref() == Some(key.as_str());
            if same_stall {
                if st.monitor.alert_repeat_count >= MAX_REPEATED_ALERTS {
                    return MonitorAction::None;
                }
                if tick.saturating_sub(st.monitor.last_alert_tick) < TICKS_BETWEEN_REPEAT_ALERTS {
                    return MonitorAction::None;
                }
                st.monitor.alert_repeat_count += 1;
            } else {
                st.monitor.last_alert_key = Some(key);
                st.monitor.alert_repeat_count = 1;
            }
            st.monitor.last_alert_tick = tick;
            Some(("main".to_string(), text))
        } else {
            None
        }
    };

    if let Some((channel, text)) = post_to_send {
        if let Ok(msg) = handle.post_message("monitor", Some(&channel), "control", &text) {
            return MonitorAction::Posted {
                seq: msg.seq,
                text: msg.text,
            };
        }
    }
    MonitorAction::None
}

fn fingerprint(members: &std::collections::BTreeMap<String, crate::swarm::board::SwarmMember>) -> String {
    members
        .iter()
        .map(|(k, m)| format!("{k}:{}:{}:{}", m.state, m.last_post_seq, m.wait_since))
        .collect::<Vec<_>>()
        .join("|")
}

/// Spawn the background deterministic stall monitor OS thread for `handle`.
pub fn start_monitor_thread(handle: &Arc<SwarmHandle>, interval: Duration) {
    {
        let mut st = handle.lock_state();
        if st.monitor.thread_running {
            return;
        }
        st.monitor.thread_running = true;
    }

    let h = Arc::clone(handle);
    let _ = std::thread::Builder::new()
        .name(format!("swarm-monitor-{}", h.swarm_id))
        .spawn(move || loop {
            {
                let (dormant, shutdown, head) = {
                    let st = h.lock_state();
                    (st.monitor.dormant, st.shutdown || st.meta.status == "killed", st.meta.head_seq)
                };
                if shutdown {
                    let mut st = h.lock_state();
                    st.monitor.thread_running = false;
                    break;
                }
                if dormant {
                    // Park on Condvar at zero CPU until a new board message arrives or shutdown.
                    h.wait_until_head_advances_or_shutdown(head);
                    let mut st = h.lock_state();
                    if st.shutdown || st.meta.status == "killed" {
                        st.monitor.thread_running = false;
                        break;
                    }
                    st.monitor.dormant = false;
                    st.monitor.idle_ticks = 0;
                    continue;
                }
            }

            if h.wait_interval_or_shutdown(interval) {
                let mut st = h.lock_state();
                st.monitor.thread_running = false;
                break;
            }

            let _ = evaluate_tick(&h);
        });
}

/// Built-in Cold Verifier: deterministically inspects cross-worktree collisions,
/// optional `git merge-tree` dry run, and `[file:L##]` citations in recent board posts,
/// returning a structured verification report without touching author files.
pub fn run_cold_verifier_check(handle: &Arc<SwarmHandle>, base_workspace: &std::path::Path) -> Value {
    let (swarm_dir, members, board) = {
        let st = handle.lock_state();
        (handle.swarm_dir.clone(), st.members.clone(), st.board.clone())
    };

    let collisions = workspace::check_cross_worktree_collisions(&swarm_dir, &members);
    let collision_json: Vec<Value> = collisions
        .iter()
        .map(|c| json!({ "file": c.file, "workers": c.workers }))
        .collect();

    let mut cited_total = 0usize;
    let mut cited_verified = 0usize;
    let mut cited_broken = 0usize;
    let mut seen_files: BTreeSet<String> = BTreeSet::new();
    for m in &board {
        if m.kind == "brief" {
            continue;
        }
        let ws = members
            .get(&m.agent)
            .map(|mem| std::path::PathBuf::from(&mem.workspace_path))
            .filter(|p| p.exists())
            .unwrap_or_else(|| base_workspace.to_path_buf());
        let rep = crate::verify_text_citations(&ws, &m.text);
        cited_total += rep.total;
        cited_verified += rep.verified;
        cited_broken += rep.broken + rep.stale;
        for c in rep.citations {
            seen_files.insert(c.path);
        }
    }

    let ok = collisions.is_empty() && cited_broken == 0;
    json!({
        "ok": ok,
        "ts_ms": now_millis(),
        "collisions": collision_json,
        "citations": {
            "total": cited_total,
            "verified": cited_verified,
            "broken_or_stale": cited_broken,
            "files": seen_files.into_iter().collect::<Vec<_>>(),
        }
    })
}
