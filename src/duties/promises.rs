//! Promises made to customers in sent mail. Ergon reads each person's Outlook Sent folder (read only, and only
//! while an administrator has mail reading on, the same switch as the desk inbox), has the model find what the
//! person told an outside address they would do ("I'll send the revised quote Thursday"), keeps only that
//! short sentence and its date (never the mail), and the day before it is due puts one card on the person's
//! Today list with a short note ready to send. A manager is told only when a date passes with no answer.
//! Nothing is ever sent: the note is for the person to send themselves. State is in `company/duties.json`.

use super::{model_text, people, s, state, turned_off, update_state, Ctx, DAY_MS};
use crate::scheduler::{civil_from_days, days_from_civil};
use crate::{improve, plugin_cloud, records, truncate, Config, Person};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// The first look at a mailbox reads this many days back, so what was promised earlier this week is not lost.
const BACK_DAYS: u64 = 7;
/// One run stops asking the model after this long; the rest of the Sent folder waits for the next hour.
const BUDGET: Duration = Duration::from_secs(180);
/// A mail the model's answer could not be read for is tried this many times, then left alone.
const TRIES: u64 = 3;
/// A promise made without a date is checked this many days after the mail was sent.
const UNDATED_DAYS: i64 = 3;

const SYSTEM: &str = "You read ONE email that someone at a company sent to an outside party, usually a customer. Find the promises in it: things the writer says they, their company or a coworker WILL do for the recipient later, such as send a quote or a document, call back, deliver or ship something, confirm a date, book a visit, or look into something and report back.
These are NOT promises: thanks, \"let me know\", \"feel free to call\", \"looking forward\", \"we'll be in touch\", questions, anything already done (\"attached\", \"I sent\", \"confirmed\"), things the recipient is asked to do, dates that only say how long a quote is valid, and offers that depend on the recipient (\"if you'd like I can ...\"). Most emails hold no promise: then the list is empty.
For each promise give a due date as YYYY-MM-DD, read off the calendar in the message (never count in your head). A weekday name means the next one after the day the mail was sent. \"Tomorrow\", \"in two days\" and \"next week\" count from the day sent. When the words give a stretch of time (\"this week\", \"next week\", \"by the end of the month\", \"within two business days\"), use the LAST day of that stretch (a week ends on Friday, a month on its last day). When they give no time at all, use null.
\"what\" is a few words starting with a verb (\"send the revised quote\"). \"words\" is the sentence as written.
OPEN PROMISES lists earlier promises to this same person. If this email delivers one (the thing itself is now with them, \"here is the revised quote\"), put its id in \"delivered\". If this email gives a new date for one (a delay), give the new promise with that id in \"replaces\".
Reply with JSON only: {\"promises\":[{\"what\":\"send the revised quote\",\"words\":\"I'll send the revised quote Thursday\",\"due\":\"2026-12-10\",\"replaces\":null}],\"delivered\":[]}";

const DRAFT_SYSTEM: &str = "Write a short, friendly email body (three sentences at most) from the sender to the customer about a promise the sender made. Say when it will reach them, using the due day given. Do not say anything is attached, and do not add facts, prices or dates that are not given. Start with \"Hi\" and the customer's first name and end with the sender's first name on its own line. Plain text, no subject line.";

// ---------------------------------------------------------------------------
// Dates: the model reads them off a calendar it is given, and code checks them
// ---------------------------------------------------------------------------

fn date_of(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// "Thursday 10 December", for a person to read.
fn plain(days: i64) -> String {
    let (_, month, day) = civil_from_days(days);
    let name = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"][month as usize - 1];
    format!("{} {day} {name}", weekday(days))
}

fn weekday(days: i64) -> &'static str {
    ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"][days.rem_euclid(7) as usize]
}

fn days_of(date: &str) -> Option<i64> {
    let p: Vec<i64> = date.trim().split('-').filter_map(|x| x.parse().ok()).collect();
    match p[..] {
        [y, m, d] if (1..=12).contains(&m) && (1..=31).contains(&d) => Some(days_from_civil(y, m as u32, d as u32)),
        _ => None,
    }
}

/// "2026-12-08T07:21:09Z" as unix milliseconds.
fn sent_ms(iso: &str) -> Option<u64> {
    let (date, time) = iso.split_once('T')?;
    let clock: Vec<u64> = time.split(['.', 'Z', '+']).next()?.split(':').filter_map(|x| x.parse().ok()).collect();
    match clock[..] {
        [h, m, sec] => Some(days_of(date)?.max(0) as u64 * DAY_MS + (h * 3600 + m * 60 + sec) * 1000),
        _ => None,
    }
}

fn calendar(from: i64) -> String {
    (0..28).map(|i| format!("{} {}", weekday(from + i), date_of(from + i))).collect::<Vec<_>>().join(", ")
}

fn local_day(ms: u64) -> i64 {
    days_of(&records::date_string_local(ms)).unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Reading one sent mail
// ---------------------------------------------------------------------------

struct Found {
    what: String,
    words: String,
    due: Option<i64>,
    replaces: Option<String>,
}

#[derive(Default)]
struct Reading {
    promises: Vec<Found>,
    delivered: Vec<String>,
}

/// Asks the model what this mail promises. `Err` when the model could not be reached or its answer was unreadable.
fn read(cfg: &Config, sent_day: i64, to: &str, subject: &str, text: &str, open: &[Value]) -> Result<Reading, String> {
    let list: Vec<String> = open.iter().map(|o| format!("{} \"{}\" due {}", s(o, "id"), s(o, "what"), s(o, "due"))).collect();
    let user = format!(
        "Sent on {} {} (the sender's calendar).\nCalendar: {}\nTo: {to}\nSubject: {subject}\nOPEN PROMISES to this person: {}\n---\n{}",
        weekday(sent_day),
        date_of(sent_day),
        calendar(sent_day),
        if list.is_empty() { "none".to_string() } else { list.join("; ") },
        truncate(text, 3000)
    );
    let messages = vec![json!({"role": "system", "content": SYSTEM}), json!({"role": "user", "content": user})];
    let (reply, _) = crate::call_model_with_usage(cfg, "ergon-promises", &messages)?;
    let found = reply["promises"].as_array().ok_or_else(|| format!("the answer held no list of promises: {}", truncate(&reply.to_string(), 120)))?;
    let known = |id: &str| open.iter().any(|o| s(o, "id") == id);
    Ok(Reading {
        promises: found
            .iter()
            .take(5)
            .filter_map(|p| {
                let what: String = s(p, "what").trim().chars().take(80).collect();
                (!what.is_empty()).then(|| Found {
                    what,
                    words: s(p, "words").trim().chars().take(200).collect(),
                    due: days_of(s(p, "due")).filter(|d| (sent_day..=sent_day + 400).contains(d)),
                    replaces: p["replaces"].as_str().filter(|r| known(r)).map(String::from),
                })
            })
            .collect(),
        delivered: reply["delivered"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|d| known(d)).map(String::from).collect(),
    })
}

fn items(root: &Config) -> Vec<Value> {
    state(root)["promises"]["items"].as_array().cloned().unwrap_or_default()
}

/// Earlier promises still open to any of these addresses, for the model to match a delivery or a delay against.
fn open_to(root: &Config, person: &str, addrs: &[&str]) -> Vec<Value> {
    items(root).into_iter().filter(|i| s(i, "done").is_empty() && s(i, "person") == person && addrs.contains(&s(i, "to"))).take(5).collect()
}

fn bump_tries(root: &Config, id: &str) -> u64 {
    let mut n = 0;
    update_state(root, |st| {
        n = st["promises"]["tries"][id].as_u64().unwrap_or(0) + 1;
        st["promises"]["tries"][id] = json!(n);
    });
    n
}

/// Writes what one mail turned up, and moves the person's place in their Sent folder past it.
fn apply(root: &Config, p: &Person, outside: &(String, String), m: &Value, sent: u64, now: u64, r: Reading) {
    let today = local_day(now);
    let sent_day = local_day(sent);
    let (to, name) = outside;
    let who = if name.trim().is_empty() { to.clone() } else { name.trim().to_string() };
    update_state(root, |st| {
        let ps = &mut st["promises"];
        let mine = &mut ps["mail"][p.id.as_str()];
        mine["cursor"] = json!(s(m, "sentDateTime"));
        let mut seen: Vec<Value> = mine["seen"].as_array().cloned().unwrap_or_default();
        seen.push(json!(s(m, "id")));
        let keep = seen.len().saturating_sub(200);
        mine["seen"] = json!(seen.split_off(keep));
        if let Some(t) = ps["tries"].as_object_mut() {
            t.remove(s(m, "id"));
        }
        if !ps["items"].is_array() {
            ps["items"] = json!([]);
        }
        let Some(list) = ps["items"].as_array_mut() else { return };
        for it in list.iter_mut().filter(|i| s(i, "done").is_empty() && s(i, "person") == p.id) {
            let id = s(it, "id").to_string();
            if r.delivered.contains(&id) {
                it["done"] = json!("mail");
            } else if r.promises.iter().any(|f| f.replaces.as_deref() == Some(&id)) {
                it["done"] = json!("moved");
            }
        }
        let mut n = list.iter().filter_map(|i| s(i, "id").strip_prefix("P-")?.parse::<u64>().ok()).max().unwrap_or(0);
        for f in &r.promises {
            let due = f.due.unwrap_or(sent_day + UNDATED_DAYS);
            // One already past when first seen is not nagged about, and the same promise told twice is kept once.
            let twice = list.iter().any(|i| s(i, "person") == p.id && s(i, "to") == to && s(i, "due") == date_of(due) && s(i, "what").eq_ignore_ascii_case(&f.what));
            if due < today || twice {
                continue;
            }
            n += 1;
            list.push(json!({"id": format!("P-{n:04}"), "person": p.id, "to": to, "who": who, "what": f.what, "words": f.words,
                "due": date_of(due), "dated": f.due.is_some(), "sent_ms": sent, "mail": s(m, "id"), "done": null, "nudge": null, "missed": null}));
        }
    });
}

/// One sent mail: the model reads it when it went to an outside address, and the person's place moves past it.
/// `Err` leaves the place where it was, so the next hour tries this mail again.
fn handle(ctx: &Ctx, p: &Person, account: &str, m: &Value, now: u64) -> Result<(), String> {
    let id = s(m, "id");
    let sent = sent_ms(s(m, "sentDateTime")).unwrap_or(now);
    let home = account.rsplit('@').next().unwrap_or("").to_lowercase();
    let outside: Vec<(String, String)> = ["toRecipients", "ccRecipients"]
        .iter()
        .flat_map(|k| m[*k].as_array().into_iter().flatten())
        .filter_map(|r| {
            let addr = s(&r["emailAddress"], "address").to_lowercase();
            (addr.contains('@') && !addr.ends_with(&format!("@{home}"))).then(|| (addr, s(&r["emailAddress"], "name").to_string()))
        })
        .collect();
    // uniqueBody is what this mail adds, without the thread quoted under it.
    let text = Some(s(&m["uniqueBody"], "content").trim()).filter(|t| !t.is_empty()).unwrap_or_else(|| s(m, "bodyPreview").trim());
    let mut reading = Reading::default();
    if let (Some(lead), true) = (outside.first(), text.chars().count() >= 25) {
        let addrs: Vec<&str> = outside.iter().map(|o| o.0.as_str()).collect();
        match read(ctx.root, local_day(sent), &lead.0, s(m, "subject"), text, &open_to(ctx.root, &p.id, &addrs)) {
            Ok(r) => reading = r,
            Err(e) if bump_tries(ctx.root, id) < TRIES => {
                update_state(ctx.root, |st| st["promises"]["last_error"] = json!(e));
                return Err(e);
            }
            Err(_) => {}
        }
    }
    apply(ctx.root, p, outside.first().unwrap_or(&Default::default()), m, sent, now, reading);
    Ok(())
}

fn fetch(cfg: &Config, since: &str) -> Result<Option<(Vec<Value>, String)>, String> {
    let q = format!("/me/mailFolders/sentitems/messages?$top=25&$orderby=sentDateTime%20asc&$filter=sentDateTime%20ge%20{since}&$select=id,subject,toRecipients,ccRecipients,sentDateTime,uniqueBody,bodyPreview,isDraft");
    Ok(plugin_cloud::graph_get(cfg, &q)?.map(|(page, account)| (page["value"].as_array().cloned().unwrap_or_default(), account)))
}

/// One person's Sent folder, oldest first from where they were last read.
fn read_person(ctx: &Ctx, p: &Person, now: u64, started: Instant) {
    let cfg = ctx.root.person_config(p);
    let mine = state(ctx.root)["promises"]["mail"][p.id.as_str()].clone();
    let mut cursor = s(&mine, "cursor").to_string();
    if cursor.is_empty() {
        cursor = super::iso(now.saturating_sub(BACK_DAYS * DAY_MS));
    }
    let mut seen: Vec<String> = mine["seen"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
    loop {
        let (page, account) = match fetch(&cfg, &cursor) {
            Ok(Some(got)) if !got.1.is_empty() => got,
            Ok(_) => return,
            Err(e) => return update_state(ctx.root, |st| st["promises"]["last_error"] = json!(format!("{}: {e}", p.name))),
        };
        let mut moved = false;
        for m in page.iter().filter(|m| m["isDraft"] != true) {
            if seen.iter().any(|x| x == s(m, "id")) {
                continue;
            }
            if started.elapsed() > BUDGET || handle(ctx, p, &account, m, now).is_err() {
                return;
            }
            seen.push(s(m, "id").to_string());
            cursor = s(m, "sentDateTime").to_string();
            moved = true;
        }
        if !moved || page.len() < 25 {
            return;
        }
    }
}

// ---------------------------------------------------------------------------
// What happens to a promise: answered, nudged, missed
// ---------------------------------------------------------------------------

fn patch(root: &Config, id: &str, f: impl FnOnce(&mut Value)) {
    update_state(root, |st| {
        if let Some(it) = st["promises"]["items"].as_array_mut().and_then(|a| a.iter_mut().find(|i| s(i, "id") == id)) {
            f(it);
        }
    });
}

/// A card the person answered closes its promise; very old ones are dropped.
fn settle(ctx: &Ctx, today: i64) {
    let everyone = people(ctx);
    let mut closed: Vec<(String, &str)> = Vec::new();
    for it in items(ctx.root).iter().filter(|i| s(i, "done").is_empty() && !s(i, "nudge").is_empty()) {
        let Some(p) = everyone.iter().find(|p| p.id == s(it, "person")) else { continue };
        let card = records::load_decisions(&ctx.root.person_config(p).data_dir).into_iter().find(|d| s(d, "id") == s(it, "nudge"));
        closed.push((s(it, "id").to_string(), match card.as_ref().map(|d| s(d, "status")) {
            Some("pending") => continue,
            Some("approved") => "yes",
            Some("denied") => "no",
            _ => "set aside",
        }));
    }
    update_state(ctx.root, |st| {
        if let Some(list) = st["promises"]["items"].as_array_mut() {
            for (id, how) in &closed {
                if let Some(it) = list.iter_mut().find(|i| s(i, "id") == id) {
                    it["done"] = json!(how);
                }
            }
            list.retain(|i| days_of(s(i, "due")).is_some_and(|d| d + 30 >= today));
        }
    });
}

fn first(name: &str) -> &str {
    name.split_whitespace().next().unwrap_or(name)
}

/// The short note for the person to send, ready on the card. A model answer with a blank in it is never used.
fn draft(root: &Config, p: &Person, it: &Value, due: i64, today: i64) -> String {
    let (who, what) = (s(it, "who"), s(it, "what"));
    let by = match due - today {
        0 => "today".to_string(),
        1 => "by tomorrow".to_string(),
        _ => format!("by {}", weekday(due)),
    };
    let facts = format!("Customer: {who}\nSender: {}\nPromise: {what}\nTheir words: {}\nDue: {by} ({})", p.name, s(it, "words"), date_of(due));
    model_text(root, DRAFT_SYSTEM, &facts).filter(|b| !improve::has_placeholder(b)).unwrap_or_else(|| {
        let hello = if who.contains('@') { "Hello".to_string() } else { format!("Hi {}", first(who)) };
        format!("{hello},\n\nA quick note to say I'll {what} {by}. If the timing does not work for you, tell me and I will sort it out.\n\n{}\n", first(&p.name))
    })
}

/// One card the day before (or the day of) a promise, with the note ready. Each promise is nudged once.
fn nudge(ctx: &Ctx, today: i64, notify: &mut impl FnMut(&str, &str, &str)) -> usize {
    let off = turned_off(ctx);
    let everyone = people(ctx);
    let mut n = 0;
    for it in items(ctx.root).iter().filter(|i| s(i, "done").is_empty() && s(i, "nudge").is_empty()) {
        let due = days_of(s(it, "due")).unwrap_or(i64::MAX);
        let Some(p) = everyone.iter().find(|p| p.id == s(it, "person") && !off.contains(&p.id)).filter(|_| (today..=today + 1).contains(&due)) else { continue };
        let title = format!("{}: {}", if due == today { "Due today" } else { "Due tomorrow" }, s(it, "what"));
        let said = Some(s(it, "words")).filter(|w| !w.is_empty()).unwrap_or(s(it, "what"));
        let sent_day = local_day(it["sent_ms"].as_u64().unwrap_or(0));
        let summary = format!(
            "You told {} on {}: \u{201c}{said}\u{201d}{}",
            s(it, "who"),
            weekday(sent_day),
            if it["dated"] == false { ". They were given no date, so this is checked three days after you sent it." } else { "" }
        );
        let note = draft(ctx.root, p, it, due, today);
        let id = records::add_decision_with(&ctx.root.person_config(p).data_dir, "promise", &summary, None, "", json!({"title": title, "detail": note, "yes": "Done", "no": "Not needed", "promise": s(it, "id")}));
        patch(ctx.root, s(it, "id"), |i| i["nudge"] = json!(id));
        notify(&p.id, &title, &summary);
        n += 1;
    }
    n
}

/// A date that passed with no answer on its card: the administrators (not the person, who was reminded) hear of it once.
fn missed(ctx: &Ctx, today: i64, now: u64, notify: &mut impl FnMut(&str, &str, &str)) -> usize {
    let managers = crate::it_duties::admin_dirs(&crate::it_duties::Ctx { root: ctx.root, auth: ctx.auth, people: ctx.people });
    let everyone = people(ctx);
    let mut n = 0;
    for it in items(ctx.root).iter().filter(|i| s(i, "done").is_empty() && i["missed"].is_null() && days_of(s(i, "due")).is_some_and(|d| d < today)) {
        patch(ctx.root, s(it, "id"), |i| i["missed"] = json!(now));
        let name = everyone.iter().find(|p| p.id == s(it, "person")).map_or("Someone", |p| first(&p.name));
        let due = days_of(s(it, "due")).unwrap_or(today);
        let title = format!("A promise to {} may have slipped", s(it, "who"));
        let said = Some(s(it, "words")).filter(|w| !w.is_empty()).unwrap_or(s(it, "what"));
        let summary = format!("{name} told {}: \u{201c}{said}\u{201d} It was due {} and there is no sign it was kept.", s(it, "who"), plain(due));
        for (pid, dir) in managers.iter().filter(|m| m.0 != s(it, "person")) {
            records::add_decision_with(dir, "promise", &summary, None, "", json!({"title": title, "yes": "Got it", "no": "Not now", "promise": s(it, "id")}));
            notify(pid, &title, &summary);
            n += 1;
        }
    }
    n
}

/// Reads new sent mail, then nudges and tells. Returns how many cards it put on Today lists.
pub(super) fn run(ctx: &Ctx, now: u64, notify: &mut impl FnMut(&str, &str, &str)) -> usize {
    if crate::desk::inbox::status(ctx.root)["enabled"] != true {
        return 0;
    }
    if ctx.root.model_configured() {
        let started = Instant::now();
        let off = turned_off(ctx);
        for p in people(ctx).iter().filter(|p| !off.contains(&p.id)) {
            read_person(ctx, p, now, started);
        }
    }
    let today = local_day(now);
    settle(ctx, today);
    nudge(ctx, today, notify) + missed(ctx, today, now, notify)
}

/// What each person has promised and not yet kept, for the agent's "what is waiting" answers. `all` is the manager's view.
pub fn open_rows(root: &Config, person: &str, all: bool) -> Vec<Value> {
    items(root)
        .into_iter()
        .filter(|i| s(i, "done").is_empty() && (all || s(i, "person") == person))
        .map(|i| json!({"kind": "promise to a customer", "customer": i["who"], "email": i["to"], "promised": i["what"], "due": i["due"], "made_by": i["person"]}))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip_and_name_the_right_weekday() {
        let monday = days_of("2026-12-07").unwrap();
        assert_eq!(weekday(monday), "Monday");
        assert_eq!(date_of(monday + 4), "2026-12-11");
        assert_eq!(weekday(monday + 4), "Friday");
        assert_eq!(plain(monday + 3), "Thursday 10 December");
        assert!(days_of("soon").is_none() && days_of("2026-13-01").is_none());
        assert_eq!(sent_ms("2026-12-08T07:21:09Z").unwrap(), days_of("2026-12-08").unwrap() as u64 * DAY_MS + (7 * 3600 + 21 * 60 + 9) * 1000);
        assert_eq!(sent_ms("2026-12-08T07:21:09.1234567Z"), sent_ms("2026-12-08T07:21:09Z"));
        assert!(calendar(monday).starts_with("Monday 2026-12-07, Tuesday 2026-12-08") && calendar(monday).ends_with("Sunday 2027-01-03"));
    }
}
