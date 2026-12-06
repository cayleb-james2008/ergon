//! The Connections screen's data: the small baseline set of apps every company
//! starts from, in one standard shape (how you sign in, what it can read and
//! write, which writes wait for approval, how risky it is, and how much of it
//! is actually proven). The plugin catalog and the OAuth code stay the single
//! source for tools and sign-in; this adds only what they do not say.
//!
//! The administrator can set each app to read-only. That is enforced where
//! actions run (`plugins::execute_plugin_action`), and for Microsoft and
//! Google it also narrows the permissions asked for at sign-in.

use crate::tools::atomic_write_bytes_with_mode;
use crate::{plugin_cloud, plugins};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());

struct Card {
    id: &'static str,
    name: &'static str,
    blurb: &'static str,
    /// Which OAuth sign-in this app uses ("microsoft" / "google"), if any.
    provider: Option<&'static str>,
    /// Catalog plugins whose actions this app offers.
    plugins: &'static [&'static str],
    /// Tools to show when the app has no catalog plugin: (name, label, write?).
    own_tools: &'static [(&'static str, &'static str, bool)],
    auth: &'static str,
    risk: &'static str,
    risk_note: &'static str,
    /// "built": works and is tested against a stand-in service. "not_yet_proven": defined only.
    proof: &'static str,
    proof_note: &'static str,
    setup: &'static [&'static str],
}

const CARDS: &[Card] = &[
    Card {
        id: "m365",
        name: "Microsoft 365",
        blurb: "Outlook mail and calendar, OneDrive and SharePoint files.",
        provider: Some("microsoft"),
        plugins: &["outlook-mail", "outlook-calendar", "onedrive-sharepoint"],
        own_tools: &[],
        auth: "Sign in with Microsoft on its own page (OAuth, PKCE); sign-in tokens are stored encrypted",
        risk: "medium",
        risk_note: "Sends mail and books meetings as the person, so every send waits for approval.",
        proof: "built",
        proof_note: "Sign-in, reading mail, calendar and files, and approval before sending are tested against a stand-in Microsoft service. Not yet tried on a real Microsoft 365 company account.",
        setup: &[
            "In the Microsoft Entra admin center, register a new application (a one-time step for your company).",
            "Add the redirect address shown below as a Web redirect.",
            "Under API permissions add the Microsoft Graph delegated permissions listed below. Your IT admin may need to click Grant admin consent.",
            "Create a client secret, then paste the Application (client) ID, Directory (tenant) ID and secret here and save.",
            "Press Sign in. Each employee signs in once with their own work account.",
        ],
    },
    Card {
        id: "teams",
        name: "Microsoft Teams",
        blurb: "Read channel messages and post updates.",
        provider: Some("microsoft"),
        plugins: &["microsoft-teams"],
        own_tools: &[],
        auth: "Sign in with Microsoft (same sign-in as Microsoft 365)",
        risk: "medium",
        risk_note: "Posts into shared channels where the whole team sees it, so every post waits for approval.",
        proof: "built",
        proof_note: "Reading a channel and posting with approval are tested against a stand-in Microsoft service. Not yet tried on a real Teams.",
        setup: &[
            "Set up Microsoft 365 first; Teams uses the same app registration and sign-in.",
            "Your IT admin must grant admin consent for the Teams permissions (channel messages need it).",
        ],
    },
    Card {
        id: "google",
        name: "Google Workspace",
        blurb: "Gmail, Google Calendar and Drive.",
        provider: Some("google"),
        plugins: &["google-gmail", "google-calendar", "google-drive"],
        own_tools: &[],
        auth: "Sign in with Google on its own page (OAuth, PKCE); sign-in tokens are stored encrypted",
        risk: "medium",
        risk_note: "Sends mail and books meetings as the person, so every send waits for approval.",
        proof: "built",
        proof_note: "Sign-in, reading Gmail, calendar and Drive, and approval before sending are tested against a stand-in Google service. Not yet tried on a real Google Workspace.",
        setup: &[
            "In Google Cloud Console create an OAuth client (type Web application) for your company.",
            "Add the redirect address shown below, and enable the Gmail, Calendar and Drive APIs.",
            "Paste the client ID and secret here and save, then press Sign in.",
        ],
    },
    Card {
        id: "slack",
        name: "Slack",
        blurb: "Read channels and post messages.",
        provider: None,
        plugins: &["slack"],
        own_tools: &[],
        auth: "Sign in with Slack (OAuth), not built yet",
        risk: "medium",
        risk_note: "Posts where the whole team sees it, so every post would wait for approval.",
        proof: "not_yet_proven",
        proof_note: "Only listed so far. Sign-in and actions are not built, so nothing here can be connected yet.",
        setup: &["Not available yet. When built, an admin will create a Slack app and paste its token here."],
    },
    Card {
        id: "quickbooks",
        name: "QuickBooks Online",
        blurb: "Invoices, customers and unpaid balances.",
        provider: None,
        plugins: &["quickbooks"],
        own_tools: &[],
        auth: "Sign in with Intuit (OAuth), not built yet",
        risk: "high",
        risk_note: "Holds company money records; any write (invoice, payment) would wait for approval.",
        proof: "not_yet_proven",
        proof_note: "Only listed so far. Sign-in and actions are not built, so nothing here can be connected yet.",
        setup: &["Not available yet. When built, an admin will register an Intuit developer app and approve the company file."],
    },
    Card {
        id: "email",
        name: "Email (IMAP and SMTP)",
        blurb: "Any mailbox that speaks IMAP and SMTP, including Outlook and Gmail.",
        provider: None,
        plugins: &[],
        own_tools: &[("read_inbox", "Read inbox", false), ("send_mail", "Send email", true)],
        auth: "Mailbox app password, only for servers with no sign-in (Outlook and Gmail use the sign-in above)",
        risk: "medium",
        risk_note: "Sends mail as the mailbox, so every send waits for approval.",
        proof: "built",
        proof_note: "Reading and approval-gated sending are tested against stand-in mail servers on this machine. Not yet tried on a real company mailbox.",
        setup: &["Get the IMAP and SMTP server names, a username and an app password from whoever runs your mail."],
    },
    Card {
        id: "webhook",
        name: "Web hook (HTTP)",
        blurb: "Receive signed events and call any web address.",
        provider: None,
        plugins: &[],
        own_tools: &[("receive_event", "Receive a signed event", false), ("call_url", "Call a web address", true)],
        auth: "Shared signing secret or header token",
        risk: "high",
        risk_note: "Can send company data to any address, so every call waits for approval.",
        proof: "built",
        proof_note: "Signed receiving and approval-gated calling are tested against stand-in servers on this machine.",
        setup: &["Decide the web address to call or receive from, and a shared secret both sides know."],
    },
];

fn card(id: &str) -> Option<&'static Card> {
    CARDS.iter().find(|c| c.id == id)
}

fn path(root_data_dir: &Path) -> PathBuf {
    root_data_dir.join("connections.json")
}

fn load(root_data_dir: &Path) -> Value {
    std::fs::read_to_string(path(root_data_dir))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or(Value::Null)
}

/// "read_only" or "read_write" for one app. Writes still wait for approval either way.
pub fn access(root_data_dir: &Path, card_id: &str) -> &'static str {
    match load(root_data_dir)["access"][card_id].as_str() {
        Some("read_only") => "read_only",
        _ => "read_write",
    }
}

pub fn set_access(root_data_dir: &Path, card_id: &str, value: &str) -> Result<(), String> {
    if card(card_id).is_none() {
        return Err(format!("unknown connection: {card_id}"));
    }
    if !matches!(value, "read_only" | "read_write") {
        return Err("access must be read_only or read_write".to_string());
    }
    let _g = LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut doc = load(root_data_dir);
    if !doc.is_object() {
        doc = json!({});
    }
    doc["access"][card_id] = json!(value);
    atomic_write_bytes_with_mode(&path(root_data_dir), doc.to_string().as_bytes(), Some(0o600))
        .map_err(|e| format!("write connections.json: {e}"))
}

/// Why this plugin action must not run, or None if the administrator allows it.
pub fn write_blocked(root_data_dir: &Path, plugin_id: &str) -> Option<String> {
    let c = CARDS.iter().find(|c| c.plugins.contains(&plugin_id))?;
    (access(root_data_dir, c.id) == "read_only")
        .then(|| format!("{} is set to read-only by your administrator, so it cannot make changes.", c.name))
}

/// True when every app that shares this sign-in is read-only, so sign-in can ask for less.
pub fn provider_read_only(root_data_dir: &Path, provider: &str) -> bool {
    CARDS
        .iter()
        .filter(|c| c.provider == Some(provider))
        .all(|c| access(root_data_dir, c.id) == "read_only")
}

pub fn connections_json(
    root_data_dir: &Path,
    person_data_dir: &Path,
    origin: &str,
    can_manage: bool,
) -> Value {
    let suites = plugin_cloud::list_oauth_suites_json(root_data_dir, person_data_dir, origin);
    let suite = |provider: &str| {
        suites["suites"]
            .as_array()
            .and_then(|a| a.iter().find(|s| s["provider"] == provider))
            .cloned()
    };
    let items: Vec<Value> = CARDS
        .iter()
        .map(|c| {
            let mut tools: Vec<Value> = c
                .plugins
                .iter()
                .filter_map(|id| plugins::find_plugin_for_person(person_data_dir, id))
                .flat_map(|p| p.actions)
                .map(|a| {
                    json!({
                        "name": a.name, "label": a.label,
                        "write": a.access == "write",
                        "needs_approval": a.requires_approval,
                    })
                })
                .collect();
            tools.extend(c.own_tools.iter().map(|(name, label, write)| {
                json!({ "name": name, "label": label, "write": write, "needs_approval": write })
            }));
            let s = c.provider.and_then(suite);
            let configured = s.as_ref().is_some_and(|s| s["configured"] == true);
            let connected = s.as_ref().is_some_and(|s| s["connected"] == true);
            let status = if c.proof != "built" {
                "not_available"
            } else if connected {
                "connected"
            } else {
                "needs_setup"
            };
            json!({
                "id": c.id, "name": c.name, "blurb": c.blurb, "auth": c.auth,
                "provider": c.provider,
                "risk": c.risk, "risk_note": c.risk_note,
                "proof": c.proof, "proof_note": c.proof_note,
                "access": access(root_data_dir, c.id),
                "tools": tools,
                "status": status, "configured": configured, "connected": connected,
                "account": s.as_ref().and_then(|s| s["account_email"].as_str()),
                "scopes": s.as_ref().and_then(|s| s["scopes"].as_str()),
                "tenant": s.as_ref().and_then(|s| s["tenant"].as_str()),
                "client_id": s.as_ref().and_then(|s| s["client_id"].as_str()),
                "has_client_secret": s.as_ref().is_some_and(|s| s["has_client_secret"] == true),
                "setup": c.setup,
            })
        })
        .collect();
    json!({
        "connections": items,
        "can_manage": can_manage,
        "redirect_uri": suites["suites"][0]["redirect_uri"],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_plugin_belongs_to_one_card_and_proof_is_honest() {
        let mut seen = std::collections::HashSet::new();
        for c in CARDS {
            for p in c.plugins {
                assert!(seen.insert(*p), "{p} is on two cards");
                assert!(plugins::find_plugin(p).is_some(), "{p} missing from the plugin catalog");
            }
            assert!(matches!(c.proof, "built" | "not_yet_proven"));
            assert!(matches!(c.risk, "low" | "medium" | "high"));
        }
        assert_eq!(CARDS.len(), 7);
    }
}
