//! A model that is out of quota (or otherwise failing) must produce a clear,
//! plain-English message for the employee, never an empty reply or raw JSON.

use ergon_rs::{serve, Config};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn mock_model(status: u16, body: &'static str) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut len = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            let mut sink = vec![0u8; len];
            let _ = reader.read_exact(&mut sink);
            let resp = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });
    addr
}

fn app(model: SocketAddr) -> (SocketAddr, PathBuf) {
    let base = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
    let root = base.join("test-data").join(format!(
        "model-fail-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&root);
    let data_dir = root.join("data");
    let cfg = Config {
        workspace_dir: data_dir.join("workspace"),
        memory_path: data_dir.join("memory.md"),
        data_dir,
        model_base_url: format!("http://127.0.0.1:{}/v1", model.port()),
        model_id: "mock".to_string(),
        api_key: Some("k".to_string()),
    };
    cfg.ensure_dirs().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let _ = serve(listener, cfg);
    });
    std::thread::sleep(Duration::from_millis(300));
    (addr, root)
}

fn post(addr: SocketAddr, path: &str, body: &str) -> (u16, String) {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        addr.port(),
        body.len()
    );
    s.write_all(head.as_bytes()).unwrap();
    s.write_all(body.as_bytes()).unwrap();
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw).into_owned();
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|x| x.parse().ok())
        .unwrap_or(0);
    let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body)
}

fn error_text(addr: SocketAddr, msg: &str) -> String {
    let (_, body) = post(addr, "/api/chat", &json!({ "message": msg }).to_string());
    let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    v["error"].as_str().unwrap_or(&body).to_string()
}

#[test]
fn out_of_quota_model_gives_a_plain_english_message_fast() {
    for (label, status, body) in [
        (
            "429 insufficient_quota",
            429u16,
            r#"{"error":{"message":"You exceeded your current quota, please check your plan and billing details.","type":"insufficient_quota"}}"#,
        ),
        (
            "402 credits",
            402,
            r#"{"error":{"message":"Insufficient credits"}}"#,
        ),
        (
            "200 usage-limit error body",
            200,
            r#"{"error":{"message":"Monthly usage limit reached for this plan","code":"usage_limit"}}"#,
        ),
    ] {
        let model = mock_model(status, body);
        let (addr, _root) = app(model);
        let t0 = Instant::now();
        let e = error_text(addr, "what is on my plate today");
        assert!(
            e.contains("out of quota or credit") && e.contains("administrator"),
            "{label}: expected the quota message, got: {e}"
        );
        assert!(
            !e.contains("{\"error\""),
            "{label}: raw JSON leaked to the employee: {e}"
        );
        assert!(
            t0.elapsed() < Duration::from_secs(8),
            "{label}: a quota failure must not sit through the busy-retry backoff ({:?})",
            t0.elapsed()
        );
    }
}

#[test]
fn empty_model_reply_and_bad_key_are_explained_not_blank() {
    let model = mock_model(
        200,
        r#"{"choices":[{"message":{"role":"assistant","content":""}}]}"#,
    );
    let (addr, _root) = app(model);
    let e = error_text(addr, "hello");
    assert!(
        e.contains("empty answer") && e.contains("administrator"),
        "{e}"
    );

    let model = mock_model(401, r#"{"error":{"message":"Incorrect API key provided"}}"#);
    let (addr, _root) = app(model);
    let e = error_text(addr, "hello");
    assert!(
        e.contains("refused the access key") && e.contains("Settings"),
        "{e}"
    );
}

#[test]
fn friendly_mapping_leaves_other_errors_untouched() {
    assert_eq!(
        ergon_rs::llm::friendly_model_error("run cancelled by user"),
        None
    );
    assert_eq!(
        ergon_rs::llm::friendly_model_error("model reply was not a JSON object: x"),
        None
    );
    assert!(
        ergon_rs::llm::friendly_model_error("model endpoint returned HTTP 503: down")
            .unwrap()
            .contains("having trouble")
    );
    // A busy minute is not an empty plan.
    let busy = ergon_rs::llm::friendly_model_error(r#"model endpoint returned HTTP 429 (after 4 attempts): {"error":{"message":"Rate limit exceeded"}}"#).unwrap();
    assert!(busy.contains("busy") && !busy.contains("quota"), "{busy}");
}
