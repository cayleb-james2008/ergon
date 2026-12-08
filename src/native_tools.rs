//! The agent's tools as real tool definitions, for models that call tools natively (chat completions `tools`)
//! instead of writing a JSON object in plain text. A definition is built from the prompt's own tool line,
//! `- name {example settings} — what it does`, so the registry stays the one list: a tool added there is callable
//! with no more code. The loop keeps speaking in `{"tool", "args"}` and `{"done", "summary"}`; this module is the
//! translation at the two edges (definitions and history going out, replies coming back).

use crate::{truncate, Config};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Starts the protocol text of a prompt written for native calls: the loop sends definitions only for such a prompt.
pub const PROTOCOL: &str = "PROTOCOL: Do the work by calling the tools you are given";

/// Trial settings, to be settled by the real-model A/B (ERGON_NATIVE_VARIANT, comma list): "fold" keeps the
/// prompt's folding of rarely used tools (they stay callable by name), "bare" leaves the settings' kinds out.
pub fn variant(name: &str) -> bool {
    std::env::var("ERGON_NATIVE_VARIANT").is_ok_and(|v| v.split(',').any(|x| x == name))
}

/// Whether the agent's tools go out as real definitions: `ERGON_NATIVE_TOOLS=1`, and only to a chat-completions
/// service (the Anthropic path has its own shape and a model on this computer is held to strict JSON).
pub fn enabled(cfg: &Config) -> bool {
    std::env::var("ERGON_NATIVE_TOOLS").as_deref() == Ok("1")
        && !crate::llm::is_anthropic_url(&cfg.model_base_url)
        && !cfg.model_base_url.contains(":11434")
}

#[derive(Default)]
pub struct Tools {
    defs: Vec<Value>,
    /// (name sent, real name) for a tool whose name the service would refuse (letters, digits, `_` and `-` only).
    renamed: Vec<(String, String)>,
}

/// The tools of a prompt written for native calls, and the prompt without their lines. None when it has no tools.
pub fn split(system: &str) -> (String, Option<Arc<Tools>>) {
    let Some(start) = system.find("TOOLS:\n").map(|i| i + "TOOLS:\n".len()).filter(|_| system.contains(PROTOCOL)) else {
        return (system.to_string(), None);
    };
    let end = ["PROACTIVE TEAMMATE", "RULES:"].iter().filter_map(|m| system[start..].find(m)).min().map_or(system.len(), |i| start + i);
    let (mut tools, mut kept) = (Tools::default(), String::new());
    let mut in_list = true; // the run of "- " lines straight after the heading is the tool list; its lines move into the definitions
    for line in system[start..end].split_inclusive('\n') {
        in_list &= line.trim_start().starts_with("- ");
        let listed = parse_line(line).map(|(name, doc)| {
            tools.add(name, doc);
            // Tools the prompt folded are named at the end of the tool_help line: still callable, their settings one tool_help away.
            if name == "tool_help" {
                for n in doc.rsplit(": ").next().unwrap_or("").trim_end_matches('.').split(", ") {
                    tools.add(n, "{} — settings not shown here: call tool_help {\"name\": \"<this tool>\"} to see how to call it.");
                }
            }
        }).is_some();
        if !(in_list && listed) {
            kept.push_str(line);
        }
        // Tools installed from the library that the prompt only names, with no settings shown.
        if let Some(ids) = line.trim_start().strip_prefix("OTHER INSTALLED TOOLS (call by id): ") {
            ids.trim().split(", ").for_each(|id| tools.add(id, "{} — an installed tool; it takes the settings its library entry names."));
        }
    }
    if tools.defs.is_empty() {
        return (system.to_string(), None);
    }
    (format!("{}{kept}{}", &system[..start], &system[end..]), Some(Arc::new(tools)))
}

/// `- name {settings} — what it does` as (name, the rest), where the name is one a tool can have (also `mcp.server.tool`).
fn parse_line(line: &str) -> Option<(&str, &str)> {
    let body = line.trim_start().strip_prefix("- ")?;
    let n = body.find(|c: char| !(c.is_ascii_alphanumeric() || "_-.".contains(c))).unwrap_or(body.len());
    let rest = body[n..].strip_prefix(' ')?.trim_end();
    (n > 0 && rest.starts_with('{')).then_some((&body[..n], rest))
}

impl Tools {
    fn add(&mut self, name: &str, doc: &str) {
        let sent: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).take(64).collect();
        if sent != name {
            self.renamed.push((sent.clone(), name.to_string()));
        }
        // A tool shown more than once (desktop_action has a line per kind of use) is one definition with all its text.
        if let Some(f) = self.defs.iter_mut().find(|d| d["function"]["name"] == sent.as_str()).map(|d| &mut d["function"]) {
            f["description"] = json!(format!("{}\n{doc}", f["description"].as_str().unwrap_or("")));
            if !variant("bare") {
                f["parameters"]["properties"] = props(f["description"].as_str().unwrap_or(""));
            }
            return;
        }
        self.defs.push(json!({"type": "function", "function": {
            "name": sent, "description": doc,
            "parameters": if variant("bare") { json!({"type": "object"}) } else { json!({"type": "object", "properties": props(doc), "additionalProperties": true}) },
        }}));
    }

    pub fn definitions(&self) -> &[Value] {
        &self.defs
    }

    fn real(&self, sent: &str) -> String {
        self.renamed.iter().find(|(s, _)| s == sent).map_or(sent, |(_, r)| r).to_string()
    }

    fn sent(&self, real: &str) -> String {
        self.renamed.iter().find(|(_, r)| r == real).map_or(real, |(s, _)| s).to_string()
    }

    /// The calls of one model reply as the loop reads them: one call as itself, several as `{"calls": [...]}`.
    /// None when it made no call. A call whose settings are cut off or not a JSON object is asked for again.
    pub fn reply(&self, calls: &[(String, String)]) -> Option<Result<Value, String>> {
        let made: Vec<_> = calls.iter().filter(|(name, _)| !name.trim().is_empty()).collect();
        let mut list = Vec::new();
        for (name, raw) in &made {
            let args = match raw.trim() {
                "" => json!({}),
                s => match serde_json::from_str::<Value>(s) {
                    Ok(v) if v.is_object() => v,
                    _ => return Some(Err(format!("{} {}", crate::llm::NOT_JSON, truncate(s, 1500)))),
                },
            };
            list.push(json!({"tool": self.real(name.trim()), "args": args}));
        }
        match list.len() {
            0 => None,
            1 => Some(Ok(crate::llm::normalize_model_reply(list.remove(0)))),
            _ => Some(Ok(json!({"calls": list}))),
        }
    }

    /// The loop's history as the service wants it: a call is an assistant message with `tool_calls`, its result a
    /// `tool` message, and the loop's own `{"done"}` replies are plain words.
    pub fn wire(&self, messages: &[Value]) -> Vec<Value> {
        let mut out = Vec::with_capacity(messages.len());
        let (mut n, mut i) = (0, 0);
        while i < messages.len() {
            let m = &messages[i];
            i += 1;
            let said = if m["role"] == "assistant" { m["content"].as_str().and_then(|c| serde_json::from_str::<Value>(c).ok()).filter(Value::is_object) } else { None };
            let Some(said) = said else {
                out.push(m.clone());
                continue;
            };
            match (said["tool"].as_str().filter(|t| !t.is_empty()), said["done"] == true, messages.get(i)) {
                // A call is followed by its result, always: a call with none after it is left as the text it was.
                (Some(tool), _, Some(result)) if result["role"] == "user" => {
                    n += 1;
                    let args = if said["args"].is_object() { said["args"].to_string() } else { "{}".to_string() };
                    out.push(json!({"role": "assistant", "content": null, "tool_calls": [{
                        "id": format!("call_{n}"), "type": "function", "function": {"name": self.sent(tool), "arguments": args},
                    }]}));
                    out.push(json!({"role": "tool", "tool_call_id": format!("call_{n}"), "content": result["content"]}));
                    i += 1;
                }
                (None, true, _) => out.push(json!({"role": "assistant", "content": said["summary"].as_str().unwrap_or("Task complete.")})),
                _ => out.push(m.clone()),
            }
        }
        out
    }
}

/// What the model said when it made no call: its answer in plain words. Its own call markup (a model that falls
/// back to writing calls as text) is read as the calls it means; markup that cannot be read is asked for again.
pub fn text_reply(content: &str) -> Result<Value, String> {
    let text = content.trim();
    let markup = ["DSML", "<tool_call", "invoke name=", "function_calls"].iter().any(|m| text.contains(m));
    match crate::llm::parse_model_reply(text) {
        Ok(v) if markup || text.starts_with('{') => Ok(v),
        Err(e) if markup => Err(e),
        _ => Ok(json!({"done": true, "summary": text})),
    }
}

/// The settings a tool line's examples name, each with the kind of value the example shows (left open when the
/// examples disagree): `{"path": "a.txt", "limit": 5}` gives path as a string and limit as a number.
fn props(doc: &str) -> Value {
    let mut seen: BTreeMap<String, Option<&str>> = BTreeMap::new();
    let (mut depth, mut in_str, mut esc, mut from) = (0usize, false, false, 0);
    for (i, c) in doc.char_indices() {
        match (in_str, c) {
            (true, _) if esc => esc = false,
            (true, '\\') => esc = true,
            (true, '"') => {
                in_str = false;
                if let (1, Some(after)) = (depth, doc[i + 1..].trim_start().strip_prefix(':')) {
                    let kind = match after.trim_start().chars().next() {
                        Some('"') => Some("string"),
                        Some('[') => Some("array"),
                        Some('{') => Some("object"),
                        Some('t' | 'f') => Some("boolean"),
                        Some(c) if c.is_ascii_digit() || c == '-' => Some("number"),
                        _ => None,
                    };
                    seen.entry(doc[from..i].to_string()).and_modify(|k| if *k != kind { *k = None }).or_insert(kind);
                }
            }
            (true, _) => {}
            // Quotes outside an example's braces are the prose around it.
            (false, '"') if depth > 0 => (in_str, from) = (true, i + 1),
            (false, '{' | '[') => depth += 1,
            (false, '}' | ']') => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Value::Object(seen.into_iter().map(|(k, kind)| (k, kind.map_or(json!({}), |t| json!({"type": t})))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system(lines: &str) -> String {
        format!("You are an agent.\n\n{PROTOCOL}.\n- A card first.\n\nTOOLS:\n{lines}\n\nPROACTIVE TEAMMATE & TACT CHARTER:\n- be kind\n")
    }

    #[test]
    fn every_built_in_tool_becomes_a_definition_with_its_settings() {
        let text: String = (0..=2).map(crate::tool_registry::prompt_lines).collect();
        let (rest, tools) = split(&system(&text));
        let tools = tools.expect("tools");
        let named = |n: &str| tools.definitions().iter().find(|d| d["function"]["name"] == n).unwrap_or_else(|| panic!("{n} missing"))["function"].clone();
        let p = |n: &str| named(n)["parameters"]["properties"].clone();
        assert_eq!(p("read_file")["path"]["type"], "string");
        assert_eq!(p("query_table")["limit"]["type"], "number");
        assert_eq!(p("query_table")["where"]["type"], "array");
        assert_eq!(p("patch_file")["find"]["type"], "string");
        assert_eq!(p("emit_ui_card")["card"]["type"], "object");
        assert!(named("desktop_action")["description"].as_str().unwrap().contains("find_files"), "its three lines are one definition");
        assert!(tools.definitions().iter().all(|d| d["function"]["parameters"]["properties"].as_object().is_some()));
        assert!(!rest.contains("- read_file"), "the lines moved into the definitions");
        assert!(rest.contains("- A card first.") && rest.contains("- be kind"));
    }

    #[test]
    fn a_prompt_for_the_json_protocol_is_left_alone() {
        let json_prompt = "PROTOCOL: Reply with exactly ONE JSON object.\nTOOLS:\n- read_file {\"path\": \"a\"} — read.\n\nRULES: x";
        let (rest, tools) = split(json_prompt);
        assert!(tools.is_none() && rest == json_prompt);
    }

    #[test]
    fn library_and_mcp_tools_are_callable_under_names_the_service_accepts() {
        let text = "- read_file {\"path\": \"a\"} — read.\n\nCOMPANY LIBRARY:\n         - daily-log {\"entry\": \"...\"} — log it\n         - mcp.files.read {\"path\": \"...\"}: read via mcp\n\nOTHER INSTALLED TOOLS (call by id): old-tool, other.tool\n";
        let (rest, tools) = split(&system(text));
        let tools = tools.unwrap();
        let names: Vec<_> = tools.definitions().iter().map(|d| d["function"]["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(names, ["read_file", "daily-log", "mcp_files_read", "old-tool", "other_tool"]);
        assert_eq!(tools.reply(&[("mcp_files_read".into(), "{\"path\":\"x\"}".into())]).unwrap().unwrap()["tool"], "mcp.files.read");
        assert!(rest.contains("COMPANY LIBRARY:") && rest.contains("daily-log"), "text outside the tool list stays");
    }

    #[test]
    fn replies_come_back_as_one_call_several_calls_or_a_retry() {
        let t = split(&system("- read_file {\"path\": \"a\"} — read.\n")).1.unwrap();
        let one = t.reply(&[("read_file".into(), "{\"path\":\"a.csv\"}".into())]).unwrap().unwrap();
        assert_eq!((one["tool"].as_str(), one["args"]["path"].as_str()), (Some("read_file"), Some("a.csv")));
        let two = t.reply(&[("read_file".into(), "{\"path\":\"a\"}".into()), ("read_file".into(), "".into())]).unwrap().unwrap();
        assert_eq!(two["calls"].as_array().unwrap().len(), 2);
        assert_eq!(two["calls"][1]["args"], json!({}));
        assert!(t.reply(&[]).is_none() && t.reply(&[(" ".into(), "{}".into())]).is_none());
        let cut = t.reply(&[("write_file".into(), "{\"path\": \"a\", \"content\": \"unfinis".into())]).unwrap().unwrap_err();
        assert!(cut.starts_with(crate::llm::NOT_JSON), "{cut}");
    }

    #[test]
    fn plain_words_are_the_answer_and_call_markup_is_read_or_asked_again() {
        assert_eq!(text_reply("Acme is the biggest: $410.25.").unwrap()["summary"], "Acme is the biggest: $410.25.");
        assert_eq!(text_reply("Use {x} < 3 for a range").unwrap()["done"], true);
        assert_eq!(text_reply(r#"{"tool":"read_file","args":{"path":"a"}}"#).unwrap()["tool"], "read_file");
        assert!(text_reply("Let me look.<｜DSML｜function_calls> garbled").is_err());
    }

    #[test]
    fn folded_tools_stay_callable_by_name() {
        let lines = "- read_file {\"path\": \"a\"} — read.\n- tool_help {\"name\": \"...\"} — how to call one of your other built-in tools: audit_contract, triage_inbox.\n";
        let tools = split(&system(lines)).1.unwrap();
        let names: Vec<_> = tools.definitions().iter().map(|d| d["function"]["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["read_file", "tool_help", "audit_contract", "triage_inbox"]);
    }

    #[test]
    fn history_goes_out_as_calls_and_results() {
        let t = split(&system("- read_file {\"path\": \"a\"} — read.\n")).1.unwrap();
        let history = vec![
            json!({"role": "system", "content": "s"}),
            json!({"role": "user", "content": "total it"}),
            json!({"role": "assistant", "content": r#"{"tool":"read_file","args":{"path":"jan.csv"}}"#}),
            json!({"role": "user", "content": "Tool result for read_file: a,b"}),
            json!({"role": "assistant", "content": r#"{"done":true,"summary":"Too early."}"#}),
            json!({"role": "user", "content": "You called no tool."}),
            json!({"role": "assistant", "content": r#"{"tool":"read_file","args":{}}"#}),
        ];
        let wire = t.wire(&history);
        assert_eq!(wire.len(), 7);
        assert_eq!(wire[2]["tool_calls"][0]["function"]["name"], "read_file");
        assert_eq!(wire[2]["tool_calls"][0]["function"]["arguments"], r#"{"path":"jan.csv"}"#);
        assert_eq!((wire[3]["role"].as_str(), wire[3]["tool_call_id"].as_str()), (Some("tool"), Some("call_1")));
        assert_eq!(wire[4], json!({"role": "assistant", "content": "Too early."}));
        assert_eq!(wire[6]["content"], r#"{"tool":"read_file","args":{}}"#, "a call with no result after it stays text");
    }
}
