//! One shared line for model calls. Hundreds of agents share a few AI keys, so every call takes a
//! place in a first-come line per key. The line lets `limit` calls run at once; a "slow down"
//! answer from the AI service cuts the limit and pauses everyone on that key together, and
//! calm answers win the limit back one step at a time. Nobody hammers a service that said stop.

use std::collections::{hash_map::DefaultHasher, HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// Longest a call waits in line before it gives up with a plain "busy" answer.
pub const MAX_WAIT: Duration = Duration::from_secs(600);

struct Lane {
    running: usize,
    limit: f64,
    cool_until: Option<Instant>,
    backoff_secs: u64,
    calm: u32,
    queue: VecDeque<(u64, String)>,
    held: HashMap<String, usize>,
    slowed: u64,
    /// A personal key that said its plan is used up is left alone until then.
    out_until: Option<Instant>,
    /// The company's endpoint (base url, model id, key) this personal key hands over to.
    fallback: Option<(String, String, Option<String>)>,
}

struct Gate {
    lanes: HashMap<String, Lane>,
    next_ticket: u64,
}

static GATE: Mutex<Option<Gate>> = Mutex::new(None);
static CV: Condvar = Condvar::new();

fn max_limit() -> f64 {
    std::env::var("ERGON_MODEL_CONCURRENCY")
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .map(|n| n.clamp(1.0, 512.0))
        .unwrap_or(96.0)
}

/// Lane name for a model endpoint + key; the key itself is never kept.
pub fn lane_key(base_url: &str, api_key: Option<&str>) -> String {
    let mut h = DefaultHasher::new();
    (base_url, api_key).hash(&mut h);
    format!("{:016x}", h.finish())
}

fn with<R>(f: impl FnOnce(&mut Gate) -> R) -> R {
    let mut g = GATE.lock().unwrap_or_else(|p| p.into_inner());
    f(g.get_or_insert_with(|| Gate { lanes: HashMap::new(), next_ticket: 0 }))
}

fn lane<'a>(g: &'a mut Gate, key: &str) -> &'a mut Lane {
    g.lanes.entry(key.to_string()).or_insert_with(|| Lane {
        running: 0,
        limit: max_limit(),
        cool_until: None,
        backoff_secs: 0,
        calm: 0,
        queue: VecDeque::new(),
        held: HashMap::new(),
        slowed: 0,
        out_until: None,
        fallback: None,
    })
}

pub struct Permit(String, String);

impl Drop for Permit {
    fn drop(&mut self) {
        with(|g| {
            let l = lane(g, &self.0);
            l.running -= 1;
            if let Some(n) = l.held.get_mut(&self.1) {
                *n -= 1;
                if *n == 0 {
                    l.held.remove(&self.1);
                }
            }
        });
        CV.notify_all();
    }
}

/// Whose turn it is: the waiting call of whoever holds the fewest places now, oldest first,
/// so one person's fifty helpers cannot push a colleague to the back.
fn next_in_line(l: &Lane) -> Option<u64> {
    l.queue.iter().min_by_key(|(t, who)| (l.held.get(who).copied().unwrap_or(0), *t)).map(|(t, _)| *t)
}

/// Take a place in line for `who`. `waiting(ahead)` is called once if the call has to wait.
/// Gives up with a plain-English error after ten minutes.
pub fn enter(key: &str, who: &str, mut waiting: impl FnMut(usize)) -> Result<Permit, String> {
    let ticket = with(|g| {
        let t = g.next_ticket;
        g.next_ticket += 1;
        lane(g, key).queue.push_back((t, who.to_string()));
        t
    });
    let start = Instant::now();
    let mut told = false;
    let mut g = GATE.lock().unwrap_or_else(|p| p.into_inner());
    loop {
        let gate = g.as_mut().expect("gate set by with()");
        let l = lane(gate, key);
        let cooled = l.cool_until.is_none_or(|t| Instant::now() >= t);
        if next_in_line(l) == Some(ticket) && cooled && (l.running as f64) < l.limit.floor().max(1.0) {
            l.queue.retain(|(t, _)| *t != ticket);
            l.running += 1;
            *l.held.entry(who.to_string()).or_insert(0) += 1;
            drop(g);
            CV.notify_all(); // the next in line may fit too
            return Ok(Permit(key.to_string(), who.to_string()));
        }
        if crate::llm::stopped() {
            l.queue.retain(|(t, _)| *t != ticket);
            drop(g);
            CV.notify_all();
            return Err(crate::llm::CANCELLED.into());
        }
        if start.elapsed() > MAX_WAIT {
            l.queue.retain(|(t, _)| *t != ticket);
            drop(g);
            CV.notify_all();
            return Err("model endpoint returned HTTP 429: too many people are using the AI right now".into());
        }
        if !told {
            told = true;
            let ahead = l.queue.iter().position(|(t, _)| *t == ticket).unwrap_or(0) + l.running;
            drop(g);
            waiting(ahead);
            g = GATE.lock().unwrap_or_else(|p| p.into_inner());
            continue;
        }
        g = CV.wait_timeout(g, Duration::from_millis(500)).unwrap_or_else(|p| p.into_inner()).0;
    }
}

/// The AI service said slow down: cut the limit by 30% and pause the whole lane.
/// Returns how long the caller should wait before trying again.
pub fn slow_down(key: &str, retry_after: Option<Duration>) -> Duration {
    with(|g| {
        let l = lane(g, key);
        let now = Instant::now();
        // A burst of refusals is one signal: only the first one in a pause cuts the limit.
        if l.cool_until.is_none_or(|t| t <= now) {
            // Cut from what is really running, so a wide-open line narrows on the first refusals, not the tenth.
            let base = if l.running > 0 { l.limit.min(l.running as f64) } else { l.limit };
            l.limit = (base * 0.7).max(1.0);
            l.slowed += 1;
            l.backoff_secs = if l.backoff_secs == 0 { 3 } else { (l.backoff_secs * 2).min(60) };
        }
        l.calm = 0;
        // At least a moment, so a service that says "0" is not hammered.
        let wait = retry_after.unwrap_or(Duration::from_secs(l.backoff_secs)).clamp(Duration::from_millis(200), Duration::from_secs(60));
        let until = now + wait;
        if l.cool_until.is_none_or(|t| t < until) {
            l.cool_until = Some(until);
        }
        wait
    })
}

/// A call went through: after as many calm ones as the limit, it grows back by one.
pub fn calm(key: &str) {
    with(|g| {
        let l = lane(g, key);
        l.backoff_secs = 0;
        l.calm += 1;
        if l.calm as f64 >= l.limit && l.limit < max_limit() {
            l.limit += 1.0;
            l.calm = 0;
        }
    });
    CV.notify_all();
}

/// How long a key that is out of quota is left alone before it is tried again.
const OUT_OF_QUOTA_PAUSE: Duration = Duration::from_secs(600);

pub fn mark_out_of_quota(key: &str) {
    with(|g| lane(g, key).out_until = Some(Instant::now() + OUT_OF_QUOTA_PAUSE));
}

pub fn out_of_quota(key: &str) -> bool {
    with(|g| lane(g, key).out_until.is_some_and(|t| Instant::now() < t))
}

/// A personal key's work moves to the company's key when its plan runs out, if the model is the same.
pub fn note_fallback(own_lane: &str, base: &str, id: &str, key: Option<&str>) {
    with(|g| lane(g, own_lane).fallback = Some((base.into(), id.into(), key.map(str::to_string))));
}

pub fn fallback_for(own_lane: &str) -> Option<(String, String, Option<String>)> {
    with(|g| lane(g, own_lane).fallback.clone())
}

/// Busiest lane right now, for Box Health: (running, waiting, limit, paused seconds, times slowed).
pub fn busiest() -> Option<(usize, usize, usize, u64, u64)> {
    with(|g| {
        g.lanes
            .values()
            .map(|l| {
                let paused = l.cool_until.map_or(0, |t| t.saturating_duration_since(Instant::now()).as_secs());
                (l.running, l.queue.len(), l.limit as usize, paused, l.slowed)
            })
            .max_by_key(|s| s.1 * 1000 + s.0)
    })
}

/// How the AI's replies went, an hour at a time: [read fine, unreadable, failed]. Kept in memory for a day.
static REPLIES: Mutex<VecDeque<(u64, [u32; 3])>> = Mutex::new(VecDeque::new());

pub fn note_reply(kind: usize) {
    note_reply_at(kind, crate::records::now_millis() / 3_600_000);
}

fn note_reply_at(kind: usize, hour: u64) {
    let mut q = REPLIES.lock().unwrap_or_else(|p| p.into_inner());
    if q.back().is_none_or(|b| b.0 != hour) {
        q.push_back((hour, [0; 3]));
    }
    q.back_mut().expect("just pushed").1[kind] += 1;
    while q.front().is_some_and(|f| f.0 + 24 <= hour) {
        q.pop_front();
    }
}

/// [read fine, unreadable, failed] over the last 24 hours (since Ergon started, if that is shorter).
pub fn replies_last_day() -> [u32; 3] {
    let hour = crate::records::now_millis() / 3_600_000;
    let q = REPLIES.lock().unwrap_or_else(|p| p.into_inner());
    q.iter().filter(|(h, _)| h + 24 > hour).fold([0; 3], |a, (_, c)| [a[0] + c[0], a[1] + c[1], a[2] + c[2]])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn line_caps_concurrency_and_serves_everyone() {
        let key = lane_key("http://t/line", Some("k1"));
        with(|g| lane(g, &key).limit = 3.0);
        let (now, peak, done) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let hs: Vec<_> = (0..20)
            .map(|_| {
                let (key, now, peak, done) = (key.clone(), now.clone(), peak.clone(), done.clone());
                std::thread::spawn(move || {
                    let _p = enter(&key, "p", |_| {}).unwrap();
                    peak.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(20));
                    now.fetch_sub(1, Ordering::SeqCst);
                    done.fetch_add(1, Ordering::SeqCst);
                })
            })
            .collect();
        hs.into_iter().for_each(|h| h.join().unwrap());
        assert_eq!(done.load(Ordering::SeqCst), 20);
        assert!(peak.load(Ordering::SeqCst) <= 3);
    }

    #[test]
    fn one_person_with_many_helpers_does_not_starve_a_colleague() {
        let key = lane_key("http://t/fair", Some("k3"));
        with(|g| lane(g, &key).limit = 2.0);
        let _busy_working = enter(&key, "busy", |_| {}).unwrap();
        let hold = enter(&key, "someone", |_| {}).unwrap();
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut hs = Vec::new();
        for (i, who) in ["busy", "busy", "busy", "quiet"].into_iter().enumerate() {
            let (theirs, order) = (key.clone(), order.clone());
            hs.push(std::thread::spawn(move || {
                let _p = enter(&theirs, who, |_| {}).unwrap();
                order.lock().unwrap().push(who);
                std::thread::sleep(Duration::from_millis(30));
            }));
            // Arrive in this order, however slowly a loaded machine starts the threads.
            while with(|g| lane(g, &key).queue.len()) <= i {
                std::thread::yield_now();
            }
        }
        drop(hold);
        hs.into_iter().for_each(|h| h.join().unwrap());
        assert_eq!(order.lock().unwrap()[0], "quiet", "the colleague goes first despite arriving last");
    }

    #[test]
    fn replies_are_counted_by_hour_and_forgotten_after_a_day() {
        let now = crate::records::now_millis() / 3_600_000;
        let before = replies_last_day();
        note_reply_at(1, now - 30); // a day and a half ago: gone
        note_reply_at(0, now - 2);
        note_reply_at(2, now);
        note_reply_at(2, now);
        let after = replies_last_day();
        assert_eq!([after[0] - before[0], after[1] - before[1], after[2] - before[2]], [1, 0, 2]);
    }

    #[test]
    fn a_key_out_of_quota_is_skipped_for_a_while() {
        let key = lane_key("http://t/quota", Some("k4"));
        assert!(!out_of_quota(&key));
        mark_out_of_quota(&key);
        assert!(out_of_quota(&key));
    }

    #[test]
    fn slow_down_cuts_pauses_and_calm_recovers() {
        let key = lane_key("http://t/slow", Some("k2"));
        with(|g| lane(g, &key).limit = 8.0);
        let w = slow_down(&key, Some(Duration::from_millis(300)));
        assert_eq!(w, Duration::from_millis(300));
        assert_eq!(with(|g| lane(g, &key).limit), 5.6);
        slow_down(&key, Some(Duration::from_millis(300)));
        assert_eq!(with(|g| lane(g, &key).limit), 5.6, "a burst of refusals cuts only once");
        let t = Instant::now();
        drop(enter(&key, "p", |_| {}).unwrap());
        assert!(t.elapsed() >= Duration::from_millis(250), "everyone waits out the pause");
        (0..6).for_each(|_| calm(&key));
        assert_eq!(with(|g| lane(g, &key).limit), 6.6);
    }
}
