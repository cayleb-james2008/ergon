//! Multi-Model Tiered Router & Data Sovereignty Policy (`model_router.rs`).
//!
//! Routes tasks across `fast`, `balanced`, and `deep` tiers by complexity
//! (`triage`, `draft`, `analysis`, `coding`) while enforcing workspace Data
//! Sovereignty policies (`standard`, `zero_retention`, `local_only`).

use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};


pub fn routing_policy_path(root_data_dir: &Path) -> PathBuf {
    crate::company_db::company_dir(root_data_dir).join("routing_policy.json")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelTier {
    Fast,
    Balanced,
    Deep,
}

impl ModelTier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Balanced => "balanced",
            Self::Deep => "deep",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "fast" => Self::Fast,
            "deep" => Self::Deep,
            _ => Self::Balanced,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataSovereigntyPolicy {
    Standard,
    ZeroRetention,
    LocalOnly,
}

impl DataSovereigntyPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::ZeroRetention => "zero_retention",
            Self::LocalOnly => "local_only",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "standard" => Ok(Self::Standard),
            "zero_retention" | "zdr" => Ok(Self::ZeroRetention),
            "local_only" | "local" => Ok(Self::LocalOnly),
            other => Err(format!(
                "unsupported sovereignty_policy '{other}': expected standard, zero_retention, or local_only"
            )),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskComplexity {
    Triage,
    Draft,
    Analysis,
    Coding,
}

impl TaskComplexity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Triage => "triage",
            Self::Draft => "draft",
            Self::Analysis => "analysis",
            Self::Coding => "coding",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "triage" | "classify" | "quick" => Self::Triage,
            "analysis" | "research" | "review" => Self::Analysis,
            "coding" | "code" | "build" => Self::Coding,
            _ => Self::Draft,
        }
    }

    pub fn default_tier(self) -> ModelTier {
        match self {
            Self::Triage => ModelTier::Fast,
            Self::Draft => ModelTier::Balanced,
            Self::Analysis | Self::Coding => ModelTier::Deep,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RoutingPolicy {
    pub sovereignty_policy: String,
    pub soft_budget_usd: f64,
    /// What one seat's AI plan is worth a month, in dollars (0 = no plan limits to protect).
    pub allowance_monthly_usd: f64,
    /// A hard dollar cap per day for pay-per-token keys (0 = none).
    pub daily_cap_usd: f64,
    pub fast_model: String,
    pub balanced_model: String,
    pub deep_model: String,
    pub local_model: String,
    pub prefer_cache: bool,
    pub updated_ms: u64,
}

impl Default for RoutingPolicy {
    fn default() -> Self {
        Self {
            sovereignty_policy: "standard".to_string(),
            soft_budget_usd: 25.0,
            allowance_monthly_usd: 0.0,
            daily_cap_usd: 0.0,
            fast_model: "tier-fast".to_string(),
            balanced_model: "tier-balanced".to_string(),
            deep_model: "tier-deep".to_string(),
            local_model: "local-default".to_string(),
            prefer_cache: true,
            updated_ms: 0,
        }
    }
}

impl RoutingPolicy {
    pub fn to_json(&self) -> Value {
        json!({
            "sovereignty_policy": self.sovereignty_policy,
            "soft_budget_usd": self.soft_budget_usd,
            "allowance_monthly_usd": self.allowance_monthly_usd,
            "daily_cap_usd": self.daily_cap_usd,
            "fast_model": self.fast_model,
            "balanced_model": self.balanced_model,
            "deep_model": self.deep_model,
            "local_model": self.local_model,
            "prefer_cache": self.prefer_cache,
            "updated_ms": self.updated_ms,
        })
    }

    pub fn from_json(v: &Value) -> Self {
        let mut d = Self::default();
        if let Some(s) = v["sovereignty_policy"].as_str() {
            if let Ok(parsed) = DataSovereigntyPolicy::parse(s) {
                d.sovereignty_policy = parsed.as_str().to_string();
            }
        }
        if let Some(b) = v["soft_budget_usd"].as_f64() {
            if b.is_finite() && b > 0.0 {
                d.soft_budget_usd = (b * 100.0).round() / 100.0;
            }
        }
        for (field, target) in [
            ("allowance_monthly_usd", &mut d.allowance_monthly_usd),
            ("daily_cap_usd", &mut d.daily_cap_usd),
        ] {
            if let Some(n) = v[field].as_f64().filter(|n| n.is_finite() && *n >= 0.0) {
                *target = (n * 100.0).round() / 100.0;
            }
        }
        for (field, target) in [
            ("fast_model", &mut d.fast_model),
            ("balanced_model", &mut d.balanced_model),
            ("deep_model", &mut d.deep_model),
            ("local_model", &mut d.local_model),
        ] {
            if let Some(s) = v[field].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                *target = crate::tools::truncate(s, 80);
            }
        }
        if let Some(c) = v["prefer_cache"].as_bool() {
            d.prefer_cache = c;
        }
        d.updated_ms = v["updated_ms"].as_u64().unwrap_or(0);
        d
    }
}

pub fn load_routing_policy(root_data_dir: &Path) -> RoutingPolicy {
    lock_file!(routing_policy_path(root_data_dir));
    let Ok(raw) = std::fs::read_to_string(routing_policy_path(root_data_dir)) else {
        return RoutingPolicy::default();
    };
    serde_json::from_str::<Value>(&raw)
        .map(|v| RoutingPolicy::from_json(&v))
        .unwrap_or_default()
}

pub fn update_routing_policy(
    root_data_dir: &Path,
    patch: &Value,
) -> Result<RoutingPolicy, String> {
    lock_file!(routing_policy_path(root_data_dir));
    let mut current = std::fs::read_to_string(routing_policy_path(root_data_dir))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .map(|v| RoutingPolicy::from_json(&v))
        .unwrap_or_default();

    if let Some(raw_sov) = patch["sovereignty_policy"]
        .as_str()
        .or_else(|| patch["sovereignty_mode"].as_str())
    {
        let sov = DataSovereigntyPolicy::parse(raw_sov)?;
        current.sovereignty_policy = sov.as_str().to_string();
    }
    if let Some(budget) = patch["soft_budget_usd"]
        .as_f64()
        .or_else(|| patch["daily_budget_usd"].as_f64())
    {
        if !budget.is_finite() || budget <= 0.0 || budget > 1_000_000.0 {
            return Err("soft_budget_usd must be a positive number".to_string());
        }
        current.soft_budget_usd = (budget * 100.0).round() / 100.0;
    }
    for (field, target) in [
        ("allowance_monthly_usd", &mut current.allowance_monthly_usd),
        ("daily_cap_usd", &mut current.daily_cap_usd),
    ] {
        if let Some(n) = patch[field].as_f64() {
            if !n.is_finite() || !(0.0..=1_000_000.0).contains(&n) {
                return Err(format!("{field} must be 0 (off) or a positive number"));
            }
            *target = (n * 100.0).round() / 100.0;
        }
    }
    for (field, target) in [
        ("fast_model", &mut current.fast_model),
        ("balanced_model", &mut current.balanced_model),
        ("deep_model", &mut current.deep_model),
        ("local_model", &mut current.local_model),
    ] {
        if let Some(val) = patch[field].as_str().map(str::trim) {
            if val.is_empty() {
                return Err(format!("{field} cannot be empty"));
            }
            if crate::harness_memory::contains_secret_pattern(val)
                || crate::playbooks::contains_host_path(val)
            {
                return Err(format!("{field} cannot contain secrets or host paths"));
            }
            *target = crate::tools::truncate(val, 80);
        }
    }
    if let Some(prefer_cache) = patch["prefer_cache"].as_bool() {
        current.prefer_cache = prefer_cache;
    }
    current.updated_ms = now_millis();

    let dir = crate::company_db::company_dir(root_data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create company dir failed: {e}"))?;
    let bytes = serde_json::to_vec_pretty(&current.to_json())
        .map_err(|e| format!("serialize routing_policy.json: {e}"))?;
    atomic_write_bytes_with_mode(&routing_policy_path(root_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("write routing_policy.json: {e}"))?;
    Ok(current)
}

#[derive(Clone, Debug, PartialEq)]
pub struct RouteDecision {
    pub tier: String,
    pub model: String,
    pub complexity: String,
    pub sovereignty_policy: String,
    pub zdr_enforced: bool,
    pub local_only_enforced: bool,
    pub allowed: bool,
    pub reason: String,
}

impl RouteDecision {
    pub fn to_json(&self) -> Value {
        json!({
            "tier": self.tier,
            "model": self.model,
            "complexity": self.complexity,
            "sovereignty_policy": self.sovereignty_policy,
            "zdr_enforced": self.zdr_enforced,
            "local_only_enforced": self.local_only_enforced,
            "allowed": self.allowed,
            "reason": self.reason,
        })
    }
}

fn is_loopback_endpoint(url: &str) -> bool {
    let low = url.trim().to_ascii_lowercase();
    low.starts_with("http://127.0.0.1")
        || low.starts_with("http://localhost")
        || low.starts_with("http://[::1]")
        || low.starts_with("https://127.0.0.1")
        || low.starts_with("https://localhost")
}

/// Why a model call must not go out: the company is set to "Local only" and this model lives somewhere else.
pub fn local_only_refusal(cfg: &crate::Config) -> Option<&'static str> {
    let root = crate::records::infer_root_data_dir(&cfg.data_dir);
    let local_only = load_routing_policy(&root).sovereignty_policy == DataSovereigntyPolicy::LocalOnly.as_str();
    (local_only && !crate::is_loopback_url(&cfg.model_base_url)).then_some(
        "This company is set to Local only, so Ergon will not send anything to an AI model that lives somewhere else. Ask your administrator to switch AI spending back to Standard, or to point Ergon at a model on this computer.",
    )
}

pub fn select_model_route(
    root_data_dir: &Path,
    complexity_raw: &str,
    endpoint_url: Option<&str>,
) -> RouteDecision {
    let policy = load_routing_policy(root_data_dir);
    let complexity = TaskComplexity::parse(complexity_raw);
    let tier = complexity.default_tier();
    let sov = DataSovereigntyPolicy::parse(&policy.sovereignty_policy)
        .unwrap_or(DataSovereigntyPolicy::Standard);

    let local_only_enforced = sov == DataSovereigntyPolicy::LocalOnly;
    // Zero Data Retention is the provider's own setting: it counts only once an administrator has confirmed it for this service.
    let confirmed = endpoint_url.is_some_and(|u| crate::watch::provider_confirmed(root_data_dir, u, now_millis()));
    let zdr_enforced = (sov == DataSovereigntyPolicy::ZeroRetention && confirmed) || local_only_enforced;

    if local_only_enforced {
        if let Some(url) = endpoint_url.map(str::trim).filter(|s| !s.is_empty()) {
            if !is_loopback_endpoint(url) {
                return RouteDecision {
                    tier: tier.as_str().to_string(),
                    model: policy.local_model,
                    complexity: complexity.as_str().to_string(),
                    sovereignty_policy: sov.as_str().to_string(),
                    zdr_enforced,
                    local_only_enforced,
                    allowed: false,
                    reason: "blocked by local_only data sovereignty policy: remote endpoint is not loopback".to_string(),
                };
            }
        }
        return RouteDecision {
            tier: tier.as_str().to_string(),
            model: policy.local_model,
            complexity: complexity.as_str().to_string(),
            sovereignty_policy: sov.as_str().to_string(),
            zdr_enforced,
            local_only_enforced,
            allowed: true,
            reason: "routed to local_only model under workspace sovereignty policy".to_string(),
        };
    }

    let model = match tier {
        ModelTier::Fast => policy.fast_model,
        ModelTier::Balanced => policy.balanced_model,
        ModelTier::Deep => policy.deep_model,
    };
    let reason = if zdr_enforced {
        format!(
            "routed {} task to {} tier; the provider's no-training setting is confirmed",
            complexity.as_str(),
            tier.as_str()
        )
    } else {
        format!(
            "routed {} task to {} tier",
            complexity.as_str(),
            tier.as_str()
        )
    };
    RouteDecision {
        tier: tier.as_str().to_string(),
        model,
        complexity: complexity.as_str().to_string(),
        sovereignty_policy: sov.as_str().to_string(),
        zdr_enforced,
        local_only_enforced,
        allowed: true,
        reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn router_enforces_tiers_and_sovereignty_policies() {
        let dir = std::env::temp_dir().join(format!("ergon-router-test-{}", now_millis()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let r1 = select_model_route(&dir, "triage", Some("https://api.example.com/v1"));
        assert_eq!(r1.tier, "fast");
        assert!(r1.allowed);
        assert!(!r1.zdr_enforced);

        let r2 = select_model_route(&dir, "coding", Some("https://api.example.com/v1"));
        assert_eq!(r2.tier, "deep");

        update_routing_policy(
            &dir,
            &json!({ "sovereignty_policy": "zero_retention", "soft_budget_usd": 40.0 }),
        )
        .unwrap();
        let r_zdr = select_model_route(&dir, "analysis", Some("https://api.example.com/v1"));
        assert!(r_zdr.allowed);
        assert!(!r_zdr.zdr_enforced, "a label until an administrator confirms the provider's setting");
        crate::watch::confirm_provider_no_training(&dir, "https://api.example.com/v1", "Ada", now_millis()).unwrap();
        assert!(select_model_route(&dir, "analysis", Some("https://api.example.com/v1")).zdr_enforced);
        assert!(!select_model_route(&dir, "analysis", Some("https://elsewhere.example.org/v1")).zdr_enforced, "confirmed for one service only");

        update_routing_policy(&dir, &json!({ "sovereignty_policy": "local_only" })).unwrap();
        let r_blocked = select_model_route(&dir, "draft", Some("https://api.example.com/v1"));
        assert!(!r_blocked.allowed);
        let r_local = select_model_route(&dir, "draft", Some("http://127.0.0.1:11434/v1"));
        assert!(r_local.allowed);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
