//! The company word list for speech. Speech-to-text hears names it has never seen as the nearest ordinary words
//! ("Okafor" becomes "Alkafer", "line K" becomes "online K"). The list fills itself from what the company already
//! keeps (people, clients, the warehouse board and job records, imported records) and `correct` snaps near-misses
//! in a transcript back to those names. Nothing is configured by hand, so it grows as the company data grows.

use crate::{Config, PeopleState};
use serde_json::Value;
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const LINES: &str = "ABCDEFGHIJKLMNOPQRS";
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
    let mut raw: Vec<String> = people.people.iter().map(|p| p.name.clone()).collect();
    raw.extend(crate::records::load_clients_store(&cfg.data_dir).clients.into_iter().map(|c| c.name));
    raw.extend(crate::desk::board::names(cfg));
    raw.extend(imported_names(cfg));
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
    fn a_known_name_is_not_taken_for_a_line() {
        assert_eq!(correct("Ask Lina about it.", &["Lina Ortiz".to_string()]), "Ask Lina about it.");
    }
}
