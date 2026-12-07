//! The warehouse board: one board that people see as a company app and agents use as a tool.

use ergon_rs::{execute_tool_full, library, serve, Config, ToolCtx};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn setup(name: &str) -> (std::path::PathBuf, Config, SocketAddr) {
    let root = std::env::temp_dir().join(format!("ergon-board-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (data_dir, workspace_dir) = (root.join("data"), root.join("workspace"));
    let cfg = Config { memory_path: data_dir.join("memory.md"), data_dir, workspace_dir, model_base_url: "http://127.0.0.1:9".into(), model_id: "t".into(), api_key: None };
    cfg.ensure_dirs().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let c = cfg.clone();
    std::thread::spawn(move || {
        let _ = serve(listener, c);
    });
    std::thread::sleep(Duration::from_millis(60));
    (root, cfg, addr)
}

fn http(addr: SocketAddr, method: &str, path: &str, body: &str) -> (u16, String, String) {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", addr.port(), body.len());
    s.write_all(req.as_bytes()).unwrap();
    let mut raw = String::new();
    let _ = s.read_to_string(&mut raw);
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    (head.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0), head.to_string(), body.to_string())
}

#[test]
fn agent_and_people_share_one_board() {
    let (root, cfg, addr) = setup("share");
    let ctx = ToolCtx { library: Arc::new(Mutex::new(library::Library::load(&cfg.data_dir))), root_data_dir: cfg.data_dir.clone(), person_id: "ray".into() };
    let tool = |args: Value| execute_tool_full(&cfg, &ctx, "board", &args).map(|s| serde_json::from_str::<Value>(&s).unwrap());

    // The agent sees lines A to S with example jobs, and finds one by text.
    let board = tool(json!({"action": "get"})).unwrap();
    assert_eq!(board["lines"].as_array().unwrap().len(), 19);
    assert_eq!(board["sample_data"], json!(true));
    // Counts come from the tool, so an answer never has to add up cards.
    let by = board["by_status"].as_object().unwrap();
    assert_eq!(by.values().map(|n| n.as_u64().unwrap()).sum::<u64>(), board["job_count"].as_u64().unwrap());
    assert_eq!(by["open"], json!(4));
    assert!(board["brand"].is_null(), "logo and colours are for the page, not the model");
    let hit = tool(json!({"action": "find", "text": "harbor"})).unwrap();
    assert_eq!(hit["count"], json!(1));
    let id = hit["matches"][0]["id"].as_str().unwrap().to_string();

    // The agent changes it; a person's browser (the HTTP route the board page uses) sees the change.
    tool(json!({"action": "set_status", "id": id, "status": "ready", "expected_revision": 1})).unwrap();
    let (code, _, body) = http(addr, "GET", "/api/desk/board", "");
    assert_eq!(code, 200, "{body}");
    let seen: Value = serde_json::from_str(&body).unwrap();
    assert!(seen["brand"]["legend"].is_object());
    let job = seen["lines"][0]["jobs"].as_array().unwrap().iter().find(|j| j["id"] == json!(id)).unwrap();
    assert_eq!((job["status"].clone(), job["revision"].clone(), job["updated_by"].clone()), (json!("ready"), json!(2), json!("ray")));

    // A person adds a job on line S; the agent finds it.
    let (code, _, _) = http(addr, "POST", "/api/desk/board", &json!({"action": "save", "line": "S", "title": "Test Co, 8 stools"}).to_string());
    assert_eq!(code, 200);
    assert_eq!(tool(json!({"action": "find", "line": "s"})).unwrap()["count"], json!(1));

    // A stale edit is refused and nothing is written; bad input is refused too.
    let stale = tool(json!({"action": "set_status", "id": id, "status": "hold", "expected_revision": 1})).unwrap_err();
    assert!(stale.starts_with("conflict"), "{stale}");
    assert_eq!(tool(json!({"action": "find", "text": "harbor"})).unwrap()["matches"][0]["status"], json!("ready"));
    for bad in [json!({"action": "save", "line": "T", "title": "x"}), json!({"action": "save", "line": "A", "title": "x\ny"}), json!({"action": "set_status", "id": id, "status": "done?"}), json!({"action": "save", "line": "A"}), json!({"action": "remove", "id": "nope"})] {
        assert!(tool(bad.clone()).is_err(), "{bad}");
    }

    tool(json!({"action": "remove", "id": id})).unwrap();
    assert_eq!(tool(json!({"action": "find", "text": "harbor"})).unwrap()["count"], json!(0));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_board_is_a_library_app_with_its_own_locked_page() {
    let (root, _cfg, addr) = setup("page");
    let (code, _, body) = http(addr, "GET", "/api/library", "");
    assert_eq!(code, 200);
    let lib: Value = serde_json::from_str(&body).unwrap();
    let app = lib["items"].as_array().unwrap().iter().find(|i| i["id"] == json!("warehouse-board")).expect("board app in the library");
    assert_eq!((app["kind"].clone(), app["url"].clone()), (json!("app"), json!("/api/desk/board/page")));

    let (code, head, page) = http(addr, "GET", "/api/desk/board/page", "");
    assert_eq!(code, 200);
    assert!(page.contains("Warehouse board") && !page.to_lowercase().contains("bay"));
    let head = head.to_ascii_lowercase();
    assert!(head.contains("connect-src 'self'") && head.contains("frame-ancestors 'self'") && head.contains("x-frame-options: sameorigin"), "{head}");
    let _ = std::fs::remove_dir_all(&root);
}
