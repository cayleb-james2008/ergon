//! Native Hindsight Memory Bank (`<person_data_dir>/hindsight_bank.json`).
//!
//! Structured per-employee memory across 4 typed networks (`world`, `experience`,
//! `opinion` with `confidence` + contradiction revision, and `mental_model`).
//! Recall is Hindsight's pipeline (`hindsight_recall`), keeping is its write side
//! (`hindsight_retain`), and `memory_reflect` consolidates offline/locally.

use crate::harness_memory::contains_secret_pattern;
use crate::hindsight_dates::{event_date, occurred_span};
use crate::hindsight_retain::{evict, find_duplicate, resolve_entities};
use crate::records::now_millis;
use crate::tools::{atomic_write_bytes_with_mode, truncate};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const MAX_ITEMS: usize = 1000;
pub(crate) const EMBED_DIM: usize = 256;
static NEXT_HM_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn bank_path(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("hindsight_bank.json")
}

pub fn normalize_kind(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "world" => Some("world"),
        "experience" => Some("experience"),
        "opinion" => Some("opinion"),
        "mental_model" | "mental-model" | "mentalmodel" => Some("mental_model"),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HindsightItem {
    pub id: String,
    pub kind: String,
    pub content: String,
    pub entities: Vec<String>,
    pub confidence: f32,
    /// How many times this was seen or confirmed (Hindsight's `proof_count`).
    pub proof_count: u32,
    pub source_session_id: String,
    pub superseded_by: Option<String>,
    /// When it happened (Hindsight's `occurred_start`..`occurred_end`), apart from when it was kept (`created_ms`).
    pub occurred_start_ms: Option<u64>,
    pub occurred_end_ms: Option<u64>,
    pub created_ms: u64,
    pub updated_ms: u64,
}

impl HindsightItem {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "kind": self.kind,
            "content": self.content,
            "entities": self.entities,
            "confidence": self.confidence,
            "proof_count": self.proof_count,
            "source_session_id": self.source_session_id,
            "superseded_by": self.superseded_by,
            "occurred_start_ms": self.occurred_start_ms,
            "occurred_end_ms": self.occurred_end_ms,
            "created_ms": self.created_ms,
            "updated_ms": self.updated_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim().to_string();
        let kind = normalize_kind(v["kind"].as_str()?)?.to_string();
        let content = v["content"].as_str()?.trim().to_string();
        if id.is_empty() || content.is_empty() {
            return None;
        }
        let entities = v["entities"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|e| e.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            id,
            kind,
            content,
            entities,
            confidence: (v["confidence"].as_f64().unwrap_or(0.85) as f32).clamp(0.0, 1.0),
            proof_count: v["proof_count"].as_u64().unwrap_or(1).clamp(1, u64::from(u32::MAX)) as u32,
            source_session_id: v["source_session_id"].as_str().unwrap_or("main").to_string(),
            superseded_by: v["superseded_by"].as_str().map(str::to_string),
            occurred_start_ms: v["occurred_start_ms"].as_u64(),
            occurred_end_ms: v["occurred_end_ms"].as_u64(),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
            updated_ms: v["updated_ms"].as_u64().unwrap_or(0),
        })
    }
}

fn load_unlocked(person_data_dir: &Path) -> Vec<HindsightItem> {
    let path = bank_path(person_data_dir);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    v["items"]
        .as_array()
        .map(|arr| arr.iter().filter_map(HindsightItem::from_json).collect())
        .unwrap_or_default()
}

fn save_unlocked(person_data_dir: &Path, items: &[HindsightItem]) -> Result<(), String> {
    let payload = json!({
        "items": items.iter().map(HindsightItem::to_json).collect::<Vec<_>>(),
    });
    let bytes = serde_json::to_vec_pretty(&payload)
        .map_err(|e| format!("serialize hindsight_bank: {e}"))?;
    atomic_write_bytes_with_mode(&bank_path(person_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("save hindsight_bank: {e}"))
}

pub(crate) fn tokenize(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 2)
        .filter(|w| {
            !matches!(
                w.as_str(),
                "the" | "and" | "for" | "with" | "this" | "that" | "from" | "into" | "are" | "was"
            )
        })
        .collect()
}

/// Postgres's `english` stop words, which Hindsight's text search drops from the question and the memories alike.
/// Without them "what is the ..." matches every memory that has an "is".
const STOP_WORDS: &str = "i me my myself we our ours ourselves you your yours yourself yourselves he him his himself she her hers herself it its itself they them their theirs themselves what which who whom this that these those am is are was were be been being have has had having do does did doing a an the and but if or because as until while of at by for with about against between into through during before after above below to from up down in out on off over under again further then once here there when where why how all any both each few more most other some such no nor not only own same so than too very s t can will just don should now";

pub(crate) fn is_stop_word(word: &str) -> bool {
    static SET: std::sync::OnceLock<HashSet<&'static str>> = std::sync::OnceLock::new();
    SET.get_or_init(|| STOP_WORDS.split(' ').collect()).contains(word)
}

/// The words that carry meaning: `tokenize` without the stop words.
pub(crate) fn content_words(text: &str) -> Vec<String> {
    tokenize(text).into_iter().filter(|w| !is_stop_word(w)).collect()
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub(crate) fn embed_256d(text: &str) -> [f32; EMBED_DIM] {
    let mut vec = [0.0_f32; EMBED_DIM];
    let tokens = content_words(text);
    for tok in &tokens {
        let h = fnv1a_64(tok.as_bytes());
        let idx = (h as usize) % EMBED_DIM;
        let sign = if (h >> 63) == 0 { 1.0 } else { -1.0 };
        vec[idx] += 2.0 * sign;
        // Character 3-grams for morphological resilience
        let chars: Vec<char> = tok.chars().collect();
        if chars.len() >= 3 {
            for win in chars.windows(3) {
                let gh = fnv1a_64(win.iter().collect::<String>().as_bytes());
                let gidx = (gh as usize) % EMBED_DIM;
                let gsign = if (gh >> 63) == 0 { 1.0 } else { -1.0 };
                vec[gidx] += 0.5 * gsign;
            }
        }
    }
    let norm = vec.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        for x in &mut vec {
            *x /= norm;
        }
    }
    vec
}

fn maybe_mirror_hindsight(person_data_dir: &Path, item: &HindsightItem) {
    let Ok(url) = std::env::var("ERGON_HINDSIGHT_URL") else {
        return;
    };
    let url = url.trim().to_string();
    if url.is_empty() {
        return;
    }
    let policy = crate::load_workspace_policy(person_data_dir);
    if policy.block_outbound_fetch || policy.profile == "air_gapped" {
        return;
    }
    let payload = json!({ "item": item.to_json() });
    std::thread::spawn(move || {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(2))
            .timeout(Duration::from_secs(3))
            .build();
        let _ = agent
            .post(&url)
            .set("Content-Type", "application/json")
            .send_json(payload);
    });
}

fn mental_models_overlap(old: &HindsightItem, new_content: &str, new_entities: &[String]) -> bool {
    let old_toks: HashSet<String> = tokenize(&old.content).into_iter().collect();
    let new_toks: HashSet<String> = tokenize(new_content).into_iter().collect();
    if old_toks.is_empty() || new_toks.is_empty() {
        return false;
    }
    let inter = old_toks.intersection(&new_toks).count();
    let union = old_toks.union(&new_toks).count().max(1);
    let jaccard = (inter as f64) / (union as f64);
    let entity_hits = old
        .entities
        .iter()
        .filter(|oe| new_entities.iter().any(|ne| oe.eq_ignore_ascii_case(ne)))
        .count();
    jaccard >= 0.40 || (entity_hits >= 2 && inter >= 3)
}

fn opinions_contradict_or_update(old: &HindsightItem, new_content: &str, new_entities: &[String]) -> bool {
    let new_low = new_content.to_ascii_lowercase();
    let old_low = old.content.to_ascii_lowercase();
    let entity_overlap = if !old.entities.is_empty() && !new_entities.is_empty() {
        old.entities.iter().any(|oe| {
            new_entities
                .iter()
                .any(|ne| oe.eq_ignore_ascii_case(ne))
        })
    } else {
        false
    };
    let old_toks: HashSet<String> = tokenize(&old_low).into_iter().collect();
    let new_toks: HashSet<String> = tokenize(&new_low).into_iter().collect();
    let shared = old_toks.intersection(&new_toks).count();
    let has_revision_cue = new_low.contains("instead of")
        || new_low.contains("rather than")
        || new_low.contains("no longer")
        || new_low.contains("switched to")
        || new_low.contains("prefer ")
        || new_low.contains("not ")
        || new_low.contains("never ");
    (entity_overlap && (shared >= 2 || has_revision_cue))
        || (shared >= 3 && has_revision_cue)
}

pub fn memory_retain(
    person_data_dir: &Path,
    args: &Value,
) -> Result<HindsightItem, (u16, String)> {
    let kind = normalize_kind(args["kind"].as_str().unwrap_or("world")).ok_or_else(|| {
        (
            400,
            "kind must be one of: world, experience, opinion, mental_model".to_string(),
        )
    })?;
    let content = args["content"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| (400, "memory_retain requires non-empty 'content'".to_string()))?;

    if content.contains('\0') {
        return Err((400, "memory content cannot contain null bytes".to_string()));
    }
    if contains_secret_pattern(content) {
        return Err((
            400,
            "rejected: hindsight memory cannot store secrets, tokens, or credentials".to_string(),
        ));
    }

    let entities: Vec<String> = crate::tools::string_list(&args["entities"])
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && !contains_secret_pattern(s))
        .take(24)
        .collect();
    let confidence = (args["confidence"].as_f64().unwrap_or(0.85) as f32).clamp(0.0, 1.0);
    let source_session_id = args["source_session_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("main")
        .to_string();

    let now = now_millis();
    // When it happened: what the agent says, else what the text says ("we shipped it yesterday"). A mental model is of now.
    let occurred = if kind == "mental_model" { None } else { occurred_span(args["occurred"].as_str(), content, now) };
    let seq = NEXT_HM_SEQ.fetch_add(1, Ordering::SeqCst);
    let id = format!("hm-{now}-{seq}");

    let item = {
        lock_file!(bank_path(person_data_dir));
        let mut items = load_unlocked(person_data_dir);
        let entities = resolve_entities(&items, entities, now);
        // Saying what the bank already knows is one more proof, not a second memory.
        if kind != "mental_model" {
            if let Some(at) = find_duplicate(&items, kind, content) {
                let old = &mut items[at];
                old.proof_count = old.proof_count.saturating_add(1);
                old.confidence = old.confidence.max(confidence);
                old.updated_ms = now;
                for e in entities {
                    if old.entities.len() < 24 && !old.entities.iter().any(|x| x.eq_ignore_ascii_case(&e)) {
                        old.entities.push(e);
                    }
                }
                let item = old.clone();
                save_unlocked(person_data_dir, &items).map_err(|e| (500, e))?;
                return Ok(item);
            }
        }
        let item = HindsightItem {
            id: id.clone(),
            kind: kind.to_string(),
            content: truncate(content, 1600),
            entities: entities.clone(),
            confidence,
            proof_count: 1,
            source_session_id,
            superseded_by: None,
            occurred_start_ms: occurred.map(|o| o.0),
            occurred_end_ms: occurred.map(|o| o.1),
            created_ms: now,
            updated_ms: now,
        };
        // Contradiction / belief revision for opinions
        if kind == "opinion" {
            for existing in &mut items {
                if existing.kind == "opinion"
                    && existing.superseded_by.is_none()
                    && opinions_contradict_or_update(existing, &item.content, &entities)
                {
                    existing.superseded_by = Some(id.clone());
                    existing.confidence = (existing.confidence * 0.4).min(0.35);
                    existing.updated_ms = now;
                }
            }
        } else if kind == "mental_model" {
            for existing in &mut items {
                if existing.kind == "mental_model"
                    && existing.superseded_by.is_none()
                    && mental_models_overlap(existing, &item.content, &entities)
                {
                    existing.superseded_by = Some(id.clone());
                    existing.confidence = (existing.confidence * 0.5).min(0.45);
                    existing.updated_ms = now;
                }
            }
        }
        items.push(item.clone());
        evict(&mut items, MAX_ITEMS, &id);
        save_unlocked(person_data_dir, &items).map_err(|e| (500, e))?;
        item
    };

    maybe_mirror_hindsight(person_data_dir, &item);
    Ok(item)
}

pub fn memory_recall(
    person_data_dir: &Path,
    query: &str,
    kind_filter: Option<&str>,
    top: usize,
) -> Vec<HindsightItem> {
    lock_file!(bank_path(person_data_dir));
    let mut items: Vec<HindsightItem> = load_unlocked(person_data_dir)
        .into_iter()
        .filter(|i| i.superseded_by.is_none())
        .collect();
    if let Some(raw_k) = kind_filter.map(str::trim).filter(|s| !s.is_empty()) {
        match normalize_kind(raw_k) {
            Some(k) => items.retain(|i| i.kind == k),
            None => return Vec::new(),
        }
    }
    let cap = top.clamp(1, 50);
    if tokenize(query).is_empty() {
        // Nothing to match: the newest and most trusted.
        items.sort_by(|a, b| {
            b.updated_ms
                .cmp(&a.updated_ms)
                .then_with(|| b.confidence.partial_cmp(&a.confidence).unwrap_or(std::cmp::Ordering::Equal))
        });
        items.truncate(cap);
        return items;
    }
    crate::hindsight_recall::rank(items, query, now_millis(), cap, &crate::embed_model::current())
}

/// Every memory, including ones a newer belief replaced: the brain map draws the whole history.
pub fn memory_all(person_data_dir: &Path) -> Vec<HindsightItem> {
    lock_file!(bank_path(person_data_dir));
    load_unlocked(person_data_dir)
}

/// Hindsight's temporal link: memories made within a day of each other, weight `1 - gap/24h` but never below 0.3.
pub(crate) const TEMPORAL_WINDOW_MS: u64 = 24 * 3_600_000;

/// Links between memories as Hindsight builds them: `semantic` (similar wording) and `temporal` (made close in time).
/// Each memory keeps its `per_unit` strongest links of each kind, as Hindsight caps links per memory.
pub fn memory_links(items: &[HindsightItem], per_unit: usize) -> Vec<Value> {
    let emb = crate::embed_model::current();
    let vecs: Vec<Vec<f32>> = items.iter().map(|i| emb.vec(&format!("{} {}", i.entities.join(" "), i.content))).collect();
    let n = items.len();
    let mut sem: Vec<Vec<(usize, f32)>> = vec![Vec::new(); n];
    let mut time: Vec<Vec<(usize, f32)>> = vec![Vec::new(); n];
    for i in 0..n {
        for j in i + 1..n {
            let sim = crate::embed_model::cosine(&vecs[i], &vecs[j]);
            if sim >= emb.cut().link {
                sem[i].push((j, sim));
                sem[j].push((i, sim));
            }
            let gap = event_date(&items[i]).abs_diff(event_date(&items[j]));
            if gap <= TEMPORAL_WINDOW_MS {
                let w = (1.0 - gap as f32 / TEMPORAL_WINDOW_MS as f32).max(0.3);
                time[i].push((j, w));
                time[j].push((i, w));
            }
        }
    }
    let mut kept: HashMap<(usize, usize, &'static str), f32> = HashMap::new();
    for (kind, lists) in [("semantic", sem), ("temporal", time)] {
        for (i, mut list) in lists.into_iter().enumerate() {
            list.sort_by(|x, y| y.1.partial_cmp(&x.1).unwrap_or(std::cmp::Ordering::Equal));
            for (j, w) in list.into_iter().take(per_unit) {
                kept.insert((i.min(j), i.max(j), kind), w);
            }
        }
    }
    let mut out: Vec<Value> = kept
        .into_iter()
        .map(|((i, j, kind), w)| json!({ "a": items[i].id, "b": items[j].id, "kind": kind, "weight": (w * 100.0).round() / 100.0 }))
        .collect();
    out.sort_by(|x, y| (x["a"].as_str(), x["b"].as_str(), x["kind"].as_str()).cmp(&(y["a"].as_str(), y["b"].as_str(), y["kind"].as_str())));
    out
}

/// "Forget that": drop one memory. Returns false when there is no such memory.
pub fn memory_forget(person_data_dir: &Path, id: &str) -> Result<bool, String> {
    lock_file!(bank_path(person_data_dir));
    let mut items = load_unlocked(person_data_dir);
    let before = items.len();
    items.retain(|i| i.id != id);
    if items.len() == before {
        return Ok(false);
    }
    save_unlocked(person_data_dir, &items)?;
    Ok(true)
}

pub fn memory_counts(person_data_dir: &Path) -> Value {
    lock_file!(bank_path(person_data_dir));
    let items = load_unlocked(person_data_dir);
    let mut world = 0usize;
    let mut experience = 0usize;
    let mut opinion = 0usize;
    let mut mental_model = 0usize;
    for it in &items {
        if it.superseded_by.is_some() {
            continue;
        }
        match it.kind.as_str() {
            "world" => world += 1,
            "experience" => experience += 1,
            "opinion" => opinion += 1,
            "mental_model" => mental_model += 1,
            _ => {}
        }
    }
    json!({
        "world": world,
        "experience": experience,
        "opinion": opinion,
        "mental_model": mental_model,
    })
}

fn dedup_points<'a>(items: impl Iterator<Item = &'a HindsightItem>, max_items: usize, with_conf: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen_norm: Vec<HashSet<String>> = Vec::new();
    for it in items {
        let toks: HashSet<String> = tokenize(&it.content).into_iter().collect();
        let is_dup = seen_norm.iter().any(|prev| {
            if prev.is_empty() || toks.is_empty() {
                return false;
            }
            let inter = prev.intersection(&toks).count();
            let union = prev.union(&toks).count().max(1);
            (inter as f64) / (union as f64) >= 0.75
        });
        if is_dup {
            continue;
        }
        seen_norm.push(toks);
        let text = if with_conf {
            format!("{} (conf {:.2})", truncate(&it.content, 140), it.confidence)
        } else {
            truncate(&it.content, 160)
        };
        out.push(text);
        if out.len() >= max_items {
            break;
        }
    }
    out
}

fn try_llm_synthesize_mental_model(
    cfg: &crate::Config,
    person_data_dir: &Path,
    topic: &str,
    candidates: &[HindsightItem],
) -> Option<(String, Vec<String>)> {
    if !cfg.model_configured() || candidates.is_empty() {
        return None;
    }
    let digest: Vec<Value> = candidates
        .iter()
        .take(12)
        .map(|c| {
            let safe_txt = crate::tripwire::redact(&crate::connectors::redact_for_person(
                person_data_dir,
                &c.content,
            ));
            json!({
                "kind": c.kind,
                "confidence": c.confidence,
                "entities": c.entities,
                "content": truncate(&safe_txt, 240),
            })
        })
        .collect();
    let system = concat!(
        "You consolidate an employee agent's Hindsight memories into one concise, durable mental model.\n",
        "Rules:\n",
        "- Never include secrets, tokens, or internal engine names.\n",
        "- Resolve contradictions in favor of higher-confidence / newer preferences.\n",
        "- Reply with strictly valid JSON: {\"summary\": \"<1-3 crisp sentences>\", \"entities\": [\"...\"]}"
    );
    let user = json!({
        "topic": topic,
        "memories": digest,
    })
    .to_string();
    let messages = vec![
        json!({ "role": "system", "content": system }),
        json!({ "role": "user", "content": user }),
    ];
    let (reply, _) = crate::call_model_with_usage(cfg, "ergon-hindsight-reflect", &messages).ok()?;
    let raw_summary = reply
        .get("summary")
        .or_else(|| reply.get("mental_model"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let clean_summary = crate::contracts::scrub_user_text(&crate::tripwire::redact(raw_summary));
    if contains_secret_pattern(&clean_summary) || clean_summary.contains('\0') {
        return None;
    }
    let entities: Vec<String> = reply
        .get("entities")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|e| e.as_str().map(str::trim))
                .filter(|s| !s.is_empty() && !contains_secret_pattern(s))
                .take(12)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    Some((truncate(&clean_summary, 900), entities))
}

pub fn memory_reflect(
    person_data_dir: &Path,
    topic_opt: Option<&str>,
    query_opt: Option<&str>,
) -> Result<Value, (u16, String)> {
    memory_reflect_with_cfg(None, person_data_dir, topic_opt, query_opt)
}

pub fn memory_reflect_with_cfg(
    cfg: Option<&crate::Config>,
    person_data_dir: &Path,
    topic_opt: Option<&str>,
    query_opt: Option<&str>,
) -> Result<Value, (u16, String)> {
    let topic = topic_opt
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("workspace patterns and employee preferences");
    let query = query_opt
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(topic);

    let candidates = {
        let mut matched = memory_recall(person_data_dir, query, None, 12);
        matched.retain(|i| i.kind != "mental_model");
        if matched.is_empty() {
            lock_file!(bank_path(person_data_dir));
            load_unlocked(person_data_dir)
                .into_iter()
                .filter(|i| i.superseded_by.is_none() && i.kind != "mental_model")
                .take(12)
                .collect::<Vec<_>>()
        } else {
            matched
        }
    };

    let source_count = candidates.len();
    let mut entity_set: Vec<String> = Vec::new();
    for c in &candidates {
        for e in &c.entities {
            if !entity_set.iter().any(|x| x.eq_ignore_ascii_case(e)) && entity_set.len() < 12 {
                entity_set.push(e.clone());
            }
        }
    }

    let (summary, synthesized_by) = if let Some((llm_summary, llm_entities)) =
        cfg.and_then(|c| try_llm_synthesize_mental_model(c, person_data_dir, topic, &candidates))
    {
        for e in llm_entities {
            if !entity_set.iter().any(|x| x.eq_ignore_ascii_case(&e)) && entity_set.len() < 12 {
                entity_set.push(e);
            }
        }
        (llm_summary, "llm")
    } else {
        let world_pts = dedup_points(candidates.iter().filter(|i| i.kind == "world"), 4, false);
        let exp_pts = dedup_points(candidates.iter().filter(|i| i.kind == "experience"), 4, false);
        let op_pts = dedup_points(candidates.iter().filter(|i| i.kind == "opinion"), 4, true);

        let mut sections = Vec::new();
        if !world_pts.is_empty() {
            sections.push(format!("Facts: {}", world_pts.join("; ")));
        }
        if !exp_pts.is_empty() {
            sections.push(format!("Experience: {}", exp_pts.join("; ")));
        }
        if !op_pts.is_empty() {
            sections.push(format!("Preferences & beliefs: {}", op_pts.join("; ")));
        }
        let det_summary = if sections.is_empty() {
            format!("Mental model for {topic}: awaiting initial facts and run experiences.")
        } else {
            format!("Mental model ({topic}): {}", sections.join(" | "))
        };
        (crate::contracts::scrub_user_text(&det_summary), "deterministic")
    };

    let model_item = memory_retain(
        person_data_dir,
        &json!({
            "kind": "mental_model",
            "content": summary,
            "entities": entity_set,
            "confidence": 0.9,
            "source_session_id": "reflect",
        }),
    )?;

    let superseded_count = {
        lock_file!(bank_path(person_data_dir));
        load_unlocked(person_data_dir)
            .into_iter()
            .filter(|i| i.kind == "mental_model" && i.superseded_by.as_deref() == Some(model_item.id.as_str()))
            .count()
    };

    Ok(json!({
        "ok": true,
        "mental_model": model_item.to_json(),
        "source_count": source_count,
        "synthesized_by": synthesized_by,
        "superseded_count": superseded_count,
    }))
}

pub fn render_hindsight_for_prompt(person_data_dir: &Path, task: Option<&str>) -> String {
    let models = memory_recall(person_data_dir, task.unwrap_or(""), Some("mental_model"), 2);
    let mut facts = memory_recall(person_data_dir, task.unwrap_or(""), None, 5);
    facts.retain(|f| f.kind != "mental_model");

    if models.is_empty() && facts.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "\n\n         HINDSIGHT MEMORY BANK (your structured memory across sessions):",
    );
    for m in models {
        out.push_str(&format!("\n         - [mental_model] {}", truncate(&m.content, 260)));
    }
    for f in facts.into_iter().take(4) {
        out.push_str(&format!(
            "\n         - [{} | conf {:.2}] {}",
            f.kind,
            f.confidence,
            truncate(&f.content, 200)
        ));
    }
    out
}
