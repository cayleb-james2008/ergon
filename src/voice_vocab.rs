//! The company word list for speech. Speech-to-text hears names it has never seen as the nearest ordinary words
//! ("Okafor" becomes "Alkafer", "line K" becomes "online K"). The list fills itself from what the company already
//! keeps (people, clients, the warehouse board and job records, imported records) and `correct` snaps near-misses
//! in a transcript back to those names. Nothing is configured by hand, so it grows as the company data grows.

use crate::{Config, PeopleState};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const LINES: &str = "ABCDEFGHIJKLMNOPQRS";
/// Words every company says out loud that the recognizer has never seen ("Ergon" comes back as "Aragon" or "Argon").
const PRODUCT_TERMS: &[&str] = &["Ergon"];
const MAX_TERMS: usize = 2000;
const ROWS_PER_SOURCE: usize = 500;
/// Columns of imported records that hold names people say out loud.
const NAME_COLUMNS: &[&str] = &["name", "customer", "client", "company", "contact", "job", "project", "vendor", "supplier"];
/// Ordinary words that show up inside company names or sound like names; never snapped.
const COMMON: &[&str] = &[
    "about", "after", "again", "board", "builders", "building", "buildings", "business", "church", "clinic", "company", "construction", "credit", "dental", "design", "designs",
    "estimate", "estimates", "group", "hotel", "industries", "kitchen", "kitchens", "library", "office", "offices", "order", "orders", "partners", "people", "price", "project",
    "right", "school", "services", "solutions", "supply", "table", "today", "union", "which", "where", "there", "their", "these", "those", "would", "could", "should", "other",
    "line", "lines", "jobs", "hold", "running", "waiting", "customer", "change", "changes", "request", "requests", "manufacturer", "summary", "reply", "draft", "friday", "monday",
    "tuesday", "wednesday", "thursday", "saturday", "sunday", "week", "this", "that", "them", "then", "than", "what", "when", "with", "from", "have", "show", "send", "down",
];

fn is_common(w: &str) -> bool {
    COMMON.contains(&w)
}

type Cache = Mutex<Option<(PathBuf, Instant, Vec<String>)>>;
static CACHE: Cache = Mutex::new(None);

/// Everything the company has named, deduplicated. Rebuilt at most once a minute.
pub fn terms(cfg: &Config, people: &PeopleState) -> Vec<String> {
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((dir, at, t)) = cache.as_ref() {
        if *dir == cfg.data_dir && at.elapsed() < Duration::from_secs(60) {
            return t.clone();
        }
    }
    let mut raw: Vec<String> = PRODUCT_TERMS.iter().map(|t| t.to_string()).collect();
    raw.extend(people.people.iter().map(|p| p.name.clone()));
    raw.extend(crate::records::load_clients_store(&cfg.data_dir).clients.into_iter().map(|c| c.name));
    raw.extend(crate::desk::board::names(cfg));
    raw.extend(imported_names(cfg));
    raw.extend(learned(&cfg.data_dir).into_iter().map(|(_, w)| w));
    let mut seen = BTreeSet::new();
    let t: Vec<String> = raw
        .into_iter()
        .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|t| t.chars().count() >= 3 && t.chars().count() <= 60 && t.chars().any(char::is_alphabetic) && seen.insert(t.to_lowercase()))
        .take(MAX_TERMS)
        .collect();
    *cache = Some((cfg.data_dir.clone(), Instant::now(), t.clone()));
    t
}

// ---------- words the agent adds ----------

const MAX_LEARNED: usize = 500;

fn learned_path(root: &std::path::Path) -> PathBuf {
    crate::company_db::company_dir(root).join("voice_words.json")
}

fn load_learned(root: &std::path::Path) -> Vec<Value> {
    std::fs::read(learned_path(root)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| v["words"].as_array().cloned()).unwrap_or_default()
}

/// (what speech-to-text heard, the word it should have been). `heard` is empty when only the word was added.
pub fn learned(root: &std::path::Path) -> Vec<(String, String)> {
    load_learned(root).iter().flat_map(|w| {
        let word = w["word"].as_str().unwrap_or("").to_string();
        let heard = w["heard"].as_array().into_iter().flatten().filter_map(|h| h.as_str()).map(String::from).collect::<Vec<_>>();
        let mut v: Vec<(String, String)> = heard.into_iter().map(|h| (h, word.clone())).collect();
        v.push((String::new(), word));
        v
    }).collect()
}

/// The `voice_words` tool: add a name or term the voice should know, optionally with how it was mis-heard, so the
/// next call gets it right. `list` shows them; `remove` deletes one (the person who added it, or an administrator).
/// A name or term worth teaching the voice call: a few words, capitalised unless a person corrected it, no addresses or code.
fn looks_like_a_name(word: &str, corrected: bool) -> bool {
    const COMMON: &[&str] = &["the", "and", "for", "with", "this", "that", "from", "customer", "job", "order", "school", "company", "team", "staff", "name", "none", "null", "test"];
    let parts: Vec<&str> = word.split_whitespace().collect();
    !parts.is_empty()
        && parts.len() <= 4
        && !word.contains(|c: char| "@/\\:;<>{}[]=|#$%^*~`\"".contains(c))
        && !word.to_ascii_lowercase().contains("http")
        && word.chars().any(char::is_alphabetic)
        && !COMMON.contains(&word.to_ascii_lowercase().as_str())
        && (corrected || parts.iter().all(|p| p.chars().next().is_some_and(|c| c.is_uppercase() || c.is_ascii_digit())))
}

pub fn run(root: &std::path::Path, who: &str, is_admin: bool, args: &Value) -> Result<String, String> {
    let clean = |k: &str| -> Result<String, String> {
        let t = args[k].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
        if t.chars().any(char::is_control) || t.chars().count() > 60 { Err(format!("{k} must be at most 60 characters")) } else { Ok(t) }
    };
    lock_file!(learned_path(root));
    let mut words = load_learned(root);
    let action = args["action"].as_str().unwrap_or("list");
    let word = clean("word")?;
    match action {
        "list" => return Ok(json!({"ok": true, "words": words}).to_string()),
        "add" | "remove" if word.chars().count() < 3 => return Err("word is required (at least 3 characters)".into()),
        "add" => {
            let heard = clean("heard")?;
            if !looks_like_a_name(&word, !heard.is_empty()) {
                return Err("add real names and terms only, as they are written (like \"Okafor Kitchen\"): not sentences, addresses, numbers or generic words".into());
            }
            let i = words.iter().position(|w| w["word"].as_str().is_some_and(|x| x.eq_ignore_ascii_case(&word)));
            if i.is_none() && words.len() >= MAX_LEARNED {
                return Err(format!("the word list is full ({MAX_LEARNED} words); remove some first"));
            }
            let i = i.unwrap_or_else(|| { words.push(json!({"word": word, "heard": [], "by": who, "ms": crate::records::now_millis()})); words.len() - 1 });
            words[i]["word"] = json!(word);
            if !heard.is_empty() && !words[i]["heard"].as_array().is_some_and(|h| h.iter().any(|x| x.as_str().is_some_and(|x| x.eq_ignore_ascii_case(&heard)))) {
                words[i]["heard"].as_array_mut().map(|h| h.push(json!(heard)));
            }
        }
        "remove" => {
            let before = words.len();
            words.retain(|w| !(w["word"].as_str().is_some_and(|x| x.eq_ignore_ascii_case(&word)) && (is_admin || w["by"].as_str() == Some(who))));
            if words.len() == before {
                return Err("no such word, or it was added by someone else".into());
            }
        }
        _ => return Err("action must be add, remove or list".into()),
    }
    let bytes = json!({"words": words}).to_string();
    crate::tools::atomic_write_bytes_with_mode(&learned_path(root), bytes.as_bytes(), Some(0o600)).map_err(|e| format!("save word list: {e}"))?;
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    Ok(json!({"ok": true, "words": words.len()}).to_string())
}

/// Replaces phrases that were mis-heard before and corrected by someone, ahead of the fuzzy matching.
pub fn apply_learned(text: &str, learned: &[(String, String)]) -> String {
    let toks = split(text);
    let (mut out, mut i) = (String::new(), 0);
    while i < toks.len() {
        let hit = (1..=3).rev().filter(|n| i + n <= toks.len()).find_map(|n| {
            let cand = key(&toks[i..i + n].iter().map(|t| t.core.as_str()).collect::<String>());
            learned.iter().find(|(h, _)| !h.is_empty() && key(h) == cand).map(|(_, w)| (n, w.clone()))
        });
        let (n, word) = hit.unwrap_or((1, toks[i].core.clone()));
        if !out.is_empty() { out.push(' '); }
        out.push_str(&toks[i].pre);
        out.push_str(&word);
        out.push_str(&toks[i + n - 1].post);
        i += n;
    }
    out
}

fn imported_names(cfg: &Config) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(crate::import::dir(&cfg.data_dir)) else { return out };
    for e in rd.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "jsonl")) {
        let Ok(f) = std::fs::File::open(e.path()) else { continue };
        for line in BufReader::new(f).lines().map_while(Result::ok).take(ROWS_PER_SOURCE) {
            if let Ok(Value::Object(o)) = serde_json::from_str::<Value>(&line) {
                for (k, v) in &o {
                    let k = k.to_lowercase();
                    if let (true, Some(s)) = (NAME_COLUMNS.iter().any(|n| k.contains(n)), v.as_str()) {
                        out.push(s.to_string());
                    }
                }
            }
        }
    }
    out
}

fn key(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A rough sound of a word: vowels drop out and look-alike consonants share a class.
fn skeleton(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let class = match c {
            'b' | 'p' | 'f' | 'v' => '1',
            'c' | 'g' | 'j' | 'k' | 'q' | 's' | 'x' | 'z' => '2',
            'd' | 't' => '3',
            'l' => '4',
            'm' | 'n' => '5',
            'r' => '6',
            _ => continue,
        };
        if !out.ends_with(class) {
            out.push(class);
        }
    }
    out
}

fn lev(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i];
        for j in 1..=b.len() {
            cur.push((prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + usize::from(a[i - 1] != b[j - 1])));
        }
        prev = cur;
    }
    prev[b.len()]
}

fn is_vowel(c: char) -> bool {
    "aeiou".contains(c)
}

struct Tok {
    pre: String,
    core: String,
    post: String,
}

fn split(text: &str) -> Vec<Tok> {
    text.split_whitespace()
        .map(|w| {
            let start = w.find(char::is_alphanumeric).unwrap_or(w.len());
            let end = w.rfind(char::is_alphanumeric).map_or(start, |i| i + w[i..].chars().next().map_or(1, char::len_utf8));
            // "Ergon's" is the name plus a possessive: keep the 's out of the name so a snapped name keeps it.
            let end = end - ["'s", "\u{2019}s"].iter().find(|p| w[start..end].ends_with(**p)).map_or(0, |p| p.len());
            Tok { pre: w[..start].to_string(), core: w[start..end].to_string(), post: w[end..].to_string() }
        })
        .collect()
}

fn letter_of_line(t: &str) -> Option<char> {
    let mut cs = t.chars();
    let c = cs.next()?.to_ascii_uppercase();
    (cs.next().is_none() && LINES.contains(c)).then_some(c)
}

/// The line a mis-heard token stands for: "lina" is line A, "linus" is line S.
fn heard_line(low: &str) -> Option<char> {
    let rest = low.strip_prefix("lin")?;
    let mut cs = rest.chars();
    match (cs.next()?, cs.next(), cs.next()) {
        ('a', None, _) => Some('A'),
        ('u', Some(l), None) => letter_of_line(&l.to_string()),
        _ => None,
    }
}

/// Snaps near-misses in a transcript back to the company's own names. Text with nothing close is returned as it came.
pub fn correct(text: &str, terms: &[String]) -> String {
    // (match key, sound, what to write)
    let mut entries: Vec<(String, String, String)> = Vec::new();
    for t in terms {
        let k = key(t);
        if k.len() >= 4 {
            entries.push((k.clone(), skeleton(&k), t.clone()));
        }
        let words: Vec<&str> = t.split_whitespace().collect();
        if words.len() > 1 {
            for w in words.into_iter().filter(|w| w.chars().next().is_some_and(char::is_uppercase)) {
                let wk = key(w);
                if wk.len() >= 5 && !is_common(&wk) {
                    entries.push((wk.clone(), skeleton(&wk), w.trim_matches(|c: char| !c.is_alphanumeric()).to_string()));
                }
            }
        }
    }
    let toks = split(text);
    let mut out = String::new();
    let mut i = 0;
    while i < toks.len() {
        let low = toks[i].core.to_lowercase();
        let mut replaced: Option<(usize, String)> = None;
        // Lines A to S are always known: "online K" and "line k" are line K.
        let next_line = toks.get(i + 1).and_then(|t| letter_of_line(&t.core));
        if let (true, Some(l)) = (low == "online" || low == "line", next_line) {
            replaced = Some((2, format!("line {l}")));
        } else if let Some(l) = heard_line(&low).filter(|_| !terms.iter().any(|t| t.split_whitespace().any(|w| key(w) == low))) {
            replaced = Some((1, format!("line {l}")));
        }
        for n in (1..=3).rev().filter(|n| replaced.is_none() && i + n <= toks.len()) {
            let cand = key(&toks[i..i + n].iter().map(|t| t.core.as_str()).collect::<String>());
            if cand.len() < 4 || (n == 1 && is_common(&cand)) || entries.iter().any(|(k, _, d)| *k == cand && *d == toks[i..i + n].iter().map(|t| t.core.as_str()).collect::<Vec<_>>().join(" ")) {
                continue;
            }
            let sk = skeleton(&cand);
            let best = entries
                .iter()
                .filter(|(k, s, _)| {
                    let first_ok = cand.chars().next() == k.chars().next() || cand.chars().next().is_some_and(is_vowel) && k.chars().next().is_some_and(is_vowel);
                    k.len() >= 5 && (*k == cand || (first_ok && !sk.is_empty() && lev(s, &sk) <= 1 && lev(k, &cand) <= k.len() / 2))
                })
                .min_by_key(|(k, _, _)| lev(k, &cand));
            if let Some((_, _, d)) = best {
                replaced = Some((n, d.clone()));
                break;
            }
        }
        let (n, word) = replaced.unwrap_or((1, toks[i].core.clone()));
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&toks[i].pre);
        out.push_str(&word);
        out.push_str(&toks[i + n - 1].post);
        i += n;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_names_are_welcome_and_junk_is_not() {
        for ok in ["Maple Street School", "Okafor Kitchen", "Delgado", "3M Safety"] {
            assert!(looks_like_a_name(ok, false), "{ok}");
        }
        assert!(looks_like_a_name("alkafer kitchen", true), "a person's correction is trusted");
        for bad in ["the", "customer", "pat@example.com", "C:\\work\\a.csv", "https://x.example", "2026-12-15", "please send the crew a note about friday", "{\"a\": 1}", "maple school"] {
            assert!(!looks_like_a_name(bad, false), "{bad}");
        }
    }

    fn names() -> Vec<String> {
        ["Okafor Kitchen", "Lindqvist Construction", "Henderson Builders", "Harbor Dental", "Theo Marsh", "Delgado"].map(String::from).to_vec()
    }

    #[test]
    fn mis_heard_names_snap_to_the_company_list() {
        let t = names();
        assert_eq!(correct("What is waiting on a manufacturer change for the Alkafer kitchen?", &t), "What is waiting on a manufacturer change for the Okafor Kitchen?");
        assert_eq!(correct("Draft a reply to Lindpist Construction.", &t), "Draft a reply to Lindqvist Construction.");
        assert_eq!(correct("Show me the estimate for Henderson builders.", &t), "Show me the estimate for Henderson Builders.");
    }

    #[test]
    fn lines_a_to_s_are_always_known() {
        assert_eq!(correct("What is online K right now?", &[]), "What is line K right now?");
        assert_eq!(correct("How many ship from Lina to Linus on Friday?", &[]), "How many ship from line A to line S on Friday?");
        assert_eq!(correct("Is the line m down?", &[]), "Is the line M down?");
    }

    #[test]
    fn ordinary_speech_is_left_alone() {
        let t = names();
        for q in ["What kind of jobs are on hold?", "Which jobs are running on line C today?", "Put the Delgado job on hold until the countertop arrives.", "Did the Patel remodel order go out yet?", "Send me a summary of today's jobs and what needs my yes.", "Which estimates are still waiting on a price from the manufacturer?", "Is this link broken?"] {
            assert_eq!(correct(q, &t), q, "{q}");
        }
    }

    #[test]
    fn real_speech_model_slips_are_fixed() {
        // Word for word what Parakeet TDT v3 returned for spoken test questions (scripts/voice_accuracy.py).
        let t = names();
        assert_eq!(correct("What is online K right now?", &t), "What is line K right now?");
        assert_eq!(correct("How many cabinets ship from Lina to Linus on Friday?", &t), "How many cabinets ship from line A to line S on Friday?");
        assert_eq!(correct("What is waiting on a manufacturer change for the Alkafer kitchen?", &t), "What is waiting on a manufacturer change for the Okafor Kitchen?");
        assert_eq!(correct("Show me the estimate for Henderson builders.", &t), "Show me the estimate for Henderson Builders.");
    }

    #[test]
    fn words_the_agent_adds_are_remembered_and_corrections_stick() {
        let dir = std::env::temp_dir().join(format!("ergon-vocab-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(crate::company_db::company_dir(&dir)).unwrap();
        run(&dir, "theo", false, &json!({"action": "add", "word": "Zielinski Millwork", "heard": "zelinski mill work"})).unwrap();
        let l = learned(&dir);
        assert_eq!(apply_learned("Is the zelinski mill work order ready?", &l), "Is the Zielinski Millwork order ready?");
        assert!(run(&dir, "ruth", false, &json!({"action": "remove", "word": "zielinski millwork"})).is_err());
        assert!(run(&dir, "ruth", true, &json!({"action": "remove", "word": "zielinski millwork"})).is_ok());
        assert!(learned(&dir).is_empty());
        assert!(run(&dir, "theo", false, &json!({"action": "add", "word": "x"})).is_err());
    }

    #[test]
    fn the_product_name_is_found_when_it_is_mis_heard() {
        let t = vec!["Ergon".to_string()];
        assert_eq!(correct("Ask Aragon to run it.", &t), "Ask Ergon to run it.");
        assert_eq!(correct("Is Argon's shared folder ready?", &t), "Is Ergon's shared folder ready?");
        assert_eq!(correct("Open the Ergon\u{2019}s inbox, Ergan.", &t), "Open the Ergon\u{2019}s inbox, Ergon.");
        assert_eq!(correct("It was urgent, and the order is fine.", &t), "It was urgent, and the order is fine.");
    }

    #[test]
    fn a_known_name_is_not_taken_for_a_line() {
        assert_eq!(correct("Ask Lina about it.", &["Lina Ortiz".to_string()]), "Ask Lina about it.");
    }
}
