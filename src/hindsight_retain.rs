//! The write side of the Hindsight port: what happens to a memory as it is kept. Entity names are
//! resolved to the spelling the bank already uses (Hindsight's `entity_resolver`), a memory that says
//! what the bank already knows is counted as one more proof instead of stored twice (its consolidation),
//! and a full bank forgets the least valuable memory first.

use crate::hindsight_memory::{tokenize, HindsightItem};
use std::collections::{HashMap, HashSet};

const DAY_MS: f64 = 86_400_000.0;
/// Two memories of one kind sharing this much of their words are the same memory.
const DUPLICATE_JACCARD: f64 = 0.8;
/// Hindsight's thresholds: names in one batch merge at 0.5, a name joins a known entity at a score of 0.6,
/// and only known names at least 0.3 alike are weighed.
const SAME_BATCH: f64 = 0.5;
const JOIN_SCORE: f64 = 0.6;
const CANDIDATE_MIN: f64 = 0.3;
/// Two words count as one word from this sequence ratio (Hindsight: 0.6, with "john"/"jane" at 0.5 the pair it must refuse).
const WORD_MIN: f64 = 0.6;

/// pg_trgm's trigrams: each word padded with two spaces before and one after.
fn trigrams(text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for word in words(text) {
        let padded: Vec<char> = format!("  {word} ").chars().collect();
        out.extend(padded.windows(3).map(|w| w.iter().collect::<String>()));
    }
    out
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

fn similarity(a: &str, b: &str) -> f64 {
    let (ta, tb) = (trigrams(a), trigrams(b));
    let union = ta.union(&tb).count();
    if union == 0 {
        return 0.0;
    }
    ta.intersection(&tb).count() as f64 / union as f64
}

/// Python's `difflib.SequenceMatcher(None, a, b).ratio()`: twice the characters matched over both lengths,
/// matching the longest common block first and then what lies either side of it.
fn ratio(a: &str, b: &str) -> f64 {
    fn matched(a: &[char], b: &[char]) -> usize {
        let (mut best, mut at_a, mut at_b) = (0, 0, 0);
        let mut prev = vec![0; b.len() + 1];
        for (i, ca) in a.iter().enumerate() {
            let mut cur = vec![0; b.len() + 1];
            for (j, cb) in b.iter().enumerate() {
                if ca == cb {
                    cur[j + 1] = prev[j] + 1;
                    if cur[j + 1] > best {
                        (best, at_a, at_b) = (cur[j + 1], i + 1 - cur[j + 1], j + 1 - cur[j + 1]);
                    }
                }
            }
            prev = cur;
        }
        if best == 0 {
            return 0;
        }
        best + matched(&a[..at_a], &b[..at_b]) + matched(&a[at_a + best..], &b[at_b + best..])
    }
    let (ca, cb): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if ca.is_empty() && cb.is_empty() {
        return 1.0;
    }
    2.0 * matched(&ca, &cb) as f64 / (ca.len() + cb.len()) as f64
}

fn numbers(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_ascii_digit()).filter(|d| !d.is_empty()).map(|d| d.trim_start_matches('0').to_string()).collect()
}

fn same_word(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    // "corp" is "corporation" (0.53 by ratio), so a prefix counts too.
    a == b || long.starts_with(short) || ratio(a, b) >= WORD_MIN
}

/// Whether two names agree word by word: every word of the shorter has a counterpart in the longer, and
/// "Room 101" is never "Room 102" (each carrying a number the other lacks makes them two things).
fn same_thing(a: &str, b: &str) -> bool {
    let (na, nb) = (numbers(a), numbers(b));
    if na.difference(&nb).next().is_some() && nb.difference(&na).next().is_some() {
        return false;
    }
    let (wa, wb) = (words(a), words(b));
    if wa.len() < 2 && wb.len() < 2 {
        return true;
    }
    let (short, long) = if wa.len() <= wb.len() { (&wa, &wb) } else { (&wb, &wa) };
    short.iter().all(|w| long.iter().any(|o| same_word(w, o)))
}

/// Entity names as the bank already spells them. A name matching a known one in any case takes the known
/// spelling; otherwise it joins the known entity scoring best at `0.5 * name ratio + 0.3 * shared
/// company + 0.2 * seen this week`, if that reaches 0.6. Names alike within one batch are one entity.
pub(crate) fn resolve_entities(items: &[HindsightItem], names: Vec<String>, now: u64) -> Vec<String> {
    let mut uses: HashMap<&str, usize> = HashMap::new();
    let mut last_seen: HashMap<String, u64> = HashMap::new();
    let mut company: HashMap<String, HashSet<String>> = HashMap::new();
    for it in items {
        for e in &it.entities {
            *uses.entry(e).or_default() += 1;
            let seen = last_seen.entry(e.to_lowercase()).or_default();
            *seen = (*seen).max(it.updated_ms);
            company.entry(e.to_lowercase()).or_default().extend(it.entities.iter().filter(|o| *o != e).map(|o| o.to_lowercase()));
        }
    }
    // One spelling per name: the one used most.
    let mut known: HashMap<String, &str> = HashMap::new();
    for (spelling, n) in &uses {
        let slot = known.entry(spelling.to_lowercase()).or_insert(spelling);
        if uses[slot] < *n || (uses[slot] == *n && *spelling < *slot) {
            *slot = spelling;
        }
    }
    let mut out: Vec<String> = Vec::new();
    for name in &names {
        let lower = name.to_lowercase();
        let nearby: Vec<String> = names.iter().map(|n| n.to_lowercase()).filter(|n| *n != lower).collect();
        let joined = known.get(&lower).map(|s| s.to_string()).or_else(|| {
            known
                .iter()
                .filter(|(c, _)| same_thing(name, c))
                .map(|(c, spelling)| {
                    let sim = similarity(name, c);
                    let name_score = ratio(&lower, c);
                    let together = company.get(c);
                    let matched: f64 = nearby.iter().filter(|n| together.is_some_and(|t| t.contains(*n))).map(|n| 1.0 / (company.get(n).map_or(1, HashSet::len).max(1) as f64).sqrt()).sum();
                    let shared = if nearby.is_empty() { 0.0 } else { matched / nearby.len() as f64 * 0.3 };
                    let days = now.saturating_sub(last_seen.get(c).copied().unwrap_or(0)) as f64 / DAY_MS;
                    let recent = if days < 7.0 { (1.0 - days / 7.0) * 0.2 } else { 0.0 };
                    ((name_score * 0.5 + shared + recent, sim), spelling.to_string())
                })
                .filter(|((score, sim), _)| *sim >= CANDIDATE_MIN && (score * 1e6).round() / 1e6 >= JOIN_SCORE)
                .max_by(|a, b| a.0 .0.partial_cmp(&b.0 .0).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(_, spelling)| spelling)
        });
        let name = joined.unwrap_or_else(|| name.clone());
        let twin = out.iter().position(|o| o.eq_ignore_ascii_case(&name) || (similarity(o, &name) >= SAME_BATCH && same_thing(o, &name)));
        match twin {
            Some(i) if name.len() > out[i].len() => out[i] = name,
            Some(_) => {}
            None => out.push(name),
        }
    }
    out
}

/// The memory of this kind that already says the same thing, if there is one.
pub(crate) fn find_duplicate(items: &[HindsightItem], kind: &str, content: &str) -> Option<usize> {
    let new: HashSet<String> = tokenize(content).into_iter().collect();
    if new.is_empty() {
        return None;
    }
    items.iter().position(|it| {
        let old: HashSet<String> = tokenize(&it.content).into_iter().collect();
        it.kind == kind && it.superseded_by.is_none() && old.intersection(&new).count() as f64 / old.union(&new).count().max(1) as f64 >= DUPLICATE_JACCARD
    })
}

/// Drops the least valuable memories until `max` remain: replaced beliefs first, then the least proven,
/// least confident, oldest. The memory just kept (`keep_id`) always stays.
pub(crate) fn evict(items: &mut Vec<HindsightItem>, max: usize, keep_id: &str) {
    if items.len() <= max {
        return;
    }
    let mut order: Vec<usize> = (0..items.len()).filter(|&i| items[i].id != keep_id).collect();
    order.sort_by_key(|&i| (items[i].superseded_by.is_none(), items[i].proof_count, (items[i].confidence * 100.0) as u32, items[i].updated_ms));
    let drop: HashSet<usize> = order.into_iter().take(items.len() - max).collect();
    let mut at = 0;
    items.retain(|_| {
        at += 1;
        !drop.contains(&(at - 1))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, content: &str, entities: &[&str], updated_ms: u64) -> HindsightItem {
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
            created_ms: updated_ms,
            updated_ms,
        }
    }

    #[test]
    fn names_join_the_entity_the_bank_already_knows() {
        let now = 10 * 86_400_000;
        let bank = vec![
            item("a", "Ray approves change orders", &["Ray Alvarez", "Line A"], now - 86_400_000),
            item("b", "Ray prefers phone calls", &["Ray Alvarez", "Line A"], now - 2 * 86_400_000),
        ];
        // Same name in another case, and a short form seen alongside the same company, join the known spelling.
        assert_eq!(resolve_entities(&bank, vec!["ray alvarez".into()], now), vec!["Ray Alvarez"]);
        assert_eq!(resolve_entities(&bank, vec!["Ray Alvarz".into(), "Line A".into()], now), vec!["Ray Alvarez", "Line A"]);
        // Two rooms are not one room, and a name nothing like a known one stays itself.
        let rooms = vec![item("r", "Room 101 is the quote room", &["Room 101"], now)];
        assert_eq!(resolve_entities(&rooms, vec!["Room 102".into()], now), vec!["Room 102"]);
        assert_eq!(resolve_entities(&bank, vec!["Dana".into()], now), vec!["Dana"]);
        // Names alike inside one batch are one entity, and the fuller spelling wins.
        assert_eq!(resolve_entities(&[], vec!["Jane Richardson".into(), "Dr Jane Richardson".into()], now), vec!["Dr Jane Richardson"]);
        assert_eq!(resolve_entities(&[], vec!["John Smith".into(), "Jane Smith".into()], now).len(), 2);
    }

    #[test]
    fn saying_it_again_is_one_more_proof_not_a_second_memory() {
        let bank = vec![item("a", "Estimators approve change orders over 5000 dollars", &[], 1)];
        assert_eq!(find_duplicate(&bank, "world", "Estimators approve change orders over 5000 dollars."), Some(0));
        assert_eq!(find_duplicate(&bank, "experience", "Estimators approve change orders over 5000 dollars"), None);
        assert_eq!(find_duplicate(&bank, "world", "Estimators approve payroll"), None);
    }

    #[test]
    fn a_full_bank_forgets_replaced_then_unproven_but_never_the_new_memory() {
        let mut bank: Vec<HindsightItem> = (0..5).map(|i| item(&format!("m{i}"), "x", &[], 10 + i)).collect();
        bank[3].proof_count = 4;
        bank[1].superseded_by = Some("m4".into());
        evict(&mut bank, 3, "m0");
        let ids: Vec<&str> = bank.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["m0", "m3", "m4"], "m1 was replaced, m2 is the oldest unproven; m0 was just kept");
    }
}
