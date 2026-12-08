//! Model client supporting both OpenAI-compatible (`/v1/chat/completions`)
//! and native Anthropic Messages (`/v1/messages`) endpoints, including SSE
//! streaming (`token_delta` frames), prompt caching, usage accounting, and
//! bounded transient retry backoff.

use crate::{parse_url_host_port, truncate, Config, BROWSER_UA, NO_KEY_ERROR};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::BufRead as _;

/// HTTP statuses worth another try: timeouts, rate limits, overloads and
/// gateway hiccups (including Anthropic 529 overloaded). Anything else (400s, auth) fails at once.
pub fn retryable_status(code: u16) -> bool {
    matches!(code, 408 | 425 | 429 | 500 | 502 | 503 | 504 | 520..=529)
}

/// How long to wait before attempt `attempt + 1` (1-based attempts):
/// the server's `Retry-After` seconds when given (capped), else 1.5 s, 4 s, 9 s.
pub fn retry_delay(attempt: u32, retry_after: Option<&str>) -> std::time::Duration {
    if let Some(secs) = retry_after
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s >= 0.0)
    {
        return std::time::Duration::from_millis((secs.min(20.0) * 1000.0) as u64);
    }
    std::time::Duration::from_millis(match attempt {
        1 => 1_500,
        2 => 4_000,
        _ => 9_000,
    })
}

/// What a call returns when the person pressed Stop while it waited; the run ends as stopped, never as a failure.
pub const CANCELLED: &str = "run cancelled by user";

thread_local! {
    static STOP: std::cell::RefCell<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>> = const { std::cell::RefCell::new(None) };
}

/// Holds a run's Stop flag for this thread's model calls until dropped.
pub struct StopGuard;
impl Drop for StopGuard {
    fn drop(&mut self) {
        STOP.with(|s| *s.borrow_mut() = None);
    }
}

/// Ties the model calls made on this thread to a run's Stop button, so waits and retries end at once.
pub fn stop_with(flag: std::sync::Arc<std::sync::atomic::AtomicBool>) -> StopGuard {
    STOP.with(|s| *s.borrow_mut() = Some(flag));
    StopGuard
}

pub fn stopped() -> bool {
    STOP.with(|s| s.borrow().as_ref().is_some_and(|f| f.load(std::sync::atomic::Ordering::SeqCst)))
}

/// Sleeps, but wakes within a tenth of a second when Stop is pressed; false means it was stopped.
pub fn nap(wait: std::time::Duration) -> bool {
    let end = std::time::Instant::now() + wait;
    while std::time::Instant::now() < end {
        if stopped() {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(100).min(end.saturating_duration_since(std::time::Instant::now())));
    }
    !stopped()
}

const MODEL_ATTEMPTS: u32 = 4;
const BROKEN_ANSWER: &str = "reading model SSE stream failed";
const EMPTY_ANSWER: &str = "model SSE stream ended with no assistant content or tool_calls";
const MODEL_RETRY_BUDGET: std::time::Duration = std::time::Duration::from_secs(150);
const MAX_SSE_STREAM_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelCallUsage {
    pub model_id: String,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    pub cached_tokens: u64,
    pub latency_ms: u64,
}

impl ModelCallUsage {
    pub fn to_json(&self, cost_usd: f64) -> Value {
        json!({
            "model_id": self.model_id,
            "prompt_tokens": self.prompt_tokens,
            "completion_tokens": self.completion_tokens,
            "total_tokens": self.total_tokens,
            "cached_tokens": self.cached_tokens,
            "latency_ms": self.latency_ms,
            "cost_usd": crate::records::round_usd_8(cost_usd),
        })
    }
}

#[derive(Clone, Copy)]
pub struct ModelStreamTarget<'a> {
    pub events: &'a crate::sse::RunEventBus,
    pub person_id: &'a str,
    pub run_id: &'a str,
    pub thread_id: &'a str,
    pub step_index: usize,
}

#[derive(Default)]
struct SseToolCallAccum {
    name: String,
    arguments: String,
}

/// Detect whether `url` points to an Anthropic Messages API endpoint.
pub fn is_anthropic_url(url: &str) -> bool {
    if let Ok(proto) = std::env::var("ERGON_MODEL_PROTOCOL") {
        let p = proto.trim().to_ascii_lowercase();
        if p == "anthropic" {
            return true;
        }
        if p == "openai" {
            return false;
        }
    }
    let trimmed = url.trim().trim_end_matches('/').to_ascii_lowercase();
    if trimmed.ends_with("/messages") || trimmed.ends_with("/anthropic/v1") {
        return true;
    }
    parse_url_host_port(url)
        .map(|(h, _)| h == "api.anthropic.com" || h.ends_with(".anthropic.com"))
        .unwrap_or(false)
}

fn model_disallows_temperature(model_id: &str) -> bool {
    let m = model_id.trim().to_ascii_lowercase();
    let tail = m.rsplit('/').next().unwrap_or(&m);
    tail.starts_with("claude-haiku-5")
        || tail.starts_with("claude-sonnet-5")
        || tail.starts_with("claude-opus-5")
        || tail.starts_with("claude-5")
        || tail.starts_with("o1")
        || tail.starts_with("o3")
        || tail.starts_with("o4")
        || tail.starts_with("gpt-5")
}

pub fn anthropic_messages_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    if lower.ends_with("/messages") {
        trimmed.to_string()
    } else if lower.ends_with("/v1") {
        format!("{trimmed}/messages")
    } else {
        format!("{trimmed}/v1/messages")
    }
}

fn parse_usage_from_value(
    usage_obj: Option<&Value>,
    model_id: String,
    latency_ms: u64,
) -> ModelCallUsage {
    let prompt_tokens = usage_obj
        .and_then(|u| {
            u.get("prompt_tokens")
                .or_else(|| u.get("input_tokens"))
                .and_then(|x| x.as_u64())
        })
        .unwrap_or(0);
    let completion_tokens = usage_obj
        .and_then(|u| {
            u.get("completion_tokens")
                .or_else(|| u.get("output_tokens"))
                .and_then(|x| x.as_u64())
        })
        .unwrap_or(0);
    let total_tokens = usage_obj
        .and_then(|u| u.get("total_tokens").and_then(|x| x.as_u64()))
        .unwrap_or_else(|| prompt_tokens.saturating_add(completion_tokens));
    let cached_tokens = usage_obj
        .and_then(|u| {
            u.get("cached_tokens")
                .or_else(|| u.get("prompt_tokens_details").and_then(|d| d.get("cached_tokens")))
                .or_else(|| u.get("input_tokens_details").and_then(|d| d.get("cached_tokens")))
                .or_else(|| u.get("cache_read_input_tokens"))
                .and_then(|x| x.as_u64())
        })
        .unwrap_or(0);
    ModelCallUsage {
        model_id,
        prompt_tokens,
        completion_tokens,
        total_tokens,
        cached_tokens,
        latency_ms,
    }
}

fn message_text_content(val: &Value) -> String {
    match val {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(|item| {
                item.get("text")
                    .and_then(|t| t.as_str())
                    .or_else(|| item.as_str())
                    .map(str::to_string)
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Convert OpenAI-shaped `[ {role, content}, ... ]` messages into an Anthropic
/// `/v1/messages` request body with `cache_control: ephemeral` on the system prompt.
pub fn build_anthropic_payload(cfg: &Config, messages: &[Value], stream: bool) -> Value {
    let mut system_parts: Vec<String> = Vec::new();
    let mut turns: Vec<(String, String)> = Vec::new();

    for msg in messages {
        let raw_role = msg
            .get("role")
            .and_then(|r| r.as_str())
            .unwrap_or("user")
            .trim()
            .to_ascii_lowercase();
        let text = message_text_content(msg.get("content").unwrap_or(&Value::Null));
        if text.trim().is_empty() {
            continue;
        }
        if raw_role == "system" {
            system_parts.push(text);
            continue;
        }
        let role = if raw_role == "assistant" {
            "assistant".to_string()
        } else {
            "user".to_string()
        };
        if let Some(last) = turns.last_mut() {
            if last.0 == role {
                last.1.push_str("\n\n");
                last.1.push_str(&text);
                continue;
            }
        }
        turns.push((role, text));
    }

    if turns.first().is_some_and(|(r, _)| r != "user") || turns.is_empty() {
        turns.insert(0, ("user".to_string(), "Proceed with the task.".to_string()));
    }

    let api_messages: Vec<Value> = turns
        .into_iter()
        .map(|(role, content)| json!({ "role": role, "content": content }))
        .collect();

    let max_tokens = std::env::var("ERGON_ANTHROPIC_MAX_TOKENS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(|n| n.clamp(256, 32768))
        .unwrap_or(4096);

    let mut payload = json!({
        "model": cfg.model_id,
        "max_tokens": max_tokens,
        "messages": api_messages,
    });
    if !model_disallows_temperature(&cfg.model_id) {
        if let Ok(raw_t) = std::env::var("ERGON_MODEL_TEMPERATURE") {
            if let Ok(t) = raw_t.trim().parse::<f64>() {
                if t.is_finite() {
                    payload["temperature"] = json!(t);
                }
            }
        }
    }
    if !system_parts.is_empty() {
        payload["system"] = json!([
            {
                "type": "text",
                "text": system_parts.join("\n\n"),
                "cache_control": { "type": "ephemeral" }
            }
        ]);
    }
    if stream {
        payload["stream"] = json!(true);
    }
    payload
}

fn consume_openai_sse_data_line(
    line: &str,
    content_buf: &mut String,
    tool_calls: &mut BTreeMap<usize, SseToolCallAccum>,
    model_id: &mut Option<String>,
    usage_val: &mut Option<Value>,
    sse_error: &mut Option<String>,
    stream_target: Option<ModelStreamTarget<'_>>,
) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with(':') {
        return false;
    }
    let Some(data_raw) = trimmed.strip_prefix("data:") else {
        return false;
    };
    let data = data_raw.trim();
    if data.is_empty() {
        return false;
    }
    if data == "[DONE]" {
        return true;
    }
    let Ok(chunk) = serde_json::from_str::<Value>(data) else {
        return false;
    };
    if let Some(err_obj) = chunk.get("error").filter(|e| !e.is_null()) {
        let msg = err_obj
            .get("message")
            .and_then(|m| m.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| err_obj.to_string());
        *sse_error = Some(truncate(&msg, 400));
    }
    if let Some(m) = chunk["model"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        *model_id = Some(m.to_string());
    }
    if let Some(u) = chunk.get("usage").filter(|u| u.is_object()) {
        *usage_val = Some(u.clone());
    }
    let Some(delta) = chunk
        .get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c0| c0.get("delta"))
    else {
        return false;
    };
    if let (Some(think), Some(target)) = (
        delta.get("reasoning_content").or_else(|| delta.get("reasoning")).and_then(|c| c.as_str()).filter(|t| !t.is_empty()),
        stream_target,
    ) {
        target.events.publish_reasoning_delta(target.person_id, target.run_id, target.thread_id, think, target.step_index);
    }
    if let Some(text) = delta.get("content").and_then(|c| c.as_str()) {
        if !text.is_empty() && content_buf.len() < MAX_SSE_STREAM_BYTES {
            content_buf.push_str(text);
            if let Some(target) = stream_target {
                target.events.publish_token_delta(
                    target.person_id,
                    target.run_id,
                    target.thread_id,
                    text,
                    target.step_index,
                );
            }
        }
    }
    if let Some(tc_arr) = delta.get("tool_calls").and_then(|t| t.as_array()) {
        for tc in tc_arr {
            let idx = tc.get("index").and_then(|i| i.as_u64()).unwrap_or(0) as usize;
            let entry = tool_calls.entry(idx).or_default();
            if let Some(func) = tc.get("function") {
                if let Some(name) = func.get("name").and_then(|n| n.as_str()) {
                    if entry.name.len() < 256 {
                        entry.name.push_str(name);
                    }
                }
                if let Some(args) = func.get("arguments").and_then(|a| a.as_str()) {
                    if entry.arguments.len() < MAX_SSE_STREAM_BYTES {
                        entry.arguments.push_str(args);
                    }
                    if !args.is_empty() {
                        if let Some(target) = stream_target {
                            target.events.publish_token_delta(
                                target.person_id,
                                target.run_id,
                                target.thread_id,
                                args,
                                target.step_index,
                            );
                        }
                    }
                }
            }
        }
    }
    false
}

fn merge_usage_object(dst: &mut Option<Value>, incoming: &Value) {
    let Some(inc_obj) = incoming.as_object() else {
        return;
    };
    if dst.as_ref().is_none_or(|v| !v.is_object()) {
        *dst = Some(Value::Object(inc_obj.clone()));
        return;
    }
    if let Some(Value::Object(map)) = dst.as_mut() {
        for (k, v) in inc_obj {
            map.insert(k.clone(), v.clone());
        }
    }
}

fn consume_anthropic_sse_data_line(
    line: &str,
    content_buf: &mut String,
    tool_calls: &mut BTreeMap<usize, SseToolCallAccum>,
    model_id: &mut Option<String>,
    usage_val: &mut Option<Value>,
    sse_error: &mut Option<String>,
    stream_target: Option<ModelStreamTarget<'_>>,
) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with(':') || trimmed.starts_with("event:") {
        return false;
    }
    let Some(data_raw) = trimmed.strip_prefix("data:") else {
        return false;
    };
    let data = data_raw.trim();
    if data.is_empty() {
        return false;
    }
    if data == "[DONE]" {
        return true;
    }
    let Ok(chunk) = serde_json::from_str::<Value>(data) else {
        return false;
    };

    if let Some(err_obj) = chunk.get("error").filter(|e| !e.is_null()) {
        let msg = err_obj
            .get("message")
            .and_then(|m| m.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| err_obj.to_string());
        *sse_error = Some(truncate(&msg, 400));
        return false;
    }

    match chunk.get("type").and_then(|t| t.as_str()).unwrap_or("") {
        "message_start" => {
            if let Some(msg) = chunk.get("message") {
                if let Some(m) = msg["model"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    *model_id = Some(m.to_string());
                }
                if let Some(u) = msg.get("usage") {
                    merge_usage_object(usage_val, u);
                }
            }
        }
        "content_block_start" => {
            let idx = chunk.get("index").and_then(|i| i.as_u64()).unwrap_or(0) as usize;
            if let Some(cb) = chunk.get("content_block") {
                if cb.get("type").and_then(|t| t.as_str()) == Some("tool_use") {
                    let entry = tool_calls.entry(idx).or_default();
                    if let Some(name) = cb.get("name").and_then(|n| n.as_str()) {
                        entry.name = name.to_string();
                    }
                    if let Some(inp) = cb.get("input").filter(|v| v.is_object() && !v.as_object().unwrap().is_empty()) {
                        entry.arguments = inp.to_string();
                    }
                }
            }
        }
        "content_block_delta" => {
            let idx = chunk.get("index").and_then(|i| i.as_u64()).unwrap_or(0) as usize;
            let Some(delta) = chunk.get("delta") else {
                return false;
            };
            let dtype = delta.get("type").and_then(|t| t.as_str()).unwrap_or("");
            if dtype == "thinking_delta" {
                if let (Some(think), Some(target)) = (delta.get("thinking").and_then(|t| t.as_str()).filter(|t| !t.is_empty()), stream_target) {
                    target.events.publish_reasoning_delta(target.person_id, target.run_id, target.thread_id, think, target.step_index);
                }
            } else if dtype == "text_delta" {
                if let Some(text) = delta.get("text").and_then(|t| t.as_str()) {
                    if !text.is_empty() && content_buf.len() < MAX_SSE_STREAM_BYTES {
                        content_buf.push_str(text);
                        if let Some(target) = stream_target {
                            target.events.publish_token_delta(
                                target.person_id,
                                target.run_id,
                                target.thread_id,
                                text,
                                target.step_index,
                            );
                        }
                    }
                }
            } else if dtype == "input_json_delta" {
                if let Some(part) = delta.get("partial_json").and_then(|t| t.as_str()) {
                    let entry = tool_calls.entry(idx).or_default();
                    if entry.arguments.len() < MAX_SSE_STREAM_BYTES {
                        entry.arguments.push_str(part);
                    }
                    if !part.is_empty() {
                        if let Some(target) = stream_target {
                            target.events.publish_token_delta(
                                target.person_id,
                                target.run_id,
                                target.thread_id,
                                part,
                                target.step_index,
                            );
                        }
                    }
                }
            }
        }
        "message_delta" => {
            if let Some(u) = chunk.get("usage") {
                merge_usage_object(usage_val, u);
            }
        }
        "message_stop" => return true,
        _ => {}
    }
    false
}

/// Whether a streamed reply went on after its one whole object. Only the first
/// is used, and some models write for minutes after it, so listening stops there.
fn ran_on(text: &str, len_before: usize) -> bool {
    if text.len() == len_before || !text[..len_before].trim_end().ends_with('}') {
        return false;
    }
    let text = text.trim_start();
    let mut objects = serde_json::Deserializer::from_str(text).into_iter::<Value>();
    matches!(objects.next(), Some(Ok(v)) if v.get("tool").is_some() || v.get("done").is_some())
        && !text[objects.byte_offset()..].trim().is_empty()
}

/// Whether a streamed reply is stuck on one short piece, over and over. Seen with a real model: 200 KB of the same
/// tag, three minutes of waiting. What came before it is judged like any other reply.
fn stuck(text: &str) -> bool {
    let b = text.as_bytes();
    let Some(tail) = b.len().checked_sub(3000).map(|from| &b[from..]) else { return false };
    (1..=100).any(|p| tail[p..] == tail[..tail.len() - p])
}

fn finalize_sse_reply(
    content_buf: &str,
    tool_calls: &BTreeMap<usize, SseToolCallAccum>,
    sse_error: Option<&str>,
) -> Result<Value, String> {
    if !content_buf.trim().is_empty() {
        return parse_model_reply(content_buf);
    }
    if let Some((_, tc)) = tool_calls.iter().next() {
        if !tc.name.trim().is_empty() {
            let raw_args = tc.arguments.trim();
            let args_val = if raw_args.is_empty() {
                json!({})
            } else {
                match serde_json::from_str::<Value>(raw_args) {
                    Ok(v) if v.is_object() => v,
                    Ok(_) | Err(_) => {
                        return Err(format!(
                            "model SSE tool_call arguments were incomplete or malformed JSON: {}",
                            truncate(raw_args, 200)
                        ));
                    }
                }
            };
            return Ok(normalize_model_reply(json!({
                "tool": tc.name.trim(),
                "args": args_val,
            })));
        }
    }
    if let Some(err) = sse_error {
        return Err(format!("model SSE stream error: {err}"));
    }
    Err(EMPTY_ANSWER.to_string())
}

fn parse_single_json_model_response(
    cfg: &Config,
    v: &Value,
    latency_ms: u64,
    anthropic: bool,
) -> Result<(Value, ModelCallUsage), String> {
    let model_id = v["model"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&cfg.model_id)
        .to_string();
    let usage = parse_usage_from_value(v.get("usage"), model_id, latency_ms);

    if anthropic || v.get("choices").is_none() && v.get("content").is_some() {
        if let Some(arr) = v.get("content").and_then(|c| c.as_array()) {
            let mut text_parts = Vec::new();
            for block in arr {
                let btype = block.get("type").and_then(|t| t.as_str()).unwrap_or("");
                if btype == "text" {
                    if let Some(t) = block.get("text").and_then(|x| x.as_str()) {
                        text_parts.push(t);
                    }
                } else if btype == "tool_use" && text_parts.is_empty() {
                    if let Some(name) = block.get("name").and_then(|n| n.as_str()) {
                        let input = block.get("input").cloned().unwrap_or_else(|| json!({}));
                        return Ok((
                            normalize_model_reply(json!({ "tool": name, "args": input })),
                            usage,
                        ));
                    }
                }
            }
            let joined = text_parts.join("\n");
            if !joined.trim().is_empty() {
                return Ok((parse_model_reply(&joined)?, usage));
            }
        }
        return Err(format!(
            "Anthropic response had no text or tool_use block: {}",
            truncate(&v.to_string(), 400)
        ));
    }

    let msg = &v["choices"][0]["message"];
    let content = &msg["content"];
    let parsed = match content {
        Value::String(s) if !s.trim().is_empty() => parse_model_reply(s)?,
        Value::Object(_) => normalize_model_reply(content.clone()),
        _ => {
            if let Some(tc0) = msg.get("tool_calls").and_then(|t| t.get(0)) {
                let name = tc0["function"]["name"].as_str().unwrap_or("").trim();
                if !name.is_empty() {
                    let args_raw = &tc0["function"]["arguments"];
                    let args_val = match args_raw {
                        Value::String(s) => serde_json::from_str::<Value>(s)
                            .unwrap_or_else(|_| Value::String(s.clone())),
                        other => other.clone(),
                    };
                    normalize_model_reply(json!({ "tool": name, "args": args_val }))
                } else {
                    return Err(format!(
                        "model response had no message content: {}",
                        truncate(&v.to_string(), 400)
                    ));
                }
            } else {
                return Err(format!(
                    "model response had no message content: {}",
                    truncate(&v.to_string(), 400)
                ));
            }
        }
    };
    Ok((parsed, usage))
}

pub fn call_model(cfg: &Config, session: &str, messages: &[Value]) -> Result<Value, String> {
    call_model_with_usage(cfg, session, messages).map(|(v, _)| v)
}

pub fn call_model_with_usage(
    cfg: &Config,
    session: &str,
    messages: &[Value],
) -> Result<(Value, ModelCallUsage), String> {
    call_model_with_usage_streaming(cfg, session, messages, None)
}

/// Words in a provider's error text that mean "the plan or credit is used up".
const QUOTA_WORDS: &[&str] = &[
    "quota",
    "insufficient",
    "credit",
    "billing",
    "balance",
    "usage limit",
    "limit reached",
    "limit exceeded",
    "exceeded your",
    "out of tokens",
    "payment required",
    "plan limit",
    "subscription",
    "spend limit",
];

fn looks_like_quota_text(raw: &str) -> bool {
    // "Rate limit exceeded" is a busy minute, not an empty plan: it clears with a wait.
    let l = raw.to_ascii_lowercase().replace("rate limit exceeded", "");
    QUOTA_WORDS.iter().any(|w| l.contains(w))
}

/// `Some(plain English)` when `raw` is a model-service failure an employee
/// should read as an instruction, not a stack of JSON. The provider's own
/// short message is kept after the explanation so an administrator can still
/// see what the service said. Errors that are not model-service failures
/// (no key configured, the JSON-protocol retry marker, cancellation) map to
/// `None` and pass through unchanged.
pub fn friendly_model_error(raw: &str) -> Option<String> {
    const MODEL_FAILURES: &[&str] = &[
        "model endpoint returned HTTP",
        "model response had no message content",
        "model SSE stream ended",
        "model SSE stream error:",
        "Anthropic response had no text",
        "model call failed",
        "reading model",
        "model response was not JSON",
    ];
    if !MODEL_FAILURES.iter().any(|p| raw.starts_with(p)) {
        return None;
    }
    let http_code: Option<u16> = raw
        .strip_prefix("model endpoint returned HTTP ")
        .and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|d| d.parse().ok());
    let provider_msg = raw
        .find('{')
        .and_then(|i| serde_json::from_str::<Value>(&raw[i..]).ok())
        .and_then(|v| {
            v["error"]["message"]
                .as_str()
                .or_else(|| v["error"].as_str())
                .or_else(|| v["message"].as_str())
                .map(|s| s.trim().to_string())
        })
        .or_else(|| {
            // A streamed error arrives as plain text after the prefix.
            raw.strip_prefix("model SSE stream error:")
                .map(|t| t.trim().to_string())
        })
        .filter(|s| !s.is_empty());
    let quota = looks_like_quota_text(raw) || http_code == Some(402);
    let lower = raw.to_ascii_lowercase();
    let msg = if quota {
        "The AI model's plan has run out of quota or credit, so it could not answer. \
         Nothing was lost. Ask your administrator to top up the plan or change the model key in Settings, then send your request again."
    } else if matches!(http_code, Some(401) | Some(403)) {
        "The AI model refused the access key it was given. \
         Ask your administrator to check the model key in Settings, then send your request again."
    } else if http_code == Some(404) {
        "The AI model name or address in Settings was not recognised by the model service. \
         Ask your administrator to check the model settings."
    } else if http_code == Some(429) {
        "The AI model service is busy right now (too many requests). \
         Wait a minute and send your request again."
    } else if matches!(http_code, Some(c) if c >= 500) {
        "The AI model service is having trouble right now. \
         Wait a few minutes and send your request again."
    } else if raw.starts_with("model call failed")
        || lower.contains("timed out")
        || lower.contains("connection")
        || raw.starts_with("reading model")
    {
        "Ergon could not reach the AI model (network problem or the service took too long). \
         Check the connection and send your request again; if it keeps happening, tell your administrator."
    } else {
        "The AI model sent back an empty answer. This usually means its plan is out of quota or the service is overloaded. \
         Send your request again; if it repeats, ask your administrator to check the model plan in Settings."
    };
    let mut out = msg.to_string();
    match (http_code, provider_msg) {
        (Some(c), Some(m)) => out.push_str(&format!(
            " (model service said HTTP {c}: {})",
            truncate(&m, 160)
        )),
        (Some(c), None) => out.push_str(&format!(" (model service said HTTP {c})")),
        (None, Some(m)) => out.push_str(&format!(" (model service said: {})", truncate(&m, 160))),
        (None, None) => {}
    }
    Some(out)
}

thread_local! {
    /// 0: no need to think, 1: worth thinking (it just read something), 2: the task's first step.
    static THINK: std::cell::Cell<u8> = const { std::cell::Cell::new(2) };
}

thread_local! {
    static AGENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// One step of the chat agent's loop. It is the only caller that marks its call as the agent's, so
/// `ERGON_JSON_MODE=chat` can ask for a strict JSON answer there and leave every other AI feature alone.
pub fn agent_step(
    cfg: &Config,
    session: &str,
    messages: &[Value],
    stream_target: Option<ModelStreamTarget<'_>>,
) -> Result<(Value, ModelCallUsage), String> {
    AGENT.with(|a| a.set(true));
    let out = call_model_with_usage_streaming(cfg, session, messages, stream_target);
    AGENT.with(|a| a.set(false));
    out
}

/// Whether the model is asked to answer in strict JSON: always for a model on this computer, for every call with
/// `ERGON_JSON_MODE=1`, for the chat agent's steps only with `ERGON_JSON_MODE=chat`.
fn wants_json_mode(cfg: &Config) -> bool {
    cfg.model_base_url.contains(":11434")
        || match std::env::var("ERGON_JSON_MODE").as_deref() {
            Ok("1") => true,
            Ok("chat") => AGENT.with(|a| a.get()),
            _ => false,
        }
}

/// Whether this thread's next model call is worth thinking through (used by `ERGON_REASONING_EFFORT=auto`).
pub fn think_next_step(on: bool) {
    THINK.with(|t| t.set(on as u8));
}

/// The next call is the task's first step (`ERGON_REASONING_EFFORT=first` thinks only here).
pub fn think_first_step() {
    THINK.with(|t| t.set(2));
}

/// How `friendly_model_error` begins when the service answered with nothing.
const NOTHING_SAID: &str = "The AI model sent back an empty answer";

/// Whether a failed call is the service's passing trouble (overloaded, rate limited, unreachable, or answering nothing).
pub fn may_pass(friendly: &str) -> bool {
    ["The AI model service is busy", "The AI model service is having trouble", "Ergon could not reach the AI model", NOTHING_SAID]
        .iter()
        .any(|p| friendly.starts_with(p))
}

/// How long a task waits out this failure: `patience`, but a service that keeps answering nothing is waited on for
/// at most 45 s, since that is as often a model that cannot do the task as a busy minute.
pub fn patience_for(cfg: &Config, friendly: &str) -> std::time::Duration {
    let p = patience(cfg);
    if friendly.starts_with(NOTHING_SAID) { p.min(std::time::Duration::from_secs(45)) } else { p }
}

/// How long a task waits for a service in trouble before it gives up. A model on this computer is down, not busy.
pub fn patience(cfg: &Config) -> std::time::Duration {
    let secs = std::env::var("ERGON_MODEL_PATIENCE_SECS").ok().and_then(|v| v.trim().parse().ok());
    std::time::Duration::from_secs(secs.unwrap_or(if crate::is_loopback_url(&cfg.model_base_url) { 0 } else { 120 }))
}

pub fn call_model_with_usage_streaming(
    cfg: &Config,
    session: &str,
    messages: &[Value],
    stream_target: Option<ModelStreamTarget<'_>>,
) -> Result<(Value, ModelCallUsage), String> {
    let ask = || call_model_with_usage_streaming_raw(cfg, session, messages, stream_target);
    let mut answer = ask();
    // An answer that broke off halfway is asked for again, so one dropped connection does not end a long task.
    for attempt in 1..3 {
        match &answer {
            // A stream that went quiet or ended empty is asked again: the next answer usually comes at once.
            Err(e) if e.starts_with(BROKEN_ANSWER) || e.starts_with(EMPTY_ANSWER) => {
                crate::logging::warn("ergon::model", &format!("ergon: {e}; asking again"));
                if !nap(retry_delay(attempt, None)) {
                    answer = Err(CANCELLED.to_string());
                    break;
                }
                // A model that thinks can spend all it has on thinking and say nothing; asking again with the same
                // amount of thinking asks for the same nothing.
                let thought = THINK.with(|t| t.get());
                if e.starts_with(EMPTY_ANSWER) {
                    think_next_step(false);
                }
                answer = ask();
                THINK.with(|t| t.set(thought));
            }
            _ => break,
        }
    }
    answer.map_err(|e| {
        match friendly_model_error(&e) {
            Some(friendly) => {
                crate::logging::warn("ergon::model", &format!("ergon: model call failed: {e}"));
                friendly
            }
            None => e,
        }
    })
}

/// A personal key whose plan is used up hands the work to the company's key, once, and is left alone for ten minutes. Only for the same model: Ergon never switches models by itself.
fn call_model_with_usage_streaming_raw(
    cfg: &Config,
    session: &str,
    messages: &[Value],
    stream_target: Option<ModelStreamTarget<'_>>,
) -> Result<(Value, ModelCallUsage), String> {
    let out = call_in_line(cfg, session, messages, stream_target);
    let Err(e) = &out else { return out };
    if !(looks_like_quota_text(e) || e.contains("HTTP 402")) {
        return out;
    }
    let own = crate::model_gate::lane_key(&cfg.model_base_url, cfg.api_key.as_deref());
    crate::model_gate::mark_out_of_quota(&own);
    match crate::model_gate::fallback_for(&own) {
        Some((base, id, key)) if id == cfg.model_id => {
            crate::logging::warn("ergon::model", "ergon: this key's plan is used up; using the company's key instead");
            let company = Config { model_base_url: base, model_id: id, api_key: key, ..cfg.clone() };
            call_in_line(&company, session, messages, stream_target)
        }
        _ => out,
    }
}

/// What the person sees while their call waits; `None` closes the note.
fn line_note(target: Option<ModelStreamTarget<'_>>, waiting: Option<&str>) {
    let Some(t) = target else { return };
    t.events.publish(
        "thought_delta",
        t.person_id,
        t.run_id,
        t.thread_id,
        json!({
            "run_id": t.run_id, "thread_id": t.thread_id, "agent": "ergon", "id": format!("{}-line", t.run_id),
            "stage": "Waiting for the AI", "text": waiting.unwrap_or("Your turn came up."),
            "elapsed_ms": 0, "done": waiting.is_none(), "ts_ms": crate::records::now_millis(),
        }),
    );
}

/// Up to a quarter more, so the callers a refusal paused do not all come back in the same instant.
fn spread(wait: std::time::Duration) -> std::time::Duration {
    use std::hash::{BuildHasher, Hasher};
    let r = std::collections::hash_map::RandomState::new().build_hasher().finish() % 1000;
    wait.mul_f64(r as f64 / 4000.0)
}

/// Waits its turn in the shared line for this key (fair per person: each person's data folder is their own), tells the person if it has to wait, then calls the model.
fn call_in_line(
    cfg: &Config,
    session: &str,
    messages: &[Value],
    stream_target: Option<ModelStreamTarget<'_>>,
) -> Result<(Value, ModelCallUsage), String> {
    if let Some(no) = crate::model_router::local_only_refusal(cfg) {
        return Err(no.to_string());
    }
    let lane = crate::model_gate::lane_key(&cfg.model_base_url, cfg.api_key.as_deref());
    let began = std::time::Instant::now();
    let mut waited = false;
    let mut permit = Some(crate::model_gate::enter(&lane, &cfg.data_dir.to_string_lossy(), |ahead| {
        waited = true;
        line_note(stream_target, Some(&format!("Many people are using the AI right now. Yours is in line ({ahead} ahead) and will start by itself.")));
    })?);
    if waited {
        line_note(stream_target, None);
    }
    let out = call_model_inner(cfg, session, messages, stream_target, &lane, &mut permit);
    if out.is_ok() {
        crate::model_gate::calm(&lane);
    }
    drop(permit);
    // Where a slow task's time went, for every caller: waiting in line and "slow down" pauses are inside the milliseconds.
    let (read, cached, wrote) = out.as_ref().map_or((0, 0, 0), |(_, u)| (u.prompt_tokens, u.cached_tokens, u.completion_tokens));
    crate::logging::info("ergon::model", &format!("call {session}: {} ms, {read} tokens in ({cached} cached), {wrote} out{}", began.elapsed().as_millis(), if out.is_ok() { "" } else { ", unusable" }));
    out
}

fn call_model_inner(
    cfg: &Config,
    session: &str,
    messages: &[Value],
    stream_target: Option<ModelStreamTarget<'_>>,
    lane: &str,
    permit: &mut Option<crate::model_gate::Permit>,
) -> Result<(Value, ModelCallUsage), String> {
    if !cfg.model_configured() {
        return Err(NO_KEY_ERROR.to_string());
    }
    let anthropic = is_anthropic_url(&cfg.model_base_url);
    let url = if anthropic {
        anthropic_messages_url(&cfg.model_base_url)
    } else {
        format!("{}/chat/completions", cfg.model_base_url)
    };
    let payload = if anthropic {
        build_anthropic_payload(cfg, messages, stream_target.is_some())
    } else {
        let mut p = json!({
            "model": cfg.model_id,
            "messages": messages,
        });
        if !model_disallows_temperature(&cfg.model_id) {
            p["temperature"] = json!(0.2);
        }
        if stream_target.is_some() {
            p["stream"] = json!(true);
        }
        if wants_json_mode(cfg) {
            p["response_format"] = json!({"type": "json_object"});
        }
        // How long a thinking model thinks before each step ("none" answers far faster). "auto" thinks only
        // where the agent loop asks for it: planning the task and making sense of what it just read.
        // Hy4 models think hard on every step unless told otherwise; "auto" halved real-model waits (48 s to 23 s)
        // with the same answers. DeepSeek thinks hard on every step too: "first" thinks only on a task's first step,
        // which took real asks from 6.2 s to 4.5 s (lookups) and 19.8 s to 12.1 s (quotes) with the same answers.
        let model = cfg.model_id.to_ascii_lowercase();
        let default = if model.contains("hy4") { Some("auto") } else { model.contains("deepseek").then_some("first") }.map(String::from);
        if let Some(effort) = std::env::var("ERGON_REASONING_EFFORT").ok().filter(|e| !e.trim().is_empty()).or(default) {
            let effort = match effort.trim() {
                "auto" if THINK.with(|t| t.get()) >= 1 => "high",
                "first" if THINK.with(|t| t.get()) == 2 => "high",
                "auto" | "first" => "none",
                e => e,
            };
            p["reasoning_effort"] = json!(effort);
        }
        p
    };

    // Transient failures retry with bounded backoff honoring Retry-After.
    // Dropped connections retry for remote endpoints only so a stopped local
    // gateway reports its failure immediately.
    let started = std::time::Instant::now();
    let remote = !crate::is_loopback_url(&cfg.model_base_url);
    let read_timeout_secs = std::env::var("ERGON_MODEL_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(|s| s.clamp(10, 900))
        // A streaming model sends something every few seconds while it works; 90 s of silence means it stalled.
        .unwrap_or(if stream_target.is_some() { 90 } else { 300 });
    let agent = crate::tls::agent()
        .timeout_connect(std::time::Duration::from_secs(15))
        .timeout_read(std::time::Duration::from_secs(read_timeout_secs))
        .timeout_write(std::time::Duration::from_secs(60))
        .build();
    let mut attempt: u32 = 0;
    // "Slow down" answers are counted apart: they are waited out for as long as the line itself waits.
    let mut busy: u32 = 0;
    let resp = loop {
        attempt += 1;
        let req = if anthropic {
            let mut r = agent
                .post(&url)
                .set("anthropic-version", "2023-06-01")
                .set("User-Agent", BROWSER_UA);
            if let Some(key) = cfg.api_key.as_deref().filter(|k| !k.is_empty()) {
                r = r.set("x-api-key", key);
            }
            r
        } else {
            let mut r = agent
                .post(&url)
                .set("x-opencode-session", session)
                .set("User-Agent", BROWSER_UA);
            if let Some(key) = cfg.api_key.as_deref().filter(|k| !k.is_empty()) {
                r = r.set("Authorization", &format!("Bearer {key}"));
            }
            r
        };
        let can_retry = attempt < MODEL_ATTEMPTS && started.elapsed() < MODEL_RETRY_BUDGET;
        let can_retry_busy = started.elapsed() < crate::model_gate::MAX_WAIT;
        match req.send_json(payload.clone()) {
            Ok(r) => break r,
            // A 429 that says the plan is out of quota will not clear in a few
            // seconds: report it now instead of waiting through the retries.
            Err(ureq::Error::Status(429, r)) if can_retry_busy => {
                let retry_after = r.header("retry-after").map(str::to_string);
                let body = r.into_string().unwrap_or_default();
                if looks_like_quota_text(&body) {
                    return Err(format!(
                        "model endpoint returned HTTP 429: {}",
                        truncate(&body, 400)
                    ));
                }
                attempt -= 1;
                busy += 1;
                // What the service says, else the line's own pause: 3 s, doubling while nothing gets through.
                let said = retry_after.and_then(|v| v.trim().parse::<f64>().ok()).filter(|s| s.is_finite() && *s >= 0.0);
                let wait = crate::model_gate::slow_down(lane, said.map(|s| std::time::Duration::from_secs_f64(s.min(60.0))));
                crate::logging::warn(
                    "ergon::model",
                    &format!("ergon: model endpoint returned HTTP 429; back in line after {} ms (time {busy})", wait.as_millis()),
                );
                // Give the place back and stand in line again: the line holds everyone through the pause, then lets
                // only as many through as the service is taking.
                permit.take();
                line_note(stream_target, Some("The AI is busy right now. Yours is waiting and will go by itself."));
                if !nap(spread(wait)) {
                    return Err(CANCELLED.to_string());
                }
                *permit = Some(crate::model_gate::enter(lane, &cfg.data_dir.to_string_lossy(), |_| {})?);
                line_note(stream_target, None);
            }
            Err(ureq::Error::Status(code, r)) if can_retry && retryable_status(code) => {
                let wait = retry_delay(attempt, r.header("retry-after"));
                crate::logging::warn(
                    "ergon::model",
                    &format!(
                        "ergon: model endpoint returned HTTP {code}; retrying in {} ms (attempt {}/{MODEL_ATTEMPTS})",
                        wait.as_millis(),
                        attempt + 1
                    ),
                );
                if !nap(wait) {
                    return Err(CANCELLED.to_string());
                }
            }
            Err(ureq::Error::Status(code, r)) => {
                let body = r.into_string().unwrap_or_default();
                let tries = if attempt > 1 {
                    format!(" (after {attempt} attempts)")
                } else {
                    String::new()
                };
                return Err(format!(
                    "model endpoint returned HTTP {code}{tries}: {}",
                    truncate(&body, 400)
                ));
            }
            Err(ureq::Error::Transport(t))
                if can_retry
                    && remote
                    && matches!(
                        t.kind(),
                        ureq::ErrorKind::Io | ureq::ErrorKind::ConnectionFailed
                    ) =>
            {
                let wait = retry_delay(attempt, None);
                crate::logging::warn(
                    "ergon::model",
                    &format!(
                        "ergon: model call failed ({t}); retrying in {} ms (attempt {}/{MODEL_ATTEMPTS})",
                        wait.as_millis(),
                        attempt + 1
                    ),
                );
                if !nap(wait) {
                    return Err(CANCELLED.to_string());
                }
            }
            Err(e) => return Err(format!("model call failed: {e}")),
        }
    };

    let content_type = resp
        .header("content-type")
        .unwrap_or("")
        .to_ascii_lowercase();
    if content_type.contains("text/event-stream") {
        let mut reader = std::io::BufReader::new(resp.into_reader());
        let mut content_buf = String::new();
        let mut tool_calls: BTreeMap<usize, SseToolCallAccum> = BTreeMap::new();
        let mut model_id: Option<String> = None;
        let mut usage_val: Option<Value> = None;
        let mut sse_error: Option<String> = None;
        let mut line = String::new();
        let mut bytes_seen = 0usize;
        loop {
            line.clear();
            let n = reader
                .read_line(&mut line)
                .map_err(|e| format!("{BROKEN_ANSWER}: {e}"))?;
            if n == 0 {
                break;
            }
            bytes_seen = bytes_seen.saturating_add(n);
            if bytes_seen > MAX_SSE_STREAM_BYTES * 2 {
                return Err("model SSE stream exceeded maximum size".to_string());
            }
            let len_before = content_buf.len();
            let done = if anthropic {
                consume_anthropic_sse_data_line(
                    &line,
                    &mut content_buf,
                    &mut tool_calls,
                    &mut model_id,
                    &mut usage_val,
                    &mut sse_error,
                    stream_target,
                )
            } else {
                consume_openai_sse_data_line(
                    &line,
                    &mut content_buf,
                    &mut tool_calls,
                    &mut model_id,
                    &mut usage_val,
                    &mut sse_error,
                    stream_target,
                )
            };
            if done || ran_on(&content_buf, len_before) || (content_buf.len() > len_before && stuck(&content_buf)) {
                break;
            }
        }
        let latency_ms = started.elapsed().as_millis() as u64;
        let parsed = finalize_sse_reply(&content_buf, &tool_calls, sse_error.as_deref())?;
        let usage = parse_usage_from_value(
            usage_val.as_ref(),
            model_id.unwrap_or_else(|| cfg.model_id.clone()),
            latency_ms,
        );
        return Ok((parsed, usage));
    }

    let raw_body = resp
        .into_string()
        .map_err(|e| format!("reading model response failed: {e}"))?;
    let latency_ms = started.elapsed().as_millis() as u64;
    let looks_like_sse = raw_body.trim_start().starts_with("data:")
        || raw_body.trim_start().starts_with("event:")
        || (!raw_body.trim_start().starts_with('{')
            && raw_body
                .lines()
                .any(|l| l.trim_start().starts_with("data:")));
    if looks_like_sse {
        let mut content_buf = String::new();
        let mut tool_calls: BTreeMap<usize, SseToolCallAccum> = BTreeMap::new();
        let mut model_id: Option<String> = None;
        let mut usage_val: Option<Value> = None;
        let mut sse_error: Option<String> = None;
        for line in raw_body.lines() {
            let done = if anthropic {
                consume_anthropic_sse_data_line(
                    line,
                    &mut content_buf,
                    &mut tool_calls,
                    &mut model_id,
                    &mut usage_val,
                    &mut sse_error,
                    stream_target,
                )
            } else {
                consume_openai_sse_data_line(
                    line,
                    &mut content_buf,
                    &mut tool_calls,
                    &mut model_id,
                    &mut usage_val,
                    &mut sse_error,
                    stream_target,
                )
            };
            if done {
                break;
            }
        }
        let parsed = finalize_sse_reply(&content_buf, &tool_calls, sse_error.as_deref())?;
        let usage = parse_usage_from_value(
            usage_val.as_ref(),
            model_id.unwrap_or_else(|| cfg.model_id.clone()),
            latency_ms,
        );
        return Ok((parsed, usage));
    }

    let v: Value =
        serde_json::from_str(&raw_body).map_err(|e| format!("model response was not JSON: {e}"))?;
    parse_single_json_model_response(cfg, &v, latency_ms, anthropic)
}

pub(crate) fn normalize_model_reply(mut v: Value) -> Value {
    if let Some(obj) = v.as_object_mut() {
        // A list of calls beats a stray "tool" beside it.
        if obj.get("calls").is_some_and(Value::is_array) {
            obj.remove("tool");
        }
        // Common local-model / OpenAI-function-call aliases:
        // {"name": "write_file", "arguments": {...}} -> {"tool": "write_file", "args": {...}}
        if !obj.contains_key("tool") {
            if let Some(name) = obj
                .get("name")
                .and_then(|n| n.as_str())
                .map(|s| s.to_string())
            {
                obj.remove("name");
                obj.insert("tool".to_string(), Value::String(name));
            }
        }
        if obj.contains_key("tool") && !obj.contains_key("args") {
            if let Some(arguments) = obj.remove("arguments") {
                obj.insert("args".to_string(), arguments);
            }
        }
        if let Some(Value::String(s)) = obj.get("args").cloned() {
            if let Ok(parsed) = serde_json::from_str::<Value>(&s) {
                if parsed.is_object() {
                    obj.insert("args".to_string(), parsed);
                }
            }
        }
        // Seen: the call wrapped in itself, {"tool":"x","args":{"tool":"x","args":{...}}}.
        let inner = obj.get("args").and_then(Value::as_object).filter(|a| a.keys().all(|k| k == "args" || k == "tool")).and_then(|a| a.get("args")).filter(|i| i.is_object()).cloned();
        if let Some(inner) = inner.filter(|_| obj.contains_key("tool")) {
            obj.insert("args".to_string(), inner);
        }
        // Finishing sometimes arrives dressed as a tool call.
        if obj.get("tool").and_then(Value::as_str) == Some("done") {
            if let Some(summary) = obj.get("args").and_then(|x| x.get("summary")).or_else(|| obj.get("summary")).cloned() {
                return serde_json::json!({"done": true, "summary": summary});
            }
        }
        if obj.contains_key("tool") && !obj.get("args").is_some_and(|a| a.is_object()) {
            let mut extra = serde_json::Map::new();
            let keys: Vec<String> = obj
                .keys()
                .filter(|k| k.as_str() != "tool" && k.as_str() != "args")
                .cloned()
                .collect();
            for k in keys {
                if let Some(val) = obj.remove(&k) {
                    extra.insert(k, val);
                }
            }
            obj.insert("args".to_string(), Value::Object(extra));
        }
        // Seen: a desktop step called as a tool of its own, {"tool":"read_window","args":{...}}.
        if let Some(step) = obj.get("tool").and_then(Value::as_str).filter(|t| crate::desktop_control::BACKGROUND_ACTIONS.contains(t)).map(str::to_string) {
            obj.insert("tool".to_string(), "desktop_action".into());
            obj["args"]["action"] = step.into();
        }
        if obj.get("done").and_then(|d| d.as_str()) == Some("true") {
            obj.insert("done".to_string(), Value::Bool(true));
        }
        if !obj.contains_key("tool")
            && !obj.contains_key("done")
            && !obj.contains_key("path")
            && obj
                .get("summary")
                .and_then(|s| s.as_str())
                .is_some_and(|s| !s.trim().is_empty())
        {
            obj.insert("done".to_string(), Value::Bool(true));
        }
    }
    v
}

/// Extract the first balanced JSON object from a text blob that may include prose
/// or code fences around it.
fn extract_first_json_object(s: &str) -> Option<Value> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            let mut depth = 0usize;
            let mut in_str = false;
            let mut esc = false;
            let mut j = i;
            while j < bytes.len() {
                let b = bytes[j];
                if in_str {
                    if esc {
                        esc = false;
                    } else if b == b'\\' {
                        esc = true;
                    } else if b == b'"' {
                        in_str = false;
                    }
                } else {
                    match b {
                        b'"' => in_str = true,
                        b'{' => depth += 1,
                        b'}' => {
                            depth -= 1;
                            if depth == 0 {
                                if let Ok(v) = serde_json::from_str::<Value>(&s[i..=j]) {
                                    if v.is_object() {
                                        return Some(v);
                                    }
                                }
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                j += 1;
            }
        }
        i += 1;
    }
    None
}

/// Some models write calls in their own tags now and then: `<tool_call:id>write_file{"path": ...}`. The first one counts.
fn tagged_tool_call(s: &str) -> Option<Value> {
    arg_pair_call(s).or_else(|| dsml_calls(s)).or_else(|| json_tagged_call(s))
}

/// Every call in a DeepSeek reply, in order: one call as itself, several as {"calls": [...]}.
fn dsml_calls(s: &str) -> Option<Value> {
    // <result name=...> tags count as calls only when the reply has no ordinary call (otherwise they are invented results).
    let has_invoke = s.contains("invoke name=\"");
    let mut marks: Vec<usize> = s.match_indices("invoke name=\"").chain(s.match_indices("result name=\"").filter(|_| !has_invoke)).map(|(i, _)| i).collect();
    marks.sort_unstable();
    let calls: Vec<Value> = marks.iter().enumerate().filter_map(|(n, &a)| { let seg = &s[a..*marks.get(n + 1).unwrap_or(&s.len())]; dsml_call(seg.find("invoke>").map_or(seg, |e| &seg[..e])) })
        .flat_map(|c| match c["calls"].as_array() { Some(list) => list.clone(), None => vec![c] }) // a "calls" wrapper among other calls is just its list
        .collect();
    // A call with no settings beside calls that have them is a mangled echo, not a call.
    let calls = if calls.iter().any(|c| c["args"].as_object().is_some_and(|a| !a.is_empty())) { calls.into_iter().filter(|c| c["args"].as_object().is_some_and(|a| !a.is_empty())).collect() } else { calls };
    match calls.len() {
        0 => None,
        1 => calls.into_iter().next(),
        _ => Some(json!({ "calls": calls })),
    }
}

/// DeepSeek's own call format: `<｜DSML｜invoke name="x"><｜DSML｜parameter name="k" string="true">v</｜DSML｜parameter>`.
fn dsml_call(s: &str) -> Option<Value> {
    let a = s.find("invoke name=\"").or_else(|| s.find("result name=\""))? + 13;
    let name = &s[a..a + s[a..].find('"')?];
    let (mut args, mut rest) = (serde_json::Map::new(), &s[a..]);
    while let Some(p) = rest.find("parameter name=\"") {
        rest = &rest[p + 16..];
        let key = &rest[..rest.find('"')?];
        let open = rest.find('>')? + 1;
        let close = open + rest[open..].find("</")?;
        let (head, v) = (&rest[..open], rest[open..close].trim());
        let plain = head.contains("string=\"true\"");
        args.insert(key.to_string(), if plain { json!(v) } else { serde_json::from_str(v).unwrap_or(json!(v)) });
        rest = &rest[close..];
    }
    // The settings written as one JSON object right inside the tag instead of as parameters.
    if args.is_empty() {
        if let Some(Value::Object(o)) = s[a..].find('>').map(|i| &s[a + i + 1..]).and_then(|t| t.find('{').zip(t.rfind('}')).and_then(|(x, y)| serde_json::from_str::<Value>(&t[x..=y]).ok())) {
            args = o;
        }
    }
    // invoke name="calls": a list written straight inside the tag, a "calls" parameter, or one parameter per call named for its tool.
    if matches!(name, "calls" | "multi") {
        let inner = s.find('>').map(|i| s[i + 1..].trim()).and_then(|t| t.find('[').zip(t.rfind(']')).and_then(|(a, b)| serde_json::from_str::<Value>(&t[a..=b]).ok()));
        let list = match (args.get("calls").cloned(), inner) {
            (Some(Value::Array(a)), _) => a,
            (_, Some(Value::Array(a))) => a,
            _ => args.iter().map(|(k, v)| json!({ "tool": k, "args": if v.is_object() { v.clone() } else { json!({}) } })).collect(),
        };
        return (!list.is_empty()).then(|| json!({ "calls": list }));
    }
    // parameter name="args" (or "_raw") holding the whole argument object: those are the arguments.
    let whole = args.get("args").or_else(|| args.get("_raw")).and_then(|v| v.as_object()).cloned();
    // parameter name="tool" beside it: the call as it was meant.
    if let (Some(t), Some(a)) = (args.get("tool").and_then(|v| v.as_str()), &whole) {
        return Some(json!({ "tool": t, "args": a }));
    }
    if let (1, Some(inner)) = (args.len(), whole) {
        args = inner;
    }
    (!name.is_empty()).then(|| json!({ "tool": name, "args": args }))
}

/// `<tool_call>name<arg_key>path</arg_key><arg_value>a.md</arg_value>...`: every key/value pair is one argument.
fn arg_pair_call(s: &str) -> Option<Value> {
    let call = &s[s.find("<tool_call")?..];
    let call = &call[call.find('>')? + 1..];
    let name: String = call.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')).collect();
    let tag = |t: &str, from: &str| -> Option<(String, usize)> {
        let a = from.find(&format!("<{t}"))?;
        let open_end = a + from[a..].find('>')? + 1;
        let close = open_end + from[open_end..].find(&format!("</{t}"))?;
        Some((from[open_end..close].trim().to_string(), close + from[close..].find('>')? + 1))
    };
    let (mut args, mut rest) = (serde_json::Map::new(), call);
    while let Some((k, used)) = tag("arg_key", rest) {
        let (v, used2) = tag("arg_value", &rest[used..])?;
        args.insert(k, serde_json::from_str(&v).ok().filter(|j: &Value| !j.is_string()).unwrap_or(json!(v)));
        rest = &rest[used + used2..];
    }
    (!name.is_empty() && !args.is_empty()).then(|| json!({ "tool": name, "args": args }))
}

fn json_tagged_call(s: &str) -> Option<Value> {
    let before_json = &s[..s.find('{')?];
    let call = &s[before_json.rfind("<tool_call")?..];
    let call = &call[call.find('>')? + 1..];
    let name: String = call.chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')).collect();
    let args = extract_first_json_object(call)?;
    (!name.is_empty()).then(|| json!({ "tool": name, "args": args }))
}

/// How the error for a reply in prose starts; what the model said follows.
pub const NOT_JSON: &str = "model reply was not a JSON object:";

/// The one JSON object in `text`: all of it, a tagged call, the first balanced object, or first `{` to last `}`.
fn object_in(text: &str) -> Option<Value> {
    if let Ok(v) = serde_json::from_str::<Value>(text) {
        if v.is_object() {
            return Some(v);
        }
    }
    if let Some(v) = tagged_tool_call(text) {
        return Some(v);
    }
    // Two calls written back to back: both count, in order.
    if let Some(a) = text.find('{') {
        let calls: Vec<Value> = serde_json::Deserializer::from_str(&text[a..]).into_iter::<Value>().map_while(Result::ok).take_while(|v| v["tool"].is_string()).collect();
        if calls.len() >= 2 {
            return Some(json!({ "calls": calls }));
        }
    }
    if let Some(v) = extract_first_json_object(text) {
        return Some(v);
    }
    let (a, b) = (text.find('{')?, text.rfind('}')?);
    serde_json::from_str::<Value>(text.get(a..=b)?).ok().filter(Value::is_object)
}

/// Line breaks and tabs typed inside a quoted string, written as the escapes JSON wants.
fn escape_breaks_in_strings(text: &str) -> String {
    let (mut out, mut in_str, mut esc) = (String::with_capacity(text.len()), false, false);
    for c in text.chars() {
        match (in_str, esc, c) {
            (true, true, _) => esc = false,
            (true, false, '\\') => esc = true,
            (true, false, '"') => in_str = false,
            (true, false, '\n') => { out.push_str("\\n"); continue; }
            (true, false, '\r') => { out.push_str("\\r"); continue; }
            (true, false, '\t') => { out.push_str("\\t"); continue; }
            (false, _, '"') => in_str = true,
            _ => {}
        }
        out.push(c);
    }
    out
}

/// Parse one model reply: exactly one JSON object, either a tool call or
/// done. Tolerates ```json fences or brief wrapper prose around the object.
pub fn parse_model_reply(raw: &str) -> Result<Value, String> {
    let trimmed = raw.trim();
    let unfenced = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .map(|s| s.strip_suffix("```").unwrap_or(s))
        .unwrap_or(trimmed)
        .trim();
    // Models often write real line breaks inside the answer text: JSON refuses them, people do not.
    if let Some(v) = object_in(unfenced).or_else(|| object_in(&escape_breaks_in_strings(unfenced))) {
        return Ok(normalize_model_reply(v));
    }
    Err(format!("{NOT_JSON} {}", truncate(raw, 1500)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_call_wrapped_in_itself_is_unwrapped() {
        for raw in [r#"{"tool":"read_file","args":{"tool":"read_file","args":{"path":"a.csv"}}}"#, r#"{"tool":"read_file","args":{"args":{"path":"a.csv"}}}"#] {
            assert_eq!(super::parse_model_reply(raw).unwrap()["args"]["path"], "a.csv", "{raw}");
        }
        // A tool whose own input has a field called "args" keeps it.
        let kept = super::parse_model_reply(r#"{"tool":"test_tool","args":{"args":{"n":1},"source":"x"}}"#).unwrap();
        assert_eq!(kept["args"]["source"], "x");
    }

    #[test]
    fn a_desktop_step_called_as_a_tool_is_a_desktop_action() {
        let got = super::parse_model_reply(r#"{"tool":"read_window","args":{"window":"7"}}"#).unwrap();
        assert_eq!((&got["tool"], &got["args"]["action"], &got["args"]["window"]), (&"desktop_action".into(), &"read_window".into(), &"7".into()));
        assert_eq!(super::parse_model_reply(r#"{"tool":"read_file","args":{"path":"a"}}"#).unwrap()["tool"], "read_file");
    }

    #[test]
    fn a_reasoning_models_thinking_is_published_as_it_arrives() {
        let bus = crate::sse::RunEventBus::new();
        let target = super::ModelStreamTarget { events: &bus, person_id: "ann", run_id: "r1", thread_id: "t1", step_index: 0 };
        let (mut content, mut calls, mut model, mut usage, mut err) = (String::new(), std::collections::BTreeMap::new(), None, None, None);
        let line = r#"data: {"choices":[{"delta":{"reasoning_content":"Checking the price list"}}]}"#;
        super::consume_openai_sse_data_line(line, &mut content, &mut calls, &mut model, &mut usage, &mut err, Some(target));
        let (events, _) = bus.wait_for("ann", 0, std::time::Duration::from_millis(50));
        assert!(events.iter().any(|e| e.event == "reasoning_delta" && e.data["delta"] == "Checking the price list"));
        assert!(content.is_empty(), "thinking is not part of the answer");
    }

    use super::{parse_model_reply, ran_on, stuck};

    #[test]
    fn line_breaks_inside_the_answer_text_are_fine() {
        let raw = "{\"done\":true,\"summary\":\"At risk.\n\n- Board: open\n- Orders: due 12-15\"}";
        let v = parse_model_reply(raw).expect("a reply with real line breaks in its text");
        assert_eq!(v["summary"], "At risk.\n\n- Board: open\n- Orders: due 12-15");
    }

    #[test]
    fn done_sent_as_a_tool_call_finishes() {
        let v = parse_model_reply(r#"{"tool":"done","args":{"summary":"All set."}}"#).unwrap();
        assert_eq!((v["done"].as_bool(), v["summary"].as_str()), (Some(true), Some("All set.")));
    }

    #[test]
    fn several_calls_in_deepseeks_markup_all_come_through_in_order() {
        let v = parse_model_reply("<｜DSML｜invoke name=\"read_file\"><｜DSML｜parameter name=\"path\" string=\"true\">a.md</｜DSML｜parameter></｜DSML｜invoke><｜DSML｜invoke name=\"date_math\"><｜DSML｜parameter name=\"op\" string=\"true\">add</｜DSML｜parameter></｜DSML｜invoke>").unwrap();
        let calls = v["calls"].as_array().unwrap();
        assert_eq!((calls[0]["tool"].as_str(), calls[0]["args"]["path"].as_str(), calls[1]["tool"].as_str()), (Some("read_file"), Some("a.md"), Some("date_math")));
    }

    #[test]
    fn two_json_calls_back_to_back_both_come_through() {
        let v = parse_model_reply(r#"{"tool":"read_file","args":{"path":"a"}}
{"tool":"read_file","args":{"path":"b"}}"#).unwrap();
        assert_eq!(v["calls"].as_array().map(|c| c.len()), Some(2));
    }

    #[test]
    fn a_dsml_args_parameter_holding_the_whole_object_is_flattened() {
        let v = parse_model_reply("<｜DSML｜invoke name=\"query_table\"><｜DSML｜parameter name=\"args\" string=\"false\">{\"path\":\"a.xlsx\"}</｜DSML｜parameter></｜DSML｜invoke>").unwrap();
        assert_eq!(v["args"]["path"].as_str(), Some("a.xlsx"));
    }

    #[test]
    fn deepseek_calls_tag_shapes_all_read() {
        let a = parse_model_reply("<｜DSML｜invoke name=\"calls\">[{\"tool\":\"list_dir\",\"args\":{\"path\":\"a\"}},{\"tool\":\"list_dir\",\"args\":{\"path\":\"b\"}}]</｜DSML｜invoke>").unwrap();
        assert_eq!(a["calls"].as_array().map(|c| c.len()), Some(2));
        let b = parse_model_reply("<｜DSML｜invoke name=\"calls\"><｜DSML｜parameter name=\"list_dir\" string=\"false\">{\"path\":\"a\"}</｜DSML｜parameter></｜DSML｜invoke>").unwrap();
        assert_eq!(b["tool"].as_str(), Some("list_dir"));
        let m = parse_model_reply("<｜DSML｜invoke name=\"calls\"><｜DSML｜parameter name=\"list_dir\" string=\"false\">{\"path\":\"a\"}</｜DSML｜parameter></｜DSML｜invoke><｜DSML｜invoke name=\"read_file\"><｜DSML｜parameter name=\"path\" string=\"true\">b</｜DSML｜parameter></｜DSML｜invoke>").unwrap();
        assert_eq!((m["calls"][0]["tool"].as_str(), m["calls"][1]["args"]["path"].as_str()), (Some("list_dir"), Some("b")));
        let c = parse_model_reply("<｜DSML｜invoke name=\"x\"><｜DSML｜parameter name=\"tool\" string=\"true\">query_table</｜DSML｜parameter><｜DSML｜parameter name=\"args\" string=\"false\">{\"path\":\"a.xlsx\"}</｜DSML｜parameter></｜DSML｜invoke>").unwrap();
        assert_eq!((c["tool"].as_str(), c["args"]["path"].as_str()), (Some("query_table"), Some("a.xlsx")));
        let r = parse_model_reply("<｜DSML｜invoke name=\"run_experiments\"><｜DSML｜parameter name=\"_raw\">{\"ideas\":[\"a\"]}</｜DSML｜parameter><｜DSML｜parameter name=\"tool\" string=\"true\">growth_loop</｜DSML｜parameter></｜DSML｜invoke>").unwrap();
        assert_eq!((r["tool"].as_str(), r["args"]["ideas"][0].as_str()), (Some("growth_loop"), Some("a")));
    }

    #[test]
    fn the_real_broken_deepseek_replies_all_read() {
        let a = parse_model_reply("\n\n<｜DSML｜ calls>\n<｜DSML｜ invoke name=\"calls\">\n<｜DSML｜ parameter name=\"list_dir\" string=\"false\">{\"path\": \".\"}</｜DSML｜ parameter>\n</｜DSML｜ invoke>\n<｜DSML｜ invoke name=\"query_company_db\" string=\"false\">{\"table\": \"mail\", \"query\": \"Pike County\", \"limit\": 20}</｜DSML｜ parameter>\n</｜DSML｜ invoke>\n</｜DSML｜ calls>").unwrap();
        assert_eq!((a["calls"][0]["tool"].as_str(), a["calls"][1]["tool"].as_str(), a["calls"][1]["args"]["table"].as_str()), (Some("list_dir"), Some("query_company_db"), Some("mail")));
        let b = parse_model_reply(r#"{"calls":[{"args":{"path":"a.xlsx"},"tool":"read_file"},{"args":{"path":"b.docx"},"tool":"read_file"}],"tool":"read_file"}</truncated>"#).unwrap();
        assert_eq!(b["calls"].as_array().map(|c| c.len()), Some(2));
        let c = parse_model_reply("<result name=\"read_file\">\n<parameter name=\"path\">a.xlsx</parameter>\n</result>").unwrap();
        assert_eq!((c["tool"].as_str(), c["args"]["path"].as_str()), (Some("read_file"), Some("a.xlsx")));
    }

    #[test]
    fn invented_results_and_empty_echoes_do_not_become_calls() {
        let v = parse_model_reply("<invoke name=\"read_file\"><parameter name=\"path\">a.md</parameter></invoke>\n<result name=\"read_file\"><parameter name=\"path\">b.md</parameter></result>\n<invoke name=\"read_file\"><path>c.md</path></invoke>").unwrap();
        assert_eq!((v["tool"].as_str(), v["args"]["path"].as_str()), (Some("read_file"), Some("a.md")));
    }

    #[test]
    fn a_call_in_deepseeks_own_markup_is_read() {
        let v = parse_model_reply("<｜DSML｜function_calls><｜DSML｜invoke name=\"read_file\"><｜DSML｜parameter name=\"path\" string=\"true\">a.md</｜DSML｜parameter><｜DSML｜parameter name=\"offset\" string=\"false\">40</｜DSML｜parameter></｜DSML｜invoke></｜DSML｜function_calls>").unwrap();
        assert_eq!((v["tool"].as_str(), v["args"]["path"].as_str(), v["args"]["offset"].as_i64()), (Some("read_file"), Some("a.md"), Some(40)));
    }

    #[test]
    fn a_call_written_as_key_value_tags_is_read() {
        let v = parse_model_reply("Writing it.<tool_call>write_file<arg_key>path</arg_key><arg_value>a.md</arg_value><arg_key>content</arg_key><arg_value>hello {x}</arg_value></tool_call>").unwrap();
        assert_eq!(v["tool"], "write_file");
        assert_eq!(v["args"]["path"], "a.md");
        assert_eq!(v["args"]["content"], "hello {x}");
    }

    #[test]
    fn a_reply_stuck_on_one_piece_is_noticed() {
        let call = "I will fix the quote.<tool_call>patch_file<arg_key>path";
        assert!(stuck(&format!("{call}{}", "</arg_key:6124c78e>".repeat(200))));
        assert!(!stuck(&format!("{call}{}", "</arg_key:6124c78e>".repeat(20))), "a short repeat is still a reply");
        let table: String = (0..400).map(|n| format!("| KS-{n} | chair | {} |\n", n * 3)).collect();
        assert!(!stuck(&table), "rows that differ are work, not a loop");
    }

    use serde_json::json;

    #[test]
    fn a_tool_call_in_the_models_own_tags_is_still_a_tool_call() {
        for sep in [" ", "", "=", "\":"] {
            let raw = format!("I have the list.<tool_calls:6124c78e><tool_call:6124c78e>write_file{sep}{{\"path\": \"a.md\", \"content\": \"x {{y}}\"}}</tool_calls:6124c78e><tool_call:6124c78e>list_dir {{}}");
            assert_eq!(parse_model_reply(&raw).unwrap(), json!({"tool": "write_file", "args": {"path": "a.md", "content": "x {y}"}}), "{raw}");
        }
        let named = r#"<tool_call>{"name": "list_dir", "arguments": {"path": "."}}</tool_call>"#;
        assert_eq!(parse_model_reply(named).unwrap(), json!({"tool": "list_dir", "args": {"path": "."}}));
        let quoted = r#"Writing it. {"tool": "write_file", "args": {"content": "<tool_call>rm {}"}}"#;
        assert_eq!(parse_model_reply(quoted).unwrap()["tool"], "write_file");
    }

    #[test]
    fn listening_stops_after_the_one_object() {
        let call = r#"{"tool":"write_file","args":{"content":"a } b"}}"#;
        assert!(ran_on(&format!("{call}</think>"), call.len()));
        assert!(ran_on(&format!("{call}\n{{\"tool\""), call.len()));
        // Still inside the object, or only a line break after it.
        assert!(!ran_on(call, call.find("} b").unwrap() + 1));
        assert!(!ran_on(&format!("{call}\n"), call.len()));
        assert!(!ran_on("I'll look {now} first", 14));
    }
}
