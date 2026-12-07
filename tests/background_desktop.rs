//! The agent's background computer use, through the real tool call and hub, with the
//! stand-in app at the outside edge.
use ergon_rs::desktop_control::{execute_desktop_action, live_frame, mint_pair_token, pair_node_with_token, settle_pc_work};
use serde_json::json;

#[test]
fn send_waits_for_a_yes_and_the_picture_stays_off_the_model() {
    let root = std::env::temp_dir().join(format!("ergon-bg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let token = mint_pair_token(&root, "emp", "emp", "pc", None).unwrap()["token"].as_str().unwrap().to_string();
    let node = pair_node_with_token(&root, &token, "pc", "windows", "x86_64", Some("sim")).unwrap();

    let typed = execute_desktop_action(&root, "emp", false, None, "ui.type_text", &json!({"window": "1", "element": "e1", "text": "Hi"})).unwrap();
    assert_eq!(typed.result["did"], "type_text");
    assert!(typed.result.get("frame").is_none(), "{}", typed.result);
    assert!(live_frame("emp")["image_base64"].is_string());
    assert!(live_frame("someone-else").is_null());

    let send = json!({"window": "1", "element": "e2"});
    let asked = execute_desktop_action(&root, "emp", false, None, "ui.click", &send).unwrap();
    let question = asked.result["needs_yes"].as_str().expect("send waits").to_string();

    let payload = json!({"action": "ui.click", "node_id": node.id, "window": "1", "element": "e2", "confirmed": question});
    assert!(settle_pc_work(&root, "emp", &json!({"payload": payload}), true).starts_with("Done"));
    assert!(settle_pc_work(&root, "emp", &json!({"payload": payload}), false).starts_with("Declined"));

    // An administrator's agent does not work in someone else's apps.
    assert!(execute_desktop_action(&root, "boss", true, Some(&node.id), "ui.read_window", &json!({"window": "1"})).is_err());
    let _ = std::fs::remove_dir_all(&root);
}
