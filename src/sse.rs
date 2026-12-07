//! True Server-Sent Events (SSE) live run event bus and active run cancellation.
//!
//! Each in-flight agent run publishes structured events (`run_started`,
//! `step_start`, `token_delta`, `step_done`, `file_written`, `approval_parked`,
//! `run_cancelling`, `run_finished`) onto a bounded ring buffer guarded by a
//! Condvar. Multiple concurrent `GET /api/runs/stream` clients receive events
//! in real time with periodic heartbeats and zero thread leaks on disconnect.

use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

pub trait SseSocket: Write {
    fn prepare_sse(&self);
}

impl SseSocket for std::net::TcpStream {
    fn prepare_sse(&self) {
        let _ = self.set_nodelay(true);
        let _ = self.set_write_timeout(Some(Duration::from_secs(10)));
        let _ = self.set_read_timeout(Some(Duration::from_secs(10)));
    }
}

// Room for a few seconds of a busy company, so a window that reconnects still finds what it missed.
const MAX_BUFFERED_EVENTS: usize = 8192;

#[derive(Clone, Debug)]
pub struct RunEvent {
    pub seq: u64,
    pub event: String,
    pub person_id: String,
    pub run_id: String,
    pub thread_id: String,
    pub data: Value,
}

struct BusInner {
    next_seq: u64,
    events: VecDeque<RunEvent>,
    /// One wake-up per person: an event wakes only that person's open windows, not every window on the box.
    waiters: HashMap<String, Arc<Condvar>>,
}

#[derive(Clone)]
pub struct RunEventBus {
    inner: Arc<(Mutex<BusInner>, Condvar)>,
}

impl Default for RunEventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl RunEventBus {
    pub fn new() -> Self {
        Self {
            inner: Arc::new((
                Mutex::new(BusInner {
                    next_seq: 1,
                    events: VecDeque::with_capacity(MAX_BUFFERED_EVENTS),
                    waiters: HashMap::new(),
                }),
                Condvar::new(),
            )),
        }
    }

    pub fn publish(
        &self,
        event: &str,
        person_id: &str,
        run_id: &str,
        thread_id: &str,
        mut data: Value,
    ) -> u64 {
        let (lock, cvar) = &*self.inner;
        let mut guard = lock.lock().unwrap_or_else(|p| p.into_inner());
        let seq = guard.next_seq;
        guard.next_seq += 1;
        if !data.is_object() {
            data = json!({ "payload": data });
        }
        if let Some(obj) = data.as_object_mut() {
            obj.entry("seq".to_string()).or_insert_with(|| json!(seq));
            obj.entry("event".to_string()).or_insert_with(|| json!(event));
            obj.entry("run_id".to_string()).or_insert_with(|| json!(run_id));
            obj.entry("thread_id".to_string())
                .or_insert_with(|| json!(thread_id));
        }
        if guard.events.len() >= MAX_BUFFERED_EVENTS {
            guard.events.pop_front();
        }
        if let Some(cv) = guard.waiters.get(person_id) {
            cv.notify_all();
        }
        guard.events.push_back(RunEvent {
            seq,
            event: event.to_string(),
            person_id: person_id.to_string(),
            run_id: run_id.to_string(),
            thread_id: thread_id.to_string(),
            data,
        });
        cvar.notify_all();
        seq
    }

    pub fn publish_token_delta(
        &self,
        person_id: &str,
        run_id: &str,
        thread_id: &str,
        delta: &str,
        step_index: usize,
    ) -> u64 {
        self.publish(
            "token_delta",
            person_id,
            run_id,
            thread_id,
            json!({
                "delta": delta,
                "step_index": step_index,
                "ts_ms": crate::records::now_millis(),
            }),
        )
    }

    /// What a reasoning model is thinking, as it thinks, so a slow first step is never silent.
    pub fn publish_reasoning_delta(&self, person_id: &str, run_id: &str, thread_id: &str, delta: &str, step_index: usize) -> u64 {
        self.publish("reasoning_delta", person_id, run_id, thread_id, json!({ "delta": delta, "step_index": step_index }))
    }

    pub fn head_seq(&self) -> u64 {
        let (lock, _) = &*self.inner;
        let guard = lock.lock().unwrap_or_else(|p| p.into_inner());
        guard.next_seq.saturating_sub(1)
    }

    pub fn wake_all(&self) {
        let (lock, cvar) = &*self.inner;
        let guard = lock.lock().unwrap_or_else(|p| p.into_inner());
        cvar.notify_all();
        guard.waiters.values().for_each(|cv| cv.notify_all());
    }

    /// Wait up to `timeout` for events of `person_id` after `after_seq`. Returns them and the
    /// position everything up to which has been looked at, so the next call skips other people's events.
    pub fn wait_for(&self, person_id: &str, after_seq: u64, timeout: Duration) -> (Vec<RunEvent>, u64) {
        let (lock, _) = &*self.inner;
        let mut guard = lock.lock().unwrap_or_else(|p| p.into_inner());
        let cv = guard.waiters.entry(person_id.to_string()).or_insert_with(|| Arc::new(Condvar::new())).clone();
        let look = |g: &BusInner| {
            // The newest events are at the back: walk back only as far as this window has not seen.
            let mut mine: Vec<RunEvent> =
                g.events.iter().rev().take_while(|e| e.seq > after_seq).filter(|e| e.person_id == person_id).cloned().collect();
            mine.reverse();
            (mine, g.next_seq.saturating_sub(1).max(after_seq))
        };
        let seen = look(&guard);
        if !seen.0.is_empty() {
            return seen;
        }
        guard = cv.wait_timeout(guard, timeout).unwrap_or_else(|p| p.into_inner()).0;
        look(&guard)
    }

    pub fn wait_since(&self, after_seq: u64, timeout: Duration) -> Vec<RunEvent> {
        let (lock, cvar) = &*self.inner;
        let mut guard = lock.lock().unwrap_or_else(|p| p.into_inner());
        let collect = |g: &BusInner| -> Vec<RunEvent> {
            g.events
                .iter()
                .filter(|e| e.seq > after_seq)
                .cloned()
                .collect()
        };
        let immediate = collect(&guard);
        if !immediate.is_empty() {
            return immediate;
        }
        let (next_guard, _) = cvar
            .wait_timeout(guard, timeout)
            .unwrap_or_else(|p| p.into_inner());
        guard = next_guard;
        collect(&guard)
    }

    /// Return all buffered events strictly after `after_seq` without waiting.
    pub fn events_since(&self, after_seq: u64) -> Vec<RunEvent> {
        let (lock, _) = &*self.inner;
        let guard = lock.lock().unwrap_or_else(|p| p.into_inner());
        guard
            .events
            .iter()
            .filter(|e| e.seq > after_seq)
            .cloned()
            .collect()
    }
}

/// Serve a long-lived `text/event-stream` response until the client disconnects
/// (or after the initial status frame when `once` is true).
///
/// Captures `bus.head_seq()` BEFORE sending HTTP response headers so a client
/// that begins work as soon as headers arrive can never outrun cursor setup.
pub fn stream_sse<S: SseSocket>(
    stream: &mut S,
    bus: &RunEventBus,
    person_id: &str,
    thread_filter: Option<&str>,
    initial_status: &Value,
    once: bool,
) -> std::io::Result<()> {
    let cursor = bus.head_seq();
    stream_sse_from(
        stream,
        bus,
        person_id,
        thread_filter,
        initial_status,
        cursor,
        once,
    )
}

/// Serve a long-lived `text/event-stream` response starting from an explicit
/// event-bus cursor (`initial_cursor`).
///
/// Callers should capture `initial_cursor` (either from `Last-Event-ID`/`since`
/// or from `bus.head_seq()`) BEFORE snapshotting run state and BEFORE writing
/// any bytes to `stream`. Headers and the initial `event: status` frame are
/// flushed atomically in a single write so subscribers are guaranteed zero gap
/// between handshake and live delivery.
pub fn stream_sse_from<S: SseSocket>(
    stream: &mut S,
    bus: &RunEventBus,
    person_id: &str,
    thread_filter: Option<&str>,
    initial_status: &Value,
    initial_cursor: u64,
    once: bool,
) -> std::io::Result<()> {
    stream.prepare_sse();

    let mut cursor = initial_cursor;
    let status_id = bus.head_seq().max(cursor);
    let initial_response = format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: text/event-stream; charset=utf-8\r\n\
         Cache-Control: no-cache, no-transform\r\n\
         Connection: keep-alive\r\n\
         X-Accel-Buffering: no\r\n\
         X-Content-Type-Options: nosniff\r\n\
         X-Frame-Options: DENY\r\n\
         Referrer-Policy: no-referrer\r\n\r\n\
         id: {status_id}\n\
         event: status\n\
         data: {initial_status}\n\n"
    );
    stream.write_all(initial_response.as_bytes())?;
    stream.flush()?;

    if once {
        let replay = bus.events_since(cursor);
        for ev in replay {
            if ev.person_id != person_id {
                continue;
            }
            if let Some(tf) = thread_filter {
                if !tf.is_empty() && ev.thread_id != tf {
                    continue;
                }
            }
            let frame = format!("id: {}\nevent: {}\ndata: {}\n\n", ev.seq, ev.event, ev.data);
            if stream.write_all(frame.as_bytes()).is_err() || stream.flush().is_err() {
                return Ok(());
            }
        }
        return Ok(());
    }

    let mut last_write = std::time::Instant::now();
    loop {
        if crate::server::shutdown_requested() {
            return Ok(());
        }
        let (batch, seen_to) = bus.wait_for(person_id, cursor, Duration::from_secs(5));
        if crate::server::shutdown_requested() {
            return Ok(());
        }
        cursor = seen_to;
        let mut out = String::new();
        for ev in batch {
            if let Some(tf) = thread_filter {
                if !tf.is_empty() && ev.thread_id != tf {
                    continue;
                }
            }
            out.push_str(&format!(
                "id: {}\nevent: {}\ndata: {}\n\n",
                ev.seq, ev.event, ev.data
            ));
        }
        // A stream quiet for this person still gets a heartbeat while others
        // are busy: proxies cut idle streams, and dead peers are noticed.
        if out.is_empty() {
            if last_write.elapsed() < Duration::from_secs(5) {
                continue;
            }
            out.push_str(": heartbeat\n\n");
        }
        if stream.write_all(out.as_bytes()).is_err() || stream.flush().is_err() {
            return Ok(());
        }
        last_write = std::time::Instant::now();
    }
}

#[cfg(test)]
mod person_wake_tests {
    use super::*;

    #[test]
    fn an_event_wakes_only_its_person_and_others_are_skipped() {
        let bus = RunEventBus::new();
        let b2 = bus.clone();
        let waiter = std::thread::spawn(move || b2.wait_for("ann", 0, Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(100));
        bus.publish("a", "bob", "r", "t", json!({}));
        bus.publish("b", "bob", "r", "t", json!({}));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!waiter.is_finished(), "bob's events must not wake ann");
        let seq = bus.publish("c", "ann", "r", "t", json!({}));
        let (got, seen_to) = waiter.join().unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].event, "c");
        assert_eq!(seen_to, seq);
        // Next look starts after everything already seen, so nothing comes back twice.
        assert!(bus.wait_for("ann", seen_to, Duration::from_millis(10)).0.is_empty());
        // A window that missed events replays only its own.
        assert_eq!(bus.wait_for("bob", 0, Duration::ZERO).0.len(), 2);
    }
}
