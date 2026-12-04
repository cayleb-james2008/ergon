//! Fast Calibrated Multi-Question Triage Classifier (`decision_classifier.rs`).
//!
//! Deterministically evaluates batches of `choice`, `score`, or `abstain`
//! triage questions, producing calibrated `[0.0..=1.0]` confidence scores and
//! abstaining below threshold so ambiguous items route to human clarification.

use serde_json::{json, Value};

pub const DEFAULT_ABSTAIN_THRESHOLD: f64 = 0.55;

#[derive(Clone, Debug, PartialEq)]
pub struct ClassifiedDecision {
    pub question: String,
    pub kind: String,
    pub choice: Option<String>,
    pub score: f64,
    pub confidence: f64,
    pub abstain: bool,
    pub route: String,
    pub rationale: String,
}

impl ClassifiedDecision {
    pub fn to_json(&self) -> Value {
        json!({
            "question": self.question,
            "kind": self.kind,
            "choice": self.choice,
            "score": self.score,
            "confidence": self.confidence,
            "abstain": self.abstain,
            "route": self.route,
            "rationale": self.rationale,
        })
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn normalize_kind(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "score" | "priority" | "rank" => "score",
        "abstain" | "uncertain" => "abstain",
        _ => "choice",
    }
}

pub fn classify_one(
    question: &str,
    kind_raw: &str,
    options: &[String],
    context: &str,
    threshold: f64,
) -> ClassifiedDecision {
    let q_clean = crate::contracts::scrub_user_text(question.trim());
    let kind = normalize_kind(kind_raw);
    let combined = format!("{q_clean} {context}").to_ascii_lowercase();

    let ambiguity_markers = [
        "unclear",
        "ambiguous",
        "not sure",
        "unknown",
        "maybe",
        "depends",
        "missing info",
        "contradict",
        "tbd",
        "?",
    ];
    let high_signal_markers = [
        "urgent",
        "critical",
        "outage",
        "production",
        "revenue",
        "deadline",
        "invoice",
        "customer",
        "approve",
        "reject",
        "blocker",
        "security",
        "sla",
        "verified",
    ];
    let low_risk_markers = [
        "typo",
        "format",
        "summary",
        "summarize",
        "draft",
        "rename",
        "cleanup",
        "routine",
    ];

    let amb_hits = ambiguity_markers
        .iter()
        .filter(|m| **m != "?" && combined.contains(**m))
        .count();
    let sig_hits = high_signal_markers
        .iter()
        .filter(|m| combined.contains(**m))
        .count();
    let low_hits = low_risk_markers
        .iter()
        .filter(|m| combined.contains(**m))
        .count();

    let word_count = q_clean.split_whitespace().count();
    let mut confidence = 0.58;
    if word_count >= 5 {
        confidence += 0.12;
    } else if word_count <= 2 {
        confidence -= 0.22;
    }
    confidence += (sig_hits as f64) * 0.10 + (low_hits as f64) * 0.08;
    confidence -= (amb_hits as f64) * 0.18;
    if !context.trim().is_empty() {
        confidence += 0.08;
    }

    let mut chosen: Option<String> = None;
    if kind == "choice" && !options.is_empty() {
        let mut best_opt: Option<(usize, String)> = None;
        for opt in options {
            let opt_toks: Vec<&str> = opt
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|t| t.len() >= 3)
                .collect();
            let hits = opt_toks
                .iter()
                .filter(|t| combined.contains(&t.to_ascii_lowercase()))
                .count();
            if best_opt.as_ref().is_none_or(|(b, _)| hits > *b) {
                best_opt = Some((hits, opt.clone()));
            }
        }
        if let Some((hits, opt)) = best_opt {
            if hits > 0 {
                confidence += 0.12;
                chosen = Some(opt);
            } else if options.len() == 1 {
                chosen = Some(options[0].clone());
            }
        }
    }

    let clamped_conf = confidence.clamp(0.05, 0.99);
    let abstain = kind == "abstain"
        || clamped_conf < threshold
        || (kind == "choice" && !options.is_empty() && chosen.is_none() && amb_hits > 0);

    let score = round2(
        (40.0 + (sig_hits as f64) * 14.0 + (clamped_conf * 30.0) - (amb_hits as f64) * 12.0)
            .clamp(0.0, 100.0),
    );

    if !abstain && chosen.is_none() {
        chosen = if !options.is_empty() {
            Some(options[0].clone())
        } else if sig_hits > 0 {
            Some("escalate_priority".to_string())
        } else {
            Some("auto_handle".to_string())
        };
    }

    let route = if abstain {
        "human_clarify".to_string()
    } else if combined.contains("security")
        || combined.contains("outage")
        || combined.contains("contract")
    {
        "deep_review".to_string()
    } else if low_hits > 0 && sig_hits == 0 {
        "fast_auto".to_string()
    } else {
        "balanced_workflow".to_string()
    };

    let rationale = if abstain {
        format!(
            "Confidence {clamped_conf:.2} below threshold {threshold:.2}; requesting human clarification."
        )
    } else {
        let label = chosen.as_deref().unwrap_or("scored");
        format!(
            "Classified as '{label}' with confidence {clamped_conf:.2} -> route '{route}'."
        )
    };

    ClassifiedDecision {
        question: q_clean,
        kind: kind.to_string(),
        choice: if abstain { None } else { chosen },
        score,
        confidence: round2(clamped_conf),
        abstain,
        route,
        rationale,
    }
}

pub fn classify_batch(payload: &Value) -> Value {
    let threshold = payload["abstain_threshold"]
        .as_f64()
        .filter(|t| t.is_finite() && (0.1..=0.95).contains(t))
        .unwrap_or(DEFAULT_ABSTAIN_THRESHOLD);

    let items = payload["decisions"]
        .as_array()
        .or_else(|| payload["items"].as_array())
        .or_else(|| payload["questions"].as_array())
        .cloned()
        .unwrap_or_else(|| {
            if payload["question"].as_str().is_some() {
                vec![payload.clone()]
            } else {
                Vec::new()
            }
        });

    let mut out = Vec::with_capacity(items.len());
    for item in items.into_iter().take(50) {
        let q = item["question"]
            .as_str()
            .or_else(|| item["text"].as_str())
            .or_else(|| item.as_str())
            .unwrap_or("")
            .trim();
        if q.is_empty() {
            continue;
        }
        let kind = item["kind"].as_str().unwrap_or("choice");
        let context = item["context"].as_str().unwrap_or("");
        let options: Vec<String> = item["options"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        out.push(classify_one(q, kind, &options, context, threshold));
    }

    let abstain_count = out.iter().filter(|d| d.abstain).count();
    json!({
        "ok": true,
        "threshold": threshold,
        "total": out.len(),
        "abstain_count": abstain_count,
        "decisions": out.iter().map(ClassifiedDecision::to_json).collect::<Vec<_>>(),
    })
}

pub fn prioritize_batch(payload: &Value) -> Value {
    let threshold = payload["abstain_threshold"]
        .as_f64()
        .filter(|t| t.is_finite() && (0.1..=0.95).contains(t))
        .unwrap_or(DEFAULT_ABSTAIN_THRESHOLD);

    let items = payload["items"]
        .as_array()
        .or_else(|| payload["decisions"].as_array())
        .or_else(|| payload["tasks"].as_array())
        .cloned()
        .unwrap_or_default();

    let mut scored: Vec<ClassifiedDecision> = items
        .into_iter()
        .take(50)
        .filter_map(|item| {
            let q = item["question"]
                .as_str()
                .or_else(|| item["title"].as_str())
                .or_else(|| item["text"].as_str())
                .or_else(|| item.as_str())
                .unwrap_or("")
                .trim();
            if q.is_empty() {
                return None;
            }
            let context = item["context"].as_str().unwrap_or("");
            Some(classify_one(q, "score", &[], context, threshold))
        })
        .collect();

    scored.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.question.cmp(&b.question))
    });

    let decisions_json: Vec<Value> = scored.iter().map(ClassifiedDecision::to_json).collect();
    json!({
        "ok": true,
        "total": decisions_json.len(),
        "prioritized": decisions_json,
        "decisions": decisions_json,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifier_calibrates_confidence_and_abstains_when_ambiguous() {
        let res = classify_batch(&json!({
            "decisions": [
                {
                    "question": "Urgent production invoice SLA breach for customer Acme",
                    "kind": "choice",
                    "options": ["escalate invoice", "ignore"]
                },
                {
                    "question": "maybe unclear?",
                    "kind": "choice",
                    "options": ["alpha", "beta"]
                }
            ]
        }));
        let arr = res["decisions"].as_array().unwrap();
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0]["abstain"], false);
        assert_eq!(arr[0]["choice"], "escalate invoice");
        assert_eq!(arr[1]["abstain"], true);
        assert_eq!(arr[1]["route"], "human_clarify");
    }
}
