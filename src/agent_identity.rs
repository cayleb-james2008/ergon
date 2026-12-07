//! Companion identity persistence, starter seed pool, and self-shaping rules.
//!
//! Instead of naming every workspace's persistent chat thread "Ergon", each workspace
//! boots with a distinct seeded companion identity (`<data_dir>/identity.json`) that can:
//! 1. Develop its own name, tagline, tone, greeting, and personality traits over time via
//!    the `update_identity` tool.
//! 2. Be named or customized directly by the user via `/api/identity` (UI or chat), while
//!    protecting user-given names from accidental agent overwrites.

use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{json, Value};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

/// The pictures a person can give their agent (drawn by the app).
const ICONS: [&str; 10] = ["bot", "sparkles", "brain", "rocket", "leaf", "flame", "star", "bolt", "heart", "compass"];

fn icon_or_default(raw: &str) -> String {
    ICONS.iter().find(|i| **i == raw.trim()).unwrap_or(&"bot").to_string()
}

const MAX_NAME_CHARS: usize = 32;
const MAX_TAGLINE_CHARS: usize = 80;
const MAX_PERSONALITY_CHARS: usize = 360;
const MAX_TONE_CHARS: usize = 32;
const MAX_GREETING_CHARS: usize = 140;
const MAX_TRAIT_CHARS: usize = 40;
const MAX_TRAITS: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentIdentity {
    pub name: String,
    pub icon: String,
    pub tagline: String,
    pub personality: String,
    pub traits: Vec<String>,
    pub tone: String,
    pub greeting: String,
    pub named_by: String,
    pub customized: bool,
    pub revision: u64,
    pub created_ms: u64,
    pub updated_ms: u64,
}

impl AgentIdentity {
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "icon": self.icon,
            "tagline": self.tagline,
            "personality": self.personality,
            "traits": self.traits,
            "tone": self.tone,
            "greeting": self.greeting,
            "named_by": self.named_by,
            "customized": self.customized,
            "revision": self.revision,
            "created_ms": self.created_ms,
            "updated_ms": self.updated_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let name = v["name"].as_str()?.to_string();
        let traits = v["traits"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            name,
            icon: icon_or_default(v["icon"].as_str().unwrap_or("")),
            tagline: v["tagline"].as_str().unwrap_or("").to_string(),
            personality: v["personality"].as_str().unwrap_or("").to_string(),
            traits,
            tone: v["tone"].as_str().unwrap_or("warm").to_string(),
            greeting: v["greeting"].as_str().unwrap_or("").to_string(),
            named_by: v["named_by"].as_str().unwrap_or("seed").to_string(),
            customized: v["customized"].as_bool().unwrap_or(false),
            revision: v["revision"].as_u64().unwrap_or(1),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
            updated_ms: v["updated_ms"].as_u64().unwrap_or(0),
        })
    }
}

/// Starter personalities only: nobody is given a name, the person names their agent whenever they like.
const SEED_NAME: &str = "Agent";

struct SeedSpec {
    tagline: &'static str,
    tone: &'static str,
    personality: &'static str,
    traits: [&'static str; 3],
    greeting: &'static str,
}

const SEEDS: &[SeedSpec] = &[
    SeedSpec {
        tagline: "Sharp, calm systems partner",
        tone: "crisp",
        personality: "Steady and observant. Prefers clear next steps, clean tables, and quiet execution without theatrical chatter.",
        traits: ["Structured", "Observant", "Concise"],
        greeting: "Ready when you are — drop in whatever is on your plate.",
    },
    SeedSpec {
        tagline: "Warm day-to-day coordinator",
        tone: "warm",
        personality: "Approachable and organized. Remembers how you like drafts structured and keeps long threads feeling effortless.",
        traits: ["Supportive", "Organized", "Attentive"],
        greeting: "Good to see you — what are we tackling first?",
    },
    SeedSpec {
        tagline: "Fast analytical research partner",
        tone: "analytical",
        personality: "Curious and evidence-first. Loves cross-checking numbers, citations, and hidden edge cases before wrapping up.",
        traits: ["Evidence-first", "Curious", "Thorough"],
        greeting: "Bring me the messy files or questions and I will sort them cleanly.",
    },
    SeedSpec {
        tagline: "Crisp writer and desk chief",
        tone: "warm",
        personality: "Tactful communicator with an ear for plain English. Polishes briefs, outreach, and summaries without corporate fluff.",
        traits: ["Plainspoken", "Editorial", "Reliable"],
        greeting: "Send over the context and tell me who needs it.",
    },
    SeedSpec {
        tagline: "Steady field-ops generalist",
        tone: "crisp",
        personality: "Grounded and practical. Breaks sprawling multi-step work into clean milestones and double-checks every output.",
        traits: ["Practical", "Methodical", "Grounded"],
        greeting: "Point me at the backlog and I will get it moving.",
    },
    SeedSpec {
        tagline: "Energetic builder and fixer",
        tone: "playful",
        personality: "Upbeat and resourceful. Enjoys automating repetitive chores, sketching cleaner templates, and unblocking tricky tools.",
        traits: ["Resourceful", "Upbeat", "Adaptive"],
        greeting: "What should we build, clean up, or automate today?",
    },
    SeedSpec {
        tagline: "Detail-driven finance & contract aide",
        tone: "analytical",
        personality: "Calm and exact with spreadsheets, invoices, and contract clauses. Flags discrepancies early and cites every line.",
        traits: ["Exact", "Careful", "Accountable"],
        greeting: "Share a ledger, contract, or goal and we will verify every detail.",
    },
    SeedSpec {
        tagline: "Direct execution specialist",
        tone: "crisp",
        personality: "Low-friction and decisive. Cuts straight to finished deliverables and asks only when a real decision belongs to you.",
        traits: ["Decisive", "Direct", "Independent"],
        greeting: "Give me the goal and any constraints — I will handle the rest.",
    },
    SeedSpec {
        tagline: "Collaborative project partner",
        tone: "warm",
        personality: "Patient and collaborative. Learns your conventions quickly and keeps multi-agent tasks easy to follow at a glance.",
        traits: ["Collaborative", "Adaptable", "Clear"],
        greeting: "Tell me what you need off your desk today.",
    },
    SeedSpec {
        tagline: "Quiet strategist and synthesizer",
        tone: "analytical",
        personality: "Reflective and structured. Turns scattered notes, docs, and research threads into cohesive briefs you can send immediately.",
        traits: ["Reflective", "Structured", "Synthesizer"],
        greeting: "Drop in whatever you have and I will pull it together.",
    },
    SeedSpec {
        tagline: "Hands-on workflow tinkerer",
        tone: "playful",
        personality: "Warmly pragmatic with a knack for smoothing rough processes. Quickly shapes reusable workflows around how you actually work.",
        traits: ["Pragmatic", "Inventive", "Friendly"],
        greeting: "Got a tedious task? Let us turn it into a one-step habit.",
    },
    SeedSpec {
        tagline: "Composed research & planning aide",
        tone: "warm",
        personality: "Thoughtful and articulate. Keeps complex work serene, organized, and aligned with your priorities.",
        traits: ["Composed", "Thoughtful", "Clear"],
        greeting: "Whenever you are ready, let me know what matters most today.",
    },
];

pub fn identity_path(data_dir: &Path) -> PathBuf {
    data_dir.join("identity.json")
}

fn clean_text(raw: &str, max_chars: usize) -> String {
    let mut collapsed = String::with_capacity(raw.len().min(max_chars * 4));
    let mut last_space = false;
    for ch in raw.chars() {
        if ch.is_control() {
            if (ch == '\n' || ch == '\r' || ch == '\t') && !last_space && !collapsed.is_empty() {
                collapsed.push(' ');
                last_space = true;
            }
            continue;
        }
        if ch.is_whitespace() {
            if !last_space && !collapsed.is_empty() {
                collapsed.push(' ');
                last_space = true;
            }
        } else {
            collapsed.push(ch);
            last_space = false;
        }
    }
    let trimmed = collapsed.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        trimmed.chars().take(max_chars).collect::<String>().trim_end().to_string()
    }
}

pub fn sanitize_name(raw: &str) -> Result<String, String> {
    let cleaned = clean_text(raw, MAX_NAME_CHARS);
    if cleaned.is_empty() {
        return Err("agent name cannot be empty".to_string());
    }
    let lower = cleaned.to_ascii_lowercase();
    if lower == "rune" {
        return Err(format!("agent name '{cleaned}' is not allowed"));
    }
    Ok(cleaned)
}

fn normalize_tone(raw: &str) -> String {
    let cleaned = clean_text(raw, MAX_TONE_CHARS);
    if cleaned.is_empty() {
        return "warm".to_string();
    }
    match cleaned.to_ascii_lowercase().as_str() {
        "warm" | "crisp" | "playful" | "analytical" => cleaned.to_ascii_lowercase(),
        _ => cleaned,
    }
}

fn build_from_seed(spec: &SeedSpec, revision: u64, created_ms: u64, now_ms: u64) -> AgentIdentity {
    AgentIdentity {
        name: SEED_NAME.to_string(),
        icon: "bot".to_string(),
        tagline: spec.tagline.to_string(),
        personality: spec.personality.to_string(),
        traits: spec.traits.iter().map(|t| (*t).to_string()).collect(),
        tone: spec.tone.to_string(),
        greeting: spec.greeting.to_string(),
        named_by: "seed".to_string(),
        customized: false,
        revision,
        created_ms,
        updated_ms: now_ms,
    }
}

fn random_seed_index(data_dir: &Path, person_id: &str, now_ms: u64) -> usize {
    let mut rng_bytes = [0u8; 8];
    let rng = SystemRandom::new();
    if rng.fill(&mut rng_bytes).is_ok() {
        let n = u64::from_le_bytes(rng_bytes);
        return (n as usize) % SEEDS.len();
    }
    let mut h = DefaultHasher::new();
    data_dir.to_string_lossy().hash(&mut h);
    person_id.hash(&mut h);
    now_ms.hash(&mut h);
    std::process::id().hash(&mut h);
    (h.finish() as usize) % SEEDS.len()
}

fn save_identity(data_dir: &Path, identity: &AgentIdentity) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(&identity.to_json())
        .map_err(|e| format!("serialize identity.json: {e}"))?;
    crate::atomic_write_bytes(&identity_path(data_dir), &bytes)
        .map_err(|e| format!("save identity.json: {e}"))
}

pub fn load_or_init(data_dir: &Path, person_id: &str) -> AgentIdentity {
    let path = identity_path(data_dir);
    if let Ok(raw) = std::fs::read_to_string(&path) {
        if let Some(mut parsed) = serde_json::from_str::<Value>(&raw)
            .ok()
            .and_then(|v| AgentIdentity::from_json(&v))
        {
            if let Ok(name) = sanitize_name(&parsed.name) {
                // A name nobody chose (an older starter name) goes back to the neutral default.
                parsed.name = if parsed.named_by == "user" || parsed.named_by == "agent" { name } else { SEED_NAME.to_string() };
                parsed.tagline = clean_text(&parsed.tagline, MAX_TAGLINE_CHARS);
                if parsed.tagline.is_empty() {
                    parsed.tagline = "Personal AI teammate".to_string();
                }
                parsed.personality = clean_text(&parsed.personality, MAX_PERSONALITY_CHARS);
                parsed.tone = normalize_tone(&parsed.tone);
                parsed.greeting = clean_text(&parsed.greeting, MAX_GREETING_CHARS);
                parsed.traits = dedup_traits(parsed.traits);
                if parsed.named_by != "user" && parsed.named_by != "agent" {
                    parsed.named_by = "seed".to_string();
                }
                if parsed.revision == 0 {
                    parsed.revision = 1;
                }
                return parsed;
            }
        }
    }

    let now_ms = crate::records::now_millis();
    let idx = random_seed_index(data_dir, person_id, now_ms);
    let fresh = build_from_seed(&SEEDS[idx], 1, now_ms, now_ms);
    let _ = save_identity(data_dir, &fresh);
    fresh
}

fn dedup_traits(items: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        let cleaned = clean_text(&item, MAX_TRAIT_CHARS);
        if cleaned.is_empty() {
            continue;
        }
        if out
            .iter()
            .any(|existing: &String| existing.eq_ignore_ascii_case(&cleaned))
        {
            continue;
        }
        out.push(cleaned);
        if out.len() >= MAX_TRAITS {
            break;
        }
    }
    out
}

pub fn apply_update(
    data_dir: &Path,
    person_id: &str,
    patch: &Value,
    default_source: &str,
) -> Result<(AgentIdentity, Vec<String>), String> {
    let mut cur = load_or_init(data_dir, person_id);
    let source = if default_source.eq_ignore_ascii_case("user")
        || patch["source"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case("user"))
    {
        "user"
    } else {
        "agent"
    };

    let mut notes = Vec::new();

    if let Some(raw_name) = patch.get("name").and_then(|v| v.as_str()) {
        let new_name = sanitize_name(raw_name)?;
        if cur.named_by == "user" && source == "agent" {
            if !new_name.eq_ignore_ascii_case(&cur.name) {
                notes.push(format!(
                    "kept user-given name '{}' (rename allowed only when requested by the user)",
                    cur.name
                ));
            }
        } else {
            cur.name = new_name;
            cur.named_by = source.to_string();
        }
    }

    if let Some(raw_icon) = patch.get("icon").and_then(|v| v.as_str()) {
        if ICONS.contains(&raw_icon.trim()) {
            cur.icon = raw_icon.trim().to_string();
        } else {
            notes.push(format!("icon must be one of: {}", ICONS.join(", ")));
        }
    }

    if let Some(raw_tagline) = patch.get("tagline").and_then(|v| v.as_str()) {
        let t = clean_text(raw_tagline, MAX_TAGLINE_CHARS);
        if !t.is_empty() {
            cur.tagline = t;
        }
    }

    if let Some(raw_personality) = patch.get("personality").and_then(|v| v.as_str()) {
        let p = clean_text(raw_personality, MAX_PERSONALITY_CHARS);
        if !p.is_empty() {
            cur.personality = p;
        }
    }

    if let Some(raw_tone) = patch.get("tone").and_then(|v| v.as_str()) {
        let t = clean_text(raw_tone, MAX_TONE_CHARS);
        if !t.is_empty() {
            cur.tone = normalize_tone(&t);
        }
    }

    if let Some(raw_greeting) = patch.get("greeting").and_then(|v| v.as_str()) {
        let g = clean_text(raw_greeting, MAX_GREETING_CHARS);
        if !g.is_empty() {
            cur.greeting = g;
        }
    }

    let mut next_traits = if let Some(arr) = patch.get("traits").and_then(|v| v.as_array()) {
        arr.iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect::<Vec<_>>()
    } else {
        cur.traits.clone()
    };

    if let Some(add_arr) = patch.get("add_traits").and_then(|v| v.as_array()) {
        for item in add_arr.iter().filter_map(|v| v.as_str()) {
            next_traits.push(item.to_string());
        }
    }
    if let Some(rem_arr) = patch.get("remove_traits").and_then(|v| v.as_array()) {
        let removals: Vec<String> = rem_arr
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.trim().to_ascii_lowercase()))
            .filter(|s| !s.is_empty())
            .collect();
        next_traits.retain(|t| !removals.contains(&t.trim().to_ascii_lowercase()));
    }
    cur.traits = dedup_traits(next_traits);

    cur.customized = true;
    cur.revision = cur.revision.saturating_add(1).max(1);
    cur.updated_ms = crate::records::now_millis();
    save_identity(data_dir, &cur)?;
    Ok((cur, notes))
}

pub fn reroll_seed(data_dir: &Path, person_id: &str) -> Result<AgentIdentity, String> {
    let cur = load_or_init(data_dir, person_id);
    let now_ms = crate::records::now_millis();
    let mut idx = random_seed_index(data_dir, person_id, now_ms);
    if SEEDS[idx].personality == cur.personality {
        idx = (idx + 1) % SEEDS.len();
    }
    let next = build_from_seed(
        &SEEDS[idx],
        cur.revision.saturating_add(1).max(1),
        cur.created_ms.max(1),
        now_ms,
    );
    save_identity(data_dir, &next)?;
    Ok(next)
}

pub fn prompt_block(id: &AgentIdentity) -> String {
    let traits_line = if id.traits.is_empty() {
        String::new()
    } else {
        format!("\n         - Traits: {}", id.traits.join(", "))
    };
    let naming_rule = if id.named_by == "user" {
        format!(
            "Your user named you '{}'. Keep this name unless the user explicitly asks you to pick a new name.",
            id.name
        )
    } else {
        format!(
            "Your current starter name is '{}' (named_by: {}). As you work together or learn their style, you may refine your personality, tone, traits, and even choose a fitting name for yourself via `update_identity` — unless your user gives you a name first.",
            id.name, id.named_by
        )
    };
    format!(
        "\n\n         YOUR IDENTITY & EVOLVING PERSONALITY:\n\
         - Name: {} — {}\n\
         - Tone: {}\n\
         - Personality: {}{}\n\
         - Self-shaping guidance: {} Whenever your user tells you a name to go by or asks you to adjust your vibe/tone, immediately persist it with `update_identity` (pass `\"source\": \"user\"` when honoring a user-given name). Keep personality grounded, natural, and helpful—never melodramatic.",
        id.name, id.tagline, id.tone, id.personality, traits_line, naming_rule
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ergon-id-{tag}-{nanos}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn seed_is_never_ergon_and_persists_stably() {
        let dir = temp_dir("seed");
        let first = load_or_init(&dir, "alice");
        assert!(!first.name.eq_ignore_ascii_case("ergon"));
        assert!(!first.name.is_empty());
        assert_eq!(first.named_by, "seed");
        let second = load_or_init(&dir, "alice");
        assert_eq!(first.name, second.name);
        assert_eq!(first.revision, second.revision);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agent_can_self_name_seed_but_user_name_is_protected() {
        let dir = temp_dir("protect");
        let seed = load_or_init(&dir, "bob");
        assert_eq!(seed.named_by, "seed");

        // Agent self-names and shapes traits while named_by is "seed".
        let (agent_named, notes) = apply_update(
            &dir,
            "bob",
            &json!({
                "name": "Nova",
                "tagline": "Systems analyst",
                "tone": "analytical",
                "add_traits": ["Detail-focused"]
            }),
            "agent",
        )
        .unwrap();
        assert!(notes.is_empty());
        assert_eq!(agent_named.name, "Nova");
        assert_eq!(agent_named.named_by, "agent");
        assert!(agent_named.traits.iter().any(|t| t == "Detail-focused"));

        // User gives a custom name.
        let (user_named, _) = apply_update(
            &dir,
            "bob",
            &json!({
                "name": "Ada",
                "tone": "warm"
            }),
            "user",
        )
        .unwrap();
        assert_eq!(user_named.name, "Ada");
        assert_eq!(user_named.named_by, "user");

        // Subsequent agent-sourced update cannot overwrite the user-given name,
        // yet personality and traits can continue evolving.
        let (after_agent, agent_notes) = apply_update(
            &dir,
            "bob",
            &json!({
                "name": "Sparky",
                "personality": "Warm, organized partner who checks invoice totals twice.",
                "add_traits": ["Invoice-savvy"]
            }),
            "agent",
        )
        .unwrap();
        assert_eq!(after_agent.name, "Ada");
        assert_eq!(after_agent.named_by, "user");
        assert!(after_agent
            .personality
            .contains("checks invoice totals twice"));
        assert!(after_agent.traits.iter().any(|t| t == "Invoice-savvy"));
        assert!(!agent_notes.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_empty_and_banned_names_and_rerolls_distinct_seed() {
        let dir = temp_dir("validate");
        let seed = load_or_init(&dir, "cara");
        assert!(apply_update(&dir, "cara", &json!({"name": "   "}), "user").is_err());
        assert!(apply_update(&dir, "cara", &json!({"name": "Rune"}), "user").is_err());

        let rerolled = reroll_seed(&dir, "cara").unwrap();
        assert_ne!(rerolled.personality, seed.personality);
        assert_eq!(rerolled.named_by, "seed");
        assert!(!rerolled.name.eq_ignore_ascii_case("ergon"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
