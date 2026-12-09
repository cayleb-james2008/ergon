//! Chat history import for Slack JSON exports and Microsoft Teams JSON/CSV exports.
//!
//! Normalizes messages into one table (`id, platform, channel, from, from_email, date, thread_id, body`)
//! stored in `company/imports/` (`import_records` with `source: "chat"`) and digested by `company_map`
//! so chat-only workflows and handoffs are discovered with cited evidence.

use crate::import::{open_csv, Row, Table};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::Path;

const MAX_CELL_CHARS: usize = 20_000;

pub fn chat_columns() -> Vec<String> {
    ["id", "platform", "channel", "from", "from_email", "date", "thread_id", "body"]
        .map(String::from)
        .to_vec()
}

#[derive(Clone, Default)]
struct UserInfo {
    name: String,
    email: String,
}

fn clean_text(s: &str) -> String {
    s.chars().take(MAX_CELL_CHARS).collect()
}

/// Convert HTML Teams message content into clean plain text.
fn strip_html(raw: &str) -> String {
    if !raw.contains('<') || !raw.contains('>') {
        return raw.trim().to_string();
    }
    let mut text = raw.replace("\r\n", "\n");
    for tag in ["style", "script"] {
        loop {
            let low = text.to_lowercase();
            let Some(a) = low.find(&format!("<{tag}")) else { break };
            let end = low[a..]
                .find(&format!("</{tag}>"))
                .map_or(text.len(), |e| a + e + tag.len() + 3);
            text.replace_range(a..end, "");
        }
    }
    let (mut out, mut tag) = (String::new(), String::new());
    for c in text.chars() {
        match (c, tag.is_empty()) {
            ('<', _) => tag = "<".into(),
            ('>', false) => {
                let tl = tag.to_lowercase();
                if ["<br", "<p", "</p", "</div", "<div", "</tr", "</li", "</h"]
                    .iter()
                    .any(|t| tl.starts_with(t))
                    && !out.ends_with('\n')
                    && !out.is_empty()
                {
                    out.push(' ');
                }
                tag.clear();
            }
            (_, false) => tag.push(c),
            (c, true) => out.push(c),
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Convert Slack epoch timestamp (`"1731315600.000100"`) or ISO string into `YYYY-MM-DDTHH:MM:SSZ`.
fn format_slack_ts(ts: &str) -> String {
    let trimmed = ts.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.len() >= 10 && trimmed.as_bytes().get(4) == Some(&b'-') {
        return trimmed.to_string();
    }
    let secs_str = trimmed.split('.').next().unwrap_or("");
    let Ok(secs) = secs_str.parse::<i64>() else {
        return trimmed.to_string();
    };
    if secs <= 0 {
        return trimmed.to_string();
    }
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = crate::scheduler::civil_from_days(days);
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

fn collect_slack_users(root: &Value) -> HashMap<String, UserInfo> {
    let mut map = HashMap::new();
    let add_entry = |id: &str, u: &Value, map: &mut HashMap<String, UserInfo>| {
        if id.is_empty() {
            return;
        }
        let prof = &u["profile"];
        let name = u["real_name"]
            .as_str()
            .or_else(|| prof["real_name"].as_str())
            .or_else(|| prof["display_name"].as_str())
            .or_else(|| u["display_name"].as_str())
            .or_else(|| u["name"].as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let email = u["email"]
            .as_str()
            .or_else(|| prof["email"].as_str())
            .unwrap_or("")
            .trim()
            .to_lowercase();
        if !name.is_empty() || !email.is_empty() {
            map.insert(id.to_string(), UserInfo { name, email });
        }
    };

    for key in ["users", "members"] {
        match &root[key] {
            Value::Array(arr) => {
                for u in arr {
                    let id = u["id"].as_str().unwrap_or("").trim();
                    add_entry(id, u, &mut map);
                }
            }
            Value::Object(obj) => {
                for (id, u) in obj {
                    add_entry(id, u, &mut map);
                }
            }
            _ => {}
        }
    }
    map
}

fn replace_slack_mentions(text: &str, users: &HashMap<String, UserInfo>) -> String {
    let mut out = text.to_string();
    for (uid, info) in users {
        if !info.name.is_empty() {
            out = out.replace(&format!("<@{uid}>"), &format!("@{}", info.name));
        }
    }
    out
}

fn parse_slack_msg(
    m: &Value,
    default_channel: &str,
    users: &HashMap<String, UserInfo>,
    idx: usize,
) -> Option<Vec<String>> {
    let text_raw = m["text"]
        .as_str()
        .or_else(|| m["body"].as_str())
        .unwrap_or("")
        .trim();
    if text_raw.is_empty() {
        return None;
    }
    let subtype = m["subtype"].as_str().unwrap_or("");
    if matches!(subtype, "channel_join" | "channel_leave") {
        return None;
    }
    let uid = m["user"].as_str().unwrap_or("").trim();
    let prof = &m["user_profile"];
    let user_info = users.get(uid);
    let from = prof["real_name"]
        .as_str()
        .or_else(|| prof["display_name"].as_str())
        .or_else(|| m["username"].as_str())
        .or_else(|| user_info.map(|u| u.name.as_str()).filter(|s| !s.is_empty()))
        .unwrap_or(uid)
        .trim()
        .to_string();
    let from_email = prof["email"]
        .as_str()
        .or_else(|| m["email"].as_str())
        .or_else(|| user_info.map(|u| u.email.as_str()))
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let ts_raw = m["ts"]
        .as_str()
        .or_else(|| m["date"].as_str())
        .or_else(|| m["timestamp"].as_str())
        .unwrap_or("");
    let date = format_slack_ts(ts_raw);
    let channel = m["channel"]
        .as_str()
        .unwrap_or(default_channel)
        .trim()
        .trim_start_matches('#')
        .to_string();
    let id = m["client_msg_id"]
        .as_str()
        .or_else(|| m["id"].as_str())
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| format!("slack-{idx}"));
    let thread_id = m["thread_ts"]
        .as_str()
        .or_else(|| m["thread_id"].as_str())
        .unwrap_or("")
        .to_string();
    let body = clean_text(&replace_slack_mentions(text_raw, users));
    Some(vec![
        id,
        "slack".to_string(),
        channel,
        from,
        from_email,
        date,
        thread_id,
        body,
    ])
}

fn parse_teams_msg(m: &Value, default_channel: &str, idx: usize) -> Option<Vec<String>> {
    let body_raw = m["body"]["content"]
        .as_str()
        .or_else(|| m["body"].as_str())
        .or_else(|| m["message"].as_str())
        .or_else(|| m["text"].as_str())
        .or_else(|| m["content"].as_str())
        .unwrap_or("")
        .trim();
    let body = clean_text(&strip_html(body_raw));
    if body.is_empty() {
        return None;
    }
    let from_obj = &m["from"];
    let user_obj = if from_obj["user"].is_object() {
        &from_obj["user"]
    } else {
        from_obj
    };
    let from = user_obj["displayName"]
        .as_str()
        .or_else(|| user_obj["name"].as_str())
        .or_else(|| from_obj.as_str())
        .or_else(|| m["sender"].as_str())
        .or_else(|| m["author"].as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let from_email = user_obj["email"]
        .as_str()
        .or_else(|| user_obj["userPrincipalName"].as_str())
        .or_else(|| m["email"].as_str())
        .or_else(|| m["from_email"].as_str())
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if from.is_empty() && from_email.is_empty() {
        return None;
    }
    let date = m["createdDateTime"]
        .as_str()
        .or_else(|| m["timestamp"].as_str())
        .or_else(|| m["date"].as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let channel = m["channelIdentity"]["displayName"]
        .as_str()
        .or_else(|| m["channel"].as_str())
        .or_else(|| m["topic"].as_str())
        .or_else(|| m["subject"].as_str())
        .unwrap_or(default_channel)
        .trim()
        .trim_start_matches('#')
        .to_string();
    let id = m["id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| format!("teams-{idx}"));
    let thread_id = m["replyToId"]
        .as_str()
        .or_else(|| m["thread_id"].as_str())
        .or_else(|| m["chatId"].as_str())
        .unwrap_or("")
        .to_string();
    Some(vec![
        id,
        "teams".to_string(),
        channel,
        from,
        from_email,
        date,
        thread_id,
        body,
    ])
}

fn is_teams_item(v: &Value) -> bool {
    v.get("createdDateTime").is_some()
        || v.get("channelIdentity").is_some()
        || v["from"].is_object()
        || v["body"].is_object()
        || v.get("replyToId").is_some()
}

fn is_slack_item(v: &Value) -> bool {
    v.get("ts").is_some()
        || v.get("user_profile").is_some()
        || v.get("client_msg_id").is_some()
        || (v.get("type").and_then(Value::as_str) == Some("message") && v.get("text").is_some())
}

fn parse_chat_json(raw: &str) -> Result<Vec<Vec<String>>, String> {
    let val: Value = serde_json::from_str(raw).map_err(|e| format!("invalid chat JSON: {e}"))?;
    let users = collect_slack_users(&val);
    let mut rows = Vec::new();
    let mut idx = 1usize;

    let mut ingest_list = |arr: &[Value], ch: &str, force_teams: bool| {
        for item in arr {
            let parsed = if force_teams || (is_teams_item(item) && !is_slack_item(item)) {
                parse_teams_msg(item, ch, idx)
            } else {
                parse_slack_msg(item, ch, &users, idx)
                    .or_else(|| parse_teams_msg(item, ch, idx))
            };
            if let Some(r) = parsed {
                rows.push(r);
                idx += 1;
            }
        }
    };

    if let Some(arr) = val.as_array() {
        ingest_list(arr, "general", false);
    } else if let Some(obj) = val.as_object() {
        let default_ch = obj
            .get("channel")
            .and_then(Value::as_str)
            .or_else(|| obj.get("topic").and_then(Value::as_str))
            .unwrap_or("general");
        if let Some(arr) = obj.get("value").and_then(Value::as_array) {
            ingest_list(arr, default_ch, true);
        }
        if let Some(arr) = obj.get("messages").and_then(Value::as_array) {
            ingest_list(arr, default_ch, false);
        }
        if let Some(channels) = obj.get("channels").and_then(Value::as_array) {
            for ch in channels {
                let ch_name = ch["name"]
                    .as_str()
                    .or_else(|| ch["channel"].as_str())
                    .unwrap_or(default_ch);
                if let Some(msgs) = ch["messages"].as_array() {
                    ingest_list(msgs, ch_name, false);
                }
            }
        }
        if let Some(chats) = obj.get("chats").and_then(Value::as_array) {
            for ch in chats {
                let topic = ch["topic"]
                    .as_str()
                    .or_else(|| ch["channel"].as_str())
                    .unwrap_or(default_ch);
                if let Some(msgs) = ch["messages"].as_array() {
                    ingest_list(msgs, topic, true);
                }
            }
        }
    }

    if rows.is_empty() {
        return Err("no Slack or Teams chat messages found in JSON export".into());
    }
    Ok(rows)
}

fn parse_chat_csv(path: &Path, delim: u8) -> Result<Vec<Vec<String>>, String> {
    let table = open_csv(path, delim)?;
    let lower: Vec<String> = table.columns.iter().map(|c| c.trim().to_ascii_lowercase()).collect();
    let find_col = |names: &[&str]| -> Option<usize> {
        names.iter().find_map(|n| lower.iter().position(|c| c == n))
    };
    let c_id = find_col(&["id", "message_id", "messageid"]);
    let c_plat = find_col(&["platform", "source"]);
    let c_chan = find_col(&["channel", "chat", "topic", "team", "subject", "channel_name"]);
    let c_from = find_col(&["from", "sender", "author", "user", "display_name", "name"]);
    let c_email = find_col(&["from_email", "email", "sender_email", "upn"]);
    let c_date = find_col(&["date", "timestamp", "created", "createddatetime", "time", "sent"]);
    let c_thread = find_col(&["thread_id", "thread", "reply_to", "replytoid", "thread_ts"]);
    let c_body = find_col(&["body", "message", "content", "text"]);
    if c_body.is_none() || (c_from.is_none() && c_email.is_none()) {
        return Err(format!(
            "chat CSV needs sender (from/sender) and message (message/body) columns; found: {}",
            table.columns.join(", ")
        ));
    }

    let get = |row: &[String], col: Option<usize>| -> String {
        col.and_then(|i| row.get(i)).map(|s| s.trim().to_string()).unwrap_or_default()
    };

    let mut out = Vec::new();
    for (idx, row_res) in table.rows.enumerate() {
        let row = row_res?;
        let body = clean_text(&strip_html(&get(&row, c_body)));
        let from = get(&row, c_from);
        let email = get(&row, c_email).to_lowercase();
        if body.is_empty() || (from.is_empty() && email.is_empty()) {
            continue;
        }
        let id = {
            let v = get(&row, c_id);
            if v.is_empty() { format!("chat-csv-{}", idx + 1) } else { v }
        };
        let platform = {
            let v = get(&row, c_plat).to_ascii_lowercase();
            if v.is_empty() { "teams".to_string() } else { v }
        };
        let channel = {
            let v = get(&row, c_chan);
            if v.is_empty() { "general".to_string() } else { v.trim_start_matches('#').to_string() }
        };
        out.push(vec![
            id,
            platform,
            channel,
            from,
            email,
            get(&row, c_date),
            get(&row, c_thread),
            body,
        ]);
    }
    if out.is_empty() {
        return Err("chat CSV contained no valid messages".into());
    }
    Ok(out)
}

/// True when a `.json` file looks like a Slack or Microsoft Teams chat export.
pub fn looks_like_chat_json(path: &Path) -> bool {
    let Ok(raw) = std::fs::read_to_string(path) else { return false };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else { return false };
    if let Some(arr) = val.as_array() {
        return arr.first().is_some_and(|item| is_slack_item(item) || is_teams_item(item));
    }
    if let Some(obj) = val.as_object() {
        if obj.get("channels").and_then(Value::as_array).is_some()
            || obj.get("chats").and_then(Value::as_array).is_some()
        {
            return true;
        }
        for key in ["messages", "value"] {
            if let Some(arr) = obj.get(key).and_then(Value::as_array) {
                if arr.first().is_some_and(|item| is_slack_item(item) || is_teams_item(item)) {
                    return true;
                }
            }
        }
    }
    false
}

/// True when a `.jsonl` file contains Slack or Teams message JSON objects.
fn parse_chat_jsonl(raw: &str) -> Result<Vec<Vec<String>>, String> {
    let users = HashMap::new();
    let mut rows = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(trimmed) else { continue };
        let parsed = if is_teams_item(&v) && !is_slack_item(&v) {
            parse_teams_msg(&v, "general", idx + 1)
        } else {
            parse_slack_msg(&v, "general", &users, idx + 1)
                .or_else(|| parse_teams_msg(&v, "general", idx + 1))
        };
        if let Some(r) = parsed {
            rows.push(r);
        }
    }
    if rows.is_empty() {
        return Err("no Slack or Teams chat messages found in JSONL export".into());
    }
    Ok(rows)
}

/// Open a Slack JSON or Microsoft Teams JSON/CSV chat export as a normalized `Table`.
pub fn open_chat(path: &Path) -> Result<Table, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let rows: Vec<Vec<String>> = match ext.as_str() {
        "csv" => parse_chat_csv(path, b',')?,
        "tsv" => parse_chat_csv(path, b'\t')?,
        "jsonl" | "ndjson" => {
            let raw = std::fs::read_to_string(path).map_err(|e| format!("could not read chat export: {e}"))?;
            parse_chat_jsonl(&raw)?
        }
        "json" => {
            let raw = std::fs::read_to_string(path).map_err(|e| format!("could not read chat export: {e}"))?;
            parse_chat_json(&raw)?
        }
        _ => {
            return Err(format!(
                "unsupported chat export '.{ext}': expected Slack JSON or Microsoft Teams JSON/CSV"
            ));
        }
    };
    let iter: Box<dyn Iterator<Item = Row>> = Box::new(rows.into_iter().map(Ok));
    Ok(Table {
        columns: chat_columns(),
        rows: iter,
    })
}

/// Normalize a chat row map (from `import::dir`) into `(platform, channel, from, from_email, date, body)`.
pub fn row_fields(o: &Map<String, Value>) -> (String, String, String, String, String, String) {
    let s = |k: &str| o.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    (
        s("platform"),
        s("channel"),
        s("from"),
        s("from_email"),
        s("date"),
        s("body"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_slack_json_with_user_resolution_and_mentions() {
        let dir = std::env::temp_dir().join(format!("ergon-chat-slack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("slack.json");
        std::fs::write(
            &file,
            r#"{
                "channel": "lab-cases",
                "users": [
                    {"id": "U1", "real_name": "Vik Cole", "email": "vik@harbor.example"},
                    {"id": "U2", "real_name": "Ana Brandt", "email": "ana@harbor.example"}
                ],
                "messages": [
                    {"type": "message", "user": "U1", "ts": "1731315600.000100", "text": "Sent crown slip to <@U2> for tracking."}
                ]
            }"#,
        )
        .unwrap();
        assert!(looks_like_chat_json(&file));
        let tbl = open_chat(&file).unwrap();
        assert_eq!(tbl.columns, chat_columns());
        let rows: Vec<Vec<String>> = tbl.rows.map(Result::unwrap).collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0][1], "slack");
        assert_eq!(rows[0][2], "lab-cases");
        assert_eq!(rows[0][3], "Vik Cole");
        assert_eq!(rows[0][4], "vik@harbor.example");
        assert!(rows[0][5].starts_with("2024-11-11T"));
        assert!(rows[0][7].contains("@Ana Brandt"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_teams_json_and_csv_exports() {
        let dir = std::env::temp_dir().join(format!("ergon-chat-teams-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let jf = dir.join("teams.json");
        std::fs::write(
            &jf,
            r#"{
                "channel": "Dock Dispatch",
                "value": [
                    {"id": "t1", "createdDateTime": "2026-11-10T08:00:00Z", "from": {"user": {"displayName": "Carlos Mendez", "email": "carlos@freight.example"}}, "body": {"contentType": "html", "content": "<p><b>Dock Door</b>: Assigned door 4.</p>"}}
                ]
            }"#,
        )
        .unwrap();
        assert!(looks_like_chat_json(&jf));
        let tbl = open_chat(&jf).unwrap();
        let rows: Vec<Vec<String>> = tbl.rows.map(Result::unwrap).collect();
        assert_eq!(rows[0][1], "teams");
        assert_eq!(rows[0][3], "Carlos Mendez");
        assert_eq!(rows[0][7], "Dock Door: Assigned door 4.");

        let cf = dir.join("teams.csv");
        std::fs::write(
            &cf,
            "Timestamp,Sender,Email,Channel,Message\n2026-11-11T09:00:00Z,Sam Ortiz,sam@clinic.example,Intake,\"Referral triage entered in WebPT\"\n",
        )
        .unwrap();
        let tbl_csv = open_chat(&cf).unwrap();
        let csv_rows: Vec<Vec<String>> = tbl_csv.rows.map(Result::unwrap).collect();
        assert_eq!(csv_rows.len(), 1);
        assert_eq!(csv_rows[0][2], "Intake");
        assert_eq!(csv_rows[0][3], "Sam Ortiz");
        assert_eq!(csv_rows[0][7], "Referral triage entered in WebPT");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
