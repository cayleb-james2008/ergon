//! Which held calls may share one card. Only plain rows going to a company web app's own route do: flat values,
//! with nothing in them or in the app's name that reads as money, erasing, a person's address or a message. Mail,
//! messages, money, deletes, access changes and clicks on a computer are never grouped: each keeps its own card
//! and its own yes. A group is only a way of showing and answering: one tap settles every row in it one by one,
//! through the same routes a single card uses, so each row keeps its own record.

use crate::asked::{erases, moves_money, Outward};
use crate::connectors::{row_fields, ROUTE_PREFIX};
use serde_json::Value;

/// Field names that make a row a message to someone, whatever the app is called.
const PEOPLE: &[&str] = &["bcc", "body", "cc", "email", "mail", "message", "mobile", "phone", "recipient", "recipients", "sms", "subject", "to"];

/// The app a row goes to, when it is a plain row for a route that was made for a web app.
pub fn plain_row(connector_id: &str, connector_name: &str, payload: &Value) -> Option<String> {
    let app = connector_name.strip_prefix("Web app route ")?;
    let fields = row_fields(payload)?;
    // The route's own address says what it does ("/purchase", "/delete-row"), so it is read as the action too.
    let call = Outward { destination: app, action: app, args: payload, configured: &[] };
    let plain = connector_id.starts_with(ROUTE_PREFIX)
        && !payload.as_object()?.keys().any(|k| PEOPLE.contains(&k.to_lowercase().as_str()))
        && !fields.contains('@')
        && !crate::trust::money_words(&format!("{app} {fields}").to_lowercase())
        && !moves_money(&call)
        && !erases(&call);
    plain.then(|| app.to_string())
}

/// The group a held decision belongs to: plain rows for the same route from the same chat. None keeps its own card.
pub fn key(d: &Value) -> Option<String> {
    if d["kind"] != "connector_delivery" {
        return None;
    }
    let id = d["connector_id"].as_str()?;
    plain_row(id, d["connector_name"].as_str()?, &d["payload"])?;
    Some(format!("rows:{}:{id}", d["thread_id"].as_str().unwrap_or("")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn held(kind: &str, id: &str, name: &str, payload: Value) -> Value {
        json!({"kind": kind, "connector_id": id, "connector_name": name, "thread_id": "t1", "payload": payload})
    }

    #[test]
    fn plain_rows_for_one_route_share_a_group() {
        let a = held("connector_delivery", "route-x-1", "Web app route shop.example/api/receive", json!({"po": "PO-7", "qty": 3}));
        let b = held("connector_delivery", "route-x-1", "Web app route shop.example/api/receive", json!({"po": "PO-8", "qty": 1, "note": "damaged"}));
        assert_eq!(key(&a), Some("rows:t1:route-x-1".into()));
        assert_eq!(key(&a), key(&b));
        let mut other_chat = a.clone();
        other_chat["thread_id"] = json!("t2");
        assert_ne!(key(&a), key(&other_chat));
    }

    #[test]
    fn mail_money_deleting_and_messages_never_group() {
        let route = "Web app route shop.example/api/receive";
        let rows = |payload: Value| held("connector_delivery", "route-x-1", route, payload);
        assert_eq!(key(&held("connector_delivery", "work-email-send", "Work mail", json!({"to": "a@b.example", "body": "hi"}))), None, "mail");
        assert_eq!(key(&held("plugin_action", "route-x-1", route, json!({"po": "PO-7"}))), None, "other kinds");
        assert_eq!(key(&held("delete", "route-x-1", route, json!({"po": "PO-7"}))), None);
        for (why, payload) in [
            ("a price", json!({"po": "PO-7", "price": 12})),
            ("an amount in dollars", json!({"po": "PO-7", "total": "$40"})),
            ("an invoice", json!({"invoice": "I-1", "qty": 2})),
            ("an address", json!({"po": "PO-7", "contact": "pat@demo.example"})),
            ("a recipient", json!({"to": "Pat", "qty": 2})),
            ("a message", json!({"message": "Running late", "qty": 2})),
            ("a delete", json!({"op": "delete", "po": "PO-7"})),
            ("a nested value", json!({"po": {"n": 1}})),
            ("nothing in it", json!({})),
        ] {
            assert_eq!(key(&rows(payload)), None, "{why}");
        }
        for app in ["Web app route billing.example/api/entries", "Web app route shop.example/api/purchase", "Web app route shop.example/api/delete-row"] {
            assert_eq!(key(&held("connector_delivery", "route-x-1", app, json!({"po": "PO-7"}))), None, "{app}");
        }
        // A route nobody made for a web app, or one whose id is not a route's, is not a row.
        assert_eq!(key(&held("connector_delivery", "route-x-1", "Zapier", json!({"po": "PO-7"}))), None);
        assert_eq!(key(&held("connector_delivery", "hook-1", route, json!({"po": "PO-7"}))), None);
    }
}
