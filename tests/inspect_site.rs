//! learn_task's site reader finds the direct route a web app uses: forms and the calls its own script makes.

use ergon_rs::{tools, Config};
use std::io::{Read, Write};
use std::net::TcpListener;

fn site() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut st in l.incoming().flatten() {
            let mut buf = [0u8; 4096];
            let n = st.read(&mut buf).unwrap_or(0);
            let path = String::from_utf8_lossy(&buf[..n]).split_whitespace().nth(1).unwrap_or("/").to_string();
            let (kind, body) = if path == "/app.js" {
                ("application/javascript", "async function save(po){ await fetch('/api/receive', {method: 'POST', headers: {}, body: JSON.stringify({po, item, qty, condition})}); }")
            } else {
                ("text/html", "<form method=\"post\" action=\"/legacy\"><input name=\"po\"><input name=\"qty\"></form><script src=\"/app.js\"></script>")
            };
            let _ = write!(st, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    base
}

#[test]
fn the_site_reader_names_the_forms_and_the_call_its_script_makes() {
    std::env::set_var("ERGON_FETCH_ALLOW_PRIVATE", "1");
    let root = std::env::temp_dir().join(format!("ergon-inspect-{}", std::process::id()));
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("ws"), memory_path: root.join("data/memory.md"), model_base_url: "http://127.0.0.1:9/v1".into(), model_id: "t".into(), api_key: None };
    cfg.ensure_dirs().unwrap();
    let out = tools::inspect_site(&cfg, &format!("{}/", site()));
    assert!(out.contains("form: POST /legacy fields: po, qty"), "{out}");
    assert!(out.contains("call: POST /api/receive JSON fields: po, item, qty, condition"), "{out}");
    let none = tools::inspect_site(&cfg, "http://127.0.0.1:9/");
    assert!(none.starts_with("Could not read"), "{none}");
    let _ = std::fs::remove_dir_all(root);
}
