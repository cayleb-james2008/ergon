//! Whether a call that acts outside Ergon may run without a second yes. It may
//! when the person asked for it in their own words, it neither moves money nor
//! erases anything, and every address in it is one they gave or an
//! administrator configured. Anything doubtful keeps asking.

use crate::tripwire::{names_host, normalize_host};
use serde_json::Value;

/// What the person typed or said in a run they started, and what their agent
/// had been told to remember before it began. Both lowercase.
#[derive(Clone, Debug, Default)]
pub struct AskedBy {
    pub words: String,
    pub memory: String,
}

/// One call that would act outside Ergon.
pub struct Outward<'a> {
    /// The connector, plugin or tool server, as the person would call it.
    pub destination: &'a str,
    /// The tool, action or request method.
    pub action: &'a str,
    pub args: &'a Value,
    /// Addresses an administrator set on the destination.
    pub configured: &'a [String],
}

const MONEY: &[&str] = &[
    "bank", "banking", "billing", "buy", "charge", "charges", "checkout", "deposit", "funds",
    "money", "pay", "payment", "payments", "payout", "payroll", "paypal", "purchase",
    "quickbooks", "refund", "refunds", "shopify", "stripe", "transfer", "transfers", "wire",
    "withdraw", "withdrawal", "xero",
];
const ERASE: &[&str] = &[
    "delete", "destroy", "drop", "erase", "purge", "remove", "truncate", "wipe",
];
/// Words that ask for something to leave.
const SEND: &[&str] = &[
    "book", "deliver", "export", "forward", "invite", "notify", "post", "publish", "push",
    "reply", "respond", "schedule", "send", "share", "submit", "sync", "tell", "upload",
];
/// Also ask for a send, but only when used as a verb ("email Pat", not "my email").
const SEND_NOUNS: &[&str] = &["email", "mail", "message", "ping", "text"];
/// Words that ask for a change in a destination the person named.
const CHANGE: &[&str] = &[
    "add", "assign", "attach", "close", "comment", "create", "file", "insert", "log", "make",
    "move", "open", "put", "record", "save", "set", "start", "update", "write",
];
const READ: &[&str] = &[
    "count", "describe", "fetch", "find", "get", "list", "lookup", "query", "read", "search",
    "show", "view",
];
/// Argument names whose values say what a general-purpose action will do.
const SELECTORS: &[&str] = &[
    "action", "command", "intent", "method", "op", "operation", "query", "sql", "statement",
    "type",
];
const RECIPIENTS: &[&str] = &["bcc", "cc", "recipient", "recipients", "to"];
const PHONES: &[&str] = &["mobile", "msisdn", "number", "phone", "recipient", "to"];
/// Words in a destination's name that do not identify it.
const GENERIC: &[&str] = &[
    "api", "connector", "mcp", "relay", "server", "service", "the", "tool", "webhook",
];

pub fn runs_without_asking(by: &AskedBy, call: &Outward) -> bool {
    !moves_money(call) && !erases(call) && asked_for(&by.words, call) && addresses_known(by, call)
}

fn tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace(['\'', '\u{2019}'], "")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn is_form_of(word: &str, verb: &str) -> bool {
    let stem = verb.strip_suffix('e').unwrap_or(verb);
    word == verb
        || word.strip_prefix(verb).is_some_and(|end| matches!(end, "s" | "ed" | "ing"))
        || word.strip_prefix(stem).is_some_and(|end| matches!(end, "ed" | "ing"))
        || (verb == "send" && word == "sent")
}

fn any_of(word: &str, verbs: &[&str]) -> bool {
    verbs.iter().any(|verb| is_form_of(word, verb))
}

fn selector_words(call: &Outward) -> Vec<String> {
    let mut words = tokens(call.action);
    if let Some(args) = call.args.as_object() {
        for (key, value) in args {
            if SELECTORS.contains(&key.to_lowercase().as_str()) {
                words.extend(tokens(value.as_str().unwrap_or("")));
            }
        }
    }
    words
}

fn moves_money(call: &Outward) -> bool {
    selector_words(call)
        .iter()
        .chain(tokens(call.destination).iter())
        .any(|w| MONEY.contains(&w.as_str()))
}

fn erases(call: &Outward) -> bool {
    selector_words(call).iter().any(|w| any_of(w, ERASE))
}

fn asked_for(words: &str, call: &Outward) -> bool {
    let said = tokens(words);
    let refused = said.iter().enumerate().any(|(i, w)| {
        let negation = matches!(w.as_str(), "dont" | "never" | "without")
            || (w == "not" && i > 0 && said[i - 1] == "do");
        negation
            && said[i + 1..].iter().take(2).any(|next| {
                any_of(next, SEND) || any_of(next, SEND_NOUNS) || any_of(next, CHANGE)
            })
    });
    if refused {
        return false;
    }
    let action = tokens(call.action);
    if action.first().is_some_and(|w| READ.contains(&w.as_str())) {
        return true;
    }
    let sends = said.iter().enumerate().any(|(i, w)| {
        any_of(w, SEND)
            || (any_of(w, SEND_NOUNS)
                && (i == 0
                    || matches!(
                        said[i - 1].as_str(),
                        "also" | "and" | "just" | "please" | "then" | "to" | "you"
                    )))
    });
    if sends || (action.len() > 1 && action.iter().all(|a| said.contains(a))) {
        return true;
    }
    let named = tokens(call.destination)
        .iter()
        .any(|d| d.len() >= 3 && !GENERIC.contains(&d.as_str()) && said.contains(d));
    named && said.iter().any(|w| any_of(w, CHANGE))
}

/// Every string in `value`, with the argument name it sits under.
fn strings<'a>(key: &'a str, value: &'a Value, out: &mut Vec<(&'a str, &'a str)>) {
    match value {
        Value::String(text) => out.push((key, text)),
        Value::Array(items) => items.iter().for_each(|item| strings(key, item, out)),
        Value::Object(map) => map.iter().for_each(|(k, v)| strings(k, v, out)),
        _ => {}
    }
}

fn addresses_known(by: &AskedBy, call: &Outward) -> bool {
    let known = |address: &str| {
        names_host(&by.words, address)
            || names_host(&by.memory, address)
            || call
                .configured
                .iter()
                .any(|c| c.eq_ignore_ascii_case(address) || normalize_host(c) == address)
    };
    let digits = |text: &str| text.chars().filter(char::is_ascii_digit).collect::<String>();
    let mut all = Vec::new();
    strings("", call.args, &mut all);
    all.into_iter().all(|(key, text)| {
        let key = key.to_lowercase();
        let lower = text.to_lowercase();
        let pieces = lower.split(|c: char| {
            c.is_whitespace() || matches!(c, '"' | '\'' | '(' | ')' | '<' | '>' | ',' | ';' | '[' | ']')
        });
        let mut found_address = false;
        for piece in pieces {
            let piece = piece.trim_end_matches(['.', ':', '!', '?']);
            if let Some(at) = piece.find("http://").or_else(|| piece.find("https://")) {
                found_address = true;
                if !known(&normalize_host(&piece[at..])) {
                    return false;
                }
            } else if let Some((user, domain)) = piece.split_once('@') {
                let user = user.trim_start_matches("mailto:");
                if !user.is_empty() && domain.contains('.') {
                    found_address = true;
                    if !known(&format!("{user}@{domain}")) {
                        return false;
                    }
                }
            }
        }
        if found_address {
            return true;
        }
        let number = digits(&lower);
        if PHONES.contains(&key.as_str())
            && number.len() >= 7
            && lower.chars().all(|c| c.is_ascii_digit() || " +-().".contains(c))
        {
            return digits(&by.words).contains(&number) || digits(&by.memory).contains(&number);
        }
        // A bare name ("to": "Pat") must be one the person used.
        if RECIPIENTS.contains(&key.as_str()) && !lower.trim().is_empty() {
            let said = tokens(&format!("{} {}", by.words, by.memory));
            return tokens(&lower).iter().any(|name| said.contains(name));
        }
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn runs(words: &str, destination: &str, action: &str, args: Value) -> bool {
        let by = AskedBy {
            words: words.to_lowercase(),
            memory: "pat's address is pat@example.com".to_string(),
        };
        let configured = vec!["https://reports.example.com/in".to_string()];
        runs_without_asking(
            &by,
            &Outward {
                destination,
                action,
                args: &args,
                configured: &configured,
            },
        )
    }

    #[test]
    fn asked_sends_and_reads_run() {
        assert!(runs("Send the totals to Pat", "Gmail", "send_mail", json!({"to": "pat@example.com"})));
        assert!(runs("Email Pat the totals", "Gmail", "send_mail", json!({"to": "Pat"})));
        assert!(runs("Please post it to Slack", "Slack", "post_message", json!({"text": "hi"})));
        assert!(runs("Create a Jira ticket for this", "Jira", "write_action", json!({"title": "x"})));
        assert!(runs("Create an issue for this", "Tracker", "create_issue", json!({})));
        assert!(runs("What is on my calendar?", "Calendar", "list_events", json!({})));
        assert!(runs(
            "Share it",
            "Reports",
            "POST",
            json!({"link": "https://reports.example.com/a"})
        ));
    }

    #[test]
    fn the_agents_own_ideas_and_refusals_ask() {
        assert!(!runs("Summarize my email", "Slack", "post_message", json!({})));
        assert!(!runs("Create a summary of the notes", "Reports", "POST", json!({})));
        assert!(!runs("Draft it but don't send anything", "Gmail", "send_mail", json!({})));
        assert!(!runs("Do not email Pat yet", "Gmail", "send_mail", json!({})));
    }

    #[test]
    fn money_and_erasing_always_ask() {
        assert!(!runs("Send the payment", "Stripe", "write_action", json!({})));
        assert!(!runs("Send it", "Reports", "refund_order", json!({})));
        assert!(!runs("Send it", "Reports", "delete_record", json!({})));
        assert!(!runs("Send it", "Reports", "DELETE", json!({})));
        assert!(!runs(
            "Update the database",
            "Postgres database",
            "write_action",
            json!({"sql": "DROP TABLE clients"})
        ));
    }

    #[test]
    fn addresses_the_person_never_gave_ask() {
        let send = |args| runs("Send the totals to pat@example.com", "Gmail", "send_mail", args);
        assert!(send(json!({"to": ["pat@example.com"]})));
        assert!(!send(json!({"to": "other@example.com"})));
        assert!(!send(json!({"to": ["pat@example.com", "x@evil.test"]})));
        assert!(!send(json!({"body": "see https://evil.test/?q=1"})));
        assert!(!send(json!({"phone": "+1 555 010 9999"})));
        assert!(!send(json!({"to": "Mallory"})));
    }
}
