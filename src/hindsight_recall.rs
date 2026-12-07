//! Hindsight's recall pipeline on Ergon's local bank, ported from its source (`engine/search`):
//! four arms (meaning, words, graph, time), each returning only what it actually matched, fused by
//! plain reciprocal-rank fusion, then nudged by recency, time-of-question and proof count.
//!
//! Not ported, and why: the cross-encoder rerank (needs a model; Hindsight's own slim build skips it
//! the same way, seeding the base score from the fusion rank) and causal links (an LLM writes them).

use crate::hindsight_memory::{cosine_sim, embed_256d, tokenize, HindsightItem, EMBED_DIM, SEMANTIC_LINK_MIN, TEMPORAL_WINDOW_MS};
use crate::scheduler::{civil_from_days, days_from_civil};
use std::collections::{HashMap, HashSet};

const DAY_MS: u64 = 86_400_000;
const RRF_K: f64 = 60.0;
/// Each arm keeps its best this many before fusion, so one arm cannot crowd out the others.
const ARM_CAP: usize = 100;
/// Hindsight's pool handed to the reranker.
const POOL_MAX: usize = 300;
/// Hindsight asks 0.3 of neural embeddings (0.1 for the temporal arm). Measured on Ergon's hashed vectors,
/// questions and the memories that answer them sit at 0.38 to 0.72 and unrelated pairs at 0.04 to 0.06.
const SEMANTIC_MIN: f32 = 0.2;
const TEMPORAL_ENTRY_MIN: f32 = 0.1;
/// Hindsight starts the graph walk from the 20 best semantic hits.
const GRAPH_SEEDS: usize = 20;
/// A temporal score loses 30% for each hop it spreads, and each entry point reaches 10 neighbours.
const TEMPORAL_HOP_DECAY: f64 = 0.7;
const TEMPORAL_NEIGHBOURS: usize = 10;
// Multiplicative boosts: each moves the score at most +/- alpha/2.
const RECENCY_ALPHA: f64 = 0.2;
const TEMPORAL_ALPHA: f64 = 0.2;
const PROOF_ALPHA: f64 = 0.1;
const RECENCY_WINDOW_DAYS: f64 = 365.0;

/// Memories that answer `query`, best first. Only memories some arm matched are returned.
pub(crate) fn rank(items: Vec<HindsightItem>, query: &str, now: u64, cap: usize) -> Vec<HindsightItem> {
    let n = items.len();
    let q_tokens = tokenize(query);
    if n == 0 || q_tokens.is_empty() {
        return Vec::new();
    }
    let q_vec = embed_256d(query);
    let vecs: Vec<[f32; EMBED_DIM]> = items.iter().map(|i| embed_256d(&format!("{} {}", i.entities.join(" "), i.content))).collect();
    let sims: Vec<f32> = vecs.iter().map(|v| cosine_sim(&q_vec, v)).collect();

    let semantic = best_first(&sims.iter().map(|s| f64::from(*s)).collect::<Vec<_>>(), |i| sims[i] >= SEMANTIC_MIN);
    let words = bm25(&items, &q_tokens);
    let word_hits = best_first(&words, |i| words[i] > 0.0);
    let seeds: Vec<usize> = semantic.iter().copied().take(GRAPH_SEEDS).collect();
    let graph = graph_arm(&items, &vecs, &seeds);
    let (time_hits, proximity) = match time_window(query, now) {
        Some(window) => temporal_arm(&items, &sims, window),
        None => (Vec::new(), HashMap::new()),
    };

    let mut fused = vec![0.0_f64; n];
    for arm in [&semantic, &word_hits, &graph, &time_hits] {
        for (rank, &i) in arm.iter().take(ARM_CAP).enumerate() {
            fused[i] += 1.0 / (RRF_K + rank as f64 + 1.0);
        }
    }
    let mut pool: Vec<usize> = (0..n).filter(|&i| fused[i] > 0.0).collect();
    pool.sort_by(|&a, &b| fused[b].partial_cmp(&fused[a]).unwrap_or(std::cmp::Ordering::Equal).then(items[b].updated_ms.cmp(&items[a].updated_ms)));
    pool.truncate(POOL_MAX);

    // Hindsight's slim build has no cross-encoder: the base score is the fusion rank mapped onto [0.1, 1.0].
    let last = (pool.len().max(2) - 1) as f64;
    let mut scored: Vec<(f64, usize)> = pool
        .iter()
        .enumerate()
        .map(|(pos, &i)| {
            let base = 1.0 - 0.9 * pos as f64 / last;
            let boosts = boosts(&items[i], proximity.get(&i).copied().unwrap_or(0.5), now);
            (base * boosts * (0.7 + 0.3 * f64::from(items[i].confidence)), i)
        })
        .collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then(items[b.1].updated_ms.cmp(&items[a.1].updated_ms)));
    let mut items: Vec<Option<HindsightItem>> = items.into_iter().map(Some).collect();
    scored.into_iter().take(cap).filter_map(|(_, i)| items[i].take()).collect()
}

/// Hindsight's three multiplicative nudges, each at most +/- alpha/2: how recent the memory is (linear over a
/// year, floor 0.1), how close it sits to the time the question names (0.5 when it names none), and how many
/// times it was proven (`ln(proof_count) / 10` above neutral).
fn boosts(it: &HindsightItem, proximity: f64, now: u64) -> f64 {
    let age_days = now.saturating_sub(it.updated_ms.max(it.created_ms)) as f64 / DAY_MS as f64;
    let recency = (1.0 - age_days / RECENCY_WINDOW_DAYS).clamp(0.1, 1.0);
    let proof = (0.5 + f64::from(it.proof_count.max(1)).ln() / 10.0).clamp(0.0, 1.0);
    (1.0 + RECENCY_ALPHA * (recency - 0.5)) * (1.0 + TEMPORAL_ALPHA * (proximity - 0.5)) * (1.0 + PROOF_ALPHA * (proof - 0.5))
}

/// Indices that pass `keep`, best score first.
fn best_first(scores: &[f64], keep: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..scores.len()).filter(|&i| keep(i)).collect();
    idx.sort_by(|&a, &b| scores[b].partial_cmp(&scores[a]).unwrap_or(std::cmp::Ordering::Equal));
    idx
}

fn bm25(items: &[HindsightItem], q_tokens: &[String]) -> Vec<f64> {
    let n = items.len();
    let docs: Vec<Vec<String>> = items.iter().map(|it| tokenize(&format!("{} {} {}", it.kind, it.entities.join(" "), it.content))).collect();
    let avgdl = (docs.iter().map(Vec::len).sum::<usize>() as f64 / n as f64).max(1.0);
    let terms: HashSet<&str> = q_tokens.iter().map(String::as_str).collect();
    let df: HashMap<&str, usize> = terms.iter().map(|t| (*t, docs.iter().filter(|d| d.iter().any(|w| w == t)).count())).collect();
    docs.iter()
        .map(|doc| {
            let dl = doc.len().max(1) as f64;
            terms
                .iter()
                .map(|t| {
                    let tf = doc.iter().filter(|w| w.as_str() == *t).count() as f64;
                    if tf == 0.0 {
                        return 0.0;
                    }
                    let idf = ((n as f64 - df[t] as f64 + 0.5) / (df[t] as f64 + 0.5) + 1.0).ln();
                    idf * (tf * 2.5) / (tf + 1.5 * (0.25 + 0.75 * dl / avgdl))
                })
                .sum()
        })
        .collect()
}

/// Hindsight's link expansion: start from the best semantic hits and collect what they connect to,
/// scored `tanh(0.5 * shared entities) + similarity`. The seeds themselves are not results.
fn graph_arm(items: &[HindsightItem], vecs: &[[f32; EMBED_DIM]], seeds: &[usize]) -> Vec<usize> {
    let seed_set: HashSet<usize> = seeds.iter().copied().collect();
    let seed_entities: HashSet<String> = seeds.iter().flat_map(|&s| items[s].entities.iter().map(|e| e.to_lowercase())).collect();
    let scores: Vec<f64> = (0..items.len())
        .map(|j| {
            if seed_set.contains(&j) {
                return 0.0;
            }
            let shared = items[j].entities.iter().map(|e| e.to_lowercase()).collect::<HashSet<_>>().intersection(&seed_entities).count();
            let near = seeds.iter().map(|&s| cosine_sim(&vecs[s], &vecs[j])).fold(0.0_f32, f32::max);
            (0.5 * shared as f64).tanh() + if near >= SEMANTIC_LINK_MIN { f64::from(near) } else { 0.0 }
        })
        .collect();
    best_first(&scores, |j| scores[j] > 0.0)
}

/// Time arm: memories made inside the window the question names, scored by how close they sit to its
/// middle, plus what was made within a day of them (one hop, each hop worth 70%).
/// Returns the ranked indices and each one's proximity (0.5 is neutral).
fn temporal_arm(items: &[HindsightItem], sims: &[f32], (start, end): (u64, u64)) -> (Vec<usize>, HashMap<usize, f64>) {
    let half = (end.saturating_sub(start) as f64 / 2.0).max(1.0);
    let mid = (start + end) as f64 / 2.0;
    let proximity = |ms: u64| 1.0 - ((ms as f64 - mid).abs() / half).min(1.0);
    let inside: Vec<usize> = (0..items.len()).filter(|&i| items[i].created_ms >= start && items[i].created_ms < end).collect();
    // shortcut: a question that is only about when ("what happened yesterday") resembles nothing, so all of the window enters.
    let like: Vec<usize> = inside.iter().copied().filter(|&i| sims[i] >= TEMPORAL_ENTRY_MIN).collect();
    let entries = if like.is_empty() { inside } else { like };
    let mut score: HashMap<usize, f64> = entries.into_iter().map(|i| (i, proximity(items[i].created_ms))).collect();
    let entry_scores: Vec<(usize, f64)> = score.iter().map(|(&i, &s)| (i, s)).collect();
    for (e, parent) in entry_scores {
        let mut near: Vec<(usize, u64)> = (0..items.len())
            .filter(|&j| j != e)
            .map(|j| (j, items[j].created_ms.abs_diff(items[e].created_ms)))
            .filter(|(_, gap)| *gap <= TEMPORAL_WINDOW_MS)
            .collect();
        near.sort_by_key(|(_, gap)| *gap);
        for (j, gap) in near.into_iter().take(TEMPORAL_NEIGHBOURS) {
            let link = (1.0 - gap as f64 / TEMPORAL_WINDOW_MS as f64).max(0.3);
            let spread = parent * link * TEMPORAL_HOP_DECAY;
            let own = proximity(items[j].created_ms);
            let combined = own.max(spread);
            let slot = score.entry(j).or_insert(0.0);
            *slot = slot.max(combined);
        }
    }
    let flat: Vec<f64> = (0..items.len()).map(|i| score.get(&i).copied().unwrap_or(0.0)).collect();
    (best_first(&flat, |i| score.contains_key(&i)), score)
}

fn month_span(year: i64, month: u32) -> (u64, u64) {
    let (ny, nm) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
    (day_start(days_from_civil(year, month, 1)), day_start(days_from_civil(ny, nm, 1)))
}

fn day_start(days: i64) -> u64 {
    days.max(0) as u64 * DAY_MS
}

const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

fn month_number(word: &str) -> Option<u32> {
    let abbr = matches!(word, "jan" | "feb" | "apr" | "jun" | "jul" | "aug" | "sep" | "sept" | "oct" | "nov" | "dec");
    MONTHS.iter().position(|m| *m == word || (abbr && m.starts_with(&word[..3]))).map(|p| p as u32 + 1)
}

fn count_word(word: &str) -> Option<i64> {
    match word {
        "a" | "an" | "one" => Some(1),
        "two" => Some(2),
        "three" => Some(3),
        "four" => Some(4),
        "five" => Some(5),
        "six" => Some(6),
        _ => word.parse().ok().filter(|n| *n > 0 && *n < 1000),
    }
}

/// The span of time a question is about ("yesterday", "last week", "3 days ago", "in March", "in 2025"), UTC.
/// Hindsight reads these with a query analyser; this reads the common phrasings by rule.
pub(crate) fn time_window(query: &str, now_ms: u64) -> Option<(u64, u64)> {
    let q = query.to_lowercase();
    let w: Vec<&str> = q.split(|c: char| !c.is_alphanumeric()).filter(|s| !s.is_empty()).collect();
    let today = (now_ms / DAY_MS) as i64;
    let (cy, cm, _) = civil_from_days(today);
    let this_week = today - (today + 3).rem_euclid(7);
    for (i, word) in w.iter().enumerate() {
        let next = w.get(i + 1).copied().unwrap_or("");
        let prev = if i > 0 { w[i - 1] } else { "" };
        match (*word, next) {
            ("today", _) => return Some((day_start(today), day_start(today + 1))),
            ("yesterday", _) => return Some((day_start(today - 1), day_start(today))),
            ("this" | "last", "week") => {
                let s = this_week - if *word == "last" { 7 } else { 0 };
                return Some((day_start(s), day_start(s + 7)));
            }
            ("this" | "last", "month") => {
                let back = i64::from(*word == "last");
                let m = i64::from(cm) - 1 - back;
                return Some(month_span(cy + m.div_euclid(12), m.rem_euclid(12) as u32 + 1));
            }
            ("this" | "last", "year") => {
                let y = cy - i64::from(*word == "last");
                return Some((day_start(days_from_civil(y, 1, 1)), day_start(days_from_civil(y + 1, 1, 1))));
            }
            _ => {}
        }
        if let (Some(n), true) = (count_word(word), w.get(i + 2) == Some(&"ago")) {
            let unit = next.trim_end_matches('s');
            return match unit {
                "day" => Some((day_start(today - n), day_start(today - n + 1))),
                "week" => Some((day_start(today - 7 * n - 3), day_start(today - 7 * n + 4))),
                "month" => {
                    let m = i64::from(cm) - 1 - n;
                    Some(month_span(cy + m.div_euclid(12), m.rem_euclid(12) as u32 + 1))
                }
                "year" => Some((day_start(days_from_civil(cy - n, 1, 1)), day_start(days_from_civil(cy - n + 1, 1, 1)))),
                _ => None,
            };
        }
        if let Some(m) = month_number(word) {
            // "may" is also a verb: only read it as a month after in/during/of or before a year or day.
            let dated = (next.len() == 4 && next.chars().all(|c| c.is_ascii_digit())) || next.parse::<u32>().is_ok_and(|d| (1..=31).contains(&d));
            if *word != "may" || matches!(prev, "in" | "during" | "of") || dated {
                let year = next.parse::<i64>().ok().filter(|y| (1900..2100).contains(y)).unwrap_or(if m > cm { cy - 1 } else { cy });
                return Some(month_span(year, m));
            }
        }
        if let (true, Ok(y)) = (matches!(prev, "in" | "during" | "of" | "from"), word.parse::<i64>()) {
            if (1900..2100).contains(&y) {
                return Some((day_start(days_from_civil(y, 1, 1)), day_start(days_from_civil(y + 1, 1, 1))));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i64, m: u32, d: u32) -> u64 {
        day_start(days_from_civil(y, m, d))
    }

    // 2026-12-07 12:00 UTC, a Monday.
    fn now() -> u64 {
        day(2026, 12, 7) + 12 * 3_600_000
    }

    #[test]
    fn questions_name_the_span_they_are_about() {
        assert_eq!(time_window("what did we do yesterday?", now()), Some((day(2026, 12, 6), day(2026, 12, 7))));
        assert_eq!(time_window("notes from last week", now()), Some((day(2026, 11, 30), day(2026, 12, 7))));
        assert_eq!(time_window("3 days ago", now()), Some((day(2026, 12, 4), day(2026, 12, 5))));
        assert_eq!(time_window("what happened last month", now()), Some((day(2026, 11, 1), day(2026, 12, 1))));
        assert_eq!(time_window("orders in March", now()), Some((day(2026, 3, 1), day(2026, 4, 1))));
        assert_eq!(time_window("the January 2025 audit", now()), Some((day(2025, 1, 1), day(2025, 2, 1))));
        assert_eq!(time_window("what happened in 2025", now()), Some((day(2025, 1, 1), day(2026, 1, 1))));
        assert_eq!(time_window("two months ago", now()), Some((day(2026, 10, 1), day(2026, 11, 1))));
        assert_eq!(time_window("you may need the board", now()), None);
        assert_eq!(time_window("which line is free", now()), None);
    }

    fn mem(id: &str, content: &str, entities: &[&str], age_days: f64, now: u64) -> HindsightItem {
        let at = now - (age_days * DAY_MS as f64) as u64;
        HindsightItem {
            id: id.into(),
            kind: "world".into(),
            content: content.into(),
            entities: entities.iter().map(|e| e.to_string()).collect(),
            confidence: 0.85,
            proof_count: 1,
            source_session_id: "main".into(),
            superseded_by: None,
            created_ms: at,
            updated_ms: at,
        }
    }

    fn ids(found: &[HindsightItem]) -> Vec<&str> {
        found.iter().map(|i| i.id.as_str()).collect()
    }

    #[test]
    fn recall_returns_what_an_arm_matched_and_nothing_else() {
        let now = now();
        let bank = vec![
            mem("pdf", "Ray prefers estimates sent as PDF", &["Ray"], 40.0, now),
            mem("shift", "Ray works the night shift", &["Ray"], 20.0, now),
            mem("toner", "The printer on the second floor is out of toner", &[], 5.0, now),
            mem("totals", "Checked vendor totals against the invoice", &["Acme"], 1.2, now),
            mem("lunch", "Lunch was the pizza place by the dock", &[], 1.1, now),
        ];
        // "shift" shares no word with the question: only the graph arm, through Ray, finds it.
        assert_eq!(ids(&rank(bank.clone(), "how are estimates sent", now, 10)), vec!["pdf", "shift"]);
        // Nothing resembles this, so nothing comes back (not the newest, not the most trusted).
        assert!(rank(bank.clone(), "quarterly tax filing deadline", now, 10).is_empty());
        // A question about a day looks inside that day, nearest its middle first.
        let yesterday = rank(bank, "what happened yesterday", now, 10);
        assert_eq!(ids(&yesterday).iter().take(2).copied().collect::<HashSet<_>>(), HashSet::from(["totals", "lunch"]));
    }

    #[test]
    fn boosts_are_gentle_and_point_the_right_way() {
        let now = now();
        let fresh = mem("a", "x", &[], 0.0, now);
        let mut old = mem("b", "x", &[], 400.0, now);
        assert!(boosts(&fresh, 0.5, now) > boosts(&old, 0.5, now), "newer wins");
        assert!(boosts(&old, 1.0, now) > boosts(&old, 0.0, now), "nearer the time asked about wins");
        let neutral = boosts(&old, 0.5, now);
        old.proof_count = 20;
        assert!((boosts(&old, 0.5, now) / neutral - 1.0).abs() < 0.03 && boosts(&old, 0.5, now) > neutral, "proof adds under 3%");
        assert!(boosts(&fresh, 1.0, now) < 1.211 && boosts(&old, 0.0, now) > 0.81, "recency and time move it about a fifth at most");
    }
}
