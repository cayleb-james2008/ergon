//! Day one in a new company. From the mail, calendar and shared files Ergon was allowed to read (read-only) it draws
//! the first picture: who works there and what they do, who they deal with, which tools they use and which jobs come
//! round again. The model drafts it; every name is then checked against what was read, and whatever is not in that
//! evidence is dropped. The draft becomes a company preset (the one file that also moves a company between boxes)
//! behind ONE card: nothing changes before the yes, a yes keeps the old copies, and nothing is sent anywhere.

use crate::auth::Role;
use crate::records::{self, now_millis};
use crate::{preset, upkeep, Config, PeopleState};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

pub const KIND: &str = "company_map";
const MAX_MAIL: usize = 20_000;
const SAMPLE_MAIL: usize = 40;
const SAMPLE_CHAT: usize = 40;
const SAMPLE_EVENTS: usize = 30;
const SAMPLE_FILES: usize = 25;
/// Mail, events and files that must be on the box before the first picture is drawn by itself.
const MIN_ROWS: usize = 25;
const FREE_MAIL: &[&str] = &["gmail.com", "googlemail.com", "outlook.com", "hotmail.com", "live.com", "yahoo.com", "icloud.com", "aol.com", "proton.me", "protonmail.com"];
const MONTHS: &[&str] = &["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const EVERY: &[&str] = &["day", "week", "month", "quarter", "year", "irregular"];

// ---------- what was read ----------

/// The digest the model sees, and what the check needs: every id it may cite (with the day it happened, 0 when it has none).
pub struct Evidence {
    pub text: String,
    days: HashMap<String, u64>,
    pub rows: usize,
    pub domain: String,
}

fn words(s: &str) -> String {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

fn day_of(s: &str) -> u64 {
    let days = |y: i64, m: u32, d: u32| if (2000..2100).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d) { crate::scheduler::days_from_civil(y, m, d).max(0) as u64 } else { 0 };
    if let (true, Ok(y), Ok(m), Ok(d)) = (s.len() >= 10 && s.is_char_boundary(10) && &s[4..5] == "-" && &s[7..8] == "-", s.get(..4).unwrap_or("").parse(), s.get(5..7).unwrap_or("").parse(), s.get(8..10).unwrap_or("").parse()) {
        return days(y, m, d);
    }
    let w: Vec<&str> = s.split([' ', ',']).filter(|x| !x.is_empty()).collect(); // "Mon, 7 Dec 2026 10:00:00 -0500"
    (1..w.len().saturating_sub(1)).find_map(|i| Some(days(w[i + 1].parse().ok()?, MONTHS.iter().position(|m| w[i].to_lowercase().starts_with(m))? as u32 + 1, w[i - 1].parse().ok()?))).unwrap_or(0)
}

/// The same job, said on another day: no digits, no month names, no "Re:".
fn topic(subject: &str) -> String {
    let mut s = subject.trim().to_lowercase();
    while let Some(rest) = ["re:", "fw:", "fwd:"].iter().find_map(|p| s.strip_prefix(p)) { s = rest.trim().to_string(); }
    s.split(|c: char| !c.is_alphabetic()).filter(|w| w.len() > 2 && !MONTHS.contains(&&w[..3])).collect::<Vec<_>>().join(" ")
}

/// Mail body as lines: HTML turned into text (breaks kept, so a signature stays a signature), quoted replies cut off.
fn lines_of(body: &str) -> Vec<String> {
    let mut text = body.replace("\r\n", "\n");
    if text.contains('<') && text.contains('>') {
        for tag in ["style", "script"] {
            while let Some(a) = text.to_lowercase().find(&format!("<{tag}")) {
                let end = text.to_lowercase()[a..].find(&format!("</{tag}>")).map_or(text.len(), |e| a + e + tag.len() + 3);
                text.replace_range(a..end, "");
            }
        }
        let (mut out, mut tag) = (String::new(), String::new());
        for c in text.chars() {
            match (c, tag.is_empty()) {
                ('<', _) => tag = "<".into(),
                ('>', false) => { if ["<br", "<p", "</p", "</div", "<div", "</tr", "</li", "</h"].iter().any(|t| tag.to_lowercase().starts_with(t)) { out.push('\n'); } tag.clear(); }
                (_, false) => tag.push(c),
                (c, true) => out.push(c),
            }
        }
        text = out.replace("&nbsp;", " ").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'");
    }
    let mut out = Vec::new();
    for l in text.lines().map(str::trim) {
        if l.starts_with("-----Original") || l.starts_with("________________") || (l.starts_with("On ") && l.ends_with("wrote:")) { break; }
        if !l.is_empty() && !l.starts_with('>') { out.push(l.chars().take(200).collect()); }
    }
    out
}

/// "Name <a@b>", "a@b" -> (name, address).
fn who(s: &str) -> (String, String) {
    match (s.find('<'), s.find('>')) {
        (Some(a), Some(b)) if a < b => (s[..a].trim().trim_matches('"').to_string(), s[a + 1..b].trim().to_lowercase()),
        _ => (String::new(), s.trim().to_lowercase()),
    }
}

fn addresses(s: &str) -> Vec<String> {
    s.split(|c: char| c.is_whitespace() || "<>;,\"'".contains(c)).filter(|t| t.contains('@') && t.len() > 3).map(str::to_lowercase).collect()
}

struct Msg { id: String, name: String, addr: String, to: Vec<String>, day: u64, subject: String, lines: Vec<String> }

/// Rows of one imported source (one JSON object per line), at most `max`.
fn rows_of(root: &Path, source: &str, max: usize) -> Vec<Map<String, Value>> {
    use std::io::BufRead;
    let Ok(f) = std::fs::File::open(crate::import::dir(root).join(format!("{source}.jsonl"))) else { return vec![] };
    std::io::BufReader::new(f).lines().map_while(Result::ok).take(max).filter_map(|l| serde_json::from_str(&l).ok()).collect()
}

fn imported(root: &Path) -> Vec<(String, Vec<String>, u64)> {
    let Ok(d) = std::fs::read_dir(crate::import::dir(root)) else { return vec![] };
    let mut v: Vec<_> = d.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")).filter_map(|e| serde_json::from_slice::<Value>(&std::fs::read(e.path()).ok()?).ok())
        .filter_map(|m| Some((m["source"].as_str()?.to_string(), m["columns"].as_array()?.iter().filter_map(|c| c.as_str().map(String::from)).collect(), m["rows"].as_u64().unwrap_or(0)))).collect();
    v.sort();
    v
}

fn field(o: &Map<String, Value>, k: &str) -> String {
    o.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn clip(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn mail_digest(root: &Path, sources: &[&str], domain: Option<&str>, days: &mut HashMap<String, u64>) -> (Vec<String>, usize, String) {
    let mut msgs: Vec<Msg> = sources.iter().flat_map(|s| rows_of(root, s, MAX_MAIL)).map(|o| {
        let (mut name, addr) = who(&field(&o, "from"));
        if name.is_empty() { name = field(&o, "from_name"); }
        let to = addresses(&format!("{} {}", field(&o, "to"), field(&o, "cc")));
        let lines = lines_of(&field(&o, "body"));
        Msg { id: String::new(), name, addr, to, day: day_of(&field(&o, "date")), subject: clip(&field(&o, "subject"), 100), lines }
    }).filter(|m| !m.addr.is_empty() && !crate::harness_memory::contains_secret_pattern(&m.lines.join(" "))).collect();
    msgs.sort_by_key(|m| m.day);
    for (i, m) in msgs.iter_mut().enumerate() { m.id = format!("m{}", i + 1); days.insert(m.id.clone(), m.day); }
    let mut by_domain: HashMap<&str, usize> = HashMap::new();
    for m in &msgs { if let Some(d) = m.addr.split('@').nth(1).filter(|d| !FREE_MAIL.contains(d)) { *by_domain.entry(d).or_default() += 1; } }
    let domain = domain.map(|d| d.trim_start_matches('@').to_lowercase()).or_else(|| by_domain.iter().max_by_key(|(d, n)| (**n, std::cmp::Reverse(**d))).map(|(d, _)| d.to_string())).unwrap_or_default();

    let date = |d: u64| if d == 0 { "?".to_string() } else { let (y, m, d) = crate::scheduler::civil_from_days(d as i64); format!("{y}-{m:02}-{d:02}") };
    let shown = |m: &Msg| if m.name.is_empty() { m.addr.clone() } else { format!("{} <{}>", m.name, m.addr) };
    // A signature is the last two short lines, or one short last line that starts with the sender's own name and goes on ("Rosa Tran, Associate").
    let signature = |m: &Msg| {
        let last = m.lines.last().map(String::as_str).unwrap_or("");
        if m.lines.len() >= 3 { m.lines[m.lines.len() - 2..].iter().filter(|l| l.len() <= 70).cloned().collect::<Vec<_>>().join(" / ") }
        else if !m.name.is_empty() && last.len() <= 70 && last.len() > m.name.len() + 2 && last.to_lowercase().starts_with(&m.name.to_lowercase()) { last.to_string() }
        else { String::new() }
    };
    let mut out = vec![];

    // Everyone who writes or is written to: staff (the company's own address) first.
    let mut seen: BTreeMap<&str, (usize, usize, Vec<&str>, String)> = BTreeMap::new();
    for m in &msgs {
        let e = seen.entry(&m.addr).or_default();
        e.0 += 1;
        if !m.name.is_empty() && !e.2.contains(&m.name.as_str()) && e.2.len() < 2 { e.2.push(&m.name); }
        let sig = signature(m);
        if !sig.is_empty() { e.3 = format!("{sig} (in {})", m.id); }
        for t in &m.to { seen.entry(t).or_default().1 += 1; }
    }
    let mut people: Vec<_> = seen.into_iter().collect();
    people.sort_by_key(|(a, (s, r, ..))| (!a.ends_with(&format!("@{domain}")), std::cmp::Reverse(s + r)));
    out.push("PEOPLE BY ADDRESS (staff = writes from the company's own address)".to_string());
    for (a, (s, r, names, sig)) in people.iter().take(40) {
        out.push(format!("{a}{} | {} | wrote {s}, got {r}{}", if a.ends_with(&format!("@{domain}")) { " [staff]" } else { "" }, names.join(" / "), if sig.is_empty() { String::new() } else { format!(" | signs: {sig}") }));
    }

    // Subjects that come round again, with how often and who sends them.
    let mut groups: BTreeMap<String, Vec<&Msg>> = BTreeMap::new();
    for m in &msgs { let t = topic(&m.subject); if t.len() > 3 { groups.entry(t).or_default().push(m); } }
    let mut again: Vec<_> = groups.values().filter(|g| g.len() >= 3 && g.iter().map(|m| m.day).collect::<std::collections::BTreeSet<_>>().len() >= 2).collect();
    again.sort_by_key(|g| std::cmp::Reverse(g.len()));
    out.push("SUBJECTS THAT COME ROUND AGAIN".to_string());
    for g in again.iter().take(15) {
        let last = g[g.len() - 1];
        let ids = g.iter().rev().take(5).map(|m| format!("{}({})", m.id, date(m.day))).collect::<Vec<_>>().join(", ");
        out.push(format!("\"{}\" x{}, from {}; {}; latest: {}", last.subject, g.len(), shown(last), ids, clip(&last.lines.iter().take(2).cloned().collect::<Vec<_>>().join(" / "), 180)));
    }

    // A spread of messages: the newest of each frequent writer first, then the rest evenly over time.
    // Announcements ("please welcome ... as our new ...") say who does what, so they always go in.
    let announces = |m: &Msg| { let t = format!("{} {}", m.subject, m.lines.iter().take(2).cloned().collect::<Vec<_>>().join(" ")).to_lowercase(); ["welcome", "joins us", "has joined", "introduc", "new hire", "promoted"].iter().any(|w| t.contains(w)) };
    let mut pick: Vec<usize> = (0..msgs.len()).filter(|i| announces(&msgs[*i])).take(8).collect();
    let mut writers: Vec<_> = people.iter().map(|(a, _)| *a).collect();
    writers.truncate(30);
    for a in writers { if let Some(i) = msgs.iter().rposition(|m| m.addr == a) { pick.push(i); } }
    pick.truncate(SAMPLE_MAIL);
    let step = (msgs.len() / SAMPLE_MAIL.max(1)).max(1);
    for i in (0..msgs.len()).step_by(step) { if pick.len() < SAMPLE_MAIL && !pick.contains(&i) { pick.push(i); } }
    pick.sort_unstable();
    pick.dedup();
    out.push("MESSAGES".to_string());
    for i in pick {
        let m = &msgs[i];
        let body = m.lines.iter().take(3).cloned().collect::<Vec<_>>().join(" / ");
        out.push(format!("{} {} {} -> {}: \"{}\" {}{}", m.id, date(m.day), shown(m), m.to.iter().take(3).cloned().collect::<Vec<_>>().join(", "), m.subject, clip(&body, 240), if m.lines.len() >= 3 { format!(" || {}", clip(&m.lines[m.lines.len() - 2..].join(" / "), 120)) } else { String::new() }));
    }
    (out, msgs.len(), domain)
}

fn calendar_digest(root: &Path, sources: &[&str], days: &mut HashMap<String, u64>) -> (Vec<String>, usize) {
    let events: Vec<Map<String, Value>> = sources.iter().flat_map(|s| rows_of(root, s, 5000)).collect();
    let mut groups: BTreeMap<String, Vec<&Map<String, Value>>> = BTreeMap::new();
    for e in &events { groups.entry(topic(&field(e, "subject"))).or_default().push(e); }
    let mut series: Vec<_> = groups.values().collect();
    series.sort_by_key(|g| (std::cmp::Reverse(g.iter().any(|e| !field(e, "recurrence").is_empty())), std::cmp::Reverse(g.len())));
    let mut out = vec!["CALENDAR (events grouped by title)".to_string()];
    for (n, g) in series.iter().take(SAMPLE_EVENTS).enumerate() {
        let id = format!("c{}", n + 1);
        let (first, rec) = (g[0], g.iter().map(|e| field(e, "recurrence")).find(|r| !r.is_empty()).unwrap_or_default());
        let mut dates: Vec<u64> = g.iter().map(|e| day_of(&field(e, "start"))).filter(|d| *d > 0).collect();
        dates.sort_unstable();
        days.insert(id.clone(), dates.first().copied().unwrap_or(0));
        let shown = dates.iter().take(4).map(|d| { let (y, m, d) = crate::scheduler::civil_from_days(*d as i64); format!("{y}-{m:02}-{d:02}") }).collect::<Vec<_>>().join(", ");
        out.push(format!("{id}: \"{}\" x{}{}; days {shown}; organizer {}; with {}", clip(&field(first, "subject"), 80), g.len(), if rec.is_empty() { String::new() } else { format!(", repeats {rec}") }, clip(&field(first, "organizer"), 60), clip(&field(first, "attendees"), 200)));
    }
    (out, events.len())
}

fn files_digest(cfg: &Config, root: &Path, tables: &[(String, Vec<String>, u64)], days: &mut HashMap<String, u64>) -> (Vec<String>, usize) {
    let mut files = crate::shared_files::list(root, Role::Admin, "default", "");
    let text_first = |f: &Value| !matches!(f["ext"].as_str().unwrap_or(""), "md" | "txt" | "docx" | "pdf" | "html");
    files.sort_by_key(|f| (text_first(f), std::cmp::Reverse(f["mtime_ms"].as_u64().unwrap_or(0))));
    let mut out = vec!["COMPANY FILES".to_string()];
    for (n, f) in files.iter().take(SAMPLE_FILES).enumerate() {
        let (id, path) = (format!("f{}", n + 1), f["path"].as_str().unwrap_or(""));
        let big = f["size"].as_u64().unwrap_or(0) > 2_000_000;
        let text = if big { String::new() } else { crate::shared_files::tool(cfg, root, Role::Admin, "default", &json!({"action": "read", "path": path})).ok().and_then(|r| serde_json::from_str::<Value>(&r).ok()).and_then(|v| v["text"].as_str().map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))).unwrap_or_default() };
        days.insert(id.clone(), 0);
        out.push(format!("{id}: {path} :: {}", clip(&text, 260)));
    }
    for (n, (source, columns, rows)) in tables.iter().take(12).enumerate() {
        days.insert(format!("t{}", n + 1), 0);
        out.push(format!("t{}: imported table \"{source}\" ({rows} rows), columns {}", n + 1, clip(&columns.join(", "), 120)));
    }
    (out, files.len() + tables.len())
}

struct ChatMsg {
    id: String,
    platform: String,
    channel: String,
    from: String,
    email: String,
    day: u64,
    body: String,
}

fn chat_digest(
    root: &Path,
    sources: &[&str],
    domain: Option<&str>,
    days: &mut HashMap<String, u64>,
) -> (Vec<String>, usize, String) {
    let mut msgs: Vec<ChatMsg> = sources
        .iter()
        .flat_map(|s| rows_of(root, s, MAX_MAIL))
        .filter_map(|o| {
            let (platform, channel, from, email, date, body) = crate::import_chat::row_fields(&o);
            let body = body.split_whitespace().collect::<Vec<_>>().join(" ");
            if body.is_empty() || (from.is_empty() && email.is_empty()) {
                return None;
            }
            if crate::harness_memory::contains_secret_pattern(&body) {
                return None;
            }
            Some(ChatMsg {
                id: String::new(),
                platform: if platform.is_empty() { "chat".into() } else { platform },
                channel: if channel.is_empty() { "general".into() } else { channel },
                from,
                email,
                day: day_of(&date),
                body,
            })
        })
        .collect();
    if msgs.is_empty() {
        return (vec![], 0, domain.map(|d| d.trim_start_matches('@').to_lowercase()).unwrap_or_default());
    }
    msgs.sort_by_key(|m| m.day);
    for (i, m) in msgs.iter_mut().enumerate() {
        m.id = format!("ch{}", i + 1);
        days.insert(m.id.clone(), m.day);
    }

    let resolved_domain = domain
        .map(|d| d.trim_start_matches('@').to_lowercase())
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| {
            let mut by_dom: HashMap<&str, usize> = HashMap::new();
            for m in &msgs {
                if let Some(d) = m.email.split('@').nth(1).filter(|d| !FREE_MAIL.contains(d)) {
                    *by_dom.entry(d).or_default() += 1;
                }
            }
            by_dom
                .iter()
                .max_by_key(|(d, n)| (**n, std::cmp::Reverse(**d)))
                .map(|(d, _)| d.to_string())
                .unwrap_or_default()
        });

    let date = |d: u64| {
        if d == 0 {
            "?".to_string()
        } else {
            let (y, m, d) = crate::scheduler::civil_from_days(d as i64);
            format!("{y}-{m:02}-{d:02}")
        }
    };

    let mut out = vec!["CHAT PEOPLE (Slack / Teams)".to_string()];
    let mut senders: BTreeMap<String, (String, usize, std::collections::BTreeSet<String>)> =
        BTreeMap::new();
    for m in &msgs {
        let key = if !m.from.is_empty() {
            m.from.clone()
        } else {
            m.email.clone()
        };
        let entry = senders
            .entry(key)
            .or_insert_with(|| (m.email.clone(), 0, std::collections::BTreeSet::new()));
        if entry.0.is_empty() && !m.email.is_empty() {
            entry.0 = m.email.clone();
        }
        entry.1 += 1;
        entry.2.insert(m.channel.clone());
    }
    for (name, (email, cnt, chans)) in senders.iter().take(40) {
        let ch_list: Vec<&str> = chans.iter().map(String::as_str).collect();
        let staff = if !resolved_domain.is_empty() && email.ends_with(&format!("@{resolved_domain}")) {
            " [staff]"
        } else {
            ""
        };
        out.push(format!(
            "{name}{} | {email} | #{}: {cnt} msgs",
            staff,
            ch_list.join(", #")
        ));
    }

    // Group repeated chat workflow discussions by channel + opening words.
    let mut by_topic: BTreeMap<String, Vec<&ChatMsg>> = BTreeMap::new();
    for m in &msgs {
        let prefix: String = m
            .body
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() > 2)
            .take(4)
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        if !prefix.is_empty() {
            by_topic
                .entry(format!("{}::{}", m.channel, prefix))
                .or_default()
                .push(m);
        }
    }
    let mut repeated: Vec<_> = by_topic.values().filter(|g| g.len() >= 2).collect();
    repeated.sort_by_key(|g| std::cmp::Reverse(g.len()));
    if !repeated.is_empty() {
        out.push("CHAT RECURRING WORKFLOW THREADS".to_string());
        for g in repeated.iter().take(15) {
            let ids: Vec<String> = g.iter().take(5).map(|m| m.id.clone()).collect();
            out.push(format!(
                "#{} x{} [{}]: {}",
                g[0].channel,
                g.len(),
                ids.join(", "),
                clip(&g[0].body, 180)
            ));
        }
    }

    out.push("CHAT MESSAGES".to_string());
    let step = (msgs.len() / SAMPLE_CHAT.max(1)).max(1);
    for m in msgs.iter().step_by(step).take(SAMPLE_CHAT) {
        let who = if m.email.is_empty() {
            m.from.clone()
        } else {
            format!("{} <{}>", m.from, m.email)
        };
        out.push(format!(
            "{} {} [{}] #{} {}: {}",
            m.id,
            date(m.day),
            m.platform,
            m.channel,
            who,
            clip(&m.body, 260)
        ));
    }
    (out, msgs.len(), resolved_domain)
}

fn shared_systems_digest(root: &Path, days: &mut HashMap<String, u64>) -> (Vec<String>, usize) {
    let systems = crate::pc_inventory::load_shared_systems(root);
    if systems.is_empty() {
        return (vec![], 0);
    }
    let mut out = vec!["SHARED DRIVE SYSTEMS OF RECORD".to_string()];
    for (i, s) in systems.iter().take(40).enumerate() {
        let id = format!("s{}", i + 1);
        days.insert(id.clone(), 0);
        let name = s["name"].as_str().unwrap_or("");
        let path = s["path"].as_str().unwrap_or("");
        let owners = s["owners"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        let rhythm = s["update_rhythm"].as_str().unwrap_or("active");
        let hint = s["row_hint"].as_str().unwrap_or("");
        out.push(format!(
            "{id}: \"{name}\" at {path} | owners: {} | update_rhythm: {rhythm} | {hint}",
            if owners.is_empty() { "unassigned" } else { &owners }
        ));
    }
    (out, systems.len())
}

/// 1 for a mailbox, 2 for a calendar, 3 for chat history (Slack/Teams), 0 for any other table.
fn kind_of(cols: &[String]) -> u8 {
    let has = |c: &str| cols.iter().any(|x| x == c);
    if has("from") && has("subject") {
        1
    } else if has("subject") && has("start") {
        2
    } else if has("from") && has("body") && (has("channel") || has("platform")) {
        3
    } else {
        0
    }
}

/// Reads what the box holds (imported mail, chat, calendars, company files, shared-drive systems, imported tables) into one bounded digest.
pub fn gather(cfg: &Config, root: &Path, domain: Option<&str>) -> Evidence {
    let all = imported(root);
    let pick = |k: u8| all.iter().filter(|(_, c, _)| kind_of(c) == k).map(|(s, _, _)| s.as_str()).collect::<Vec<_>>();
    let tables: Vec<_> = all.iter().filter(|(_, c, _)| kind_of(c) == 0).cloned().collect();
    let mut days = HashMap::new();
    let (mail, n_mail, mail_domain) = mail_digest(root, &pick(1), domain, &mut days);
    let dom_opt = if mail_domain.is_empty() { domain } else { Some(mail_domain.as_str()) };
    let (chat, n_chat, chat_domain) = chat_digest(root, &pick(3), dom_opt, &mut days);
    let final_domain = if !mail_domain.is_empty() { mail_domain } else { chat_domain };
    let (cal, n_cal) = calendar_digest(root, &pick(2), &mut days);
    let (files, n_files) = files_digest(cfg, root, &tables, &mut days);
    let (sys, n_sys) = shared_systems_digest(root, &mut days);
    let text = [mail, chat, cal, files, sys].concat().join("\n");
    Evidence { text, days, rows: n_mail + n_chat + n_cal + n_files + n_sys, domain: final_domain }
}

// ---------- the model's draft, checked against what was read ----------

const SYSTEM: &str = concat!(
    "You read a company's own mail, chat history (Slack/Teams), calendar, shared-drive systems of record and files and draw its first map for the owner. Everything must come from the evidence: ",
    "a person, client, tool, job, workflow or handoff that is not in it does not exist, so leave it out. Names are written as the evidence writes them.\n",
    "Reply with strictly valid JSON: {\"people\": [{\"name\", \"email\", \"role\", \"evidence\": [ids]}], ",
    "\"partners\": [{\"name\", \"kind\": \"client|supplier|other\", \"evidence\": [ids]}], \"tools\": [{\"name\", \"evidence\": [ids]}], ",
    "\"tasks\": [{\"what\", \"who\", \"every\": \"day|week|month|quarter|year|irregular\", \"evidence\": [ids]}], ",
    "\"workflows\": [{\"name\", \"trigger\", \"cadence\": \"day|week|month|quarter|year|irregular\", \"steps\": [{\"order\": 1, \"owner\", \"tool_or_app\", \"input\", \"output\", \"action\", \"evidence\": [ids]}], \"handoffs\": [{\"to\", \"condition\", \"evidence\": [ids]}]}], ",
    "\"handoffs\": [{\"from\", \"to\", \"condition\", \"evidence\": [ids]}]}\n",
    "- people: staff of THIS company only (they write from its own address or company chat, or are named as colleagues). Never a customer, supplier or other outside contact. ",
    "role is the job title when a signature, profile or announcement gives it; otherwise the job they clearly do, in one to three words; \"\" when nothing shows it.\n",
    "- partners: outside organizations or households the company deals with: clients (they buy), suppliers (they sell to it), other. One entry each, named as the evidence names them.\n",
    "- tools: software, services, or shared-drive spreadsheets/systems of record the staff use or mention, by name (not generic words like email or phone).\n",
    "- tasks: work that comes round again (the same job on a new day, week or month). what = a short plain sentence starting with a verb; who = a name from people, or \"\"; every = how often it comes round. ",
    "At least two different ids on different days. A one-off job is not a task.\n",
    "- workflows: multi-step processes shown in mail, Slack/Teams chat, shared-drive systems, or files (with ordered steps, owner role or person, tool_or_app, input, output, action). Include chat-only workflows too. Every step MUST cite at least one evidence id.\n",
    "- handoffs: edges where work passes from one role or workflow to another role or workflow (from, to, condition, evidence ids).\n",
    "- evidence = the ids the evidence shows (m12, ch3, c3, f2, s1, t1). Cite only ids you were shown."
);

/// "every week", "now and then": how often a job comes round, in words.
fn rhythm(every: &str) -> String {
    if EVERY[..5].contains(&every) { format!("every {every}") } else { "now and then".into() }
}

fn text(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").trim().to_string()
}

/// A name is in the evidence only as written (or "Last First" / the local part of an address): never as loose words.
/// A single word must be there `once` times: a first name alone is not enough to make a person.
fn grounded(hay: &str, name: &str, once: usize) -> bool {
    let n = words(name);
    let parts: Vec<&str> = n.split(' ').collect();
    let found = |p: &str| hay.matches(&format!(" {p} ")).count();
    match parts.len() {
        0 => false,
        1 => found(&n) >= once,
        2 => found(&n) > 0 || found(&format!("{} {}", parts[1], parts[0])) > 0,
        _ => found(&n) > 0,
    }
}

/// Keeps only what the evidence backs. `dropped` counts what was thrown away, so the card can be honest about it.
pub fn verify(draft: &Value, ev: &Evidence) -> Value {
    let hay = format!(" {} ", words(&ev.text));
    let raw = ev.text.to_lowercase();
    let known = |v: &Value| -> Vec<String> { v["evidence"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|i| ev.days.contains_key(*i)).map(String::from).collect() };
    let list = |k: &str| draft[k].as_array().cloned().unwrap_or_default();
    let (mut people, mut partners, mut tools, mut tasks, mut dropped) = (vec![], vec![], vec![], vec![], 0usize);
    let mut seen = std::collections::HashSet::new();
    for p in list("people").iter().take(80) {
        let (name, mut email) = (text(p, "name"), text(p, "email").to_lowercase());
        if !email.is_empty() && !raw.contains(&email) { email.clear(); }
        let outsider = !email.is_empty() && !ev.domain.is_empty() && !email.ends_with(&format!("@{}", ev.domain));
        // A name with neither an address nor a role is someone mentioned in a note, not a coworker.
        if name.is_empty() || !grounded(&hay, &name, 2) || outsider || (email.is_empty() && text(p, "role").is_empty()) || !seen.insert(words(&name)) { dropped += 1; continue; }
        people.push(json!({"name": name, "email": email, "role": clip(&text(p, "role"), 60), "evidence": known(p)}));
    }
    for p in list("partners").iter().take(100) {
        let (name, kind) = (text(p, "name"), text(p, "kind"));
        if name.is_empty() || !grounded(&hay, &name, 1) || seen.contains(&words(&name)) { dropped += 1; continue; }
        seen.insert(format!("partner {}", words(&name)));
        partners.push(json!({"name": name, "kind": if ["client", "supplier"].contains(&kind.as_str()) { kind } else { "other".into() }, "evidence": known(p)}));
    }
    for t in list("tools").iter().take(60) {
        let name = text(t, "name");
        if name.is_empty() || !grounded(&hay, &name, 1) || !seen.insert(format!("tool {}", words(&name))) { dropped += 1; continue; }
        tools.push(json!({"name": name, "evidence": known(t)}));
    }
    for t in list("tasks").iter().take(60) {
        let (what, ids) = (text(t, "what"), known(t));
        let when: std::collections::BTreeSet<u64> = ids.iter().map(|i| ev.days[i]).filter(|d| *d > 0).collect();
        let dated = ids.iter().filter(|i| ev.days[*i] > 0).count();
        let every = text(t, "every").to_lowercase();
        let who = text(t, "who");
        let who = people.iter().find(|p| words(p["name"].as_str().unwrap_or("")) == words(&who)).map_or(String::new(), |p| p["name"].as_str().unwrap_or("").to_string());
        if what.is_empty() || ids.len() < 2 || (dated >= 2 && when.len() < 2) || !seen.insert(format!("task {}", words(&what))) { dropped += 1; continue; }
        tasks.push(json!({"what": clip(&what, 140), "who": who, "every": if EVERY.contains(&every.as_str()) { every } else { "irregular".into() }, "evidence": ids}));
    }

    let resolve_owner = |raw_owner: &str| -> Option<String> {
        let ow = words(raw_owner);
        if ow.is_empty() { return Some(String::new()); }
        if let Some(p) = people.iter().find(|p| words(p["name"].as_str().unwrap_or("")) == ow || (!p["role"].as_str().unwrap_or("").is_empty() && words(p["role"].as_str().unwrap_or("")) == ow)) {
            return Some(if words(p["role"].as_str().unwrap_or("")) == ow { p["role"].as_str().unwrap_or("").to_string() } else { p["name"].as_str().unwrap_or("").to_string() });
        }
        if grounded(&hay, raw_owner, 1) { Some(clip(raw_owner, 80)) } else { None }
    };
    let resolve_tool = |raw_tool: &str| -> String {
        let tw = words(raw_tool);
        if tw.is_empty() { return String::new(); }
        if let Some(t) = tools.iter().find(|t| words(t["name"].as_str().unwrap_or("")) == tw) {
            return t["name"].as_str().unwrap_or("").to_string();
        }
        if grounded(&hay, raw_tool, 1) { clip(raw_tool, 80) } else { String::new() }
    };

    let mut workflows = vec![];
    for w in list("workflows").iter().take(40) {
        let name = text(w, "name");
        if name.is_empty() || !seen.insert(format!("workflow {}", words(&name))) { dropped += 1; continue; }
        let mut w_steps = vec![];
        for s in w["steps"].as_array().into_iter().flatten().take(32) {
            let ids = known(s);
            if ids.is_empty() { dropped += 1; continue; }
            let action = ["action", "what", "description"].iter().map(|k| text(s, k)).find(|x| !x.is_empty()).unwrap_or_default();
            let input = text(s, "input");
            let output = text(s, "output");
            if action.is_empty() && input.is_empty() && output.is_empty() { dropped += 1; continue; }
            let raw_owner = text(s, "owner");
            let Some(owner) = resolve_owner(&raw_owner) else { dropped += 1; continue; };
            let raw_tool = text(s, "tool_or_app");
            let tool_or_app = resolve_tool(&if raw_tool.is_empty() { text(s, "tool") } else { raw_tool });
            w_steps.push(json!({
                "order": w_steps.len() + 1,
                "owner": owner,
                "tool_or_app": tool_or_app,
                "input": clip(&input, 140),
                "output": clip(&output, 140),
                "action": clip(&action, 160),
                "evidence": ids,
            }));
        }
        if w_steps.is_empty() { dropped += 1; continue; }
        let cadence = {
            let c = text(w, "cadence").to_lowercase();
            let c = if c.is_empty() { text(w, "every").to_lowercase() } else { c };
            if EVERY.contains(&c.as_str()) { c } else { "irregular".into() }
        };
        let mut systems: Vec<String> = w_steps.iter().filter_map(|s| s["tool_or_app"].as_str().filter(|t| !t.is_empty()).map(String::from)).collect();
        for sys in w["systems"].as_array().into_iter().flatten() {
            if let Some(raw_sys) = sys.as_str() {
                let resolved = resolve_tool(raw_sys);
                if !resolved.is_empty() && !systems.iter().any(|x| words(x) == words(&resolved)) {
                    systems.push(resolved);
                }
            }
        }
        workflows.push(json!({
            "name": clip(&name, 140),
            "trigger": clip(&text(w, "trigger"), 160),
            "cadence": cadence,
            "steps": w_steps,
            "systems": systems,
            "handoffs": w["handoffs"],
        }));
    }

    let wf_names: Vec<String> = workflows.iter().filter_map(|w| w["name"].as_str().map(String::from)).collect();
    let grounded_endpoint = |ep: &str| -> bool {
        let ew = words(ep);
        !ew.is_empty() && (wf_names.iter().any(|n| words(n) == ew) || resolve_owner(ep).is_some() || grounded(&hay, ep, 1))
    };

    // Verify nested workflow handoffs as well as top-level handoffs.
    let mut handoffs = vec![];
    for w in &mut workflows {
        let mut w_handoffs = vec![];
        for h in w["handoffs"].as_array().into_iter().flatten().take(16) {
            let to = text(h, "to");
            let ids = known(h);
            if ids.is_empty() || !grounded_endpoint(&to) { dropped += 1; continue; }
            let cond = text(h, "condition");
            w_handoffs.push(json!({"to": clip(&to, 140), "condition": clip(&if cond.is_empty() { text(h, "when") } else { cond }, 160), "evidence": ids}));
        }
        w["handoffs"] = Value::Array(w_handoffs);
    }
    for h in list("handoffs").iter().take(60) {
        let (from, to) = (text(h, "from"), text(h, "to"));
        let ids = known(h);
        if ids.is_empty() || !grounded_endpoint(&from) || !grounded_endpoint(&to) || !seen.insert(format!("handoff {} -> {}", words(&from), words(&to))) {
            dropped += 1;
            continue;
        }
        let cond = {
            let c = text(h, "condition");
            if c.is_empty() { text(h, "when") } else { c }
        };
        handoffs.push(json!({"from": clip(&from, 140), "to": clip(&to, 140), "condition": clip(&cond, 160), "evidence": ids}));
    }

    json!({"people": people, "partners": partners, "tools": tools, "tasks": tasks, "workflows": workflows, "handoffs": handoffs, "dropped": dropped, "domain": ev.domain})
}

// ---------- the draft preset and its one card ----------

fn joined(v: &Value, k: &str, f: impl Fn(&Value) -> String) -> String {
    v[k].as_array().into_iter().flatten().map(f).collect::<Vec<_>>().join(", ")
}

/// The preset a yes applies: the company's directory with the people added, and company memory with the picture in it
/// (earlier map lines replaced, everything else kept).
pub fn draft(root: &Path, map: &Value, now: u64) -> Value {
    let dir_file = root.join("company/desk/directory.json");
    let mut directory: Vec<Value> = std::fs::read_to_string(dir_file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    for p in map["people"].as_array().into_iter().flatten() {
        let (id, email) = (crate::slugify(p["name"].as_str().unwrap_or("")), p["email"].as_str().unwrap_or(""));
        if !directory.iter().any(|e| e["id"] == id.as_str() || (!email.is_empty() && e["email"] == email)) {
            directory.push(json!({"id": id, "name": p["name"], "role": p["role"], "email": email, "area": "", "duties": []}));
        }
    }
    let mut entries: Vec<Value> = crate::company_db::load_company_memory(root).iter().filter(|e| !e.content.starts_with("[map] ")).map(|e| e.to_json()).collect();
    let mut add = |category: &str, content: String| {
        let n = entries.len();
        entries.push(json!({"id": format!("cmem-map-{n}"), "category": category, "scope": "company", "content": clip(&format!("[map] {content}"), 1990), "author_person_id": "default", "created_ms": now, "updated_ms": now}));
    };
    for p in map["people"].as_array().into_iter().flatten() {
        let (role, email) = (p["role"].as_str().unwrap_or(""), p["email"].as_str().unwrap_or(""));
        add("fact", format!("{}{}{}.", p["name"].as_str().unwrap_or(""), if role.is_empty() { " works here".to_string() } else { format!(" is the {role}") }, if email.is_empty() { String::new() } else { format!(" ({email})") }));
    }
    for kind in ["client", "supplier", "other"] {
        let names: Vec<&str> = map["partners"].as_array().into_iter().flatten().filter(|p| p["kind"] == kind).filter_map(|p| p["name"].as_str()).collect();
        for chunk in names.chunks(15) { add("fact", format!("{}: {}.", match kind { "client" => "Clients", "supplier" => "Suppliers", _ => "Others the company deals with" }, chunk.join(", "))); }
    }
    if !map["tools"].as_array().is_none_or(|t| t.is_empty()) { add("fact", format!("Tools in use: {}.", joined(map, "tools", |t| t["name"].as_str().unwrap_or("").to_string()))); }
    for t in map["tasks"].as_array().into_iter().flatten() {
        let who = t["who"].as_str().filter(|w| !w.is_empty()).map_or(String::new(), |w| format!("{w}: "));
        add("procedure", format!("{who}{} ({}).", t["what"].as_str().unwrap_or("").trim_end_matches('.'), rhythm(t["every"].as_str().unwrap_or(""))));
    }
    let workflows_json = crate::company_workflows::workflows_json_for_map_draft(root, map, now);
    json!({"ergon_preset": preset::VERSION, "name": "first-day map", "created_ms": now,
        "files": {"company/desk/directory.json": directory, "company/company_memory.json": {"entries": entries}, "company/workflows.json": workflows_json}})
}

fn steps_of(map: &Value, read: usize) -> (String, Vec<String>) {
    let n = |k: &str| map[k].as_array().map_or(0, Vec::len);
    let wf_note = if n("workflows") > 0 { format!(", {} workflows", n("workflows")) } else { String::new() };
    let summary = format!("I read {read} things (mail, chat, calendar, shared drives and files) and found {} people, {} clients and suppliers, {} tools{wf_note} and {} jobs that come round again.", n("people"), n("partners"), n("tools"), n("tasks"));
    let more = |k: &str, shown: usize| if n(k) > shown { format!(" and {} more", n(k) - shown) } else { String::new() };
    let mut steps = vec![];
    if n("people") > 0 { steps.push(format!("People: {}{}", map["people"].as_array().unwrap().iter().take(8).map(|p| format!("{}{}", p["name"].as_str().unwrap_or(""), p["role"].as_str().filter(|r| !r.is_empty()).map_or(String::new(), |r| format!(" ({r})")))).collect::<Vec<_>>().join(", "), more("people", 8))); }
    if n("partners") > 0 { steps.push(format!("Clients and suppliers: {}{}", map["partners"].as_array().unwrap().iter().take(8).filter_map(|p| p["name"].as_str()).collect::<Vec<_>>().join(", "), more("partners", 8))); }
    if n("tools") > 0 { steps.push(format!("Tools: {}", joined(map, "tools", |t| t["name"].as_str().unwrap_or("").to_string()))); }
    for t in map["tasks"].as_array().into_iter().flatten().take(6) {
        let when = rhythm(t["every"].as_str().unwrap_or(""));
        steps.push(format!("{}{}: {}{}", when[..1].to_uppercase(), &when[1..], t["who"].as_str().filter(|w| !w.is_empty()).map_or(String::new(), |w| format!("{w}, ")), t["what"].as_str().unwrap_or("")));
    }
    steps.push("Your people's own agents then offer each person a one-tap version of their own repeated jobs. Nothing is sent anywhere, and the old copies of the files are kept.".to_string());
    (summary, steps)
}

fn state_path(root: &Path) -> std::path::PathBuf {
    root.join("company/map.json")
}

/// Draws the picture (the model call is `ask`), checks it, and puts the one card in `person_dir`'s decisions.
fn run(root: &Path, person_dir: &Path, thread: &str, ev: &Evidence, ask: impl FnOnce(&[Value]) -> Result<(Value, Value), String>) -> Result<(String, String, Vec<String>), String> {
    if records::load_decisions(person_dir).iter().any(|d| d["kind"] == KIND && d["status"] == "pending") {
        return Err("a map of the company is already waiting for a yes on the Today list: answer that card first".into());
    }
    let started = std::time::Instant::now();
    let user_msg = if ev.domain.is_empty() {
        ev.text.clone()
    } else {
        format!("The company's own mail address ends in @{}.\n\n{}", ev.domain, ev.text)
    };
    let (reply, usage) = ask(&[json!({"role": "system", "content": SYSTEM}), json!({"role": "user", "content": user_msg})])?;
    let map = verify(&reply, ev);
    if ["people", "partners", "tools", "tasks", "workflows", "handoffs"].iter().all(|k| map[k].as_array().is_none_or(|a| a.is_empty())) {
        return Err("I read the mail, calendar and files but found nothing in them I could stand behind; more mail or files will help".into());
    }
    let now = now_millis();
    let (summary, steps) = steps_of(&map, ev.rows);
    let lines: Vec<Value> = steps.iter().enumerate().map(|(i, l)| json!({"id": format!("s{i}"), "text": l, "later": false})).collect();
    let id = records::add_decision_with(person_dir, KIND, &summary, None, thread, json!({
        "title": "Set up your company from what I read?", "yes": "Set it up", "no": "Not now", "steps": lines, "map": map}));
    let st = json!({"drafted_ms": now, "decision": id, "seconds": started.elapsed().as_secs(), "usage": usage, "read": ev.rows, "dropped": map["dropped"],
        "found": {"people": map["people"].as_array().map_or(0, Vec::len), "partners": map["partners"].as_array().map_or(0, Vec::len), "tools": map["tools"].as_array().map_or(0, Vec::len), "tasks": map["tasks"].as_array().map_or(0, Vec::len), "workflows": map["workflows"].as_array().map_or(0, Vec::len), "handoffs": map["handoffs"].as_array().map_or(0, Vec::len)}});
    let _ = crate::tools::atomic_write_bytes_with_mode(&state_path(root), st.to_string().as_bytes(), Some(0o600));
    Ok((id, summary, steps))
}

fn ask_model(cfg: &Config) -> impl FnOnce(&[Value]) -> Result<(Value, Value), String> + '_ {
    move |messages| {
        let (reply, u) = crate::call_model_with_usage(cfg, "ergon-company-map", messages)?;
        Ok((reply, json!({"prompt_tokens": u.prompt_tokens, "completion_tokens": u.completion_tokens, "model_ms": u.latency_ms})))
    }
}

/// The agent tool `map_company` (administrators): read what the box holds and park the first-day card.
pub fn request(cfg: &Config, root: &Path, person_id: &str, args: &Value) -> Result<String, String> {
    if !crate::auth::manages_company(root, person_id) {
        return Err("only an administrator can map the company".into());
    }
    let ev = gather(cfg, root, args["domain"].as_str());
    if ev.rows == 0 {
        return Err("there is nothing to read yet: bring in the mail and calendar first (a saved source of kind outlook, outlook_calendar, or an .mbox/.ics file), or put files in the company files".into());
    }
    let (id, summary, steps) = run(root, &cfg.data_dir, args["_thread"].as_str().unwrap_or(""), &ev, ask_model(cfg))?;
    let lines: Vec<String> = steps.iter().map(|s| format!("- {s}")).collect();
    Ok(format!("waiting for your approval (decision {id}): {summary} Nothing has changed yet; your person taps yes or no on their Today list. Checklist they see:\n{}", lines.join("\n")))
}

/// Day one with no one asking: once mail, calendar or files are on a company with no directory yet, the picture is drawn
/// and the card goes to the first administrator. Returns the notice to send. Tries at most three times, six hours apart.
pub fn first_day(cfg: &Config, root: &Path, admin_dir: &Path, now: u64) -> Option<(String, String)> {
    let st: Value = std::fs::read_to_string(state_path(root)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(json!({}));
    if st["drafted_ms"].is_u64() || st["tries"].as_u64().unwrap_or(0) >= 3 || now < st["last_try_ms"].as_u64().unwrap_or(0) + 6 * 3_600_000 || !cfg.model_configured() {
        return None;
    }
    let has_directory = std::fs::read_to_string(root.join("company/desk/directory.json")).is_ok_and(|t| t.trim().len() > 4);
    let read: usize = imported(root).iter().filter(|(_, c, _)| kind_of(c) > 0).map(|(_, _, n)| *n as usize).sum();
    let shared_sys = crate::pc_inventory::load_shared_systems(root).len();
    if has_directory || read + shared_sys + crate::shared_files::list(root, Role::Admin, "default", "").len() < MIN_ROWS {
        return None;
    }
    let tries = st["tries"].as_u64().unwrap_or(0) + 1;
    let _ = crate::tools::atomic_write_bytes_with_mode(&state_path(root), json!({"tries": tries, "last_try_ms": now}).to_string().as_bytes(), Some(0o600));
    let ev = gather(cfg, root, None);
    match run(root, admin_dir, "", &ev, ask_model(cfg)) {
        Ok((_, summary, _)) => Some(("I mapped your company from what I read".into(), summary)),
        Err(e) => { crate::logging::warn("ergon::company_map", &format!("first-day map did not work: {e}")); None }
    }
}

/// The yes or no on the card. `None` for any other decision.
pub fn settle(root_cfg: &Config, decision: &Value, approve: bool) -> Option<String> {
    if decision["kind"].as_str()? != KIND {
        return None;
    }
    if !approve {
        return Some("You said no. Nothing was changed; ask me to map your company whenever you like.".into());
    }
    // Drawn against the files as they are now, so a change made while the card waited is not written over.
    let (now, mut offered) = (now_millis(), 0);
    if let Err(e) = preset::apply(&root_cfg.data_dir, &draft(&root_cfg.data_dir, &decision["map"], now)) {
        return Some(format!("Approved, but nothing was changed: {e}"));
    }
    // Each person's own agent offers them their own repeated jobs as one tap; it is their yes, not the owner's.
    for p in PeopleState::load(root_cfg).people {
        for t in decision["map"]["tasks"].as_array().into_iter().flatten().filter(|t| !t["who"].as_str().unwrap_or("").is_empty() && words(t["who"].as_str().unwrap_or("")) == words(&p.name)) {
            let what = t["what"].as_str().unwrap_or("");
            upkeep::add_offer(&p, &root_cfg.person_config(&p).data_dir, json!({"kind": "repeat_task", "key": format!("map:{}", crate::slugify(what)), "template": what,
                "title": "Would this help? One tap for a job you do again and again", "detail": format!("I saw that you {} ({}). Make it one tap?", what.trim_end_matches('.').to_lowercase(), rhythm(t["every"].as_str().unwrap_or("")))}), now);
            offered += 1;
        }
    }
    let n = |k: &str| decision["map"][k].as_array().map_or(0, Vec::len);
    Some(format!("Done. {} people, {} clients and suppliers, {} tools and {} repeated jobs are in your company's records, and {offered} one-tap offers went to the people who do them. The earlier copies of the changed files are kept next to them.", n("people"), n("partners"), n("tools"), n("tasks")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(text: &str, ids: &[(&str, u64)]) -> Evidence {
        Evidence { text: text.into(), days: ids.iter().map(|(i, d)| (i.to_string(), *d)).collect(), rows: 3, domain: "acme.example".into() }
    }

    #[test]
    fn dates_and_subjects_are_read_the_way_mail_writes_them() {
        assert_eq!(day_of("2026-12-07T10:00:00Z"), day_of("Mon, 7 Dec 2026 10:00:00 -0500"));
        assert_eq!(day_of("2026-12-08T00:00:00Z") - day_of("2026-12-07"), 1);
        assert_eq!(day_of("sometime"), 0);
        assert_eq!(topic("Re: Re: Restock list - Nov 14"), topic("Restock list - Dec 5"));
        assert!(lines_of("<html><style>p{}</style><body><p>Hi Ana</p><div>Pat Owner<br>Owner</div><p>On Mon, Pat wrote:</p>> old</body>").join("|").starts_with("Hi Ana|Pat Owner|Owner"));
        assert_eq!(who("\"Ana Brandt\" <Ana@Acme.example>"), ("Ana Brandt".into(), "ana@acme.example".into()));
    }

    #[test]
    fn only_what_the_evidence_backs_survives_the_check() {
        let e = ev("m1 Ana Brandt <ana@acme.example> signs: Ana Brandt / Office manager. m2 Sam Cole <sam@elm.example> of Elm Dental asks about the crown. QuickBooks invoice reminder. Brandt Ana", &[("m1", 100), ("m2", 101), ("m3", 102)]);
        let draft = json!({
            "people": [{"name": "Ana Brandt", "email": "ana@acme.example", "role": "Office manager", "evidence": ["m1", "m99"]},
                       {"name": "Ana Okafor", "role": "Billing"}, {"name": "Sam Cole", "email": "sam@elm.example"}, {"name": "ana brandt"}, {"name": "Brandt"}],
            "partners": [{"name": "Elm Dental", "kind": "client"}, {"name": "Moon Dental", "kind": "client"}],
            "tools": [{"name": "QuickBooks"}, {"name": "Salesforce"}],
            "tasks": [{"what": "Send the invoice reminder", "who": "Ana Brandt", "every": "weekly", "evidence": ["m1", "m2"]},
                      {"what": "One-off thing", "evidence": ["m1"]}, {"what": "Same day twice", "evidence": ["m1", "m1"]}]});
        let v = verify(&draft, &e);
        assert_eq!(v["people"].as_array().unwrap().len(), 1, "invented, outside and repeated people are dropped: {v}");
        assert_eq!(v["people"][0]["evidence"], json!(["m1"]), "an id never shown is dropped");
        assert_eq!(v["partners"].as_array().unwrap().len(), 1);
        assert_eq!(v["tools"][0]["name"], "QuickBooks");
        assert_eq!(v["tasks"].as_array().unwrap().len(), 1);
        assert_eq!((v["tasks"][0]["who"].as_str(), v["tasks"][0]["every"].as_str()), (Some("Ana Brandt"), Some("irregular")));
        assert_eq!(v["dropped"], 8, "a name with no address and no role ('Brandt' in a note) is no coworker");
    }

    #[test]
    fn the_draft_adds_to_what_the_company_has_and_replaces_only_its_own_lines() {
        let root = std::env::temp_dir().join(format!("ergon-map-draft-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("company/desk")).unwrap();
        std::fs::write(root.join("company/desk/directory.json"), r#"[{"id":"ana-brandt","name":"Ana Brandt","role":"Owner","email":"a@acme.example","area":"all","duties":["quote"]}]"#).unwrap();
        let map = json!({"people": [{"name": "Ana Brandt", "role": "Office manager", "email": "ana@acme.example"}, {"name": "Sam Cole", "role": "Installer", "email": ""}],
            "partners": [{"name": "Elm Dental", "kind": "client"}], "tools": [{"name": "QuickBooks"}], "tasks": [{"what": "Send the invoice reminder", "who": "Ana Brandt", "every": "week"}]});
        let first = draft(&root, &map, 1);
        let dir = first["files"]["company/desk/directory.json"].as_array().unwrap();
        assert_eq!(dir.len(), 2);
        assert_eq!(dir[0]["role"], "Owner", "what the company already has is not changed");
        preset::apply(&root, &first).unwrap();
        let again = draft(&root, &map, 2);
        let lines = |p: &Value| p["files"]["company/company_memory.json"]["entries"].as_array().unwrap().iter().filter(|e| e["content"].as_str().unwrap().starts_with("[map] ")).count();
        assert_eq!((lines(&first), lines(&again)), (5, 5), "a second map replaces the first one's lines instead of piling up");
        assert_eq!(preset::preview(&root, &again).unwrap().iter().filter(|(_, s)| *s == "changed").count(), 1, "only the memory lines moved");
    }

    #[test]
    fn verify_drops_workflows_and_handoffs_without_evidence_or_with_invented_owners() {
        let e = ev("m1 Ana Brandt <ana@acme.example> signs: Ana Brandt / Office manager. f1 Patient Check: Office manager uses Dentrix and hands off to Front desk. m2 Vik Cole <vik@acme.example> Front desk.", &[("m1", 100), ("m2", 101), ("f1", 0)]);
        let draft = json!({
            "people": [{"name": "Ana Brandt", "email": "ana@acme.example", "role": "Office manager", "evidence": ["m1"]},
                       {"name": "Vik Cole", "email": "vik@acme.example", "role": "Front desk", "evidence": ["m2"]}],
            "tools": [{"name": "Dentrix", "evidence": ["f1"]}],
            "workflows": [
                {"name": "Patient Check", "cadence": "day", "steps": [
                    {"order": 1, "owner": "Office manager", "tool_or_app": "Dentrix", "action": "Export schedule", "evidence": ["f1"]},
                    {"order": 2, "owner": "Ghost Person", "tool_or_app": "FakeApp", "action": "Should drop", "evidence": ["f1"]},
                    {"order": 3, "owner": "Front desk", "action": "No evidence step", "evidence": []}
                ]},
                {"name": "Invented Workflow", "steps": [{"order": 1, "owner": "Office manager", "action": "Unverified", "evidence": ["m999"]}]}
            ],
            "handoffs": [
                {"from": "Office manager", "to": "Front desk", "condition": "after export", "evidence": ["f1"]},
                {"from": "Office manager", "to": "Ghost Role", "condition": "bad", "evidence": ["f1"]},
                {"from": "Front desk", "to": "Office manager", "condition": "no ev", "evidence": []}
            ]
        });
        let v = verify(&draft, &e);
        assert_eq!(v["workflows"].as_array().unwrap().len(), 1);
        assert_eq!(v["workflows"][0]["steps"].as_array().unwrap().len(), 1);
        assert_eq!(v["handoffs"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_one_line_signature_and_a_welcome_note_reach_the_model_even_in_a_big_mailbox() {
        let root = std::env::temp_dir().join(format!("ergon-map-sig-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("workspace")).unwrap();
        let cfg = Config { data_dir: root.clone(), workspace_dir: root.join("workspace"), memory_path: root.join("memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
        let at = |i: usize| format!("2026-{:02}-{:02}T09:00:00Z", 1 + i / 28, 1 + i % 28);
        let mut rows: Vec<Value> = (0..150).map(|i| json!([format!("id{i}"), "Ana Brandt <ana@acme.example>", "pat@acme.example", "", at(i), format!("Note {i}"), "Short one.\nAna", "no", ""])).collect();
        rows.push(json!(["r1", "Rosa Tran <rosa@acme.example>", "pat@acme.example", "", at(60), "Draft", "Draft is ready.\nRosa Tran, Associate", "no", ""]));
        rows.push(json!(["w1", "Pat Owner <pat@acme.example>", "ana@acme.example", "", at(71), "Hello all", "Please welcome Hana Novak as our new Receptionist.", "no", ""]));
        rows.push(json!(["r2", "Rosa Tran <rosa@acme.example>", "pat@acme.example", "", at(140), "Again", "More.\nRosa", "no", ""]));
        crate::import::import_records(&cfg, &root, Role::Admin, "default", &json!({"source": "mail", "columns": ["id", "from", "to", "cc", "date", "subject", "body", "attachments", "from_name"], "rows": rows})).unwrap();
        let text = gather(&cfg, &root, None).text;
        assert!(text.contains("signs: Rosa Tran, Associate"), "{text}");
        assert!(text.contains("Please welcome Hana Novak as our new Receptionist"), "{text}");
    }

    #[test]
    fn from_mail_and_files_to_one_card_and_a_yes_that_sets_the_company_up() {
        let root = std::env::temp_dir().join(format!("ergon-map-flow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("workspace")).unwrap();
        let cfg = Config { data_dir: root.clone(), workspace_dir: root.join("workspace"), memory_path: root.join("memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
        std::fs::write(root.join("people.json"), r#"{"people":[{"id":"ana","name":"Ana Brandt","role":"office"}]}"#).unwrap();
        let rows: Vec<Value> = (0..6).map(|i| json!([format!("id{i}"), "Ana Brandt <ana@acme.example>", "pat@acme.example", "", format!("2026-11-{:02}T09:00:00Z", 6 + 7 * (i % 4)), "Restock list - week of Nov", "Here is the restock list.\nAna Brandt\nOffice manager", "no", ""])).collect();
        crate::import::import_records(&cfg, &root, Role::Admin, "default", &json!({"source": "mail", "columns": ["id", "from", "to", "cc", "date", "subject", "body", "attachments", "from_name"], "rows": rows})).unwrap();
        crate::shared_files::write(&root, Role::Admin, "default", "team.md", b"Team: Ana Brandt (Office manager) keeps the books in QuickBooks.", None).unwrap();

        let ev = gather(&cfg, &root, None);
        assert_eq!(ev.domain, "acme.example");
        assert!(ev.text.contains("[staff]") && ev.text.contains("signs: Ana Brandt / Office manager") && ev.text.contains("SUBJECTS THAT COME ROUND AGAIN"), "{}", ev.text);
        let ids: Vec<String> = ev.days.keys().cloned().collect();
        let canned = json!({"people": [{"name": "Ana Brandt", "email": "ana@acme.example", "role": "Office manager", "evidence": ["m1"]}, {"name": "Zed Invented"}],
            "tools": [{"name": "QuickBooks", "evidence": ["f1"]}],
            "tasks": [{"what": "Make the restock list", "who": "Ana Brandt", "every": "week", "evidence": ["m1", "m2", "m3"]}]});
        let pdir = root.join("people/boss");
        let (id, summary, steps) = run(&root, &pdir, "", &ev, |msgs| { assert!(msgs[1]["content"].as_str().unwrap().contains("@acme.example")); Ok((canned, json!({}))) }).unwrap_or_else(|e| panic!("{e} {ids:?}"));
        assert!(summary.contains("1 people") && summary.contains("1 jobs"), "{summary}");
        assert!(steps.iter().any(|s| s.starts_with("People: Ana Brandt (Office manager)")) && !steps.iter().any(|s| s.contains("Zed")));
        let held = records::load_decisions(&pdir).into_iter().find(|d| d["id"] == id.as_str()).unwrap();
        assert!(!root.join("company/desk/directory.json").exists(), "nothing changes before the yes");
        assert!(run(&root, &pdir, "", &ev, |_| Ok((json!({}), json!({})))).unwrap_err().contains("already waiting"), "one card at a time");

        assert!(settle(&cfg, &held, false).unwrap().contains("Nothing was changed") && !root.join("company/desk/directory.json").exists());
        let done = settle(&cfg, &held, true).unwrap();
        assert!(done.contains("1 people") && done.contains("1 one-tap offers"), "{done}");
        assert!(std::fs::read_to_string(root.join("company/desk/directory.json")).unwrap().contains("Office manager"));
        let memory: Vec<String> = crate::company_db::load_company_memory(&root).into_iter().map(|e| e.content).filter(|c| c.starts_with("[map]")).collect();
        assert!(memory.iter().any(|m| m.contains("Ana Brandt is the Office manager")) && memory.iter().any(|m| m.contains("Ana Brandt: Make the restock list (every week)")), "{memory:?}");
        let offers = records::load_offers(&root.join("people/ana"));
        assert_eq!(offers[0]["kind"], "repeat_task");
        assert_eq!(offers[0]["template"], "Make the restock list");
        assert!(settle(&cfg, &json!({"kind": "site_publish"}), true).is_none());
    }
}
