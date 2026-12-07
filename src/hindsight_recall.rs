//! Hindsight's recall pipeline on Ergon's local bank, ported from its source (`engine/search`):
//! four arms (meaning, words, graph, time), each returning only what it actually matched, fused by
//! plain reciprocal-rank fusion, then nudged by recency, time-of-question and proof count.
//!
//! Not ported, and why: the cross-encoder rerank (needs a model; Hindsight's own slim build skips it
//! the same way, seeding the base score from the fusion rank) and causal links (an LLM writes them).

use crate::hindsight_memory::{cosine_sim, embed_256d, tokenize, HindsightItem, EMBED_DIM, SEMANTIC_LINK_MIN, TEMPORAL_WINDOW_MS};
use crate::hindsight_dates::{date_span, event_date, in_window, recency};
use std::collections::{HashMap, HashSet};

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
    let (time_hits, proximity) = match date_span(query, now) {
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
    let recency = recency(it, now);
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

/// Time arm: memories whose event (or mention) falls inside the window the question names, scored by how close
/// they sit to its middle, plus what happened within a day of them (one hop, each hop worth 70%).
/// Returns the ranked indices and each one's proximity (0.5 is neutral).
fn temporal_arm(items: &[HindsightItem], sims: &[f32], (start, end): (u64, u64)) -> (Vec<usize>, HashMap<usize, f64>) {
    let half = (end.saturating_sub(start) as f64 / 2.0).max(1.0);
    let mid = (start + end) as f64 / 2.0;
    let proximity = |ms: u64| 1.0 - ((ms as f64 - mid).abs() / half).min(1.0);
    let inside: Vec<usize> = (0..items.len()).filter(|&i| in_window(&items[i], start, end)).collect();
    // shortcut: a question that is only about when ("what happened yesterday") resembles nothing, so all of the window enters.
    let like: Vec<usize> = inside.iter().copied().filter(|&i| sims[i] >= TEMPORAL_ENTRY_MIN).collect();
    let entries = if like.is_empty() { inside } else { like };
    let mut score: HashMap<usize, f64> = entries.into_iter().map(|i| (i, proximity(event_date(&items[i])))).collect();
    let entry_scores: Vec<(usize, f64)> = score.iter().map(|(&i, &s)| (i, s)).collect();
    for (e, parent) in entry_scores {
        let mut near: Vec<(usize, u64)> = (0..items.len())
            .filter(|&j| j != e)
            .map(|j| (j, event_date(&items[j]).abs_diff(event_date(&items[e]))))
            .filter(|(_, gap)| *gap <= TEMPORAL_WINDOW_MS)
            .collect();
        near.sort_by_key(|(_, gap)| *gap);
        for (j, gap) in near.into_iter().take(TEMPORAL_NEIGHBOURS) {
            let link = (1.0 - gap as f64 / TEMPORAL_WINDOW_MS as f64).max(0.3);
            let spread = parent * link * TEMPORAL_HOP_DECAY;
            let own = proximity(event_date(&items[j]));
            let combined = own.max(spread);
            let slot = score.entry(j).or_insert(0.0);
            *slot = slot.max(combined);
        }
    }
    let flat: Vec<f64> = (0..items.len()).map(|i| score.get(&i).copied().unwrap_or(0.0)).collect();
    (best_first(&flat, |i| score.contains_key(&i)), score)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i64, m: u32, d: u32) -> u64 {
        crate::scheduler::days_from_civil(y, m, d) as u64 * crate::hindsight_dates::DAY_MS
    }

    // 2026-12-07 12:00 UTC, a Monday.
    fn now() -> u64 {
        day(2026, 12, 7) + 12 * 3_600_000
    }

    fn mem(id: &str, content: &str, entities: &[&str], age_days: f64, now: u64) -> HindsightItem {
        let at = now - (age_days * crate::hindsight_dates::DAY_MS as f64) as u64;
        HindsightItem {
            id: id.into(),
            kind: "world".into(),
            content: content.into(),
            entities: entities.iter().map(|e| e.to_string()).collect(),
            confidence: 0.85,
            proof_count: 1,
            source_session_id: "main".into(),
            superseded_by: None,
            occurred_start_ms: None,
            occurred_end_ms: None,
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
